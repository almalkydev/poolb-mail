//! Zero-copy RFC 5322 / MIME parser (`mail-parser 1.0`), threading key computation,
//! inline CID magic-byte validation, SPF/DKIM/DMARC authentication summary extraction,
//! and plain-text / snippet extraction.

use std::collections::BTreeMap;

use bytes::Bytes;
use mail_parser::{AddressList, MessageParser};
use poolb_core::{
    AccountId, Attachment, AuthCheckResult, CalendarInvite, EmailAddress, FolderId, InlineCid,
    MailCategory, Message, MessageAuthStatus, MessageId, PhishingWarning, PhishingWarningKind,
    PoolbError, PoolbResult, ThreadId, TimestampMs, new_id, now_ms,
};

use crate::calendar::parse_ics_invite;
use crate::rules::classify_category;
use crate::sanitize::{HtmlSanitizer, SanitizeOptions};

/// Maximum inline `cid:` image size (15 MiB) to guard memory.
pub const MAX_INLINE_CID_BYTES: usize = 15 * 1024 * 1024;

/// Decoded attachment payload returned alongside parsed `Message` metadata so callers
/// can persist bytes into `MailStore::put_blob`.
#[derive(Debug, Clone)]
pub struct ExtractedBlob {
    pub content_id: Option<String>,
    pub filename: String,
    pub content_type: String,
    pub is_inline: bool,
    pub blake3_hash: String,
    pub bytes: Bytes,
}

/// Complete output of parsing a raw RFC 5322 email message.
#[derive(Debug, Clone)]
pub struct ParsedEmail {
    pub message: Message,
    pub raw_html: Option<String>,
    pub blobs: Vec<ExtractedBlob>,
}

/// Context metadata supplied by the transport layer (IMAP / Graph / local import)
/// when constructing a `poolb_core::Message` from raw RFC 5322 bytes.
#[derive(Debug, Clone, Default)]
pub struct ParseContext {
    pub account_id: AccountId,
    pub folder_id: FolderId,
    pub uid: u64,
    pub remote_id: Option<String>,
    pub gmail_thread_id: Option<u64>,
    pub internal_date: Option<TimestampMs>,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_answered: bool,
    pub is_forwarded: bool,
    pub is_draft: bool,
    pub sanitize_options: SanitizeOptions,
}

/// Zero-copy RFC 5322 / MIME parser backed by `mail-parser 1.0`.
pub struct MimeParser {
    parser: MessageParser,
    sanitizer: HtmlSanitizer,
}

impl Default for MimeParser {
    fn default() -> Self {
        Self::new()
    }
}

impl MimeParser {
    #[must_use]
    pub fn new() -> Self {
        Self {
            parser: MessageParser::new(),
            sanitizer: HtmlSanitizer::new(),
        }
    }

    /// Parses raw RFC 5322 bytes into a sanitized `poolb_core::Message` plus extracted blobs.
    pub fn parse_message(&self, raw: &[u8], ctx: &ParseContext) -> PoolbResult<ParsedEmail> {
        let parsed = self.parser.parse(raw).ok_or_else(|| {
            PoolbError::Protocol("failed to parse RFC 5322 MIME message".to_string())
        })?;

        let msg_id: MessageId = if ctx.uid > 0 {
            format!(
                "imap_{}",
                &blake3::hash(
                    format!("{}:{}:{}", ctx.account_id, ctx.folder_id, ctx.uid).as_bytes()
                )
                .to_hex()[..24]
            )
        } else {
            new_id()
        };
        let headers = extract_headers(&parsed);

        let from = parsed
            .from()
            .and_then(|al| address_list_to_vec(al).into_iter().next())
            .unwrap_or_else(|| EmailAddress::new("unknown@invalid", None));
        let to = parsed.to().map(address_list_to_vec).unwrap_or_default();
        let cc = parsed.cc().map(address_list_to_vec).unwrap_or_default();
        let bcc = parsed.bcc().map(address_list_to_vec).unwrap_or_default();
        let reply_to = parsed
            .reply_to()
            .map(address_list_to_vec)
            .unwrap_or_default();

        let subject = parsed.subject().unwrap_or("").trim().to_string();
        let rfc_message_id = parsed.message_id().map(normalize_msg_id);
        let in_reply_to = parsed
            .in_reply_to()
            .and_then(|tl| tl.first())
            .map(normalize_msg_id);
        let references: Vec<String> = parsed
            .references()
            .map(|tl| tl.iter().map(normalize_msg_id).collect())
            .unwrap_or_default();

        let thread_key = compute_thread_key(
            ctx.gmail_thread_id,
            &references,
            in_reply_to.as_deref(),
            &subject,
        );
        let thread_id: ThreadId = format!(
            "thr_{}",
            &blake3::hash(format!("{}:{thread_key}", ctx.account_id).as_bytes())
                .to_hex()[..24]
        );

        let date_ms = parsed
            .date()
            .map(|dt| dt.to_timestamp() * 1000)
            .unwrap_or_else(|| ctx.internal_date.unwrap_or_else(now_ms));
        let internal_date = ctx.internal_date.unwrap_or(date_ms);

        let raw_html = parsed.body_html(0).map(|c| c.into_owned());
        let plain_text = parsed.body_text(0).map(|c| c.into_owned()).or_else(|| {
            raw_html.as_deref().and_then(|html| {
                html2text::from_read(html.as_bytes(), 100)
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
        });

        let snippet = build_snippet(plain_text.as_deref(), raw_html.as_deref(), &subject);

        // Extract attachments, inline CIDs, and inline `.ics` calendar invites.
        let mut attachments = Vec::new();
        let mut inline_cids = Vec::new();
        let mut blobs = Vec::new();
        let mut calendar_invite: Option<CalendarInvite> = None;

        for part in parsed.parts() {
            let ct = part.content_type();
            let mime_type = ct
                .map(|c| match c.subtype() {
                    Some(sub) => format!("{}/{}", c.ctype(), sub).to_ascii_lowercase(),
                    None => c.ctype().to_ascii_lowercase(),
                })
                .unwrap_or_else(|| "application/octet-stream".to_string());

            // Detect inline calendar invite (`text/calendar` or `application/ics`).
            if calendar_invite.is_none()
                && (mime_type == "text/calendar"
                    || mime_type == "application/ics"
                    || part
                        .attachment_name()
                        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".ics")))
            {
                let decoded = part.decoded();
                if let Ok(ics_text) = std::str::from_utf8(decoded.as_ref())
                    && let Ok(invite) = parse_ics_invite(ics_text)
                {
                    calendar_invite = Some(invite);
                }
            }

            let content_id = part.content_id().map(|cid| {
                cid.trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_string()
            });

            let is_explicit_attachment = part.is_attachment() || part.attachment_name().is_some();
            let is_inline_cid = content_id.is_some() && mime_type.starts_with("image/");

            if !is_explicit_attachment && !is_inline_cid {
                continue;
            }

            let decoded = part.decoded();
            let raw_bytes = Bytes::copy_from_slice(decoded.as_ref());
            let hash = blake3::hash(&raw_bytes).to_hex().to_string();
            let filename = part
                .attachment_name()
                .map(str::to_string)
                .unwrap_or_else(|| {
                    content_id
                        .as_ref()
                        .map(|c| format!("inline-{c}"))
                        .unwrap_or_else(|| "attachment.bin".to_string())
                });

            if is_inline_cid {
                // Defense-in-depth: validate magic bytes and explicitly block SVG for inline cid: images.
                if raw_bytes.len() <= MAX_INLINE_CID_BYTES
                    && is_safe_inline_image_magic(&raw_bytes, &mime_type)
                    && let Some(cid) = content_id.clone()
                {
                    inline_cids.push(InlineCid {
                        content_id: cid,
                        content_type: mime_type.clone(),
                        blob_hash: hash.clone(),
                        size_bytes: raw_bytes.len() as u64,
                    });
                }
            }

            if is_explicit_attachment && !is_inline_cid {
                attachments.push(Attachment {
                    id: new_id(),
                    message_id: msg_id.clone(),
                    filename: filename.clone(),
                    content_type: mime_type.clone(),
                    size_bytes: raw_bytes.len() as u64,
                    content_id: content_id.clone(),
                    is_inline: part.is_inline(),
                    blob_hash: Some(hash.clone()),
                    downloaded: true,
                });
            }

            blobs.push(ExtractedBlob {
                content_id,
                filename,
                content_type: mime_type,
                is_inline: is_inline_cid || part.is_inline(),
                blake3_hash: hash,
                bytes: raw_bytes,
            });
        }

        // Sanitize HTML with tracker shield + phishing link inspection.
        let mut phishing_warnings = Vec::new();
        let (sanitized_html, tracking_blocked_count, blocked_tracker_domains, remote_images_blocked, remote_images_count) =
            if let Some(html) = raw_html.as_deref() {
                let mut opts = ctx.sanitize_options.clone();
                opts.message_id = Some(msg_id.clone());
                let res = self.sanitizer.sanitize(html, &opts);
                phishing_warnings.extend(res.phishing_warnings);
                (
                    Some(res.html),
                    res.trackers_blocked,
                    res.blocked_tracker_domains,
                    res.remote_images_blocked,
                    res.remote_images_count,
                )
            } else {
                (None, 0, Vec::new(), false, 0)
            };

        // Parse SPF / DKIM / DMARC authentication status from headers.
        let auth_status = parse_auth_status(&headers);
        if let Some(ref auth) = auth_status
            && (auth.dmarc == AuthCheckResult::Fail
                || (auth.spf == AuthCheckResult::Fail && auth.dkim == AuthCheckResult::Fail))
        {
            phishing_warnings.push(PhishingWarning {
                kind: PhishingWarningKind::AuthFailure,
                message: "Sender failed email authentication (SPF/DKIM/DMARC)".to_string(),
                detail: auth.summary.clone(),
                href: None,
            });
        }

        // Flag Reply-To domain mismatch when Reply-To points to a different domain than From.
        if let Some(rt) = reply_to.first() {
            let from_dom = from.domain().to_ascii_lowercase();
            let rt_dom = rt.domain().to_ascii_lowercase();
            if !from_dom.is_empty() && !rt_dom.is_empty() && from_dom != rt_dom {
                phishing_warnings.push(PhishingWarning {
                    kind: PhishingWarningKind::ReplyToMismatch,
                    message: format!(
                        "Reply-To domain '{rt_dom}' differs from sender domain '{from_dom}'"
                    ),
                    detail: Some(rt.email.clone()),
                    href: None,
                });
            }
        }

        let list_unsubscribe = headers.get("list-unsubscribe").cloned();
        let list_unsubscribe_post = headers.get("list-unsubscribe-post").cloned();
        let list_id = headers.get("list-id").cloned();
        let precedence = headers.get("precedence").cloned();

        let mut message = Message {
            id: msg_id,
            thread_id,
            account_id: ctx.account_id.clone(),
            folder_id: ctx.folder_id.clone(),
            uid: ctx.uid,
            remote_id: ctx.remote_id.clone(),
            rfc_message_id,
            in_reply_to,
            references,
            thread_key,
            from,
            to,
            cc,
            bcc,
            reply_to,
            subject,
            snippet,
            sanitized_html,
            plain_text,
            headers,
            date: date_ms,
            internal_date,
            size_bytes: raw.len() as u64,
            is_read: ctx.is_read,
            is_starred: ctx.is_starred,
            is_answered: ctx.is_answered,
            is_forwarded: ctx.is_forwarded,
            is_draft: ctx.is_draft,
            has_attachments: !attachments.is_empty(),
            list_unsubscribe,
            list_unsubscribe_post,
            list_id,
            precedence,
            category: MailCategory::Primary,
            triage_group: None,
            label_keys: Vec::new(),
            tracking_blocked_count,
            blocked_tracker_domains,
            remote_images_blocked,
            remote_images_count,
            phishing_warnings,
            auth_status,
            inline_cids,
            attachments,
            calendar_invite,
            body_blob_hash: Some(blake3::hash(raw).to_hex().to_string()),
            ai_summary: None,
        };

        message.category = classify_category(&message);
        if let Some(lbl) = crate::rules::category_to_builtin_label(message.category)
            && !message.label_keys.iter().any(|k| k == lbl)
        {
            message.label_keys.push(lbl.to_string());
        }

        Ok(ParsedEmail {
            message,
            raw_html,
            blobs,
        })
    }
}

/// Computes the deterministic conversation thread key:
/// 1. Gmail `X-GM-THRID` -> `gm:<thread_id>`
/// 2. RFC 5256 `References` root or `In-Reply-To` -> `ref:<root_msg_id>`
/// 3. Normalized subject fallback -> `s:<normalized_subject>`
#[must_use]
pub fn compute_thread_key(
    gmail_thread_id: Option<u64>,
    references: &[String],
    in_reply_to: Option<&str>,
    subject: &str,
) -> String {
    if let Some(tid) = gmail_thread_id {
        return format!("gm:{tid}");
    }
    if let Some(root) = references.first().filter(|s| !s.is_empty()) {
        return format!("ref:{}", normalize_msg_id(root));
    }
    if let Some(irt) = in_reply_to.filter(|s| !s.is_empty()) {
        return format!("ref:{}", normalize_msg_id(irt));
    }
    format!("s:{}", normalize_subject(subject))
}

/// Strips repeated multi-lingual reply/forward prefixes (`Re:`, `Fwd:`, `Fw:`, `Aw:`,
/// `Wg:`, `Sv:`, `Vs:`, `Tr:`) and collapses whitespace for thread matching.
#[must_use]
pub fn normalize_subject(subject: &str) -> String {
    const PREFIXES: &[&str] = &["re:", "fw:", "fwd:", "aw:", "wg:", "sv:", "vs:", "tr:"];

    let mut s = subject.trim();
    loop {
        let lower = s.to_ascii_lowercase();
        let mut stripped = false;
        for prefix in PREFIXES {
            if lower.starts_with(prefix) {
                s = s[prefix.len()..].trim_start();
                stripped = true;
                break;
            }
        }
        // Also strip `[External]` or `Re[2]:` style prefixes
        if !stripped && lower.starts_with("re[")
            && let Some(idx) = s.find("]:")
        {
            s = s[idx + 2..].trim_start();
            stripped = true;
        }
        if !stripped {
            break;
        }
    }

    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Normalizes an RFC 5322 Message-ID by trimming whitespace and angle brackets.
#[must_use]
pub fn normalize_msg_id(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_string()
}

/// Validates inline `cid:` image bytes against safe raster magic signatures (PNG, JPEG,
/// GIF, WebP, BMP) and explicitly blocks `image/svg+xml` (active script vector).
#[must_use]
pub fn is_safe_inline_image_magic(bytes: &[u8], declared_mime: &str) -> bool {
    let lower = declared_mime.to_ascii_lowercase();
    if lower.contains("svg") || lower.contains("html") || lower.contains("xml") {
        return false;
    }
    if bytes.len() < 4 {
        return false;
    }
    // PNG: 89 50 4E 47 0D 0A 1A 0A
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return true;
    }
    // JPEG: FF D8 FF
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return true;
    }
    // GIF87a / GIF89a
    if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return true;
    }
    // WebP: RIFF....WEBP
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return true;
    }
    // BMP: BM
    if bytes.starts_with(b"BM") {
        return true;
    }
    false
}

/// Extracts SPF, DKIM, and DMARC verification results from RFC 8601 `Authentication-Results`,
/// `ARC-Authentication-Results`, `Received-SPF`, and `DKIM-Signature` headers.
#[must_use]
pub fn parse_auth_status(headers: &BTreeMap<String, String>) -> Option<MessageAuthStatus> {
    let auth_results = headers
        .get("authentication-results")
        .or_else(|| headers.get("arc-authentication-results"))
        .map(String::as_str);
    let received_spf = headers.get("received-spf").map(String::as_str);
    let dkim_sig = headers.get("dkim-signature").map(String::as_str);

    if auth_results.is_none() && received_spf.is_none() && dkim_sig.is_none() {
        return None;
    }

    let mut status = MessageAuthStatus::default();

    if let Some(ar) = auth_results {
        let lower = ar.to_ascii_lowercase();
        if let Some(res) = extract_auth_mechanism_result(&lower, "spf=") {
            status.spf = res;
        }
        if let Some(res) = extract_auth_mechanism_result(&lower, "dkim=") {
            status.dkim = res;
        }
        if let Some(res) = extract_auth_mechanism_result(&lower, "dmarc=") {
            status.dmarc = res;
        }
        if let Some(dom) = extract_param_value(&lower, "header.d=") {
            status.dkim_domain = Some(dom);
        }
    }

    if status.spf == AuthCheckResult::None
        && let Some(spf) = received_spf
    {
        let first = spf
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        status.spf = parse_auth_token(&first);
    }

    if status.dkim_domain.is_none()
        && let Some(sig) = dkim_sig
        && let Some(dom) = extract_dkim_tag(sig, "d")
    {
        status.dkim_domain = Some(dom);
    }

    status.summary = Some(format!(
        "SPF: {:?}, DKIM: {:?}, DMARC: {:?}",
        status.spf, status.dkim, status.dmarc
    ));
    Some(status)
}

fn extract_auth_mechanism_result(lower: &str, key: &str) -> Option<AuthCheckResult> {
    let idx = lower.find(key)?;
    let rest = &lower[idx + key.len()..];
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    Some(parse_auth_token(&token))
}

fn extract_param_value(lower: &str, key: &str) -> Option<String> {
    let idx = lower.find(key)?;
    let rest = &lower[idx + key.len()..];
    let val: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != ';' && *c != ')')
        .collect();
    if val.is_empty() { None } else { Some(val) }
}

fn extract_dkim_tag(header: &str, tag: &str) -> Option<String> {
    for part in header.split(';') {
        if let Some((k, v)) = part.split_once('=')
            && k.trim().eq_ignore_ascii_case(tag)
        {
            let cleaned = v.trim().to_ascii_lowercase();
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    None
}

fn parse_auth_token(token: &str) -> AuthCheckResult {
    match token {
        "pass" => AuthCheckResult::Pass,
        "fail" | "hardfail" => AuthCheckResult::Fail,
        "softfail" => AuthCheckResult::SoftFail,
        "neutral" => AuthCheckResult::Neutral,
        "temperror" => AuthCheckResult::TempError,
        "permerror" => AuthCheckResult::PermError,
        _ => AuthCheckResult::None,
    }
}

fn extract_headers(msg: &mail_parser::Message<'_>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for header in msg.headers().iter() {
        let name = header.raw_name().to_ascii_lowercase();
        let raw_val = header.raw_value();
        // Fast SIMD newline folding via memchr.
        let clean = if memchr::memchr(b'\n', raw_val).is_some() {
            String::from_utf8_lossy(raw_val)
                .lines()
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            String::from_utf8_lossy(raw_val).trim().to_string()
        };
        map.entry(name)
            .and_modify(|existing: &mut String| {
                existing.push_str("; ");
                existing.push_str(&clean);
            })
            .or_insert(clean);
    }
    map
}

fn address_list_to_vec(list: AddressList<'_>) -> Vec<EmailAddress> {
    list.mailboxes()
        .filter_map(|mb| {
            let email = mb.address()?.trim();
            if email.is_empty() {
                return None;
            }
            Some(EmailAddress::new(email, mb.name().map(str::to_string)))
        })
        .collect()
}

fn build_snippet(plain: Option<&str>, html: Option<&str>, subject: &str) -> String {
    let source = if let Some(p) = plain.filter(|s| !s.trim().is_empty()) {
        p.to_string()
    } else if let Some(h) = html {
        html2text::from_read(h.as_bytes(), 120).unwrap_or_default()
    } else {
        subject.to_string()
    };

    let collapsed: String = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for ch in collapsed.chars().take(240) {
        out.push(ch);
    }
    out
}
