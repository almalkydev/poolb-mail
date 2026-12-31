//! `MailStore` trait implementation, denormalized `threads` projection engine,
//! two-phase FTS5 backfill, `ai_summaries` (capped at 2000), and `follow_ups` on `PoolbDb`.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;

use async_trait::async_trait;
use poolb_core::{
    AccountId, AccountStorageUsage, Attachment, Draft, DraftId, EmailAddress, Folder, FolderId,
    LabelColor, LabelKey, MailCategory, MailKeepPeriod, MailLabel, MailSearchQuery, MailStore,
    MailboxRole, Message, MessageFlagUpdate, MessageId, OutboxEntry, OutboxId, PageResponse,
    PoolbResult, SearchFolder, SearchFolderCriteria, SnoozedMessage, StorageStats, Thread,
    ThreadId, ThreadListQuery, TimestampMs, TransferJob, now_ms,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params, types::Value};

use crate::PoolbDb;
use crate::codec::{
    MESSAGE_SELECT_COLS, db_to_enum, enum_to_db, flatten_recipients, from_json,
    from_json_or_default, map_sql_err, row_to_message, row_to_thread, to_json,
};
use crate::engine::WritePriority;
use crate::search::build_search_sql;

/// Maximum number of cached AI summaries retained in `ai_summaries` per specification.
pub const MAX_AI_SUMMARIES: usize = 2000;

/// Maps Poolb's 7 built-in sidebar label keys to their corresponding `messages.category` /
/// `threads.category` SQL values so both explicit labels and offline-classified emails
/// populate sidebar label views seamlessly.
fn builtin_label_to_category(key: &str) -> Option<&'static str> {
    match key.trim().to_ascii_lowercase().as_str() {
        "cat:updates" => Some("updates"),
        "cat:receipts" => Some("receipts"),
        "cat:promotions" => Some("promotions"),
        "cat:security" => Some("security"),
        "cat:social" => Some("social"),
        "cat:newsletters" => Some("newsletters"),
        "followup" => Some("waiting_for_reply"),
        _ => None,
    }
}

/// Follow-up nudge record stored in the `follow_ups` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowUpRecord {
    pub id: String,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub due_at: TimestampMs,
    pub dismissed: bool,
    pub created_at: TimestampMs,
}

fn load_attachments_for_messages(
    conn: &Connection,
    message_ids: &[MessageId],
) -> PoolbResult<HashMap<MessageId, Vec<Attachment>>> {
    let mut map: HashMap<MessageId, Vec<Attachment>> = HashMap::new();
    if message_ids.is_empty() {
        return Ok(map);
    }

    let mut stmt = conn
        .prepare_cached(
            "SELECT id, message_id, filename, content_type, size_bytes, content_id,
                    is_inline, blob_hash, downloaded
             FROM attachments
             WHERE message_id = ?1
             ORDER BY id ASC",
        )
        .map_err(map_sql_err)?;

    for mid in message_ids {
        let rows = stmt
            .query_map(params![mid], |row| {
                Ok(Attachment {
                    id: row.get(0)?,
                    message_id: row.get(1)?,
                    filename: row.get(2)?,
                    content_type: row.get(3)?,
                    size_bytes: row.get::<_, i64>(4)?.max(0) as u64,
                    content_id: row.get(5)?,
                    is_inline: row.get::<_, i64>(6)? != 0,
                    blob_hash: row.get(7)?,
                    downloaded: row.get::<_, i64>(8)? != 0,
                })
            })
            .map_err(map_sql_err)?;
        let mut list = Vec::new();
        for item in rows {
            list.push(item.map_err(map_sql_err)?);
        }
        if !list.is_empty() {
            map.insert(mid.clone(), list);
        }
    }

    Ok(map)
}

fn folder_role_priority(role: &str) -> u8 {
    match role {
        "inbox" => 0,
        "important" | "other" => 1,
        "archive" | "all" => 2,
        "sent" => 3,
        "drafts" => 4,
        "snoozed" | "scheduled" => 5,
        "junk" => 6,
        "trash" => 7,
        _ => 2,
    }
}

fn upsert_single_message_row(
    tx: &Transaction<'_>,
    msg: &Message,
    phase1_headers_only: bool,
) -> PoolbResult<()> {
    // Deduplicate IMAP messages (which carry deterministic `imap_*` IDs) against legacy
    // random-UUID rows by (account_id, folder_id, uid) so re-fetching or overlapping UID
    // sync windows never creates duplicate message rows, while leaving non-IMAP rows untouched.
    let existing_by_uid: Option<String> = if msg.uid > 0 && msg.id.starts_with("imap_") {
        tx.prepare_cached(
            "SELECT id FROM messages WHERE account_id = ?1 AND folder_id = ?2 AND uid = ?3 LIMIT 1",
        )
        .map_err(map_sql_err)?
        .query_row(params![msg.account_id, msg.folder_id, msg.uid as i64], |row| {
            row.get(0)
        })
        .optional()
        .map_err(map_sql_err)?
    } else {
        None
    };
    let effective_id: &str = existing_by_uid.as_deref().unwrap_or(msg.id.as_str());

    let references_json = to_json(&msg.references)?;
    let from_json = to_json(&msg.from)?;
    let sender_name = msg.from.name.clone().unwrap_or_default();
    let sender_email = msg.from.email.clone();
    let to_json_s = to_json(&msg.to)?;
    let cc_json_s = to_json(&msg.cc)?;
    let bcc_json_s = to_json(&msg.bcc)?;
    let reply_to_json_s = to_json(&msg.reply_to)?;
    let recipients = flatten_recipients(&msg.to, &msg.cc, &msg.bcc);
    let headers_json = to_json(&msg.headers)?;
    let category = enum_to_db(&msg.category)?;
    let label_keys_json = to_json(&msg.label_keys)?;
    let blocked_domains_json = to_json(&msg.blocked_tracker_domains)?;
    let phishing_json = to_json(&msg.phishing_warnings)?;
    let auth_status_json = msg.auth_status.as_ref().map(to_json).transpose()?;
    let inline_cids_json = to_json(&msg.inline_cids)?;
    let calendar_invite_json = msg.calendar_invite.as_ref().map(to_json).transpose()?;

    let attachment_names = msg
        .attachments
        .iter()
        .map(|a| a.filename.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    let (body_text, fts_version): (&str, i64) = if phase1_headers_only {
        (msg.snippet.as_str(), 1)
    } else if let Some(ref pt) = msg.plain_text {
        (pt.as_str(), 2)
    } else {
        (msg.snippet.as_str(), 1)
    };

    let has_attachments = msg.has_attachments || !msg.attachments.is_empty();

    let mut stmt = tx
        .prepare_cached(
            "INSERT INTO messages (
                id, thread_id, account_id, folder_id, uid, remote_id, rfc_message_id,
                in_reply_to, references_json, thread_key, from_json, sender_name, sender_email,
                to_json, cc_json, bcc_json, reply_to_json, recipients, subject, snippet,
                sanitized_html, plain_text, body_text, attachment_names, fts_indexed_version,
                headers_json, date, internal_date, size_bytes, is_read, is_starred,
                is_answered, is_forwarded, is_draft, has_attachments, list_unsubscribe,
                list_unsubscribe_post, list_id, precedence, category, triage_group,
                label_keys_json, tracking_blocked_count, blocked_tracker_domains_json,
                remote_images_blocked, remote_images_count, phishing_warnings_json,
                auth_status_json, inline_cids_json, calendar_invite_json, body_blob_hash,
                ai_summary
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                ?8, ?9, ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, ?17, ?18, ?19, ?20,
                ?21, ?22, ?23, ?24, ?25,
                ?26, ?27, ?28, ?29, ?30, ?31,
                ?32, ?33, ?34, ?35, ?36,
                ?37, ?38, ?39, ?40, ?41,
                ?42, ?43, ?44,
                ?45, ?46, ?47,
                ?48, ?49, ?50, ?51,
                ?52
             )
             ON CONFLICT(id) DO UPDATE SET
                thread_id = excluded.thread_id,
                account_id = excluded.account_id,
                folder_id = excluded.folder_id,
                uid = excluded.uid,
                remote_id = excluded.remote_id,
                rfc_message_id = excluded.rfc_message_id,
                in_reply_to = excluded.in_reply_to,
                references_json = excluded.references_json,
                thread_key = excluded.thread_key,
                from_json = excluded.from_json,
                sender_name = excluded.sender_name,
                sender_email = excluded.sender_email,
                to_json = excluded.to_json,
                cc_json = excluded.cc_json,
                bcc_json = excluded.bcc_json,
                reply_to_json = excluded.reply_to_json,
                recipients = excluded.recipients,
                subject = excluded.subject,
                snippet = excluded.snippet,
                sanitized_html = excluded.sanitized_html,
                plain_text = excluded.plain_text,
                body_text = excluded.body_text,
                attachment_names = excluded.attachment_names,
                fts_indexed_version = excluded.fts_indexed_version,
                headers_json = excluded.headers_json,
                date = excluded.date,
                internal_date = excluded.internal_date,
                size_bytes = excluded.size_bytes,
                is_read = excluded.is_read,
                is_starred = excluded.is_starred,
                is_answered = excluded.is_answered,
                is_forwarded = excluded.is_forwarded,
                is_draft = excluded.is_draft,
                has_attachments = excluded.has_attachments,
                list_unsubscribe = excluded.list_unsubscribe,
                list_unsubscribe_post = excluded.list_unsubscribe_post,
                list_id = excluded.list_id,
                precedence = excluded.precedence,
                category = excluded.category,
                triage_group = excluded.triage_group,
                label_keys_json = excluded.label_keys_json,
                tracking_blocked_count = excluded.tracking_blocked_count,
                blocked_tracker_domains_json = excluded.blocked_tracker_domains_json,
                remote_images_blocked = excluded.remote_images_blocked,
                remote_images_count = excluded.remote_images_count,
                phishing_warnings_json = excluded.phishing_warnings_json,
                auth_status_json = excluded.auth_status_json,
                inline_cids_json = excluded.inline_cids_json,
                calendar_invite_json = excluded.calendar_invite_json,
                body_blob_hash = excluded.body_blob_hash,
                ai_summary = excluded.ai_summary",
        )
        .map_err(map_sql_err)?;

    stmt.execute(params![
        effective_id,
        msg.thread_id,
        msg.account_id,
        msg.folder_id,
        msg.uid as i64,
        msg.remote_id,
        msg.rfc_message_id,
        msg.in_reply_to,
        references_json,
        msg.thread_key,
        from_json,
        sender_name,
        sender_email,
        to_json_s,
        cc_json_s,
        bcc_json_s,
        reply_to_json_s,
        recipients,
        msg.subject,
        msg.snippet,
        msg.sanitized_html,
        msg.plain_text,
        body_text,
        attachment_names,
        fts_version,
        headers_json,
        msg.date,
        msg.internal_date,
        msg.size_bytes as i64,
        i64::from(msg.is_read),
        i64::from(msg.is_starred),
        i64::from(msg.is_answered),
        i64::from(msg.is_forwarded),
        i64::from(msg.is_draft),
        i64::from(has_attachments),
        msg.list_unsubscribe,
        msg.list_unsubscribe_post,
        msg.list_id,
        msg.precedence,
        category,
        msg.triage_group,
        label_keys_json,
        i64::from(msg.tracking_blocked_count),
        blocked_domains_json,
        i64::from(msg.remote_images_blocked),
        i64::from(msg.remote_images_count),
        phishing_json,
        auth_status_json,
        inline_cids_json,
        calendar_invite_json,
        msg.body_blob_hash,
        msg.ai_summary,
    ])
    .map_err(map_sql_err)?;

    // Sync attachments (skip delete/insert overhead when empty and brand-new)
    if !msg.attachments.is_empty() {
        let mut del_att = tx
            .prepare_cached("DELETE FROM attachments WHERE message_id = ?1")
            .map_err(map_sql_err)?;
        del_att.execute(params![effective_id]).map_err(map_sql_err)?;

        let mut ins_att = tx
            .prepare_cached(
                "INSERT INTO attachments (
                    id, message_id, filename, content_type, size_bytes,
                    content_id, is_inline, blob_hash, downloaded
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .map_err(map_sql_err)?;
        for att in &msg.attachments {
            ins_att
                .execute(params![
                    att.id,
                    effective_id,
                    att.filename,
                    att.content_type,
                    att.size_bytes as i64,
                    att.content_id,
                    i64::from(att.is_inline),
                    att.blob_hash,
                    i64::from(att.downloaded),
                ])
                .map_err(map_sql_err)?;
        }
    }

    // Sync message_labels
    if !msg.label_keys.is_empty() {
        let mut del_lbl = tx
            .prepare_cached("DELETE FROM message_labels WHERE message_id = ?1")
            .map_err(map_sql_err)?;
        del_lbl.execute(params![effective_id]).map_err(map_sql_err)?;

        let mut ins_lbl = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO message_labels (message_id, label_key) VALUES (?1, ?2)",
            )
            .map_err(map_sql_err)?;
        for lk in &msg.label_keys {
            ins_lbl.execute(params![effective_id, lk]).map_err(map_sql_err)?;
        }
    }

    Ok(())
}

/// Inserts or updates a denormalized `threads` projection row + its `thread_labels`.
fn write_thread_projection(tx: &Transaction<'_>, thread: &Thread) -> PoolbResult<()> {
    let participants_json = to_json(&thread.participants)?;
    let last_sender_json = to_json(&thread.last_sender)?;
    let category = enum_to_db(&thread.category)?;
    let label_keys_json = to_json(&thread.label_keys)?;

    let mut stmt = tx
        .prepare_cached(
            "INSERT INTO threads (
                id, account_id, folder_id, thread_key, subject, snippet,
                participants_json, last_sender_json, message_count, unread_count,
                is_read, is_starred, is_pinned, is_muted, is_answered, is_draft,
                has_attachments, has_calendar_invite, category, triage_group,
                ai_summary, label_keys_json, snooze_until, follow_up_at,
                first_message_at, last_message_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10,
                ?11, ?12, ?13, ?14, ?15, ?16,
                ?17, ?18, ?19, ?20,
                ?21, ?22, ?23, ?24,
                ?25, ?26
             )
             ON CONFLICT(id) DO UPDATE SET
                account_id = excluded.account_id,
                folder_id = excluded.folder_id,
                thread_key = excluded.thread_key,
                subject = excluded.subject,
                snippet = excluded.snippet,
                participants_json = excluded.participants_json,
                last_sender_json = excluded.last_sender_json,
                message_count = excluded.message_count,
                unread_count = excluded.unread_count,
                is_read = excluded.is_read,
                is_starred = excluded.is_starred,
                is_pinned = excluded.is_pinned,
                is_muted = excluded.is_muted,
                is_answered = excluded.is_answered,
                is_draft = excluded.is_draft,
                has_attachments = excluded.has_attachments,
                has_calendar_invite = excluded.has_calendar_invite,
                category = excluded.category,
                triage_group = excluded.triage_group,
                ai_summary = excluded.ai_summary,
                label_keys_json = excluded.label_keys_json,
                snooze_until = excluded.snooze_until,
                follow_up_at = excluded.follow_up_at,
                first_message_at = excluded.first_message_at,
                last_message_at = excluded.last_message_at",
        )
        .map_err(map_sql_err)?;

    stmt.execute(params![
        thread.id,
        thread.account_id,
        thread.folder_id,
        thread.thread_key,
        thread.subject,
        thread.snippet,
        participants_json,
        last_sender_json,
        i64::from(thread.message_count),
        i64::from(thread.unread_count),
        i64::from(thread.is_read),
        i64::from(thread.is_starred),
        i64::from(thread.is_pinned),
        i64::from(thread.is_muted),
        i64::from(thread.is_answered),
        i64::from(thread.is_draft),
        i64::from(thread.has_attachments),
        i64::from(thread.has_calendar_invite),
        category,
        thread.triage_group,
        thread.ai_summary,
        label_keys_json,
        thread.snooze_until,
        thread.follow_up_at,
        thread.first_message_at,
        thread.last_message_at,
    ])
    .map_err(map_sql_err)?;

    if !thread.label_keys.is_empty() {
        let mut del_tl = tx
            .prepare_cached("DELETE FROM thread_labels WHERE thread_id = ?1")
            .map_err(map_sql_err)?;
        del_tl.execute(params![thread.id]).map_err(map_sql_err)?;

        let mut ins_tl = tx
            .prepare_cached(
                "INSERT OR IGNORE INTO thread_labels (thread_id, label_key) VALUES (?1, ?2)",
            )
            .map_err(map_sql_err)?;
        for lk in &thread.label_keys {
            ins_tl
                .execute(params![thread.id, lk])
                .map_err(map_sql_err)?;
        }
    } else {
        let mut del_tl = tx
            .prepare_cached("DELETE FROM thread_labels WHERE thread_id = ?1")
            .map_err(map_sql_err)?;
        del_tl.execute(params![thread.id]).map_err(map_sql_err)?;
    }

    Ok(())
}

/// Fast in-memory thread projection rollup for brand-new threads during bulk sync inserts.
fn build_thread_from_messages_in_memory(thread_id: &str, msgs: &[&Message]) -> Thread {
    let mut sorted: Vec<&Message> = msgs.to_vec();
    sorted.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.id.cmp(&b.id)));
    let first = sorted[0];
    let latest = sorted[sorted.len() - 1];

    let mut participants: Vec<EmailAddress> = Vec::new();
    let mut seen_emails: HashSet<String> = HashSet::new();
    let mut unread_count: u32 = 0;
    let mut is_starred = false;
    let mut is_answered = false;
    let mut is_draft = false;
    let mut has_attachments = false;
    let mut has_calendar_invite = false;
    let mut triage_group: Option<String> = None;
    let mut ai_summary: Option<String> = None;
    let mut label_set: BTreeSet<String> = BTreeSet::new();

    for m in &sorted {
        let norm = m.from.normalized_email();
        if !norm.is_empty() && seen_emails.insert(norm) && participants.len() < 16 {
            participants.push(m.from.clone());
        }
        if !m.is_read {
            unread_count = unread_count.saturating_add(1);
        }
        is_starred |= m.is_starred;
        is_answered |= m.is_answered;
        is_draft |= m.is_draft;
        has_attachments |= m.has_attachments || !m.attachments.is_empty();
        has_calendar_invite |= m.calendar_invite.is_some();
        if let Some(ref tg) = m.triage_group {
            triage_group = Some(tg.clone());
        }
        if let Some(ref sum) = m.ai_summary {
            ai_summary = Some(sum.clone());
        }
        for lk in &m.label_keys {
            label_set.insert(lk.clone());
        }
    }

    Thread {
        id: thread_id.to_string(),
        account_id: latest.account_id.clone(),
        folder_id: latest.folder_id.clone(),
        thread_key: latest.thread_key.clone(),
        subject: latest.subject.clone(),
        snippet: latest.snippet.clone(),
        participants,
        last_sender: latest.from.clone(),
        message_count: sorted.len() as u32,
        unread_count,
        is_read: unread_count == 0,
        is_starred,
        is_pinned: false,
        is_muted: false,
        is_answered,
        is_draft,
        has_attachments,
        has_calendar_invite,
        category: latest.category,
        triage_group,
        ai_summary,
        label_keys: label_set.into_iter().collect(),
        snooze_until: None,
        follow_up_at: None,
        first_message_at: first.date,
        last_message_at: latest.date,
    }
}

/// Recomputes a single `threads` projection row from `messages` inside an active transaction,
/// or deletes the thread if no messages remain.
pub(crate) fn recompute_thread_from_db(tx: &Transaction<'_>, thread_id: &str) -> PoolbResult<()> {
    // Preserve existing pin/snooze/follow-up metadata if thread already exists.
    let existing_meta: Option<(i64, Option<i64>, Option<i64>)> = tx
        .prepare_cached("SELECT is_pinned, snooze_until, follow_up_at FROM threads WHERE id = ?1")
        .map_err(map_sql_err)?
        .query_row(params![thread_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()
        .map_err(map_sql_err)?;

    struct MsgProjRow {
        account_id: String,
        folder_id: String,
        folder_role: String,
        thread_key: String,
        from: EmailAddress,
        subject: String,
        snippet: String,
        date: i64,
        is_read: bool,
        is_starred: bool,
        is_muted: bool,
        is_answered: bool,
        is_draft: bool,
        has_attachments: bool,
        has_calendar_invite: bool,
        category: MailCategory,
        triage_group: Option<String>,
        ai_summary: Option<String>,
        label_keys: Vec<String>,
    }

    let rows: Vec<MsgProjRow> = {
        let mut stmt = tx
            .prepare_cached(
                "SELECT m.account_id, m.folder_id, COALESCE(f.role, 'other'), m.thread_key,
                        m.from_json, m.subject, m.snippet, m.date,
                        m.is_read, m.is_starred, m.is_muted, m.is_answered, m.is_draft,
                        m.has_attachments, m.calendar_invite_json IS NOT NULL, m.category,
                        m.triage_group, m.ai_summary, m.label_keys_json
                 FROM messages m
                 LEFT JOIN folders f ON f.id = m.folder_id
                 WHERE m.thread_id = ?1
                 ORDER BY m.date ASC, m.id ASC",
            )
            .map_err(map_sql_err)?;
        let iter = stmt
            .query_map(params![thread_id], |row| {
                let from_json: String = row.get(4)?;
                let cat_str: String = row.get(15)?;
                let labels_json: String = row.get(18)?;
                Ok(MsgProjRow {
                    account_id: row.get(0)?,
                    folder_id: row.get(1)?,
                    folder_role: row.get(2)?,
                    thread_key: row.get(3)?,
                    from: from_json_or_default(&from_json),
                    subject: row.get(5)?,
                    snippet: row.get(6)?,
                    date: row.get(7)?,
                    is_read: row.get::<_, i64>(8)? != 0,
                    is_starred: row.get::<_, i64>(9)? != 0,
                    is_muted: row.get::<_, i64>(10)? != 0,
                    is_answered: row.get::<_, i64>(11)? != 0,
                    is_draft: row.get::<_, i64>(12)? != 0,
                    has_attachments: row.get::<_, i64>(13)? != 0,
                    has_calendar_invite: row.get::<_, i64>(14)? != 0,
                    category: db_to_enum::<MailCategory>(&cat_str),
                    triage_group: row.get(16)?,
                    ai_summary: row.get(17)?,
                    label_keys: from_json_or_default(&labels_json),
                })
            })
            .map_err(map_sql_err)?;
        let mut out = Vec::new();
        for item in iter {
            out.push(item.map_err(map_sql_err)?);
        }
        out
    };

    if rows.is_empty() {
        tx.execute("DELETE FROM threads WHERE id = ?1", params![thread_id])
            .map_err(map_sql_err)?;
        return Ok(());
    }

    let first = &rows[0];
    let latest = &rows[rows.len() - 1];
    // Preserve Inbox visibility when a thread spans Inbox + Sent (e.g. after replying) or
    // Inbox + Junk/Trash, picking the newest message within the highest-priority folder role.
    let best_folder_row = rows
        .iter()
        .min_by(|a, b| {
            folder_role_priority(&a.folder_role)
                .cmp(&folder_role_priority(&b.folder_role))
                .then_with(|| b.date.cmp(&a.date))
        })
        .unwrap_or(latest);
    let mut participants: Vec<EmailAddress> = Vec::new();
    let mut seen_emails: HashSet<String> = HashSet::new();
    let mut unread_count: u32 = 0;
    let mut is_starred = false;
    let mut is_muted = false;
    let mut is_answered = false;
    let mut is_draft = false;
    let mut has_attachments = false;
    let mut has_calendar_invite = false;
    let mut triage_group: Option<String> = None;
    let mut ai_summary: Option<String> = None;
    let mut label_set: BTreeSet<String> = BTreeSet::new();

    for m in &rows {
        let norm = m.from.normalized_email();
        if !norm.is_empty() && seen_emails.insert(norm) && participants.len() < 16 {
            participants.push(m.from.clone());
        }
        if !m.is_read {
            unread_count = unread_count.saturating_add(1);
        }
        is_starred |= m.is_starred;
        is_muted |= m.is_muted;
        is_answered |= m.is_answered;
        is_draft |= m.is_draft;
        has_attachments |= m.has_attachments;
        has_calendar_invite |= m.has_calendar_invite;
        if let Some(ref tg) = m.triage_group {
            triage_group = Some(tg.clone());
        }
        if let Some(ref sum) = m.ai_summary {
            ai_summary = Some(sum.clone());
        }
        for lk in &m.label_keys {
            label_set.insert(lk.clone());
        }
    }

    let (is_pinned, snooze_until, follow_up_at) = existing_meta.unwrap_or((0, None, None));

    let thread = Thread {
        id: thread_id.to_string(),
        account_id: latest.account_id.clone(),
        folder_id: best_folder_row.folder_id.clone(),
        thread_key: latest.thread_key.clone(),
        subject: latest.subject.clone(),
        snippet: latest.snippet.clone(),
        participants,
        last_sender: latest.from.clone(),
        message_count: rows.len() as u32,
        unread_count,
        is_read: unread_count == 0,
        is_starred,
        is_pinned: is_pinned != 0,
        is_muted,
        is_answered,
        is_draft,
        has_attachments,
        has_calendar_invite,
        category: latest.category,
        triage_group,
        ai_summary,
        label_keys: label_set.into_iter().collect(),
        snooze_until,
        follow_up_at,
        first_message_at: first.date,
        last_message_at: latest.date,
    };

    write_thread_projection(tx, &thread)
}

fn recompute_folder_and_account_counts(
    tx: &Transaction<'_>,
    folder_ids: &HashSet<FolderId>,
    account_ids: &HashSet<AccountId>,
) -> PoolbResult<()> {
    {
        let mut stmt = tx
            .prepare_cached(
                "UPDATE folders
                 SET total_count = MAX(total_count, (SELECT COUNT(*) FROM messages WHERE folder_id = ?1)),
                     unread_count = (SELECT COUNT(*) FROM messages WHERE folder_id = ?1 AND is_read = 0)
                 WHERE id = ?1",
            )
            .map_err(map_sql_err)?;
        for fid in folder_ids {
            stmt.execute(params![fid]).map_err(map_sql_err)?;
        }
    }
    {
        let mut stmt = tx
            .prepare_cached(
                "UPDATE accounts
                 SET unread_count = (
                     SELECT COALESCE(SUM(unread_count), 0)
                     FROM folders
                     WHERE account_id = ?1 AND role = 'inbox'
                 )
                 WHERE id = ?1",
            )
            .map_err(map_sql_err)?;
        for aid in account_ids {
            stmt.execute(params![aid]).map_err(map_sql_err)?;
        }
    }
    Ok(())
}

fn encode_thread_cursor(t: &Thread) -> String {
    format!("{}:{}:{}", i64::from(t.is_pinned), t.last_message_at, t.id)
}

fn decode_thread_cursor(cursor: &str) -> Option<(i64, i64, String)> {
    let mut parts = cursor.splitn(3, ':');
    let pinned: i64 = parts.next()?.parse().ok()?;
    let ts: i64 = parts.next()?.parse().ok()?;
    let id = parts.next()?.to_string();
    if id.is_empty() {
        return None;
    }
    Some((pinned, ts, id))
}

#[async_trait]
impl MailStore for PoolbDb {
    async fn list_folders(&self, account_id: Option<&AccountId>) -> PoolbResult<Vec<Folder>> {
        let account_id = account_id.cloned();
        self.engine
            .read(move |conn| {
                let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<Folder> {
                    let role_str: String = row.get(5)?;
                    Ok(Folder {
                        id: row.get(0)?,
                        account_id: row.get(1)?,
                        path: row.get(2)?,
                        name: row.get(3)?,
                        delimiter: row.get(4)?,
                        role: db_to_enum::<MailboxRole>(&role_str),
                        is_selectable: row.get::<_, i64>(6)? != 0,
                        show_in_sidebar: row.get::<_, i64>(7)? != 0,
                        uid_validity: row.get::<_, i64>(8)?.max(0) as u32,
                        uid_next: row.get::<_, i64>(9)?.max(0) as u32,
                        highest_modseq: row.get::<_, Option<i64>>(10)?.map(|v| v.max(0) as u64),
                        delta_link: row.get(11)?,
                        unread_count: row.get::<_, i64>(12)?.max(0) as u32,
                        total_count: row.get::<_, i64>(13)?.max(0) as u32,
                        sort_order: row.get(14)?,
                    })
                };

                let mut out = Vec::new();
                if let Some(acc_id) = account_id {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT id, account_id, path, name, delimiter, role, is_selectable,
                                    show_in_sidebar, uid_validity, uid_next, highest_modseq,
                                    delta_link, unread_count, total_count, sort_order
                             FROM folders
                             WHERE account_id = ?1
                             ORDER BY sort_order ASC, name COLLATE NOCASE ASC",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map(params![acc_id], map_row)
                        .map_err(map_sql_err)?;
                    for item in rows {
                        out.push(item.map_err(map_sql_err)?);
                    }
                } else {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT id, account_id, path, name, delimiter, role, is_selectable,
                                    show_in_sidebar, uid_validity, uid_next, highest_modseq,
                                    delta_link, unread_count, total_count, sort_order
                             FROM folders
                             ORDER BY account_id ASC, sort_order ASC, name COLLATE NOCASE ASC",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt.query_map([], map_row).map_err(map_sql_err)?;
                    for item in rows {
                        out.push(item.map_err(map_sql_err)?);
                    }
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_folder(&self, folder: &Folder) -> PoolbResult<()> {
        let f = folder.clone();
        self.engine
            .write_interactive(move |conn| {
                let role = enum_to_db(&f.role)?;
                conn.execute(
                    "INSERT INTO folders (
                        id, account_id, path, name, delimiter, role, is_selectable,
                        show_in_sidebar, uid_validity, uid_next, highest_modseq, delta_link,
                        unread_count, total_count, sort_order
                     ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                        ?8, ?9, ?10, ?11, ?12,
                        ?13, ?14, ?15
                     )
                     ON CONFLICT(id) DO UPDATE SET
                        account_id = excluded.account_id,
                        path = excluded.path,
                        name = excluded.name,
                        delimiter = excluded.delimiter,
                        role = excluded.role,
                        is_selectable = excluded.is_selectable,
                        show_in_sidebar = excluded.show_in_sidebar,
                        uid_validity = excluded.uid_validity,
                        uid_next = excluded.uid_next,
                        highest_modseq = excluded.highest_modseq,
                        delta_link = excluded.delta_link,
                        unread_count = excluded.unread_count,
                        total_count = excluded.total_count,
                        sort_order = excluded.sort_order",
                    params![
                        f.id,
                        f.account_id,
                        f.path,
                        f.name,
                        f.delimiter,
                        role,
                        i64::from(f.is_selectable),
                        i64::from(f.show_in_sidebar),
                        i64::from(f.uid_validity),
                        i64::from(f.uid_next),
                        f.highest_modseq.map(|v| v as i64),
                        f.delta_link,
                        i64::from(f.unread_count),
                        i64::from(f.total_count),
                        f.sort_order,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_folder(&self, folder_id: &FolderId) -> PoolbResult<()> {
        let folder_id = folder_id.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                // Explicitly delete messages first so FTS5 AFTER DELETE triggers fire!
                tx.execute(
                    "DELETE FROM messages WHERE folder_id = ?1",
                    params![folder_id],
                )
                .map_err(map_sql_err)?;
                tx.execute(
                    "DELETE FROM threads WHERE folder_id = ?1",
                    params![folder_id],
                )
                .map_err(map_sql_err)?;
                tx.execute("DELETE FROM folders WHERE id = ?1", params![folder_id])
                    .map_err(map_sql_err)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_threads(&self, query: &ThreadListQuery) -> PoolbResult<PageResponse<Thread>> {
        let q = query.clone();
        self.engine
            .read(move |conn| {
                let limit = if q.limit == 0 { 50 } else { q.limit.min(500) };

                // Fast path: single-account + single-folder scan using covering index
                // `idx_threads_folder_date(account_id, folder_id, is_pinned DESC, last_message_at DESC)`
                let is_simple_folder_page = q.folder_id.is_some()
                    && q.mailbox_role.is_none()
                    && q.category.is_none()
                    && q.categories.is_none()
                    && q.label_key.is_none()
                    && q.triage_group.is_none()
                    && !q.unread_only
                    && !q.starred_only
                    && !q.with_attachments
                    && q.account_ids.as_ref().is_none_or(|a| a.len() == 1);

                if is_simple_folder_page
                    && let Some(ref fid) = q.folder_id
                    && let Some(acc_id) = q.account_ids.as_ref().and_then(|a| a.first())
                {
                    let mut items = Vec::with_capacity(limit as usize + 1);
                    if let Some(ref cursor) = q.cursor
                        && let Some((pinned, ts, last_id)) = decode_thread_cursor(cursor)
                    {
                        let mut stmt = conn
                            .prepare_cached(
                                "SELECT id, account_id, folder_id, thread_key, subject, snippet,
                                        participants_json, last_sender_json, message_count, unread_count,
                                        is_read, is_starred, is_pinned, is_muted, is_answered, is_draft,
                                        has_attachments, has_calendar_invite, category, triage_group,
                                        ai_summary, label_keys_json, snooze_until, follow_up_at,
                                        first_message_at, last_message_at
                                 FROM threads
                                 WHERE account_id = ?1 AND folder_id = ?2
                                   AND (is_pinned < ?3
                                        OR (is_pinned = ?3 AND last_message_at < ?4)
                                        OR (is_pinned = ?3 AND last_message_at = ?4 AND id < ?5))
                                 ORDER BY is_pinned DESC, last_message_at DESC, id DESC
                                 LIMIT ?6",
                            )
                            .map_err(map_sql_err)?;
                        let rows = stmt
                            .query_map(
                                params![acc_id, fid, pinned, ts, last_id, i64::from(limit) + 1],
                                row_to_thread,
                            )
                            .map_err(map_sql_err)?;
                        for item in rows {
                            items.push(item.map_err(map_sql_err)?);
                        }
                    } else {
                        let mut stmt = conn
                            .prepare_cached(
                                "SELECT id, account_id, folder_id, thread_key, subject, snippet,
                                        participants_json, last_sender_json, message_count, unread_count,
                                        is_read, is_starred, is_pinned, is_muted, is_answered, is_draft,
                                        has_attachments, has_calendar_invite, category, triage_group,
                                        ai_summary, label_keys_json, snooze_until, follow_up_at,
                                        first_message_at, last_message_at
                                 FROM threads
                                 WHERE account_id = ?1 AND folder_id = ?2
                                 ORDER BY is_pinned DESC, last_message_at DESC, id DESC
                                 LIMIT ?3",
                            )
                            .map_err(map_sql_err)?;
                        let rows = stmt
                            .query_map(params![acc_id, fid, i64::from(limit) + 1], row_to_thread)
                            .map_err(map_sql_err)?;
                        for item in rows {
                            items.push(item.map_err(map_sql_err)?);
                        }
                    }

                    let next_cursor = if items.len() > limit as usize {
                        items.truncate(limit as usize);
                        items.last().map(encode_thread_cursor)
                    } else {
                        None
                    };

                    return Ok(PageResponse {
                        items,
                        next_cursor,
                        total_estimate: None,
                    });
                }

                // General parameterized thread query supporting all filter combinations.
                let mut params: Vec<Value> = Vec::new();
                let mut where_parts: Vec<String> = Vec::new();
                let mut join_folders = false;

                if let Some(ref account_ids) = q.account_ids {
                    if account_ids.is_empty() {
                        return Ok(PageResponse {
                            items: Vec::new(),
                            next_cursor: None,
                            total_estimate: Some(0),
                        });
                    }
                    let phs: Vec<String> = account_ids
                        .iter()
                        .map(|id| {
                            params.push(Value::Text(id.clone()));
                            format!("?{}", params.len())
                        })
                        .collect();
                    where_parts.push(format!("t.account_id IN ({})", phs.join(", ")));
                }

                if let Some(ref fid) = q.folder_id {
                    params.push(Value::Text(fid.clone()));
                    where_parts.push(format!("t.folder_id = ?{}", params.len()));
                }

                if let Some(role) = q.mailbox_role {
                    match role {
                        MailboxRole::Flagged => {
                            join_folders = true;
                            where_parts.push(
                                "(t.is_starred = 1 OR f.role = 'flagged') AND f.role <> 'trash'"
                                    .to_string(),
                            );
                        }
                        MailboxRole::Archive => {
                            join_folders = true;
                            where_parts.push("f.role IN ('archive', 'all')".to_string());
                        }
                        MailboxRole::Snoozed => {
                            join_folders = true;
                            where_parts.push(
                                "(t.snooze_until IS NOT NULL OR f.role = 'snoozed') AND f.role <> 'trash'"
                                    .to_string(),
                            );
                        }
                        MailboxRole::All => {
                            join_folders = true;
                            where_parts.push("f.role NOT IN ('trash', 'junk')".to_string());
                        }
                        MailboxRole::Sent => {
                            join_folders = true;
                            where_parts.push(
                                "(f.role = 'sent' OR EXISTS (SELECT 1 FROM messages ms JOIN folders mf ON mf.id = ms.folder_id WHERE ms.thread_id = t.id AND mf.role = 'sent')) AND f.role <> 'trash'"
                                    .to_string(),
                            );
                        }
                        MailboxRole::WaitingForReply => {
                            where_parts.push(
                                "(t.follow_up_at IS NOT NULL OR t.category = 'waiting_for_reply')"
                                    .to_string(),
                            );
                        }
                        other => {
                            join_folders = true;
                            params.push(Value::Text(enum_to_db(&other)?));
                            where_parts.push(format!("f.role = ?{}", params.len()));
                        }
                    }
                }

                if let Some(cat) = q.category {
                    params.push(Value::Text(enum_to_db(&cat)?));
                    where_parts.push(format!("t.category = ?{}", params.len()));
                }

                if let Some(ref cats) = q.categories
                    && !cats.is_empty()
                {
                    let mut phs = Vec::with_capacity(cats.len());
                    for c in cats {
                        params.push(Value::Text(enum_to_db(c)?));
                        phs.push(format!("?{}", params.len()));
                    }
                    where_parts.push(format!("t.category IN ({})", phs.join(", ")));
                }

                if let Some(ref lk) = q.label_key {
                    if q.folder_id.is_none() && q.mailbox_role.is_none() {
                        join_folders = true;
                        where_parts.push("f.role NOT IN ('trash', 'junk')".to_string());
                    }
                    params.push(Value::Text(lk.clone()));
                    let p = params.len();
                    if lk == "followup" {
                        where_parts.push(format!(
                            "(EXISTS (SELECT 1 FROM thread_labels tl WHERE tl.thread_id = t.id AND tl.label_key = ?{p}) \
                              OR t.category = 'waiting_for_reply' OR t.follow_up_at IS NOT NULL)"
                        ));
                    } else if let Some(cat) = builtin_label_to_category(lk) {
                        where_parts.push(format!(
                            "(EXISTS (SELECT 1 FROM thread_labels tl WHERE tl.thread_id = t.id AND tl.label_key = ?{p}) \
                              OR t.category = '{cat}')"
                        ));
                    } else {
                        where_parts.push(format!(
                            "EXISTS (SELECT 1 FROM thread_labels tl WHERE tl.thread_id = t.id AND tl.label_key = ?{p})"
                        ));
                    }
                }

                if let Some(ref tg) = q.triage_group {
                    params.push(Value::Text(tg.clone()));
                    where_parts.push(format!("t.triage_group = ?{}", params.len()));
                }

                if q.unread_only {
                    where_parts.push("t.is_read = 0".to_string());
                }
                if q.starred_only {
                    where_parts.push("t.is_starred = 1".to_string());
                }
                if q.with_attachments {
                    where_parts.push("t.has_attachments = 1".to_string());
                }

                if let Some(ref cursor) = q.cursor
                    && let Some((pinned, ts, last_id)) = decode_thread_cursor(cursor)
                {
                    params.push(Value::Integer(pinned));
                    let p_pin = format!("?{}", params.len());
                    params.push(Value::Integer(ts));
                    let p_ts = format!("?{}", params.len());
                    params.push(Value::Text(last_id));
                    let p_id = format!("?{}", params.len());
                    where_parts.push(format!(
                        "(t.is_pinned < {p_pin} \
                          OR (t.is_pinned = {p_pin} AND t.last_message_at < {p_ts}) \
                          OR (t.is_pinned = {p_pin} AND t.last_message_at = {p_ts} AND t.id < {p_id}))"
                    ));
                }

                let join_sql = if join_folders {
                    "JOIN folders f ON f.id = t.folder_id"
                } else {
                    ""
                };
                let where_sql = if where_parts.is_empty() {
                    "1 = 1".to_string()
                } else {
                    where_parts.join(" AND ")
                };

                params.push(Value::Integer(i64::from(limit) + 1));
                let p_lim = format!("?{}", params.len());

                let sql = format!(
                    "SELECT t.id, t.account_id, t.folder_id, t.thread_key, t.subject, t.snippet,
                            t.participants_json, t.last_sender_json, t.message_count, t.unread_count,
                            t.is_read, t.is_starred, t.is_pinned, t.is_muted, t.is_answered, t.is_draft,
                            t.has_attachments, t.has_calendar_invite, t.category, t.triage_group,
                            t.ai_summary, t.label_keys_json, t.snooze_until, t.follow_up_at,
                            t.first_message_at, t.last_message_at
                     FROM threads t
                     {join_sql}
                     WHERE {where_sql}
                     ORDER BY t.is_pinned DESC, t.last_message_at DESC, t.id DESC
                     LIMIT {p_lim}"
                );

                let mut stmt = conn.prepare(&sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(params), row_to_thread)
                    .map_err(map_sql_err)?;
                let mut items = Vec::with_capacity(limit as usize + 1);
                for item in rows {
                    items.push(item.map_err(map_sql_err)?);
                }

                let next_cursor = if items.len() > limit as usize {
                    items.truncate(limit as usize);
                    items.last().map(encode_thread_cursor)
                } else {
                    None
                };

                Ok(PageResponse {
                    items,
                    next_cursor,
                    total_estimate: None,
                })
            })
            .await
    }

    async fn get_thread(&self, thread_id: &ThreadId) -> PoolbResult<Option<Thread>> {
        let thread_id = thread_id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, account_id, folder_id, thread_key, subject, snippet,
                                participants_json, last_sender_json, message_count, unread_count,
                                is_read, is_starred, is_pinned, is_muted, is_answered, is_draft,
                                has_attachments, has_calendar_invite, category, triage_group,
                                ai_summary, label_keys_json, snooze_until, follow_up_at,
                                first_message_at, last_message_at
                         FROM threads
                         WHERE id = ?1",
                    )
                    .map_err(map_sql_err)?;
                stmt.query_row(params![thread_id], row_to_thread)
                    .optional()
                    .map_err(map_sql_err)
            })
            .await
    }

    async fn get_thread_messages(&self, thread_id: &ThreadId) -> PoolbResult<Vec<Message>> {
        let thread_id = thread_id.clone();
        self.engine
            .read(move |conn| {
                let sql = format!(
                    "SELECT {MESSAGE_SELECT_COLS} FROM messages WHERE thread_id = ?1 ORDER BY date ASC, id ASC"
                );
                let mut stmt = conn.prepare_cached(&sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(params![thread_id], row_to_message)
                    .map_err(map_sql_err)?;
                let mut msgs = Vec::new();
                for item in rows {
                    msgs.push(item.map_err(map_sql_err)?);
                }
                let ids: Vec<MessageId> = msgs.iter().map(|m| m.id.clone()).collect();
                let mut att_map = load_attachments_for_messages(conn, &ids)?;
                for m in &mut msgs {
                    if let Some(atts) = att_map.remove(&m.id) {
                        m.attachments = atts;
                    }
                }
                Ok(msgs)
            })
            .await
    }

    async fn get_message(&self, message_id: &MessageId) -> PoolbResult<Option<Message>> {
        let message_id = message_id.clone();
        self.engine
            .read(move |conn| {
                let sql = format!("SELECT {MESSAGE_SELECT_COLS} FROM messages WHERE id = ?1");
                let mut stmt = conn.prepare_cached(&sql).map_err(map_sql_err)?;
                let mut msg = stmt
                    .query_row(params![message_id], row_to_message)
                    .optional()
                    .map_err(map_sql_err)?;
                if let Some(ref mut m) = msg {
                    let mut att_map = load_attachments_for_messages(conn, std::slice::from_ref(&m.id))?;
                    if let Some(atts) = att_map.remove(&m.id) {
                        m.attachments = atts;
                    }
                }
                Ok(msg)
            })
            .await
    }

    async fn upsert_messages(&self, messages: &[Message]) -> PoolbResult<Vec<ThreadId>> {
        self.upsert_messages_internal(messages, false).await
    }

    async fn delete_messages(&self, message_ids: &[MessageId]) -> PoolbResult<()> {
        if message_ids.is_empty() {
            return Ok(());
        }
        let ids = message_ids.to_vec();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();
                let mut affected_folders: HashSet<FolderId> = HashSet::new();
                let mut affected_accounts: HashSet<AccountId> = HashSet::new();

                {
                    let mut sel = tx
                        .prepare_cached(
                            "SELECT thread_id, folder_id, account_id FROM messages WHERE id = ?1",
                        )
                        .map_err(map_sql_err)?;
                    let mut del = tx
                        .prepare_cached("DELETE FROM messages WHERE id = ?1")
                        .map_err(map_sql_err)?;
                    for mid in &ids {
                        if let Some((tid, fid, aid)) = sel
                            .query_row(params![mid], |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                ))
                            })
                            .optional()
                            .map_err(map_sql_err)?
                        {
                            affected_threads.insert(tid);
                            affected_folders.insert(fid);
                            affected_accounts.insert(aid);
                            del.execute(params![mid]).map_err(map_sql_err)?;
                        }
                    }
                }

                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }
                recompute_folder_and_account_counts(&tx, &affected_folders, &affected_accounts)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn update_message_flags(&self, update: &MessageFlagUpdate) -> PoolbResult<()> {
        if update.message_ids.is_empty() {
            return Ok(());
        }
        let upd = update.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();
                let mut affected_folders: HashSet<FolderId> = HashSet::new();
                let mut affected_accounts: HashSet<AccountId> = HashSet::new();

                {
                    let mut sel = tx
                        .prepare_cached(
                            "SELECT thread_id, folder_id, account_id FROM messages WHERE id = ?1",
                        )
                        .map_err(map_sql_err)?;
                    let mut upd_stmt = tx
                        .prepare_cached(
                            "UPDATE messages
                             SET is_read = COALESCE(?2, is_read),
                                 is_starred = COALESCE(?3, is_starred),
                                 is_answered = COALESCE(?4, is_answered),
                                 is_muted = COALESCE(?5, is_muted)
                             WHERE id = ?1",
                        )
                        .map_err(map_sql_err)?;

                    for mid in &upd.message_ids {
                        if let Some((tid, fid, aid)) = sel
                            .query_row(params![mid], |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                ))
                            })
                            .optional()
                            .map_err(map_sql_err)?
                        {
                            upd_stmt
                                .execute(params![
                                    mid,
                                    upd.is_read.map(i64::from),
                                    upd.is_starred.map(i64::from),
                                    upd.is_answered.map(i64::from),
                                    upd.is_muted.map(i64::from),
                                ])
                                .map_err(map_sql_err)?;
                            affected_threads.insert(tid);
                            affected_folders.insert(fid);
                            affected_accounts.insert(aid);
                        }
                    }
                }

                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }
                recompute_folder_and_account_counts(&tx, &affected_folders, &affected_accounts)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn move_messages_local(
        &self,
        message_ids: &[MessageId],
        target_folder_id: &FolderId,
    ) -> PoolbResult<()> {
        if message_ids.is_empty() {
            return Ok(());
        }
        let ids = message_ids.to_vec();
        let target_folder = target_folder_id.clone();

        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();
                let mut affected_folders: HashSet<FolderId> = HashSet::new();
                let mut affected_accounts: HashSet<AccountId> = HashSet::new();
                affected_folders.insert(target_folder.clone());

                {
                    let mut sel = tx
                        .prepare_cached(
                            "SELECT thread_id, folder_id, account_id FROM messages WHERE id = ?1",
                        )
                        .map_err(map_sql_err)?;
                    let mut upd = tx
                        .prepare_cached("UPDATE messages SET folder_id = ?2 WHERE id = ?1")
                        .map_err(map_sql_err)?;

                    for mid in &ids {
                        if let Some((tid, old_fid, aid)) = sel
                            .query_row(params![mid], |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                ))
                            })
                            .optional()
                            .map_err(map_sql_err)?
                        {
                            upd.execute(params![mid, target_folder])
                                .map_err(map_sql_err)?;
                            affected_threads.insert(tid);
                            affected_folders.insert(old_fid);
                            affected_accounts.insert(aid);
                        }
                    }
                }

                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }
                recompute_folder_and_account_counts(&tx, &affected_folders, &affected_accounts)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn set_message_labels(
        &self,
        message_ids: &[MessageId],
        add: &[LabelKey],
        remove: &[LabelKey],
    ) -> PoolbResult<()> {
        if message_ids.is_empty() || (add.is_empty() && remove.is_empty()) {
            return Ok(());
        }
        let ids = message_ids.to_vec();
        let add = add.to_vec();
        let remove = remove.to_vec();

        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();

                {
                    let mut sel = tx
                        .prepare_cached(
                            "SELECT thread_id, label_keys_json, category FROM messages WHERE id = ?1",
                        )
                        .map_err(map_sql_err)?;
                    let mut ins_lbl = tx
                        .prepare_cached(
                            "INSERT OR IGNORE INTO message_labels (message_id, label_key) VALUES (?1, ?2)",
                        )
                        .map_err(map_sql_err)?;
                    let mut del_lbl = tx
                        .prepare_cached(
                            "DELETE FROM message_labels WHERE message_id = ?1 AND label_key = ?2",
                        )
                        .map_err(map_sql_err)?;
                    let mut upd_msg = tx
                        .prepare_cached(
                            "UPDATE messages SET label_keys_json = ?2, category = ?3 WHERE id = ?1",
                        )
                        .map_err(map_sql_err)?;

                    for mid in &ids {
                        if let Some((tid, existing_json, mut current_cat)) = sel
                            .query_row(params![mid], |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                ))
                            })
                            .optional()
                            .map_err(map_sql_err)?
                        {
                            let mut set: BTreeSet<String> =
                                from_json_or_default::<Vec<String>>(&existing_json)
                                    .into_iter()
                                    .collect();
                            for k in &add {
                                if let Some(new_cat) = builtin_label_to_category(k) {
                                    // Keep message category in sync when applying a built-in category label
                                    if k.starts_with("cat:") {
                                        let old_cat_keys: Vec<String> = set
                                            .iter()
                                            .filter(|existing| existing.starts_with("cat:") && *existing != k)
                                            .cloned()
                                            .collect();
                                        for old_k in old_cat_keys {
                                            set.remove(&old_k);
                                            del_lbl.execute(params![mid, old_k]).map_err(map_sql_err)?;
                                        }
                                    }
                                    current_cat = new_cat.to_string();
                                }
                                set.insert(k.clone());
                                ins_lbl.execute(params![mid, k]).map_err(map_sql_err)?;
                            }
                            for k in &remove {
                                set.remove(k);
                                del_lbl.execute(params![mid, k]).map_err(map_sql_err)?;
                                if let Some(rem_cat) = builtin_label_to_category(k)
                                    && current_cat == rem_cat
                                {
                                    current_cat = "primary".to_string();
                                }
                            }
                            let new_vec: Vec<String> = set.into_iter().collect();
                            let new_json = to_json(&new_vec)?;
                            upd_msg
                                .execute(params![mid, new_json, current_cat])
                                .map_err(map_sql_err)?;
                            affected_threads.insert(tid);
                        }
                    }
                }

                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn set_message_triage_group(
        &self,
        message_id: &MessageId,
        group_id: Option<&str>,
    ) -> PoolbResult<()> {
        let message_id = message_id.clone();
        let group_id = group_id.map(str::to_string);

        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let thread_id: Option<String> = tx
                    .query_row(
                        "SELECT thread_id FROM messages WHERE id = ?1",
                        params![message_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(map_sql_err)?;

                tx.execute(
                    "UPDATE messages SET triage_group = ?2 WHERE id = ?1",
                    params![message_id, group_id],
                )
                .map_err(map_sql_err)?;

                if let Some(tid) = thread_id {
                    recompute_thread_from_db(&tx, &tid)?;
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn set_message_ai_summary(
        &self,
        message_id: &MessageId,
        summary: &str,
    ) -> PoolbResult<()> {
        let message_id = message_id.clone();
        let summary = summary.to_string();

        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let thread_id: Option<String> = tx
                    .query_row(
                        "SELECT thread_id FROM messages WHERE id = ?1",
                        params![message_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(map_sql_err)?;

                tx.execute(
                    "UPDATE messages SET ai_summary = ?2 WHERE id = ?1",
                    params![message_id, summary],
                )
                .map_err(map_sql_err)?;

                if let Some(ref tid) = thread_id {
                    tx.execute(
                        "UPDATE threads SET ai_summary = ?2 WHERE id = ?1",
                        params![tid, summary],
                    )
                    .map_err(map_sql_err)?;
                }

                tx.execute(
                    "INSERT INTO ai_summaries (message_id, thread_id, summary, updated_at)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(message_id) DO UPDATE SET
                        thread_id = excluded.thread_id,
                        summary = excluded.summary,
                        updated_at = excluded.updated_at",
                    params![message_id, thread_id, summary, now_ms()],
                )
                .map_err(map_sql_err)?;

                // Enforce strict 2000-entry retention cap on `ai_summaries`.
                tx.execute(
                    "DELETE FROM ai_summaries
                     WHERE message_id NOT IN (
                         SELECT message_id FROM ai_summaries
                         ORDER BY updated_at DESC, rowid DESC
                         LIMIT ?1
                     )",
                    params![MAX_AI_SUMMARIES as i64],
                )
                .map_err(map_sql_err)?;

                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn search_messages(&self, query: &MailSearchQuery) -> PoolbResult<PageResponse<Thread>> {
        let built = build_search_sql(query);
        self.engine
            .read(move |conn| {
                let mut stmt = conn.prepare(&built.sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(built.params), row_to_thread)
                    .map_err(map_sql_err)?;

                let mut items = Vec::with_capacity(built.limit as usize + 1);
                for item in rows {
                    items.push(item.map_err(map_sql_err)?);
                }

                let next_cursor = if items.len() > built.limit as usize {
                    items.truncate(built.limit as usize);
                    Some(format!("s:{}", built.offset + u64::from(built.limit)))
                } else {
                    None
                };

                Ok(PageResponse {
                    items,
                    next_cursor,
                    total_estimate: None,
                })
            })
            .await
    }

    async fn list_labels(&self) -> PoolbResult<Vec<MailLabel>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT key, name, color, icon, is_default, show_in_sidebar, sort_order
                         FROM labels
                         ORDER BY sort_order ASC, name COLLATE NOCASE ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| {
                        let color_str: String = row.get(2)?;
                        Ok(MailLabel {
                            key: row.get(0)?,
                            name: row.get(1)?,
                            color: db_to_enum::<LabelColor>(&color_str),
                            icon: row.get(3)?,
                            is_default: row.get::<_, i64>(4)? != 0,
                            show_in_sidebar: row.get::<_, i64>(5)? != 0,
                            sort_order: row.get(6)?,
                        })
                    })
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(item.map_err(map_sql_err)?);
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_label(&self, label: &MailLabel) -> PoolbResult<()> {
        let l = label.clone();
        self.engine
            .write_interactive(move |conn| {
                let color = enum_to_db(&l.color)?;
                conn.execute(
                    "INSERT INTO labels (key, name, color, icon, is_default, show_in_sidebar, sort_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(key) DO UPDATE SET
                        name = excluded.name,
                        color = excluded.color,
                        icon = excluded.icon,
                        is_default = excluded.is_default,
                        show_in_sidebar = excluded.show_in_sidebar,
                        sort_order = excluded.sort_order",
                    params![
                        l.key,
                        l.name,
                        color,
                        l.icon,
                        i64::from(l.is_default),
                        i64::from(l.show_in_sidebar),
                        l.sort_order,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_label(&self, key: &LabelKey) -> PoolbResult<()> {
        let key = key.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                tx.execute(
                    "DELETE FROM message_labels WHERE label_key = ?1",
                    params![key],
                )
                .map_err(map_sql_err)?;
                tx.execute(
                    "DELETE FROM thread_labels WHERE label_key = ?1",
                    params![key],
                )
                .map_err(map_sql_err)?;
                tx.execute("DELETE FROM labels WHERE key = ?1", params![key])
                    .map_err(map_sql_err)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_search_folders(&self) -> PoolbResult<Vec<SearchFolder>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, name, icon, sort_order, criteria_json
                         FROM search_folders
                         ORDER BY sort_order ASC, name COLLATE NOCASE ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| {
                        let criteria_json: String = row.get(4)?;
                        Ok(SearchFolder {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            icon: row.get(2)?,
                            sort_order: row.get(3)?,
                            criteria: serde_json::from_str::<SearchFolderCriteria>(&criteria_json)
                                .unwrap_or_default(),
                        })
                    })
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(item.map_err(map_sql_err)?);
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_search_folder(&self, folder: &SearchFolder) -> PoolbResult<()> {
        let sf = folder.clone();
        self.engine
            .write_interactive(move |conn| {
                let criteria_json = to_json(&sf.criteria)?;
                conn.execute(
                    "INSERT INTO search_folders (id, name, icon, sort_order, criteria_json)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(id) DO UPDATE SET
                        name = excluded.name,
                        icon = excluded.icon,
                        sort_order = excluded.sort_order,
                        criteria_json = excluded.criteria_json",
                    params![sf.id, sf.name, sf.icon, sf.sort_order, criteria_json],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_search_folder(&self, id: &str) -> PoolbResult<()> {
        let id = id.to_string();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM search_folders WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_drafts(&self, account_id: Option<&AccountId>) -> PoolbResult<Vec<Draft>> {
        let account_id = account_id.cloned();
        self.engine
            .read(move |conn| {
                let mut out = Vec::new();
                if let Some(acc_id) = account_id {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT payload_json FROM drafts
                             WHERE account_id = ?1
                             ORDER BY updated_at DESC",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map(params![acc_id], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        out.push(from_json::<Draft>(&item.map_err(map_sql_err)?)?);
                    }
                } else {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT payload_json FROM drafts ORDER BY updated_at DESC",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map([], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        out.push(from_json::<Draft>(&item.map_err(map_sql_err)?)?);
                    }
                }
                Ok(out)
            })
            .await
    }

    async fn get_draft(&self, draft_id: &DraftId) -> PoolbResult<Option<Draft>> {
        let draft_id = draft_id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT payload_json FROM drafts WHERE id = ?1")
                    .map_err(map_sql_err)?;
                let json: Option<String> = stmt
                    .query_row(params![draft_id], |row| row.get(0))
                    .optional()
                    .map_err(map_sql_err)?;
                json.map(|j| from_json::<Draft>(&j)).transpose()
            })
            .await
    }

    async fn upsert_draft(&self, draft: &Draft) -> PoolbResult<()> {
        let d = draft.clone();
        self.engine
            .write_interactive(move |conn| {
                let payload_json = to_json(&d)?;
                conn.execute(
                    "INSERT INTO drafts (id, account_id, alias_id, subject, created_at, updated_at, payload_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(id) DO UPDATE SET
                        account_id = excluded.account_id,
                        alias_id = excluded.alias_id,
                        subject = excluded.subject,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![
                        d.id,
                        d.account_id,
                        d.alias_id,
                        d.subject,
                        d.created_at,
                        d.updated_at,
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_draft(&self, draft_id: &DraftId) -> PoolbResult<()> {
        let draft_id = draft_id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM drafts WHERE id = ?1", params![draft_id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_outbox(&self) -> PoolbResult<Vec<OutboxEntry>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT payload_json FROM outbox ORDER BY send_at ASC")
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(from_json::<OutboxEntry>(&item.map_err(map_sql_err)?)?);
                }
                Ok(out)
            })
            .await
    }

    async fn get_outbox_entry(&self, id: &OutboxId) -> PoolbResult<Option<OutboxEntry>> {
        let id = id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT payload_json FROM outbox WHERE id = ?1")
                    .map_err(map_sql_err)?;
                let json: Option<String> = stmt
                    .query_row(params![id], |row| row.get(0))
                    .optional()
                    .map_err(map_sql_err)?;
                json.map(|j| from_json::<OutboxEntry>(&j)).transpose()
            })
            .await
    }

    async fn upsert_outbox_entry(&self, entry: &OutboxEntry) -> PoolbResult<()> {
        let e = entry.clone();
        self.engine
            .write_interactive(move |conn| {
                let status = enum_to_db(&e.status)?;
                let payload_json = to_json(&e)?;
                conn.execute(
                    "INSERT INTO outbox (
                        id, account_id, status, send_at, undo_until, scheduled_at,
                        attempts, last_attempt_at, created_at, updated_at, payload_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                     ON CONFLICT(id) DO UPDATE SET
                        account_id = excluded.account_id,
                        status = excluded.status,
                        send_at = excluded.send_at,
                        undo_until = excluded.undo_until,
                        scheduled_at = excluded.scheduled_at,
                        attempts = excluded.attempts,
                        last_attempt_at = excluded.last_attempt_at,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![
                        e.id,
                        e.account_id,
                        status,
                        e.send_at,
                        e.undo_until,
                        e.scheduled_at,
                        i64::from(e.attempts),
                        e.last_attempt_at,
                        e.created_at,
                        e.updated_at,
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_outbox_entry(&self, id: &OutboxId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM outbox WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_due_outbox_entries(&self, now: TimestampMs) -> PoolbResult<Vec<OutboxEntry>> {
        self.engine
            .read(move |conn| {
                // `maybe_sent` is strictly excluded so ambiguous post-DATA drops are NEVER auto-retried.
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT payload_json FROM outbox
                         WHERE status IN ('pending_undo', 'scheduled')
                           AND send_at <= ?1
                           AND (undo_until IS NULL OR undo_until <= ?1)
                         ORDER BY send_at ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(params![now], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(from_json::<OutboxEntry>(&item.map_err(map_sql_err)?)?);
                }
                Ok(out)
            })
            .await
    }

    async fn list_snoozed(&self) -> PoolbResult<Vec<SnoozedMessage>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, account_id, message_id, rfc_message_id, until_ts,
                                snooze_folder, return_folder
                         FROM snoozed_messages
                         ORDER BY until_ts ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(SnoozedMessage {
                            id: row.get(0)?,
                            account_id: row.get(1)?,
                            message_id: row.get(2)?,
                            rfc_message_id: row.get(3)?,
                            until: row.get(4)?,
                            snooze_folder: row.get(5)?,
                            return_folder: row.get(6)?,
                        })
                    })
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(item.map_err(map_sql_err)?);
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_snoozed(&self, item: &SnoozedMessage) -> PoolbResult<()> {
        let s = item.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                tx.execute(
                    "INSERT INTO snoozed_messages (
                        id, account_id, message_id, rfc_message_id, until_ts,
                        snooze_folder, return_folder
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(id) DO UPDATE SET
                        account_id = excluded.account_id,
                        message_id = excluded.message_id,
                        rfc_message_id = excluded.rfc_message_id,
                        until_ts = excluded.until_ts,
                        snooze_folder = excluded.snooze_folder,
                        return_folder = excluded.return_folder",
                    params![
                        s.id,
                        s.account_id,
                        s.message_id,
                        s.rfc_message_id,
                        s.until,
                        s.snooze_folder,
                        s.return_folder,
                    ],
                )
                .map_err(map_sql_err)?;

                tx.execute(
                    "UPDATE threads
                     SET snooze_until = ?2
                     WHERE id = (SELECT thread_id FROM messages WHERE id = ?1)",
                    params![s.message_id, s.until],
                )
                .map_err(map_sql_err)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_snoozed(&self, id: &str) -> PoolbResult<()> {
        let id = id.to_string();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let msg_id: Option<String> = tx
                    .query_row(
                        "SELECT message_id FROM snoozed_messages WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(map_sql_err)?;
                tx.execute("DELETE FROM snoozed_messages WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                if let Some(mid) = msg_id {
                    tx.execute(
                        "UPDATE threads
                         SET snooze_until = NULL
                         WHERE id = (SELECT thread_id FROM messages WHERE id = ?1)",
                        params![mid],
                    )
                    .map_err(map_sql_err)?;
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_due_snoozed(&self, now: TimestampMs) -> PoolbResult<Vec<SnoozedMessage>> {
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, account_id, message_id, rfc_message_id, until_ts,
                                snooze_folder, return_folder
                         FROM snoozed_messages
                         WHERE until_ts <= ?1
                         ORDER BY until_ts ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(params![now], |row| {
                        Ok(SnoozedMessage {
                            id: row.get(0)?,
                            account_id: row.get(1)?,
                            message_id: row.get(2)?,
                            rfc_message_id: row.get(3)?,
                            until: row.get(4)?,
                            snooze_folder: row.get(5)?,
                            return_folder: row.get(6)?,
                        })
                    })
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(item.map_err(map_sql_err)?);
                }
                Ok(out)
            })
            .await
    }

    async fn list_transfer_jobs(&self) -> PoolbResult<Vec<TransferJob>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT payload_json FROM transfer_jobs ORDER BY created_at DESC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(from_json::<TransferJob>(&item.map_err(map_sql_err)?)?);
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_transfer_job(&self, job: &TransferJob) -> PoolbResult<()> {
        let j = job.clone();
        self.engine
            .write_interactive(move |conn| {
                let payload_json = to_json(&j)?;
                conn.execute(
                    "INSERT INTO transfer_jobs (
                        id, source_account_id, target_account_id, is_copy, undoing,
                        created_at, updated_at, payload_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(id) DO UPDATE SET
                        source_account_id = excluded.source_account_id,
                        target_account_id = excluded.target_account_id,
                        is_copy = excluded.is_copy,
                        undoing = excluded.undoing,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![
                        j.id,
                        j.source_account_id,
                        j.target_account_id,
                        i64::from(j.is_copy),
                        i64::from(j.undoing),
                        j.created_at,
                        j.updated_at,
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_transfer_job(&self, id: &str) -> PoolbResult<()> {
        let id = id.to_string();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM transfer_jobs WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn put_blob(&self, bytes: &[u8], compress: bool) -> PoolbResult<String> {
        self.cas.put(bytes, compress)
    }

    async fn get_blob(&self, blake3_hash: &str) -> PoolbResult<Option<Vec<u8>>> {
        self.cas.get(blake3_hash)
    }

    async fn storage_stats(&self) -> PoolbResult<StorageStats> {
        let db_path = self.engine.db_path().to_path_buf();
        let blobs_bytes = self.cas.total_disk_bytes()?;

        let mut database_bytes = fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = db_path.as_os_str().to_os_string();
            sidecar.push(suffix);
            database_bytes = database_bytes.saturating_add(
                fs::metadata(sidecar).map(|m| m.len()).unwrap_or(0),
            );
        }

        let (total_messages, per_account) = self
            .engine
            .read(|conn| {
                let total_messages: i64 = conn
                    .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
                    .map_err(map_sql_err)?;

                let mut stmt = conn
                    .prepare_cached(
                        "SELECT a.id, a.email,
                                COUNT(m.id) AS msg_count,
                                COALESCE(SUM(m.size_bytes), 0) AS body_bytes,
                                COALESCE((
                                    SELECT SUM(att.size_bytes)
                                    FROM attachments att
                                    JOIN messages m2 ON m2.id = att.message_id
                                    WHERE m2.account_id = a.id
                                ), 0) AS att_bytes
                         FROM accounts a
                         LEFT JOIN messages m ON m.account_id = a.id
                         GROUP BY a.id, a.email
                         ORDER BY a.sort_order ASC, a.created_at ASC",
                    )
                    .map_err(map_sql_err)?;

                let rows = stmt
                    .query_map([], |row| {
                        Ok(AccountStorageUsage {
                            account_id: row.get(0)?,
                            email: row.get(1)?,
                            message_count: row.get::<_, i64>(2)?.max(0) as u64,
                            body_bytes: row.get::<_, i64>(3)?.max(0) as u64,
                            attachment_bytes: row.get::<_, i64>(4)?.max(0) as u64,
                        })
                    })
                    .map_err(map_sql_err)?;

                let mut per_account = Vec::new();
                for item in rows {
                    per_account.push(item.map_err(map_sql_err)?);
                }
                Ok((total_messages.max(0) as u64, per_account))
            })
            .await?;

        Ok(StorageStats {
            database_bytes,
            blobs_bytes,
            total_bytes: database_bytes.saturating_add(blobs_bytes),
            total_messages,
            per_account,
        })
    }

    async fn clear_cached_bodies(&self, account_id: Option<&AccountId>) -> PoolbResult<u64> {
        let account_id = account_id.cloned();
        let referenced_hashes: HashSet<String> = self
            .engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                if let Some(ref acc_id) = account_id {
                    tx.execute(
                        "UPDATE messages
                         SET sanitized_html = NULL, body_blob_hash = NULL
                         WHERE account_id = ?1",
                        params![acc_id],
                    )
                    .map_err(map_sql_err)?;
                } else {
                    tx.execute(
                        "UPDATE messages SET sanitized_html = NULL, body_blob_hash = NULL",
                        [],
                    )
                    .map_err(map_sql_err)?;
                }

                // Collect all still-referenced hashes across messages, attachments, and contacts.
                let mut refs = HashSet::new();
                for sql in [
                    "SELECT body_blob_hash FROM messages WHERE body_blob_hash IS NOT NULL",
                    "SELECT blob_hash FROM attachments WHERE blob_hash IS NOT NULL",
                ] {
                    let mut stmt = tx.prepare(sql).map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map([], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        refs.insert(item.map_err(map_sql_err)?.to_ascii_lowercase());
                    }
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(refs)
            })
            .await?;

        self.cas.invalidate_cache();
        self.cas.delete_unreferenced(&referenced_hashes)
    }
}

impl PoolbDb {
    /// Internal shared upsert supporting both normal full-body inserts and Phase-1 header-only
    /// bulk sync inserts (`fts_indexed_version = 1` for deferred Phase-2 body backfill).
    pub(crate) async fn upsert_messages_internal(
        &self,
        messages: &[Message],
        phase1_headers_only: bool,
    ) -> PoolbResult<Vec<ThreadId>> {
        if messages.is_empty() {
            return Ok(Vec::new());
        }

        let msgs = messages.to_vec();
        let priority = if msgs.len() > 20 {
            WritePriority::Bulk
        } else {
            WritePriority::Interactive
        };

        self.engine
            .write(priority, move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;

                let mut affected_folders: HashSet<FolderId> = HashSet::new();
                let mut affected_accounts: HashSet<AccountId> = HashSet::new();
                let mut grouped_by_thread: HashMap<ThreadId, Vec<usize>> = HashMap::new();

                // Check which affected threads already exist so brand-new threads can use
                // the zero-read in-memory rollup fast path (10x faster for 50k bulk sync!).
                let mut existing_threads: HashSet<ThreadId> = HashSet::new();
                {
                    let mut check_thread = tx
                        .prepare_cached("SELECT 1 FROM threads WHERE id = ?1")
                        .map_err(map_sql_err)?;
                    for (idx, m) in msgs.iter().enumerate() {
                        let entry = grouped_by_thread.entry(m.thread_id.clone()).or_default();
                        if entry.is_empty()
                            && check_thread
                                .query_row(params![m.thread_id], |_| Ok(()))
                                .optional()
                                .map_err(map_sql_err)?
                                .is_some()
                        {
                            existing_threads.insert(m.thread_id.clone());
                        }
                        entry.push(idx);
                        affected_folders.insert(m.folder_id.clone());
                        affected_accounts.insert(m.account_id.clone());
                    }
                }

                for msg in &msgs {
                    upsert_single_message_row(&tx, msg, phase1_headers_only)?;
                }

                let mut result_thread_ids = Vec::with_capacity(grouped_by_thread.len());
                for (tid, indices) in &grouped_by_thread {
                    result_thread_ids.push(tid.clone());
                    if existing_threads.contains(tid) {
                        recompute_thread_from_db(&tx, tid)?;
                    } else {
                        // Dedup by message ID keeping last occurrence in case batch had duplicates.
                        let mut dedup: Vec<&Message> = Vec::with_capacity(indices.len());
                        let mut seen_ids: HashSet<&str> = HashSet::new();
                        for &i in indices.iter().rev() {
                            let m = &msgs[i];
                            if seen_ids.insert(m.id.as_str()) {
                                dedup.push(m);
                            }
                        }
                        let thread = build_thread_from_messages_in_memory(tid, &dedup);
                        write_thread_projection(&tx, &thread)?;
                    }
                }

                recompute_folder_and_account_counts(&tx, &affected_folders, &affected_accounts)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(result_thread_ids)
            })
            .await
    }

    /// Phase 1 bulk header ingestion: indexes `subject`, `sender_name`, `sender_email`,
    /// `recipients`, and `attachment_names` immediately (`fts_indexed_version = 1`) while
    /// deferring full `plain_text` body FTS5 indexing to Phase 2 (`backfill_fts_bodies`).
    pub async fn upsert_message_headers_phase1(
        &self,
        messages: &[Message],
    ) -> PoolbResult<Vec<ThreadId>> {
        self.upsert_messages_internal(messages, true).await
    }

    /// Phase 2 background FTS5 backfill: indexes `plain_text` into `messages_fts` for up to
    /// `batch_size` messages with `fts_indexed_version < 2` and non-empty `plain_text`.
    /// Returns the number of messages upgraded to `fts_indexed_version = 2`.
    pub async fn backfill_fts_bodies(&self, batch_size: usize) -> PoolbResult<usize> {
        let batch = batch_size.clamp(1, 5000) as i64;
        self.engine
            .write_bulk(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let updated = tx
                    .execute(
                        "UPDATE messages
                         SET body_text = plain_text,
                             fts_indexed_version = 2
                         WHERE id IN (
                             SELECT id FROM messages
                             WHERE fts_indexed_version < 2
                               AND plain_text IS NOT NULL
                               AND plain_text != ''
                             LIMIT ?1
                         )",
                        params![batch],
                    )
                    .map_err(map_sql_err)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(updated)
            })
            .await
    }

    /// Returns the count of messages still waiting for Phase-2 FTS5 body backfill.
    pub async fn pending_fts_backfill_count(&self) -> PoolbResult<u64> {
        self.engine
            .read(|conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM messages WHERE fts_indexed_version < 2 AND plain_text IS NOT NULL AND plain_text != ''",
                        [],
                        |row| row.get(0),
                    )
                    .map_err(map_sql_err)?;
                Ok(count.max(0) as u64)
            })
            .await
    }

    /// Pins or unpins a conversation thread in the denormalized `threads` table.
    pub async fn set_thread_pinned(&self, thread_id: &ThreadId, pinned: bool) -> PoolbResult<()> {
        let tid = thread_id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute(
                    "UPDATE threads SET is_pinned = ?2 WHERE id = ?1",
                    params![tid, i64::from(pinned)],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    /// Returns the number of cached rows in `ai_summaries` (capped at `MAX_AI_SUMMARIES` = 2000).
    pub async fn ai_summaries_count(&self) -> PoolbResult<u64> {
        self.engine
            .read(|conn| {
                let n: i64 = conn
                    .query_row("SELECT COUNT(*) FROM ai_summaries", [], |row| row.get(0))
                    .map_err(map_sql_err)?;
                Ok(n.max(0) as u64)
            })
            .await
    }

    /// Lists active (non-dismissed) follow-up nudges due at or before `now` (or all active if `None`).
    pub async fn list_follow_ups(
        &self,
        due_before: Option<TimestampMs>,
    ) -> PoolbResult<Vec<FollowUpRecord>> {
        self.engine
            .read(move |conn| {
                let mut out = Vec::new();
                let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<FollowUpRecord> {
                    Ok(FollowUpRecord {
                        id: row.get(0)?,
                        account_id: row.get(1)?,
                        thread_id: row.get(2)?,
                        message_id: row.get(3)?,
                        due_at: row.get(4)?,
                        dismissed: row.get::<_, i64>(5)? != 0,
                        created_at: row.get(6)?,
                    })
                };
                if let Some(ts) = due_before {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT id, account_id, thread_id, message_id, due_at, dismissed, created_at
                             FROM follow_ups
                             WHERE dismissed = 0 AND due_at <= ?1
                             ORDER BY due_at ASC",
                        )
                        .map_err(map_sql_err)?;
                    for item in stmt.query_map(params![ts], map_row).map_err(map_sql_err)? {
                        out.push(item.map_err(map_sql_err)?);
                    }
                } else {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT id, account_id, thread_id, message_id, due_at, dismissed, created_at
                             FROM follow_ups
                             WHERE dismissed = 0
                             ORDER BY due_at ASC",
                        )
                        .map_err(map_sql_err)?;
                    for item in stmt.query_map([], map_row).map_err(map_sql_err)? {
                        out.push(item.map_err(map_sql_err)?);
                    }
                }
                Ok(out)
            })
            .await
    }

    /// Inserts or updates a follow-up nudge and updates `threads.follow_up_at`.
    pub async fn upsert_follow_up(&self, record: &FollowUpRecord) -> PoolbResult<()> {
        let r = record.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                tx.execute(
                    "INSERT INTO follow_ups (id, account_id, thread_id, message_id, due_at, dismissed, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(id) DO UPDATE SET
                        due_at = excluded.due_at,
                        dismissed = excluded.dismissed",
                    params![
                        r.id,
                        r.account_id,
                        r.thread_id,
                        r.message_id,
                        r.due_at,
                        i64::from(r.dismissed),
                        r.created_at,
                    ],
                )
                .map_err(map_sql_err)?;
                let follow_at = if r.dismissed { None } else { Some(r.due_at) };
                tx.execute(
                    "UPDATE threads SET follow_up_at = ?2 WHERE id = ?1",
                    params![r.thread_id, follow_at],
                )
                .map_err(map_sql_err)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    /// Prunes local cached messages older than `keep_period` (never touches remote servers),
    /// updates threads & folders, and deletes unreferenced CAS blobs. Returns pruned message count.
    pub async fn prune_by_retention(&self, keep_period: MailKeepPeriod) -> PoolbResult<u64> {
        let retention_days: Option<i64> = match keep_period {
            MailKeepPeriod::Days30 => Some(30),
            MailKeepPeriod::Days90 => Some(90),
            MailKeepPeriod::Months6 => Some(180),
            MailKeepPeriod::Year1 => Some(365),
            MailKeepPeriod::Years2 => Some(730),
            MailKeepPeriod::Years5 => Some(1825),
            MailKeepPeriod::Everything => None,
        };
        let Some(days) = retention_days else {
            return Ok(0);
        };
        let cutoff_ts = now_ms().saturating_sub(days * 86_400_000);

        let (deleted_count, referenced_hashes) = self
            .engine
            .write_bulk(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();
                let mut affected_folders: HashSet<FolderId> = HashSet::new();
                let mut affected_accounts: HashSet<AccountId> = HashSet::new();

                {
                    let mut stmt = tx
                        .prepare_cached(
                            "SELECT thread_id, folder_id, account_id
                             FROM messages
                             WHERE date < ?1 AND is_starred = 0 AND is_draft = 0",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map(params![cutoff_ts], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                            ))
                        })
                        .map_err(map_sql_err)?;
                    for item in rows {
                        let (tid, fid, aid) = item.map_err(map_sql_err)?;
                        affected_threads.insert(tid);
                        affected_folders.insert(fid);
                        affected_accounts.insert(aid);
                    }
                }

                let deleted = tx
                    .execute(
                        "DELETE FROM messages WHERE date < ?1 AND is_starred = 0 AND is_draft = 0",
                        params![cutoff_ts],
                    )
                    .map_err(map_sql_err)?;

                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }
                recompute_folder_and_account_counts(&tx, &affected_folders, &affected_accounts)?;

                let mut refs = HashSet::new();
                for sql in [
                    "SELECT body_blob_hash FROM messages WHERE body_blob_hash IS NOT NULL",
                    "SELECT blob_hash FROM attachments WHERE blob_hash IS NOT NULL",
                ] {
                    let mut stmt = tx.prepare(sql).map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map([], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        refs.insert(item.map_err(map_sql_err)?.to_ascii_lowercase());
                    }
                }

                tx.commit().map_err(map_sql_err)?;
                Ok((deleted as u64, refs))
            })
            .await?;

        if deleted_count > 0 {
            let _ = self.cas.delete_unreferenced(&referenced_hashes)?;
        }
        Ok(deleted_count)
    }

    /// Marks all unread messages as read (globally, for one account, or for one folder)
    /// and updates denormalized thread, folder, and account unread counts atomically.
    pub async fn mark_all_read(
        &self,
        account_id: Option<&str>,
        folder_id: Option<&str>,
    ) -> PoolbResult<(u32, Vec<AccountId>)> {
        let aid_opt = account_id.map(ToString::to_string);
        let fid_opt = folder_id.map(ToString::to_string);

        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();
                let mut affected_folders: HashSet<FolderId> = HashSet::new();
                let mut affected_accounts: HashSet<AccountId> = HashSet::new();

                {
                    let (sql, bind_val): (&str, Option<&str>) = if let Some(ref fid) = fid_opt {
                        (
                            "SELECT DISTINCT thread_id, folder_id, account_id FROM messages WHERE folder_id = ?1 AND is_read = 0",
                            Some(fid.as_str()),
                        )
                    } else if let Some(ref aid) = aid_opt {
                        (
                            "SELECT DISTINCT thread_id, folder_id, account_id FROM messages WHERE account_id = ?1 AND is_read = 0",
                            Some(aid.as_str()),
                        )
                    } else {
                        (
                            "SELECT DISTINCT thread_id, folder_id, account_id FROM messages WHERE is_read = 0",
                            None,
                        )
                    };

                    let mut stmt = tx.prepare(sql).map_err(map_sql_err)?;
                    let map_row = |row: &rusqlite::Row<'_>| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    };
                    if let Some(val) = bind_val {
                        let rows = stmt.query_map(params![val], map_row).map_err(map_sql_err)?;
                        for item in rows {
                            let (tid, fid, aid) = item.map_err(map_sql_err)?;
                            affected_threads.insert(tid);
                            affected_folders.insert(fid);
                            affected_accounts.insert(aid);
                        }
                    } else {
                        let rows = stmt.query_map([], map_row).map_err(map_sql_err)?;
                        for item in rows {
                            let (tid, fid, aid) = item.map_err(map_sql_err)?;
                            affected_threads.insert(tid);
                            affected_folders.insert(fid);
                            affected_accounts.insert(aid);
                        }
                    }
                }

                let updated = if let Some(ref fid) = fid_opt {
                    tx.execute(
                        "UPDATE messages SET is_read = 1 WHERE folder_id = ?1 AND is_read = 0",
                        params![fid],
                    )
                    .map_err(map_sql_err)?
                } else if let Some(ref aid) = aid_opt {
                    tx.execute(
                        "UPDATE messages SET is_read = 1 WHERE account_id = ?1 AND is_read = 0",
                        params![aid],
                    )
                    .map_err(map_sql_err)?
                } else {
                    tx.execute("UPDATE messages SET is_read = 1 WHERE is_read = 0", [])
                        .map_err(map_sql_err)?
                };

                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }

                if fid_opt.is_none() && aid_opt.is_none() {
                    // Also clear any stale unread counters across all threads/folders/accounts.
                    tx.execute(
                        "UPDATE threads SET unread_count = 0, is_read = 1 WHERE unread_count > 0 OR is_read = 0",
                        [],
                    )
                    .map_err(map_sql_err)?;
                    tx.execute(
                        "UPDATE folders SET unread_count = 0 WHERE unread_count > 0",
                        [],
                    )
                    .map_err(map_sql_err)?;
                    tx.execute(
                        "UPDATE accounts SET unread_count = 0 WHERE unread_count > 0",
                        [],
                    )
                    .map_err(map_sql_err)?;

                    // Collect all accounts so listeners refresh their badges immediately.
                    let mut acc_stmt = tx.prepare("SELECT id FROM accounts").map_err(map_sql_err)?;
                    let acc_rows = acc_stmt
                        .query_map([], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in acc_rows {
                        affected_accounts.insert(item.map_err(map_sql_err)?);
                    }
                } else {
                    recompute_folder_and_account_counts(&tx, &affected_folders, &affected_accounts)?;
                }

                tx.commit().map_err(map_sql_err)?;
                let mut acc_list: Vec<AccountId> = affected_accounts.into_iter().collect();
                acc_list.sort();
                Ok((u32::try_from(updated).unwrap_or(u32::MAX), acc_list))
            })
            .await
    }

    /// Returns `(min_uid, max_uid, local_msg_count)` for messages with `uid > 0` in a folder.
    pub async fn folder_uid_bounds(
        &self,
        account_id: &str,
        folder_id: &str,
    ) -> PoolbResult<(Option<u32>, Option<u32>, u32)> {
        let aid = account_id.to_string();
        let fid = folder_id.to_string();
        self.engine
            .read(move |conn| {
                let (min_u, max_u, cnt): (Option<i64>, Option<i64>, i64) = conn
                    .query_row(
                        "SELECT MIN(CASE WHEN uid > 0 THEN uid END), MAX(CASE WHEN uid > 0 THEN uid END), COUNT(*)
                         FROM messages WHERE account_id = ?1 AND folder_id = ?2",
                        params![aid, fid],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .map_err(map_sql_err)?;
                Ok((
                    min_u.and_then(|v| u32::try_from(v).ok()),
                    max_u.and_then(|v| u32::try_from(v).ok()),
                    u32::try_from(cnt.max(0)).unwrap_or(u32::MAX),
                ))
            })
            .await
    }

    /// Applies lightweight `CONDSTORE` flag updates (`(uid, is_read, is_starred, is_answered)`)
    /// to messages already stored locally in `(account_id, folder_id)`. Returns affected thread IDs.
    pub async fn apply_imap_flag_updates(
        &self,
        account_id: &str,
        folder_id: &str,
        updates: &[(u32, bool, bool, bool)],
    ) -> PoolbResult<Vec<ThreadId>> {
        if updates.is_empty() {
            return Ok(Vec::new());
        }
        let aid = account_id.to_string();
        let fid = folder_id.to_string();
        let list = updates.to_vec();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();
                {
                    let mut sel = tx
                        .prepare_cached(
                            "SELECT id, thread_id FROM messages WHERE account_id = ?1 AND folder_id = ?2 AND uid = ?3",
                        )
                        .map_err(map_sql_err)?;
                    let mut upd = tx
                        .prepare_cached(
                            "UPDATE messages SET is_read = ?2, is_starred = ?3, is_answered = ?4 WHERE id = ?1",
                        )
                        .map_err(map_sql_err)?;
                    for (uid, is_read, is_starred, is_answered) in &list {
                        let rows = sel
                            .query_map(params![aid, fid, i64::from(*uid)], |r| {
                                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                            })
                            .map_err(map_sql_err)?;
                        for item in rows {
                            let (mid, tid) = item.map_err(map_sql_err)?;
                            upd.execute(params![
                                mid,
                                i64::from(*is_read),
                                i64::from(*is_starred),
                                i64::from(*is_answered)
                            ])
                            .map_err(map_sql_err)?;
                            affected_threads.insert(tid);
                        }
                    }
                }
                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }
                if !affected_threads.is_empty() {
                    let mut fset = HashSet::new();
                    fset.insert(fid.clone());
                    let mut aset = HashSet::new();
                    aset.insert(aid.clone());
                    recompute_folder_and_account_counts(&tx, &fset, &aset)?;
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(affected_threads.into_iter().collect())
            })
            .await
    }

    /// Removes all locally cached messages belonging to a folder (used on IMAP `UIDVALIDITY` reset).
    pub async fn clear_folder_messages(
        &self,
        account_id: &str,
        folder_id: &str,
    ) -> PoolbResult<()> {
        let aid = account_id.to_string();
        let fid = folder_id.to_string();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let mut affected_threads: HashSet<ThreadId> = HashSet::new();
                {
                    let mut sel = tx
                        .prepare_cached(
                            "SELECT DISTINCT thread_id FROM messages WHERE account_id = ?1 AND folder_id = ?2",
                        )
                        .map_err(map_sql_err)?;
                    let rows = sel
                        .query_map(params![aid, fid], |r| r.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        affected_threads.insert(item.map_err(map_sql_err)?);
                    }
                }
                tx.execute(
                    "DELETE FROM messages WHERE account_id = ?1 AND folder_id = ?2",
                    params![aid, fid],
                )
                .map_err(map_sql_err)?;
                for tid in &affected_threads {
                    recompute_thread_from_db(&tx, tid)?;
                }
                let mut fset = HashSet::new();
                fset.insert(fid.clone());
                let mut aset = HashSet::new();
                aset.insert(aid.clone());
                recompute_folder_and_account_counts(&tx, &fset, &aset)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    /// Returns the exact count of locally stored unread messages for an account (or a specific folder).
    pub async fn count_local_unread(
        &self,
        account_id: &str,
        folder_id: Option<&str>,
    ) -> PoolbResult<u32> {
        let aid = account_id.to_string();
        let fid = folder_id.map(ToString::to_string);
        self.engine
            .read(move |conn| {
                let count: i64 = if let Some(ref folder) = fid {
                    conn.query_row(
                        "SELECT COUNT(*) FROM messages WHERE account_id = ?1 AND folder_id = ?2 AND is_read = 0",
                        params![aid, folder],
                        |row| row.get(0),
                    )
                    .map_err(map_sql_err)?
                } else {
                    conn.query_row(
                        "SELECT COUNT(*) FROM messages WHERE account_id = ?1 AND is_read = 0",
                        params![aid],
                        |row| row.get(0),
                    )
                    .map_err(map_sql_err)?
                };
                Ok(u32::try_from(count.max(0)).unwrap_or(u32::MAX))
            })
            .await
    }
}
