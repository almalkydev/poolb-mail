//! Structured search query parser and parameterized SQL + FTS5 BM25 query builder.
//!
//! Parses Gmail/Bloop-style operators (`from:`, `to:`, `subject:`, `has:attachment`,
//! `is:unread`, `is:starred`, `label:`, `category:`, `in:`, `before:`, `after:`,
//! and `"quoted phrases"`) into strictly parameterized SQLite `WHERE` clauses paired
//! with `bm25(messages_fts, 10.0, 5.0, 4.0, 2.0, 1.0, 3.0)` ranking.
//!
//! Security guarantee: zero user input is ever interpolated into SQL text; every
//! predicate value and FTS5 `MATCH` expression is passed via bound `rusqlite::types::Value`
//! parameters, and FTS5 tokens are strictly quoted to prevent FTS5 syntax errors.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use poolb_core::{MailCategory, MailSearchQuery, MailboxRole, TimestampMs, now_ms};
use rusqlite::types::Value;

/// Parsed representation of a raw structured search string.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedSearchQuery {
    pub from: Vec<String>,
    pub to: Vec<String>,
    pub subject: Vec<String>,
    pub labels: Vec<String>,
    pub categories: Vec<MailCategory>,
    pub in_folders: Vec<FolderFilter>,
    pub has_attachment: Option<bool>,
    pub is_unread: Option<bool>,
    pub is_starred: Option<bool>,
    pub is_pinned: Option<bool>,
    pub is_muted: Option<bool>,
    pub is_draft: Option<bool>,
    pub before_ts: Option<TimestampMs>,
    pub after_ts: Option<TimestampMs>,
    pub phrases: Vec<String>,
    pub terms: Vec<String>,
}

/// Folder scope filter parsed from `in:<target>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderFilter {
    Role(MailboxRole),
    Anywhere,
    NameOrPath(String),
}

/// Compiled parameterized SQL query ready for execution against a reader connection.
#[derive(Debug, Clone)]
pub struct BuiltSearchSql {
    pub sql: String,
    pub params: Vec<Value>,
    pub uses_fts: bool,
    pub fts_match: Option<String>,
    pub limit: u32,
    pub offset: u64,
}

/// Parses a structured query string into typed operators, quoted phrases, and free-text terms.
#[must_use]
pub fn parse_search_query(raw: &str) -> ParsedSearchQuery {
    let mut parsed = ParsedSearchQuery::default();
    let tokens = tokenize_query(raw);

    for token in tokens {
        match token {
            RawToken::Quoted(phrase) => {
                let trimmed = phrase.trim();
                if !trimmed.is_empty() {
                    parsed.phrases.push(trimmed.to_string());
                }
            }
            RawToken::Word(word) => {
                let (negated, body) = match word.strip_prefix('-') {
                    Some(rest) if rest.contains(':') => (true, rest),
                    _ => (false, word.as_str()),
                };

                if let Some((op, val)) = body.split_once(':') {
                    let op_lower = op.to_ascii_lowercase();
                    let val_trimmed = val.trim();
                    if !val_trimmed.is_empty() && apply_operator(&mut parsed, &op_lower, val_trimmed, negated) {
                        continue;
                    }
                }

                let trimmed = word.trim();
                if !trimmed.is_empty() {
                    parsed.terms.push(trimmed.to_string());
                }
            }
        }
    }

    parsed
}

enum RawToken {
    Word(String),
    Quoted(String),
}

/// Tokenizes raw search input while keeping `op:"quoted value"` together as a single operator token
/// and standalone `"quoted phrases"` as `RawToken::Quoted`.
fn tokenize_query(input: &str) -> Vec<RawToken> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }

        if ch == '"' {
            chars.next(); // consume opening quote
            let mut buf = String::new();
            while let Some(c) = chars.next() {
                if c == '"' {
                    break;
                }
                if c == '\\'
                    && let Some(&next) = chars.peek()
                    && (next == '"' || next == '\\')
                {
                    buf.push(next);
                    chars.next();
                    continue;
                }
                buf.push(c);
            }
            out.push(RawToken::Quoted(buf));
            continue;
        }

        // Read word; if it contains `:"`, consume through the closing quote as operator value.
        let mut buf = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            if c == '"' && buf.ends_with(':') {
                chars.next(); // consume opening quote after ':'
                while let Some(qc) = chars.next() {
                    if qc == '"' {
                        break;
                    }
                    if qc == '\\'
                        && let Some(&next) = chars.peek()
                        && (next == '"' || next == '\\')
                    {
                        buf.push(next);
                        chars.next();
                        continue;
                    }
                    buf.push(qc);
                }
                break;
            }
            buf.push(c);
            chars.next();
        }
        if !buf.is_empty() {
            out.push(RawToken::Word(buf));
        }
    }

    out
}

fn apply_operator(
    parsed: &mut ParsedSearchQuery,
    op: &str,
    val: &str,
    negated: bool,
) -> bool {
    match op {
        "from" => {
            parsed.from.push(val.to_string());
            true
        }
        "to" | "cc" | "recipient" => {
            parsed.to.push(val.to_string());
            true
        }
        "subject" => {
            parsed.subject.push(val.to_string());
            true
        }
        "has" => match val.to_ascii_lowercase().as_str() {
            "attachment" | "attachments" => {
                parsed.has_attachment = Some(!negated);
                true
            }
            _ => false,
        },
        "is" => match val.to_ascii_lowercase().as_str() {
            "unread" => {
                parsed.is_unread = Some(!negated);
                true
            }
            "read" => {
                parsed.is_unread = Some(negated);
                true
            }
            "starred" | "flagged" => {
                parsed.is_starred = Some(!negated);
                true
            }
            "pinned" => {
                parsed.is_pinned = Some(!negated);
                true
            }
            "muted" => {
                parsed.is_muted = Some(!negated);
                true
            }
            "draft" | "drafts" => {
                parsed.is_draft = Some(!negated);
                true
            }
            _ => false,
        },
        "label" => {
            parsed.labels.push(val.to_string());
            true
        }
        "category" => {
            if let Some(cat) = parse_category(val) {
                parsed.categories.push(cat);
                true
            } else {
                false
            }
        }
        "in" => {
            parsed.in_folders.push(parse_folder_filter(val));
            true
        }
        "before" => {
            if let Some(ts) = parse_date_operator(val, false) {
                parsed.before_ts = Some(ts);
                true
            } else {
                false
            }
        }
        "after" => {
            if let Some(ts) = parse_date_operator(val, true) {
                parsed.after_ts = Some(ts);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

fn parse_category(val: &str) -> Option<MailCategory> {
    match val.to_ascii_lowercase().as_str() {
        "primary" => Some(MailCategory::Primary),
        "updates" | "update" => Some(MailCategory::Updates),
        "promotions" | "promotion" | "promo" => Some(MailCategory::Promotions),
        "social" => Some(MailCategory::Social),
        "newsletters" | "newsletter" => Some(MailCategory::Newsletters),
        "receipts" | "receipt" => Some(MailCategory::Receipts),
        "security" => Some(MailCategory::Security),
        "waiting_for_reply" | "waiting" | "followup" => Some(MailCategory::WaitingForReply),
        _ => None,
    }
}

fn parse_folder_filter(val: &str) -> FolderFilter {
    match val.to_ascii_lowercase().as_str() {
        "inbox" => FolderFilter::Role(MailboxRole::Inbox),
        "important" => FolderFilter::Role(MailboxRole::Important),
        "flagged" | "starred" => FolderFilter::Role(MailboxRole::Flagged),
        "waiting" | "waiting_for_reply" => FolderFilter::Role(MailboxRole::WaitingForReply),
        "snoozed" => FolderFilter::Role(MailboxRole::Snoozed),
        "scheduled" => FolderFilter::Role(MailboxRole::Scheduled),
        "draft" | "drafts" => FolderFilter::Role(MailboxRole::Drafts),
        "sent" => FolderFilter::Role(MailboxRole::Sent),
        "archive" => FolderFilter::Role(MailboxRole::Archive),
        "junk" | "spam" => FolderFilter::Role(MailboxRole::Junk),
        "trash" | "deleted" | "bin" => FolderFilter::Role(MailboxRole::Trash),
        "all" | "anywhere" => FolderFilter::Anywhere,
        _ => FolderFilter::NameOrPath(val.to_string()),
    }
}

/// Parses `YYYY-MM-DD`, `YYYY/MM/DD`, RFC 3339, unix timestamps, or relative spans (`7d`, `2w`, `3m`, `1y`).
pub fn parse_date_operator(val: &str, is_after: bool) -> Option<TimestampMs> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return None;
    }

    // RFC 3339 timestamp
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp_millis());
    }

    // ISO date YYYY-MM-DD or YYYY/MM/DD
    let normalized_date = trimmed.replace('/', "-");
    if let Ok(date) = NaiveDate::parse_from_str(&normalized_date, "%Y-%m-%d") {
        let dt = Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0)?);
        let _ = is_after;
        return Some(dt.timestamp_millis());
    }

    // Relative duration shorthand (e.g. `7d`, `2w`, `3m`, `1y`)
    if trimmed.len() >= 2 {
        let (num_part, unit) = trimmed.split_at(trimmed.len() - 1);
        if let Ok(count) = num_part.parse::<i64>()
            && count >= 0
        {
            let delta = match unit.to_ascii_lowercase().as_str() {
                "d" => Some(Duration::days(count)),
                "w" => Some(Duration::weeks(count)),
                "m" => Some(Duration::days(count.saturating_mul(30))),
                "y" => Some(Duration::days(count.saturating_mul(365))),
                _ => None,
            };
            if let Some(d) = delta {
                return Some(now_ms().saturating_sub(d.num_milliseconds()));
            }
        }
    }

    // Raw unix timestamp (seconds if < 10^11, else milliseconds)
    if let Ok(num) = trimmed.parse::<i64>() {
        if num.abs() < 100_000_000_000 {
            return Some(num.saturating_mul(1000));
        }
        return Some(num);
    }

    None
}

/// Escapes `%`, `_`, and `\` for SQLite `LIKE ... ESCAPE '\'`.
#[must_use]
pub fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

/// Safely formats a single FTS5 literal phrase or prefix token.
/// Returns `None` if the input contains zero alphanumeric characters (so FTS5 never errors).
fn fts_safe_literal(text: &str, prefix: bool) -> Option<String> {
    if !text.chars().any(char::is_alphanumeric) {
        return None;
    }
    let escaped = text.replace('"', "\"\"");
    if prefix && text.chars().filter(|c| c.is_alphanumeric()).count() >= 2 {
        Some(format!("\"{escaped}\"*"))
    } else {
        Some(format!("\"{escaped}\""))
    }
}

fn category_to_db(cat: MailCategory) -> &'static str {
    match cat {
        MailCategory::Primary => "primary",
        MailCategory::Updates => "updates",
        MailCategory::Promotions => "promotions",
        MailCategory::Social => "social",
        MailCategory::Newsletters => "newsletters",
        MailCategory::Receipts => "receipts",
        MailCategory::Security => "security",
        MailCategory::WaitingForReply => "waiting_for_reply",
    }
}

fn role_to_db(role: MailboxRole) -> &'static str {
    match role {
        MailboxRole::Inbox => "inbox",
        MailboxRole::Important => "important",
        MailboxRole::Flagged => "flagged",
        MailboxRole::WaitingForReply => "waiting_for_reply",
        MailboxRole::Snoozed => "snoozed",
        MailboxRole::Scheduled => "scheduled",
        MailboxRole::Drafts => "drafts",
        MailboxRole::Sent => "sent",
        MailboxRole::Archive => "archive",
        MailboxRole::All => "all",
        MailboxRole::Junk => "junk",
        MailboxRole::Trash => "trash",
        MailboxRole::Other => "other",
    }
}

/// Builds a strictly parameterized SQL query returning matching `threads` rows ranked by
/// `bm25(messages_fts, 10.0, 5.0, 4.0, 2.0, 1.0, 3.0)` (when FTS5 terms are present) and
/// recency (`t.last_message_at DESC`).
#[must_use]
pub fn build_search_sql(query: &MailSearchQuery) -> BuiltSearchSql {
    let parsed = parse_search_query(&query.raw_query);

    let limit = if query.limit == 0 {
        50
    } else {
        query.limit.min(500)
    };
    let offset = query
        .cursor
        .as_deref()
        .and_then(|c| c.strip_prefix("s:"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    // Combine FTS5 clauses (phrases, bare terms, and subject filters with alphanumeric content).
    let mut fts_parts: Vec<String> = Vec::new();
    for phrase in &parsed.phrases {
        if let Some(lit) = fts_safe_literal(phrase, false) {
            fts_parts.push(lit);
        }
    }
    for term in &parsed.terms {
        if let Some(lit) = fts_safe_literal(term, true) {
            fts_parts.push(lit);
        }
    }

    // Collect merged subject filters.
    let mut subject_filters = parsed.subject.clone();
    if let Some(s) = &query.subject
        && !s.trim().is_empty()
    {
        subject_filters.push(s.trim().to_string());
    }
    for subj in &subject_filters {
        if let Some(lit) = fts_safe_literal(subj, !subj.contains(' ')) {
            fts_parts.push(format!("subject : {lit}"));
        }
    }

    let fts_match = if fts_parts.is_empty() {
        None
    } else {
        Some(fts_parts.join(" "))
    };
    let uses_fts = fts_match.is_some();

    let mut params: Vec<Value> = Vec::new();
    let mut push_param = |val: Value| -> String {
        params.push(val);
        format!("?{}", params.len())
    };

    let mut where_clauses: Vec<String> = Vec::new();

    if let Some(ref fts_expr) = fts_match {
        let p = push_param(Value::Text(fts_expr.clone()));
        where_clauses.push(format!("messages_fts MATCH {p}"));
    }

    // Account scoping
    if let Some(ref account_ids) = query.account_ids {
        if account_ids.is_empty() {
            where_clauses.push("1 = 0".to_string());
        } else {
            let placeholders: Vec<String> = account_ids
                .iter()
                .map(|id| push_param(Value::Text(id.clone())))
                .collect();
            where_clauses.push(format!("m.account_id IN ({})", placeholders.join(", ")));
        }
    }

    // Folder `in:` filters + default Trash/Junk exclusion
    let mut explicit_trash = query.include_trash;
    let mut explicit_junk = query.include_junk;
    let mut explicit_anywhere = false;

    for folder_filter in &parsed.in_folders {
        match folder_filter {
            FolderFilter::Anywhere => {
                explicit_anywhere = true;
                explicit_trash = true;
                explicit_junk = true;
            }
            FolderFilter::Role(MailboxRole::Trash) => {
                explicit_trash = true;
                let p = push_param(Value::Text("trash".to_string()));
                where_clauses.push(format!("f.role = {p}"));
            }
            FolderFilter::Role(MailboxRole::Junk) => {
                explicit_junk = true;
                let p = push_param(Value::Text("junk".to_string()));
                where_clauses.push(format!("f.role = {p}"));
            }
            FolderFilter::Role(MailboxRole::Flagged) => {
                where_clauses.push("m.is_starred = 1".to_string());
            }
            FolderFilter::Role(role) => {
                let p = push_param(Value::Text(role_to_db(*role).to_string()));
                where_clauses.push(format!("f.role = {p}"));
            }
            FolderFilter::NameOrPath(name) => {
                let lower = name.to_ascii_lowercase();
                let p1 = push_param(Value::Text(lower.clone()));
                let p2 = push_param(Value::Text(lower));
                where_clauses.push(format!("(LOWER(f.name) = {p1} OR LOWER(f.path) = {p2})"));
            }
        }
    }

    if !explicit_anywhere {
        if !explicit_trash {
            where_clauses.push("f.role != 'trash'".to_string());
        }
        if !explicit_junk {
            where_clauses.push("f.role != 'junk'".to_string());
        }
    }

    // From filters
    let mut from_filters = parsed.from.clone();
    if let Some(ref f) = query.from
        && !f.trim().is_empty()
    {
        from_filters.push(f.trim().to_string());
    }
    for fval in from_filters {
        let pattern = format!("%{}%", escape_like(&fval.to_ascii_lowercase()));
        let p1 = push_param(Value::Text(pattern.clone()));
        let p2 = push_param(Value::Text(pattern));
        where_clauses.push(format!(
            "(LOWER(m.sender_email) LIKE {p1} ESCAPE '\\' OR LOWER(m.sender_name) LIKE {p2} ESCAPE '\\')"
        ));
    }

    // To / recipient filters
    let mut to_filters = parsed.to.clone();
    if let Some(ref t) = query.to
        && !t.trim().is_empty()
    {
        to_filters.push(t.trim().to_string());
    }
    for tval in to_filters {
        let pattern = format!("%{}%", escape_like(&tval.to_ascii_lowercase()));
        let p = push_param(Value::Text(pattern));
        where_clauses.push(format!("LOWER(m.recipients) LIKE {p} ESCAPE '\\'"));
    }

    // Exact substring verification for subject filters
    for sval in subject_filters {
        let pattern = format!("%{}%", escape_like(&sval.to_ascii_lowercase()));
        let p = push_param(Value::Text(pattern));
        where_clauses.push(format!("LOWER(m.subject) LIKE {p} ESCAPE '\\'"));
    }

    // Boolean flags (merging struct fields + parsed operators)
    let unread = if query.unread_only {
        Some(true)
    } else {
        parsed.is_unread
    };
    if let Some(is_unread) = unread {
        where_clauses.push(if is_unread {
            "m.is_read = 0".to_string()
        } else {
            "m.is_read = 1".to_string()
        });
    }

    let starred = if query.starred_only {
        Some(true)
    } else {
        parsed.is_starred
    };
    if let Some(is_starred) = starred {
        where_clauses.push(if is_starred {
            "m.is_starred = 1".to_string()
        } else {
            "m.is_starred = 0".to_string()
        });
    }

    let with_att = if query.with_attachments {
        Some(true)
    } else {
        parsed.has_attachment
    };
    if let Some(has_att) = with_att {
        where_clauses.push(if has_att {
            "m.has_attachments = 1".to_string()
        } else {
            "m.has_attachments = 0".to_string()
        });
    }

    if let Some(is_muted) = parsed.is_muted {
        where_clauses.push(if is_muted {
            "m.is_muted = 1".to_string()
        } else {
            "m.is_muted = 0".to_string()
        });
    }

    if let Some(is_draft) = parsed.is_draft {
        where_clauses.push(if is_draft {
            "m.is_draft = 1".to_string()
        } else {
            "m.is_draft = 0".to_string()
        });
    }

    if let Some(is_pinned) = parsed.is_pinned {
        where_clauses.push(if is_pinned {
            "EXISTS (SELECT 1 FROM threads tp WHERE tp.id = m.thread_id AND tp.is_pinned = 1)"
                .to_string()
        } else {
            "EXISTS (SELECT 1 FROM threads tp WHERE tp.id = m.thread_id AND tp.is_pinned = 0)"
                .to_string()
        });
    }

    // Category filters
    let mut categories = parsed.categories.clone();
    if let Some(cat) = query.category
        && !categories.contains(&cat)
    {
        categories.push(cat);
    }
    if !categories.is_empty() {
        let placeholders: Vec<String> = categories
            .iter()
            .map(|c| push_param(Value::Text(category_to_db(*c).to_string())))
            .collect();
        where_clauses.push(format!("m.category IN ({})", placeholders.join(", ")));
    }

    // Label filters (match exact key, case-insensitive label display name, OR built-in category)
    let mut labels = parsed.labels.clone();
    if let Some(ref lk) = query.label_key
        && !lk.trim().is_empty()
    {
        labels.push(lk.trim().to_string());
    }
    for lbl in labels {
        let lower = lbl.to_ascii_lowercase();
        let p_key = push_param(Value::Text(lower.clone()));
        let p_name = push_param(Value::Text(lower.clone()));
        let builtin_cat = match lower.as_str() {
            "cat:updates" | "updates" => Some("updates"),
            "cat:receipts" | "receipts" => Some("receipts"),
            "cat:promotions" | "promotions" => Some("promotions"),
            "cat:security" | "security" => Some("security"),
            "cat:social" | "social" => Some("social"),
            "cat:newsletters" | "newsletters" => Some("newsletters"),
            "followup" | "waiting_for_reply" | "waiting for reply" => Some("waiting_for_reply"),
            _ => None,
        };
        if let Some(cat) = builtin_cat {
            where_clauses.push(format!(
                "(EXISTS (SELECT 1 FROM message_labels ml LEFT JOIN labels l ON l.key = ml.label_key \
                  WHERE ml.message_id = m.id AND (LOWER(ml.label_key) = {p_key} OR LOWER(COALESCE(l.name, '')) = {p_name})) \
                  OR m.category = '{cat}')"
            ));
        } else {
            where_clauses.push(format!(
                "EXISTS (SELECT 1 FROM message_labels ml LEFT JOIN labels l ON l.key = ml.label_key \
                 WHERE ml.message_id = m.id AND (LOWER(ml.label_key) = {p_key} OR LOWER(COALESCE(l.name, '')) = {p_name}))"
            ));
        }
    }

    // Date bounds (strictest intersection of struct fields + operators)
    let after_ts = match (query.after_ts, parsed.after_ts) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    if let Some(ts) = after_ts {
        let p = push_param(Value::Integer(ts));
        where_clauses.push(format!("m.date >= {p}"));
    }

    let before_ts = match (query.before_ts, parsed.before_ts) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    if let Some(ts) = before_ts {
        let p = push_param(Value::Integer(ts));
        where_clauses.push(format!("m.date < {p}"));
    }

    let where_sql = if where_clauses.is_empty() {
        "1 = 1".to_string()
    } else {
        where_clauses.join(" AND ")
    };

    let p_limit = push_param(Value::Integer(i64::from(limit) + 1));
    let p_offset = push_param(Value::Integer(offset as i64));

    let sql = if uses_fts {
        format!(
            "WITH hits AS MATERIALIZED (
                SELECT m.thread_id,
                       bm25(messages_fts, 10.0, 5.0, 4.0, 2.0, 1.0, 3.0) AS score
                FROM messages_fts
                JOIN messages m ON m.rowid = messages_fts.rowid
                JOIN folders f ON f.id = m.folder_id
                WHERE {where_sql}
            ),
            matched AS (
                SELECT thread_id, MIN(score) AS rank_score
                FROM hits
                GROUP BY thread_id
            )
            SELECT t.id, t.account_id, t.folder_id, t.thread_key, t.subject, t.snippet,
                   t.participants_json, t.last_sender_json, t.message_count, t.unread_count,
                   t.is_read, t.is_starred, t.is_pinned, t.is_muted, t.is_answered, t.is_draft,
                   t.has_attachments, t.has_calendar_invite, t.category, t.triage_group,
                   t.ai_summary, t.label_keys_json, t.snooze_until, t.follow_up_at,
                   t.first_message_at, t.last_message_at
            FROM matched
            JOIN threads t ON t.id = matched.thread_id
            ORDER BY matched.rank_score ASC, t.last_message_at DESC, t.id DESC
            LIMIT {p_limit} OFFSET {p_offset}"
        )
    } else {
        format!(
            "WITH matched AS (
                SELECT DISTINCT m.thread_id
                FROM messages m
                JOIN folders f ON f.id = m.folder_id
                WHERE {where_sql}
            )
            SELECT t.id, t.account_id, t.folder_id, t.thread_key, t.subject, t.snippet,
                   t.participants_json, t.last_sender_json, t.message_count, t.unread_count,
                   t.is_read, t.is_starred, t.is_pinned, t.is_muted, t.is_answered, t.is_draft,
                   t.has_attachments, t.has_calendar_invite, t.category, t.triage_group,
                   t.ai_summary, t.label_keys_json, t.snooze_until, t.follow_up_at,
                   t.first_message_at, t.last_message_at
            FROM matched
            JOIN threads t ON t.id = matched.thread_id
            ORDER BY t.is_pinned DESC, t.last_message_at DESC, t.id DESC
            LIMIT {p_limit} OFFSET {p_offset}"
        )
    };

    BuiltSearchSql {
        sql,
        params,
        uses_fts,
        fts_match,
        limit,
        offset,
    }
}
