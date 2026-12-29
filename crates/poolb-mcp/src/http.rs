//! Hardened Loopback-Only Streamable HTTP MCP Transport (`127.0.0.1:<port>/mcp`).
//!
//! Security guarantees:
//! - Hard-binds EXCLUSIVELY to `127.0.0.1:<port>` (`LoopbackBindConfig` rejects non-loopback hosts).
//! - Validates `Host` header (rejects DNS rebinding with HTTP `403` + `DeniedOrigin` audit).
//! - Validates `Origin` header (rejects non-loopback browser origins with HTTP `403` + `DeniedOrigin` audit).
//! - Verifies `Authorization: Bearer <token>` via `poolb_core::crypto::constant_time_token_eq`
//!   against `SecretVault` (`McpBearerToken` or `CliBearerToken`), returning HTTP `401` + `DeniedAuth` audit.
//! - Enforces 40 MiB body limit, `POST` / `DELETE` / `405 Allow: POST, DELETE`.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use secrecy::ExposeSecret;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use url::Url;

use poolb_core::crypto::constant_time_token_eq;
use poolb_core::{McpAuditDecision, McpAuditSource, PoolbError, PoolbResult, SecretScope, SecretVault};

use crate::server::{
    JsonRpcDispatchResult, McpDispatcher, McpRequestContext, PREFERRED_PROTOCOL_VERSION,
};

/// Default loopback MCP port (`127.0.0.1:47800`).
pub const DEFAULT_MCP_PORT: u16 = 47800;
/// Maximum HTTP body size (40 MiB per `spec-ai.md` Section 7.1).
pub const MAX_MCP_BODY_BYTES: usize = 40 * 1024 * 1024;
/// Maximum failed bearer-auth attempts allowed per 60-second sliding window.
const AUTH_FAILURE_LIMIT: usize = 15;
const AUTH_FAILURE_WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
struct AuthFailureLimiter {
    failures: Mutex<VecDeque<Instant>>,
}

impl AuthFailureLimiter {
    fn is_limited(&self) -> bool {
        let now = Instant::now();
        let Ok(mut guard) = self.failures.lock() else {
            return false;
        };
        while let Some(&front) = guard.front() {
            if now.duration_since(front) > AUTH_FAILURE_WINDOW {
                guard.pop_front();
            } else {
                break;
            }
        }
        guard.len() >= AUTH_FAILURE_LIMIT
    }

    fn record_failure(&self) {
        let now = Instant::now();
        if let Ok(mut guard) = self.failures.lock() {
            while let Some(&front) = guard.front() {
                if now.duration_since(front) > AUTH_FAILURE_WINDOW {
                    guard.pop_front();
                } else {
                    break;
                }
            }
            guard.push_back(now);
        }
    }
}

/// Type-safe loopback-only bind configuration. Non-loopback hosts are rejected at construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopbackBindConfig {
    port: u16,
}

impl LoopbackBindConfig {
    /// Validates that `host` is strictly loopback (`127.0.0.1` or `localhost`) and builds a
    /// `LoopbackBindConfig`. Rejects `0.0.0.0`, `::`, LAN IPs, and external hostnames!
    pub fn try_new(host: &str, port: u16) -> PoolbResult<Self> {
        let trimmed = host.trim().to_ascii_lowercase();
        if trimmed != "127.0.0.1" && trimmed != "localhost" {
            return Err(PoolbError::PermissionDenied(format!(
                "MCP HTTP server must bind exclusively to 127.0.0.1 (rejected host '{host}')"
            )));
        }
        Ok(Self { port })
    }

    /// Creates a loopback config for `127.0.0.1:<port>`.
    #[must_use]
    pub const fn loopback(port: u16) -> Self {
        Self { port }
    }

    #[must_use]
    pub const fn port(self) -> u16 {
        self.port
    }

    #[must_use]
    pub const fn socket_addr(self) -> SocketAddr {
        SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), self.port)
    }
}

/// Handle to a running loopback MCP HTTP server. Dropping or calling `shutdown()` stops it cleanly.
pub struct McpHttpHandle {
    pub local_addr: SocketAddr,
    pub endpoint_url: String,
    shutdown: CancellationToken,
    join: Option<tokio::task::JoinHandle<()>>,
}

impl McpHttpHandle {
    /// Signals graceful shutdown and awaits server exit.
    pub async fn shutdown(mut self) {
        self.shutdown.cancel();
        if let Some(j) = self.join.take() {
            let _ = j.await;
        }
    }
}

impl Drop for McpHttpHandle {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

#[derive(Clone)]
struct HttpState {
    dispatcher: Arc<McpDispatcher>,
    secrets: Arc<dyn SecretVault>,
    auth_limiter: Arc<AuthFailureLimiter>,
}

/// Builds the hardened `axum::Router` for `/mcp` and `/mcp/`.
pub fn build_mcp_router(
    dispatcher: Arc<McpDispatcher>,
    secrets: Arc<dyn SecretVault>,
) -> Router {
    let state = HttpState {
        dispatcher,
        secrets,
        auth_limiter: Arc::new(AuthFailureLimiter::default()),
    };
    Router::new()
        .route("/mcp", any(handle_mcp_http))
        .route("/mcp/", any(handle_mcp_http))
        .layer(DefaultBodyLimit::max(MAX_MCP_BODY_BYTES))
        .with_state(state)
}

/// Binds strictly to `127.0.0.1:<port>` and starts serving the Streamable HTTP MCP endpoint.
pub async fn start_mcp_http_server(
    config: LoopbackBindConfig,
    dispatcher: Arc<McpDispatcher>,
    secrets: Arc<dyn SecretVault>,
) -> PoolbResult<McpHttpHandle> {
    let addr = config.socket_addr();
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|e| PoolbError::Network(format!("failed to bind MCP HTTP on {addr}: {e}")))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| PoolbError::Network(e.to_string()))?;

    let router = build_mcp_router(dispatcher, secrets);
    let shutdown = CancellationToken::new();
    let shutdown_clone = shutdown.clone();

    let join = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                shutdown_clone.cancelled().await;
            })
            .await;
    });

    Ok(McpHttpHandle {
        local_addr,
        endpoint_url: format!("http://127.0.0.1:{}/mcp", local_addr.port()),
        shutdown,
        join: Some(join),
    })
}

async fn handle_mcp_http(
    State(state): State<HttpState>,
    method: Method,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let client_name = headers
        .get("x-poolb-client")
        .or_else(|| headers.get(header::USER_AGENT))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("mcp-http-client")
        .chars()
        .take(80)
        .collect::<String>();

    // 1. Strict Host header validation (anti-DNS-rebinding): require present, valid UTF-8,
    //    strictly loopback Host header on every request.
    let host_ok = match headers.get(header::HOST) {
        Some(raw) => raw.to_str().ok().is_some_and(is_allowed_loopback_host),
        None => false,
    };
    if !host_ok {
        let host_desc = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("<missing-or-invalid>");
        state
            .dispatcher
            .record_audit(
                &McpRequestContext {
                    source: McpAuditSource::McpHttp,
                    client_name,
                },
                "http_host_check",
                &format!("rejected Host: {host_desc}"),
                McpAuditDecision::DeniedOrigin,
                0,
            )
            .await;
        return (StatusCode::FORBIDDEN, "Forbidden host").into_response();
    }

    // 2. Strict Origin header validation (anti-CSRF / anti-DNS-rebinding): reject non-UTF8,
    //    `Origin: null` (sandboxed iframes), and any non-loopback origin.
    if let Some(raw_origin) = headers.get(header::ORIGIN) {
        let origin_ok = raw_origin.to_str().ok().is_some_and(is_allowed_origin);
        if !origin_ok {
            let origin_desc = raw_origin.to_str().unwrap_or("<non-utf8>");
            state
                .dispatcher
                .record_audit(
                    &McpRequestContext {
                        source: McpAuditSource::McpHttp,
                        client_name,
                    },
                    "http_origin_check",
                    &format!("rejected Origin: {origin_desc}"),
                    McpAuditDecision::DeniedOrigin,
                    0,
                )
                .await;
            return (StatusCode::FORBIDDEN, "Forbidden origin").into_response();
        }
    }

    // 3. Sliding-window rate limiting + constant-time Bearer token verification
    if state.auth_limiter.is_limited() {
        state
            .dispatcher
            .record_audit(
                &McpRequestContext {
                    source: McpAuditSource::McpHttp,
                    client_name,
                },
                "http_bearer_auth",
                "rate-limited after repeated authentication failures",
                McpAuditDecision::DeniedAuth,
                0,
            )
            .await;
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, "60")],
            "Too Many Requests",
        )
            .into_response();
    }

    let auth_source = match authenticate_bearer(&headers, &state.secrets).await {
        Some(src) => src,
        None => {
            state.auth_limiter.record_failure();
            state
                .dispatcher
                .record_audit(
                    &McpRequestContext {
                        source: McpAuditSource::McpHttp,
                        client_name,
                    },
                    "http_bearer_auth",
                    "missing or invalid bearer token",
                    McpAuditDecision::DeniedAuth,
                    0,
                )
                .await;
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer realm=\"poolb-mcp\"")],
                "Unauthorized",
            )
                .into_response();
        }
    };

    // 4. HTTP method routing: POST, DELETE, else 405 Method Not Allowed
    match method {
        Method::DELETE => StatusCode::NO_CONTENT.into_response(),
        Method::POST => {
            let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": { "code": -32700, "message": "Parse error: invalid JSON" }
                    })),
                )
                    .into_response();
            };

            let ctx = McpRequestContext {
                source: auth_source,
                client_name,
            };
            match state.dispatcher.dispatch(payload, &ctx).await {
                JsonRpcDispatchResult::AcceptedNotification => {
                    StatusCode::ACCEPTED.into_response()
                }
                JsonRpcDispatchResult::Response(resp_val) => {
                    let mut resp = (StatusCode::OK, axum::Json(resp_val)).into_response();
                    if let Ok(hv) = HeaderValue::from_str(PREFERRED_PROTOCOL_VERSION) {
                        resp.headers_mut().insert("mcp-protocol-version", hv);
                    }
                    resp
                }
            }
        }
        _ => (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "POST, DELETE")],
            "Method Not Allowed",
        )
            .into_response(),
    }
}

/// Validates that a `Host` header refers strictly to `127.0.0.1`, `localhost`, or `[::1]`
/// (with optional `:port`).
#[must_use]
pub fn is_allowed_loopback_host(raw_host: &str) -> bool {
    let trimmed = raw_host.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix("[::1]") {
        return rest.is_empty()
            || rest
                .strip_prefix(':')
                .is_some_and(|p| p.parse::<u16>().is_ok());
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

/// Validates that an `Origin` header is either empty (non-browser client) or parses to a
/// loopback `http`/`https` host (`localhost`, `127.0.0.1`, `[::1]`).
///
/// Explicitly REJECTS `Origin: null` because any malicious web page can synthesize `Origin: null`
/// via `<iframe sandbox="allow-scripts">`.
#[must_use]
pub fn is_allowed_origin(raw_origin: &str) -> bool {
    let trimmed = raw_origin.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1" | "[::1]"
    )
}

async fn authenticate_bearer(
    headers: &HeaderMap,
    secrets: &Arc<dyn SecretVault>,
) -> Option<McpAuditSource> {
    let auth = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let provided = auth.strip_prefix("Bearer ")?.trim();
    if provided.is_empty() {
        return None;
    }

    if let Ok(Some(mcp_tok)) = secrets
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await
        && constant_time_token_eq(mcp_tok.expose_secret(), provided)
    {
        return Some(McpAuditSource::McpHttp);
    }

    if let Ok(Some(cli_tok)) = secrets
        .get_secret(&SecretScope::CliBearerToken, "default")
        .await
        && constant_time_token_eq(cli_tok.expose_secret(), provided)
    {
        return Some(McpAuditSource::Cli);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_bind_config_rejects_non_loopback_hosts() {
        assert!(LoopbackBindConfig::try_new("127.0.0.1", 47800).is_ok());
        assert!(LoopbackBindConfig::try_new("localhost", 47800).is_ok());
        assert!(LoopbackBindConfig::try_new("0.0.0.0", 47800).is_err());
        assert!(LoopbackBindConfig::try_new("::", 47800).is_err());
        assert!(LoopbackBindConfig::try_new("192.168.1.10", 47800).is_err());
        assert!(LoopbackBindConfig::try_new("evil.example.com", 47800).is_err());
    }

    #[test]
    fn host_and_origin_validation_blocks_dns_rebinding() {
        assert!(is_allowed_loopback_host("127.0.0.1:47800"));
        assert!(is_allowed_loopback_host("localhost:47800"));
        assert!(is_allowed_loopback_host("[::1]:47800"));
        assert!(!is_allowed_loopback_host("127.0.0.1.evil.com:47800"));
        assert!(!is_allowed_loopback_host("attacker.local:47800"));

        assert!(is_allowed_origin(""));
        assert!(!is_allowed_origin("null"));
        assert!(is_allowed_origin("http://localhost:3000"));
        assert!(is_allowed_origin("http://127.0.0.1:47800"));
        assert!(!is_allowed_origin("https://evil.example"));
        assert!(!is_allowed_origin("http://127.0.0.1.evil.example"));
        assert!(!is_allowed_origin("file://localhost/etc/passwd"));
    }

    #[test]
    fn auth_failure_limiter_blocks_after_threshold() {
        let limiter = AuthFailureLimiter::default();
        for _ in 0..AUTH_FAILURE_LIMIT {
            assert!(!limiter.is_limited());
            limiter.record_failure();
        }
        assert!(limiter.is_limited());
    }
}
