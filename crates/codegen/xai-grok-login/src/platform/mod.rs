//! Multi-platform auth, catalog, and usage.
//!
//! A [`Platform`] is the unit of extension: one implementation supplies login,
//! credential resolution, model-catalog discovery, and account usage for one
//! upstream. [`registry::builtin_platforms`] lists them; everything outside this
//! module talks to platforms only through the trait.
//!
//! Adding a platform means one `impl Platform` and one registry line.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Utc};

use crate::AuthManager;
use crate::config::GrokComConfig;
use xai_grok_config::EndpointsConfig;

pub mod catalog;
pub mod grok;
pub mod registry;

pub use catalog::{
    CatalogError, CatalogPage, CatalogSource, UsageReport, UsageSource, UsageWindow,
};

/// Identifier of the upstream a credential belongs to.
///
/// `"grok"` is the default so existing `ModelEntry`/`ModelInfo` values that
/// predate this module keep resolving to the xAI platform.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PlatformId(Arc<str>);

/// xAI / grok.com.
pub const GROK: &str = "grok";
/// ChatGPT subscription (codex backend).
pub const CHATGPT: &str = "chatgpt";

impl PlatformId {
    pub fn new(id: impl Into<Arc<str>>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_grok(&self) -> bool {
        self.as_str() == GROK
    }
}

impl Default for PlatformId {
    fn default() -> Self {
        Self::new(GROK)
    }
}

impl std::fmt::Display for PlatformId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::borrow::Borrow<str> for PlatformId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl From<&str> for PlatformId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for PlatformId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// A resolved credential, in the neutral shape every platform shares.
#[derive(Clone, Debug)]
pub struct PlatformCredential {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    /// Platform-specific extras: `account_id`, `plan`, `email`, ...
    pub fields: BTreeMap<String, String>,
}

impl PlatformCredential {
    pub fn field(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    pub fn is_expired(&self, skew: chrono::Duration) -> bool {
        self.expires_at.is_some_and(|at| at <= Utc::now() + skew)
    }
}

/// One model advertised by a platform catalog.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ModelDescriptor {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// Overrides the platform's wire base URL for this model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// `"responses"` / `"chat_completions"` / `"messages"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
}

/// Wire settings every model of a platform inherits unless it overrides them.
#[derive(Clone, Debug)]
pub struct WireDefaults {
    pub base_url: String,
    pub api_backend: String,
    pub agent_type: String,
}

/// Everything a platform needs to resolve paths, endpoints, and transport.
pub struct PlatformContext<'a> {
    pub home: &'a Path,
    pub grok_com_config: &'a GrokComConfig,
    pub endpoints: &'a EndpointsConfig,
    pub client_version: &'a str,
    pub http: &'a reqwest::Client,
}

/// Inputs of one interactive login attempt.
pub struct LoginContext<'a> {
    pub platform: PlatformContext<'a>,
    pub config_device_flow: Option<bool>,
    pub oauth: bool,
    pub device_auth: bool,
    pub devbox: bool,
    /// Shell-provided telemetry wiring; called once the manager exists.
    pub telemetry: Option<&'a dyn Fn(&AuthManager)>,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// One upstream provider: auth + model catalog + account usage.
pub trait Platform: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;

    /// Credential already on disk, without refreshing.
    fn credential(&self, ctx: &PlatformContext<'_>) -> Option<PlatformCredential>;

    /// Run an interactive login and return the fresh credential.
    fn login<'a>(
        &'a self,
        ctx: LoginContext<'a>,
    ) -> BoxFuture<'a, anyhow::Result<PlatformCredential>>;

    /// Clear this platform's stored credential.
    fn logout(&self, ctx: &PlatformContext<'_>) -> anyhow::Result<()>;

    /// Credential that is safe to put on the wire, refreshing when needed.
    fn fresh_credential<'a>(
        &'a self,
        ctx: &'a PlatformContext<'a>,
    ) -> BoxFuture<'a, anyhow::Result<Option<PlatformCredential>>>;

    /// Defaults every model from this platform inherits.
    fn wire_defaults(&self, ctx: &PlatformContext<'_>) -> WireDefaults;

    /// Headers added to every request that carries this platform's credential.
    fn request_headers(&self, cred: &PlatformCredential) -> Vec<(String, String)>;

    /// Model-catalog source, or `None` when the platform has no catalog yet.
    fn catalog(&self, ctx: &PlatformContext<'_>) -> Option<Box<dyn CatalogSource>>;

    /// Stable cache key, so two platforms never share a models cache.
    fn cache_identity(&self) -> String;

    /// Account-level usage source, or `None` when unsupported.
    fn usage(&self, ctx: &PlatformContext<'_>) -> Option<Box<dyn UsageSource>>;
}

/// A credential is the bearer plus whatever the platform wants to forward.
pub(crate) fn into_credential(auth: &crate::GrokAuth) -> PlatformCredential {
    let mut fields = BTreeMap::new();
    fields.insert("user_id".to_owned(), auth.user_id.clone());
    if let Some(email) = &auth.email {
        fields.insert("email".to_owned(), email.clone());
    }
    if let Some(issuer) = &auth.oidc_issuer {
        fields.insert("issuer".to_owned(), issuer.clone());
    }
    PlatformCredential {
        access_token: auth.key.clone(),
        refresh_token: auth.refresh_token.clone(),
        expires_at: auth.expires_at,
        fields,
    }
}
