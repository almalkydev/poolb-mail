//! Strict `rustls` (`ring`) + `rustls-platform-verifier` TLS configuration and
//! SSRF-hardened HTTP client construction shared by all `poolb-mail` network adapters.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use poolb_core::ssrf::{validate_outbound_url, validate_resolved_addrs};
use poolb_core::{PoolbError, PoolbResult};
use reqwest::redirect::Policy;
use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::net::lookup_host;
use tokio_rustls::TlsConnector;
use url::Url;

static CRYPTO_INIT: OnceLock<()> = OnceLock::new();

/// Ensures the global `rustls` `ring` crypto provider is installed (idempotent).
#[allow(deprecated)]
pub fn ensure_ring_crypto_provider() {
    CRYPTO_INIT.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Builds a strict TLS 1.2+ `rustls::ClientConfig` backed by `ring` and the OS
/// certificate store via `rustls-platform-verifier`. Never disables verification.
#[allow(deprecated)]
pub fn build_tls_config() -> PoolbResult<ClientConfig> {
    ensure_ring_crypto_provider();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| PoolbError::Network(format!("failed to configure TLS versions: {e}")))?
        .with_platform_verifier()
        .map_err(|e| PoolbError::Network(format!("failed to initialize platform TLS verifier: {e}")))?
        .with_no_client_auth()
        .pipe(Ok)
}

/// Builds a `tokio_rustls::TlsConnector` for implicit TLS and STARTTLS upgrades.
pub fn build_tls_connector() -> PoolbResult<TlsConnector> {
    Ok(TlsConnector::from(Arc::new(build_tls_config()?)))
}

/// Builds a shared HTTP/2-capable `reqwest::Client` using `rustls` (`ring`) +
/// `rustls-platform-verifier`, with redirects disabled by default so callers can
/// validate each redirect hop against SSRF rules.
pub fn build_http_client(timeout: Duration) -> PoolbResult<reqwest::Client> {
    let tls = build_tls_config()?;
    reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .redirect(Policy::none())
        .timeout(timeout)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .user_agent(concat!("PoolbMail/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| PoolbError::Network(format!("failed to build HTTP client: {e}")))
}

/// Policy controlling SSRF checks on outbound HTTP calls.
///
/// Production code MUST always use `SsrfPolicy::Strict`. `AllowLoopbackForTesting`
/// exists solely so loopback mock servers in unit/integration tests can exercise
/// the real HTTP/OAuth/Graph/JMAP/Calendar code paths without hitting the internet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SsrfPolicy {
    #[default]
    Strict,
    AllowLoopbackForTesting,
}

/// Validates an outbound URL, resolves DNS in Rust, verifies all resolved IPs are
/// globally routable (blocking private/loopback/link-local/CGNAT/ULA ranges), and
/// returns a `reqwest::Client` pinned to those exact verified socket addresses to
/// prevent DNS rebinding (TOCTOU) attacks.
pub async fn build_ssrf_pinned_client(
    raw_url: &str,
    require_https: bool,
    timeout: Duration,
    policy: SsrfPolicy,
) -> PoolbResult<(Url, reqwest::Client)> {
    let url = match policy {
        SsrfPolicy::Strict => validate_outbound_url(raw_url, require_https)?,
        SsrfPolicy::AllowLoopbackForTesting => {
            let parsed = Url::parse(raw_url)
                .map_err(|e| PoolbError::InvalidInput(format!("invalid URL: {e}")))?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err(PoolbError::SsrfBlocked(format!(
                    "disallowed URL scheme '{}'",
                    parsed.scheme()
                )));
            }
            parsed
        }
    };

    let host = url
        .host_str()
        .ok_or_else(|| PoolbError::SsrfBlocked("URL missing host".to_string()))?
        .to_string();
    let port = url
        .port_or_known_default()
        .ok_or_else(|| PoolbError::SsrfBlocked("URL missing known port".to_string()))?;

    let resolved: Vec<SocketAddr> = lookup_host((host.as_str(), port))
        .await
        .map_err(|e| PoolbError::Network(format!("DNS lookup failed for {host}: {e}")))?
        .collect();

    if policy == SsrfPolicy::Strict {
        validate_resolved_addrs(&resolved)?;
    } else if resolved.is_empty() {
        return Err(PoolbError::Network(format!(
            "DNS resolution returned no addresses for {host}"
        )));
    }

    let tls = build_tls_config()?;
    let client = reqwest::Client::builder()
        .use_preconfigured_tls(tls)
        .redirect(Policy::none())
        .timeout(timeout)
        .resolve_to_addrs(&host, &resolved)
        .user_agent(concat!("PoolbMail/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| PoolbError::Network(format!("failed to build SSRF-pinned HTTP client: {e}")))?;

    Ok((url, client))
}

trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}

impl<T> Pipe for T {}
