//! `SettingsStore`, `RulesStore`, `MemoryStore`, and `AuditStore` implementations on `PoolbDb`.

use std::collections::HashMap;

use async_trait::async_trait;
use poolb_core::{
    AccountId, AiChatMessage, AiChatScope, AiChatSession, AiProviderKind, AppSettings, AuditStore,
    ChatSessionId, EmailTemplate, MailRule, McpAuditDecision, McpAuditEntry, McpAuditSource,
    MemoryEntry, MemoryStore, PoolbError, PoolbResult, RecipientHabit, RuleId, RuleUndoEntry,
    RulesStore, SavedSignature, SettingsStore, SignatureId, TemplateId, WritingStyleProfile,
    now_ms,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::PoolbDb;
use crate::codec::{
    db_to_enum, db_to_enum_strict, enum_to_db, from_json, map_sql_err, to_json,
};

/// Maximum number of `rule_undo_log` rows retained per specification.
pub const MAX_RULE_UNDO_LOG_ENTRIES: usize = 200;

const APP_SETTINGS_KV_KEY: &str = "app_settings";
const REMOTE_IMAGES_DEFAULT_MIGRATED_KEY: &str = "migrated_remote_images_default_v1";

// ============================================================================
// SettingsStore
// ============================================================================

#[async_trait]
impl SettingsStore for PoolbDb {
    async fn load_settings(&self) -> PoolbResult<AppSettings> {
        let raw = self.get_kv(APP_SETTINGS_KV_KEY).await?;
        let mut settings = match raw {
            Some(json) => from_json::<AppSettings>(&json)?,
            None => AppSettings::default(),
        };
        // One-time upgrade for existing v0.1.0 databases that persisted `alwaysLoadRemoteImages: false`
        // before remote images became enabled by default. Once migrated, explicit user toggles to false
        // are preserved permanently.
        if self.get_kv(REMOTE_IMAGES_DEFAULT_MIGRATED_KEY).await?.is_none() {
            if !settings.security.always_load_remote_images {
                settings.security.always_load_remote_images = true;
                let _ = self.save_settings(&settings).await;
            }
            let _ = self.set_kv(REMOTE_IMAGES_DEFAULT_MIGRATED_KEY, "1").await;
        }
        Ok(settings)
    }

    async fn save_settings(&self, settings: &AppSettings) -> PoolbResult<()> {
        let json = to_json(settings)?;
        self.set_kv(APP_SETTINGS_KV_KEY, &json).await
    }

    async fn get_kv(&self, key: &str) -> PoolbResult<Option<String>> {
        let key = key.to_string();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT value FROM settings_kv WHERE key = ?1")
                    .map_err(map_sql_err)?;
                stmt.query_row(params![key], |row| row.get(0))
                    .optional()
                    .map_err(map_sql_err)
            })
            .await
    }

    async fn set_kv(&self, key: &str, value: &str) -> PoolbResult<()> {
        let key = key.to_string();
        let value = value.to_string();
        self.engine
            .write_interactive(move |conn| {
                conn.execute(
                    "INSERT INTO settings_kv (key, value, updated_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(key) DO UPDATE SET
                        value = excluded.value,
                        updated_at = excluded.updated_at",
                    params![key, value, now_ms()],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_kv(&self, key: &str) -> PoolbResult<()> {
        let key = key.to_string();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM settings_kv WHERE key = ?1", params![key])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}

// ============================================================================
// RulesStore
// ============================================================================

#[async_trait]
impl RulesStore for PoolbDb {
    async fn list_rules(&self) -> PoolbResult<Vec<MailRule>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT payload_json FROM rules ORDER BY sort_order ASC, created_at ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(from_json::<MailRule>(&item.map_err(map_sql_err)?)?);
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_rule(&self, rule: &MailRule) -> PoolbResult<()> {
        let r = rule.clone();
        self.engine
            .write_interactive(move |conn| {
                let payload_json = to_json(&r)?;
                conn.execute(
                    "INSERT INTO rules (
                        id, name, enabled, sort_order, match_all, stops_other_rules,
                        created_at, updated_at, payload_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(id) DO UPDATE SET
                        name = excluded.name,
                        enabled = excluded.enabled,
                        sort_order = excluded.sort_order,
                        match_all = excluded.match_all,
                        stops_other_rules = excluded.stops_other_rules,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![
                        r.id,
                        r.name,
                        i64::from(r.enabled),
                        r.sort_order,
                        i64::from(r.match_all),
                        i64::from(r.stops_other_rules),
                        r.created_at,
                        r.updated_at,
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_rule(&self, id: &RuleId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM rules WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_rule_undo_entries(&self, limit: u32) -> PoolbResult<Vec<RuleUndoEntry>> {
        let limit = if limit == 0 {
            MAX_RULE_UNDO_LOG_ENTRIES as u32
        } else {
            limit.min(MAX_RULE_UNDO_LOG_ENTRIES as u32)
        };
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT payload_json FROM rule_undo_log
                         ORDER BY created_at DESC, rowid DESC
                         LIMIT ?1",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(params![i64::from(limit)], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(from_json::<RuleUndoEntry>(&item.map_err(map_sql_err)?)?);
                }
                Ok(out)
            })
            .await
    }

    async fn append_rule_undo_entry(&self, entry: &RuleUndoEntry) -> PoolbResult<()> {
        let e = entry.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let payload_json = to_json(&e)?;
                tx.execute(
                    "INSERT INTO rule_undo_log (id, created_at, account_id, undone, payload_json)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(id) DO UPDATE SET
                        created_at = excluded.created_at,
                        account_id = excluded.account_id,
                        undone = excluded.undone,
                        payload_json = excluded.payload_json",
                    params![e.id, e.created_at, e.account_id, i64::from(e.undone), payload_json],
                )
                .map_err(map_sql_err)?;

                // Enforce strict 200-entry retention cap.
                tx.execute(
                    "DELETE FROM rule_undo_log
                     WHERE id NOT IN (
                         SELECT id FROM rule_undo_log
                         ORDER BY created_at DESC, rowid DESC
                         LIMIT ?1
                     )",
                    params![MAX_RULE_UNDO_LOG_ENTRIES as i64],
                )
                .map_err(map_sql_err)?;

                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn mark_rule_undone(&self, id: &str) -> PoolbResult<()> {
        let id = id.to_string();
        self.engine
            .write_interactive(move |conn| {
                let Some(raw) = conn
                    .query_row(
                        "SELECT payload_json FROM rule_undo_log WHERE id = ?1",
                        params![id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(map_sql_err)?
                else {
                    return Err(PoolbError::NotFound(format!("rule undo entry {id}")));
                };
                let mut entry: RuleUndoEntry = from_json(&raw)?;
                entry.undone = true;
                let updated_json = to_json(&entry)?;
                conn.execute(
                    "UPDATE rule_undo_log SET undone = 1, payload_json = ?2 WHERE id = ?1",
                    params![id, updated_json],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_signatures(
        &self,
        account_id: Option<&AccountId>,
    ) -> PoolbResult<Vec<SavedSignature>> {
        let account_id = account_id.cloned();
        self.engine
            .read(move |conn| {
                let mut out = Vec::new();
                if let Some(acc_id) = account_id {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT payload_json FROM signatures
                             WHERE account_id = ?1
                             ORDER BY name COLLATE NOCASE ASC",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map(params![acc_id], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        out.push(from_json::<SavedSignature>(&item.map_err(map_sql_err)?)?);
                    }
                } else {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT payload_json FROM signatures
                             ORDER BY name COLLATE NOCASE ASC",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map([], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        out.push(from_json::<SavedSignature>(&item.map_err(map_sql_err)?)?);
                    }
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_signature(&self, signature: &SavedSignature) -> PoolbResult<()> {
        let sig = signature.clone();
        self.engine
            .write_interactive(move |conn| {
                let payload_json = to_json(&sig)?;
                conn.execute(
                    "INSERT INTO signatures (id, account_id, name, updated_at, payload_json)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(id) DO UPDATE SET
                        account_id = excluded.account_id,
                        name = excluded.name,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![sig.id, sig.account_id, sig.name, sig.updated_at, payload_json],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_signature(&self, id: &SignatureId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM signatures WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_templates(&self) -> PoolbResult<Vec<EmailTemplate>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT payload_json FROM templates
                         ORDER BY sort_order ASC, updated_at DESC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(from_json::<EmailTemplate>(&item.map_err(map_sql_err)?)?);
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_template(&self, template: &EmailTemplate) -> PoolbResult<()> {
        let tpl = template.clone();
        self.engine
            .write_interactive(move |conn| {
                let payload_json = to_json(&tpl)?;
                conn.execute(
                    "INSERT INTO templates (id, name, sort_order, last_used_at, updated_at, payload_json)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(id) DO UPDATE SET
                        name = excluded.name,
                        sort_order = excluded.sort_order,
                        last_used_at = excluded.last_used_at,
                        updated_at = excluded.updated_at,
                        payload_json = excluded.payload_json",
                    params![
                        tpl.id,
                        tpl.name,
                        tpl.sort_order,
                        tpl.last_used_at,
                        tpl.updated_at,
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_template(&self, id: &TemplateId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM templates WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}

// ============================================================================
// MemoryStore
// ============================================================================

fn load_session_messages(conn: &Connection, session_id: &str) -> PoolbResult<Vec<AiChatMessage>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT payload_json FROM ai_messages
             WHERE session_id = ?1
             ORDER BY seq_order ASC, created_at ASC",
        )
        .map_err(map_sql_err)?;
    let rows = stmt
        .query_map(params![session_id], |row| row.get::<_, String>(0))
        .map_err(map_sql_err)?;
    let mut out = Vec::new();
    for item in rows {
        out.push(from_json::<AiChatMessage>(&item.map_err(map_sql_err)?)?);
    }
    Ok(out)
}

fn most_common_string(counts: &HashMap<String, u32>) -> Option<String> {
    counts
        .iter()
        .max_by(|(k1, v1), (k2, v2)| v1.cmp(v2).then_with(|| k2.cmp(k1)))
        .map(|(k, _)| k.clone())
}

fn median_u32(values: &mut [u32]) -> u32 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2
    }
}

#[async_trait]
impl MemoryStore for PoolbDb {
    async fn list_memory_entries(
        &self,
        account_id: Option<&AccountId>,
        limit: u32,
    ) -> PoolbResult<Vec<MemoryEntry>> {
        let account_id = account_id.cloned();
        let limit = if limit == 0 { 500 } else { limit.min(10_000) };
        self.engine
            .read(move |conn| {
                let mut out = Vec::new();
                if let Some(acc_id) = account_id {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT payload_json FROM ai_memory
                             WHERE account_id = ?1
                             ORDER BY date DESC
                             LIMIT ?2",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map(params![acc_id, i64::from(limit)], |row| {
                            row.get::<_, String>(0)
                        })
                        .map_err(map_sql_err)?;
                    for item in rows {
                        out.push(from_json::<MemoryEntry>(&item.map_err(map_sql_err)?)?);
                    }
                } else {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT payload_json FROM ai_memory
                             ORDER BY date DESC
                             LIMIT ?1",
                        )
                        .map_err(map_sql_err)?;
                    let rows = stmt
                        .query_map(params![i64::from(limit)], |row| row.get::<_, String>(0))
                        .map_err(map_sql_err)?;
                    for item in rows {
                        out.push(from_json::<MemoryEntry>(&item.map_err(map_sql_err)?)?);
                    }
                }
                Ok(out)
            })
            .await
    }

    async fn upsert_memory_entry(&self, entry: &MemoryEntry) -> PoolbResult<()> {
        let e = entry.clone();
        self.engine
            .write_bulk(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let recipients_json = to_json(&e.recipients)?;
                let payload_json = to_json(&e)?;
                tx.execute(
                    "INSERT INTO ai_memory (
                        key, account_id, date, subject, recipients_json,
                        greeting, sign_off, word_count, payload_json
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(key) DO UPDATE SET
                        account_id = excluded.account_id,
                        date = excluded.date,
                        subject = excluded.subject,
                        recipients_json = excluded.recipients_json,
                        greeting = excluded.greeting,
                        sign_off = excluded.sign_off,
                        word_count = excluded.word_count,
                        payload_json = excluded.payload_json",
                    params![
                        e.key,
                        e.account_id,
                        e.date,
                        e.subject,
                        recipients_json,
                        e.greeting,
                        e.sign_off,
                        i64::from(e.word_count),
                        payload_json,
                    ],
                )
                .map_err(map_sql_err)?;

                tx.execute(
                    "DELETE FROM ai_memory_recipients WHERE memory_key = ?1",
                    params![e.key],
                )
                .map_err(map_sql_err)?;
                {
                    let mut rstmt = tx
                        .prepare_cached(
                            "INSERT OR IGNORE INTO ai_memory_recipients (memory_key, recipient_email)
                             VALUES (?1, ?2)",
                        )
                        .map_err(map_sql_err)?;
                    for recip in &e.recipients {
                        let lower = recip.trim().to_ascii_lowercase();
                        if !lower.is_empty() {
                            rstmt.execute(params![e.key, lower]).map_err(map_sql_err)?;
                        }
                    }
                    if let Some(ref incoming) = e.incoming_from {
                        let lower = incoming.trim().to_ascii_lowercase();
                        if !lower.is_empty() {
                            rstmt.execute(params![e.key, lower]).map_err(map_sql_err)?;
                        }
                    }
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn forget_recipient(&self, email: &str) -> PoolbResult<u64> {
        let lower = email.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return Ok(0);
        }
        self.engine
            .write_interactive(move |conn| {
                let deleted = conn
                    .execute(
                        "DELETE FROM ai_memory
                         WHERE key IN (
                             SELECT memory_key FROM ai_memory_recipients WHERE recipient_email = ?1
                         )",
                        params![lower],
                    )
                    .map_err(map_sql_err)?;
                Ok(deleted as u64)
            })
            .await
    }

    async fn forget_account(&self, account_id: &AccountId) -> PoolbResult<u64> {
        let account_id = account_id.clone();
        self.engine
            .write_interactive(move |conn| {
                let deleted = conn
                    .execute(
                        "DELETE FROM ai_memory WHERE account_id = ?1",
                        params![account_id],
                    )
                    .map_err(map_sql_err)?;
                Ok(deleted as u64)
            })
            .await
    }

    async fn forget_all_memory(&self) -> PoolbResult<()> {
        self.engine
            .write_interactive(|conn| {
                conn.execute("DELETE FROM ai_memory", [])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn writing_style_profile(&self) -> PoolbResult<WritingStyleProfile> {
        let ignored_recipients = self.load_settings().await?.ai_memory.ignored_recipients;

        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT payload_json FROM ai_memory ORDER BY date DESC")
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(map_sql_err)?;

                let mut total_samples: u32 = 0;
                let mut missing_greeting_count: u32 = 0;
                let mut global_greetings: HashMap<String, u32> = HashMap::new();
                let mut global_sign_offs: HashMap<String, u32> = HashMap::new();
                let mut word_counts: Vec<u32> = Vec::new();
                let mut last_indexed_at: Option<i64> = None;

                struct RecipAcc {
                    samples: u32,
                    missing_greeting: u32,
                    greetings: HashMap<String, u32>,
                    sign_offs: HashMap<String, u32>,
                    words: Vec<u32>,
                }
                let mut by_recipient: HashMap<String, RecipAcc> = HashMap::new();

                for item in rows {
                    let entry: MemoryEntry = from_json(&item.map_err(map_sql_err)?)?;
                    total_samples = total_samples.saturating_add(1);
                    last_indexed_at = Some(
                        last_indexed_at.map_or(entry.date, |cur| cur.max(entry.date)),
                    );
                    word_counts.push(entry.word_count);

                    if let Some(ref g) = entry.greeting
                        && !g.trim().is_empty()
                    {
                        *global_greetings.entry(g.trim().to_string()).or_insert(0) += 1;
                    } else {
                        missing_greeting_count = missing_greeting_count.saturating_add(1);
                    }

                    if let Some(ref s) = entry.sign_off
                        && !s.trim().is_empty()
                    {
                        *global_sign_offs.entry(s.trim().to_string()).or_insert(0) += 1;
                    }

                    for recip in &entry.recipients {
                        let email = recip.trim().to_ascii_lowercase();
                        if email.is_empty() {
                            continue;
                        }
                        let acc = by_recipient.entry(email).or_insert_with(|| RecipAcc {
                            samples: 0,
                            missing_greeting: 0,
                            greetings: HashMap::new(),
                            sign_offs: HashMap::new(),
                            words: Vec::new(),
                        });
                        acc.samples += 1;
                        acc.words.push(entry.word_count);
                        if let Some(ref g) = entry.greeting
                            && !g.trim().is_empty()
                        {
                            *acc.greetings.entry(g.trim().to_string()).or_insert(0) += 1;
                        } else {
                            acc.missing_greeting += 1;
                        }
                        if let Some(ref s) = entry.sign_off
                            && !s.trim().is_empty()
                        {
                            *acc.sign_offs.entry(s.trim().to_string()).or_insert(0) += 1;
                        }
                    }
                }

                let mut top_recipients: Vec<RecipientHabit> = by_recipient
                    .into_iter()
                    .map(|(email, mut acc)| RecipientHabit {
                        email,
                        name: None,
                        sample_count: acc.samples,
                        greeting: most_common_string(&acc.greetings),
                        sign_off: most_common_string(&acc.sign_offs),
                        skips_greeting: acc.samples > 0 && acc.missing_greeting * 2 > acc.samples,
                        median_word_count: median_u32(&mut acc.words),
                    })
                    .collect();
                top_recipients.sort_by(|a, b| {
                    b.sample_count
                        .cmp(&a.sample_count)
                        .then_with(|| a.email.cmp(&b.email))
                });
                top_recipients.truncate(10);

                Ok(WritingStyleProfile {
                    total_samples,
                    global_greeting: most_common_string(&global_greetings),
                    global_sign_off: most_common_string(&global_sign_offs),
                    skips_greeting: total_samples > 0 && missing_greeting_count * 2 > total_samples,
                    median_word_count: median_u32(&mut word_counts),
                    top_recipients,
                    ignored_recipients,
                    last_indexed_at,
                })
            })
            .await
    }

    async fn list_chat_sessions(&self, limit: u32) -> PoolbResult<Vec<AiChatSession>> {
        let limit = if limit == 0 { 100 } else { limit.min(1000) };
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, title, scope_json, provider, model,
                                total_input_tokens, total_output_tokens, created_at, updated_at
                         FROM ai_sessions
                         ORDER BY updated_at DESC
                         LIMIT ?1",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map(params![i64::from(limit)], |row| {
                        let scope_json: String = row.get(2)?;
                        let provider_str: String = row.get(3)?;
                        Ok(AiChatSession {
                            id: row.get(0)?,
                            title: row.get(1)?,
                            scope: serde_json::from_str::<AiChatScope>(&scope_json)
                                .unwrap_or_default(),
                            provider: db_to_enum::<AiProviderKind>(&provider_str),
                            model: row.get(4)?,
                            messages: Vec::new(),
                            total_input_tokens: row.get::<_, i64>(5)?.max(0) as u32,
                            total_output_tokens: row.get::<_, i64>(6)?.max(0) as u32,
                            created_at: row.get(7)?,
                            updated_at: row.get(8)?,
                        })
                    })
                    .map_err(map_sql_err)?;

                let mut sessions = Vec::new();
                for item in rows {
                    sessions.push(item.map_err(map_sql_err)?);
                }
                for sess in &mut sessions {
                    sess.messages = load_session_messages(conn, &sess.id)?;
                }
                Ok(sessions)
            })
            .await
    }

    async fn get_chat_session(&self, id: &ChatSessionId) -> PoolbResult<Option<AiChatSession>> {
        let id = id.clone();
        self.engine
            .read(move |conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, title, scope_json, provider, model,
                                total_input_tokens, total_output_tokens, created_at, updated_at
                         FROM ai_sessions
                         WHERE id = ?1",
                    )
                    .map_err(map_sql_err)?;
                let mut sess = stmt
                    .query_row(params![id], |row| {
                        let scope_json: String = row.get(2)?;
                        let provider_str: String = row.get(3)?;
                        Ok(AiChatSession {
                            id: row.get(0)?,
                            title: row.get(1)?,
                            scope: serde_json::from_str::<AiChatScope>(&scope_json)
                                .unwrap_or_default(),
                            provider: db_to_enum::<AiProviderKind>(&provider_str),
                            model: row.get(4)?,
                            messages: Vec::new(),
                            total_input_tokens: row.get::<_, i64>(5)?.max(0) as u32,
                            total_output_tokens: row.get::<_, i64>(6)?.max(0) as u32,
                            created_at: row.get(7)?,
                            updated_at: row.get(8)?,
                        })
                    })
                    .optional()
                    .map_err(map_sql_err)?;
                if let Some(ref mut s) = sess {
                    s.messages = load_session_messages(conn, &s.id)?;
                }
                Ok(sess)
            })
            .await
    }

    async fn upsert_chat_session(&self, session: &AiChatSession) -> PoolbResult<()> {
        let s = session.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let scope_json = to_json(&s.scope)?;
                let provider = enum_to_db(&s.provider)?;

                tx.execute(
                    "INSERT INTO ai_sessions (
                        id, title, scope_json, provider, model,
                        total_input_tokens, total_output_tokens, created_at, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                     ON CONFLICT(id) DO UPDATE SET
                        title = excluded.title,
                        scope_json = excluded.scope_json,
                        provider = excluded.provider,
                        model = excluded.model,
                        total_input_tokens = excluded.total_input_tokens,
                        total_output_tokens = excluded.total_output_tokens,
                        created_at = excluded.created_at,
                        updated_at = excluded.updated_at",
                    params![
                        s.id,
                        s.title,
                        scope_json,
                        provider,
                        s.model,
                        i64::from(s.total_input_tokens),
                        i64::from(s.total_output_tokens),
                        s.created_at,
                        s.updated_at,
                    ],
                )
                .map_err(map_sql_err)?;

                tx.execute(
                    "DELETE FROM ai_messages WHERE session_id = ?1",
                    params![s.id],
                )
                .map_err(map_sql_err)?;
                {
                    let mut mstmt = tx
                        .prepare_cached(
                            "INSERT INTO ai_messages (
                                id, session_id, seq_order, role, content, created_at, payload_json
                             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        )
                        .map_err(map_sql_err)?;
                    for (idx, msg) in s.messages.iter().enumerate() {
                        let role = enum_to_db(&msg.role)?;
                        let payload = to_json(msg)?;
                        mstmt
                            .execute(params![
                                msg.id,
                                s.id,
                                idx as i64,
                                role,
                                msg.content,
                                msg.created_at,
                                payload,
                            ])
                            .map_err(map_sql_err)?;
                    }
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_chat_session(&self, id: &ChatSessionId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM ai_sessions WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}

// ============================================================================
// AuditStore
// ============================================================================

#[async_trait]
impl AuditStore for PoolbDb {
    async fn append_audit_entry(&self, entry: &McpAuditEntry) -> PoolbResult<()> {
        let e = entry.clone();
        self.engine
            .write_interactive(move |conn| {
                let source = enum_to_db(&e.source)?;
                let decision = enum_to_db(&e.decision)?;
                conn.execute(
                    "INSERT INTO mcp_audit_log (
                        id, timestamp, source, client_name, tool_name,
                        args_summary, decision, duration_ms
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(id) DO UPDATE SET
                        timestamp = excluded.timestamp,
                        source = excluded.source,
                        client_name = excluded.client_name,
                        tool_name = excluded.tool_name,
                        args_summary = excluded.args_summary,
                        decision = excluded.decision,
                        duration_ms = excluded.duration_ms",
                    params![
                        e.id,
                        e.timestamp,
                        source,
                        e.client_name,
                        e.tool_name,
                        e.args_summary,
                        decision,
                        e.duration_ms as i64,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_audit_entries(
        &self,
        source: Option<McpAuditSource>,
        limit: u32,
    ) -> PoolbResult<Vec<McpAuditEntry>> {
        let limit = if limit == 0 { 200 } else { limit.min(5000) };
        let source_str = source.as_ref().map(enum_to_db).transpose()?;

        self.engine
            .read(move |conn| {
                let mut out = Vec::new();
                let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(String, i64, String, String, String, String, String, i64)> {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                    ))
                };

                let raw_rows: Vec<_> = if let Some(ref src) = source_str {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT id, timestamp, source, client_name, tool_name,
                                    args_summary, decision, duration_ms
                             FROM mcp_audit_log
                             WHERE source = ?1
                             ORDER BY timestamp DESC, rowid DESC
                             LIMIT ?2",
                        )
                        .map_err(map_sql_err)?;
                    stmt.query_map(params![src, i64::from(limit)], map_row)
                        .map_err(map_sql_err)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(map_sql_err)?
                } else {
                    let mut stmt = conn
                        .prepare_cached(
                            "SELECT id, timestamp, source, client_name, tool_name,
                                    args_summary, decision, duration_ms
                             FROM mcp_audit_log
                             ORDER BY timestamp DESC, rowid DESC
                             LIMIT ?1",
                        )
                        .map_err(map_sql_err)?;
                    stmt.query_map(params![i64::from(limit)], map_row)
                        .map_err(map_sql_err)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(map_sql_err)?
                };

                for (id, timestamp, src, client_name, tool_name, args_summary, dec, duration_ms) in
                    raw_rows
                {
                    out.push(McpAuditEntry {
                        id,
                        timestamp,
                        source: db_to_enum_strict::<McpAuditSource>(&src)?,
                        client_name,
                        tool_name,
                        args_summary,
                        decision: db_to_enum_strict::<McpAuditDecision>(&dec)?,
                        duration_ms: duration_ms.max(0) as u64,
                    });
                }
                Ok(out)
            })
            .await
    }

    async fn clear_audit_entries(&self) -> PoolbResult<()> {
        self.engine
            .write_interactive(|conn| {
                conn.execute("DELETE FROM mcp_audit_log", [])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}
