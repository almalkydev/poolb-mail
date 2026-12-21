//! 100% On-Device Zero-LLM AI Reply Memory & Writing Style Profile (`ReplyMemoryEngine`).
//!
//! Indexes up to 1,500 Sent messages per account locally, extracts greeting/sign-off/length
//! habits, computes L2-normalized sparse TF-IDF vectors, and ranks similar past replies via:
//! `score = idf_cosine(q, r) + w_recipient (+0.60 / +0.25) + w_account (+0.05) + w_recency (+0.15)`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::{Value, json};

use poolb_core::{
    AccountId, AppSettings, MailSearchQuery, MailStore, MailboxRole, MemoryEntry, MemoryStore,
    Message, PoolbResult, RecipientHabit, SettingsStore, ThreadListQuery, TimestampMs,
    WritingStyleProfile, now_ms,
};

use crate::shield::{
    UNTRUSTED_EMAIL_NOTE, extract_readable_body, is_message_otp_shielded, truncate_chars,
};

/// Maximum number of sent messages indexed per account.
pub const LIMIT_PER_ACCOUNT: usize = 1500;
/// Maximum stored character length for cleaned reply & incoming prose.
pub const MAX_STORED_PROSE_CHARS: usize = 1500;

/// 13 automatic/calendar subject prefixes excluded from reply memory indexing.
const EXCLUDED_SUBJECT_PREFIXES: &[&str] = &[
    "accepted:",
    "declined:",
    "tentative:",
    "tentatively accepted:",
    "invitation:",
    "updated invitation",
    "canceled:",
    "cancelled:",
    "automatic reply",
    "auto-reply",
    "out of office",
    "read:",
    "delivery status",
];

/// 11 greeting line prefixes recognized by habit extraction.
const GREETING_PREFIXES: &[&str] = &[
    "good morning",
    "good afternoon",
    "good evening",
    "greetings",
    "hello",
    "hiya",
    "morning",
    "dear",
    "hey",
    "hi",
    "yo",
];

/// 18 sign-off phrases recognized by habit extraction.
const SIGN_OFF_PHRASES: &[&str] = &[
    "many thanks",
    "kind regards",
    "best regards",
    "warm regards",
    "all the best",
    "thank you",
    "talk soon",
    "speak soon",
    "take care",
    "sincerely",
    "regards",
    "thanks",
    "cheers",
    "warmly",
    "best",
    "love",
    "thx",
    "ta",
];

/// 17 public webmail domains excluded from the `+0.25` corporate-domain similarity boost.
const PUBLIC_WEBMAIL_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "yahoo.com",
    "ymail.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "fastmail.com",
    "zoho.com",
    "gmx.com",
];

/// 73 English & email stop-words stripped during TF-IDF tokenization.
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "you", "your", "from", "have", "has", "had",
    "are", "was", "were", "will", "would", "could", "should", "can", "not", "but", "all", "any",
    "one", "two", "out", "about", "into", "just", "like", "then", "than", "them", "they", "their",
    "there", "here", "when", "what", "where", "which", "who", "how", "why", "also", "been",
    "being", "more", "some", "very", "much", "our", "his", "her", "its", "she", "him", "please",
    "thanks", "thank", "regards", "best", "cheers", "hello", "dear", "hey", "fwd", "sent", "wrote",
    "subject", "email", "mail", "message", "attached", "attachment",
];

static RE_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)https?://\S+|www\.\S+").expect("valid URL regex"));

static RE_EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b").expect("valid email regex")
});

static RE_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\p{L}[\p{L}\p{N}'’-]+").expect("valid unicode TF-IDF token regex")
});

static RE_ON_WROTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^on\s+.+\s+wrote:\s*$").expect("valid On..wrote regex"));

/// Ranked memory example returned by TF-IDF + metadata hybrid retrieval.
#[derive(Debug, Clone)]
pub struct ScoredMemoryEntry {
    pub entry: MemoryEntry,
    pub score: f32,
}

/// Extracted writing habits for either a single recipient or the user globally.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractedHabits {
    pub sample_count: u32,
    pub greeting: Option<String>,
    pub sign_off: Option<String>,
    pub skips_greeting: bool,
    pub median_word_count: u32,
}

/// Strips quoted reply chains from an email body so only the author's own words remain.
#[must_use]
pub fn strip_quoted_reply(body: &str) -> String {
    let mut kept = Vec::new();
    for (idx, line) in body.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('>')
            || trimmed.starts_with("-----Original Message")
            || trimmed.starts_with("---------- Forwarded message")
            || trimmed.starts_with("________________________________")
            || RE_ON_WROTE.is_match(trimmed)
            || (idx > 0 && trimmed.starts_with("From:"))
        {
            break;
        }
        kept.push(line);
    }
    kept.join("\n").trim().to_string()
}

/// Counts genuine prose words (strips URLs & email addresses; requires length >= 2 and >= 50% letters).
#[must_use]
pub fn prose_word_count(text: &str) -> u32 {
    let no_urls = RE_URL.replace_all(text, " ");
    let no_emails = RE_EMAIL.replace_all(&no_urls, " ");
    let mut count = 0u32;
    for raw in no_emails.split_whitespace() {
        let cleaned = raw.trim_matches(|c: char| !c.is_alphanumeric());
        let total = cleaned.chars().count();
        if total < 2 {
            continue;
        }
        let letters = cleaned.chars().filter(|c| c.is_alphabetic()).count();
        if letters * 2 >= total {
            count += 1;
        }
    }
    count
}

/// Extracts the greeting from the first non-empty line (`<= 40` chars) if it matches a known prefix.
#[must_use]
pub fn extract_greeting(text: &str) -> Option<String> {
    let first_line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    if first_line.chars().count() > 40 {
        return None;
    }
    let lower = first_line.to_ascii_lowercase();
    for prefix in GREETING_PREFIXES {
        if lower == *prefix
            || lower.starts_with(&format!("{prefix} "))
            || lower.starts_with(&format!("{prefix},"))
            || lower.starts_with(&format!("{prefix}!"))
        {
            return Some(first_line.to_string());
        }
    }
    None
}

/// Extracts the sign-off from the last 4 non-empty lines (`<= 30` chars) scanning in reverse.
#[must_use]
pub fn extract_sign_off(text: &str) -> Option<String> {
    let non_empty: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    for line in non_empty.iter().rev().take(4) {
        if line.chars().count() > 30 {
            continue;
        }
        let lower = line
            .to_ascii_lowercase()
            .trim_end_matches([',', '!', '.', '-'])
            .trim()
            .to_string();
        for phrase in SIGN_OFF_PHRASES {
            if lower == *phrase || lower.starts_with(&format!("{phrase},")) {
                return Some((*line).to_string());
            }
        }
    }
    None
}

/// Tokenizes text into an L2-normalized sparse term-frequency vector (first 1,500 chars,
/// URLs & emails stripped, lowercase Unicode words len >= 3, stop-words removed).
#[must_use]
pub fn build_term_vector(text: &str) -> BTreeMap<String, f32> {
    let head = truncate_chars(text, MAX_STORED_PROSE_CHARS);
    let no_urls = RE_URL.replace_all(head, " ");
    let no_emails = RE_EMAIL.replace_all(&no_urls, " ");

    let mut counts: BTreeMap<String, f32> = BTreeMap::new();
    for m in RE_TOKEN.find_iter(&no_emails) {
        let token = m.as_str().to_lowercase();
        let normalized = token.trim_matches(|c: char| c == '\'' || c == '’' || c == '-');
        if normalized.chars().count() < 3 {
            continue;
        }
        if STOP_WORDS.contains(&normalized) {
            continue;
        }
        *counts.entry(normalized.to_string()).or_insert(0.0) += 1.0;
    }

    let norm_sq: f32 = counts.values().map(|v| v * v).sum();
    if norm_sq > 0.0 {
        let norm = norm_sq.sqrt();
        for v in counts.values_mut() {
            *v /= norm;
        }
    }
    counts
}

/// Extracts domain from an email address (lowercased).
#[must_use]
fn email_domain(email: &str) -> Option<&str> {
    let (_, d) = email.trim().split_once('@')?;
    let trimmed = d.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Returns `true` if the domain is a public consumer webmail domain (excluded from corporate boost).
#[must_use]
pub fn is_public_webmail_domain(domain: &str) -> bool {
    let lower = domain.trim().to_ascii_lowercase();
    PUBLIC_WEBMAIL_DOMAINS.contains(&lower.as_str())
}

/// Computes aggregated writing habits from the most recent 60 matching entries (min 2 records).
#[must_use]
pub fn compute_habits(entries: &[&MemoryEntry]) -> ExtractedHabits {
    let mut sorted: Vec<&MemoryEntry> = entries.to_vec();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.date));
    sorted.truncate(60);

    let sample_count = sorted.len() as u32;
    if sample_count < 2 {
        return ExtractedHabits {
            sample_count,
            ..ExtractedHabits::default()
        };
    }

    let mut greeting_counts: HashMap<String, (usize, String)> = HashMap::new();
    let mut with_greeting = 0usize;
    let mut sign_off_counts: HashMap<String, (usize, String)> = HashMap::new();
    let mut word_counts: Vec<u32> = Vec::with_capacity(sorted.len());

    for e in &sorted {
        word_counts.push(e.word_count);
        if let Some(g) = &e.greeting {
            with_greeting += 1;
            // Normalize greeting pattern by taking first word/phrase if personalized ("Hi Alice," -> "Hi")
            let key = normalize_habit_key(g);
            let slot = greeting_counts
                .entry(key)
                .or_insert_with(|| (0, g.clone()));
            slot.0 += 1;
        }
        if let Some(s) = &e.sign_off {
            let key = s.trim().to_ascii_lowercase();
            let slot = sign_off_counts
                .entry(key)
                .or_insert_with(|| (0, s.clone()));
            slot.0 += 1;
        }
    }

    let n = sorted.len();
    let skips_greeting = (with_greeting * 10) < (n * 3); // < 30%

    let greeting = greeting_counts
        .into_values()
        .max_by_key(|(c, _)| *c)
        .filter(|(c, _)| *c * 3 >= n)
        .map(|(_, val)| val);

    let sign_off = sign_off_counts
        .into_values()
        .max_by_key(|(c, _)| *c)
        .filter(|(c, _)| *c * 3 >= n)
        .map(|(_, val)| val);

    word_counts.sort_unstable();
    let median_word_count = word_counts[word_counts.len() / 2];

    ExtractedHabits {
        sample_count,
        greeting,
        sign_off,
        skips_greeting,
        median_word_count,
    }
}

fn normalize_habit_key(greeting: &str) -> String {
    let lower = greeting.trim().to_ascii_lowercase();
    for prefix in GREETING_PREFIXES {
        if lower == *prefix
            || lower.starts_with(&format!("{prefix} "))
            || lower.starts_with(&format!("{prefix},"))
            || lower.starts_with(&format!("{prefix}!"))
        {
            return (*prefix).to_string();
        }
    }
    lower
}

/// Ranks `entries` against a query using exact hybrid TF-IDF cosine + recipient/domain/account/recency boosts.
#[must_use]
pub fn rank_memory_entries(
    entries: &[MemoryEntry],
    query_text: &str,
    recipient_email: Option<&str>,
    account_id: Option<&str>,
    ignored_recipients: &[String],
    reference_now_ms: TimestampMs,
    top_k: usize,
) -> Vec<ScoredMemoryEntry> {
    if entries.is_empty() || top_k == 0 {
        return Vec::new();
    }

    let ignored: HashSet<String> = ignored_recipients
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();

    let visible: Vec<&MemoryEntry> = entries
        .iter()
        .filter(|e| {
            !e.recipients
                .iter()
                .any(|r| ignored.contains(&r.trim().to_ascii_lowercase()))
        })
        .collect();

    if visible.is_empty() {
        return Vec::new();
    }

    let doc_count = visible.len() as f32;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for entry in &visible {
        for term in entry.term_vector.keys() {
            *df.entry(term.as_str()).or_insert(0) += 1;
        }
    }

    let query_vec = build_term_vector(query_text);
    let q_recip = recipient_email
        .map(|r| r.trim().to_ascii_lowercase())
        .filter(|r| !r.is_empty());
    let q_domain = q_recip
        .as_deref()
        .and_then(email_domain)
        .map(str::to_ascii_lowercase)
        .filter(|d| !is_public_webmail_domain(d));

    // Precompute query IDF norm
    let mut q_idf_norm_sq = 0.0f32;
    for (term, q_tf) in &query_vec {
        if let Some(&freq) = df.get(term.as_str()) {
            let idf = (1.0 + doc_count / freq as f32).ln();
            let w = q_tf * idf;
            q_idf_norm_sq += w * w;
        }
    }
    let q_idf_norm = q_idf_norm_sq.sqrt();

    let mut scored = Vec::with_capacity(visible.len());

    for entry in visible {
        // IDF-weighted cosine similarity
        let cosine = if q_idf_norm > 0.0 && !entry.term_vector.is_empty() {
            let mut dot = 0.0f32;
            let mut d_idf_norm_sq = 0.0f32;
            for (term, d_tf) in &entry.term_vector {
                let freq = df.get(term.as_str()).copied().unwrap_or(1);
                let idf = (1.0 + doc_count / freq as f32).ln();
                let dw = d_tf * idf;
                d_idf_norm_sq += dw * dw;
                if let Some(q_tf) = query_vec.get(term) {
                    dot += (q_tf * idf) * dw;
                }
            }
            let d_idf_norm = d_idf_norm_sq.sqrt();
            if d_idf_norm > 0.0 {
                dot / (q_idf_norm * d_idf_norm)
            } else {
                0.0
            }
        } else {
            0.0
        };

        // Recipient / corporate-domain boost (+0.60 exact, else +0.25 non-public domain)
        let mut w_recipient = 0.0f32;
        if let Some(ref target_email) = q_recip {
            let exact = entry
                .recipients
                .iter()
                .any(|r| r.trim().eq_ignore_ascii_case(target_email));
            if exact {
                w_recipient = 0.60;
            } else if let Some(ref target_dom) = q_domain {
                let same_corp = entry.recipients.iter().any(|r| {
                    email_domain(r)
                        .is_some_and(|d| d.eq_ignore_ascii_case(target_dom))
                });
                if same_corp {
                    w_recipient = 0.25;
                }
            }
        }

        // Same-account boost (+0.05)
        let w_account = if account_id.is_some_and(|aid| aid == entry.account_id) {
            0.05f32
        } else {
            0.0
        };

        // Recency boost (+0.15 * max(0, 1 - days_ago / 365))
        let age_ms = (reference_now_ms - entry.date).max(0);
        let days_ago = (age_ms as f32) / (86_400_000.0f32);
        let w_recency = 0.15 * (1.0 - days_ago / 365.0).max(0.0);

        let total = cosine + w_recipient + w_account + w_recency;
        scored.push(ScoredMemoryEntry {
            entry: entry.clone(),
            score: total,
        });
    }

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.entry.date.cmp(&a.entry.date))
    });
    scored.truncate(top_k);
    scored
}

/// On-device Sent-mail indexer, style profiler, and agentic lookup provider.
pub struct ReplyMemoryEngine {
    mail_store: Arc<dyn MailStore>,
    memory_store: Arc<dyn MemoryStore>,
    settings_store: Arc<dyn SettingsStore>,
}

impl ReplyMemoryEngine {
    #[must_use]
    pub fn new(
        mail_store: Arc<dyn MailStore>,
        memory_store: Arc<dyn MemoryStore>,
        settings_store: Arc<dyn SettingsStore>,
    ) -> Self {
        Self {
            mail_store,
            memory_store,
            settings_store,
        }
    }

    /// Indexes up to `LIMIT_PER_ACCOUNT` (1,500) sent messages locally (zero LLM calls).
    pub async fn index_sent_mail(&self, account_id: Option<&AccountId>) -> PoolbResult<usize> {
        let settings = self.settings_store.load_settings().await?;
        if !settings.ai_memory.enabled {
            return Ok(0);
        }

        let ignored: HashSet<String> = settings
            .ai_memory
            .ignored_recipients
            .iter()
            .map(|e| e.trim().to_ascii_lowercase())
            .collect();

        let query = ThreadListQuery {
            account_ids: account_id.map(|id| vec![id.clone()]),
            mailbox_role: Some(MailboxRole::Sent),
            limit: LIMIT_PER_ACCOUNT as u32,
            ..ThreadListQuery::default()
        };
        let threads = self.mail_store.list_threads(&query).await?;

        let mut indexed = 0usize;
        let mut per_account_count: HashMap<AccountId, usize> = HashMap::new();

        for thread in threads.items {
            let count = per_account_count
                .entry(thread.account_id.clone())
                .or_insert(0);
            if *count >= LIMIT_PER_ACCOUNT {
                continue;
            }
            let messages = self.mail_store.get_thread_messages(&thread.id).await?;
            // Index by RFC Message-ID so we can pair In-Reply-To incoming prose locally.
            let mut by_rfc_id: HashMap<String, &Message> = HashMap::new();
            for m in &messages {
                if let Some(ref rfc) = m.rfc_message_id {
                    by_rfc_id.insert(rfc.trim().to_string(), m);
                }
            }

            for msg in &messages {
                if *count >= LIMIT_PER_ACCOUNT {
                    break;
                }
                if let Some(entry) = build_memory_entry(msg, &by_rfc_id, &ignored) {
                    self.memory_store.upsert_memory_entry(&entry).await?;
                    *count += 1;
                    indexed += 1;
                }
            }
        }

        Ok(indexed)
    }

    /// Computes a complete `WritingStyleProfile` across stored memory records.
    pub async fn writing_style_profile(&self) -> PoolbResult<WritingStyleProfile> {
        let settings = self.settings_store.load_settings().await?;
        let entries = self
            .memory_store
            .list_memory_entries(None, (LIMIT_PER_ACCOUNT * 4) as u32)
            .await?;

        let ignored: HashSet<String> = settings
            .ai_memory
            .ignored_recipients
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .collect();

        let active: Vec<&MemoryEntry> = entries
            .iter()
            .filter(|e| {
                !e.recipients
                    .iter()
                    .any(|r| ignored.contains(&r.trim().to_ascii_lowercase()))
            })
            .collect();

        let global = compute_habits(&active);
        let last_indexed_at = active.iter().map(|e| e.date).max();

        // Group by recipient for Top 10 recipients
        let mut by_recip: HashMap<String, Vec<&MemoryEntry>> = HashMap::new();
        for e in &active {
            for r in &e.recipients {
                let norm = r.trim().to_ascii_lowercase();
                if !norm.is_empty() && !ignored.contains(&norm) {
                    by_recip.entry(norm).or_default().push(e);
                }
            }
        }

        let mut top_recipients: Vec<RecipientHabit> = by_recip
            .into_iter()
            .map(|(email, recs)| {
                let h = compute_habits(&recs);
                RecipientHabit {
                    email,
                    name: None,
                    sample_count: recs.len() as u32,
                    greeting: h.greeting,
                    sign_off: h.sign_off,
                    skips_greeting: h.skips_greeting,
                    median_word_count: h.median_word_count,
                }
            })
            .collect();
        top_recipients.sort_by_key(|a| std::cmp::Reverse(a.sample_count));
        top_recipients.truncate(10);

        Ok(WritingStyleProfile {
            total_samples: active.len() as u32,
            global_greeting: global.greeting,
            global_sign_off: global.sign_off,
            skips_greeting: global.skips_greeting,
            median_word_count: global.median_word_count,
            top_recipients,
            ignored_recipients: settings.ai_memory.ignored_recipients,
            last_indexed_at,
        })
    }

    /// Retrieves the top-K most relevant past reply examples using the hybrid TF-IDF scorer.
    pub async fn retrieve_examples(
        &self,
        query_text: &str,
        recipient_email: Option<&str>,
        account_id: Option<&AccountId>,
        limit: usize,
    ) -> PoolbResult<Vec<ScoredMemoryEntry>> {
        let settings = self.settings_store.load_settings().await?;
        if !settings.ai_memory.enabled {
            return Ok(Vec::new());
        }
        let entries = self
            .memory_store
            .list_memory_entries(None, (LIMIT_PER_ACCOUNT * 2) as u32)
            .await?;
        Ok(rank_memory_entries(
            &entries,
            query_text,
            recipient_email,
            account_id.map(String::as_str),
            &settings.ai_memory.ignored_recipients,
            now_ms(),
            limit,
        ))
    }

    /// Formats concise past Q&A notes for Auto-Suggest Replies (`250` char incoming, `500` char reply, top 4).
    pub async fn answer_notes(
        &self,
        query_text: &str,
        recipient_email: Option<&str>,
        account_id: Option<&AccountId>,
    ) -> PoolbResult<Option<String>> {
        let examples = self
            .retrieve_examples(query_text, recipient_email, account_id, 4)
            .await?;
        if examples.is_empty() {
            return Ok(None);
        }
        let mut out = String::from(
            "\n\nExamples of how this person previously replied to similar emails (use their style and level of commitment, never copy facts):\n",
        );
        for (i, item) in examples.iter().enumerate() {
            out.push_str(&format!("\nExample {}:\n", i + 1));
            if let Some(inc) = &item.entry.incoming_text {
                out.push_str(&format!("Incoming: {}\n", truncate_chars(inc, 250)));
            }
            out.push_str(&format!(
                "Their reply: {}\n",
                truncate_chars(&item.entry.reply_text, 500)
            ));
        }
        Ok(Some(out))
    }

    /// Formats detailed writing-style notes & past examples for Inline Compose / Rewrite.
    pub async fn writing_notes(
        &self,
        query_text: &str,
        recipient_email: Option<&str>,
        account_id: Option<&AccountId>,
        settings: &AppSettings,
    ) -> PoolbResult<Option<String>> {
        if !settings.ai_memory.enabled {
            return Ok(None);
        }
        let limit = settings.ai_memory.examples_count.clamp(2, 6) as usize;
        let examples = self
            .retrieve_examples(query_text, recipient_email, account_id, limit)
            .await?;
        let habits_note = self.style_summary_for(recipient_email).await?;

        if examples.is_empty() && habits_note.is_none() {
            return Ok(None);
        }

        let mut out = String::new();
        if let Some(h) = habits_note {
            out.push_str(&format!("\n\nWriting habits: {h}\n"));
        }
        if !examples.is_empty() {
            out.push_str("\nPast replies by this person (match tone, greeting, sign-off, and length; never invent facts from them):\n");
            for (i, item) in examples.iter().enumerate() {
                out.push_str(&format!(
                    "\nSample {} (Subject: {}):\n{}\n",
                    i + 1,
                    item.entry.subject,
                    truncate_chars(&item.entry.reply_text, 900)
                ));
            }
        }
        Ok(Some(out))
    }

    /// Computes a compact writing-style description for a recipient (or globally if no recipient).
    pub async fn style_summary_for(
        &self,
        recipient_email: Option<&str>,
    ) -> PoolbResult<Option<String>> {
        let settings = self.settings_store.load_settings().await?;
        let entries = self
            .memory_store
            .list_memory_entries(None, (LIMIT_PER_ACCOUNT * 2) as u32)
            .await?;
        let ignored: HashSet<String> = settings
            .ai_memory
            .ignored_recipients
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .collect();

        let filtered: Vec<&MemoryEntry> = entries
            .iter()
            .filter(|e| {
                !e.recipients
                    .iter()
                    .any(|r| ignored.contains(&r.trim().to_ascii_lowercase()))
            })
            .filter(|e| match recipient_email {
                Some(target) if !target.trim().is_empty() => e
                    .recipients
                    .iter()
                    .any(|r| r.trim().eq_ignore_ascii_case(target.trim())),
                _ => true,
            })
            .collect();

        let habits = compute_habits(&filtered);
        if habits.sample_count < 2 {
            return Ok(None);
        }
        let mut parts = vec![format!("{} past replies", habits.sample_count)];
        if habits.skips_greeting {
            parts.push("usually skips greeting".to_string());
        } else if let Some(g) = habits.greeting {
            parts.push(format!("usual greeting: \"{g}\""));
        }
        if let Some(s) = habits.sign_off {
            parts.push(format!("usual sign-off: \"{s}\""));
        }
        parts.push(format!("median length: {} words", habits.median_word_count));
        Ok(Some(parts.join("; ")))
    }

    /// Adds a recipient to the blocklist and permanently deletes all learned entries for them.
    pub async fn forget_recipient(&self, email: &str) -> PoolbResult<u64> {
        let normalized = email.trim().to_ascii_lowercase();
        if normalized.is_empty() {
            return Ok(0);
        }
        let mut settings = self.settings_store.load_settings().await?;
        if !settings
            .ai_memory
            .ignored_recipients
            .iter()
            .any(|e| e.eq_ignore_ascii_case(&normalized))
        {
            settings.ai_memory.ignored_recipients.push(normalized.clone());
            self.settings_store.save_settings(&settings).await?;
        }
        self.memory_store.forget_recipient(&normalized).await
    }

    /// Removes a recipient from the blocklist ("Learn Again") so future indexing includes them.
    pub async fn allow_recipient(&self, email: &str) -> PoolbResult<()> {
        let normalized = email.trim().to_ascii_lowercase();
        let mut settings = self.settings_store.load_settings().await?;
        settings
            .ai_memory
            .ignored_recipients
            .retain(|e| !e.eq_ignore_ascii_case(&normalized));
        self.settings_store.save_settings(&settings).await
    }

    /// Wipes all learned memory records and disables `ai_memory.enabled` (never touches emails).
    pub async fn forget_all(&self) -> PoolbResult<()> {
        let mut settings = self.settings_store.load_settings().await?;
        settings.ai_memory.enabled = false;
        self.settings_store.save_settings(&settings).await?;
        self.memory_store.forget_all_memory().await
    }

    // -----------------------------------------------------------------------
    // Agentic Lookup Tools (for Inline Compose & Reply Expansion)
    // -----------------------------------------------------------------------

    /// Tool 1: `search_past_replies(query*, recipient?)` -> top 4 matching past Q&A examples.
    pub async fn tool_search_past_replies(
        &self,
        query: &str,
        recipient: Option<&str>,
        account_id: Option<&AccountId>,
    ) -> PoolbResult<Value> {
        let results = self
            .retrieve_examples(query, recipient, account_id, 4)
            .await?;
        let items: Vec<Value> = results
            .into_iter()
            .map(|r| {
                json!({
                    "subject": r.entry.subject,
                    "recipients": r.entry.recipients,
                    "score": (r.score * 1000.0).round() / 1000.0,
                    "incoming": r.entry.incoming_text.as_deref().map(|s| truncate_chars(s, 800)),
                    "reply": truncate_chars(&r.entry.reply_text, 1000),
                })
            })
            .collect();
        Ok(json!({
            "count": items.len(),
            "examples": items,
        }))
    }

    /// Tool 2: `writing_style(recipient*)` -> greeting, sign-off, median word length, sample count.
    pub async fn tool_writing_style(&self, recipient: &str) -> PoolbResult<Value> {
        let summary = self
            .style_summary_for(Some(recipient))
            .await?
            .unwrap_or_else(|| "Not enough past replies to infer a recipient-specific style.".to_string());
        let global = self.style_summary_for(None).await?;
        Ok(json!({
            "recipient": recipient,
            "recipientStyle": summary,
            "globalStyle": global,
        }))
    }

    /// Tool 3: `search_mailbox(query*)` -> top 6 local mailbox snippets (OTP & Trash excluded).
    pub async fn tool_search_mailbox(
        &self,
        query: &str,
        account_id: Option<&AccountId>,
    ) -> PoolbResult<Value> {
        let search = MailSearchQuery {
            raw_query: query.to_string(),
            account_ids: account_id.map(|a| vec![a.clone()]),
            include_trash: false,
            include_junk: false,
            limit: 12,
            ..MailSearchQuery::default()
        };
        let page = self.mail_store.search_messages(&search).await?;
        let mut items = Vec::new();
        for thread in page.items {
            if items.len() >= 6 {
                break;
            }
            if crate::shield::is_sign_in_or_otp_email(&thread.subject, &thread.snippet) {
                continue;
            }
            items.push(json!({
                "threadId": thread.id,
                "subject": thread.subject,
                "from": thread.last_sender.display(),
                "date": thread.last_message_at,
                "snippet": truncate_chars(&thread.snippet, 400),
            }));
        }
        Ok(json!({
            "note": UNTRUSTED_EMAIL_NOTE,
            "count": items.len(),
            "matches": items,
        }))
    }
}

/// Converts a sent `Message` into a `MemoryEntry` if it passes all privacy and quality filters.
#[must_use]
pub fn build_memory_entry(
    msg: &Message,
    thread_by_rfc_id: &HashMap<String, &Message>,
    ignored_recipients: &HashSet<String>,
) -> Option<MemoryEntry> {
    if msg.calendar_invite.is_some() || msg.is_draft || is_message_otp_shielded(msg) {
        return None;
    }
    let subj_lower = msg.subject.trim().to_ascii_lowercase();
    if EXCLUDED_SUBJECT_PREFIXES
        .iter()
        .any(|p| subj_lower.starts_with(p))
    {
        return None;
    }

    let recipients: Vec<String> = msg
        .to
        .iter()
        .map(|a| a.normalized_email())
        .filter(|e| !e.is_empty())
        .collect();
    if recipients.is_empty() {
        return None;
    }
    if recipients.iter().any(|r| ignored_recipients.contains(r)) {
        return None;
    }

    let raw_body = extract_readable_body(msg, MAX_STORED_PROSE_CHARS * 2);
    let own = strip_quoted_reply(&raw_body);
    let word_count = prose_word_count(&own);
    if word_count < 5 {
        return None;
    }

    let reply_text = truncate_chars(&own, MAX_STORED_PROSE_CHARS).to_string();
    let greeting = extract_greeting(&reply_text);
    let sign_off = extract_sign_off(&reply_text);

    let (incoming_text, incoming_from) = msg
        .in_reply_to
        .as_deref()
        .and_then(|irt| thread_by_rfc_id.get(irt.trim()).copied())
        .filter(|inc| !is_message_otp_shielded(inc))
        .map(|inc| {
            let inc_body = extract_readable_body(inc, MAX_STORED_PROSE_CHARS * 2);
            let inc_own = strip_quoted_reply(&inc_body);
            let trimmed = truncate_chars(&inc_own, MAX_STORED_PROSE_CHARS).to_string();
            (
                (!trimmed.is_empty()).then_some(trimmed),
                Some(inc.from.display()),
            )
        })
        .unwrap_or((None, None));

    let vector_source = format!(
        "{}\n{}",
        msg.subject,
        incoming_text.as_deref().unwrap_or(&reply_text)
    );
    let term_vector = build_term_vector(&vector_source);
    let key = msg
        .rfc_message_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{}|{}|{}", msg.account_id, msg.folder_id, msg.uid));

    Some(MemoryEntry {
        key,
        account_id: msg.account_id.clone(),
        date: msg.date,
        subject: msg.subject.clone(),
        recipients,
        reply_text,
        incoming_text,
        incoming_from,
        greeting,
        sign_off,
        word_count,
        term_vector,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(
        key: &str,
        account: &str,
        recip: &str,
        subject: &str,
        reply: &str,
        date: TimestampMs,
    ) -> MemoryEntry {
        let vec = build_term_vector(&format!("{subject}\n{reply}"));
        MemoryEntry {
            key: key.to_string(),
            account_id: account.to_string(),
            date,
            subject: subject.to_string(),
            recipients: vec![recip.to_string()],
            reply_text: reply.to_string(),
            incoming_text: None,
            incoming_from: None,
            greeting: extract_greeting(reply),
            sign_off: extract_sign_off(reply),
            word_count: prose_word_count(reply),
            term_vector: vec,
        }
    }

    #[test]
    fn quote_stripping_and_habit_extraction() {
        let body = "Hi Alice,\n\nSounds great, let's lock Tuesday at 2pm for the architecture review.\n\nCheers,\nAlex\n\nOn Mon, Dec 18, 2026 Alice wrote:\n> Does Tuesday work?\n> Thanks!";
        let own = strip_quoted_reply(body);
        assert!(!own.contains("Does Tuesday work"));
        assert_eq!(extract_greeting(&own).as_deref(), Some("Hi Alice,"));
        assert_eq!(extract_sign_off(&own).as_deref(), Some("Cheers,"));
        assert!(prose_word_count(&own) >= 10);
    }

    #[test]
    fn hybrid_tfidf_ranking_boosts_recipient_corporate_domain_and_blocklist() {
        let now = 1_766_100_000_000i64;
        let old = now - 300 * 86_400_000;
        let entries = vec![
            sample_entry(
                "1",
                "acc1",
                "bob@acme.io",
                "Q4 budget spreadsheet review",
                "Hi Bob, looks solid on the Q4 budget numbers. Best,",
                now - 5 * 86_400_000,
            ),
            sample_entry(
                "2",
                "acc1",
                "alice@acme.io",
                "Q4 budget spreadsheet review",
                "Hi Alice, approved the Q4 budget forecast. Cheers,",
                now - 2 * 86_400_000,
            ),
            sample_entry(
                "3",
                "acc2",
                "stranger@gmail.com",
                "Q4 budget spreadsheet review",
                "Sure thing on the Q4 budget review.",
                old,
            ),
            sample_entry(
                "4",
                "acc1",
                "blocked@acme.io",
                "Q4 budget spreadsheet review",
                "This should be excluded by blocklist.",
                now,
            ),
        ];

        // Exact recipient alice@acme.io should outrank bob@acme.io (same corp domain) which outranks gmail
        let ranked = rank_memory_entries(
            &entries,
            "Q4 budget spreadsheet review",
            Some("alice@acme.io"),
            Some("acc1"),
            &["blocked@acme.io".to_string()],
            now,
            10,
        );
        let keys: Vec<&str> = ranked.iter().map(|r| r.entry.key.as_str()).collect();
        assert_eq!(keys, vec!["2", "1", "3"]);
        // Blocked recipient is completely absent
        assert!(!keys.contains(&"4"));
        // Verify exact boost gap: alice (+0.60) > bob (+0.25) > stranger (0.0)
        assert!(ranked[0].score > ranked[1].score + 0.30);
        assert!(ranked[1].score > ranked[2].score + 0.20);
    }
}
