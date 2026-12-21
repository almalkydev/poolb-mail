//! Hybrid 2-Tier Email Classifier (`EmailClassifier`) + Natural-Language `RuleWriter`:
//! - Tier 1: Zero-latency local deterministic rules (Primary + 6 categories + Waiting for Reply -> 4 InboxTabs).
//! - Tier 2: Batched LLM Smart Triage (batches of 15–25) across 19 default (up to 24 editable) `TriageGroup`s
//!   with mass-mail guard & deterministic Tier-1 fallback.
//! - AI Rule condition judge (`RuleField::Ai`) + Natural-language `RuleWriter` generating structured `MailRule` JSON.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use poolb_core::ipc::RuleAuthorRequest;
use poolb_core::{
    AccountStore, AppEvent, AppSettings, EmailClassifierKind, EventBus, InboxTab, InboxTabKind,
    MailCategory, MailRule, MailStore, Message, MessageId, PoolbError, PoolbResult,
    RuleLoopProtection, SettingsStore, TriageGroup, new_id, now_ms,
};

use crate::providers::{LlmMessage, LlmRequest, LlmRouter, ResolvedProvider, ToolChoice};
use crate::shield::{is_message_otp_shielded, truncate_chars};

// ---------------------------------------------------------------------------
// Tier 1: Instant Local Deterministic Rules (`spec-ai.md` Section 5.1)
// ---------------------------------------------------------------------------

static RE_SECURITY_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:(?:verification|login|sign[- ]?in|security|one[- ]time|confirmation)\s+code|security\s+alert|new\s+(?:sign[- ]?in|login)|(?:reset|change)\s+your\s+password|password\s+reset|two[- ]factor|\b2fa\b|verify\s+your\s+(?:email|account|identity)|confirm\s+(?:your\s+)?(?:business\s+)?(?:account\s+)?login|suspicious|app\s+password|secure\s+link)",
    )
    .expect("valid SecurityWords regex")
});

static RE_RECEIPT_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\breceipt\b|\binvoice\b|order\s+(?:confirmation|confirmed|#)|your\s+order|payment\s+(?:received|confirmation|successful|failed)|amount\s+paid|you\s+paid|\bpurchase\b|subscription\s+(?:renewed|renewal|confirmation)|\brefund\b|billing\s+statement|statement\s+is\s+(?:ready|available))",
    )
    .expect("valid ReceiptWords regex")
});

static RE_NEWSLETTER_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\bnewsletter\b|weekly\s+digest|\bdigest\b|issue\s+#?\d+|this\s+week\s+in|\broundup\b)")
        .expect("valid NewsletterWords regex")
});

static RE_PROMO_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\d+\s?%\s*off|\bsale\b|\bdeals?\b|\boffer\b|\bdiscount\b|save\s+(?:up\s+to|\d)|free\s+trial|limited[- ]time|\bexclusive\b|\bintroducing\b|\blaunch(?:ed|ing)?\b|\bwebinar\b|\binvitation\b|you'?re\s+invited|new\s+arrivals|last\s+chance|black\s+friday|cyber\s+monday|\bcoupon\b|\bpromo\b|\$\d+\s+off|early\s+access|don'?t\s+miss|\bspecial\b|upgrade\s+(?:now|today))",
    )
    .expect("valid PromoWords regex")
});

static RE_NUMBERED_TRIAGE_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\W*(\d+)\W+(.+?)\W*$").expect("valid triage line regex"));

const RECEIPT_LOCAL_PARTS: &[&str] = &[
    "receipt",
    "receipts",
    "billing",
    "invoice",
    "invoices",
    "payments",
    "payment",
    "orders",
    "order",
    "accounts-payable",
];

const SOCIAL_DOMAINS: &[&str] = &[
    "linkedin.com",
    "facebookmail.com",
    "facebook.com",
    "twitter.com",
    "x.com",
    "instagram.com",
    "reddit.com",
    "redditmail.com",
    "pinterest.com",
    "tiktok.com",
    "discord.com",
    "threads.net",
    "quora.com",
    "meetup.com",
    "nextdoor.com",
    "snapchat.com",
    "youtube.com",
];

const NEWSLETTER_PLATFORMS: &[&str] = &[
    "substack.com",
    "beehiiv.com",
    "buttondown.email",
    "convertkit.com",
    "ghost.io",
    "mailchimpapp.com",
    "revue.email",
];

const PROMO_LOCAL_PARTS: &[&str] = &[
    "news",
    "newsletter",
    "marketing",
    "promo",
    "promotions",
    "offers",
    "deals",
    "hello",
    "team",
    "info",
    "events",
];

const AUTOMATED_LOCAL_PREFIXES: &[&str] = &[
    "noreply",
    "no-reply",
    "donotreply",
    "do-not-reply",
    "notifications",
    "notification",
    "notify",
    "updates",
    "alerts",
    "alert",
    "mailer",
    "automated",
    "system",
    "support",
    "bounce",
    "postmaster",
];

fn domain_matches_list(domain: &str, list: &[&str]) -> bool {
    let lower = domain.trim().to_ascii_lowercase();
    list.iter()
        .any(|d| lower == *d || lower.ends_with(&format!(".{d}")))
}

fn local_matches_automated(local: &str, prefixes: &[&str]) -> bool {
    let lower = local.trim().to_ascii_lowercase();
    prefixes.iter().any(|p| {
        lower == *p
            || lower.starts_with(&format!("{p}+"))
            || lower.starts_with(&format!("{p}-"))
            || lower.ends_with(&format!("-{p}"))
    })
}

/// Returns `true` if headers indicate a bulk mailing list or automated distribution.
#[must_use]
pub fn is_bulk_message(msg: &Message) -> Option<bool> {
    if msg.list_id.is_some() || msg.list_unsubscribe.is_some() {
        return Some(true);
    }
    if let Some(prec) = &msg.precedence {
        let lower = prec.to_ascii_lowercase();
        if matches!(lower.as_str(), "bulk" | "list" | "junk" | "auto_reply") {
            return Some(true);
        }
    }
    if msg
        .headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("auto-submitted") && !v.eq_ignore_ascii_case("no"))
    {
        return Some(true);
    }
    None
}

/// Returns `true` if the sender local-part is a known automated/system sender.
#[must_use]
pub fn is_automated_sender(email: &str) -> bool {
    let local = email.split_once('@').map_or(email, |(l, _)| l);
    local_matches_automated(local, AUTOMATED_LOCAL_PREFIXES)
}

/// Tier 1 deterministic local classifier evaluating all 6 categories + Primary in strict priority order.
#[must_use]
pub fn classify_local(msg: &Message) -> MailCategory {
    let local = msg.from.local_part().to_ascii_lowercase();
    let domain = msg.from.domain().to_ascii_lowercase();
    let snippet_head = truncate_chars(&msg.snippet, 300);
    let combined = format!("{}\n{}", msg.subject, snippet_head);
    let is_bulk = is_bulk_message(msg);

    // 1. Security
    if RE_SECURITY_WORDS.is_match(&combined) {
        return MailCategory::Security;
    }

    // 2. Receipts
    if RECEIPT_LOCAL_PARTS.contains(&local.as_str()) || RE_RECEIPT_WORDS.is_match(&combined) {
        return MailCategory::Receipts;
    }

    // 3. Social
    if domain_matches_list(&domain, SOCIAL_DOMAINS) {
        return MailCategory::Social;
    }

    // 4. Newsletters
    if domain_matches_list(&domain, NEWSLETTER_PLATFORMS)
        || RE_NEWSLETTER_WORDS.is_match(&msg.subject)
    {
        return MailCategory::Newsletters;
    }

    // 5. Promotions
    let promo_words = is_bulk != Some(false) && RE_PROMO_WORDS.is_match(&combined);
    let promo_bulk_local = is_bulk == Some(true) && PROMO_LOCAL_PARTS.contains(&local.as_str());
    if promo_words || promo_bulk_local {
        return MailCategory::Promotions;
    }

    // 6. Updates
    if is_bulk == Some(true) || local_matches_automated(&local, &AUTOMATED_LOCAL_PREFIXES[..14]) {
        return MailCategory::Updates;
    }

    // 7. Primary
    MailCategory::Primary
}

/// Checks if a sent message is eligible for the "Waiting for Reply" tracker.
#[must_use]
pub fn is_waiting_for_reply(
    msg: &Message,
    reference_now_ms: i64,
    follow_up_days: u8,
) -> bool {
    if follow_up_days == 0 || msg.is_answered || msg.is_draft || msg.calendar_invite.is_some() {
        return false;
    }
    let threshold_ms = i64::from(follow_up_days) * 86_400_000;
    reference_now_ms.saturating_sub(msg.date) >= threshold_ms
}

/// Maps a `MailCategory` (plus optional message labels & custom tabs) into its `InboxTabKind`.
#[must_use]
pub fn map_category_to_inbox_tab(
    category: MailCategory,
    message_labels: &[String],
    custom_tabs: &[InboxTab],
) -> InboxTabKind {
    for tab in custom_tabs {
        if tab.enabled
            && tab.kind == InboxTabKind::Custom
            && tab
                .label_keys
                .iter()
                .any(|k| message_labels.iter().any(|ml| ml == k))
        {
            return InboxTabKind::Custom;
        }
    }

    match category {
        MailCategory::Primary | MailCategory::Security | MailCategory::WaitingForReply => {
            InboxTabKind::Primary
        }
        MailCategory::Updates | MailCategory::Receipts => InboxTabKind::Updates,
        MailCategory::Promotions | MailCategory::Newsletters => InboxTabKind::Promotions,
        MailCategory::Social => InboxTabKind::Social,
    }
}

/// Deterministic fallback `TriageGroup` ID mapping from Tier-1 `MailCategory` & metadata.
#[must_use]
pub fn fallback_triage_group(msg: &Message) -> String {
    if msg.calendar_invite.is_some() {
        return "meetings".to_string();
    }
    let cat = if msg.category == MailCategory::Primary {
        classify_local(msg)
    } else {
        msg.category
    };
    match cat {
        MailCategory::Receipts => "money".to_string(),
        MailCategory::Security => "security".to_string(),
        MailCategory::Social => "social".to_string(),
        MailCategory::Newsletters => "reading".to_string(),
        MailCategory::Promotions => "promotions".to_string(),
        MailCategory::Updates => "notifications".to_string(),
        MailCategory::Primary | MailCategory::WaitingForReply => {
            if is_automated_sender(&msg.from.email) || is_bulk_message(msg) == Some(true) {
                "notifications".to_string()
            } else {
                "people".to_string()
            }
        }
    }
}

/// Hybrid 2-tier Email Classifier & Natural-Language Rule Writer.
pub struct EmailClassifier {
    router: Arc<LlmRouter>,
    mail_store: Arc<dyn MailStore>,
    account_store: Arc<dyn AccountStore>,
    settings_store: Arc<dyn SettingsStore>,
    event_bus: Arc<dyn EventBus>,
}

impl EmailClassifier {
    #[must_use]
    pub fn new(
        router: Arc<LlmRouter>,
        mail_store: Arc<dyn MailStore>,
        account_store: Arc<dyn AccountStore>,
        settings_store: Arc<dyn SettingsStore>,
        event_bus: Arc<dyn EventBus>,
    ) -> Self {
        Self {
            router,
            mail_store,
            account_store,
            settings_store,
            event_bus,
        }
    }

    /// Runs Tier-1 local deterministic classification immediately (zero network/latency).
    #[must_use]
    pub fn classify_local(&self, msg: &Message) -> MailCategory {
        classify_local(msg)
    }

    /// Runs Tier-2 batched triage across up to 24 configured `TriageGroup`s (batches of 15–25).
    /// Persists assignments via `MailStore::set_message_triage_group` and emits `ClassifierProgress`.
    pub async fn classify_triage_batch(
        &self,
        messages: &[Message],
        cancel: &CancellationToken,
    ) -> PoolbResult<HashMap<MessageId, String>> {
        let settings = self.settings_store.load_settings().await?;
        let mut results: HashMap<MessageId, String> = HashMap::with_capacity(messages.len());
        if messages.is_empty() {
            return Ok(results);
        }

        let groups: Vec<TriageGroup> = if settings.classifier.groups.is_empty() {
            TriageGroup::defaults()
        } else {
            settings
                .classifier
                .groups
                .iter()
                .take(TriageGroup::MAX_GROUPS)
                .cloned()
                .collect()
        };

        let total = messages.len() as u32;
        self.event_bus.emit(AppEvent::ClassifierProgress {
            processed: 0,
            total,
            running: true,
        });

        // LocalOnly or disabled classifier: instant deterministic fallback mapping
        if !settings.classifier.enabled || settings.classifier.kind == EmailClassifierKind::LocalOnly
        {
            for (idx, msg) in messages.iter().enumerate() {
                let group = fallback_triage_group(msg);
                let _ = self
                    .mail_store
                    .set_message_triage_group(&msg.id, Some(&group))
                    .await;
                results.insert(msg.id.clone(), group);
                self.event_bus.emit(AppEvent::ClassifierProgress {
                    processed: (idx + 1) as u32,
                    total,
                    running: idx + 1 < messages.len(),
                });
            }
            return Ok(results);
        }

        let batch_size = match settings.classifier.kind {
            EmailClassifierKind::Jev => 25,
            EmailClassifierKind::PrimaryAi | EmailClassifierKind::Custom => 15,
            EmailClassifierKind::LocalOnly => 25,
        };

        let resolved = self.resolve_classifier_provider(&settings).await?;
        let mut processed = 0u32;

        for chunk in messages.chunks(batch_size) {
            if cancel.is_cancelled() {
                self.event_bus.emit(AppEvent::ClassifierProgress {
                    processed,
                    total,
                    running: false,
                });
                return Err(PoolbError::Cancelled);
            }

            // Shield OTP/sign-in messages from being sent to any LLM — classify locally as `security`!
            let mut llm_batch: Vec<&Message> = Vec::with_capacity(chunk.len());
            for msg in chunk {
                if is_message_otp_shielded(msg) {
                    let group = "security".to_string();
                    let _ = self
                        .mail_store
                        .set_message_triage_group(&msg.id, Some(&group))
                        .await;
                    results.insert(msg.id.clone(), group);
                    processed += 1;
                } else {
                    llm_batch.push(msg);
                }
            }

            if !llm_batch.is_empty() {
                let batch_assignments = match self
                    .classify_chunk_with_llm(&resolved, &llm_batch, &groups, cancel)
                    .await
                {
                    Ok(map) => map,
                    Err(err) => {
                        tracing::warn!(
                            "Tier-2 LLM triage failed, falling back to deterministic mapping: {err}"
                        );
                        HashMap::new()
                    }
                };

                for msg in llm_batch {
                    let group = batch_assignments
                        .get(&msg.id)
                        .cloned()
                        .unwrap_or_else(|| fallback_triage_group(msg));
                    let _ = self
                        .mail_store
                        .set_message_triage_group(&msg.id, Some(&group))
                        .await;
                    results.insert(msg.id.clone(), group);
                    processed += 1;
                }
            }

            self.event_bus.emit(AppEvent::ClassifierProgress {
                processed,
                total,
                running: processed < total,
            });
        }

        Ok(results)
    }

    async fn resolve_classifier_provider(
        &self,
        settings: &AppSettings,
    ) -> PoolbResult<ResolvedProvider> {
        if settings.classifier.kind == EmailClassifierKind::Custom {
            let mut resolved = self
                .router
                .resolve_provider(
                    settings,
                    Some(poolb_core::AiProviderKind::Custom),
                    settings.classifier.custom_model.as_deref(),
                )
                .await?;
            if let Some(url) = settings
                .classifier
                .custom_base_url
                .as_deref()
                .filter(|u| !u.trim().is_empty())
            {
                resolved.base_url = Some(crate::providers::normalize_custom_url(url));
            }
            return Ok(resolved);
        }
        self.router.resolve_provider(settings, None, None).await
    }

    async fn classify_chunk_with_llm(
        &self,
        resolved: &ResolvedProvider,
        batch: &[&Message],
        groups: &[TriageGroup],
        cancel: &CancellationToken,
    ) -> PoolbResult<HashMap<MessageId, String>> {
        let mut system = String::from(
            "You sort emails into triage groups. For each numbered email, pick the single best group name from the allowed list below, or Other if none fit.\n\
             Reply with one line per email in the exact format: `<number>: <Group Name>`.\n\
             Groups:\n",
        );
        for g in groups {
            system.push_str(&format!("- {}: {}\n", g.name, g.criteria));
        }
        system.push_str("- Other: Anything that does not fit any group above.\n");

        let mut user_prompt = String::new();
        let mut allowed_personal_per_idx: Vec<bool> = Vec::with_capacity(batch.len());

        for (i, msg) in batch.iter().enumerate() {
            let cat = classify_local(msg);
            let is_auto = is_automated_sender(&msg.from.email);
            let is_mailing_list = is_bulk_message(msg) == Some(true)
                || matches!(cat, MailCategory::Newsletters | MailCategory::Promotions);
            let personal_allowed = !is_auto && !is_mailing_list;
            allowed_personal_per_idx.push(personal_allowed);

            let mut tags = Vec::new();
            if is_auto {
                tags.push("automated");
            }
            if is_mailing_list {
                tags.push("mailing-list");
            }
            let tag_str = if tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", tags.join(", "))
            };

            user_prompt.push_str(&format!(
                "{}. From: {}{}\n   Subject: {}\n   Preview: {}\n\n",
                i + 1,
                msg.from.display(),
                tag_str,
                msg.subject,
                truncate_chars(&msg.snippet, 280),
            ));
        }

        let max_tokens = (40 + batch.len() * 16) as u32;
        let req = LlmRequest {
            system: Some(system),
            messages: vec![LlmMessage::user(user_prompt)],
            tools: Vec::new(),
            tool_choice: ToolChoice::None,
            max_tokens: Some(max_tokens),
            temperature: Some(0.0),
            round: 0,
        };

        let resp = self
            .router
            .stream_chat(resolved, &req, None, None, cancel)
            .await?;

        let mut assigned = HashMap::new();
        for line in resp.text.lines() {
            let trimmed = line.trim();
            if let Some(caps) = RE_NUMBERED_TRIAGE_LINE.captures(trimmed)
                && let Ok(num) = caps[1].parse::<usize>()
                && num >= 1
                && num <= batch.len()
            {
                let raw_name = caps[2].trim();
                let idx = num - 1;
                let personal_allowed = allowed_personal_per_idx[idx];
                if let Some(group) = match_group_name(raw_name, groups, personal_allowed) {
                    assigned.insert(batch[idx].id.clone(), group.id.clone());
                } else if raw_name.eq_ignore_ascii_case("other") {
                    assigned.insert(batch[idx].id.clone(), String::new());
                }
            }
        }

        Ok(assigned)
    }

    /// Evaluates an AI-judged rule condition (`RuleField::Ai`) in batches of 20 messages.
    pub async fn judge_ai_rule(
        &self,
        condition_description: &str,
        messages: &[Message],
        cancel: &CancellationToken,
    ) -> PoolbResult<Vec<bool>> {
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        let settings = self.settings_store.load_settings().await?;
        let resolved = self.resolve_classifier_provider(&settings).await?;
        let mut verdicts = vec![false; messages.len()];

        for (chunk_idx, chunk) in messages.chunks(20).enumerate() {
            let offset = chunk_idx * 20;
            let mut prompt = format!(
                "Condition: \"{condition_description}\"\n\nEvaluate each numbered email and respond ONLY with valid JSON: {{\"answers\": [true, false, ...]}} with exactly {} booleans.\n\n",
                chunk.len()
            );
            for (i, msg) in chunk.iter().enumerate() {
                if is_message_otp_shielded(msg) {
                    prompt.push_str(&format!("{}. [Redacted security email]\n", i + 1));
                } else {
                    prompt.push_str(&format!(
                        "{}. From: {} | Subject: {} | Preview: {}\n",
                        i + 1,
                        msg.from.display(),
                        msg.subject,
                        truncate_chars(&msg.snippet, 240)
                    ));
                }
            }

            let req = LlmRequest {
                system: Some(
                    "You judge whether emails match a user's rule condition. Output JSON only."
                        .to_string(),
                ),
                messages: vec![LlmMessage::user(prompt)],
                tools: Vec::new(),
                tool_choice: ToolChoice::None,
                max_tokens: Some(400),
                temperature: Some(0.0),
                round: 0,
            };

            let resp = self
                .router
                .stream_chat(&resolved, &req, None, None, cancel)
                .await?;
            if let Some(arr) = parse_judge_answers(&resp.text, chunk.len()) {
                for (i, v) in arr.into_iter().enumerate() {
                    if !is_message_otp_shielded(&chunk[i]) {
                        verdicts[offset + i] = v;
                    }
                }
            }
        }

        Ok(verdicts)
    }

    /// Natural-Language `RuleWriter`: translates plain English into a validated structured `MailRule`.
    pub async fn author_rule(
        &self,
        req: &RuleAuthorRequest,
        cancel: &CancellationToken,
    ) -> PoolbResult<MailRule> {
        let settings = self.settings_store.load_settings().await?;
        let resolved = self.router.resolve_provider(&settings, None, None).await?;

        let accounts = self.account_store.list_accounts().await?;
        let folders = self.mail_store.list_folders(None).await?;
        let labels = self.mail_store.list_labels().await?;

        let acct_ctx: Vec<Value> = accounts
            .iter()
            .map(|a| json!({ "id": a.id, "email": a.email, "name": a.account_name }))
            .collect();
        let folder_ctx: Vec<String> = folders
            .iter()
            .filter(|f| f.role != poolb_core::MailboxRole::Trash)
            .map(|f| f.path.clone())
            .take(60)
            .collect();
        let label_ctx: Vec<Value> = labels
            .iter()
            .map(|l| json!({ "key": l.key, "name": l.name }))
            .collect();

        let system = format!(
            "You convert a person's plain-English email rule description into a single JSON object matching Poolb Mail's MailRule schema. Output ONLY valid JSON (no markdown fences, no commentary).\n\
             Allowed condition `field` values: from, to, cc, any_recipient, reply_to, subject, body, attachment_name, has_attachments, mailing_list, category, ai.\n\
             Allowed condition `operator` values: contains, not_contains, equals, not_equals, starts_with, ends_with, matches_regex, is, is_not.\n\
             Allowed action `kind` values: move_to (folderPath, accountId?), copy_to (folderPath, accountId?), archive, trash, junk, mark_read, star, add_label (labelKey), forward (addresses[]), reply (text), mute, always_notify.\n\
             Schema example:\n\
             {{\"name\":\"Receipts\",\"enabled\":true,\"matchAll\":true,\"stopsOtherRules\":false,\"accountIds\":[],\"conditions\":[{{\"field\":\"subject\",\"operator\":\"contains\",\"value\":\"invoice\"}}],\"actions\":[{{\"kind\":\"add_label\",\"labelKey\":\"cat:receipts\"}},{{\"kind\":\"archive\"}}]}}\n\
             Available accounts: {}\nAvailable folders: {}\nAvailable labels: {}",
            serde_json::to_string(&acct_ctx).unwrap_or_default(),
            serde_json::to_string(&folder_ctx).unwrap_or_default(),
            serde_json::to_string(&label_ctx).unwrap_or_default(),
        );

        let user_msg = if let Some(existing) = &req.existing_rule {
            format!(
                "Update this existing rule:\n{}\n\nRequested change: {}",
                serde_json::to_string(existing).unwrap_or_default(),
                req.prompt
            )
        } else {
            req.prompt.clone()
        };

        let llm_req = LlmRequest {
            system: Some(system),
            messages: vec![LlmMessage::user(user_msg)],
            tools: Vec::new(),
            tool_choice: ToolChoice::None,
            max_tokens: Some(1500),
            temperature: Some(0.0),
            round: 0,
        };

        let resp = self
            .router
            .stream_chat(&resolved, &llm_req, None, None, cancel)
            .await?;

        parse_authored_rule(&resp.text, req.existing_rule.as_ref())
    }
}

fn match_group_name<'a>(
    raw: &str,
    groups: &'a [TriageGroup],
    personal_allowed: bool,
) -> Option<&'a TriageGroup> {
    let needle = raw.trim().to_ascii_lowercase();
    groups.iter().find(|g| {
        if g.is_for_personal_mail && !personal_allowed {
            return false;
        }
        g.name.to_ascii_lowercase() == needle || g.id.to_ascii_lowercase() == needle
    })
}

fn parse_judge_answers(text: &str, expected: usize) -> Option<Vec<bool>> {
    let json_slice = extract_json_object(text)?;
    let val: Value = serde_json::from_str(json_slice).ok()?;
    let arr = val.get("answers")?.as_array()?;
    let mut out = Vec::with_capacity(expected);
    for i in 0..expected {
        out.push(arr.get(i).and_then(Value::as_bool).unwrap_or(false));
    }
    Some(out)
}

fn extract_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end >= start {
        Some(&text[start..=end])
    } else {
        None
    }
}

/// Parses and validates LLM-authored `MailRule` JSON, enforcing mandatory `RuleLoopProtection`.
pub fn parse_authored_rule(raw_text: &str, existing: Option<&MailRule>) -> PoolbResult<MailRule> {
    let slice = extract_json_object(raw_text).ok_or_else(|| {
        PoolbError::AiProvider("RuleWriter did not return a JSON object".to_string())
    })?;
    let mut val: Value = serde_json::from_str(slice)
        .map_err(|e| PoolbError::AiProvider(format!("invalid MailRule JSON from AI: {e}")))?;

    let now = now_ms();
    let obj = val.as_object_mut().ok_or_else(|| {
        PoolbError::AiProvider("RuleWriter JSON root must be an object".to_string())
    })?;

    obj.entry("id")
        .or_insert_with(|| json!(existing.map_or_else(new_id, |r| r.id.clone())));
    obj.entry("enabled").or_insert_with(|| json!(true));
    obj.entry("sortOrder")
        .or_insert_with(|| json!(existing.map_or(0, |r| r.sort_order)));
    obj.entry("matchAll").or_insert_with(|| json!(true));
    obj.entry("stopsOtherRules").or_insert_with(|| json!(false));
    obj.entry("accountIds").or_insert_with(|| json!([]));
    obj.entry("createdAt")
        .or_insert_with(|| json!(existing.map_or(now, |r| r.created_at)));
    obj.insert("updatedAt".to_string(), json!(now));
    // Always enforce safe loop-protection defaults on AI-generated rules!
    obj.insert(
        "loopProtection".to_string(),
        serde_json::to_value(RuleLoopProtection::default())?,
    );

    let rule: MailRule = serde_json::from_value(val)
        .map_err(|e| PoolbError::AiProvider(format!("RuleWriter schema validation failed: {e}")))?;
    if rule.conditions.is_empty() {
        return Err(PoolbError::InvalidInput(
            "Generated rule must include at least one condition".to_string(),
        ));
    }
    if rule.actions.is_empty() {
        return Err(PoolbError::InvalidInput(
            "Generated rule must include at least one action".to_string(),
        ));
    }
    Ok(rule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use poolb_core::EmailAddress;
    use std::collections::BTreeMap;

    fn make_msg(from: &str, subject: &str, snippet: &str, list_id: Option<&str>) -> Message {
        Message {
            id: new_id(),
            thread_id: new_id(),
            account_id: "acc1".into(),
            folder_id: "inbox".into(),
            uid: 1,
            remote_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            references: vec![],
            thread_key: "k".into(),
            from: EmailAddress::new(from, None),
            to: vec![EmailAddress::new("me@example.com", None)],
            cc: vec![],
            bcc: vec![],
            reply_to: vec![],
            subject: subject.into(),
            snippet: snippet.into(),
            sanitized_html: None,
            plain_text: Some(snippet.into()),
            headers: BTreeMap::new(),
            date: now_ms(),
            internal_date: now_ms(),
            size_bytes: 100,
            is_read: false,
            is_starred: false,
            is_answered: false,
            is_forwarded: false,
            is_draft: false,
            has_attachments: false,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            list_id: list_id.map(ToString::to_string),
            precedence: None,
            category: MailCategory::Primary,
            triage_group: None,
            label_keys: vec![],
            tracking_blocked_count: 0,
            blocked_tracker_domains: vec![],
            remote_images_blocked: true,
            remote_images_count: 0,
            phishing_warnings: vec![],
            auth_status: None,
            inline_cids: vec![],
            attachments: vec![],
            calendar_invite: None,
            body_blob_hash: None,
            ai_summary: None,
        }
    }

    #[test]
    fn tier1_classifier_covers_all_categories_and_priority_order() {
        let sec = make_msg("security@bank.com", "Your login code", "Use 442190", None);
        assert_eq!(classify_local(&sec), MailCategory::Security);
        assert_eq!(
            map_category_to_inbox_tab(MailCategory::Security, &[], &[]),
            InboxTabKind::Primary
        );

        let rcpt = make_msg("billing@stripe.com", "Payment received", "Thank you", None);
        assert_eq!(classify_local(&rcpt), MailCategory::Receipts);
        assert_eq!(
            map_category_to_inbox_tab(MailCategory::Receipts, &[], &[]),
            InboxTabKind::Updates
        );

        let soc = make_msg("messages@linkedin.com", "Alice sent you a message", "", None);
        assert_eq!(classify_local(&soc), MailCategory::Social);
        assert_eq!(
            map_category_to_inbox_tab(MailCategory::Social, &[], &[]),
            InboxTabKind::Social
        );

        let nl = make_msg(
            "author@newsletter.substack.com",
            "Issue #42: Rust internals",
            "Welcome",
            Some("substack"),
        );
        assert_eq!(classify_local(&nl), MailCategory::Newsletters);
        assert_eq!(
            map_category_to_inbox_tab(MailCategory::Newsletters, &[], &[]),
            InboxTabKind::Promotions
        );

        let promo = make_msg(
            "offers@store.com",
            "Black Friday: 50% off everything!",
            "Limited time deal",
            Some("store-list"),
        );
        assert_eq!(classify_local(&promo), MailCategory::Promotions);

        let upd = make_msg("noreply@github.com", "Build passed", "CI green", None);
        assert_eq!(classify_local(&upd), MailCategory::Updates);

        let primary = make_msg("alice@acme.io", "Lunch tomorrow?", "Free at 12:30?", None);
        assert_eq!(classify_local(&primary), MailCategory::Primary);
    }

    #[test]
    fn mass_mail_guard_blocks_personal_triage_groups() {
        let groups = TriageGroup::defaults();
        assert!(match_group_name("Customers", &groups, false).is_none());
        assert!(match_group_name("Customers", &groups, true).is_some());
        assert!(match_group_name("Promotions", &groups, false).is_some());
    }

    #[test]
    fn parse_authored_rule_enforces_loop_protection() {
        let raw = r#"```json
        {
          "name": "Archive Invoices",
          "conditions": [{"field": "subject", "operator": "contains", "value": "Invoice"}],
          "actions": [{"kind": "add_label", "labelKey": "cat:receipts"}, {"kind": "archive"}]
        }
        ```"#;
        let rule = parse_authored_rule(raw, None).expect("parse rule");
        assert_eq!(rule.name, "Archive Invoices");
        assert!(rule.loop_protection.refuse_self_sender);
        assert!(rule.loop_protection.refuse_auto_submitted);
        assert_eq!(rule.actions.len(), 2);
    }
}
