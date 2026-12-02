//! Model-catalog fetch transport.

use indexmap::IndexMap;

use super::{ModelFetchAuth, ModelsCacheManager, resolve_models_cache_scope};
use crate::agent::config::{self, ModelEntry};
use crate::auth::PlatformId;
use crate::remote::{FetchModelsResult, ModelSource, active_model_source};
use xai_grok_cloud_config::remote_settings::{
    CACHE_TTL, CacheAuthMethod, ModelsCacheScope, ModelsPrefetch, fetch_catalog,
    prefetch_catalog_blocking, scope_hash,
};
use xai_grok_login::GrokAuth;

pub(crate) fn build_prefetched_map(
    models: Vec<config::ModelEntryConfig>,
    api_base_url_override: Option<String>,
) -> IndexMap<String, ModelEntry> {
    let mut map: IndexMap<String, ModelEntry> = IndexMap::with_capacity(models.len());
    for model in models {
        let key = model.id.clone().unwrap_or_else(|| model.model.clone());
        let info = config::ModelInfo::from_config(&model, PlatformId::default());
        let entry = ModelEntry {
            info,
            mtls_cert_dir: None,
            api_key: None,
            env_key: None,
            auth_provider: None,
            api_base_url: model.api_base_url.clone().or(api_base_url_override.clone()),
        };
        map.insert(key, entry);
    }
    map
}

pub(crate) fn prefetch_models_blocking(
    endpoints: &config::EndpointsConfig,
    auth: Option<&GrokAuth>,
    fetch_auth: ModelFetchAuth,
) -> Option<IndexMap<String, ModelEntry>> {
    let source = active_model_source(endpoints, fetch_auth);
    let scope = resolve_models_cache_scope(endpoints, fetch_auth, auth);
    let enabled = crate::agent::remote_config::models_fetch_enabled(endpoints, auth);
    let primary = prefetch_catalog_blocking(&ModelsCacheManager::new(), &scope, enabled, || {
        fetched_model_map(&source, auth, endpoints, fetch_auth)
    });
    // A platform catalog (ChatGPT) is additive: it must never displace the xAI
    // defaults when the xAI fetch is the one that failed. A signed-out user has
    // no xAI source at all, so the platform list is the whole catalog there.
    let extra = platform_catalog_prefetch(enabled);
    match (primary, extra) {
        (Some(mut map), Some(extra)) => {
            for (key, entry) in extra {
                map.entry(key).or_insert(entry);
            }
            Some(map)
        }
        (Some(map), None) => Some(map),
        (None, Some(extra)) if auth.is_none() => Some(extra),
        (None, _) => None,
    }
}

/// Catalogs published by a login platform, each under its own cache scope so a
/// ChatGPT list is never served to an xAI session or vice versa.
fn platform_catalog_prefetch(enabled: bool) -> Option<IndexMap<String, ModelEntry>> {
    let mut merged: IndexMap<String, ModelEntry> = IndexMap::new();
    for source in crate::remote::platform_catalog_sources() {
        let scope = ModelsCacheScope {
            auth_method: CacheAuthMethod::ApiKey,
            origin: source.cache_origin(),
            identity: scope_hash(&["models-platform", source.platform_id(), source.account_id()]),
        };
        // Each platform persists to its own `models_cache.<platform>.json` so a
        // ChatGPT catalog and the xAI catalog never evict each other from the
        // shared `models_cache.json`.
        let cache_path = crate::util::grok_home::grok_home()
            .join(format!("models_cache.{}.json", source.platform_id()));
        let manager = ModelsCacheManager::at(cache_path, CACHE_TTL);
        let fetched = prefetch_catalog_blocking(&manager, &scope, enabled, || {
            let result = match source.fetch(/*auth*/ None) {
                Ok(result) => result,
                Err(error) => {
                    tracing::warn!(
                        platform = ?source.platform_id(),
                        error = ?error,
                        "platform catalog prefetch failed"
                    );
                    return None;
                }
            };
            if result.models.is_empty() {
                tracing::warn!(
                    platform = ?source.platform_id(),
                    "platform catalog prefetch returned 0 models"
                );
                return None;
            }
            Some((
                build_prefetched_map(result.models, /*base_url*/ None),
                result.etag,
            ))
        });
        if let Some(map) = fetched {
            tracing::debug!(
                platform = ?source.platform_id(),
                count = map.len(),
                "platform catalog prefetch ok"
            );
            merged.extend(map);
        }
    }
    (!merged.is_empty()).then_some(merged)
}

pub(in crate::agent::remote_config) fn fetch_models_uncommitted(
    endpoints: &config::EndpointsConfig,
    auth: Option<&GrokAuth>,
    fetch_auth: ModelFetchAuth,
    remote_fetch_enabled: bool,
) -> ModelsPrefetch<ModelEntry> {
    let source = active_model_source(endpoints, fetch_auth);
    let scope = resolve_models_cache_scope(endpoints, fetch_auth, auth);
    fetch_catalog(
        &ModelsCacheManager::new(),
        &scope,
        remote_fetch_enabled,
        || fetched_model_map(&source, auth, endpoints, fetch_auth),
    )
}

fn fetched_model_map(
    source: &impl ModelSource,
    auth: Option<&GrokAuth>,
    endpoints: &config::EndpointsConfig,
    fetch_auth: ModelFetchAuth,
) -> Option<(IndexMap<String, ModelEntry>, Option<String>)> {
    let _timer = crate::instrumentation_timer!("startup.fetch_models_blocking");
    match source.fetch(auth) {
        Ok(FetchModelsResult { models, etag }) if !models.is_empty() => {
            let api_base_url_override = match fetch_auth {
                ModelFetchAuth::ApiKey => Some(endpoints.xai_api_base_url.clone()),
                ModelFetchAuth::Session
                | ModelFetchAuth::Deployment
                | ModelFetchAuth::CustomEndpoint => None,
            };
            let map = build_prefetched_map(models, api_base_url_override);
            tracing::info!(count = map.len(), etag = ?etag, "Prefetched models");
            Some((map, etag))
        }
        Ok(FetchModelsResult { .. }) => {
            tracing::warn!("Models endpoint returned empty list");
            None
        }
        Err(error) => {
            tracing::warn!(error = ?error, "Failed to fetch models");
            None
        }
    }
}
