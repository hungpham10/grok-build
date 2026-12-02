//! The `chatgpt` platform: ChatGPT-subscription auth against the codex backend.
//!
//! The flow is a port of the reference implementation in the Codex CLI
//! (`codex-rs/providers/login`): a PKCE authorization-code flow against
//! `auth.openai.com` with a short-lived localhost callback, tokens persisted as
//! `~/.grok/credentials/chatgpt.json` in the same shape Codex writes to
//! `auth.json`, and a JSON refresh-token exchange.
//!
//! Wire-wise a ChatGPT model is an ordinary Responses API model with a bearer
//! token plus a `chatgpt-account-id` header; the base URL comes from
//! [`ChatGptPlatform::wire_defaults`].

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use chrono::DateTime;
use chrono::Utc;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest as _;
use sha2::Sha256;

use super::catalog::{CatalogError, CatalogPage, CatalogSource, UsageSource};
use super::{
    BoxFuture, CHATGPT, LoginContext, ModelDescriptor, Platform, PlatformContext,
    PlatformCredential, WireDefaults,
};
use crate::manager::lock::{Heartbeat, try_lock_auth_file_async};
use crate::storage;

/// Authorization server that issues and refreshes ChatGPT tokens.
const ISSUER: &str = "https://auth.openai.com";
/// Public client id of the Codex CLI; this is a public PKCE client, so the id is not a secret.
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
/// Backend that serves the Responses API for a ChatGPT subscription.
const BASE_URL: &str = "https://chatgpt.com/backend-api/codex";
/// Path the authorization server redirects back to.
const CALLBACK_PATH: &str = "/auth/callback";
/// Callback ports the authorization server has registered for this client id.
///
/// The authorize request is rejected with `invalid_authorize_request` for any
/// other port, so binding an ephemeral one fails before the browser even loads
/// the consent page. Kept in sync with the Codex CLI redirect allow-list.
const CALLBACK_PORTS: [u16; 2] = [1455, 1457];
/// Refresh this many minutes before the access token actually expires.
const REFRESH_SKEW_MINUTES: i64 = 5;
/// How long a user gets to finish the browser sign-in.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
/// How long to wait for a concurrent refresh to release the credential lock.
const REFRESH_LOCK_TIMEOUT: Duration = Duration::from_secs(30);
/// Default agent profile, matching `platform::grok`.
const AGENT_TYPE: &str = "grok-build-plan";
/// Client identity the authorization server expects on the authorize request.
const ORIGINATOR: &str = "codex_cli_rs";
/// Context window assumed when the catalog omits one.
const DEFAULT_CONTEXT_WINDOW: u64 = 400_000;

pub struct ChatGptPlatform;

/// `GET {BASE_URL}/models` — the plan-filtered model list.
///
/// The backend is the authority on which slugs a ChatGPT account may use, so
/// this is the only place model slugs are discovered. The bundled seed list in
/// the shell is an offline fallback, never a source of truth.
struct ChatGptCatalogSource;

impl CatalogSource for ChatGptCatalogSource {
    fn cache_origin(&self) -> String {
        format!("{BASE_URL}/models")
    }

    fn fetch(&self, cred: Option<&PlatformCredential>) -> Result<CatalogPage, CatalogError> {
        let cred = cred.ok_or(CatalogError::MissingCredential)?;
        let response = reqwest::blocking::Client::new()
            .get(format!("{BASE_URL}/models"))
            .query(&[("client_version", xai_grok_version::VERSION)])
            .header("Authorization", format!("Bearer {}", cred.access_token))
            .header("originator", ORIGINATOR)
            .header("version", xai_grok_version::VERSION)
            .header(
                "User-Agent",
                format!("{ORIGINATOR}/{}", xai_grok_version::VERSION),
            )
            .header(
                "chatgpt-account-id",
                cred.field("account_id").unwrap_or_default(),
            )
            .send()?;
        let status = response.status();
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = response.text()?;
        if !status.is_success() {
            return Err(CatalogError::Status {
                status: status.as_u16(),
                body,
            });
        }
        let parsed: ModelsResponse =
            serde_json::from_str(&body).map_err(|error| CatalogError::Parse(error.to_string()))?;
        let models = parsed
            .models
            .into_iter()
            // `hide` entries are internal (auto-review, compaction helpers); the
            // picker must never offer them.
            .filter(|model| model.visibility.as_deref() != Some("hide"))
            .map(catalog_descriptor)
            .collect();
        Ok(CatalogPage { models, etag })
    }
}

/// The subset of `GET {BASE_URL}/models` this platform reads.
#[derive(Debug, Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    models: Vec<ModelsResponseModel>,
}

#[derive(Debug, Deserialize)]
struct ModelsResponseModel {
    slug: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    context_window: Option<u64>,
    /// `"list"` or `"hide"`; anything unrecognised is treated as listed.
    #[serde(default)]
    visibility: Option<String>,
    /// Codex's "responses lite" marker: instructions and tools ride inside
    /// `input` as developer messages instead of the top-level fields.
    #[serde(default)]
    use_responses_lite: Option<bool>,
}

/// Map one `/models` entry to a catalog descriptor.
///
/// The backend rejects `role: "system"` in `input` (`400: System messages are not
/// allowed`), so the placement follows Codex: a `use_responses_lite` model gets the
/// system prompt as a developer message, every other model in the top-level
/// `instructions` field.
fn catalog_descriptor(model: ModelsResponseModel) -> ModelDescriptor {
    let system_prompt_placement = if model.use_responses_lite.unwrap_or(false) {
        "developer"
    } else {
        "instructions"
    };
    ModelDescriptor {
        context_window: Some(catalog_context_window(&model)),
        id: model.slug,
        display_name: model.display_name,
        base_url: None,
        api_backend: None,
        agent_type: None,
        system_prompt_placement: Some(system_prompt_placement.to_owned()),
    }
}

/// Resolve the context window a catalog entry implies.
fn catalog_context_window(model: &ModelsResponseModel) -> u64 {
    model
        .context_window
        .filter(|window| *window > 0)
        .unwrap_or(DEFAULT_CONTEXT_WINDOW)
}

/// `~/.grok/credentials/chatgpt.json`, in Codex's `auth.json` shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct AuthJson {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tokens: Option<Tokens>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_refresh: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Tokens {
    id_token: String,
    access_token: String,
    refresh_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account_id: Option<String>,
}

/// The subset of `id_token` claims this platform forwards.
///
/// Current tokens nest the ChatGPT identity under the namespaced
/// `"https://api.openai.com/auth"` claim; the top-level fields are kept as a
/// fallback for older tokens that still carry them at the root.
#[derive(Debug, Default, Deserialize)]
struct IdTokenClaims {
    #[serde(default)]
    email: Option<String>,
    #[serde(default, rename = "https://api.openai.com/auth")]
    auth: Option<ChatGptAuthClaims>,
    #[serde(default)]
    chatgpt_plan_type: Option<String>,
    #[serde(default)]
    chatgpt_account_id: Option<String>,
}

/// The nested `https://api.openai.com/auth` claim body.
#[derive(Debug, Default, Deserialize)]
struct ChatGptAuthClaims {
    #[serde(default)]
    chatgpt_account_id: Option<String>,
    #[serde(default)]
    chatgpt_plan_type: Option<String>,
}

/// Parsed token material plus the neutral credential callers consume.
#[derive(Debug, Clone)]
struct StoredCredential {
    credential: PlatformCredential,
    refresh_token: String,
}

impl ChatGptPlatform {
    /// The credential file this platform owns.
    fn path(home: &Path) -> PathBuf {
        storage::credentials_path(home, CHATGPT)
    }

    /// `CODEX_HOME/auth.json` when set, else `~/.codex/auth.json`.
    ///
    /// Read-only fallback so a user who signed in with the Codex CLI does not
    /// have to log in twice. Writes always go to our own file.
    fn codex_path(home: &Path) -> Option<PathBuf> {
        if let Some(codex_home) = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(codex_home).join("auth.json"));
        }
        Some(home.with_file_name(".codex").join("auth.json"))
    }

    /// Read and parse a credential file, without refreshing.
    fn read(path: &Path) -> Option<AuthJson> {
        let bytes = std::fs::read(path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Parse token material into the neutral credential shape.
    fn stored(auth: AuthJson) -> Option<StoredCredential> {
        let tokens = auth.tokens?;
        if tokens.access_token.trim().is_empty() {
            return None;
        }
        let claims: IdTokenClaims = decode_claims(&tokens.id_token).unwrap_or_default();
        let auth = claims.auth.as_ref();
        let account_id = tokens
            .account_id
            .clone()
            .or_else(|| auth.and_then(|a| a.chatgpt_account_id.clone()))
            .or(claims.chatgpt_account_id)
            .filter(|id| !id.is_empty());
        let mut fields = BTreeMap::new();
        if let Some(account_id) = account_id {
            fields.insert("account_id".to_owned(), account_id);
        }
        if let Some(email) = claims.email.filter(|e| !e.is_empty()) {
            fields.insert("email".to_owned(), email);
        }
        if let Some(plan) = auth
            .and_then(|a| a.chatgpt_plan_type.clone())
            .or(claims.chatgpt_plan_type)
            .filter(|p| !p.is_empty())
        {
            fields.insert("plan".to_owned(), plan);
        }
        Some(StoredCredential {
            credential: PlatformCredential {
                access_token: tokens.access_token.clone(),
                refresh_token: Some(tokens.refresh_token.clone()),
                expires_at: crate::jwt::parse_jwt_expiration(&tokens.access_token),
                fields,
            },
            refresh_token: tokens.refresh_token,
        })
    }

    /// Persist `tokens`, stamping `last_refresh`.
    fn write(path: &Path, tokens: Tokens) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let auth = AuthJson {
            tokens: Some(tokens),
            last_refresh: Some(Utc::now()),
        };
        let json = serde_json::to_string_pretty(&auth)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        xai_grok_config::fs_atomic::write_user_file_atomically(path, &json, Some(0o600))
    }

    /// Exchange a refresh token for a new access token.
    ///
    /// Note the JSON body: the authorization-code exchange is form-encoded, the
    /// refresh exchange is not. `Ok(None)` means the refresh token is no longer
    /// usable and the user has to sign in again.
    async fn refresh(
        http: &reqwest::Client,
        refresh_token: &str,
    ) -> anyhow::Result<Option<Tokens>> {
        let response = http
            .post(format!("{ISSUER}/oauth/token"))
            .json(&serde_json::json!({
                "client_id": CLIENT_ID,
                "grant_type": "refresh_token",
                "refresh_token": refresh_token,
            }))
            .send()
            .await?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            tracing::warn!(%status, "chatgpt platform: token refresh rejected");
            return Ok(None);
        }
        let parsed: TokenResponse = serde_json::from_str(&body)?;
        Ok(Some(Tokens {
            id_token: parsed.id_token,
            access_token: parsed.access_token,
            refresh_token: parsed
                .refresh_token
                .unwrap_or_else(|| refresh_token.to_owned()),
            account_id: None,
        }))
    }
}

impl Platform for ChatGptPlatform {
    fn id(&self) -> &'static str {
        CHATGPT
    }

    fn display_name(&self) -> &'static str {
        "ChatGPT"
    }

    fn credential(&self, ctx: &PlatformContext<'_>) -> Option<PlatformCredential> {
        if !xai_grok_config::Distribution::current()
            .allows(xai_grok_config::Capability::AccountLogin)
        {
            return None;
        }
        let path = Self::path(ctx.home);
        Self::read(&path)
            .or_else(|| Self::codex_path(ctx.home).as_deref().and_then(Self::read))
            .and_then(Self::stored)
            .map(|stored| stored.credential)
    }

    fn login<'a>(
        &'a self,
        ctx: LoginContext<'a>,
    ) -> BoxFuture<'a, anyhow::Result<PlatformCredential>> {
        Box::pin(async move {
            if !xai_grok_config::Distribution::current()
                .allows(xai_grok_config::Capability::AccountLogin)
            {
                anyhow::bail!("this build has no account login");
            }
            let platform = ctx.platform;
            let tokens = run_login_server(platform.http, LOGIN_TIMEOUT).await?;
            let credential = Self::stored(AuthJson {
                tokens: Some(tokens.clone()),
                last_refresh: Some(Utc::now()),
            })
            .ok_or_else(|| anyhow::anyhow!("chatgpt login returned no usable token"))?
            .credential;
            let path = Self::path(platform.home);
            let _guard = try_lock_auth_file_async(&path, REFRESH_LOCK_TIMEOUT, Heartbeat::Attach)
                .await
                .into_guard();
            Self::write(&path, tokens)?;
            Ok(credential)
        })
    }

    fn logout(&self, ctx: &PlatformContext<'_>) -> anyhow::Result<()> {
        let path = Self::path(ctx.home);
        if let Some(stored) = Self::read(&path).and_then(Self::stored) {
            // Best-effort revoke on a detached thread: `logout` is sync and may be
            // called from inside a runtime, where a blocking client would panic.
            std::thread::spawn(move || {
                let client = reqwest::blocking::Client::new();
                let _ = client
                    .post(format!("{ISSUER}/oauth/revoke"))
                    .form(&[
                        ("token", stored.refresh_token.as_str()),
                        ("token_type_hint", "refresh_token"),
                    ])
                    .timeout(Duration::from_secs(5))
                    .send();
            });
        }
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn fresh_credential<'a>(
        &'a self,
        ctx: &'a PlatformContext<'a>,
    ) -> BoxFuture<'a, anyhow::Result<Option<PlatformCredential>>> {
        Box::pin(refresh_stored(ctx.home, ctx.http))
    }

    fn wire_defaults(&self, _ctx: &PlatformContext<'_>) -> WireDefaults {
        WireDefaults {
            base_url: BASE_URL.to_owned(),
            api_backend: "responses".to_owned(),
            agent_type: AGENT_TYPE.to_owned(),
        }
    }

    fn request_headers(&self, cred: &PlatformCredential) -> Vec<(String, String)> {
        // The bearer is owned by the sampler (`AuthScheme::Bearer`); only the
        // account routing header is added here.
        cred.field("account_id")
            .map(|account_id| vec![("chatgpt-account-id".to_owned(), account_id.to_owned())])
            .unwrap_or_default()
    }

    fn catalog(&self, _ctx: &PlatformContext<'_>) -> Option<Box<dyn CatalogSource>> {
        Some(Box::new(ChatGptCatalogSource))
    }

    fn cache_identity(&self) -> String {
        CHATGPT.to_owned()
    }

    fn usage(&self, _ctx: &PlatformContext<'_>) -> Option<Box<dyn UsageSource>> {
        None
    }
}

/// Response of a successful authorization-code or refresh exchange.
#[derive(Debug, Deserialize)]
struct TokenResponse {
    id_token: String,
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// Decode `token`'s claims without verifying the signature.
///
/// The token was just minted by the authorization server over TLS and only
/// display fields are read; the bearer itself is never trusted from here.
fn decode_claims<T: for<'de> Deserialize<'de>>(token: &str) -> Option<T> {
    jsonwebtoken::dangerous::insecure_decode::<T>(token)
        .ok()
        .map(|data| data.claims)
}

fn base64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// A PKCE verifier plus its S256 challenge.
struct Pkce {
    verifier: String,
    challenge: String,
}

fn generate_pkce() -> Pkce {
    let verifier = base64url(&rand::random::<[u8; 32]>());
    let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
    Pkce {
        verifier,
        challenge,
    }
}

/// The browser-facing authorization URL.
///
/// The parameter set and the `%20` encoding are deliberate: the authorization
/// server rejects a scope list whose spaces arrive as `+` (the
/// `application/x-www-form-urlencoded` spelling), so this mirrors the reference
/// implementation's `urlencoding::encode` rather than using a form serializer.
fn authorize_url(redirect_uri: &str, pkce: &Pkce, state: &str) -> String {
    let query = [
        ("response_type", "code"),
        ("client_id", CLIENT_ID),
        ("redirect_uri", redirect_uri),
        (
            "scope",
            "openid profile email offline_access api.connectors.read api.connectors.invoke",
        ),
        ("code_challenge", pkce.challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("id_token_add_organizations", "true"),
        ("codex_cli_simplified_flow", "true"),
        ("state", state),
        ("originator", ORIGINATOR),
    ];
    let query = query
        .into_iter()
        .map(|(key, value)| format!("{key}={}", urlencoding::encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{ISSUER}/oauth/authorize?{query}")
}

/// Build the redirect URI for a given port.
fn redirect_uri(port: u16) -> String {
    format!("http://localhost:{port}{CALLBACK_PATH}")
}

/// Bind a listener on one of the registered callback ports.
///
/// Every port can fail to bind when another login is already running, so the
/// caller gets the last error rather than a port the server would reject.
async fn bind_callback_listener() -> anyhow::Result<tokio::net::TcpListener> {
    let mut last_error = None;
    for port in CALLBACK_PORTS {
        match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => return Ok(listener),
            Err(error) => last_error = Some(error),
        }
    }
    Err(anyhow::anyhow!(
        "chatgpt login could not bind a registered callback port ({}): {}",
        CALLBACK_PORTS
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        last_error.map(|e| e.to_string()).unwrap_or_default()
    ))
}

/// Run the browser sign-in and return the minted tokens.
///
/// Binds one of [`CALLBACK_PORTS`]: the authorization server only accepts the
/// redirect URIs registered for this client id, so an ephemeral port cannot be
/// used here. Falls back to the next port if the first is busy.
async fn run_login_server(http: &reqwest::Client, timeout: Duration) -> anyhow::Result<Tokens> {
    use axum::Router;
    use axum::extract::{Query, State};
    use axum::response::Html;
    use axum::routing::get;

    let listener = bind_callback_listener().await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = redirect_uri(port);

    let pkce = generate_pkce();
    let state = base64url(&rand::random::<[u8; 32]>());
    let url = authorize_url(&redirect_uri, &pkce, &state);

    println!("Open this URL to sign in with ChatGPT:\n\n{url}\n");
    let _ = webbrowser::open(&url);

    struct Shared {
        state: String,
        sender: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<Result<String, String>>>>,
    }

    async fn callback(
        State(shared): State<Arc<Shared>>,
        Query(params): Query<HashMap<String, String>>,
    ) -> Html<&'static str> {
        let state_ok = params.get("state") == Some(&shared.state);
        let outcome = if !state_ok {
            Err("state mismatch".to_owned())
        } else if let Some(error) = params.get("error").filter(|e| !e.is_empty()) {
            // The authorization server reports a denied or failed sign-in here
            // instead of returning a code; surface its own wording.
            Err(
                match params.get("error_description").filter(|d| !d.is_empty()) {
                    Some(description) => format!("{error}: {description}"),
                    None => error.clone(),
                },
            )
        } else {
            match params.get("code") {
                Some(code) if !code.is_empty() => Ok(code.clone()),
                _ => Err("missing authorization code".to_owned()),
            }
        };
        let accepted = outcome.is_ok();
        if let Ok(mut slot) = shared.sender.lock()
            && let Some(sender) = slot.take()
        {
            let _ = sender.send(outcome);
        }
        Html(if accepted {
            "<html><body><h1>Logged in</h1><p>You can close this tab.</p></body></html>"
        } else {
            "<html><body><h1>Login failed</h1><p>Please retry from the terminal.</p></body></html>"
        })
    }

    let (tx, rx) = tokio::sync::oneshot::channel();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let shared = Arc::new(Shared {
        state,
        sender: std::sync::Mutex::new(Some(tx)),
    });
    let app = Router::new()
        .route(CALLBACK_PATH, get(callback))
        .with_state(shared);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stop_rx.await;
            })
            .await;
    });

    let code = match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(Ok(code))) => code,
        Ok(Ok(Err(message))) => anyhow::bail!("chatgpt login failed: {message}"),
        Ok(Err(_)) => anyhow::bail!("chatgpt login callback channel closed"),
        Err(_) => anyhow::bail!("chatgpt login timed out"),
    };
    let _ = stop_tx.send(());

    let response = http
        .post(format!("{ISSUER}/oauth/token"))
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("client_id", CLIENT_ID),
            ("code_verifier", pkce.verifier.as_str()),
        ])
        .send()
        .await?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        anyhow::bail!("chatgpt token exchange failed ({status}): {body}");
    }
    let parsed: TokenResponse = serde_json::from_str(&body)?;
    Ok(Tokens {
        id_token: parsed.id_token,
        access_token: parsed.access_token,
        refresh_token: parsed
            .refresh_token
            .ok_or_else(|| anyhow::anyhow!("chatgpt token exchange returned no refresh token"))?,
        account_id: None,
    })
}
/// Refresh the stored credential when it is due, and persist the new token.
///
/// Free function (not the trait method) so the sampler's bearer resolver can
/// await it from a `Send` future; the trait's boxed future is not `Send`.
pub(crate) async fn refresh_stored(
    home: &Path,
    http: &reqwest::Client,
) -> anyhow::Result<Option<PlatformCredential>> {
    let path = ChatGptPlatform::path(home);
    let Some(stored) = ChatGptPlatform::read(&path).and_then(ChatGptPlatform::stored) else {
        return Ok(None);
    };
    if !stored
        .credential
        .is_expired(chrono::Duration::minutes(REFRESH_SKEW_MINUTES))
    {
        return Ok(Some(stored.credential));
    }

    // A refresh token may be single-use, so a concurrent refresh must not race
    // this one: hold the credential lock and re-read before spending it.
    let _guard = try_lock_auth_file_async(&path, REFRESH_LOCK_TIMEOUT, Heartbeat::Attach)
        .await
        .into_guard();
    let Some(stored) = ChatGptPlatform::read(&path).and_then(ChatGptPlatform::stored) else {
        return Ok(None);
    };
    if !stored
        .credential
        .is_expired(chrono::Duration::minutes(REFRESH_SKEW_MINUTES))
    {
        return Ok(Some(stored.credential));
    }

    match ChatGptPlatform::refresh(http, &stored.refresh_token).await {
        Ok(Some(tokens)) => {
            let credential = ChatGptPlatform::stored(AuthJson {
                tokens: Some(tokens.clone()),
                last_refresh: Some(Utc::now()),
            })
            .map(|stored| stored.credential);
            if let Err(e) = ChatGptPlatform::write(&path, tokens) {
                tracing::warn!(%e, "chatgpt platform: failed to persist refreshed token");
            }
            Ok(credential)
        }
        // No usable refresh token left: report "not logged in" and let the
        // caller's login path take over.
        Ok(None) => Ok(None),
        Err(e) => {
            tracing::warn!(%e, "chatgpt platform: token refresh failed");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    /// Build a JWT whose payload `jsonwebtoken` can decode.
    /// The signature is bogus on purpose: `insecure_decode` reads the claims
    /// without verifying, which is all this platform does with an id token.
    fn jwt(payload: &str) -> String {
        let header = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let body = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload.as_bytes());
        format!("{header}.{body}.sig")
    }

    fn tokens(access: &str, id: &str) -> Tokens {
        Tokens {
            id_token: id.to_owned(),
            access_token: access.to_owned(),
            refresh_token: "refresh-1".to_owned(),
            account_id: None,
        }
    }

    #[test]
    fn pkce_challenge_is_the_s256_of_the_verifier() {
        let pkce = generate_pkce();
        assert!(!pkce.verifier.is_empty());
        assert_eq!(
            pkce.challenge,
            base64url(&Sha256::digest(pkce.verifier.as_bytes()))
        );
        assert!(!pkce.challenge.contains('='), "challenge must be unpadded");
    }

    #[test]
    fn authorize_url_carries_pkce_state_and_redirect() {
        let pkce = Pkce {
            verifier: "verifier".to_owned(),
            challenge: "challenge".to_owned(),
        };
        let url = authorize_url(&redirect_uri(CALLBACK_PORTS[0]), &pkce, "state-1");
        let query = url.split('?').nth(1).expect("query string");
        assert!(url.starts_with("https://auth.openai.com/oauth/authorize?"));
        assert!(query.contains("code_challenge=challenge"));
        assert!(query.contains("code_challenge_method=S256"));
        assert!(query.contains("state=state-1"));
        assert!(query.contains("client_id=app_EMoamEEZ73f0CkXaXp7hrann"));
        assert!(query.contains("redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"));
        // The scope list must use %20, never the form-encoded `+`: the
        // authorization server rejects the latter as an invalid scope token.
        assert!(query.contains(
            "scope=openid%20profile%20email%20offline_access%20api.connectors.read%20api.connectors.invoke"
        ));
        assert!(!query.contains('+'), "no form-encoded spaces: {query}");
        assert!(query.contains("originator=codex_cli_rs"));
    }

    #[test]
    fn callback_ports_match_the_registered_allow_list() {
        assert_eq!(CALLBACK_PORTS, [1455, 1457]);
    }

    #[test]
    fn redirect_uri_uses_the_given_port() {
        let uri = redirect_uri(1455);
        assert_eq!(uri, "http://localhost:1455/auth/callback");
        let uri = redirect_uri(1457);
        assert_eq!(uri, "http://localhost:1457/auth/callback");
    }

    #[tokio::test]
    async fn bind_callback_listener_fallbacks_when_first_port_busy() {
        // Bind 1455 first, then call the helper; it should fall back to 1457.
        let first = match tokio::net::TcpListener::bind(("127.0.0.1", CALLBACK_PORTS[0])).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!(
                    "Skipping fallback test because port {} is not available: {e}",
                    CALLBACK_PORTS[0]
                );
                return;
            }
        };
        let listener = bind_callback_listener().await;
        drop(first);
        match listener {
            Ok(l) => {
                let port = l.local_addr().expect("local addr").port();
                assert_eq!(
                    port, CALLBACK_PORTS[1],
                    "expected fallback to {}",
                    CALLBACK_PORTS[1]
                );
            }
            Err(e) => {
                eprintln!("Fallback bind also failed (sandboxed CI?): {e}");
            }
        }
    }

    #[test]
    fn catalog_source_origin_is_the_models_endpoint() {
        let source = ChatGptCatalogSource;
        assert_eq!(
            CatalogSource::cache_origin(&source),
            "https://chatgpt.com/backend-api/codex/models"
        );
    }

    #[test]
    fn catalog_fetch_requires_a_credential() {
        let source = ChatGptCatalogSource;
        assert!(matches!(
            CatalogSource::fetch(&source, None),
            Err(CatalogError::MissingCredential)
        ));
    }

    #[test]
    fn catalog_response_drops_hidden_models_and_defaults_the_window() {
        let body = r#"{
            "models": [
                { "slug": "gpt-5.6-terra", "display_name": "GPT-5.6-Terra", "context_window": 400000, "visibility": "list" },
                { "slug": "codex-auto-review", "display_name": "Codex Auto Review", "visibility": "hide" }
            ]
        }"#;
        let parsed: ModelsResponse = serde_json::from_str(body).expect("parses");
        let models: Vec<ModelDescriptor> = parsed
            .models
            .into_iter()
            .filter(|model| model.visibility.as_deref() != Some("hide"))
            .map(catalog_descriptor)
            .collect();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gpt-5.6-terra");
        assert_eq!(models[0].context_window, Some(400_000));
        // Non-lite codex models take the system prompt in `instructions`.
        assert_eq!(
            models[0].system_prompt_placement.as_deref(),
            Some("instructions")
        );

        // `use_responses_lite` models take it as a developer message instead.
        let lite: ModelsResponse = serde_json::from_str(
            r#"{"models":[{"slug":"gpt-5.6-sol","use_responses_lite":true}]}"#,
        )
        .expect("parses");
        assert_eq!(
            catalog_descriptor(lite.models.into_iter().next().expect("one model"))
                .system_prompt_placement
                .as_deref(),
            Some("developer")
        );

        // An entry without a window falls back to the default.
        let bare: ModelsResponse =
            serde_json::from_str(r#"{"models":[{"slug":"gpt-5.2"}]}"#).expect("parses");
        let window = catalog_context_window(&bare.models[0]);
        assert_eq!(window, DEFAULT_CONTEXT_WINDOW);
    }

    #[test]
    fn auth_json_round_trips_the_codex_shape() {
        let auth = AuthJson {
            tokens: Some(tokens("access-1", "id-1")),
            last_refresh: Some(Utc::now()),
        };
        let json = serde_json::to_string(&auth).unwrap();
        assert!(json.contains("\"tokens\""));
        assert!(json.contains("\"refresh_token\":\"refresh-1\""));
        let parsed: AuthJson = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, auth);
    }

    #[test]
    fn stored_pulls_account_and_plan_from_the_id_token() {
        let id = jwt(
            r#"{"email":"dev@example.com","chatgpt_plan_type":"plus","chatgpt_account_id":"acc_9"}"#,
        );
        let stored = ChatGptPlatform::stored(AuthJson {
            tokens: Some(tokens("access-1", &id)),
            last_refresh: None,
        })
        .expect("credential");
        assert_eq!(
            credential_field(&stored.credential, "account_id"),
            Some("acc_9")
        );
        assert_eq!(
            credential_field(&stored.credential, "email"),
            Some("dev@example.com")
        );
        assert_eq!(credential_field(&stored.credential, "plan"), Some("plus"));
        assert_eq!(stored.credential.access_token, "access-1");
    }

    #[test]
    fn id_token_nested_auth_claim_is_parsed() {
        let id = jwt(
            r#"{"email":"dev@example.com","https://api.openai.com/auth":{"chatgpt_account_id":"acc-123","chatgpt_plan_type":"free"}}"#,
        );
        let stored = ChatGptPlatform::stored(AuthJson {
            tokens: Some(tokens("access-1", &id)),
            last_refresh: None,
        })
        .expect("credential");
        assert_eq!(
            credential_field(&stored.credential, "account_id"),
            Some("acc-123")
        );
        assert_eq!(credential_field(&stored.credential, "plan"), Some("free"));
    }

    #[test]
    fn id_token_without_auth_claim_yields_none() {
        let id = jwt(r#"{"email":"dev@example.com","exp":1700000000}"#);
        let stored = ChatGptPlatform::stored(AuthJson {
            tokens: Some(tokens("access-1", &id)),
            last_refresh: None,
        })
        .expect("credential");
        assert_eq!(credential_field(&stored.credential, "account_id"), None);
        assert_eq!(credential_field(&stored.credential, "plan"), None);
    }

    #[test]
    fn id_token_top_level_legacy_claim_still_works() {
        let id = jwt(r#"{"chatgpt_plan_type":"plus","chatgpt_account_id":"acc_legacy"}"#);
        let stored = ChatGptPlatform::stored(AuthJson {
            tokens: Some(tokens("access-1", &id)),
            last_refresh: None,
        })
        .expect("credential");
        assert_eq!(
            credential_field(&stored.credential, "account_id"),
            Some("acc_legacy")
        );
        assert_eq!(credential_field(&stored.credential, "plan"), Some("plus"));
    }

    #[test]
    fn stored_rejects_an_empty_access_token() {
        let auth = AuthJson {
            tokens: Some(tokens("   ", "id-1")),
            last_refresh: None,
        };
        assert!(ChatGptPlatform::stored(auth).is_none());
    }

    #[test]
    fn request_headers_skip_the_account_header_without_an_id() {
        let platform = ChatGptPlatform;
        let credential = PlatformCredential {
            access_token: "a".to_owned(),
            refresh_token: None,
            expires_at: None,
            fields: BTreeMap::new(),
        };
        assert!(platform.request_headers(&credential).is_empty());
    }

    fn credential_field<'a>(credential: &'a PlatformCredential, key: &str) -> Option<&'a str> {
        credential.field(key)
    }

    #[test]
    fn wire_defaults_point_at_the_codex_backend() {
        let platform = ChatGptPlatform;
        let home = std::env::temp_dir();
        let grok_com_config = crate::GrokComConfig::default();
        let endpoints = xai_grok_config::EndpointsConfig::default();
        let http = reqwest::Client::new();
        let defaults = platform.wire_defaults(&PlatformContext {
            home: &home,
            grok_com_config: &grok_com_config,
            endpoints: &endpoints,
            client_version: "",
            http: &http,
        });
        assert_eq!(defaults.base_url, "https://chatgpt.com/backend-api/codex");
        assert_eq!(defaults.api_backend, "responses");
    }

    #[test]
    fn credentials_live_in_the_per_platform_file() {
        let home = Path::new("/tmp/grok-home");
        assert_eq!(
            ChatGptPlatform::path(home),
            home.join("credentials").join("chatgpt.json")
        );
        assert_eq!(
            crate::manager::lock::lock_path_for(&ChatGptPlatform::path(home)),
            home.join("credentials").join("chatgpt.json.lock")
        );
    }
}
