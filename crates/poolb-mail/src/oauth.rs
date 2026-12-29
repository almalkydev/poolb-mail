//! OAuth2 PKCE (RFC 7636 S256) + RFC 8252 ephemeral loopback callback server
//! (`127.0.0.1:0`), constant-time CSRF `state` verification, token vault storage,
//! and automatic proactive token refresh.
//!
//! Zero hardcoded Bloop OAuth client IDs or secrets. All client IDs are user-supplied.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::header::{CONTENT_SECURITY_POLICY, HOST, REFERRER_POLICY};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64_STD, URL_SAFE_NO_PAD};
use poolb_core::crypto::constant_time_token_eq;
use poolb_core::secrets::{SecretScope, SecretVault};
use poolb_core::{AccountId, MailProvider, PoolbError, PoolbResult, TimestampMs, now_ms};
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, oneshot};
use url::Url;
use zeroize::Zeroizing;

use crate::providers::OAuthProviderEndpoints;
use crate::tls::{SsrfPolicy, build_ssrf_pinned_client};

/// Default hard timeout for the user to complete browser OAuth2 consent (120 seconds).
pub const DEFAULT_OAUTH_TIMEOUT: Duration = Duration::from_secs(120);

/// Proactive token refresh skew: refresh when access token has <= 5 minutes remaining.
pub const TOKEN_REFRESH_SKEW_MS: i64 = 5 * 60 * 1000;

/// Compact JSON-serialized OAuth2 token bundle persisted in `SecretVault`
/// under `SecretScope::OAuthTokens` (kept compact to fit Win32 CredMgr 2560-byte cap).
#[derive(Clone, Serialize, Deserialize)]
pub struct StoredOAuthTokens {
    #[serde(rename = "at")]
    pub access_token: String,
    #[serde(rename = "rt", skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(rename = "exp")]
    pub expires_at_ms: TimestampMs,
    #[serde(rename = "sc", skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(rename = "cid")]
    pub client_id: String,
    #[serde(rename = "tu")]
    pub token_url: String,
    /// Ephemeral OIDC ID token returned during initial code exchange (never persisted to CredMgr).
    #[serde(skip)]
    pub id_token: Option<String>,
}

impl std::fmt::Debug for StoredOAuthTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredOAuthTokens")
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at_ms", &self.expires_at_ms)
            .field("client_id", &self.client_id)
            .field("token_url", &self.token_url)
            .finish()
    }
}

impl StoredOAuthTokens {
    /// Returns `true` if the access token is expired or within the proactive refresh skew window.
    #[must_use]
    pub fn needs_refresh(&self, current_ms: TimestampMs) -> bool {
        current_ms + TOKEN_REFRESH_SKEW_MS >= self.expires_at_ms
    }

    #[must_use]
    pub fn access_token_secret(&self) -> SecretString {
        SecretString::from(self.access_token.clone())
    }
}

/// Cryptographically random PKCE S256 verifier/challenge pair and 256-bit CSRF state.
#[derive(Clone)]
pub struct PkceChallenge {
    pub state: Zeroizing<String>,
    pub code_verifier: Zeroizing<String>,
    pub code_challenge: String,
}

impl std::fmt::Debug for PkceChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PkceChallenge")
            .field("state", &"[REDACTED]")
            .field("code_verifier", &"[REDACTED]")
            .field("code_challenge", &self.code_challenge)
            .finish()
    }
}

impl PkceChallenge {
    /// Generates a fresh 256-bit CSRF `state` and 256-bit RFC 7636 PKCE `S256` verifier/challenge.
    pub fn generate() -> PoolbResult<Self> {
        let rng = SystemRandom::new();
        let mut state_bytes = Zeroizing::new([0u8; 32]);
        let mut verifier_bytes = Zeroizing::new([0u8; 32]);
        rng.fill(state_bytes.as_mut())
            .map_err(|_| PoolbError::Crypto("OS CSPRNG failure generating OAuth state".into()))?;
        rng.fill(verifier_bytes.as_mut())
            .map_err(|_| PoolbError::Crypto("OS CSPRNG failure generating PKCE verifier".into()))?;

        let state = Zeroizing::new(URL_SAFE_NO_PAD.encode(*state_bytes));
        let code_verifier = Zeroizing::new(URL_SAFE_NO_PAD.encode(*verifier_bytes));
        let challenge_digest = digest(&SHA256, code_verifier.as_bytes());
        let code_challenge = URL_SAFE_NO_PAD.encode(challenge_digest.as_ref());

        Ok(Self {
            state,
            code_verifier,
            code_challenge,
        })
    }
}

/// Parameters required to initiate an OAuth2 PKCE loopback authorization flow.
#[derive(Debug, Clone)]
pub struct OAuthFlowConfig {
    pub provider: MailProvider,
    pub client_id: String,
    pub endpoints: OAuthProviderEndpoints,
    pub login_hint: Option<String>,
    pub scopes: Vec<String>,
    pub timeout: Duration,
    pub ssrf_policy: SsrfPolicy,
}

impl OAuthFlowConfig {
    #[must_use]
    pub fn new(
        provider: MailProvider,
        client_id: impl Into<String>,
        endpoints: OAuthProviderEndpoints,
    ) -> Self {
        let scopes = endpoints.default_scopes.clone();
        Self {
            provider,
            client_id: client_id.into(),
            endpoints,
            login_hint: None,
            scopes,
            timeout: DEFAULT_OAUTH_TIMEOUT,
            ssrf_policy: SsrfPolicy::Strict,
        }
    }
}

/// Callback result captured from the ephemeral `127.0.0.1:0` redirect listener.
#[derive(Clone)]
pub struct OAuthCallbackResult {
    pub code: Zeroizing<String>,
    pub state_verified: bool,
}

impl std::fmt::Debug for OAuthCallbackResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthCallbackResult")
            .field("code", &"[REDACTED]")
            .field("state_verified", &self.state_verified)
            .finish()
    }
}

struct LoopbackState {
    expected_state: Zeroizing<String>,
    tx: Mutex<Option<oneshot::Sender<PoolbResult<OAuthCallbackResult>>>>,
}

/// Ephemeral RFC 8252 loopback HTTP callback server bound strictly to `127.0.0.1:0`.
pub struct OAuthLoopbackServer {
    pub local_addr: SocketAddr,
    pub redirect_uri: String,
    pub auth_url: String,
    pub pkce: PkceChallenge,
    config: OAuthFlowConfig,
    rx: oneshot::Receiver<PoolbResult<OAuthCallbackResult>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    server_handle: tokio::task::JoinHandle<()>,
}

impl OAuthLoopbackServer {
    /// Binds `127.0.0.1:0`, generates PKCE S256 + 256-bit `state`, builds the authorization URL,
    /// and starts serving `/callback` until either a valid callback arrives or timeout expires.
    pub async fn start(config: OAuthFlowConfig) -> PoolbResult<Self> {
        if config.client_id.trim().is_empty() {
            return Err(PoolbError::InvalidInput(
                "OAuth2 client_id cannot be empty".to_string(),
            ));
        }

        let pkce = PkceChallenge::generate()?;
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let listener = TcpListener::bind(bind_addr).await.map_err(|e| {
            PoolbError::Network(format!("failed to bind OAuth loopback listener: {e}"))
        })?;
        let local_addr = listener.local_addr().map_err(|e| {
            PoolbError::Network(format!("failed to inspect OAuth loopback port: {e}"))
        })?;

        let redirect_uri = format!("http://127.0.0.1:{}/callback", local_addr.port());
        let auth_url = build_authorize_url(&config, &redirect_uri, &pkce)?;

        let (tx, rx) = oneshot::channel();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let state = Arc::new(LoopbackState {
            expected_state: pkce.state.clone(),
            tx: Mutex::new(Some(tx)),
        });

        let app = Router::new()
            .route("/callback", get(handle_oauth_callback))
            .route("/", get(handle_oauth_callback))
            .with_state(state);

        let server_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                })
                .await;
        });

        Ok(Self {
            local_addr,
            redirect_uri,
            auth_url,
            pkce,
            config,
            rx,
            shutdown_tx: Some(shutdown_tx),
            server_handle,
        })
    }

    /// Waits up to `config.timeout` (default 120s) for the loopback OAuth callback, shuts down
    /// the ephemeral server immediately, and returns the verified authorization code.
    pub async fn wait_for_callback(mut self) -> PoolbResult<OAuthCallbackResult> {
        let result = match tokio::time::timeout(self.config.timeout, &mut self.rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(PoolbError::Cancelled),
            Err(_) => Err(PoolbError::Timeout(format!(
                "OAuth2 sign-in timed out after {} seconds",
                self.config.timeout.as_secs()
            ))),
        };
        self.shutdown().await;
        result
    }

    /// Waits for the browser callback AND exchanges the authorization code + PKCE `code_verifier`
    /// with the provider's token endpoint, returning a `StoredOAuthTokens` ready for `SecretVault`.
    pub async fn complete_and_exchange(self) -> PoolbResult<StoredOAuthTokens> {
        let config = self.config.clone();
        let redirect_uri = self.redirect_uri.clone();
        let verifier = self.pkce.code_verifier.clone();
        let callback = self.wait_for_callback().await?;

        exchange_authorization_code(&config, &redirect_uri, &callback.code, &verifier).await
    }

    async fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.server_handle).await;
    }
}

impl Drop for OAuthLoopbackServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self.server_handle.abort();
    }
}

fn build_authorize_url(
    config: &OAuthFlowConfig,
    redirect_uri: &str,
    pkce: &PkceChallenge,
) -> PoolbResult<String> {
    let mut url = Url::parse(&config.endpoints.authorize_url)
        .map_err(|e| PoolbError::InvalidInput(format!("invalid authorize URL: {e}")))?;
    if config.ssrf_policy == SsrfPolicy::Strict {
        poolb_core::ssrf::validate_outbound_url(url.as_str(), true)?;
    } else if !matches!(url.scheme(), "http" | "https") {
        return Err(PoolbError::InvalidInput(
            "OAuth authorize URL must use http(s)".to_string(),
        ));
    }

    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("client_id", config.client_id.trim());
        pairs.append_pair("response_type", "code");
        pairs.append_pair("redirect_uri", redirect_uri);
        pairs.append_pair("scope", &config.scopes.join(" "));
        pairs.append_pair("state", &pkce.state);
        pairs.append_pair("code_challenge", &pkce.code_challenge);
        pairs.append_pair("code_challenge_method", "S256");

        match config.provider {
            MailProvider::Gmail => {
                pairs.append_pair("access_type", "offline");
                pairs.append_pair("prompt", "consent");
            }
            MailProvider::Outlook => {
                pairs.append_pair("prompt", "select_account");
            }
            _ => {}
        }

        if let Some(hint) = config.login_hint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            pairs.append_pair("login_hint", hint);
        }
    }

    Ok(url.to_string())
}

fn is_loopback_host_header(raw: &str) -> bool {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix("[::1]") {
        return rest.is_empty() || rest.strip_prefix(':').is_some_and(|p| p.parse::<u16>().is_ok());
    }
    let host_only = match trimmed.split_once(':') {
        Some((h, port)) => {
            if port.parse::<u16>().is_err() {
                return false;
            }
            h
        }
        None => trimmed.as_str(),
    };
    matches!(host_only, "127.0.0.1" | "localhost")
}

async fn handle_oauth_callback(
    State(state): State<Arc<LoopbackState>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    if let Some(host_hdr) = headers.get(HOST)
        && !host_hdr.to_str().ok().is_some_and(is_loopback_host_header)
    {
        return (StatusCode::FORBIDDEN, "Forbidden host").into_response();
    }
    let (status, html, outcome) = if let Some(err) = params.get("error") {
        let desc = params
            .get("error_description")
            .cloned()
            .unwrap_or_else(|| err.clone());
        (
            StatusCode::BAD_REQUEST,
            completion_html(
                "Sign-in cancelled",
                "Authentication was not completed. You may close this browser tab and return to Poolb Mail.",
                false,
            ),
            Err(PoolbError::Unauthorized(format!("OAuth2 error: {desc}"))),
        )
    } else {
        let provided_state = params.get("state").map(String::as_str).unwrap_or("");
        let code = params.get("code").map(String::as_str).unwrap_or("");

        // Constant-time CSRF state check prevents timing side-channel leaks.
        if !constant_time_token_eq(&state.expected_state, provided_state) {
            (
                StatusCode::FORBIDDEN,
                completion_html(
                    "Security check failed",
                    "The sign-in state token did not match. Please restart sign-in from Poolb Mail.",
                    false,
                ),
                Err(PoolbError::Unauthorized(
                    "OAuth2 state parameter mismatch".to_string(),
                )),
            )
        } else if code.is_empty() {
            (
                StatusCode::BAD_REQUEST,
                completion_html(
                    "Missing authorization code",
                    "No authorization code was returned by the provider. Please try again from Poolb Mail.",
                    false,
                ),
                Err(PoolbError::Protocol(
                    "OAuth2 callback missing authorization code".to_string(),
                )),
            )
        } else {
            (
                StatusCode::OK,
                completion_html(
                    "Signed in to Poolb Mail",
                    "Authentication succeeded. You can safely close this tab and return to Poolb Mail.",
                    true,
                ),
                Ok(OAuthCallbackResult {
                    code: Zeroizing::new(code.to_string()),
                    state_verified: true,
                }),
            )
        }
    };

    if let Some(tx) = state.tx.lock().await.take() {
        let _ = tx.send(outcome);
    }

    let mut resp = (status, Html(html)).into_response();
    resp.headers_mut().insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'"),
    );
    resp.headers_mut()
        .insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    resp
}

fn completion_html(heading: &str, body: &str, ok: bool) -> String {
    let accent = if ok { "#30D158" } else { "#FF453A" };
    let symbol = if ok { "&#10003;" } else { "&#10007;" };
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Poolb Mail</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0A0A0A;color:#F5F5F7;font:15px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif}}.card{{max-width:420px;padding:28px 32px;border-radius:14px;background:#1A1A1A;border:1px solid #2C2C2E;text-align:center}}.badge{{width:44px;height:44px;margin:0 auto 14px;border-radius:50%;display:grid;place-items:center;font-size:22px;font-weight:700;color:#0A0A0A;background:{accent}}}h1{{margin:0 0 8px;font-size:19px}}p{{margin:0;color:#AEAEB2}}</style></head><body><main class="card"><div class="badge">{symbol}</div><h1>{heading}</h1><p>{body}</p></main></body></html>"#
    )
}

#[derive(Deserialize)]
struct TokenEndpointResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
}

/// Exchanges an OAuth2 authorization code + PKCE `code_verifier` for tokens via SSRF-pinned HTTPS.
pub async fn exchange_authorization_code(
    config: &OAuthFlowConfig,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> PoolbResult<StoredOAuthTokens> {
    let (url, client) = build_ssrf_pinned_client(
        &config.endpoints.token_url,
        true,
        Duration::from_secs(30),
        config.ssrf_policy,
    )
    .await?;

    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", config.client_id.trim()),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", code_verifier),
    ];

    let encoded_form: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();

    let resp = client
        .post(url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(encoded_form)
        .send()
        .await
        .map_err(|e| PoolbError::Network(format!("OAuth2 token exchange request failed: {e}")))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(PoolbError::Unauthorized(format!(
            "OAuth2 token exchange rejected with HTTP {}",
            status.as_u16()
        )));
    }

    let body: TokenEndpointResponse = resp
        .json()
        .await
        .map_err(|e| PoolbError::Protocol(format!("invalid OAuth2 token JSON: {e}")))?;

    let expires_in_secs = body.expires_in.unwrap_or(3600).max(60);
    Ok(StoredOAuthTokens {
        access_token: body.access_token,
        refresh_token: body.refresh_token,
        expires_at_ms: now_ms() + expires_in_secs * 1000,
        scope: body.scope,
        client_id: config.client_id.clone(),
        token_url: config.endpoints.token_url.clone(),
        id_token: body.id_token,
    })
}

/// Refreshes an expired or soon-to-expire `StoredOAuthTokens` using its `refresh_token`.
pub async fn refresh_oauth_tokens(
    existing: &StoredOAuthTokens,
    ssrf_policy: SsrfPolicy,
) -> PoolbResult<StoredOAuthTokens> {
    let refresh_token = existing.refresh_token.as_deref().ok_or_else(|| {
        PoolbError::Unauthorized("OAuth2 refresh token unavailable; re-authentication required".into())
    })?;

    let (url, client) = build_ssrf_pinned_client(
        &existing.token_url,
        true,
        Duration::from_secs(30),
        ssrf_policy,
    )
    .await?;

    let form = [
        ("grant_type", "refresh_token"),
        ("client_id", existing.client_id.trim()),
        ("refresh_token", refresh_token),
    ];

    let encoded_form: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();

    let resp = client
        .post(url)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(encoded_form)
        .send()
        .await
        .map_err(|e| PoolbError::Network(format!("OAuth2 refresh request failed: {e}")))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(PoolbError::Unauthorized(format!(
            "OAuth2 token refresh rejected with HTTP {}",
            status.as_u16()
        )));
    }

    let body: TokenEndpointResponse = resp
        .json()
        .await
        .map_err(|e| PoolbError::Protocol(format!("invalid OAuth2 refresh JSON: {e}")))?;

    let expires_in_secs = body.expires_in.unwrap_or(3600).max(60);
    Ok(StoredOAuthTokens {
        access_token: body.access_token,
        // Preserve existing refresh token if provider does not rotate it.
        refresh_token: body.refresh_token.or_else(|| existing.refresh_token.clone()),
        expires_at_ms: now_ms() + expires_in_secs * 1000,
        scope: body.scope.or_else(|| existing.scope.clone()),
        client_id: existing.client_id.clone(),
        token_url: existing.token_url.clone(),
        id_token: body.id_token,
    })
}

/// Manages OAuth2 token persistence in `SecretVault` and proactive automatic refresh.
#[derive(Clone)]
pub struct OAuthTokenManager {
    vault: Arc<dyn SecretVault>,
    ssrf_policy: SsrfPolicy,
}

impl OAuthTokenManager {
    #[must_use]
    pub fn new(vault: Arc<dyn SecretVault>) -> Self {
        Self {
            vault,
            ssrf_policy: SsrfPolicy::Strict,
        }
    }

    #[must_use]
    pub fn with_ssrf_policy(vault: Arc<dyn SecretVault>, ssrf_policy: SsrfPolicy) -> Self {
        Self { vault, ssrf_policy }
    }

    /// Saves tokens compactly into `SecretVault` under `SecretScope::OAuthTokens`.
    pub async fn store_tokens(
        &self,
        account_id: &AccountId,
        tokens: &StoredOAuthTokens,
    ) -> PoolbResult<()> {
        let json = serde_json::to_string(tokens)?;
        self.vault
            .set_secret(
                &SecretScope::OAuthTokens,
                account_id,
                SecretString::from(json),
            )
            .await
    }

    /// Loads stored tokens from `SecretVault`.
    pub async fn load_tokens(
        &self,
        account_id: &AccountId,
    ) -> PoolbResult<Option<StoredOAuthTokens>> {
        let Some(raw) = self
            .vault
            .get_secret(&SecretScope::OAuthTokens, account_id)
            .await?
        else {
            return Ok(None);
        };
        let parsed: StoredOAuthTokens = serde_json::from_str(raw.expose_secret())
            .map_err(|e| PoolbError::SecretVault(format!("corrupted stored OAuth tokens: {e}")))?;
        Ok(Some(parsed))
    }

    /// Returns a fresh access token, automatically refreshing and updating `SecretVault`
    /// if the cached token is expired or within 5 minutes of expiry.
    pub async fn get_valid_access_token(&self, account_id: &AccountId) -> PoolbResult<SecretString> {
        let current = self.load_tokens(account_id).await?.ok_or_else(|| {
            PoolbError::Unauthorized(format!("no OAuth2 tokens stored for account {account_id}"))
        })?;

        if !current.needs_refresh(now_ms()) {
            return Ok(current.access_token_secret());
        }

        let refreshed = refresh_oauth_tokens(&current, self.ssrf_policy).await?;
        self.store_tokens(account_id, &refreshed).await?;
        Ok(refreshed.access_token_secret())
    }

    /// Deletes stored OAuth tokens for an account.
    pub async fn delete_tokens(&self, account_id: &AccountId) -> PoolbResult<()> {
        self.vault
            .delete_secret(&SecretScope::OAuthTokens, account_id)
            .await
    }
}

/// Formats the raw XOAUTH2 SASL response bytes (`user=<email>\x01auth=Bearer <token>\x01\x01`).
#[must_use]
pub fn format_xoauth2_sasl_bytes(email: &str, access_token: &str) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(format!("user={email}\x01auth=Bearer {access_token}\x01\x01").into_bytes())
}

/// Formats the base64-encoded XOAUTH2 SASL initial response for IMAP/SMTP wire transport.
#[must_use]
pub fn format_xoauth2_sasl_base64(email: &str, access_token: &str) -> Zeroizing<String> {
    let raw = format_xoauth2_sasl_bytes(email, access_token);
    Zeroizing::new(BASE64_STD.encode(raw.as_slice()))
}
