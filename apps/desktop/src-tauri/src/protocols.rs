//! `poolb-cid://` and `poolb-proxy://` custom URI scheme protocols.
//!
//! * `poolb-cid://<message-id>/<content-id>` reads an inline attachment from the local
//!   content-addressed blob store (zero network).
//! * `poolb-proxy://fetch?url=<percent-encoded>` fetches a remote image through the
//!   SSRF-hardened `MailEngine::proxy_image` (private/loopback IP blocklist, `image/*` only).
//!
//! WebView2 reaches custom schemes as `http://<scheme>.localhost/...`; both forms are parsed.

use std::sync::Arc;

use poolb_core::MailStore;
use tauri::http::{Response, StatusCode};
use tauri::{Builder, Wry};

use crate::state::AppState;

type Resolved = Result<(String, Vec<u8>), (StatusCode, String)>;

fn bad(status: StatusCode, msg: impl Into<String>) -> (StatusCode, String) {
    (status, msg.into())
}

/// Extracts `(message_id, content_id)` from a `poolb-cid` request URI.
pub fn parse_cid_uri(uri: &str) -> Option<(String, String)> {
    let url = url::Url::parse(uri).ok()?;
    let (msg, cid) = if url.scheme() == "poolb-cid" {
        (
            url.host_str()?.to_string(),
            url.path().trim_start_matches('/').to_string(),
        )
    } else {
        let mut segs = url.path_segments()?.filter(|s| !s.is_empty());
        (segs.next()?.to_string(), segs.next()?.to_string())
    };
    let msg = percent_decode(&msg);
    let cid = percent_decode(&cid);
    (!msg.is_empty() && !cid.is_empty()).then_some((msg, cid))
}

/// Extracts the target remote URL from a `poolb-proxy` request URI.
pub fn parse_proxy_uri(uri: &str) -> Option<String> {
    let url = url::Url::parse(uri).ok()?;
    url.query_pairs()
        .find(|(k, _)| k == "url")
        .map(|(_, v)| v.into_owned())
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("k={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

fn is_safe_image_mime(mime: &str) -> bool {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    m.starts_with("image/") && !m.contains("svg")
}

async fn resolve_cid(state: &AppState, uri: &str) -> Resolved {
    let (msg_id, cid) = parse_cid_uri(uri).ok_or_else(|| bad(StatusCode::BAD_REQUEST, "malformed poolb-cid URI"))?;
    let message = state
        .db
        .get_message(&msg_id)
        .await
        .map_err(|e| bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| bad(StatusCode::NOT_FOUND, "message not found"))?;
    let wanted = cid.trim_matches(|c| c == '<' || c == '>');
    let inline = message
        .inline_cids
        .iter()
        .find(|c| c.content_id.trim_matches(|ch| ch == '<' || ch == '>') == wanted)
        .ok_or_else(|| bad(StatusCode::NOT_FOUND, "inline attachment not found"))?;
    if !is_safe_image_mime(&inline.content_type) {
        return Err(bad(StatusCode::FORBIDDEN, "inline content type not allowed"));
    }
    let bytes = state
        .db
        .cas()
        .get(&inline.blob_hash)
        .map_err(|e| bad(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| bad(StatusCode::NOT_FOUND, "blob missing from store"))?;
    if !poolb_mail::mime::is_safe_inline_image_magic(&bytes, &inline.content_type) {
        return Err(bad(
            StatusCode::FORBIDDEN,
            "inline attachment failed raster image magic-byte check",
        ));
    }
    Ok((inline.content_type.clone(), bytes))
}

async fn resolve_proxy(state: &AppState, uri: &str) -> Resolved {
    let target = parse_proxy_uri(uri).ok_or_else(|| bad(StatusCode::BAD_REQUEST, "missing url parameter"))?;
    let parsed = url::Url::parse(&target).map_err(|_| bad(StatusCode::BAD_REQUEST, "invalid target URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(bad(StatusCode::BAD_REQUEST, "only http(s) targets are proxied"));
    }
    let image = state
        .mail
        .proxy_image(&target)
        .await
        .map_err(|e| match e {
            poolb_core::PoolbError::SsrfBlocked(m) => bad(StatusCode::FORBIDDEN, m),
            other => bad(StatusCode::BAD_GATEWAY, other.to_string()),
        })?;
    if !is_safe_image_mime(&image.content_type) {
        return Err(bad(StatusCode::UNSUPPORTED_MEDIA_TYPE, "upstream is not a raster image"));
    }
    Ok((image.content_type.clone(), image.bytes.to_vec()))
}

fn to_response(result: Resolved) -> Response<Vec<u8>> {
    match result {
        Ok((mime, bytes)) => Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", mime)
            .header("Cache-Control", "private, max-age=3600")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", "default-src 'none'; sandbox")
            .header("Cross-Origin-Resource-Policy", "cross-origin")
            .body(bytes)
            .unwrap_or_default(),
        Err((status, msg)) => Response::builder()
            .status(status)
            .header("Content-Type", "text/plain; charset=utf-8")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", "default-src 'none'; sandbox")
            .body(msg.into_bytes())
            .unwrap_or_default(),
    }
}

/// Registers both asynchronous custom protocols on the Tauri builder.
pub fn register(builder: Builder<Wry>, state: Arc<AppState>) -> Builder<Wry> {
    let cid_state = Arc::clone(&state);
    let proxy_state = state;
    builder
        .register_asynchronous_uri_scheme_protocol("poolb-cid", move |_ctx, request, responder| {
            let st = Arc::clone(&cid_state);
            let uri = request.uri().to_string();
            tauri::async_runtime::spawn(async move {
                responder.respond(to_response(resolve_cid(&st, &uri).await));
            });
        })
        .register_asynchronous_uri_scheme_protocol("poolb-proxy", move |_ctx, request, responder| {
            let st = Arc::clone(&proxy_state);
            let uri = request.uri().to_string();
            tauri::async_runtime::spawn(async move {
                responder.respond(to_response(resolve_proxy(&st, &uri).await));
            });
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_native_and_webview2_cid_forms() {
        assert_eq!(
            parse_cid_uri("poolb-cid://msg1/logo%40x"),
            Some(("msg1".into(), "logo@x".into()))
        );
        assert_eq!(
            parse_cid_uri("http://poolb-cid.localhost/msg1/logo"),
            Some(("msg1".into(), "logo".into()))
        );
        assert_eq!(parse_cid_uri("poolb-cid://msg1/"), None);
    }

    #[test]
    fn parses_proxy_target() {
        assert_eq!(
            parse_proxy_uri("poolb-proxy://fetch?url=https%3A%2F%2Fexample.com%2Fa.png%3Fx%3D1"),
            Some("https://example.com/a.png?x=1".into())
        );
        assert_eq!(parse_proxy_uri("poolb-proxy://fetch"), None);
    }

    #[test]
    fn rejects_svg_and_non_images() {
        assert!(is_safe_image_mime("image/png"));
        assert!(!is_safe_image_mime("image/svg+xml"));
        assert!(!is_safe_image_mime("text/html"));
    }
}
