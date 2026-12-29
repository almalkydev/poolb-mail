//! SSRF-hardened remote image proxy (`ImageProxy`, backing `poolb-proxy://`)
//! and bookmark metadata fetcher (`BookmarkFetcher`).
//!
//! Security guarantees:
//! - Every URL and every redirect hop passes `poolb_core::ssrf::validate_outbound_url`,
//!   DNS resolution, and `poolb_core::ssrf::validate_resolved_addrs` with IP pinning
//!   (`resolve_to_addrs`) to prevent DNS-rebinding/SSRF against loopback, RFC 1918,
//!   link-local (`169.254.169.254`), CGNAT, and IPv6 ULA/mapped ranges.
//! - Strips `Referer`, `Cookie`, `Origin`, and client hints.
//! - `ImageProxy` enforces `image/*` MIME type, explicitly blocks `image/svg+xml`,
//!   validates image magic bytes, and caps responses at 15 MiB.
//! - `BookmarkFetcher` caps responses at 200 KiB and extracts `<title>`, excerpt,
//!   and validated favicon URL safely.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use moka::future::Cache;
use poolb_core::{PoolbError, PoolbResult};
use regex::Regex;
use reqwest::header::{ACCEPT, CONTENT_TYPE, LOCATION};
use url::Url;

use crate::mime::is_safe_inline_image_magic;
use crate::tls::{SsrfPolicy, build_ssrf_pinned_client};

/// Maximum allowed remote image response size (15 MiB).
pub const MAX_IMAGE_PROXY_BYTES: usize = 15 * 1024 * 1024;

/// Maximum allowed bookmark HTML fetch size (200 KiB).
pub const MAX_BOOKMARK_FETCH_BYTES: usize = 200 * 1024;

/// Maximum redirect hops followed with full SSRF re-validation on every hop.
pub const MAX_REDIRECT_HOPS: usize = 5;

static RE_HTML_TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("valid title regex"));
static RE_META_DESC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<meta\b[^>]*\b(?:name|property)\s*=\s*["'](?:description|og:description)["'][^>]*\bcontent\s*=\s*["']([^"']+)["']"#,
    )
    .expect("valid meta description regex")
});
static RE_FAVICON_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<link\b[^>]*\brel\s*=\s*["'][^"']*icon[^"']*["'][^>]*\bhref\s*=\s*["']([^"']+)["']"#,
    )
    .expect("valid favicon regex")
});

/// Fetched and validated remote image payload.
#[derive(Debug, Clone)]
pub struct ProxiedImage {
    pub content_type: String,
    pub bytes: Bytes,
}

/// SSRF-hardened remote image proxy with bounded 16 MiB TinyLFU cache.
#[derive(Clone)]
pub struct ImageProxy {
    cache: Cache<String, Arc<ProxiedImage>>,
    ssrf_policy: SsrfPolicy,
    require_https: bool,
    timeout: Duration,
}

impl Default for ImageProxy {
    fn default() -> Self {
        Self::new()
    }
}

impl ImageProxy {
    #[must_use]
    pub fn new() -> Self {
        Self::with_policy(SsrfPolicy::Strict, true)
    }

    #[must_use]
    pub fn with_policy(ssrf_policy: SsrfPolicy, require_https: bool) -> Self {
        let cache = Cache::builder()
            .max_capacity(16 * 1024 * 1024)
            .time_to_idle(Duration::from_secs(30 * 60))
            .weigher(|_k: &String, v: &Arc<ProxiedImage>| {
                u32::try_from(v.bytes.len().max(1)).unwrap_or(u32::MAX)
            })
            .build();
        Self {
            cache,
            ssrf_policy,
            require_https,
            timeout: Duration::from_secs(20),
        }
    }

    /// Fetches a remote image safely through SSRF/DNS-pinning validation, stripping
    /// `Referer`/`Cookie`/`Origin`, enforcing `image/*` (non-SVG) and 15 MiB limit.
    pub async fn fetch_image(&self, raw_url: &str) -> PoolbResult<ProxiedImage> {
        if let Some(hit) = self.cache.get(raw_url).await {
            return Ok((*hit).clone());
        }

        let resp = fetch_with_ssrf_redirects(
            raw_url,
            self.require_https,
            self.timeout,
            self.ssrf_policy,
            "image/avif,image/webp,image/png,image/jpeg,image/gif,*/*;q=0.1",
        )
        .await?;

        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        if !content_type.starts_with("image/") || content_type.contains("svg") {
            return Err(PoolbError::SsrfBlocked(format!(
                "disallowed image proxy content-type '{content_type}'"
            )));
        }

        if let Some(len) = resp.content_length()
            && len as usize > MAX_IMAGE_PROXY_BYTES
        {
            return Err(PoolbError::InvalidInput(format!(
                "remote image exceeds 15 MiB limit ({len} bytes)"
            )));
        }

        let bytes = read_bounded_body(resp, MAX_IMAGE_PROXY_BYTES).await?;
        if !is_safe_inline_image_magic(&bytes, &content_type) {
            return Err(PoolbError::SsrfBlocked(
                "remote image failed raster magic-byte verification".to_string(),
            ));
        }

        let result = ProxiedImage {
            content_type,
            bytes,
        };
        self.cache
            .insert(raw_url.to_string(), Arc::new(result.clone()))
            .await;
        Ok(result)
    }
}

/// Extracted web bookmark metadata (title, excerpt, validated favicon URL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkMetadata {
    pub url: String,
    pub title: String,
    pub excerpt: String,
    pub favicon_url: Option<String>,
}

/// SSRF-hardened web bookmark metadata fetcher (capped at 200 KiB).
#[derive(Debug, Clone)]
pub struct BookmarkFetcher {
    ssrf_policy: SsrfPolicy,
    timeout: Duration,
}

impl Default for BookmarkFetcher {
    fn default() -> Self {
        Self::new()
    }
}

impl BookmarkFetcher {
    #[must_use]
    pub fn new() -> Self {
        Self {
            ssrf_policy: SsrfPolicy::Strict,
            timeout: Duration::from_secs(15),
        }
    }

    #[must_use]
    pub fn with_policy(ssrf_policy: SsrfPolicy) -> Self {
        Self {
            ssrf_policy,
            timeout: Duration::from_secs(15),
        }
    }

    /// Fetches up to 200 KiB of an external web page and extracts title, description excerpt,
    /// and a validated favicon URL.
    pub async fn fetch_metadata(&self, raw_url: &str) -> PoolbResult<BookmarkMetadata> {
        let resp = fetch_with_ssrf_redirects(
            raw_url,
            false,
            self.timeout,
            self.ssrf_policy,
            "text/html,application/xhtml+xml;q=0.9,*/*;q=0.1",
        )
        .await?;

        let final_url = resp.url().clone();
        let bytes = read_bounded_body_truncating(resp, MAX_BOOKMARK_FETCH_BYTES).await?;
        let html = String::from_utf8_lossy(&bytes);

        let title = RE_HTML_TITLE
            .captures(&html)
            .and_then(|c| c.get(1))
            .map(|m| decode_basic_entities(m.as_str()).trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                final_url
                    .host_str()
                    .unwrap_or(raw_url)
                    .to_string()
            });

        let excerpt = RE_META_DESC
            .captures(&html)
            .and_then(|c| c.get(1))
            .map(|m| decode_basic_entities(m.as_str()).trim().to_string())
            .unwrap_or_default();

        let favicon_url = RE_FAVICON_LINK
            .captures(&html)
            .and_then(|c| c.get(1))
            .and_then(|m| final_url.join(m.as_str().trim()).ok())
            .filter(|u| match self.ssrf_policy {
                SsrfPolicy::Strict => {
                    poolb_core::ssrf::validate_outbound_url(u.as_str(), false).is_ok()
                }
                SsrfPolicy::AllowLoopbackForTesting => matches!(u.scheme(), "http" | "https"),
            })
            .map(|u| u.to_string());

        Ok(BookmarkMetadata {
            url: final_url.to_string(),
            title,
            excerpt,
            favicon_url,
        })
    }
}

/// Executes an HTTP GET following up to `MAX_REDIRECT_HOPS` redirects, re-running full
/// SSRF + DNS IP pinning checks on EVERY hop and stripping `Referer`/`Cookie`/`Origin`.
async fn fetch_with_ssrf_redirects(
    initial_url: &str,
    require_https: bool,
    timeout: Duration,
    ssrf_policy: SsrfPolicy,
    accept_header: &str,
) -> PoolbResult<reqwest::Response> {
    let mut current_url = initial_url.to_string();

    for hop in 0..=MAX_REDIRECT_HOPS {
        let (parsed, client) =
            build_ssrf_pinned_client(&current_url, require_https, timeout, ssrf_policy).await?;

        let resp = client
            .get(parsed.clone())
            .header(ACCEPT, accept_header)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("outbound HTTP fetch failed: {e}")))?;

        let status = resp.status();
        if status.is_redirection() {
            if hop == MAX_REDIRECT_HOPS {
                return Err(PoolbError::Network(
                    "exceeded maximum redirect hops".to_string(),
                ));
            }
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| {
                    PoolbError::Protocol("redirect response missing Location header".to_string())
                })?;
            let next: Url = parsed
                .join(loc)
                .map_err(|e| PoolbError::InvalidInput(format!("invalid redirect URL: {e}")))?;
            current_url = next.to_string();
            continue;
        }

        if !status.is_success() {
            return Err(PoolbError::Network(format!(
                "remote server returned HTTP {}",
                status.as_u16()
            )));
        }

        return Ok(resp);
    }

    Err(PoolbError::Network("redirect loop terminated".to_string()))
}

async fn read_bounded_body(resp: reqwest::Response, max_bytes: usize) -> PoolbResult<Bytes> {
    let mut buf = BytesMut::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|e| PoolbError::Network(format!("failed reading response body: {e}")))?;
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(PoolbError::InvalidInput(format!(
                "response body exceeded {max_bytes}-byte safety limit"
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.freeze())
}

async fn read_bounded_body_truncating(
    resp: reqwest::Response,
    max_bytes: usize,
) -> PoolbResult<Bytes> {
    let mut buf = BytesMut::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|e| PoolbError::Network(format!("failed reading response body: {e}")))?;
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        let take = chunk.len().min(remaining);
        buf.extend_from_slice(&chunk[..take]);
        if buf.len() >= max_bytes {
            break;
        }
    }
    Ok(buf.freeze())
}

fn decode_basic_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
