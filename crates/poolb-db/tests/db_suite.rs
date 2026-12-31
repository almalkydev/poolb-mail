//! Comprehensive integration tests and 50k-mailbox performance gate for `poolb-db`.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use chrono::Utc;
use poolb_core::crypto::{Argon2Params, LEGACY_BLOOP_PBKDF2_ITERS, PoolbBackupOptions};
use poolb_core::{
    AccountAlias, AccountNotificationMode, AccountStore, AccountSyncState, AiChatMessage,
    AiChatRole, AiChatScope, AiChatSession, AiProviderKind, AppSettings, Attachment, AuditStore,
    AuthMode, Bookmark, Calendar, CalendarEvent, CalendarEventLook, CalendarSource, CalendarStore,
    Contact, ContactGroup, ContactSource, ContactStore, Draft, EmailAddress, EmailTemplate, Folder,
    LabelColor, LabeledValue, MailAccount, MailCategory, MailProvider, MailRule,
    MailSearchQuery, MailStore, MailboxRole, McpAuditDecision, McpAuditEntry, McpAuditSource,
    MemoryEntry, MemoryStore, Message, MessageFlagUpdate, Note, NoteBookmarkStore, OutboxEntry,
    OutboxStatus, PairedDevice, RsvpStatus, RuleAction, RuleCondition, RuleField,
    RuleLoopProtection, RuleOperator, RuleUndoEntry, RulesStore, SavedSignature, SearchField,
    SearchFolder, SearchFolderCriteria, SettingsStore, SignaturePiece, SignaturePieceKind,
    SnoozedMessage, SyncStatus, ThreadListQuery, TlsMode, TransferItem, TransferJob, TransferStep,
    Workspace, new_id, now_ms,
};
use poolb_db::cas::{BLOB_MAGIC_LZ4, BLOB_MAGIC_RAW, CasStore};
use poolb_db::{
    FollowUpRecord, LATEST_SCHEMA_VERSION, MAX_AI_SUMMARIES, MAX_RULE_UNDO_LOG_ENTRIES, PoolbDb,
};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use uuid::Uuid;

fn make_account(id: &str, email: &str) -> MailAccount {
    MailAccount {
        id: id.to_string(),
        provider: MailProvider::Gmail,
        auth_mode: AuthMode::AppPassword,
        email: email.to_string(),
        display_name: "Test User".to_string(),
        account_name: "Test Account".to_string(),
        username: email.to_string(),
        imap_host: "imap.gmail.com".to_string(),
        imap_port: 993,
        imap_tls: TlsMode::ImplicitTls,
        smtp_host: "smtp.gmail.com".to_string(),
        smtp_port: 465,
        smtp_tls: TlsMode::ImplicitTls,
        use_graph: false,
        oauth_client_id_override: None,
        oauth_tenant_id_override: None,
        color_index: 1,
        avatar_url: None,
        enabled: true,
        sort_order: 0,
        workspace_ids: Vec::new(),
        signature_id: None,
        reply_signature_id: None,
        default_alias_id: None,
        aliases: Vec::new(),
        default_calendar_id: None,
        notification_mode: AccountNotificationMode::All,
        unread_count: 0,
        sync_state: AccountSyncState::default(),
        created_at: now_ms(),
    }
}

fn make_folder(id: &str, account_id: &str, path: &str, role: MailboxRole) -> Folder {
    Folder {
        id: id.to_string(),
        account_id: account_id.to_string(),
        path: path.to_string(),
        name: path.to_string(),
        delimiter: Some("/".to_string()),
        role,
        is_selectable: true,
        show_in_sidebar: true,
        uid_validity: 1,
        uid_next: 1,
        highest_modseq: None,
        delta_link: None,
        unread_count: 0,
        total_count: 0,
        sort_order: 0,
    }
}

fn make_message(
    id: &str,
    thread_id: &str,
    account_id: &str,
    folder_id: &str,
    subject: &str,
    from_email: &str,
    date: i64,
) -> Message {
    Message {
        id: id.to_string(),
        thread_id: thread_id.to_string(),
        account_id: account_id.to_string(),
        folder_id: folder_id.to_string(),
        uid: 1,
        remote_id: None,
        rfc_message_id: Some(format!("<{id}@example.test>")),
        in_reply_to: None,
        references: Vec::new(),
        thread_key: format!("s:{}", subject.to_ascii_lowercase()),
        from: EmailAddress::new(from_email, Some("Sender Name".to_string())),
        to: vec![EmailAddress::new(
            "recipient@example.test",
            Some("Recipient".to_string()),
        )],
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: subject.to_string(),
        snippet: format!("Snippet for {subject}"),
        sanitized_html: Some(format!("<p>Body for {subject}</p>")),
        plain_text: Some(format!("Body for {subject}")),
        headers: BTreeMap::new(),
        date,
        internal_date: date,
        size_bytes: 1024,
        is_read: false,
        is_starred: false,
        is_answered: false,
        is_forwarded: false,
        is_draft: false,
        has_attachments: false,
        list_unsubscribe: None,
        list_unsubscribe_post: None,
        list_id: None,
        precedence: None,
        category: MailCategory::Primary,
        triage_group: None,
        label_keys: Vec::new(),
        tracking_blocked_count: 0,
        blocked_tracker_domains: Vec::new(),
        remote_images_blocked: true,
        remote_images_count: 0,
        phishing_warnings: Vec::new(),
        auth_status: None,
        inline_cids: Vec::new(),
        attachments: Vec::new(),
        calendar_invite: None,
        body_blob_hash: None,
        ai_summary: None,
    }
}

#[tokio::test]
async fn migrations_pragmas_and_schema_tables_verified() {
    let db = PoolbDb::open_in_memory().expect("open_in_memory");
    assert_eq!(db.metrics().schema_version, LATEST_SCHEMA_VERSION);

    // Verify all 31 required tables exist in sqlite_master.
    let expected_tables = [
        "accounts",
        "account_aliases",
        "folders",
        "labels",
        "threads",
        "messages",
        "messages_fts",
        "attachments",
        "drafts",
        "outbox",
        "snoozed_messages",
        "follow_ups",
        "transfer_jobs",
        "calendars",
        "calendar_events",
        "contacts",
        "notes",
        "bookmarks",
        "workspaces",
        "rules",
        "rule_undo_log",
        "signatures",
        "templates",
        "search_folders",
        "ai_sessions",
        "ai_messages",
        "ai_memory",
        "ai_summaries",
        "mcp_audit_log",
        "settings_kv",
        "paired_devices",
    ];

    let existing: HashSet<String> = db
        .engine()
        .read(|conn| {
            let mut stmt = conn
                .prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'view')")
                .unwrap();
            let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
            let mut set = HashSet::new();
            for item in rows {
                set.insert(item.unwrap());
            }
            Ok(set)
        })
        .await
        .expect("list tables");

    for tbl in expected_tables {
        assert!(existing.contains(tbl), "missing required table: {tbl}");
    }

    // Verify covering index idx_threads_folder_date exists.
    let has_idx: bool = db
        .engine()
        .read(|conn| {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_threads_folder_date'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            Ok(count == 1)
        })
        .await
        .unwrap();
    assert!(has_idx, "idx_threads_folder_date must exist");

    // Verify exact startup pragmas on writer & readers.
    let (jm, sync_mode, fk, busy, cache_w, temp_store, wal_auto, j_limit) = db
        .engine()
        .write_interactive(|conn| {
            let jm: String = conn.query_row("PRAGMA journal_mode;", [], |r| r.get(0)).unwrap();
            let sync_mode: i64 = conn.query_row("PRAGMA synchronous;", [], |r| r.get(0)).unwrap();
            let fk: i64 = conn.query_row("PRAGMA foreign_keys;", [], |r| r.get(0)).unwrap();
            let busy: i64 = conn.query_row("PRAGMA busy_timeout;", [], |r| r.get(0)).unwrap();
            let cache_w: i64 = conn.query_row("PRAGMA cache_size;", [], |r| r.get(0)).unwrap();
            let temp_store: i64 = conn.query_row("PRAGMA temp_store;", [], |r| r.get(0)).unwrap();
            let wal_auto: i64 = conn.query_row("PRAGMA wal_autocheckpoint;", [], |r| r.get(0)).unwrap();
            let j_limit: i64 = conn.query_row("PRAGMA journal_size_limit;", [], |r| r.get(0)).unwrap();
            Ok((jm, sync_mode, fk, busy, cache_w, temp_store, wal_auto, j_limit))
        })
        .await
        .unwrap();

    assert_eq!(jm.to_ascii_lowercase(), "wal");
    assert_eq!(sync_mode, 1); // NORMAL
    assert_eq!(fk, 1);
    assert_eq!(busy, 5000);
    assert_eq!(cache_w, -65536);
    assert_eq!(temp_store, 2); // MEMORY
    assert_eq!(wal_auto, 1000);
    assert_eq!(j_limit, 67_108_864);

    let (query_only, cache_r) = db
        .engine()
        .read(|conn| {
            let qo: i64 = conn.query_row("PRAGMA query_only;", [], |r| r.get(0)).unwrap();
            let cr: i64 = conn.query_row("PRAGMA cache_size;", [], |r| r.get(0)).unwrap();
            Ok((qo, cr))
        })
        .await
        .unwrap();
    assert_eq!(query_only, 1);
    assert_eq!(cache_r, -16384);

    // 7 default labels seeded automatically.
    let labels = db.list_labels().await.unwrap();
    assert_eq!(labels.len(), 7);

    // Checkpoint & optimize work cleanly.
    let ckpt = db.checkpoint_passive().await.unwrap();
    assert_eq!(ckpt.busy, 0);
    db.optimize().await.unwrap();
}

#[tokio::test]
async fn concurrent_1w_4r_reads_during_bulk_writes_and_priority_preemption() {
    let db = PoolbDb::open_in_memory().unwrap();
    let acc = make_account("acc1", "user@example.test");
    db.upsert_account(&acc).await.unwrap();
    let inbox = make_folder("f_inbox", "acc1", "INBOX", MailboxRole::Inbox);
    db.upsert_folder(&inbox).await.unwrap();

    let seed_msg = make_message(
        "m_seed",
        "t_seed",
        "acc1",
        "f_inbox",
        "Initial Thread",
        "alice@example.test",
        now_ms(),
    );
    db.upsert_messages(&[seed_msg]).await.unwrap();

    // Hold a bulk write transaction open for 120ms while executing 8 concurrent reader queries.
    let writer_entered = Arc::new(AtomicBool::new(false));
    let writer_done = Arc::new(AtomicBool::new(false));
    let entered_flag = Arc::clone(&writer_entered);
    let done_flag = Arc::clone(&writer_done);

    let db_writer = db.clone();
    let bulk_task = tokio::spawn(async move {
        db_writer
            .engine()
            .write_bulk(move |conn| {
                let tx = conn.transaction().unwrap();
                tx.execute(
                    "INSERT INTO settings_kv (key, value, updated_at) VALUES ('bulk_lock', '1', 1)",
                    [],
                )
                .unwrap();
                entered_flag.store(true, Ordering::Release);
                std::thread::sleep(Duration::from_millis(120));
                tx.commit().unwrap();
                done_flag.store(true, Ordering::Release);
                Ok(())
            })
            .await
            .unwrap();
    });

    while !writer_entered.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    // Spawn 8 concurrent reads across the 4 pinned read-only connections while writer holds tx.
    let read_start = Instant::now();
    let mut handles = Vec::new();
    for _ in 0..8 {
        let db_r = db.clone();
        handles.push(tokio::spawn(async move {
            let page = db_r
                .list_threads(&ThreadListQuery {
                    account_ids: Some(vec!["acc1".to_string()]),
                    folder_id: Some("f_inbox".to_string()),
                    limit: 20,
                    ..ThreadListQuery::default()
                })
                .await
                .unwrap();
            assert_eq!(page.items.len(), 1);
        }));
    }
    for h in handles {
        h.await.unwrap();
    }
    let reads_elapsed = read_start.elapsed();
    // Reads must NOT have waited for the 120ms bulk write to commit!
    assert!(
        !writer_done.load(Ordering::Acquire) || reads_elapsed < Duration::from_millis(100),
        "reads blocked behind bulk write ({reads_elapsed:?})"
    );

    // Now test strict Interactive > Bulk priority preemption on the writer queue:
    // Queue 2 bulk jobs + 1 interactive job while the first bulk job is still finishing.
    let order = Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
    let o1 = Arc::clone(&order);
    let o2 = Arc::clone(&order);
    let o3 = Arc::clone(&order);

    let db_b1 = db.clone();
    let b1 = tokio::spawn(async move {
        db_b1
            .engine()
            .write_bulk(move |_| {
                o1.lock().unwrap().push("bulk_1");
                Ok(())
            })
            .await
            .unwrap();
    });
    let db_b2 = db.clone();
    let b2 = tokio::spawn(async move {
        db_b2
            .engine()
            .write_bulk(move |_| {
                o2.lock().unwrap().push("bulk_2");
                Ok(())
            })
            .await
            .unwrap();
    });
    tokio::time::sleep(Duration::from_millis(5)).await;
    let db_i1 = db.clone();
    let i1 = tokio::spawn(async move {
        db_i1
            .engine()
            .write_interactive(move |_| {
                o3.lock().unwrap().push("interactive");
                Ok(())
            })
            .await
            .unwrap();
    });

    bulk_task.await.unwrap();
    b1.await.unwrap();
    b2.await.unwrap();
    i1.await.unwrap();

    let recorded = order.lock().unwrap().clone();
    assert_eq!(
        recorded[0], "interactive",
        "interactive write must preempt queued bulk writes, got: {recorded:?}"
    );
    assert!(db.metrics().interactive_preemptions >= 1);
}

#[tokio::test]
async fn structured_fts5_search_two_phase_backfill_and_sql_injection_safety() {
    let db = PoolbDb::open_in_memory().unwrap();
    db.upsert_account(&make_account("acc1", "me@example.test"))
        .await
        .unwrap();
    db.upsert_folder(&make_folder("f_inbox", "acc1", "INBOX", MailboxRole::Inbox))
        .await
        .unwrap();
    db.upsert_folder(&make_folder("f_trash", "acc1", "Trash", MailboxRole::Trash))
        .await
        .unwrap();

    let t_jan = chrono::DateTime::parse_from_rfc3339("2026-01-15T12:00:00Z")
        .unwrap()
        .timestamp_millis();
    let t_mar = chrono::DateTime::parse_from_rfc3339("2026-03-20T12:00:00Z")
        .unwrap()
        .timestamp_millis();

    let mut m1 = make_message(
        "m1",
        "t1",
        "acc1",
        "f_inbox",
        "Quarterly Café Invoice #402",
        "alice@acme.example",
        t_mar,
    );
    m1.to = vec![EmailAddress::new("finance@northstar.example", Some("Finance".into()))];
    m1.plain_text = Some("Please process the quarterly report for Berlin office.".to_string());
    m1.is_read = false;
    m1.is_starred = true;
    m1.has_attachments = true;
    m1.category = MailCategory::Receipts;
    m1.label_keys = vec!["cat:receipts".to_string()];
    m1.attachments = vec![Attachment {
        id: "att1".to_string(),
        message_id: "m1".to_string(),
        filename: "invoice-402.pdf".to_string(),
        content_type: "application/pdf".to_string(),
        size_bytes: 2048,
        content_id: None,
        is_inline: false,
        blob_hash: None,
        downloaded: false,
    }];

    let mut m2 = make_message(
        "m2",
        "t2",
        "acc1",
        "f_inbox",
        "General Sync Notes",
        "bob@acme.example",
        t_jan,
    );
    m2.plain_text = Some("We mentioned invoice briefly in the body text here.".to_string());
    m2.is_read = true;
    m2.category = MailCategory::Primary;

    let mut m3_trash = make_message(
        "m3",
        "t3",
        "acc1",
        "f_trash",
        "Deleted Invoice",
        "alice@acme.example",
        t_mar,
    );
    m3_trash.plain_text = Some("Trashed invoice should be excluded by default.".to_string());

    // Insert m1 & m3 normally, and insert m2 using Phase 1 headers-only to verify two-phase FTS5 backfill!
    db.upsert_messages(&[m1, m3_trash]).await.unwrap();
    db.upsert_message_headers_phase1(&[m2]).await.unwrap();

    // Before Phase 2 backfill, body-only word "briefly" in m2 is not yet in FTS5.
    assert_eq!(db.pending_fts_backfill_count().await.unwrap(), 1);
    let before_backfill = db
        .search_messages(&MailSearchQuery {
            raw_query: "briefly".to_string(),
            limit: 10,
            ..MailSearchQuery::default()
        })
        .await
        .unwrap();
    assert!(before_backfill.items.is_empty());

    // Run Phase 2 backfill -> now "briefly" is searchable!
    assert_eq!(db.backfill_fts_bodies(50).await.unwrap(), 1);
    assert_eq!(db.pending_fts_backfill_count().await.unwrap(), 0);
    let after_backfill = db
        .search_messages(&MailSearchQuery {
            raw_query: "briefly".to_string(),
            limit: 10,
            ..MailSearchQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(after_backfill.items.len(), 1);
    assert_eq!(after_backfill.items[0].id, "t2");

    // BM25 ranking: "invoice" matches m1 in subject (weight 10.0) and m2 in body (weight 1.0);
    // m1 must rank FIRST, and m3 in Trash must be excluded by default!
    let ranked = db
        .search_messages(&MailSearchQuery {
            raw_query: "invoice".to_string(),
            limit: 10,
            ..MailSearchQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(ranked.items.len(), 2);
    assert_eq!(ranked.items[0].id, "t1");
    assert_eq!(ranked.items[1].id, "t2");

    // Diacritic-insensitive unicode61 search ("cafe" matches "Café")
    let diacritic = db
        .search_messages(&MailSearchQuery {
            raw_query: "cafe".to_string(),
            limit: 10,
            ..MailSearchQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(diacritic.items.len(), 1);
    assert_eq!(diacritic.items[0].id, "t1");

    // Combined structured operators + quoted phrase
    let structured = db
        .search_messages(&MailSearchQuery {
            raw_query: "from:alice@acme.example to:finance@northstar.example subject:Invoice has:attachment is:unread is:starred label:cat:receipts category:receipts in:inbox after:2026-02-01 before:2026-04-01 \"quarterly report\"".to_string(),
            limit: 10,
            ..MailSearchQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(structured.items.len(), 1);
    assert_eq!(structured.items[0].id, "t1");

    // Explicit `in:trash` overrides default trash exclusion
    let in_trash = db
        .search_messages(&MailSearchQuery {
            raw_query: "in:trash invoice".to_string(),
            limit: 10,
            ..MailSearchQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(in_trash.items.len(), 1);
    assert_eq!(in_trash.items[0].id, "t3");

    // SQL injection & FTS5 syntax-breaking adversarial payloads must NEVER error or mutate DB.
    for payload in [
        "'; DROP TABLE messages; --",
        "from:\"a' OR '1'='1\" \"unterminated quote",
        "AND OR NOT ( ) * : ^ --- ???",
        "subject:\"' UNION SELECT 1,2,3 --\"",
    ] {
        let res = db
            .search_messages(&MailSearchQuery {
                raw_query: payload.to_string(),
                limit: 10,
                ..MailSearchQuery::default()
            })
            .await;
        assert!(res.is_ok(), "adversarial query failed: {payload} -> {res:?}");
    }
    // Verify messages table is completely intact after injection probes.
    assert!(db.get_message(&"m1".to_string()).await.unwrap().is_some());
}

#[tokio::test]
async fn cas_dedup_lz4_mime_selection_and_quota_trim() {
    let db = PoolbDb::open_in_memory().unwrap();
    let cas = db.cas();

    // Compressible HTML payload -> LZ4 compressed (`PLZ4`) and smaller on disk
    let html = "<html><body>".to_string() + &"Repeated email paragraph text. ".repeat(200) + "</body></html>";
    let h1 = cas.put_with_mime(html.as_bytes(), "text/html; charset=utf-8").unwrap();
    let h2 = cas.put_with_mime(html.as_bytes(), "text/html").unwrap();
    assert_eq!(h1, h2, "identical payloads must deduplicate to same BLAKE3 hash");

    let expected_path = db.data_dir().join("blobs").join(&h1[0..2]).join(&h1);
    assert!(expected_path.exists());
    let raw_html_file = cas.read_raw_disk_file(&h1).unwrap().unwrap();
    assert_eq!(&raw_html_file[0..4], BLOB_MAGIC_LZ4);
    assert!(
        raw_html_file.len() < html.len() / 2,
        "LZ4 should compress repetitive HTML significantly"
    );
    assert_eq!(cas.get(&h1).unwrap().unwrap(), html.as_bytes());

    // Already-compressed MIME types MUST skip LZ4 (`PRAW`)
    let sample_payload = vec![0xABu8; 2048];
    for mime in [
        "image/jpeg",
        "image/png",
        "image/webp",
        "application/zip",
        "video/mp4",
        "application/pdf",
    ] {
        assert!(!CasStore::is_compressible_mime(mime), "{mime} should not be compressed");
        let h = cas.put_with_mime(&sample_payload, mime).unwrap();
        let disk = cas.read_raw_disk_file(&h).unwrap().unwrap();
        assert_eq!(&disk[0..4], BLOB_MAGIC_RAW, "{mime} must be stored raw");
        assert_eq!(cas.get(&h).unwrap().unwrap(), sample_payload);
    }

    // Path traversal rejection
    assert!(cas.get("../../etc/passwd").is_err());

    // Quota trim respects protected hashes
    let b_evict = cas.put(&vec![1u8; 4096], false).unwrap();
    let b_keep = cas.put(&vec![2u8; 4096], false).unwrap();
    let mut protected = HashSet::new();
    protected.insert(b_keep.clone());
    let freed = cas.trim_to_quota(1024, 1024, &protected).unwrap();
    assert!(freed >= 4096);
    assert!(cas.contains(&b_keep), "protected hash must not be evicted");
    assert!(!cas.contains(&b_evict), "unprotected hash should be evicted");
}

#[tokio::test]
async fn all_nine_store_traits_and_retention_caps() {
    let db = PoolbDb::open_in_memory().unwrap();
    let now = now_ms();

    // 1. AccountStore + aliases + workspaces + paired devices
    let mut acc = make_account("acc_a", "a@example.test");
    acc.aliases.push(AccountAlias {
        id: "al_1".to_string(),
        account_id: "acc_a".to_string(),
        email: "alias@example.test".to_string(),
        display_name: "Alias".to_string(),
        custom_smtp_host: None,
        custom_smtp_port: None,
        custom_smtp_tls: None,
        custom_smtp_username: None,
        has_custom_smtp_password: false,
        signature_id: None,
        is_wildcard_domain: false,
        from_fastmail_jmap: false,
    });
    db.upsert_account(&acc).await.unwrap();
    db.upsert_workspace(&Workspace {
        id: "ws1".to_string(),
        name: "Work".to_string(),
        icon: "briefcase".to_string(),
        color_hex: "#0A84FF".to_string(),
        account_ids: vec!["acc_a".to_string()],
        focus_mode: true,
        show_unread_count: true,
        sort_order: 0,
    })
    .await
    .unwrap();
    let loaded_acc = db.get_account(&"acc_a".to_string()).await.unwrap().unwrap();
    assert_eq!(loaded_acc.aliases.len(), 1);
    assert_eq!(loaded_acc.workspace_ids, vec!["ws1"]);

    db.update_sync_state(
        &"acc_a".to_string(),
        &AccountSyncState {
            status: SyncStatus::Syncing,
            last_sync_at: Some(now),
            last_error: None,
            messages_synced: 42,
            is_initial_sync: false,
            backoff_until: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        db.get_account(&"acc_a".to_string())
            .await
            .unwrap()
            .unwrap()
            .sync_state
            .messages_synced,
        42
    );

    db.upsert_paired_device(&PairedDevice {
        id: "dev1".to_string(),
        name: "Workstation".to_string(),
        platform: "windows".to_string(),
        paired_at: now,
        last_sync_at: Some(now),
    })
    .await
    .unwrap();
    assert_eq!(db.list_paired_devices().await.unwrap().len(), 1);

    // 2. MailStore: folders, messages, flags, move, labels, drafts, outbox (MaybeSent excluded), snoozed, follow-ups, transfers
    db.upsert_folder(&make_folder("f1", "acc_a", "INBOX", MailboxRole::Inbox))
        .await
        .unwrap();
    db.upsert_folder(&make_folder("f2", "acc_a", "Archive", MailboxRole::Archive))
        .await
        .unwrap();
    let msg = make_message("m1", "t1", "acc_a", "f1", "Hello", "s@example.test", now);
    db.upsert_messages(&[msg]).await.unwrap();
    db.update_message_flags(&MessageFlagUpdate {
        message_ids: vec!["m1".to_string()],
        is_read: Some(true),
        is_starred: Some(true),
        is_answered: Some(true),
        is_muted: None,
    })
    .await
    .unwrap();
    db.set_message_labels(&["m1".to_string()], &["vip".to_string()], &[])
        .await
        .unwrap();
    db.set_message_triage_group(&"m1".to_string(), Some("team"))
        .await
        .unwrap();
    db.move_messages_local(&["m1".to_string()], &"f2".to_string())
        .await
        .unwrap();

    let thr = db.get_thread(&"t1".to_string()).await.unwrap().unwrap();
    assert!(thr.is_read);
    assert!(thr.is_starred);
    assert_eq!(thr.folder_id, "f2");
    assert_eq!(thr.triage_group.as_deref(), Some("team"));
    assert_eq!(thr.label_keys, vec!["vip"]);

    // Draft + Outbox (MaybeSent must NOT appear in list_due_outbox_entries)
    db.upsert_draft(&Draft {
        id: "d1".to_string(),
        account_id: "acc_a".to_string(),
        alias_id: None,
        from: None,
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Draft Subj".to_string(),
        html_body: String::new(),
        plain_body: "hi".to_string(),
        quote_html: None,
        quote_text: None,
        in_reply_to: None,
        references: Vec::new(),
        reply_to_message_id: None,
        reply_mode: None,
        attachments: Vec::new(),
        signature_id: None,
        remote_uid: None,
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(db.list_drafts(Some(&"acc_a".to_string())).await.unwrap().len(), 1);

    let mk_outbox = |id: &str, status: OutboxStatus| OutboxEntry {
        id: id.to_string(),
        account_id: "acc_a".to_string(),
        alias_id: None,
        draft_id: None,
        status,
        undo_until: None,
        scheduled_at: None,
        send_at: now - 1000,
        attempts: 0,
        last_attempt_at: None,
        failure_reason: None,
        reopens_compose: false,
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: id.to_string(),
        html_body: String::new(),
        plain_body: String::new(),
        in_reply_to: None,
        references: Vec::new(),
        answering_message_id: None,
        attachments: Vec::new(),
        created_at: now,
        updated_at: now,
    };
    db.upsert_outbox_entry(&mk_outbox("ob_due", OutboxStatus::Scheduled))
        .await
        .unwrap();
    db.upsert_outbox_entry(&mk_outbox("ob_maybe", OutboxStatus::MaybeSent))
        .await
        .unwrap();
    let due = db.list_due_outbox_entries(now).await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, "ob_due");

    // Snoozed + Follow-ups + TransferJob + SearchFolder
    db.upsert_snoozed(&SnoozedMessage {
        id: "sn1".to_string(),
        account_id: "acc_a".to_string(),
        message_id: "m1".to_string(),
        rfc_message_id: "<m1@example.test>".to_string(),
        until: now - 500,
        snooze_folder: "Snoozed".to_string(),
        return_folder: "INBOX".to_string(),
    })
    .await
    .unwrap();
    assert_eq!(db.list_due_snoozed(now).await.unwrap().len(), 1);

    db.upsert_follow_up(&FollowUpRecord {
        id: "fu1".to_string(),
        account_id: "acc_a".to_string(),
        thread_id: "t1".to_string(),
        message_id: "m1".to_string(),
        due_at: now - 100,
        dismissed: false,
        created_at: now,
    })
    .await
    .unwrap();
    assert_eq!(db.list_follow_ups(Some(now)).await.unwrap().len(), 1);

    db.upsert_transfer_job(&TransferJob {
        id: "tj1".to_string(),
        source_account_id: "acc_a".to_string(),
        source_folder_path: "INBOX".to_string(),
        source_uid_validity: 1,
        target_account_id: "acc_a".to_string(),
        target_folder_path: "Archive".to_string(),
        target_uid_validity: 2,
        is_copy: false,
        undoing: false,
        items: vec![TransferItem {
            source_uid: 1,
            rfc_message_id: None,
            internal_date: now,
            flags: vec!["\\Seen".to_string()],
            temp_blob_hash: None,
            target_uid: None,
            step: TransferStep::Waiting,
            already_existed_at_target: false,
            error: None,
        }],
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(db.list_transfer_jobs().await.unwrap().len(), 1);

    db.upsert_search_folder(&SearchFolder {
        id: "sf1".to_string(),
        name: "Starred".to_string(),
        icon: "star".to_string(),
        criteria: SearchFolderCriteria {
            text: String::new(),
            field: SearchField::All,
            account_ids: None,
            unread_only: false,
            starred_only: true,
            with_attachments: false,
            days: None,
            categories: Vec::new(),
            label_keys: Vec::new(),
        },
        sort_order: 0,
    })
    .await
    .unwrap();
    assert_eq!(db.list_search_folders().await.unwrap().len(), 1);

    // 3. CalendarStore
    db.upsert_calendar(&Calendar {
        id: "cal1".to_string(),
        account_id: Some("acc_a".to_string()),
        source: CalendarSource::Local,
        remote_id: None,
        name: "Primary".to_string(),
        color_hex: "#0A84FF".to_string(),
        is_primary: true,
        is_visible: true,
        is_read_only: false,
        time_zone: Some("UTC".to_string()),
    })
    .await
    .unwrap();
    db.upsert_event(&CalendarEvent {
        id: "ev1".to_string(),
        calendar_id: "cal1".to_string(),
        account_id: Some("acc_a".to_string()),
        source: CalendarSource::Local,
        remote_id: None,
        remote_etag: None,
        ical_uid: None,
        title: "Standup".to_string(),
        description: None,
        location: None,
        meeting_url: None,
        start_at: now,
        end_at: now + 3_600_000,
        all_day: false,
        time_zone: Some("UTC".to_string()),
        recurrence: None,
        recurrence_master_id: None,
        attendees: Vec::new(),
        organizer: None,
        my_rsvp: Some(RsvpStatus::NeedsAction),
        look: CalendarEventLook::Awaiting,
        is_cancelled: false,
        reminder_minutes: Some(15),
        linked_message_id: None,
        color_override: None,
        can_edit: true,
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    db.update_rsvp(&"ev1".to_string(), RsvpStatus::Accepted)
        .await
        .unwrap();
    let evs = db
        .list_events(now - 1000, now + 7_200_000, Some(&["cal1".to_string()]))
        .await
        .unwrap();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].my_rsvp, Some(RsvpStatus::Accepted));

    // 4. ContactStore (including 14-day UpcomingBirthdays)
    let bday_soon = (Utc::now().date_naive() + chrono::Duration::days(3))
        .format("--%m-%d")
        .to_string();
    db.upsert_contact(&Contact {
        id: "ct1".to_string(),
        source: ContactSource::Poolb,
        display_name: "Ada Lovelace".to_string(),
        given_name: Some("Ada".to_string()),
        family_name: Some("Lovelace".to_string()),
        nickname: None,
        company: Some("Analytical Engines".to_string()),
        job_title: None,
        primary_email: Some("ada@example.test".to_string()),
        emails: vec![LabeledValue {
            label: "work".to_string(),
            value: "ada@example.test".to_string(),
        }],
        phones: Vec::new(),
        addresses: Vec::new(),
        urls: Vec::new(),
        birthday: Some(bday_soon),
        notes: String::new(),
        avatar_blob_hash: None,
        is_vip: true,
        is_starred: false,
        is_hidden: false,
        frequency: 10,
        last_contacted_at: Some(now),
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    assert!(db.find_by_email("ADA@EXAMPLE.TEST").await.unwrap().is_some());
    let upcoming = db
        .list_contacts(ContactGroup::UpcomingBirthdays, None, 20)
        .await
        .unwrap();
    assert_eq!(upcoming.len(), 1);

    // 5. NoteBookmarkStore
    db.upsert_note(&Note {
        id: "n1".to_string(),
        title: "Ideas".to_string(),
        text: "Ideas\nRust + SQLite WAL".to_string(),
        preview: "Rust + SQLite WAL".to_string(),
        is_pinned: true,
        linked_message_id: None,
        tags: vec!["rust".to_string()],
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(db.list_notes(Some("SQLite")).await.unwrap().len(), 1);

    db.upsert_bookmark(&Bookmark {
        id: "b1".to_string(),
        title: "SQLite Docs".to_string(),
        url: Some("https://sqlite.org".to_string()),
        excerpt: "Fast embedded DB".to_string(),
        favicon_url: None,
        email_ref: None,
        note: String::new(),
        tags: vec!["db".to_string()],
        folder: Some("Docs".to_string()),
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(
        db.list_bookmarks(Some("embedded"), Some("Docs"))
            .await
            .unwrap()
            .len(),
        1
    );

    // 6. SettingsStore
    let mut settings = AppSettings::default();
    settings.general.undo_time_limit_secs = 60;
    db.save_settings(&settings).await.unwrap();
    assert_eq!(
        db.load_settings().await.unwrap().general.undo_time_limit_secs,
        60
    );

    // 7. RulesStore + 200-entry rule_undo_log cap!
    db.upsert_rule(&MailRule {
        id: "r1".to_string(),
        name: "Archive Newsletters".to_string(),
        enabled: true,
        sort_order: 0,
        match_all: true,
        stops_other_rules: false,
        account_ids: Vec::new(),
        conditions: vec![RuleCondition {
            field: RuleField::Category,
            operator: RuleOperator::Is,
            value: "newsletters".to_string(),
        }],
        actions: vec![RuleAction::Archive],
        loop_protection: RuleLoopProtection::default(),
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(db.list_rules().await.unwrap().len(), 1);

    for i in 0..(MAX_RULE_UNDO_LOG_ENTRIES + 15) {
        db.append_rule_undo_entry(&RuleUndoEntry {
            id: format!("undo_{i:04}"),
            created_at: now + i as i64,
            account_id: "acc_a".to_string(),
            rule_ids: vec!["r1".to_string()],
            message_ids: vec!["m1".to_string()],
            moved_from_folder: None,
            moved_to_folder: None,
            copied_to_folder: None,
            marked_read: true,
            starred: false,
            added_labels: Vec::new(),
            forwarded_to: Vec::new(),
            replied: false,
            muted: false,
            undone: false,
        })
        .await
        .unwrap();
    }
    let undo_rows = db.list_rule_undo_entries(500).await.unwrap();
    assert_eq!(
        undo_rows.len(),
        MAX_RULE_UNDO_LOG_ENTRIES,
        "rule_undo_log must be capped at 200"
    );
    db.mark_rule_undone(&undo_rows[0].id).await.unwrap();

    db.upsert_signature(&SavedSignature {
        id: "sig1".to_string(),
        account_id: Some("acc_a".to_string()),
        name: "Default".to_string(),
        pieces: vec![SignaturePiece {
            kind: SignaturePieceKind::Text,
            value: "Best,".to_string(),
            href: None,
        }],
        html: "<p>Best,</p>".to_string(),
        plain_text: "Best,".to_string(),
        include_separator: true,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(
        db.list_signatures(Some(&"acc_a".to_string()))
            .await
            .unwrap()
            .len(),
        1
    );

    db.upsert_template(&EmailTemplate {
        id: "tpl1".to_string(),
        name: "Intro".to_string(),
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Intro".to_string(),
        html_body: String::new(),
        plain_body: "Hello".to_string(),
        attachments: Vec::new(),
        from_account_id: None,
        from_alias_id: None,
        sort_order: 0,
        last_used_at: None,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(db.list_templates().await.unwrap().len(), 1);

    // 8. MemoryStore + WritingStyleProfile + ChatSessions
    db.upsert_memory_entry(&MemoryEntry {
        key: "mem1".to_string(),
        account_id: "acc_a".to_string(),
        date: now,
        subject: "Hi".to_string(),
        recipients: vec!["friend@example.test".to_string()],
        reply_text: "Hey! Sounds great. Thanks!".to_string(),
        incoming_text: None,
        incoming_from: None,
        greeting: Some("Hey!".to_string()),
        sign_off: Some("Thanks!".to_string()),
        word_count: 15,
        term_vector: BTreeMap::new(),
    })
    .await
    .unwrap();
    let profile = db.writing_style_profile().await.unwrap();
    assert_eq!(profile.total_samples, 1);
    assert_eq!(profile.global_greeting.as_deref(), Some("Hey!"));
    assert_eq!(db.forget_recipient("FRIEND@example.test").await.unwrap(), 1);

    db.upsert_chat_session(&AiChatSession {
        id: "cs1".to_string(),
        title: "Test Chat".to_string(),
        scope: AiChatScope::AllAccounts,
        provider: AiProviderKind::Gemini,
        model: "gemini-flash-latest".to_string(),
        messages: vec![AiChatMessage {
            id: "cm1".to_string(),
            session_id: "cs1".to_string(),
            role: AiChatRole::User,
            content: "Hello".to_string(),
            tool_calls: Vec::new(),
            approvals: Vec::new(),
            referenced_emails: Vec::new(),
            follow_ups: Vec::new(),
            attachments: Vec::new(),
            answered_by_model: None,
            input_tokens: 5,
            output_tokens: 0,
            elapsed_ms: None,
            is_error: false,
            created_at: now,
        }],
        total_input_tokens: 5,
        total_output_tokens: 0,
        created_at: now,
        updated_at: now,
    })
    .await
    .unwrap();
    assert_eq!(
        db.get_chat_session(&"cs1".to_string())
            .await
            .unwrap()
            .unwrap()
            .messages
            .len(),
        1
    );

    // 9. AuditStore
    db.append_audit_entry(&McpAuditEntry {
        id: new_id(),
        timestamp: now,
        source: McpAuditSource::McpHttp,
        client_name: "TestClient".to_string(),
        tool_name: "search_mail".to_string(),
        args_summary: "q=hello".to_string(),
        decision: McpAuditDecision::Allowed,
        duration_ms: 4,
    })
    .await
    .unwrap();
    assert_eq!(
        db.list_audit_entries(Some(McpAuditSource::McpHttp), 10)
            .await
            .unwrap()
            .len(),
        1
    );

    // Verify ai_summaries 2000-entry cap cleanly via direct batch + set_message_ai_summary trigger.
    db.engine()
        .write_bulk(move |conn| {
            let tx = conn.transaction().unwrap();
            {
                let mut stmt = tx
                    .prepare("INSERT INTO ai_summaries (message_id, thread_id, summary, updated_at) VALUES (?1, 't1', 'sum', ?2)")
                    .unwrap();
                for i in 0..(MAX_AI_SUMMARIES + 25) {
                    stmt.execute(rusqlite::params![format!("sum_msg_{i}"), now + i as i64])
                        .unwrap();
                }
            }
            tx.commit().unwrap();
            Ok(())
        })
        .await
        .unwrap();
    db.set_message_ai_summary(&"m1".to_string(), "Latest summary")
        .await
        .unwrap();
    assert_eq!(db.ai_summaries_count().await.unwrap(), MAX_AI_SUMMARIES as u64);
}

#[tokio::test]
async fn poolbbackup_roundtrip_tamper_detection_and_bloopbackup_import() {
    let src_db = PoolbDb::open_in_memory().unwrap();
    let summary = src_db.seed_demo_fixture().await.unwrap();
    assert_eq!(summary.accounts, 2);

    let extra_blob_hash = src_db
        .put_blob(b"important attachment bytes for backup test", true)
        .await
        .unwrap();

    let backup_dir = std::env::temp_dir().join(format!("poolb-bkp-test-{}", Uuid::now_v7()));
    fs::create_dir_all(&backup_dir).unwrap();
    let backup_path = backup_dir.join("test.poolbbackup");

    let fast_opts = PoolbBackupOptions {
        includes_attachments: true,
        includes_credentials: false,
        compress_lz4: true,
        chunk_size: 16 * 1024,
        kdf: Argon2Params {
            m_cost_kib: 1024,
            t_cost: 1,
            p_cost: 1,
        },
    };

    let exported = src_db
        .export_poolb_backup_with_options(&backup_path, "correct-horse-battery", fast_opts, true)
        .await
        .unwrap();
    assert!(exported.size_bytes > 56);
    assert!(exported.recovery_key.is_some());
    assert!(exported.manifest.blob_count >= 2);

    // Restore into a completely fresh PoolbDb!
    let dst_db = PoolbDb::open_in_memory().unwrap();
    let restored = dst_db
        .restore_poolb_backup(&backup_path, "correct-horse-battery")
        .await
        .unwrap();
    assert_eq!(restored.manifest.account_count, 2);
    assert!(restored.restored_blobs >= 2);
    assert_eq!(dst_db.list_accounts().await.unwrap().len(), 2);
    assert_eq!(
        dst_db.get_blob(&extra_blob_hash).await.unwrap().unwrap(),
        b"important attachment bytes for backup test"
    );
    // FTS5 works immediately on restored database!
    let search = dst_db
        .search_messages(&MailSearchQuery {
            raw_query: "architecture".to_string(),
            limit: 10,
            ..MailSearchQuery::default()
        })
        .await
        .unwrap();
    assert!(!search.items.is_empty());

    // Wrong passphrase must fail
    assert!(
        dst_db
            .restore_poolb_backup(&backup_path, "wrong-passphrase")
            .await
            .is_err()
    );

    // Tampered ciphertext byte must fail authentication
    let mut tampered = fs::read(&backup_path).unwrap();
    let mid = tampered.len() / 2;
    tampered[mid] ^= 0xFF;
    let tampered_path = backup_dir.join("tampered.poolbbackup");
    fs::write(&tampered_path, &tampered).unwrap();
    assert!(
        dst_db
            .restore_poolb_backup(&tampered_path, "correct-horse-battery")
            .await
            .is_err()
    );

    // Truncated backup must fail
    let truncated_path = backup_dir.join("truncated.poolbbackup");
    fs::write(&truncated_path, &tampered[..100]).unwrap();
    assert!(
        dst_db
            .restore_poolb_backup(&truncated_path, "correct-horse-battery")
            .await
            .is_err()
    );

    // Synthesize a legacy `.bloopbackup` v2 archive (PBKDF2-HMAC-SHA256 310k + AES-256-GCM)
    // and verify read-only import adapter!
    let legacy_v1_json = serde_json::json!({
        "format": 1,
        "accounts": [
            { "email": "migrated@fastmail.fm", "displayName": "Migrated User" }
        ],
        "labels": [
            { "key": "legacy_work", "name": "Legacy Work", "color": 5 }
        ],
        "notes": [
            { "text": "Legacy Note\nImported cleanly from Bloop", "isPinned": true }
        ],
        "bookmarks": [
            { "title": "Legacy Link", "url": "https://example.org" }
        ],
        "contacts": [
            { "displayName": "Legacy Contact", "primaryEmail": "contact@example.org" }
        ],
        "secrets": { "salt": "AAAA", "sealed": "BBBB" }
    });
    let v1_bytes = serde_json::to_vec(&legacy_v1_json).unwrap();

    let rng = SystemRandom::new();
    let mut master_key = [0u8; 32];
    let mut salt = [0u8; 16];
    let mut seal_nonce = [0u8; 12];
    let mut box_nonce = [0u8; 12];
    rng.fill(&mut master_key).unwrap();
    rng.fill(&mut salt).unwrap();
    rng.fill(&mut seal_nonce).unwrap();
    rng.fill(&mut box_nonce).unwrap();

    let legacy_pw = "legacy-pass-123";
    let mut derived = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        NonZeroU32::new(LEGACY_BLOOP_PBKDF2_ITERS).unwrap(),
        &salt,
        legacy_pw.as_bytes(),
        &mut derived,
    );

    let seal_key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &derived).unwrap());
    let mut sealed_mk = master_key.to_vec();
    seal_key
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(seal_nonce),
            Aad::empty(),
            &mut sealed_mk,
        )
        .unwrap();
    let mut seal_blob = seal_nonce.to_vec();
    seal_blob.extend_from_slice(&sealed_mk);

    let box_key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &master_key).unwrap());
    let mut box_ct = v1_bytes;
    box_key
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(box_nonce),
            Aad::empty(),
            &mut box_ct,
        )
        .unwrap();
    let mut box_blob = box_nonce.to_vec();
    box_blob.extend_from_slice(&box_ct);

    let bloop_v2 = serde_json::json!({
        "box": BASE64_STD.encode(&box_blob),
        "byPassword": {
            "salt": BASE64_STD.encode(salt),
            "sealed": BASE64_STD.encode(&seal_blob),
            "iterations": LEGACY_BLOOP_PBKDF2_ITERS
        }
    });
    let bloop_path = backup_dir.join("legacy.bloopbackup");
    fs::write(&bloop_path, serde_json::to_vec(&bloop_v2).unwrap()).unwrap();

    let import_db = PoolbDb::open_in_memory().unwrap();
    let report = import_db
        .import_bloop_backup(&bloop_path, Some(legacy_pw))
        .await
        .unwrap();
    assert_eq!(report.format_version, 2);
    assert_eq!(report.accounts_imported, 1);
    assert_eq!(report.labels_imported, 1);
    assert_eq!(report.notes_imported, 1);
    assert_eq!(report.bookmarks_imported, 1);
    assert_eq!(report.contacts_imported, 1);
    assert!(report.credentials_skipped, "legacy credentials must be skipped");

    let _ = fs::remove_dir_all(&backup_dir);
}

#[tokio::test]
async fn demo_fixture_seeding_is_idempotent() {
    let db = PoolbDb::open_in_memory().unwrap();
    let s1 = db.seed_demo_fixture().await.unwrap();
    let s2 = db.seed_demo_fixture().await.unwrap();
    assert_eq!(s1, s2);
    assert_eq!(db.list_accounts().await.unwrap().len(), 2);
    assert_eq!(
        db.list_contacts(ContactGroup::UpcomingBirthdays, None, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    let _ = LabelColor::Blue;
}

/// Performance regression gate (arch-rfc.md Section 8 + brief item 7):
/// - 50,000 synthetic email headers bulk insert
/// - Folder thread page query < 5 ms
/// - FTS5 structured search query < 15 ms
#[tokio::test]
async fn bench_50k_mailbox() {
    let db = PoolbDb::open_in_memory().unwrap();
    db.upsert_account(&make_account("bench_acc", "bench@example.test"))
        .await
        .unwrap();
    db.upsert_folder(&make_folder(
        "bench_inbox",
        "bench_acc",
        "INBOX",
        MailboxRole::Inbox,
    ))
    .await
    .unwrap();

    const TOTAL_MSGS: usize = 50_000;
    const BATCH_SIZE: usize = 5_000;
    let base_ts: i64 = 1_700_000_000_000;

    let mut total_insert = Duration::ZERO;
    for batch_start in (0..TOTAL_MSGS).step_by(BATCH_SIZE) {
        let mut batch = Vec::with_capacity(BATCH_SIZE);
        for i in batch_start..(batch_start + BATCH_SIZE) {
            let subject = if i % 500 == 0 {
                format!("Quarterly Architecture Milestone #{i}")
            } else {
                format!("Automated Notification Update #{i}")
            };
            let mut m = make_message(
                &format!("bm_{i:05}"),
                &format!("bt_{i:05}"),
                "bench_acc",
                "bench_inbox",
                &subject,
                if i % 10 == 0 {
                    "alice@northstar.example"
                } else {
                    "noreply@updates.example"
                },
                base_ts + (i as i64) * 1000,
            );
            m.sanitized_html = None;
            m.plain_text = None;
            m.is_read = i % 3 != 0;
            m.is_starred = i % 100 == 0;
            batch.push(m);
        }
        let t0 = Instant::now();
        db.upsert_message_headers_phase1(&batch).await.unwrap();
        total_insert += t0.elapsed();
    }

    // Warm reader prepared statements once, then measure steady-state latencies.
    let folder_query = ThreadListQuery {
        account_ids: Some(vec!["bench_acc".to_string()]),
        folder_id: Some("bench_inbox".to_string()),
        limit: 50,
        ..ThreadListQuery::default()
    };
    let warmup_page = db.list_threads(&folder_query).await.unwrap();
    assert_eq!(warmup_page.items.len(), 50);
    assert!(warmup_page.next_cursor.is_some());

    // Measure folder thread list page query (page 1 & page 2 keyset cursor)
    let t_page1 = Instant::now();
    let page1 = db.list_threads(&folder_query).await.unwrap();
    let page1_ms = t_page1.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(page1.items.len(), 50);

    let t_page2 = Instant::now();
    let page2 = db
        .list_threads(&ThreadListQuery {
            cursor: page1.next_cursor.clone(),
            ..folder_query
        })
        .await
        .unwrap();
    let page2_ms = t_page2.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(page2.items.len(), 50);
    assert_ne!(page1.items[0].id, page2.items[0].id);

    // Measure FTS5 structured search query across 50,000 headers
    let fts_query = MailSearchQuery {
        raw_query: "from:alice@northstar.example Architecture Milestone".to_string(),
        limit: 25,
        ..MailSearchQuery::default()
    };
    let _ = db.search_messages(&fts_query).await.unwrap(); // warm FTS5 pages
    let t_fts = Instant::now();
    let fts_res = db.search_messages(&fts_query).await.unwrap();
    let fts_ms = t_fts.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(fts_res.items.len(), 25);

    eprintln!(
        "[bench_50k_mailbox] 50k_headers_insert={:.1}ms ({:.0} hdr/s) | folder_page1={:.3}ms | folder_page2={:.3}ms | fts5_search={:.3}ms",
        total_insert.as_secs_f64() * 1000.0,
        (TOTAL_MSGS as f64) / total_insert.as_secs_f64(),
        page1_ms,
        page2_ms,
        fts_ms,
    );

    assert!(
        page1_ms < 5.0,
        "folder page 1 query exceeded 5ms gate: {page1_ms:.3}ms"
    );
    assert!(
        page2_ms < 5.0,
        "folder page 2 query exceeded 5ms gate: {page2_ms:.3}ms"
    );
    assert!(
        fts_ms < 15.0,
        "FTS5 structured search exceeded 15ms gate: {fts_ms:.3}ms"
    );
}

#[tokio::test]
async fn imap_uid_dedup_inbox_sent_thread_priority_and_flag_sync() {
    let db = PoolbDb::open_in_memory().unwrap();
    db.upsert_account(&make_account("gm_acc", "user@gmail.com"))
        .await
        .unwrap();

    let mut inbox = make_folder("gm_inbox", "gm_acc", "INBOX", MailboxRole::Inbox);
    inbox.total_count = 5000;
    db.upsert_folder(&inbox).await.unwrap();
    let sent = make_folder("gm_sent", "gm_acc", "[Gmail]/Sent Mail", MailboxRole::Sent);
    db.upsert_folder(&sent).await.unwrap();

    // 1. Insert message with legacy random ID and UID 100
    let mut m1 = make_message(
        "legacy_uuid_100",
        "thr_conv_1",
        "gm_acc",
        "gm_inbox",
        "Project Kickoff",
        "alice@example.com",
        1_700_000_100_000,
    );
    m1.uid = 100;
    m1.is_read = false;
    db.upsert_messages(&[m1]).await.unwrap();

    // Re-upsert same (account_id, folder_id, uid=100) with deterministic ID -> must dedup!
    let mut m1_dup = make_message(
        "imap_deterministic_100",
        "thr_conv_1",
        "gm_acc",
        "gm_inbox",
        "Project Kickoff",
        "alice@example.com",
        1_700_000_100_000,
    );
    m1_dup.uid = 100;
    m1_dup.is_read = false;
    db.upsert_messages(&[m1_dup]).await.unwrap();

    let (min_uid, max_uid, count) = db.folder_uid_bounds("gm_acc", "gm_inbox").await.unwrap();
    assert_eq!((min_uid, max_uid, count), (Some(100), Some(100), 1));

    // Server total_count (5000) must NOT be clobbered down to 1!
    let folders = db.list_folders(Some(&"gm_acc".to_string())).await.unwrap();
    let f_inb = folders.iter().find(|f| f.id == "gm_inbox").unwrap();
    assert_eq!(f_inb.total_count, 5000);

    // 2. Reply lands in Sent with a NEWER timestamp -> thread MUST stay in Inbox AND show in Sent!
    let mut reply = make_message(
        "imap_sent_50",
        "thr_conv_1",
        "gm_acc",
        "gm_sent",
        "Re: Project Kickoff",
        "user@gmail.com",
        1_700_000_200_000,
    );
    reply.uid = 50;
    reply.is_read = true;
    db.upsert_messages(&[reply]).await.unwrap();

    let thr = db.get_thread(&"thr_conv_1".to_string()).await.unwrap().unwrap();
    assert_eq!(thr.folder_id, "gm_inbox", "Sent reply must never hijack thread out of Inbox");
    assert_eq!(thr.message_count, 2);

    let inb_threads = db
        .list_threads(&ThreadListQuery {
            account_ids: Some(vec!["gm_acc".to_string()]),
            mailbox_role: Some(MailboxRole::Inbox),
            limit: 20,
            ..ThreadListQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(inb_threads.items.len(), 1);

    let sent_threads = db
        .list_threads(&ThreadListQuery {
            account_ids: Some(vec!["gm_acc".to_string()]),
            mailbox_role: Some(MailboxRole::Sent),
            limit: 20,
            ..ThreadListQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(sent_threads.items.len(), 1, "Replied thread must also appear in Sent");

    // 3. CONDSTORE flag update syncs read & star status by UID
    let touched = db
        .apply_imap_flag_updates("gm_acc", "gm_inbox", &[(100, true, true, true)])
        .await
        .unwrap();
    assert_eq!(touched, vec!["thr_conv_1".to_string()]);
    let updated_thr = db.get_thread(&"thr_conv_1".to_string()).await.unwrap().unwrap();
    assert!(updated_thr.is_read);
    assert!(updated_thr.is_starred);
    assert!(updated_thr.is_answered);

    // 4. UIDVALIDITY reset clears folder messages cleanly
    db.clear_folder_messages("gm_acc", "gm_inbox").await.unwrap();
    let (_, _, after_clear) = db.folder_uid_bounds("gm_acc", "gm_inbox").await.unwrap();
    assert_eq!(after_clear, 0);
}
