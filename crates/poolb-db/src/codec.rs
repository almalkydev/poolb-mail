//! Shared SQLite row-mapping and enum/JSON encoding helpers for `poolb-db`.

use poolb_core::{
    EmailAddress, MailCategory, Message, PoolbError, PoolbResult, Thread,
};
use rusqlite::Row;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub(crate) fn map_sql_err(err: rusqlite::Error) -> PoolbError {
    PoolbError::Storage(format!("SQLite error: {err}"))
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> PoolbResult<String> {
    serde_json::to_string(value)
        .map_err(|e| PoolbError::Storage(format!("JSON encode error: {e}")))
}

pub(crate) fn from_json<T: DeserializeOwned>(json: &str) -> PoolbResult<T> {
    serde_json::from_str(json)
        .map_err(|e| PoolbError::Storage(format!("JSON decode error: {e}")))
}

pub(crate) fn from_json_or_default<T: DeserializeOwned + Default>(json: &str) -> T {
    serde_json::from_str(json).unwrap_or_default()
}

pub(crate) fn enum_to_db<T: Serialize>(val: &T) -> PoolbResult<String> {
    match serde_json::to_value(val)
        .map_err(|e| PoolbError::Storage(format!("enum encode error: {e}")))?
    {
        serde_json::Value::String(s) => Ok(s),
        other => Ok(other.to_string()),
    }
}

pub(crate) fn db_to_enum<T: DeserializeOwned + Default>(raw: &str) -> T {
    serde_json::from_value(serde_json::Value::String(raw.to_string())).unwrap_or_default()
}

pub(crate) fn db_to_enum_strict<T: DeserializeOwned>(raw: &str) -> PoolbResult<T> {
    serde_json::from_value(serde_json::Value::String(raw.to_string()))
        .map_err(|e| PoolbError::Storage(format!("enum decode error for '{raw}': {e}")))
}

/// Flattens `to`, `cc`, and `bcc` email addresses into a single FTS5/search-friendly string.
pub(crate) fn flatten_recipients(
    to: &[EmailAddress],
    cc: &[EmailAddress],
    bcc: &[EmailAddress],
) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(to.len() + cc.len() + bcc.len());
    for addr in to.iter().chain(cc.iter()).chain(bcc.iter()) {
        if let Some(name) = &addr.name
            && !name.trim().is_empty()
        {
            parts.push(name.trim().to_string());
        }
        if !addr.email.trim().is_empty() {
            parts.push(addr.email.trim().to_string());
        }
    }
    parts.join(" ")
}

/// Maps a standard 26-column `threads` SELECT row into `poolb_core::Thread`.
pub(crate) fn row_to_thread(row: &Row<'_>) -> rusqlite::Result<Thread> {
    let participants_json: String = row.get(6)?;
    let last_sender_json: String = row.get(7)?;
    let category_str: String = row.get(18)?;
    let label_keys_json: String = row.get(21)?;

    Ok(Thread {
        id: row.get(0)?,
        account_id: row.get(1)?,
        folder_id: row.get(2)?,
        thread_key: row.get(3)?,
        subject: row.get(4)?,
        snippet: row.get(5)?,
        participants: from_json_or_default(&participants_json),
        last_sender: from_json_or_default(&last_sender_json),
        message_count: row.get::<_, i64>(8)?.max(0) as u32,
        unread_count: row.get::<_, i64>(9)?.max(0) as u32,
        is_read: row.get::<_, i64>(10)? != 0,
        is_starred: row.get::<_, i64>(11)? != 0,
        is_pinned: row.get::<_, i64>(12)? != 0,
        is_muted: row.get::<_, i64>(13)? != 0,
        is_answered: row.get::<_, i64>(14)? != 0,
        is_draft: row.get::<_, i64>(15)? != 0,
        has_attachments: row.get::<_, i64>(16)? != 0,
        has_calendar_invite: row.get::<_, i64>(17)? != 0,
        category: db_to_enum::<MailCategory>(&category_str),
        triage_group: row.get(19)?,
        ai_summary: row.get(20)?,
        label_keys: from_json_or_default(&label_keys_json),
        snooze_until: row.get(22)?,
        follow_up_at: row.get(23)?,
        first_message_at: row.get(24)?,
        last_message_at: row.get(25)?,
    })
}

/// Standard `SELECT` column list for `messages` rows (matching `row_to_message`).
pub(crate) const MESSAGE_SELECT_COLS: &str = "\
    id, thread_id, account_id, folder_id, uid, remote_id, rfc_message_id, in_reply_to, \
    references_json, thread_key, from_json, to_json, cc_json, bcc_json, reply_to_json, \
    subject, snippet, sanitized_html, plain_text, headers_json, date, internal_date, \
    size_bytes, is_read, is_starred, is_answered, is_forwarded, is_draft, has_attachments, \
    list_unsubscribe, list_unsubscribe_post, list_id, precedence, category, triage_group, \
    label_keys_json, tracking_blocked_count, blocked_tracker_domains_json, \
    remote_images_blocked, remote_images_count, phishing_warnings_json, auth_status_json, \
    inline_cids_json, calendar_invite_json, body_blob_hash, ai_summary";

/// Maps a standard 46-column `messages` SELECT row into `poolb_core::Message`
/// (attachments are hydrated separately from the `attachments` table).
pub(crate) fn row_to_message(row: &Row<'_>) -> rusqlite::Result<Message> {
    let references_json: String = row.get(8)?;
    let from_json: String = row.get(10)?;
    let to_json: String = row.get(11)?;
    let cc_json: String = row.get(12)?;
    let bcc_json: String = row.get(13)?;
    let reply_to_json: String = row.get(14)?;
    let headers_json: String = row.get(19)?;
    let category_str: String = row.get(33)?;
    let label_keys_json: String = row.get(35)?;
    let blocked_domains_json: String = row.get(37)?;
    let phishing_json: String = row.get(40)?;
    let auth_status_json: Option<String> = row.get(41)?;
    let inline_cids_json: String = row.get(42)?;
    let calendar_invite_json: Option<String> = row.get(43)?;

    Ok(Message {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        account_id: row.get(2)?,
        folder_id: row.get(3)?,
        uid: row.get::<_, i64>(4)?.max(0) as u64,
        remote_id: row.get(5)?,
        rfc_message_id: row.get(6)?,
        in_reply_to: row.get(7)?,
        references: from_json_or_default(&references_json),
        thread_key: row.get(9)?,
        from: from_json_or_default(&from_json),
        to: from_json_or_default(&to_json),
        cc: from_json_or_default(&cc_json),
        bcc: from_json_or_default(&bcc_json),
        reply_to: from_json_or_default(&reply_to_json),
        subject: row.get(15)?,
        snippet: row.get(16)?,
        sanitized_html: row.get(17)?,
        plain_text: row.get(18)?,
        headers: from_json_or_default(&headers_json),
        date: row.get(20)?,
        internal_date: row.get(21)?,
        size_bytes: row.get::<_, i64>(22)?.max(0) as u64,
        is_read: row.get::<_, i64>(23)? != 0,
        is_starred: row.get::<_, i64>(24)? != 0,
        is_answered: row.get::<_, i64>(25)? != 0,
        is_forwarded: row.get::<_, i64>(26)? != 0,
        is_draft: row.get::<_, i64>(27)? != 0,
        has_attachments: row.get::<_, i64>(28)? != 0,
        list_unsubscribe: row.get(29)?,
        list_unsubscribe_post: row.get(30)?,
        list_id: row.get(31)?,
        precedence: row.get(32)?,
        category: db_to_enum::<MailCategory>(&category_str),
        triage_group: row.get(34)?,
        label_keys: from_json_or_default(&label_keys_json),
        tracking_blocked_count: row.get::<_, i64>(36)?.max(0) as u32,
        blocked_tracker_domains: from_json_or_default(&blocked_domains_json),
        remote_images_blocked: row.get::<_, i64>(38)? != 0,
        remote_images_count: row.get::<_, i64>(39)?.max(0) as u32,
        phishing_warnings: from_json_or_default(&phishing_json),
        auth_status: auth_status_json.and_then(|s| serde_json::from_str(&s).ok()),
        inline_cids: from_json_or_default(&inline_cids_json),
        attachments: Vec::new(),
        calendar_invite: calendar_invite_json.and_then(|s| serde_json::from_str(&s).ok()),
        body_blob_hash: row.get(44)?,
        ai_summary: row.get(45)?,
    })
}
