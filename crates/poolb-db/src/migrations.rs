//! Versioned SQLite schema migrations for Poolb Mail.
//!
//! Covers all 31 normalized domain tables, denormalized `threads` projection with
//! covering indexes, external-content `messages_fts` (`unicode61 remove_diacritics 2`)
//! with automatic FTS5 sync triggers and two-phase `fts_indexed_version` tracking.

use poolb_core::{MailLabel, PoolbError, PoolbResult, now_ms};
use rusqlite::{Connection, OptionalExtension, params};

/// Latest schema migration version applied by `poolb-db`.
pub const LATEST_SCHEMA_VERSION: u32 = 1;

struct Migration {
    version: u32,
    name: &'static str,
    sql: &'static str,
    post_hook: Option<fn(&Connection) -> PoolbResult<()>>,
}

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "0001_initial_schema",
    sql: SCHEMA_V1_SQL,
    post_hook: Some(seed_default_labels),
}];

fn map_sql_err(err: rusqlite::Error) -> PoolbError {
    PoolbError::Storage(format!("SQLite migration error: {err}"))
}

/// Returns the highest applied migration version (0 on a brand-new database).
pub fn current_schema_version(conn: &Connection) -> PoolbResult<u32> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations')",
            [],
            |row| row.get(0),
        )
        .map_err(map_sql_err)?;

    if !exists {
        return Ok(0);
    }

    let version: Option<u32> = conn
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .optional()
        .map_err(map_sql_err)?
        .flatten();

    Ok(version.unwrap_or(0))
}

/// Applies all pending versioned migrations atomically on the writer connection.
pub fn run_migrations(conn: &mut Connection) -> PoolbResult<u32> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            applied_at INTEGER NOT NULL
        );",
    )
    .map_err(map_sql_err)?;

    let mut current = current_schema_version(conn)?;

    for migration in MIGRATIONS {
        if migration.version <= current {
            continue;
        }
        let tx = conn.transaction().map_err(map_sql_err)?;
        tx.execute_batch(migration.sql).map_err(map_sql_err)?;
        if let Some(hook) = migration.post_hook {
            hook(&tx)?;
        }
        tx.execute(
            "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            params![migration.version, migration.name, now_ms()],
        )
        .map_err(map_sql_err)?;
        tx.commit().map_err(map_sql_err)?;
        current = migration.version;
    }

    Ok(current)
}

fn seed_default_labels(conn: &Connection) -> PoolbResult<()> {
    let mut stmt = conn
        .prepare(
            "INSERT OR IGNORE INTO labels (key, name, color, icon, is_default, show_in_sidebar, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .map_err(map_sql_err)?;

    for label in MailLabel::defaults() {
        let color_str = serde_json::to_value(label.color)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "blue".to_string());
        stmt.execute(params![
            label.key,
            label.name,
            color_str,
            label.icon,
            i32::from(label.is_default),
            i32::from(label.show_in_sidebar),
            label.sort_order,
        ])
        .map_err(map_sql_err)?;
    }
    Ok(())
}

const SCHEMA_V1_SQL: &str = r#"
-- ============================================================================
-- 1. Accounts, Aliases & Workspaces
-- ============================================================================
CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL,
    auth_mode TEXT NOT NULL,
    email TEXT NOT NULL,
    display_name TEXT NOT NULL DEFAULT '',
    account_name TEXT NOT NULL DEFAULT '',
    username TEXT NOT NULL DEFAULT '',
    imap_host TEXT NOT NULL DEFAULT '',
    imap_port INTEGER NOT NULL DEFAULT 993,
    imap_tls TEXT NOT NULL DEFAULT 'implicit_tls',
    smtp_host TEXT NOT NULL DEFAULT '',
    smtp_port INTEGER NOT NULL DEFAULT 465,
    smtp_tls TEXT NOT NULL DEFAULT 'implicit_tls',
    use_graph INTEGER NOT NULL DEFAULT 0,
    oauth_client_id_override TEXT,
    oauth_tenant_id_override TEXT,
    color_index INTEGER NOT NULL DEFAULT 0,
    avatar_url TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0,
    signature_id TEXT,
    reply_signature_id TEXT,
    default_alias_id TEXT,
    default_calendar_id TEXT,
    notification_mode TEXT NOT NULL DEFAULT 'all',
    unread_count INTEGER NOT NULL DEFAULT 0,
    sync_status TEXT NOT NULL DEFAULT 'idle',
    last_sync_at INTEGER,
    last_sync_error TEXT,
    messages_synced INTEGER NOT NULL DEFAULT 0,
    is_initial_sync INTEGER NOT NULL DEFAULT 0,
    backoff_until INTEGER,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_accounts_sort ON accounts(sort_order ASC, created_at ASC);

CREATE TABLE IF NOT EXISTS account_aliases (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    email TEXT NOT NULL,
    display_name TEXT NOT NULL DEFAULT '',
    custom_smtp_host TEXT,
    custom_smtp_port INTEGER,
    custom_smtp_tls TEXT,
    custom_smtp_username TEXT,
    has_custom_smtp_password INTEGER NOT NULL DEFAULT 0,
    signature_id TEXT,
    is_wildcard_domain INTEGER NOT NULL DEFAULT 0,
    from_fastmail_jmap INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_account_aliases_account ON account_aliases(account_id);

CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    icon TEXT NOT NULL DEFAULT '',
    color_hex TEXT NOT NULL DEFAULT '#0A84FF',
    focus_mode INTEGER NOT NULL DEFAULT 0,
    show_unread_count INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_workspaces_sort ON workspaces(sort_order ASC, name ASC);

CREATE TABLE IF NOT EXISTS workspace_accounts (
    workspace_id TEXT NOT NULL,
    account_id TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (workspace_id, account_id)
);

CREATE INDEX IF NOT EXISTS idx_workspace_accounts_account ON workspace_accounts(account_id);

-- ============================================================================
-- 2. Folders & Labels
-- ============================================================================
CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    name TEXT NOT NULL,
    delimiter TEXT,
    role TEXT NOT NULL,
    is_selectable INTEGER NOT NULL DEFAULT 1,
    show_in_sidebar INTEGER NOT NULL DEFAULT 1,
    uid_validity INTEGER NOT NULL DEFAULT 0,
    uid_next INTEGER NOT NULL DEFAULT 0,
    highest_modseq INTEGER,
    delta_link TEXT,
    unread_count INTEGER NOT NULL DEFAULT 0,
    total_count INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0,
    UNIQUE(account_id, path)
);

CREATE INDEX IF NOT EXISTS idx_folders_account_sort ON folders(account_id, sort_order ASC, name ASC);
CREATE INDEX IF NOT EXISTS idx_folders_role ON folders(role, account_id);

CREATE TABLE IF NOT EXISTS labels (
    key TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    color TEXT NOT NULL DEFAULT 'blue',
    icon TEXT NOT NULL DEFAULT 'tag',
    is_default INTEGER NOT NULL DEFAULT 0,
    show_in_sidebar INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_labels_sort ON labels(sort_order ASC, name ASC);

-- ============================================================================
-- 3. Denormalized Threads Projection
-- ============================================================================
CREATE TABLE IF NOT EXISTS threads (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    thread_key TEXT NOT NULL,
    subject TEXT NOT NULL DEFAULT '',
    snippet TEXT NOT NULL DEFAULT '',
    participants_json TEXT NOT NULL DEFAULT '[]',
    last_sender_json TEXT NOT NULL DEFAULT '{}',
    message_count INTEGER NOT NULL DEFAULT 0,
    unread_count INTEGER NOT NULL DEFAULT 0,
    is_read INTEGER NOT NULL DEFAULT 1,
    is_starred INTEGER NOT NULL DEFAULT 0,
    is_pinned INTEGER NOT NULL DEFAULT 0,
    is_muted INTEGER NOT NULL DEFAULT 0,
    is_answered INTEGER NOT NULL DEFAULT 0,
    is_draft INTEGER NOT NULL DEFAULT 0,
    has_attachments INTEGER NOT NULL DEFAULT 0,
    has_calendar_invite INTEGER NOT NULL DEFAULT 0,
    category TEXT NOT NULL DEFAULT 'primary',
    triage_group TEXT,
    ai_summary TEXT,
    label_keys_json TEXT NOT NULL DEFAULT '[]',
    snooze_until INTEGER,
    follow_up_at INTEGER,
    first_message_at INTEGER NOT NULL DEFAULT 0,
    last_message_at INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_threads_folder_date
    ON threads(account_id, folder_id, is_pinned DESC, last_message_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_threads_folder_only_date
    ON threads(folder_id, is_pinned DESC, last_message_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_threads_all_date
    ON threads(is_pinned DESC, last_message_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_threads_folder_cat_date
    ON threads(folder_id, category, is_pinned DESC, last_message_at DESC);
CREATE INDEX IF NOT EXISTS idx_threads_account_cat_date
    ON threads(account_id, category, is_pinned DESC, last_message_at DESC);
CREATE INDEX IF NOT EXISTS idx_threads_starred_date
    ON threads(is_starred, is_pinned DESC, last_message_at DESC) WHERE is_starred = 1;
CREATE INDEX IF NOT EXISTS idx_threads_unread_date
    ON threads(is_read, is_pinned DESC, last_message_at DESC) WHERE is_read = 0;
CREATE INDEX IF NOT EXISTS idx_threads_triage
    ON threads(triage_group, is_pinned DESC, last_message_at DESC) WHERE triage_group IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_threads_thread_key
    ON threads(account_id, thread_key);

CREATE TABLE IF NOT EXISTS thread_labels (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    label_key TEXT NOT NULL,
    PRIMARY KEY (thread_id, label_key)
);

CREATE INDEX IF NOT EXISTS idx_thread_labels_key ON thread_labels(label_key, thread_id);

-- ============================================================================
-- 4. Messages, External-Content FTS5, Message Labels & Attachments
-- ============================================================================
CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    uid INTEGER NOT NULL DEFAULT 0,
    remote_id TEXT,
    rfc_message_id TEXT,
    in_reply_to TEXT,
    references_json TEXT NOT NULL DEFAULT '[]',
    thread_key TEXT NOT NULL DEFAULT '',
    from_json TEXT NOT NULL DEFAULT '{}',
    sender_name TEXT NOT NULL DEFAULT '',
    sender_email TEXT NOT NULL DEFAULT '',
    to_json TEXT NOT NULL DEFAULT '[]',
    cc_json TEXT NOT NULL DEFAULT '[]',
    bcc_json TEXT NOT NULL DEFAULT '[]',
    reply_to_json TEXT NOT NULL DEFAULT '[]',
    recipients TEXT NOT NULL DEFAULT '',
    subject TEXT NOT NULL DEFAULT '',
    snippet TEXT NOT NULL DEFAULT '',
    sanitized_html TEXT,
    plain_text TEXT,
    body_text TEXT NOT NULL DEFAULT '',
    attachment_names TEXT NOT NULL DEFAULT '',
    fts_indexed_version INTEGER NOT NULL DEFAULT 0,
    headers_json TEXT NOT NULL DEFAULT '{}',
    date INTEGER NOT NULL DEFAULT 0,
    internal_date INTEGER NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    is_read INTEGER NOT NULL DEFAULT 0,
    is_starred INTEGER NOT NULL DEFAULT 0,
    is_answered INTEGER NOT NULL DEFAULT 0,
    is_forwarded INTEGER NOT NULL DEFAULT 0,
    is_draft INTEGER NOT NULL DEFAULT 0,
    is_muted INTEGER NOT NULL DEFAULT 0,
    has_attachments INTEGER NOT NULL DEFAULT 0,
    list_unsubscribe TEXT,
    list_unsubscribe_post TEXT,
    list_id TEXT,
    precedence TEXT,
    category TEXT NOT NULL DEFAULT 'primary',
    triage_group TEXT,
    label_keys_json TEXT NOT NULL DEFAULT '[]',
    tracking_blocked_count INTEGER NOT NULL DEFAULT 0,
    blocked_tracker_domains_json TEXT NOT NULL DEFAULT '[]',
    remote_images_blocked INTEGER NOT NULL DEFAULT 1,
    remote_images_count INTEGER NOT NULL DEFAULT 0,
    phishing_warnings_json TEXT NOT NULL DEFAULT '[]',
    auth_status_json TEXT,
    inline_cids_json TEXT NOT NULL DEFAULT '[]',
    calendar_invite_json TEXT,
    body_blob_hash TEXT,
    ai_summary TEXT
);

CREATE INDEX IF NOT EXISTS idx_messages_thread ON messages(thread_id, date ASC, id ASC);
CREATE INDEX IF NOT EXISTS idx_messages_folder_date ON messages(folder_id, date DESC);
CREATE INDEX IF NOT EXISTS idx_messages_folder_read ON messages(folder_id, is_read);
CREATE INDEX IF NOT EXISTS idx_messages_account_date ON messages(account_id, date DESC);
CREATE INDEX IF NOT EXISTS idx_messages_rfc_id ON messages(account_id, rfc_message_id);
CREATE INDEX IF NOT EXISTS idx_messages_sender_email ON messages(sender_email);
CREATE INDEX IF NOT EXISTS idx_messages_fts_pending
    ON messages(fts_indexed_version) WHERE fts_indexed_version < 2;
CREATE INDEX IF NOT EXISTS idx_messages_body_blob
    ON messages(body_blob_hash) WHERE body_blob_hash IS NOT NULL;

CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    subject,
    sender_name,
    sender_email,
    recipients,
    body_text,
    attachment_names,
    content='messages',
    content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, subject, sender_name, sender_email, recipients, body_text, attachment_names)
    VALUES (new.rowid, new.subject, new.sender_name, new.sender_email, new.recipients, new.body_text, new.attachment_names);
END;

CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, subject, sender_name, sender_email, recipients, body_text, attachment_names)
    VALUES ('delete', old.rowid, old.subject, old.sender_name, old.sender_email, old.recipients, old.body_text, old.attachment_names);
END;

CREATE TRIGGER IF NOT EXISTS messages_au
AFTER UPDATE OF subject, sender_name, sender_email, recipients, body_text, attachment_names ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, subject, sender_name, sender_email, recipients, body_text, attachment_names)
    VALUES ('delete', old.rowid, old.subject, old.sender_name, old.sender_email, old.recipients, old.body_text, old.attachment_names);
    INSERT INTO messages_fts(rowid, subject, sender_name, sender_email, recipients, body_text, attachment_names)
    VALUES (new.rowid, new.subject, new.sender_name, new.sender_email, new.recipients, new.body_text, new.attachment_names);
END;

CREATE TABLE IF NOT EXISTS message_labels (
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    label_key TEXT NOT NULL,
    PRIMARY KEY (message_id, label_key)
);

CREATE INDEX IF NOT EXISTS idx_message_labels_key ON message_labels(label_key, message_id);

CREATE TABLE IF NOT EXISTS attachments (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    filename TEXT NOT NULL DEFAULT '',
    content_type TEXT NOT NULL DEFAULT 'application/octet-stream',
    size_bytes INTEGER NOT NULL DEFAULT 0,
    content_id TEXT,
    is_inline INTEGER NOT NULL DEFAULT 0,
    blob_hash TEXT,
    downloaded INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_attachments_message ON attachments(message_id);
CREATE INDEX IF NOT EXISTS idx_attachments_blob ON attachments(blob_hash) WHERE blob_hash IS NOT NULL;

-- ============================================================================
-- 5. Drafts, Outbox, Snoozed Messages, Follow-Ups, Transfer Jobs, Search Folders
-- ============================================================================
CREATE TABLE IF NOT EXISTS drafts (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    alias_id TEXT,
    subject TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_drafts_account_updated ON drafts(account_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS outbox (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    status TEXT NOT NULL,
    send_at INTEGER NOT NULL,
    undo_until INTEGER,
    scheduled_at INTEGER,
    attempts INTEGER NOT NULL DEFAULT 0,
    last_attempt_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_outbox_due ON outbox(status, send_at ASC);

CREATE TABLE IF NOT EXISTS snoozed_messages (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    rfc_message_id TEXT NOT NULL,
    until_ts INTEGER NOT NULL,
    snooze_folder TEXT NOT NULL,
    return_folder TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_snoozed_until ON snoozed_messages(until_ts ASC);
CREATE INDEX IF NOT EXISTS idx_snoozed_message ON snoozed_messages(message_id);

CREATE TABLE IF NOT EXISTS follow_ups (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    due_at INTEGER NOT NULL,
    dismissed INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_follow_ups_due ON follow_ups(dismissed, due_at ASC);
CREATE INDEX IF NOT EXISTS idx_follow_ups_thread ON follow_ups(thread_id);

CREATE TABLE IF NOT EXISTS transfer_jobs (
    id TEXT PRIMARY KEY,
    source_account_id TEXT NOT NULL,
    target_account_id TEXT NOT NULL,
    is_copy INTEGER NOT NULL DEFAULT 0,
    undoing INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_transfer_jobs_created ON transfer_jobs(created_at DESC);

CREATE TABLE IF NOT EXISTS search_folders (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    icon TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    criteria_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_search_folders_sort ON search_folders(sort_order ASC, name ASC);

-- ============================================================================
-- 6. Calendars, Events, Contacts, Notes & Bookmarks
-- ============================================================================
CREATE TABLE IF NOT EXISTS calendars (
    id TEXT PRIMARY KEY,
    account_id TEXT,
    source TEXT NOT NULL,
    remote_id TEXT,
    name TEXT NOT NULL,
    color_hex TEXT NOT NULL,
    is_primary INTEGER NOT NULL DEFAULT 0,
    is_visible INTEGER NOT NULL DEFAULT 1,
    is_read_only INTEGER NOT NULL DEFAULT 0,
    time_zone TEXT
);

CREATE INDEX IF NOT EXISTS idx_calendars_account ON calendars(account_id);

CREATE TABLE IF NOT EXISTS calendar_events (
    id TEXT PRIMARY KEY,
    calendar_id TEXT NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
    account_id TEXT,
    source TEXT NOT NULL,
    remote_id TEXT,
    remote_etag TEXT,
    ical_uid TEXT,
    title TEXT NOT NULL,
    start_at INTEGER NOT NULL,
    end_at INTEGER NOT NULL,
    all_day INTEGER NOT NULL DEFAULT 0,
    rrule TEXT,
    my_rsvp TEXT,
    is_cancelled INTEGER NOT NULL DEFAULT 0,
    linked_message_id TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_calendar_events_range ON calendar_events(calendar_id, start_at, end_at);
CREATE INDEX IF NOT EXISTS idx_calendar_events_time ON calendar_events(start_at, end_at);
CREATE INDEX IF NOT EXISTS idx_calendar_events_ical
    ON calendar_events(ical_uid) WHERE ical_uid IS NOT NULL;

CREATE TABLE IF NOT EXISTS contacts (
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    display_name TEXT NOT NULL DEFAULT '',
    primary_email TEXT,
    primary_email_lower TEXT,
    company TEXT,
    birthday TEXT,
    is_vip INTEGER NOT NULL DEFAULT 0,
    is_starred INTEGER NOT NULL DEFAULT 0,
    is_hidden INTEGER NOT NULL DEFAULT 0,
    frequency INTEGER NOT NULL DEFAULT 0,
    last_contacted_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_contacts_email_lower ON contacts(primary_email_lower);
CREATE INDEX IF NOT EXISTS idx_contacts_group ON contacts(is_hidden, is_starred, frequency DESC);
CREATE INDEX IF NOT EXISTS idx_contacts_recent ON contacts(is_hidden, last_contacted_at DESC);
CREATE INDEX IF NOT EXISTS idx_contacts_birthday
    ON contacts(birthday) WHERE birthday IS NOT NULL;

CREATE TABLE IF NOT EXISTS notes (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL DEFAULT '',
    preview TEXT NOT NULL DEFAULT '',
    is_pinned INTEGER NOT NULL DEFAULT 0,
    linked_message_id TEXT,
    tags_json TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_notes_pin_updated ON notes(is_pinned DESC, updated_at DESC);

CREATE TABLE IF NOT EXISTS bookmarks (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL DEFAULT '',
    url TEXT,
    excerpt TEXT NOT NULL DEFAULT '',
    favicon_url TEXT,
    email_ref_json TEXT,
    note TEXT NOT NULL DEFAULT '',
    tags_json TEXT NOT NULL DEFAULT '[]',
    folder TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_bookmarks_folder_created ON bookmarks(folder, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_bookmarks_created ON bookmarks(created_at DESC);

-- ============================================================================
-- 7. Rules, Rule Undo Log (capped 200), Signatures & Templates
-- ============================================================================
CREATE TABLE IF NOT EXISTS rules (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0,
    match_all INTEGER NOT NULL DEFAULT 1,
    stops_other_rules INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_rules_sort ON rules(sort_order ASC, created_at ASC);

CREATE TABLE IF NOT EXISTS rule_undo_log (
    id TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,
    account_id TEXT NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_rule_undo_created ON rule_undo_log(created_at DESC);

CREATE TABLE IF NOT EXISTS signatures (
    id TEXT PRIMARY KEY,
    account_id TEXT,
    name TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_signatures_account ON signatures(account_id, name ASC);

CREATE TABLE IF NOT EXISTS templates (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    last_used_at INTEGER,
    updated_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_templates_sort ON templates(sort_order ASC, updated_at DESC);

-- ============================================================================
-- 8. AI Sessions, AI Messages, AI Memory, AI Summaries (capped 2000)
-- ============================================================================
CREATE TABLE IF NOT EXISTS ai_sessions (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    scope_json TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    total_input_tokens INTEGER NOT NULL DEFAULT 0,
    total_output_tokens INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_sessions_updated ON ai_sessions(updated_at DESC);

CREATE TABLE IF NOT EXISTS ai_messages (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES ai_sessions(id) ON DELETE CASCADE,
    seq_order INTEGER NOT NULL DEFAULT 0,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_messages_session ON ai_messages(session_id, seq_order ASC, created_at ASC);

CREATE TABLE IF NOT EXISTS ai_memory (
    key TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    date INTEGER NOT NULL,
    subject TEXT NOT NULL DEFAULT '',
    recipients_json TEXT NOT NULL DEFAULT '[]',
    greeting TEXT,
    sign_off TEXT,
    word_count INTEGER NOT NULL DEFAULT 0,
    payload_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_memory_account_date ON ai_memory(account_id, date DESC);
CREATE INDEX IF NOT EXISTS idx_ai_memory_date ON ai_memory(date DESC);

CREATE TABLE IF NOT EXISTS ai_memory_recipients (
    memory_key TEXT NOT NULL REFERENCES ai_memory(key) ON DELETE CASCADE,
    recipient_email TEXT NOT NULL,
    PRIMARY KEY (memory_key, recipient_email)
);

CREATE INDEX IF NOT EXISTS idx_ai_memory_recip_email ON ai_memory_recipients(recipient_email);

CREATE TABLE IF NOT EXISTS ai_summaries (
    message_id TEXT PRIMARY KEY,
    thread_id TEXT,
    summary TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_summaries_updated ON ai_summaries(updated_at DESC);

-- ============================================================================
-- 9. MCP Audit Log, Settings KV & Paired Devices
-- ============================================================================
CREATE TABLE IF NOT EXISTS mcp_audit_log (
    id TEXT PRIMARY KEY,
    timestamp INTEGER NOT NULL,
    source TEXT NOT NULL,
    client_name TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    args_summary TEXT NOT NULL,
    decision TEXT NOT NULL,
    duration_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_mcp_audit_source_ts ON mcp_audit_log(source, timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_mcp_audit_ts ON mcp_audit_log(timestamp DESC);

CREATE TABLE IF NOT EXISTS settings_kv (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS paired_devices (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    platform TEXT NOT NULL,
    paired_at INTEGER NOT NULL,
    last_sync_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_paired_devices_paired ON paired_devices(paired_at DESC);
"#;
