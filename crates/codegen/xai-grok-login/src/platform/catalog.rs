//! Catalog and usage primitives shared by every platform.

use super::{ModelDescriptor, PlatformCredential};

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("no credential for this platform")]
    MissingCredential,
    #[error("request failed: {0}")]
    Transport(String),
    #[error("unexpected status {status}: {body}")]
    Status { status: u16, body: String },
    #[error("invalid catalog payload: {0}")]
    Parse(String),
}

impl From<reqwest::Error> for CatalogError {
    fn from(error: reqwest::Error) -> Self {
        Self::Transport(error.to_string())
    }
}

/// One page of a platform's model catalog.
#[derive(Clone, Debug, Default)]
pub struct CatalogPage {
    pub models: Vec<ModelDescriptor>,
    pub etag: Option<String>,
}

/// Fetches the model list of one platform.
pub trait CatalogSource: Send + Sync {
    /// Identifies this source in the on-disk models cache.
    fn cache_origin(&self) -> String;
    fn fetch(&self, cred: Option<&PlatformCredential>) -> Result<CatalogPage, CatalogError>;
}

/// One rate-limit or quota window reported by a platform.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct UsageWindow {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<String>,
}

/// Account-level usage, normalized across platforms.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct UsageReport {
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<UsageWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifetime_tokens: Option<i64>,
    /// The untouched provider payload, for `--json` consumers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<serde_json::Value>,
}

/// Fetches account-level usage for one platform.
pub trait UsageSource: Send + Sync {
    fn fetch(&self, cred: Option<&PlatformCredential>) -> Result<UsageReport, CatalogError>;
}
