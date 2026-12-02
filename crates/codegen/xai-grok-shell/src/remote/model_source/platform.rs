//! Model catalog published by a login platform.
//!
//! Wraps [`Platform::catalog`] in the shell's [`ModelSource`] seam so the
//! startup prefetch, the on-disk models cache and ETag revalidation all apply
//! to a platform catalog exactly as they do to the xAI `/models` endpoint.
//!
//! Only platforms that both have a catalog and a stored credential produce a
//! source; a signed-out user keeps the bundled seed list.

use std::num::NonZeroU64;
use std::path::PathBuf;

use xai_grok_login::platform::{Platform, PlatformContext, PlatformCredential, registry};
use xai_grok_login::{GrokAuth, PlatformId};
use xai_grok_sampling_types::SystemPromptPlacement;

use crate::auth::GrokComConfig;

use crate::agent::config::{EndpointsConfig, ModelEntryConfig};
use crate::remote::client::{BackendError, FetchModelsResult};
use crate::remote::model_source::ModelSource;
use crate::sampling::ApiBackend;

/// Context window assumed when a catalog entry omits one.
const DEFAULT_CONTEXT_WINDOW: u64 = 400_000;

/// A platform's catalog, bound to the credential it is fetched with.
pub(crate) struct PlatformCatalogSource {
    platform: &'static dyn Platform,
    credential: PlatformCredential,
    origin: String,
    base_url: String,
    api_backend: ApiBackend,
    agent_type: String,
    /// Owned so `fetch` can build a [`PlatformContext`] without leaking.
    home: PathBuf,
    endpoints: EndpointsConfig,
    grok_com_config: GrokComConfig,
    http: reqwest::Client,
}

impl PlatformCatalogSource {
    /// Every platform catalog this build can currently read, in registry order.
    pub(crate) fn all() -> Vec<Self> {
        let home = crate::util::grok_home::grok_home();
        let endpoints = EndpointsConfig::default();
        let grok_com_config = GrokComConfig::default();
        let http = reqwest::Client::new();
        let ctx = PlatformContext {
            home: &home,
            grok_com_config: &grok_com_config,
            endpoints: &endpoints,
            client_version: xai_grok_version::VERSION,
            http: &http,
        };
        registry::builtin_platforms()
            .iter()
            .copied()
            .filter_map(|platform| {
                Self::for_platform(
                    platform,
                    &ctx,
                    home.clone(),
                    endpoints.clone(),
                    grok_com_config.clone(),
                    http.clone(),
                )
            })
            .collect()
    }

    fn for_platform(
        platform: &'static dyn Platform,
        ctx: &PlatformContext<'_>,
        home: PathBuf,
        endpoints: EndpointsConfig,
        grok_com_config: GrokComConfig,
        http: reqwest::Client,
    ) -> Option<Self> {
        let catalog = platform.catalog(ctx)?;
        let credential = platform.credential(ctx)?;
        let wire = platform.wire_defaults(ctx);
        Some(Self {
            platform,
            credential,
            origin: catalog.cache_origin(),
            base_url: wire.base_url,
            api_backend: parse_backend(&wire.api_backend),
            agent_type: wire.agent_type,
            home,
            endpoints,
            grok_com_config,
            http,
        })
    }

    /// The platform id, for the catalog map key and the cache identity.
    pub(crate) fn platform_id(&self) -> &'static str {
        self.platform.id()
    }

    /// The account this catalog is scoped to, for the cache identity.
    pub(crate) fn account_id(&self) -> &str {
        self.credential.field("account_id").unwrap_or_default()
    }

    fn context(&self) -> PlatformContext<'_> {
        PlatformContext {
            home: &self.home,
            grok_com_config: &self.grok_com_config,
            endpoints: &self.endpoints,
            client_version: xai_grok_version::VERSION,
            http: &self.http,
        }
    }
}

impl ModelSource for PlatformCatalogSource {
    fn cache_origin(&self) -> String {
        self.origin.clone()
    }

    fn fetch(&self, _auth: Option<&GrokAuth>) -> Result<FetchModelsResult, BackendError> {
        let ctx = self.context();
        let catalog = self
            .platform
            .catalog(&ctx)
            .ok_or_else(|| BackendError::Auth("platform has no catalog".to_owned()))?;
        let page = catalog
            .fetch(Some(&self.credential))
            .map_err(|error| BackendError::Auth(error.to_string()))?;
        let models = page
            .models
            .into_iter()
            .map(|descriptor| ModelEntryConfig {
                id: Some(descriptor.id.clone()),
                model: descriptor.id,
                platform: Some(PlatformId::new(self.platform_id())),
                base_url: descriptor.base_url.unwrap_or_else(|| self.base_url.clone()),
                name: descriptor.display_name,
                api_backend: descriptor
                    .api_backend
                    .as_deref()
                    .map(parse_backend)
                    .unwrap_or_else(|| self.api_backend.clone()),
                agent_type: descriptor
                    .agent_type
                    .unwrap_or_else(|| self.agent_type.clone()),
                system_prompt_placement: descriptor
                    .system_prompt_placement
                    .as_deref()
                    .map(SystemPromptPlacement::from_wire)
                    .unwrap_or_default(),
                context_window: NonZeroU64::new(
                    descriptor.context_window.unwrap_or(DEFAULT_CONTEXT_WINDOW),
                )
                .unwrap_or_else(|| NonZeroU64::new(DEFAULT_CONTEXT_WINDOW).expect("non-zero")),
                ..Default::default()
            })
            .collect();
        Ok(FetchModelsResult {
            models,
            etag: page.etag,
        })
    }
}

fn parse_backend(value: &str) -> ApiBackend {
    match value {
        "chat_completions" => ApiBackend::ChatCompletions,
        "messages" => ApiBackend::Messages,
        _ => ApiBackend::Responses,
    }
}
