//! Microsoft Graph v1.0 mail & calendar client (`reqwest` HTTP/2 + `governor` rate limiter).
//!
//! Features:
//! - Delta sync (`/me/mailFolders/{id}/messages/delta`) with `Prefer: IdType="ImmutableId"`
//!   and `odata.maxpagesize=200`.
//! - Strict pagination URL validation (`nextLink`/`deltaLink` MUST start with the configured
//!   Graph API base prefix before transmitting the Bearer token — prevents SSRF/token exfiltration).
//! - Bidirectional monotonic synthetic `u64` UID <-> Graph ImmutableId map.
//! - `sendMail`, folder sync, message flag/move mutations, and Outlook Calendar sync.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use dashmap::DashMap;
use governor::{Quota, RateLimiter};
use poolb_core::{
    AccountId, Attendee, Calendar, CalendarEvent, CalendarEventLook, CalendarId, CalendarSource,
    EmailAddress, Folder, MailCategory, MailboxRole, Message, PoolbError, PoolbResult, RsvpStatus,
    ThreadId, TimestampMs, new_id, now_ms,
};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mime::{compute_thread_key, normalize_msg_id};
use crate::rules::classify_category;
use crate::sanitize::{HtmlSanitizer, SanitizeOptions};
use crate::tls::{SsrfPolicy, build_ssrf_pinned_client};

/// Production Microsoft Graph v1.0 API base URL.
pub const MS_GRAPH_V1_BASE: &str = "https://graph.microsoft.com/v1.0";

/// Result of a Microsoft Graph delta sync pass.
#[derive(Debug, Clone)]
pub struct GraphDeltaResult {
    pub messages: Vec<Message>,
    pub removed_remote_ids: Vec<String>,
    pub next_delta_link: Option<String>,
}

/// Outgoing email attachment payload for Graph `/me/sendMail`.
#[derive(Debug, Clone, Serialize)]
pub struct GraphSendAttachment {
    pub filename: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// Outgoing email request dispatched via Graph `/me/sendMail`.
#[derive(Debug, Clone, Serialize)]
pub struct GraphSendMailPayload {
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    pub html_body: String,
    pub plain_body: String,
    pub save_to_sent_items: bool,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<GraphSendAttachment>,
}

type DirectLimiter = RateLimiter<
    governor::state::NotKeyed,
    governor::state::InMemoryState,
    governor::clock::DefaultClock,
>;

/// Microsoft Graph v1.0 HTTP/2 mail & calendar adapter with rate-limiting and
/// bidirectional ImmutableId <-> synthetic UID mapping.
pub struct GraphMailClient {
    base_url: String,
    ssrf_policy: SsrfPolicy,
    rate_limiter: DirectLimiter,
    sanitizer: HtmlSanitizer,
    next_uid: AtomicU64,
    id_to_uid: DashMap<String, u64>,
    uid_to_id: DashMap<u64, String>,
}

impl Default for GraphMailClient {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphMailClient {
    /// Creates a production client targeting `https://graph.microsoft.com/v1.0` with strict SSRF.
    #[must_use]
    pub fn new() -> Self {
        Self::with_base_url(MS_GRAPH_V1_BASE, SsrfPolicy::Strict)
    }

    /// Creates a client targeting a custom base URL (e.g. loopback mock server in tests).
    #[must_use]
    pub fn with_base_url(base_url: impl Into<String>, ssrf_policy: SsrfPolicy) -> Self {
        let base = base_url.into().trim_end_matches('/').to_string();
        let quota = Quota::per_second(NonZeroU32::new(20).expect("non-zero quota"));
        Self {
            base_url: base,
            ssrf_policy,
            rate_limiter: RateLimiter::direct(quota),
            sanitizer: HtmlSanitizer::new(),
            next_uid: AtomicU64::new(1),
            id_to_uid: DashMap::new(),
            uid_to_id: DashMap::new(),
        }
    }

    /// Maps a Graph `ImmutableId` to a stable monotonic synthetic `u64` UID.
    pub fn uid_for_remote_id(&self, remote_id: &str) -> u64 {
        if let Some(existing) = self.id_to_uid.get(remote_id) {
            return *existing;
        }
        let uid = self.next_uid.fetch_add(1, Ordering::Relaxed);
        self.id_to_uid.insert(remote_id.to_string(), uid);
        self.uid_to_id.insert(uid, remote_id.to_string());
        uid
    }

    /// Reverse-resolves a synthetic `u64` UID back to its Graph `ImmutableId`.
    #[must_use]
    pub fn remote_id_for_uid(&self, uid: u64) -> Option<String> {
        self.uid_to_id.get(&uid).map(|v| v.clone())
    }

    /// Validates that a Graph `@odata.nextLink` / `@odata.deltaLink` strictly starts
    /// with the authorized Graph base prefix before sending any Bearer token.
    pub fn validate_pagination_url(&self, candidate: &str) -> PoolbResult<()> {
        let expected_prefix = format!("{}/", self.base_url);
        if !candidate.starts_with(&expected_prefix) {
            return Err(PoolbError::SsrfBlocked(format!(
                "Graph pagination link rejected (does not start with {expected_prefix}): {candidate}"
            )));
        }
        Ok(())
    }

    /// Lists all mail folders via `/me/mailFolders`.
    pub async fn list_folders(
        &self,
        account_id: &AccountId,
        access_token: &SecretString,
    ) -> PoolbResult<Vec<Folder>> {
        let url = format!("{}/me/mailFolders?$top=100", self.base_url);
        let body = self.get_json(&url, access_token).await?;
        let items = body
            .get("value")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut folders = Vec::with_capacity(items.len());
        for (idx, item) in items.into_iter().enumerate() {
            let parsed: GraphFolderDto = serde_json::from_value(item)?;
            let role = map_graph_folder_role(&parsed.display_name);
            folders.push(Folder {
                id: parsed.id.clone(),
                account_id: account_id.clone(),
                path: parsed.id,
                name: parsed.display_name,
                delimiter: Some("/".to_string()),
                role,
                is_selectable: true,
                show_in_sidebar: true,
                uid_validity: 1,
                uid_next: 1,
                highest_modseq: None,
                delta_link: None,
                unread_count: parsed.unread_item_count,
                total_count: parsed.total_item_count,
                sort_order: idx as i32,
            });
        }
        Ok(folders)
    }

    /// Runs a delta sync on `folder_id` using `delta_link` if available, following
    /// validated `@odata.nextLink` pages until `@odata.deltaLink` is returned.
    pub async fn sync_messages_delta(
        &self,
        account_id: &AccountId,
        folder_id: &str,
        delta_link: Option<&str>,
        access_token: &SecretString,
        sanitize_opts: &SanitizeOptions,
    ) -> PoolbResult<GraphDeltaResult> {
        let mut next_url = match delta_link {
            Some(dl) => {
                self.validate_pagination_url(dl)?;
                dl.to_string()
            }
            None => format!(
                "{}/me/mailFolders/{folder_id}/messages/delta?$select=id,conversationId,internetMessageId,subject,bodyPreview,body,from,toRecipients,ccRecipients,bccRecipients,replyTo,receivedDateTime,sentDateTime,isRead,isDraft,hasAttachments,flag",
                self.base_url
            ),
        };

        let mut messages = Vec::new();
        let mut removed_remote_ids = Vec::new();
        let mut final_delta_link = None;

        for _page in 0..50 {
            self.validate_pagination_url(&next_url)?;
            let body = self.get_json(&next_url, access_token).await?;

            if let Some(arr) = body.get("value").and_then(Value::as_array) {
                for raw_item in arr {
                    if raw_item.get("@removed").is_some() {
                        if let Some(id) = raw_item.get("id").and_then(Value::as_str) {
                            removed_remote_ids.push(id.to_string());
                        }
                        continue;
                    }
                    let dto: GraphMessageDto = serde_json::from_value(raw_item.clone())?;
                    messages.push(self.dto_to_message(account_id, folder_id, dto, sanitize_opts));
                }
            }

            if let Some(nl) = body.get("@odata.nextLink").and_then(Value::as_str) {
                self.validate_pagination_url(nl)?;
                next_url = nl.to_string();
                continue;
            }
            if let Some(dl) = body.get("@odata.deltaLink").and_then(Value::as_str) {
                self.validate_pagination_url(dl)?;
                final_delta_link = Some(dl.to_string());
            }
            break;
        }

        Ok(GraphDeltaResult {
            messages,
            removed_remote_ids,
            next_delta_link: final_delta_link,
        })
    }

    /// Sends an email via Microsoft Graph `POST /me/sendMail` (including file attachments
    /// and RFC `In-Reply-To` / `References` threading headers).
    pub async fn send_mail(
        &self,
        access_token: &SecretString,
        payload: &GraphSendMailPayload,
    ) -> PoolbResult<()> {
        use base64::Engine as _;

        let url = format!("{}/me/sendMail", self.base_url);
        let (content_type, content) = if !payload.html_body.trim().is_empty() {
            ("HTML", payload.html_body.as_str())
        } else {
            ("Text", payload.plain_body.as_str())
        };

        let mut message_obj = json!({
            "subject": payload.subject,
            "body": {
                "contentType": content_type,
                "content": content,
            },
            "toRecipients": map_outgoing_recipients(&payload.to),
            "ccRecipients": map_outgoing_recipients(&payload.cc),
            "bccRecipients": map_outgoing_recipients(&payload.bcc),
        });

        let mut internet_headers = Vec::new();
        if let Some(ref irt) = payload.in_reply_to
            && !irt.trim().is_empty()
        {
            internet_headers.push(json!({ "name": "In-Reply-To", "value": irt.trim() }));
        }
        if !payload.references.is_empty() {
            let joined = payload.references.join(" ");
            if !joined.trim().is_empty() {
                internet_headers.push(json!({ "name": "References", "value": joined.trim() }));
            }
        }
        if !internet_headers.is_empty() {
            message_obj["internetMessageHeaders"] = Value::Array(internet_headers);
        }

        if !payload.attachments.is_empty() {
            let encoded: Vec<Value> = payload
                .attachments
                .iter()
                .map(|att| {
                    json!({
                        "@odata.type": "#microsoft.graph.fileAttachment",
                        "name": att.filename,
                        "contentType": att.content_type,
                        "contentBytes": base64::engine::general_purpose::STANDARD.encode(&att.bytes),
                    })
                })
                .collect();
            message_obj["attachments"] = Value::Array(encoded);
        }

        let body = json!({
            "message": message_obj,
            "saveToSentItems": payload.save_to_sent_items,
        });

        self.post_json(&url, access_token, &body).await?;
        Ok(())
    }

    /// Updates read/flagged status on a Microsoft Graph message (`PATCH /me/messages/{id}`).
    pub async fn update_message_flags(
        &self,
        access_token: &SecretString,
        remote_id: &str,
        is_read: Option<bool>,
        is_starred: Option<bool>,
    ) -> PoolbResult<()> {
        let mut patch = serde_json::Map::new();
        if let Some(read) = is_read {
            patch.insert("isRead".to_string(), json!(read));
        }
        if let Some(starred) = is_starred {
            patch.insert(
                "flag".to_string(),
                json!({ "flagStatus": if starred { "flagged" } else { "notFlagged" } }),
            );
        }
        if patch.is_empty() {
            return Ok(());
        }
        let encoded_id = encode_graph_segment(remote_id)?;
        let url = format!("{}/me/messages/{encoded_id}", self.base_url);
        self.patch_json(&url, access_token, &Value::Object(patch))
            .await?;
        Ok(())
    }

    /// Moves a Microsoft Graph message into `destination_folder_id` (`POST /me/messages/{id}/move`).
    pub async fn move_message(
        &self,
        access_token: &SecretString,
        remote_id: &str,
        destination_folder_id: &str,
    ) -> PoolbResult<()> {
        let encoded_id = encode_graph_segment(remote_id)?;
        let url = format!("{}/me/messages/{encoded_id}/move", self.base_url);
        self.post_json(
            &url,
            access_token,
            &json!({ "destinationId": destination_folder_id }),
        )
        .await?;
        Ok(())
    }

    /// Permanently deletes a Microsoft Graph message (`DELETE /me/messages/{id}`).
    pub async fn delete_message(
        &self,
        access_token: &SecretString,
        remote_id: &str,
    ) -> PoolbResult<()> {
        let encoded_id = encode_graph_segment(remote_id)?;
        let url = format!("{}/me/messages/{encoded_id}", self.base_url);
        self.delete_request(&url, access_token).await
    }

    /// Lists Outlook calendars via `GET /me/calendars`.
    pub async fn list_calendars(
        &self,
        account_id: &AccountId,
        access_token: &SecretString,
    ) -> PoolbResult<Vec<Calendar>> {
        let url = format!("{}/me/calendars?$top=50", self.base_url);
        let body = self.get_json(&url, access_token).await?;
        let items = body
            .get("value")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut calendars = Vec::with_capacity(items.len());
        for item in items {
            let dto: GraphCalendarDto = serde_json::from_value(item)?;
            calendars.push(Calendar {
                id: format!("gcal_{}", dto.id),
                account_id: Some(account_id.clone()),
                source: CalendarSource::Outlook,
                remote_id: Some(dto.id),
                name: dto.name,
                color_hex: dto.hex_color.unwrap_or_else(|| "#0A84FF".to_string()),
                is_primary: dto.is_default_calendar,
                is_visible: true,
                is_read_only: !dto.can_edit,
                time_zone: None,
            });
        }
        Ok(calendars)
    }

    /// Lists Outlook calendar events in `[start_ms, end_ms]` via `/me/calendars/{id}/calendarView`.
    pub async fn list_calendar_events(
        &self,
        account_id: &AccountId,
        calendar_id: &CalendarId,
        remote_calendar_id: &str,
        start_ms: TimestampMs,
        end_ms: TimestampMs,
        access_token: &SecretString,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        let start_iso = DateTime::from_timestamp_millis(start_ms)
            .unwrap_or_else(Utc::now)
            .to_rfc3339();
        let end_iso = DateTime::from_timestamp_millis(end_ms)
            .unwrap_or_else(Utc::now)
            .to_rfc3339();

        let url = format!(
            "{}/me/calendars/{remote_calendar_id}/calendarView?startDateTime={start_iso}&endDateTime={end_iso}&$top=200",
            self.base_url
        );
        let body = self.get_json(&url, access_token).await?;
        let items = body
            .get("value")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let now = now_ms();
        let mut events = Vec::with_capacity(items.len());
        for item in items {
            let dto: GraphEventDto = serde_json::from_value(item)?;
            let start_at = parse_graph_dt(&dto.start.date_time).unwrap_or(start_ms);
            let end_at = parse_graph_dt(&dto.end.date_time).unwrap_or(start_at + 3_600_000);
            let organizer = dto.organizer.map(|o| {
                EmailAddress::new(o.email_address.address, o.email_address.name)
            });
            let attendees = dto
                .attendees
                .into_iter()
                .map(|a| Attendee {
                    email: a.email_address.address,
                    name: a.email_address.name,
                    status: map_graph_rsvp(
                        a.status
                            .as_ref()
                            .and_then(|s| s.response.as_deref())
                            .unwrap_or(""),
                    ),
                    is_organizer: false,
                    is_optional: a.kind.as_deref() == Some("optional"),
                    is_self: false,
                })
                .collect();

            let my_rsvp = dto
                .response_status
                .as_ref()
                .and_then(|s| s.response.as_deref())
                .map(map_graph_rsvp);

            let look = match dto.show_as.as_deref() {
                Some("free") => CalendarEventLook::Free,
                Some("tentative") => CalendarEventLook::Awaiting,
                _ => CalendarEventLook::Standard,
            };

            events.push(CalendarEvent {
                id: format!("gev_{}", dto.id),
                calendar_id: calendar_id.clone(),
                account_id: Some(account_id.clone()),
                source: CalendarSource::Outlook,
                remote_id: Some(dto.id),
                remote_etag: dto.change_key,
                ical_uid: dto.ical_uid,
                title: dto.subject.unwrap_or_else(|| "(No title)".to_string()),
                description: dto.body_preview,
                location: dto.location.and_then(|l| l.display_name).filter(|s| !s.is_empty()),
                meeting_url: dto.online_meeting.and_then(|m| m.join_url),
                start_at,
                end_at,
                all_day: dto.is_all_day,
                time_zone: Some(dto.start.time_zone),
                recurrence: None,
                recurrence_master_id: None,
                attendees,
                organizer,
                my_rsvp,
                look,
                is_cancelled: dto.is_cancelled,
                reminder_minutes: dto.reminder_minutes_before_start,
                linked_message_id: None,
                color_override: None,
                can_edit: true,
                created_at: now,
                updated_at: now,
            });
        }

        Ok(events)
    }

    async fn get_json(&self, url: &str, access_token: &SecretString) -> PoolbResult<Value> {
        self.rate_limiter.until_ready().await;
        let (parsed, client) = build_ssrf_pinned_client(
            url,
            true,
            Duration::from_secs(30),
            self.ssrf_policy,
        )
        .await?;

        let resp = client
            .get(parsed)
            .bearer_auth(access_token.expose_secret())
            .header(ACCEPT, "application/json")
            .header("Prefer", r#"IdType="ImmutableId", odata.maxpagesize=200"#)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("MS Graph GET failed: {e}")))?;

        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PoolbError::Unauthorized(format!(
                "MS Graph rejected token with HTTP {}",
                status.as_u16()
            )));
        }
        if status.as_u16() == 429 {
            return Err(PoolbError::RateLimited(
                "MS Graph rate limit exceeded (HTTP 429)".to_string(),
            ));
        }
        if !status.is_success() {
            return Err(PoolbError::Protocol(format!(
                "MS Graph GET returned HTTP {}",
                status.as_u16()
            )));
        }

        resp.json::<Value>()
            .await
            .map_err(|e| PoolbError::Protocol(format!("invalid MS Graph JSON: {e}")))
    }

    async fn post_json(
        &self,
        url: &str,
        access_token: &SecretString,
        payload: &Value,
    ) -> PoolbResult<Option<Value>> {
        self.rate_limiter.until_ready().await;
        let (parsed, client) = build_ssrf_pinned_client(
            url,
            true,
            Duration::from_secs(30),
            self.ssrf_policy,
        )
        .await?;

        let resp = client
            .post(parsed)
            .bearer_auth(access_token.expose_secret())
            .header(CONTENT_TYPE, "application/json")
            .header("Prefer", r#"IdType="ImmutableId""#)
            .json(payload)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("MS Graph POST failed: {e}")))?;

        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PoolbError::Unauthorized(format!(
                "MS Graph rejected token with HTTP {}",
                status.as_u16()
            )));
        }
        if status.as_u16() == 429 {
            return Err(PoolbError::RateLimited(
                "MS Graph rate limit exceeded (HTTP 429)".to_string(),
            ));
        }
        if !status.is_success() {
            return Err(PoolbError::Protocol(format!(
                "MS Graph POST returned HTTP {}",
                status.as_u16()
            )));
        }
        if status.as_u16() == 202 || status.as_u16() == 204 {
            return Ok(None);
        }
        let val = resp.json::<Value>().await.ok();
        Ok(val)
    }

    async fn patch_json(
        &self,
        url: &str,
        access_token: &SecretString,
        payload: &Value,
    ) -> PoolbResult<()> {
        self.rate_limiter.until_ready().await;
        let (parsed, client) = build_ssrf_pinned_client(
            url,
            true,
            Duration::from_secs(30),
            self.ssrf_policy,
        )
        .await?;
        let resp = client
            .patch(parsed)
            .bearer_auth(access_token.expose_secret())
            .header(CONTENT_TYPE, "application/json")
            .header("Prefer", r#"IdType="ImmutableId""#)
            .json(payload)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("MS Graph PATCH failed: {e}")))?;
        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PoolbError::Unauthorized(format!(
                "MS Graph rejected token with HTTP {}",
                status.as_u16()
            )));
        }
        if status.as_u16() == 429 {
            return Err(PoolbError::RateLimited(
                "MS Graph rate limit exceeded (HTTP 429)".to_string(),
            ));
        }
        if !status.is_success() {
            return Err(PoolbError::Protocol(format!(
                "MS Graph PATCH returned HTTP {}",
                status.as_u16()
            )));
        }
        Ok(())
    }

    async fn delete_request(&self, url: &str, access_token: &SecretString) -> PoolbResult<()> {
        self.rate_limiter.until_ready().await;
        let (parsed, client) = build_ssrf_pinned_client(
            url,
            true,
            Duration::from_secs(30),
            self.ssrf_policy,
        )
        .await?;
        let resp = client
            .delete(parsed)
            .bearer_auth(access_token.expose_secret())
            .header("Prefer", r#"IdType="ImmutableId""#)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("MS Graph DELETE failed: {e}")))?;
        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PoolbError::Unauthorized(format!(
                "MS Graph rejected token with HTTP {}",
                status.as_u16()
            )));
        }
        if !status.is_success() && status.as_u16() != 404 {
            return Err(PoolbError::Protocol(format!(
                "MS Graph DELETE returned HTTP {}",
                status.as_u16()
            )));
        }
        Ok(())
    }

    fn dto_to_message(
        &self,
        account_id: &AccountId,
        folder_id: &str,
        dto: GraphMessageDto,
        sanitize_opts: &SanitizeOptions,
    ) -> Message {
        let uid = self.uid_for_remote_id(&dto.id);
        let msg_id = new_id();
        let subject = dto.subject.unwrap_or_default();
        let thread_key = dto
            .conversation_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|c| format!("graph:{c}"))
            .unwrap_or_else(|| compute_thread_key(None, &[], None, &subject));
        let thread_id: ThreadId = format!(
            "thr_{}",
            &blake3::hash(format!("{account_id}:{thread_key}").as_bytes()).to_hex()[..24]
        );

        let from = dto
            .from
            .map(|r| EmailAddress::new(r.email_address.address, r.email_address.name))
            .unwrap_or_else(|| EmailAddress::new("unknown@invalid", None));
        let to = map_graph_recipients(dto.to_recipients);
        let cc = map_graph_recipients(dto.cc_recipients);
        let bcc = map_graph_recipients(dto.bcc_recipients);
        let reply_to = map_graph_recipients(dto.reply_to);

        let date_ms = dto
            .received_date_time
            .as_deref()
            .or(dto.sent_date_time.as_deref())
            .and_then(parse_graph_dt)
            .unwrap_or_else(now_ms);

        let (sanitized_html, plain_text, trackers, tracker_domains, remote_blocked, remote_count, phishing) =
            match dto.body {
                Some(b) if b.content_type.eq_ignore_ascii_case("html") => {
                    let mut opts = sanitize_opts.clone();
                    opts.message_id = Some(msg_id.clone());
                    let s = self.sanitizer.sanitize(&b.content, &opts);
                    let plain = html2text::from_read(b.content.as_bytes(), 100).ok();
                    (
                        Some(s.html),
                        plain,
                        s.trackers_blocked,
                        s.blocked_tracker_domains,
                        s.remote_images_blocked,
                        s.remote_images_count,
                        s.phishing_warnings,
                    )
                }
                Some(b) => (None, Some(b.content), 0, Vec::new(), false, 0, Vec::new()),
                None => (None, None, 0, Vec::new(), false, 0, Vec::new()),
            };

        let is_starred = dto
            .flag
            .as_ref()
            .and_then(|f| f.flag_status.as_deref())
            .is_some_and(|s| s.eq_ignore_ascii_case("flagged"));

        let mut msg = Message {
            id: msg_id,
            thread_id,
            account_id: account_id.clone(),
            folder_id: folder_id.to_string(),
            uid,
            remote_id: Some(dto.id),
            rfc_message_id: dto.internet_message_id.as_deref().map(normalize_msg_id),
            in_reply_to: None,
            references: Vec::new(),
            thread_key,
            from,
            to,
            cc,
            bcc,
            reply_to,
            subject,
            snippet: dto.body_preview.unwrap_or_default(),
            sanitized_html,
            plain_text,
            headers: Default::default(),
            date: date_ms,
            internal_date: date_ms,
            size_bytes: 0,
            is_read: dto.is_read,
            is_starred,
            is_answered: false,
            is_forwarded: false,
            is_draft: dto.is_draft,
            has_attachments: dto.has_attachments,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            list_id: None,
            precedence: None,
            category: MailCategory::Primary,
            triage_group: None,
            label_keys: Vec::new(),
            tracking_blocked_count: trackers,
            blocked_tracker_domains: tracker_domains,
            remote_images_blocked: remote_blocked,
            remote_images_count: remote_count,
            phishing_warnings: phishing,
            auth_status: None,
            inline_cids: Vec::new(),
            attachments: Vec::new(),
            calendar_invite: None,
            body_blob_hash: None,
            ai_summary: None,
        };
        msg.category = classify_category(&msg);
        if let Some(lbl) = crate::rules::category_to_builtin_label(msg.category)
            && !msg.label_keys.iter().any(|k| k == lbl)
        {
            msg.label_keys.push(lbl.to_string());
        }
        msg
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphFolderDto {
    id: String,
    display_name: String,
    #[serde(default)]
    unread_item_count: u32,
    #[serde(default)]
    total_item_count: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphEmailAddr {
    #[serde(default)]
    name: Option<String>,
    address: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphRecipient {
    email_address: GraphEmailAddr,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphBody {
    #[serde(default)]
    content_type: String,
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphFlag {
    flag_status: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphMessageDto {
    id: String,
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    internet_message_id: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    body_preview: Option<String>,
    #[serde(default)]
    body: Option<GraphBody>,
    #[serde(default)]
    from: Option<GraphRecipient>,
    #[serde(default)]
    to_recipients: Vec<GraphRecipient>,
    #[serde(default)]
    cc_recipients: Vec<GraphRecipient>,
    #[serde(default)]
    bcc_recipients: Vec<GraphRecipient>,
    #[serde(default)]
    reply_to: Vec<GraphRecipient>,
    #[serde(default)]
    received_date_time: Option<String>,
    #[serde(default)]
    sent_date_time: Option<String>,
    #[serde(default)]
    is_read: bool,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    has_attachments: bool,
    #[serde(default)]
    flag: Option<GraphFlag>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphCalendarDto {
    id: String,
    name: String,
    #[serde(default)]
    hex_color: Option<String>,
    #[serde(default)]
    is_default_calendar: bool,
    #[serde(default)]
    can_edit: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphDateTimeZone {
    date_time: String,
    #[serde(default)]
    time_zone: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphLocation {
    display_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphOnlineMeeting {
    join_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphResponseStatus {
    response: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphAttendee {
    email_address: GraphEmailAddr,
    #[serde(rename = "type")]
    kind: Option<String>,
    status: Option<GraphResponseStatus>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphEventDto {
    id: String,
    #[serde(default)]
    change_key: Option<String>,
    #[serde(default, rename = "iCalUId")]
    ical_uid: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    body_preview: Option<String>,
    start: GraphDateTimeZone,
    end: GraphDateTimeZone,
    #[serde(default)]
    is_all_day: bool,
    #[serde(default)]
    is_cancelled: bool,
    #[serde(default)]
    show_as: Option<String>,
    #[serde(default)]
    location: Option<GraphLocation>,
    #[serde(default)]
    online_meeting: Option<GraphOnlineMeeting>,
    #[serde(default)]
    organizer: Option<GraphRecipient>,
    #[serde(default)]
    attendees: Vec<GraphAttendee>,
    #[serde(default)]
    response_status: Option<GraphResponseStatus>,
    #[serde(default)]
    reminder_minutes_before_start: Option<u32>,
}

fn map_graph_recipients(list: Vec<GraphRecipient>) -> Vec<EmailAddress> {
    list.into_iter()
        .map(|r| EmailAddress::new(r.email_address.address, r.email_address.name))
        .collect()
}

fn map_outgoing_recipients(list: &[EmailAddress]) -> Vec<Value> {
    list.iter()
        .map(|a| {
            json!({
                "emailAddress": {
                    "address": a.email,
                    "name": a.name.as_deref().unwrap_or(""),
                }
            })
        })
        .collect()
}

fn map_graph_folder_role(name: &str) -> MailboxRole {
    match name.trim().to_ascii_lowercase().as_str() {
        "inbox" => MailboxRole::Inbox,
        "sent items" | "sent" => MailboxRole::Sent,
        "drafts" => MailboxRole::Drafts,
        "archive" => MailboxRole::Archive,
        "junk email" | "junk" => MailboxRole::Junk,
        "deleted items" | "trash" => MailboxRole::Trash,
        "snoozed" => MailboxRole::Snoozed,
        _ => MailboxRole::Other,
    }
}

fn map_graph_rsvp(resp: &str) -> RsvpStatus {
    match resp.to_ascii_lowercase().as_str() {
        "accepted" | "organizer" => RsvpStatus::Accepted,
        "tentativelyaccepted" | "tentative" => RsvpStatus::Tentative,
        "declined" => RsvpStatus::Declined,
        _ => RsvpStatus::NeedsAction,
    }
}

fn encode_graph_segment(raw: &str) -> PoolbResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains(['/', '\\', '?', '#', '\r', '\n', '\0'])
        || trimmed.contains("..")
    {
        return Err(PoolbError::InvalidInput(format!(
            "invalid Graph message identifier: {raw}"
        )));
    }
    let mut out = String::with_capacity(trimmed.len() + 8);
    for b in trimmed.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(out)
}

fn parse_graph_dt(raw: &str) -> Option<TimestampMs> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Some(dt.timestamp_millis());
    }
    // Graph sometimes omits timezone suffix (UTC assumed when Prefer timezone isn't set).
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some(naive.and_utc().timestamp_millis());
    }
    None
}
