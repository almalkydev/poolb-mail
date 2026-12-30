//! Resend official HTTPS REST API client (`https://api.resend.com`) complementing Resend's
//! official SMTP server (`smtp.resend.com:465` Implicit TLS / `587` STARTTLS, username `resend`).
//!
//! Capabilities:
//! - API key verification (`GET /domains`) distinguishing invalid keys (`401`) from valid
//!   sending-only keys (`403`) and full-access keys (`200`).
//! - Full-access cursor-paginated Inbox (Inbound / Receiving) sync via
//!   `GET /emails/receiving?limit=100&after=<id>` & `GET /emails/receiving/{id}`.
//! - Full-access cursor-paginated Sent email sync via
//!   `GET /emails?limit=100&after=<id>` & `GET /emails/{id}`.
//! - Automatic HTTP `429 Too Many Requests` backoff respecting `retry-after` / `ratelimit-reset`.
//! - Null-safe deserialization for Resend's explicit `null` JSON fields (`cc`, `bcc`, `reply_to`,
//!   `attachments`, `html`, `text`, etc.).
//! - Optional HTTPS send fallback (`POST /emails`) when outbound SMTP ports are blocked by a firewall.
//!
//! Security guarantees:
//! - Strictly uses `rustls` + `ring` with SSRF-pinned HTTPS (`build_ssrf_pinned_client`).
//! - API keys (`re_...`) are kept in `SecretString` and NEVER logged or persisted to SQLite.
//! - Every synced HTML body passes through Poolb's `HtmlSanitizer` before storage.

use std::time::Duration;

use base64::Engine as _;
use chrono::DateTime;
use poolb_core::{
    AccountId, EmailAddress, FolderId, MailCategory, Message, OutboxEntry, PoolbError, PoolbResult,
    TimestampMs, new_id, now_ms,
};
use reqwest::StatusCode;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::sanitize::{HtmlSanitizer, SanitizeOptions};
use crate::smtp::OutgoingAttachment;
use crate::tls::{SsrfPolicy, build_ssrf_pinned_client};

/// Official Resend REST API base URL.
pub const RESEND_API_BASE: &str = "https://api.resend.com";
/// Official Resend SMTP server hostname.
pub const RESEND_SMTP_HOST: &str = "smtp.resend.com";
/// Official Resend SMTP default Implicit TLS port.
pub const RESEND_SMTP_PORT: u16 = 465;
/// Official Resend SMTP fixed username (password is the `re_...` API key).
pub const RESEND_SMTP_USERNAME: &str = "resend";

/// Maximum retries on HTTP `429 Too Many Requests` per Resend REST call.
const MAX_RATE_LIMIT_RETRIES: usize = 3;

/// Verified capabilities for a Resend API key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResendKeyVerification {
    pub valid: bool,
    pub full_access: bool,
    pub verified_domains: Vec<String>,
}

/// One cursor-paginated page returned by `GET /emails` or `GET /emails/receiving`.
#[derive(Debug, Clone, Default)]
pub struct ResendEmailPage {
    pub data: Vec<ResendEmailSummary>,
    pub has_more: bool,
    /// Optional delay suggested by Resend's `ratelimit-remaining`/`ratelimit-reset` headers
    /// before issuing the next request.
    pub suggested_pace_ms: u64,
}

/// Resend REST API client backed by SSRF-pinned HTTPS (`rustls` + `ring`).
#[derive(Clone)]
pub struct ResendClient {
    base_url: String,
    ssrf_policy: SsrfPolicy,
    timeout: Duration,
    sanitizer: std::sync::Arc<HtmlSanitizer>,
}

impl Default for ResendClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ResendClient {
    #[must_use]
    pub fn new() -> Self {
        Self {
            base_url: RESEND_API_BASE.to_string(),
            ssrf_policy: SsrfPolicy::Strict,
            timeout: Duration::from_secs(20),
            sanitizer: std::sync::Arc::new(HtmlSanitizer::new()),
        }
    }

    /// Test constructor allowing loopback mock servers.
    #[must_use]
    pub fn with_base_url_and_policy(base_url: impl Into<String>, ssrf_policy: SsrfPolicy) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            ssrf_policy,
            timeout: Duration::from_secs(15),
            sanitizer: std::sync::Arc::new(HtmlSanitizer::new()),
        }
    }

    fn require_https(&self) -> bool {
        self.ssrf_policy == SsrfPolicy::Strict
    }

    /// Validates a Resend API key via `GET /domains`.
    ///
    /// - HTTP `200`: valid **full-access** API key (returns verified domain names).
    /// - HTTP `403`: valid **sending-only** API key (Resend restricts `/domains` on sending-only keys).
    /// - HTTP `401`: invalid or revoked API key -> `PoolbError::Unauthorized`.
    pub async fn verify_api_key(&self, api_key: &SecretString) -> PoolbResult<ResendKeyVerification> {
        let key = api_key.expose_secret().trim();
        if key.is_empty() {
            return Err(PoolbError::Unauthorized(
                "Please enter your Resend API key (starts with re_).".to_string(),
            ));
        }

        let url = format!("{}/domains", self.base_url);
        let (parsed, client) =
            build_ssrf_pinned_client(&url, self.require_https(), self.timeout, self.ssrf_policy)
                .await?;

        let resp = client
            .get(parsed)
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("Resend API request failed: {e}")))?;

        match resp.status() {
            StatusCode::OK => {
                let parsed_body: ResendDomainsList = resp.json().await.unwrap_or_default();
                let verified_domains = parsed_body
                    .data
                    .into_iter()
                    .filter(|d| d.status.eq_ignore_ascii_case("verified"))
                    .map(|d| d.name)
                    .collect();
                Ok(ResendKeyVerification {
                    valid: true,
                    full_access: true,
                    verified_domains,
                })
            }
            StatusCode::FORBIDDEN => {
                // Resend explicitly returns 403 ("This API key is restricted to only send emails")
                // for valid sending-only keys!
                let body = resp.text().await.unwrap_or_default();
                let lower = body.to_ascii_lowercase();
                if lower.contains("restricted")
                    || lower.contains("only send")
                    || lower.contains("sending")
                {
                    Ok(ResendKeyVerification {
                        valid: true,
                        full_access: false,
                        verified_domains: Vec::new(),
                    })
                } else {
                    Err(PoolbError::Unauthorized(extract_resend_error(
                        StatusCode::FORBIDDEN,
                        &body,
                    )))
                }
            }
            StatusCode::UNAUTHORIZED => {
                let body = resp.text().await.unwrap_or_default();
                Err(PoolbError::Unauthorized(extract_resend_error(
                    StatusCode::UNAUTHORIZED,
                    &body,
                )))
            }
            status => {
                let body = resp.text().await.unwrap_or_default();
                Err(PoolbError::Network(extract_resend_error(status, &body)))
            }
        }
    }

    /// Sends an email directly through Resend's HTTPS `POST /emails` endpoint (used as a
    /// resilient fallback if outbound SMTP port 465/587 is blocked by a local firewall).
    pub async fn send_email_api(
        &self,
        api_key: &SecretString,
        from: &EmailAddress,
        entry: &OutboxEntry,
        attachments: &[OutgoingAttachment],
    ) -> PoolbResult<String> {
        let key = api_key.expose_secret().trim();
        let url = format!("{}/emails", self.base_url);
        let (parsed, client) =
            build_ssrf_pinned_client(&url, self.require_https(), self.timeout, self.ssrf_policy)
                .await?;

        let from_str = format_resend_address(from);
        let to_list: Vec<String> = entry.to.iter().map(format_resend_address).collect();
        let mut payload = json!({
            "from": from_str,
            "to": to_list,
            "subject": entry.subject,
        });
        if !entry.cc.is_empty() {
            payload["cc"] = json!(entry.cc.iter().map(format_resend_address).collect::<Vec<_>>());
        }
        if !entry.bcc.is_empty() {
            payload["bcc"] = json!(entry.bcc.iter().map(format_resend_address).collect::<Vec<_>>());
        }
        if !entry.html_body.is_empty() {
            payload["html"] = json!(entry.html_body);
        }
        if !entry.plain_body.is_empty() {
            payload["text"] = json!(entry.plain_body);
        }
        if entry.html_body.is_empty() && entry.plain_body.is_empty() {
            payload["text"] = json!("");
        }
        if let Some(ref irt) = entry.in_reply_to
            && !irt.trim().is_empty()
        {
            let mut headers = serde_json::Map::new();
            headers.insert("In-Reply-To".to_string(), json!(irt.trim()));
            if !entry.references.is_empty() {
                headers.insert("References".to_string(), json!(entry.references.join(" ")));
            }
            payload["headers"] = Value::Object(headers);
        }
        if !attachments.is_empty() {
            let encoded: Vec<Value> = attachments
                .iter()
                .map(|a| {
                    json!({
                        "filename": a.filename,
                        "content": base64::engine::general_purpose::STANDARD.encode(&a.bytes),
                        "content_type": a.content_type,
                    })
                })
                .collect();
            payload["attachments"] = Value::Array(encoded);
        }

        let resp = client
            .post(parsed)
            .bearer_auth(key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("Resend HTTPS send failed: {e}")))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            let msg = extract_resend_error(status, &body);
            return match status {
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                    Err(PoolbError::Unauthorized(msg))
                }
                StatusCode::TOO_MANY_REQUESTS => Err(PoolbError::RateLimited(msg)),
                _ => Err(PoolbError::Protocol(msg)),
            };
        }

        let parsed_resp: ResendSendResponse = resp.json().await.unwrap_or_default();
        let id = if parsed_resp.id.is_empty() {
            new_id()
        } else {
            parsed_resp.id
        };
        Ok(format!("<resend-{id}@resend.dev>"))
    }

    /// Lists one cursor-paginated page of **Received (Inbound)** emails via
    /// `GET /emails/receiving?limit=<limit>[&after=<cursor>]`.
    ///
    /// Returns an empty page gracefully for sending-only API keys (`403`) or accounts without
    /// Resend Inbound enabled (`404`).
    pub async fn list_received_emails_page(
        &self,
        api_key: &SecretString,
        limit: usize,
        after: Option<&str>,
    ) -> PoolbResult<ResendEmailPage> {
        let mut path = format!("/emails/receiving?limit={}", limit.clamp(1, 100));
        if let Some(cursor) = after.map(str::trim).filter(|s| !s.is_empty()) {
            let safe = sanitize_path_id(cursor)?;
            path.push_str(&format!("&after={safe}"));
        }
        self.list_endpoint(api_key, &path).await
    }

    /// Lists recent **Received (Inbound)** emails (single page convenience wrapper).
    pub async fn list_received_emails(
        &self,
        api_key: &SecretString,
        limit: usize,
    ) -> PoolbResult<Vec<ResendEmailSummary>> {
        Ok(self.list_received_emails_page(api_key, limit, None).await?.data)
    }

    /// Fetches full body/headers for a single Received email via `GET /emails/receiving/{id}`.
    pub async fn get_received_email(
        &self,
        api_key: &SecretString,
        email_id: &str,
    ) -> PoolbResult<ResendEmailDetail> {
        self.get_detail(
            api_key,
            &format!("/emails/receiving/{}", sanitize_path_id(email_id)?),
        )
        .await
    }

    /// Lists one cursor-paginated page of **Sent** emails via
    /// `GET /emails?limit=<limit>[&after=<cursor>]`.
    ///
    /// Returns an empty page gracefully for sending-only API keys (`403`).
    pub async fn list_sent_emails_page(
        &self,
        api_key: &SecretString,
        limit: usize,
        after: Option<&str>,
    ) -> PoolbResult<ResendEmailPage> {
        let mut path = format!("/emails?limit={}", limit.clamp(1, 100));
        if let Some(cursor) = after.map(str::trim).filter(|s| !s.is_empty()) {
            let safe = sanitize_path_id(cursor)?;
            path.push_str(&format!("&after={safe}"));
        }
        self.list_endpoint(api_key, &path).await
    }

    /// Lists recent **Sent** emails (single page convenience wrapper).
    pub async fn list_sent_emails(
        &self,
        api_key: &SecretString,
        limit: usize,
    ) -> PoolbResult<Vec<ResendEmailSummary>> {
        Ok(self.list_sent_emails_page(api_key, limit, None).await?.data)
    }

    /// Fetches full body/headers for a single Sent email via `GET /emails/{id}`.
    pub async fn get_sent_email(
        &self,
        api_key: &SecretString,
        email_id: &str,
    ) -> PoolbResult<ResendEmailDetail> {
        self.get_detail(api_key, &format!("/emails/{}", sanitize_path_id(email_id)?))
            .await
    }

    async fn get_with_rate_limit_retry(
        &self,
        api_key: &SecretString,
        path_and_query: &str,
    ) -> PoolbResult<(StatusCode, u64, String)> {
        let url = format!("{}{path_and_query}", self.base_url);
        let (parsed, client) =
            build_ssrf_pinned_client(&url, self.require_https(), self.timeout, self.ssrf_policy)
                .await?;
        let key = api_key.expose_secret().trim();

        for attempt in 0..=MAX_RATE_LIMIT_RETRIES {
            let resp = client
                .get(parsed.clone())
                .bearer_auth(key)
                .send()
                .await
                .map_err(|e| PoolbError::Network(format!("Resend request failed: {e}")))?;

            let status = resp.status();
            let suggested_pace_ms = compute_pace_delay_ms(resp.headers());
            let retry_after_ms = compute_retry_after_ms(resp.headers());
            let body = resp.text().await.unwrap_or_default();

            if status == StatusCode::TOO_MANY_REQUESTS && attempt < MAX_RATE_LIMIT_RETRIES {
                let wait = retry_after_ms.unwrap_or(1100 * (attempt as u64 + 1)).min(5000);
                tokio::time::sleep(Duration::from_millis(wait)).await;
                continue;
            }
            return Ok((status, suggested_pace_ms, body));
        }

        Err(PoolbError::RateLimited(
            "Resend API rate limit reached; will retry on next sync.".to_string(),
        ))
    }

    async fn list_endpoint(
        &self,
        api_key: &SecretString,
        path_and_query: &str,
    ) -> PoolbResult<ResendEmailPage> {
        let (status, suggested_pace_ms, body) = self
            .get_with_rate_limit_retry(api_key, path_and_query)
            .await?;

        match status {
            StatusCode::OK => {
                let list: ResendEmailList = serde_json::from_str(&body).map_err(|e| {
                    tracing::warn!("Resend list JSON parse failed on {path_and_query}: {e}");
                    PoolbError::Protocol(format!("invalid Resend list JSON: {e}"))
                })?;
                Ok(ResendEmailPage {
                    data: list.data,
                    has_more: list.has_more,
                    suggested_pace_ms,
                })
            }
            // Sending-only key (403) or inbound receiving not enabled (404) -> quiet empty page.
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => Ok(ResendEmailPage::default()),
            StatusCode::UNAUTHORIZED => Err(PoolbError::Unauthorized(extract_resend_error(
                StatusCode::UNAUTHORIZED,
                &body,
            ))),
            StatusCode::TOO_MANY_REQUESTS => Err(PoolbError::RateLimited(
                "Resend API rate limit reached; will retry on next sync.".to_string(),
            )),
            other => Err(PoolbError::Network(extract_resend_error(other, &body))),
        }
    }

    async fn get_detail(
        &self,
        api_key: &SecretString,
        path: &str,
    ) -> PoolbResult<ResendEmailDetail> {
        let (status, _pace, body) = self.get_with_rate_limit_retry(api_key, path).await?;

        if !status.is_success() {
            return match status {
                StatusCode::UNAUTHORIZED => {
                    Err(PoolbError::Unauthorized(extract_resend_error(status, &body)))
                }
                StatusCode::TOO_MANY_REQUESTS => Err(PoolbError::RateLimited(
                    "Resend API rate limit reached.".to_string(),
                )),
                _ => Err(PoolbError::Network(extract_resend_error(status, &body))),
            };
        }

        serde_json::from_str(&body)
            .map_err(|e| PoolbError::Protocol(format!("invalid Resend email JSON: {e}")))
    }

    /// Converts a list [`ResendEmailSummary`] directly into a Poolb [`Message`] so all older and
    /// newer messages render in Inbox/Sent immediately without waiting on per-message detail calls.
    #[must_use]
    pub fn to_poolb_message_from_summary(
        &self,
        summary: &ResendEmailSummary,
        account_id: &AccountId,
        folder_id: &FolderId,
        is_sent_folder: bool,
        sanitize_opts: &SanitizeOptions,
    ) -> Message {
        let detail = ResendEmailDetail {
            id: summary.id.clone(),
            from: summary.from.clone(),
            to: summary.to.clone(),
            cc: summary.cc.clone(),
            bcc: summary.bcc.clone(),
            reply_to: summary.reply_to.clone(),
            subject: summary.subject.clone(),
            html: summary.html.clone(),
            text: summary.text.clone(),
            created_at: summary.created_at.clone(),
            message_id: summary.message_id.clone(),
            attachments: summary.attachments.clone(),
        };
        self.to_poolb_message(&detail, account_id, folder_id, is_sent_folder, sanitize_opts)
    }

    /// Converts a [`ResendEmailDetail`] into a sanitized Poolb [`Message`].
    #[must_use]
    pub fn to_poolb_message(
        &self,
        detail: &ResendEmailDetail,
        account_id: &AccountId,
        folder_id: &FolderId,
        is_sent_folder: bool,
        sanitize_opts: &SanitizeOptions,
    ) -> Message {
        let msg_id = format!("resend_{}", detail.id);
        let created_ms = parse_resend_timestamp(&detail.created_at).unwrap_or_else(now_ms);
        let from = parse_single_address(detail.from.as_deref().unwrap_or(""));
        let to = detail.to.iter().map(|s| parse_single_address(s)).collect();
        let cc = detail.cc.iter().map(|s| parse_single_address(s)).collect();
        let bcc = detail.bcc.iter().map(|s| parse_single_address(s)).collect();
        let reply_to = detail
            .reply_to
            .iter()
            .map(|s| parse_single_address(s))
            .collect();

        let subject = detail.subject.clone().unwrap_or_default();
        let mut opts = sanitize_opts.clone();
        opts.message_id = Some(msg_id.clone());

        let (
            sanitized_html,
            tracking_blocked_count,
            blocked_tracker_domains,
            remote_images_blocked,
            remote_images_count,
            phishing_warnings,
        ) = if let Some(ref html) = detail.html
            && !html.trim().is_empty()
        {
            let res = self.sanitizer.sanitize(html, &opts);
            (
                Some(res.html),
                res.trackers_blocked,
                res.blocked_tracker_domains,
                res.remote_images_blocked,
                res.remote_images_count,
                res.phishing_warnings,
            )
        } else {
            (None, 0, Vec::new(), false, 0, Vec::new())
        };

        let plain_text = detail
            .text
            .clone()
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                sanitized_html
                    .as_deref()
                    .and_then(|h| html2text::from_read(h.as_bytes(), 100).ok())
            });

        let snippet = plain_text
            .as_deref()
            .unwrap_or(&subject)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(220)
            .collect();

        let rfc_id = detail
            .message_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("<resend-{}@resend.dev>", detail.id));

        let thread_key = detail
            .subject
            .as_deref()
            .map(normalize_thread_subject)
            .filter(|s| !s.is_empty())
            .map(|norm| {
                format!(
                    "resend_thr_{}_{}",
                    account_id,
                    blake3::hash(norm.as_bytes()).to_hex()
                )
            })
            .unwrap_or_else(|| format!("resend_thr_{}", detail.id));

        Message {
            id: msg_id,
            thread_id: thread_key.clone(),
            account_id: account_id.clone(),
            folder_id: folder_id.clone(),
            uid: 0,
            remote_id: Some(detail.id.clone()),
            rfc_message_id: Some(rfc_id),
            in_reply_to: None,
            references: Vec::new(),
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
            headers: std::collections::BTreeMap::new(),
            date: created_ms,
            internal_date: created_ms,
            size_bytes: detail
                .html
                .as_ref()
                .map_or(0, String::len)
                .saturating_add(detail.text.as_ref().map_or(0, String::len))
                as u64,
            is_read: is_sent_folder,
            is_starred: false,
            is_answered: false,
            is_forwarded: false,
            is_draft: false,
            has_attachments: !detail.attachments.is_empty(),
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            list_id: None,
            precedence: None,
            category: MailCategory::Primary,
            triage_group: None,
            label_keys: Vec::new(),
            tracking_blocked_count,
            blocked_tracker_domains,
            remote_images_blocked,
            remote_images_count,
            phishing_warnings,
            auth_status: None,
            inline_cids: Vec::new(),
            attachments: Vec::new(),
            calendar_invite: None,
            body_blob_hash: None,
            ai_summary: None,
        }
    }
}

/// Deserializes a JSON field that may be missing, `null`, a single string, or an array of strings.
fn deserialize_string_vec_or_null<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => {
            if s.trim().is_empty() {
                Vec::new()
            } else {
                vec![s]
            }
        }
        Some(Value::Array(arr)) => arr
            .into_iter()
            .filter_map(|v| match v {
                Value::String(s) if !s.trim().is_empty() => Some(s),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    })
}

/// Deserializes a JSON array that may be missing or explicitly `null`.
fn deserialize_vec_or_null<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

fn compute_retry_after_ms(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers
        .get("retry-after")
        .or_else(|| headers.get("ratelimit-reset"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim)?;
    let secs = raw.parse::<f64>().ok()?;
    if secs.is_finite() && secs > 0.0 {
        Some(((secs * 1000.0).ceil() as u64).clamp(250, 5000))
    } else {
        None
    }
}

fn compute_pace_delay_ms(headers: &reqwest::header::HeaderMap) -> u64 {
    let remaining = headers
        .get("ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());
    if remaining == Some(0) {
        return compute_retry_after_ms(headers).unwrap_or(1100);
    }
    if remaining.is_some_and(|r| r <= 1) {
        return 550;
    }
    150
}

#[derive(Debug, Default, Deserialize)]
struct ResendDomainsList {
    #[serde(default, deserialize_with = "deserialize_vec_or_null")]
    data: Vec<ResendDomain>,
}

#[derive(Debug, Default, Deserialize)]
struct ResendDomain {
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
}

#[derive(Debug, Default, Deserialize)]
struct ResendSendResponse {
    #[serde(default)]
    id: String,
}

#[derive(Debug, Default, Deserialize)]
struct ResendEmailList {
    #[serde(default, deserialize_with = "deserialize_vec_or_null")]
    data: Vec<ResendEmailSummary>,
    #[serde(default)]
    has_more: bool,
}

/// Summary record returned by `GET /emails` or `GET /emails/receiving`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ResendEmailSummary {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub to: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub cc: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub bcc: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub reply_to: Vec<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_vec_or_null")]
    pub attachments: Vec<Value>,
}

/// Full email record returned by `GET /emails/{id}` or `GET /emails/receiving/{id}`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ResendEmailDetail {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub to: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub cc: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub bcc: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_string_vec_or_null")]
    pub reply_to: Vec<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub html: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_vec_or_null")]
    pub attachments: Vec<Value>,
}

fn sanitize_path_id(raw: &str) -> PoolbResult<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(PoolbError::InvalidInput(format!(
            "invalid Resend email identifier: {raw}"
        )));
    }
    Ok(trimmed)
}

fn format_resend_address(addr: &EmailAddress) -> String {
    match addr.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!(
            "{} <{}>",
            name.replace(['"', '\r', '\n'], ""),
            addr.email.trim()
        ),
        None => addr.email.trim().to_string(),
    }
}

fn parse_single_address(raw: &str) -> EmailAddress {
    let trimmed = raw.trim();
    if let (Some(lt), Some(gt)) = (trimmed.rfind('<'), trimmed.rfind('>'))
        && lt < gt
    {
        let email = trimmed[lt + 1..gt].trim();
        let name = trimmed[..lt].trim().trim_matches('"').trim();
        return EmailAddress::new(email, (!name.is_empty()).then(|| name.to_string()));
    }
    EmailAddress::new(trimmed, None)
}

fn parse_resend_timestamp(raw: &str) -> Option<TimestampMs> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.timestamp_millis());
    }
    // Resend frequently returns `"2025-04-08 14:32:10.123456+00"` or `"+0000"`.
    let normalized = t.replace(' ', "T");
    let with_colon_tz = if normalized.ends_with("+00") || normalized.ends_with("-00") {
        format!("{normalized}:00")
    } else if normalized.len() > 5
        && (normalized.as_bytes()[normalized.len() - 5] == b'+'
            || normalized.as_bytes()[normalized.len() - 5] == b'-')
        && normalized[normalized.len() - 4..]
            .bytes()
            .all(|b| b.is_ascii_digit())
    {
        let split = normalized.len() - 2;
        format!("{}:{}", &normalized[..split], &normalized[split..])
    } else if !normalized.ends_with('Z')
        && !normalized.ends_with('z')
        && !normalized.contains('+')
        && normalized.matches('-').count() == 2
    {
        format!("{normalized}Z")
    } else {
        normalized
    };
    DateTime::parse_from_rfc3339(&with_colon_tz)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

fn normalize_thread_subject(subject: &str) -> String {
    let mut s = subject.trim().to_ascii_lowercase();
    loop {
        let next = s
            .strip_prefix("re:")
            .or_else(|| s.strip_prefix("fwd:"))
            .or_else(|| s.strip_prefix("fw:"))
            .map(str::trim);
        match next {
            Some(stripped) => s = stripped.to_string(),
            None => break,
        }
    }
    s
}

fn extract_resend_error(status: StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body)
        && let Some(msg) = v.get("message").and_then(Value::as_str)
        && !msg.trim().is_empty()
    {
        return format!("Resend ({status}): {}", msg.trim());
    }
    if status == StatusCode::UNAUTHORIZED {
        return "Resend rejected this API key. Make sure you pasted a valid key starting with re_ from resend.com/api-keys.".to_string();
    }
    format!("Resend returned HTTP {}", status.as_u16())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_resend_timestamps_and_addresses() {
        assert!(parse_resend_timestamp("2026-04-08T14:32:10.123Z").is_some());
        assert!(parse_resend_timestamp("2026-04-08 14:32:10.123456+00").is_some());
        assert!(parse_resend_timestamp("2026-04-08 14:32:10+0000").is_some());
        assert!(parse_resend_timestamp("2026-04-08 14:32:10").is_some());
        let addr = parse_single_address("Acme Team <hello@acme.dev>");
        assert_eq!(addr.email, "hello@acme.dev");
        assert_eq!(addr.name.as_deref(), Some("Acme Team"));
    }

    #[test]
    fn deserializes_explicit_null_fields_from_real_resend_payloads() {
        let list_json = r#"{
            "object": "list",
            "has_more": true,
            "data": [{
                "id": "4ef9a417-02e9-4d39-ad75-9611e0fcc33c",
                "from": "Acme <hello@acme.dev>",
                "to": ["user@example.com"],
                "cc": null,
                "bcc": null,
                "reply_to": null,
                "subject": "Welcome",
                "html": null,
                "text": null,
                "attachments": null,
                "created_at": "2026-04-08 14:32:10.123456+00"
            }]
        }"#;
        let list: ResendEmailList = serde_json::from_str(list_json).expect("null fields must parse");
        assert!(list.has_more);
        assert_eq!(list.data.len(), 1);
        assert!(list.data[0].cc.is_empty());
        assert!(list.data[0].bcc.is_empty());
        assert!(list.data[0].reply_to.is_empty());
        assert!(list.data[0].attachments.is_empty());

        let detail_json = r#"{
            "id": "4ef9a417-02e9-4d39-ad75-9611e0fcc33c",
            "from": "Acme <hello@acme.dev>",
            "to": "user@example.com",
            "cc": null,
            "bcc": null,
            "reply_to": null,
            "subject": "Welcome",
            "html": "<p>Hi</p>",
            "text": null,
            "attachments": null,
            "created_at": "2026-04-08T14:32:10.123Z"
        }"#;
        let detail: ResendEmailDetail =
            serde_json::from_str(detail_json).expect("detail null fields must parse");
        assert_eq!(detail.to, vec!["user@example.com".to_string()]);
        assert!(detail.cc.is_empty());
        assert!(detail.attachments.is_empty());
    }

    #[test]
    fn rejects_path_traversal_email_ids() {
        assert!(sanitize_path_id("4ef9a417-02e9-4d39-ad75-9611e0fcc33c").is_ok());
        assert!(sanitize_path_id("../domains").is_err());
        assert!(sanitize_path_id("id?foo=bar").is_err());
    }
}
