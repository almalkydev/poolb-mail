//! Defense-in-depth HTML email sanitizer (`ammonia 4.2` allowlist), `aho-corasick`
//! tracking-pixel & beacon stripper, default-blocked remote image rewriter,
//! `cid:` -> `poolb-cid://` rewriter, URL tracking-param stripper, and anti-phishing
//! link inspector (`poolb_core::ssrf::detect_url_phishing_mismatch`).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use ammonia::Builder;
use moka::sync::Cache;
use poolb_core::ssrf::{detect_url_phishing_mismatch, strip_tracking_params};
use poolb_core::{MessageId, PhishingWarning, PhishingWarningKind};
use regex::Regex;
use url::Url;

/// Known email tracking pixel domains and path patterns compiled into a single
/// `aho-corasick` DFA scanned in O(n) single pass.
const TRACKER_PATTERNS: &[&str] = &[
    "google-analytics.com",
    "doubleclick.net",
    "facebook.com/tr",
    "connect.facebook.net",
    "px.ads.linkedin.com",
    "analytics.twitter.com",
    "bat.bing.com",
    "sendgrid.net/wf/open",
    "ct.sendgrid.net",
    "list-manage.com/track/open",
    "mailchimp.com/track",
    "t.mailchimp.com",
    "mandrillapp.com/track/open",
    "trk.klaviyomail.com",
    "track.hubspot.com",
    "t.sidekickopen",
    "t.hsms06.com",
    "open.hubspot.com",
    "mailgun.org/o/",
    "mailgun.net/o/",
    "email.mg.",
    "links.mixmax.com",
    "app.mixmax.com/api/track",
    "app.yesware.com/t/",
    "mailfoogae.appspot.com/t",
    "mailtrack.io/trace",
    "r.superhuman.com",
    "api.superhuman.com/v3/pixel",
    "trk.cp20.com",
    "r20.rs6.net/on.jsp",
    "open.convertkit-mail",
    "click.convertkit-mail",
    "e.customeriomail.com/e/o/",
    "track.customer.io",
    "links.iterable.com",
    "braze.com/uni/",
    "appboy.com/uni/",
    "postmarkapp.com/open",
    "pstmrk.it",
    "go.pardot.com",
    "mkto.com/trk",
    "mktotracking.com",
    "s.exacttarget.com/open",
    "click.s1.exacttarget.com",
    "pixel.monitor1.returnpath.net",
    "emltrk.com",
    "litmus.com/o/",
    "segment.io/v1/pixel",
    "mixpanel.com/track",
    "intercom-mail.com/via/o",
    "intercom.io/via/o",
    "sparkpostmail.com/q/",
    "awstrack.me/I0/",
    "amazonses.com/open",
    "sailthru.com/img/",
    "omtrdc.net",
    "demdex.net",
    "scorecardresearch.com",
    "quantserve.com",
];

static TRACKER_AUTOMATON: LazyLock<AhoCorasick> = LazyLock::new(|| {
    AhoCorasickBuilder::new()
        .ascii_case_insensitive(true)
        .match_kind(MatchKind::LeftmostFirst)
        .build(TRACKER_PATTERNS)
        .expect("valid tracker automaton")
});

static RE_IMG_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<img\b[^>]*>").expect("valid img tag regex"));
static RE_ANCHOR_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<a\b([^>]*)>(.*?)</a>").expect("valid anchor tag regex")
});
static RE_ATTR_SRC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
        .expect("valid src attr regex")
});
static RE_ATTR_HREF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
        .expect("valid href attr regex")
});
static RE_ATTR_WIDTH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bwidth\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
        .expect("valid width attr regex")
});
static RE_ATTR_HEIGHT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bheight\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
        .expect("valid height attr regex")
});
static RE_ATTR_STYLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)')"#).expect("valid style attr regex")
});
static RE_HTML_TAGS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<[^>]+>").expect("valid html tag strip regex"));
static RE_DANGEROUS_CSS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\\|expression\s*\(|behavior\s*:|-moz-binding|@import|url\s*\(|javascript\s*:|vbscript\s*:|position\s*:\s*(?:fixed|absolute|sticky)|z-index\s*:)")
        .expect("valid dangerous css regex")
});

/// Options controlling HTML sanitization behavior for a single email render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizeOptions {
    pub message_id: Option<MessageId>,
    /// When `false` (default), remote `http(s)` image `src` attributes are rewritten
    /// to `data-poolb-remote-src` so WebView2 makes zero outbound requests.
    pub allow_remote_images: bool,
    pub block_tracking_pixels: bool,
    pub strip_url_tracking_params: bool,
    pub detect_phishing_links: bool,
}

impl Default for SanitizeOptions {
    fn default() -> Self {
        Self {
            message_id: None,
            allow_remote_images: false,
            block_tracking_pixels: true,
            strip_url_tracking_params: true,
            detect_phishing_links: true,
        }
    }
}

/// Output of `HtmlSanitizer::sanitize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedEmailHtml {
    pub html: String,
    pub trackers_blocked: u32,
    pub blocked_tracker_domains: Vec<String>,
    pub remote_images_blocked: bool,
    pub remote_images_count: u32,
    pub phishing_warnings: Vec<PhishingWarning>,
}

/// Thread-safe defense-in-depth HTML email sanitizer with bounded 32 MiB TinyLFU cache.
pub struct HtmlSanitizer {
    cache: Cache<String, Arc<SanitizedEmailHtml>>,
}

impl Default for HtmlSanitizer {
    fn default() -> Self {
        Self::new()
    }
}

impl HtmlSanitizer {
    #[must_use]
    pub fn new() -> Self {
        let cache = Cache::builder()
            .max_capacity(32 * 1024 * 1024)
            .time_to_idle(Duration::from_secs(15 * 60))
            .weigher(|_k: &String, v: &Arc<SanitizedEmailHtml>| {
                u32::try_from(v.html.len().max(1)).unwrap_or(u32::MAX)
            })
            .build();
        Self { cache }
    }

    /// Sanitizes raw email HTML through:
    /// 1. `ammonia 4.2` HTML5 DOM allowlist + strict CSS property filtering
    /// 2. `aho-corasick` tracker-domain & 1x1/hidden pixel beacon stripping
    /// 3. `cid:` -> `poolb-cid://` and default-block `data-poolb-remote-src` rewriting
    /// 4. Link `rel="noopener noreferrer nofollow"`, tracking-param stripping & phishing tagging
    #[must_use]
    pub fn sanitize(&self, raw_html: &str, opts: &SanitizeOptions) -> SanitizedEmailHtml {
        let cache_key = format!(
            "{}:{}:{}:{}:{}:{}",
            blake3::hash(raw_html.as_bytes()).to_hex(),
            opts.message_id.as_deref().unwrap_or(""),
            u8::from(opts.allow_remote_images),
            u8::from(opts.block_tracking_pixels),
            u8::from(opts.strip_url_tracking_params),
            u8::from(opts.detect_phishing_links),
        );

        if let Some(hit) = self.cache.get(&cache_key) {
            return (*hit).clone();
        }

        let result = self.sanitize_uncached(raw_html, opts);
        self.cache.insert(cache_key, Arc::new(result.clone()));
        result
    }

    fn sanitize_uncached(&self, raw_html: &str, opts: &SanitizeOptions) -> SanitizedEmailHtml {
        // Stage 1: True HTML5 DOM allowlist sanitization via ammonia 4.2.
        let mut builder = Builder::default();

        // Explicit clean-content tags (strip tag AND inner text for active/dangerous blocks).
        builder.add_clean_content_tags([
            "script", "style", "iframe", "object", "embed", "applet", "form", "svg", "math",
            "noscript", "template", "title", "textarea", "select", "option",
        ]);

        // Ensure interactive form/meta/base/link elements are never allowed.
        builder.rm_tags([
            "script", "style", "iframe", "object", "embed", "applet", "form", "input", "button",
            "select", "textarea", "meta", "base", "link", "svg", "math", "frame", "frameset",
            "audio", "video", "source", "canvas", "dialog",
        ]);

        // Allow safe email layout attributes (including sanitized inline style & table layout).
        builder.add_generic_attributes(["style", "dir", "lang", "title"]);
        builder.add_tag_attributes("table", ["border", "cellpadding", "cellspacing", "width", "align", "bgcolor"]);
        builder.add_tag_attributes("td", ["colspan", "rowspan", "width", "height", "align", "valign", "bgcolor"]);
        builder.add_tag_attributes("th", ["colspan", "rowspan", "width", "height", "align", "valign", "bgcolor"]);
        builder.add_tag_attributes("tr", ["align", "valign", "bgcolor"]);
        builder.add_tag_attributes("img", ["src", "alt", "width", "height", "align", "border"]);
        builder.add_tag_attributes("a", ["href", "title", "hreflang"]);

        // Strict URL scheme allowlist: http, https, mailto, tel, cid, plus strictly filtered
        // raster data:image/* inside <img src> only (data: on links or SVG is rejected below).
        let mut schemes = HashSet::new();
        schemes.insert("http");
        schemes.insert("https");
        schemes.insert("mailto");
        schemes.insert("tel");
        schemes.insert("cid");
        schemes.insert("data");
        builder.url_schemes(schemes);

        // Enforce noopener noreferrer nofollow on every anchor.
        builder.link_rel(Some("noopener noreferrer nofollow"));
        builder.strip_comments(true);

        // Strict CSS property allowlist for inline style="...".
        let css_props: HashSet<&str> = [
            "color",
            "background-color",
            "font-family",
            "font-size",
            "font-weight",
            "font-style",
            "line-height",
            "text-align",
            "text-decoration",
            "text-transform",
            "letter-spacing",
            "margin",
            "margin-top",
            "margin-right",
            "margin-bottom",
            "margin-left",
            "padding",
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
            "border",
            "border-top",
            "border-right",
            "border-bottom",
            "border-left",
            "border-color",
            "border-width",
            "border-style",
            "border-radius",
            "border-collapse",
            "width",
            "max-width",
            "min-width",
            "height",
            "max-height",
            "display",
            "visibility",
            "opacity",
            "vertical-align",
            "white-space",
            "word-break",
            "overflow-wrap",
            "list-style-type",
        ]
        .into_iter()
        .collect();
        builder.filter_style_properties(css_props);

        // Scrub any remaining dangerous CSS values inside allowed properties (e.g., url(), expression()).
        let strip_params = opts.strip_url_tracking_params;
        builder.attribute_filter(move |elem, attr, value| {
            if attr.eq_ignore_ascii_case("style") {
                if RE_DANGEROUS_CSS.is_match(value) {
                    return None;
                }
                return Some(Cow::Borrowed(value));
            }
            if elem.eq_ignore_ascii_case("img") && attr.eq_ignore_ascii_case("src") {
                let lower = value.trim().to_ascii_lowercase();
                if lower.starts_with("data:") && !is_safe_data_image_uri(&lower) {
                    return None;
                }
            }
            if elem.eq_ignore_ascii_case("a") && attr.eq_ignore_ascii_case("href") {
                let trimmed = value.trim();
                let lower = trimmed.to_ascii_lowercase();
                if lower.starts_with("javascript:")
                    || lower.starts_with("vbscript:")
                    || lower.starts_with("data:")
                {
                    return None;
                }
                if strip_params && (lower.starts_with("http://") || lower.starts_with("https://")) {
                    return Some(Cow::Owned(strip_tracking_params(trimmed)));
                }
            }
            Some(Cow::Borrowed(value))
        });

        let cleaned = builder.clean(raw_html).to_string();

        // Stage 2: Scan & rewrite <img> tags (tracker beacon stripping, cid: -> poolb-cid://,
        // and default-block remote src -> data-poolb-remote-src).
        let tracker_domains: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
        let mut trackers_blocked: u32 = 0;
        let mut remote_images_count: u32 = 0;
        let mut remote_images_blocked = false;
        let msg_id_prefix = opts.message_id.as_deref().unwrap_or("msg");

        let after_imgs = RE_IMG_TAG
            .replace_all(&cleaned, |caps: &regex::Captures<'_>| {
                let tag = &caps[0];
                let Some(src) = extract_attr(&RE_ATTR_SRC, tag) else {
                    return String::new();
                };
                let src_trimmed = src.trim();
                let src_lower = src_trimmed.to_ascii_lowercase();

                // Inline CID image -> local poolb-cid://<msg_id>/<percent-encoded cid>
                if let Some(cid) = src_trimmed
                    .strip_prefix("cid:")
                    .or_else(|| src_trimmed.strip_prefix("CID:"))
                {
                    let clean_cid = cid.trim().trim_start_matches('<').trim_end_matches('>');
                    if clean_cid.is_empty() {
                        return String::new();
                    }
                    let rewritten = format!(
                        "poolb-cid://{msg_id_prefix}/{}",
                        percent_encode_cid_segment(clean_cid)
                    );
                    return replace_img_src(tag, &rewritten, false);
                }

                // Safe inline raster data:image/(png|jpeg|jpg|gif|webp);base64,... (never SVG!)
                if is_safe_data_image_uri(&src_lower) {
                    return tag.to_string();
                }

                // Only http(s) remote images remain; drop any other unexpected schemes.
                if !src_lower.starts_with("http://") && !src_lower.starts_with("https://") {
                    return String::new();
                }

                // Tracker domain or hidden/1x1 pixel beacon check.
                if opts.block_tracking_pixels {
                    let domain_hit = is_tracker_url(src_trimmed);
                    let pixel_hit = is_tracking_pixel_tag(tag);
                    if domain_hit || pixel_hit {
                        trackers_blocked = trackers_blocked.saturating_add(1);
                        if let Ok(u) = Url::parse(src_trimmed)
                            && let Some(host) = u.host_str()
                            && let Ok(mut set) = tracker_domains.lock()
                        {
                            set.insert(host.to_ascii_lowercase());
                        }
                        return String::new();
                    }
                }

                remote_images_count = remote_images_count.saturating_add(1);
                if opts.allow_remote_images {
                    // Proxy through Rust SSRF-safe poolb-proxy:// protocol.
                    let proxied = format!("poolb-proxy://fetch?url={}", percent_encode_url(src_trimmed));
                    replace_img_src(tag, &proxied, false)
                } else {
                    remote_images_blocked = true;
                    replace_img_src(tag, src_trimmed, true)
                }
            })
            .into_owned();

        // Stage 3: Inspect <a> anchors for display-vs-href phishing & Punycode homographs.
        let mut phishing_warnings = Vec::new();
        let final_html = if opts.detect_phishing_links {
            RE_ANCHOR_TAG
                .replace_all(&after_imgs, |caps: &regex::Captures<'_>| {
                    let attrs = &caps[1];
                    let inner = &caps[2];
                    let Some(href) = extract_attr(&RE_ATTR_HREF, attrs) else {
                        return caps[0].to_string();
                    };
                    let display_plain = RE_HTML_TAGS.replace_all(inner, "");
                    if let Some(warning) = detect_url_phishing_mismatch(&display_plain, &href) {
                        let warn_attr = match warning.kind {
                            PhishingWarningKind::PunycodeHomograph => "punycode",
                            _ => "mismatch",
                        };
                        phishing_warnings.push(warning);
                        format!(r#"<a{attrs} data-poolb-warn="{warn_attr}">{inner}</a>"#)
                    } else {
                        caps[0].to_string()
                    }
                })
                .into_owned()
        } else {
            after_imgs
        };

        let blocked_tracker_domains = tracker_domains
            .into_inner()
            .unwrap_or_default()
            .into_iter()
            .collect();

        SanitizedEmailHtml {
            html: final_html,
            trackers_blocked,
            blocked_tracker_domains,
            remote_images_blocked,
            remote_images_count,
            phishing_warnings,
        }
    }
}

/// Returns `true` if `url` matches any known tracking-pixel domain or path pattern.
#[must_use]
pub fn is_tracker_url(url: &str) -> bool {
    TRACKER_AUTOMATON.is_match(url)
}

/// Detects heuristic 1x1 / <=2px / hidden tracking pixel `<img>` tags.
fn is_tracking_pixel_tag(tag: &str) -> bool {
    let w = extract_attr(&RE_ATTR_WIDTH, tag).and_then(|v| parse_px_dimension(&v));
    let h = extract_attr(&RE_ATTR_HEIGHT, tag).and_then(|v| parse_px_dimension(&v));
    if matches!((w, h), (Some(wv), Some(hv)) if wv <= 2 && hv <= 2) {
        return true;
    }

    if let Some(style) = extract_attr(&RE_ATTR_STYLE, tag) {
        let lower = style.to_ascii_lowercase().replace(' ', "");
        if lower.contains("display:none")
            || lower.contains("visibility:hidden")
            || lower.contains("opacity:0;")
            || lower.ends_with("opacity:0")
            || (lower.contains("width:1px") && lower.contains("height:1px"))
            || (lower.contains("width:0") && lower.contains("height:0"))
        {
            return true;
        }
    }

    false
}

fn parse_px_dimension(raw: &str) -> Option<u32> {
    let trimmed = raw
        .trim()
        .trim_end_matches("px")
        .trim_end_matches("PX")
        .trim();
    trimmed.parse::<u32>().ok()
}

fn extract_attr(re: &Regex, text: &str) -> Option<String> {
    let caps = re.captures(text)?;
    caps.get(1)
        .or_else(|| caps.get(2))
        .or_else(|| caps.get(3))
        .map(|m| m.as_str().to_string())
}

fn replace_img_src(tag: &str, new_url: &str, block_remote: bool) -> String {
    let escaped = escape_attr_value(new_url);
    let replacement = if block_remote {
        format!(r#"data-poolb-remote-src="{escaped}""#)
    } else {
        format!(r#"src="{escaped}""#)
    };
    RE_ATTR_SRC.replace(tag, replacement.as_str()).into_owned()
}

fn escape_attr_value(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_safe_data_image_uri(lower: &str) -> bool {
    const ALLOWED_PREFIXES: &[&str] = &[
        "data:image/png;base64,",
        "data:image/jpeg;base64,",
        "data:image/jpg;base64,",
        "data:image/gif;base64,",
        "data:image/webp;base64,",
    ];
    ALLOWED_PREFIXES.iter().any(|p| lower.starts_with(p))
}

fn percent_encode_cid_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        // RFC 3986 pchar safe subset for CID path segments (keeps '@' intact while encoding '/', '?', '#', '%', etc.)
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'@') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_encode_url(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
