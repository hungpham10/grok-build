//! The `grok` platform: xAI / grok.com auth and wire defaults.
//!
//! Catalog discovery still lives in the shell for now (Phase 3 moves it here);
//! this adapter proves the trait can express the existing xAI behaviour without
//! changing any call site.

use std::collections::BTreeMap;

use super::catalog::{CatalogSource, UsageSource};
use super::{
    BoxFuture, GROK, LoginContext, Platform, PlatformContext, PlatformCredential, WireDefaults,
};
use crate::AuthManager;

/// Default agent profile for xAI models; mirrors
/// `xai_grok_shell::agent::config::DEFAULT_AGENT_TYPE`.
const XAI_AGENT_TYPE: &str = "grok-build-plan";

pub struct GrokPlatform;

impl Platform for GrokPlatform {
    fn id(&self) -> &'static str {
        GROK
    }

    fn display_name(&self) -> &'static str {
        "xAI"
    }

    fn credential(&self, ctx: &PlatformContext<'_>) -> Option<PlatformCredential> {
        let path = crate::storage::auth_json_path(ctx.home);
        let store = crate::storage::read_auth_json(&path).ok()?;
        let scope = ctx.grok_com_config.auth_scope();
        let auth = crate::model::lookup_auth(&store, &scope)?;
        Some(super::into_credential(&auth))
    }

    fn login<'a>(
        &'a self,
        ctx: LoginContext<'a>,
    ) -> BoxFuture<'a, anyhow::Result<PlatformCredential>> {
        Box::pin(async move {
            let platform = &ctx.platform;
            let auth = crate::flow::run_cli_login(
                platform.grok_com_config.clone(),
                ctx.config_device_flow,
                platform.endpoints.proxy_url(),
                ctx.oauth,
                ctx.device_auth,
                ctx.devbox,
                |manager| {
                    if let Some(telemetry) = ctx.telemetry {
                        telemetry(manager);
                    }
                },
            )
            .await?;
            Ok(super::into_credential(&auth))
        })
    }

    fn logout(&self, ctx: &PlatformContext<'_>) -> anyhow::Result<()> {
        let manager = AuthManager::new_with_proxy_base_url(
            ctx.home,
            ctx.grok_com_config.clone(),
            ctx.endpoints.proxy_url(),
        );
        crate::flow::perform_logout(&manager, None, || {})?;
        Ok(())
    }

    fn fresh_credential<'a>(
        &'a self,
        ctx: &'a PlatformContext<'a>,
    ) -> BoxFuture<'a, anyhow::Result<Option<PlatformCredential>>> {
        Box::pin(async move {
            let manager = std::sync::Arc::new(AuthManager::new_with_proxy_base_url(
                ctx.home,
                ctx.grok_com_config.clone(),
                ctx.endpoints.proxy_url(),
            ));
            if let Some(auth) = manager.current_wire_valid() {
                return Ok(Some(super::into_credential(&auth)));
            }
            match manager.get_valid_token().await {
                Ok(_) => Ok(manager
                    .current_wire_valid()
                    .map(|a| super::into_credential(&a))),
                Err(error) => {
                    tracing::warn!(%error, "grok platform: token refresh failed");
                    Ok(None)
                }
            }
        })
    }

    fn wire_defaults(&self, ctx: &PlatformContext<'_>) -> WireDefaults {
        WireDefaults {
            base_url: ctx.endpoints.resolve_inference_base_url(),
            api_backend: "chat_completions".to_owned(),
            agent_type: XAI_AGENT_TYPE.to_owned(),
        }
    }

    fn request_headers(&self, cred: &PlatformCredential) -> Vec<(String, String)> {
        let mut headers = vec![("X-XAI-Token-Auth".to_owned(), "xai-grok-cli".to_owned())];
        if let Some(user_id) = cred.field("user_id") {
            headers.push(("x-userid".to_owned(), user_id.to_owned()));
        }
        if let Some(email) = cred.field("email") {
            headers.push(("x-email".to_owned(), email.to_owned()));
        }
        headers
    }

    fn catalog(&self, _ctx: &PlatformContext<'_>) -> Option<Box<dyn CatalogSource>> {
        // Phase 3: return a source that wraps `xai_grok_config`'s models URL.
        None
    }

    fn cache_identity(&self) -> String {
        GROK.to_owned()
    }

    fn usage(&self, _ctx: &PlatformContext<'_>) -> Option<Box<dyn UsageSource>> {
        // Account usage stays session-local for xAI; `grok usage <session>` owns it.
        None
    }
}

/// Fields not carried by `GrokAuth` today but useful to callers.
#[allow(dead_code)]
pub(crate) fn extra_fields(auth: &crate::GrokAuth) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    if let Some(team_id) = &auth.team_id {
        fields.insert("team_id".to_owned(), team_id.clone());
    }
    fields
}
