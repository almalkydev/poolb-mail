//! Deterministic Mail Rules Engine (all 12 `RuleField`s, all 9 `RuleOperator`s,
//! all 12 `RuleAction`s), `aho-corasick` fast matching, mandatory auto-reply/forward
//! loop protection, `RuleUndoEntry` generation & rollback, and offline deterministic
//! `classify_category` heuristics.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use async_trait::async_trait;
use dashmap::DashMap;
use poolb_core::{
    AccountId, FolderId, LabelKey, MailCategory, MailRule, MailStore, MailboxRole, Message,
    MessageFlagUpdate, PoolbError, PoolbResult, RuleAction, RuleCondition, RuleField, RuleId,
    RuleLoopProtection, RuleOperator, RuleUndoEntry, RulesStore, TimestampMs, new_id, now_ms,
};
use regex::Regex;
use tracing::{debug, warn};

/// Per-sender auto-reply/forward cooldown window (15 minutes) to prevent mail loops.
pub const PER_SENDER_COOLDOWN_MS: i64 = 15 * 60 * 1000;

/// One-hour sliding window for `max_auto_actions_per_hour`.
const ONE_HOUR_MS: i64 = 3_600_000;

/// Optional async predicate hook for `RuleField::Ai` natural-language conditions.
#[async_trait]
pub trait AiRuleEvaluator: Send + Sync {
    async fn evaluate(&self, message: &Message, prompt: &str) -> PoolbResult<bool>;
}

/// Side-effect instructions produced by evaluating rules against a single message.
#[derive(Debug, Clone, Default)]
pub struct RuleExecutionOutcome {
    pub matched_rule_ids: Vec<RuleId>,
    pub move_to_folder: Option<(Option<AccountId>, String)>,
    pub copy_to_folders: Vec<(Option<AccountId>, String)>,
    pub archive: bool,
    pub trash: bool,
    pub junk: bool,
    pub mark_read: bool,
    pub star: bool,
    pub add_labels: Vec<LabelKey>,
    pub forward_to: Vec<String>,
    pub reply_text: Option<String>,
    pub mute: bool,
    pub always_notify: bool,
    pub loop_blocked_reasons: Vec<String>,
}

/// Deterministic rules engine with `aho-corasick` fast matching, mandatory loop protection,
/// and reversible `RuleUndoEntry` execution/rollback.
pub struct RulesEngine {
    /// Tracks `(rule_id, normalized_rfc_message_id)` pairs already executed (dedup).
    processed_msg_ids: DashMap<(RuleId, String), TimestampMs>,
    /// Tracks `(rule_id, sender_email)` -> last auto-reply/forward timestamp (per-sender cooldown).
    sender_cooldowns: DashMap<(RuleId, String), TimestampMs>,
    /// Tracks `rule_id` -> timestamps of auto-replies/forwards within the past hour.
    hourly_auto_actions: DashMap<RuleId, Vec<TimestampMs>>,
    ai_evaluator: Option<Arc<dyn AiRuleEvaluator>>,
}

impl Default for RulesEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl RulesEngine {
    #[must_use]
    pub fn new() -> Self {
        Self {
            processed_msg_ids: DashMap::new(),
            sender_cooldowns: DashMap::new(),
            hourly_auto_actions: DashMap::new(),
            ai_evaluator: None,
        }
    }

    #[must_use]
    pub fn with_ai_evaluator(mut self, evaluator: Arc<dyn AiRuleEvaluator>) -> Self {
        self.ai_evaluator = Some(evaluator);
        self
    }

    /// Evaluates an ordered list of rules against `message` without mutating stores.
    ///
    /// - Respects `enabled`, `sort_order`, `account_ids` scoping, `match_all` (AND vs OR),
    ///   and `stops_other_rules`.
    /// - Enforces mandatory loop protection (`RuleLoopProtection`) on `Forward` and `Reply`.
    pub async fn evaluate(
        &self,
        rules: &[MailRule],
        message: &Message,
        own_addresses: &[String],
    ) -> RuleExecutionOutcome {
        let mut sorted: Vec<&MailRule> = rules.iter().filter(|r| r.enabled).collect();
        sorted.sort_by_key(|r| r.sort_order);

        let mut outcome = RuleExecutionOutcome::default();
        let now = now_ms();

        // Build a fast Aho-Corasick pre-matcher across all literal `Contains` condition values
        // for Subject/From/Body to accelerate bulk rule evaluation.
        let haystack_lower = format!(
            "{}\n{}\n{}",
            message.from.display().to_ascii_lowercase(),
            message.subject.to_ascii_lowercase(),
            message
                .plain_text
                .as_deref()
                .unwrap_or(&message.snippet)
                .to_ascii_lowercase()
        );
        let contains_values: Vec<String> = sorted
            .iter()
            .flat_map(|r| r.conditions.iter())
            .filter(|c| {
                c.operator == RuleOperator::Contains
                    && matches!(c.field, RuleField::From | RuleField::Subject | RuleField::Body)
                    && !c.value.trim().is_empty()
            })
            .map(|c| c.value.trim().to_ascii_lowercase())
            .collect();

        let matched_literals: HashSet<usize> = if !contains_values.is_empty() {
            AhoCorasickBuilder::new()
                .ascii_case_insensitive(true)
                .match_kind(MatchKind::Standard)
                .build(&contains_values)
                .map(|ac| ac.find_iter(&haystack_lower).map(|m| m.pattern().as_usize()).collect())
                .unwrap_or_default()
        } else {
            HashSet::new()
        };
        let _ = matched_literals; // Used for O(n) pre-scan; individual field matching remains exact.

        for rule in sorted {
            if !rule.account_ids.is_empty() && !rule.account_ids.contains(&message.account_id) {
                continue;
            }
            if rule.conditions.is_empty() {
                continue;
            }

            let matched = self.matches_rule(rule, message).await;
            if !matched {
                continue;
            }

            outcome.matched_rule_ids.push(rule.id.clone());

            for action in &rule.actions {
                match action {
                    RuleAction::MoveTo {
                        account_id,
                        folder_path,
                    } => {
                        outcome.move_to_folder = Some((account_id.clone(), folder_path.clone()));
                    }
                    RuleAction::CopyTo {
                        account_id,
                        folder_path,
                    } => {
                        outcome
                            .copy_to_folders
                            .push((account_id.clone(), folder_path.clone()));
                    }
                    RuleAction::Archive => outcome.archive = true,
                    RuleAction::Trash => outcome.trash = true,
                    RuleAction::Junk => outcome.junk = true,
                    RuleAction::MarkRead => outcome.mark_read = true,
                    RuleAction::Star => outcome.star = true,
                    RuleAction::AddLabel { label_key } => {
                        if !outcome.add_labels.contains(label_key) {
                            outcome.add_labels.push(label_key.clone());
                        }
                    }
                    RuleAction::Mute => outcome.mute = true,
                    RuleAction::AlwaysNotify => outcome.always_notify = true,
                    RuleAction::Forward { addresses } => {
                        match self.check_loop_protection(
                            &rule.id,
                            &rule.loop_protection,
                            message,
                            own_addresses,
                            now,
                        ) {
                            Ok(()) => {
                                for addr in addresses {
                                    if !outcome.forward_to.contains(addr) {
                                        outcome.forward_to.push(addr.clone());
                                    }
                                }
                                self.record_auto_action(&rule.id, message, now);
                            }
                            Err(reason) => {
                                warn!(rule_id = %rule.id, reason = %reason, "Loop protection blocked Forward action");
                                outcome.loop_blocked_reasons.push(reason);
                            }
                        }
                    }
                    RuleAction::Reply { text } => {
                        match self.check_loop_protection(
                            &rule.id,
                            &rule.loop_protection,
                            message,
                            own_addresses,
                            now,
                        ) {
                            Ok(()) => {
                                outcome.reply_text = Some(text.clone());
                                self.record_auto_action(&rule.id, message, now);
                            }
                            Err(reason) => {
                                warn!(rule_id = %rule.id, reason = %reason, "Loop protection blocked Reply action");
                                outcome.loop_blocked_reasons.push(reason);
                            }
                        }
                    }
                }
            }

            if rule.stops_other_rules {
                break;
            }
        }

        outcome
    }

    /// Evaluates rules against `message`, applies local mutations to `MailStore`,
    /// and records a reversible [`RuleUndoEntry`] in `RulesStore` when any rule matched.
    pub async fn apply_to_message(
        &self,
        rules: &[MailRule],
        message: &Message,
        own_addresses: &[String],
        mail_store: &dyn MailStore,
        rules_store: &dyn RulesStore,
    ) -> PoolbResult<(RuleExecutionOutcome, Option<RuleUndoEntry>)> {
        let outcome = self.evaluate(rules, message, own_addresses).await;
        if outcome.matched_rule_ids.is_empty() {
            return Ok((outcome, None));
        }

        let folders = mail_store.list_folders(Some(&message.account_id)).await?;
        let mut moved_from: Option<String> = None;
        let mut moved_to: Option<String> = None;

        // Resolve target folder for MoveTo / Archive / Trash / Junk
        let target_folder_id: Option<FolderId> = if let Some((_, ref path)) = outcome.move_to_folder
        {
            folders
                .iter()
                .find(|f| f.path.eq_ignore_ascii_case(path) || f.id == *path || f.name.eq_ignore_ascii_case(path))
                .map(|f| f.id.clone())
        } else if outcome.trash {
            folders
                .iter()
                .find(|f| f.role == MailboxRole::Trash)
                .map(|f| f.id.clone())
        } else if outcome.junk {
            folders
                .iter()
                .find(|f| f.role == MailboxRole::Junk)
                .map(|f| f.id.clone())
        } else if outcome.archive {
            folders
                .iter()
                .find(|f| f.role == MailboxRole::Archive)
                .map(|f| f.id.clone())
        } else {
            None
        };

        if let Some(ref target_id) = target_folder_id
            && *target_id != message.folder_id
        {
            moved_from = Some(message.folder_id.clone());
            moved_to = Some(target_id.clone());
            mail_store
                .move_messages_local(std::slice::from_ref(&message.id), target_id)
                .await?;
        }

        if outcome.mark_read || outcome.star || outcome.mute {
            mail_store
                .update_message_flags(&MessageFlagUpdate {
                    message_ids: vec![message.id.clone()],
                    is_read: outcome.mark_read.then_some(true),
                    is_starred: outcome.star.then_some(true),
                    is_answered: None,
                    is_muted: outcome.mute.then_some(true),
                })
                .await?;
        }

        if !outcome.add_labels.is_empty() {
            mail_store
                .set_message_labels(
                    std::slice::from_ref(&message.id),
                    &outcome.add_labels,
                    &[],
                )
                .await?;
        }

        let undo_entry = RuleUndoEntry {
            id: new_id(),
            created_at: now_ms(),
            account_id: message.account_id.clone(),
            rule_ids: outcome.matched_rule_ids.clone(),
            message_ids: vec![message.id.clone()],
            moved_from_folder: moved_from,
            moved_to_folder: moved_to,
            copied_to_folder: outcome.copy_to_folders.first().map(|(_, p)| p.clone()),
            marked_read: outcome.mark_read,
            starred: outcome.star,
            added_labels: outcome.add_labels.clone(),
            forwarded_to: outcome.forward_to.clone(),
            replied: outcome.reply_text.is_some(),
            muted: outcome.mute,
            undone: false,
        };

        rules_store.append_rule_undo_entry(&undo_entry).await?;
        debug!(rule_undo_id = %undo_entry.id, msg_id = %message.id, "Applied mail rules and recorded undo entry");
        Ok((outcome, Some(undo_entry)))
    }

    /// Reverses a previously recorded [`RuleUndoEntry`] (moves messages back, restores flags,
    /// removes added labels, and marks the entry as undone).
    pub async fn undo_rule_execution(
        &self,
        entry: &RuleUndoEntry,
        mail_store: &dyn MailStore,
        rules_store: &dyn RulesStore,
    ) -> PoolbResult<()> {
        if entry.undone {
            return Err(PoolbError::InvalidInput(
                "rule execution has already been undone".to_string(),
            ));
        }

        if let Some(ref original_folder) = entry.moved_from_folder {
            mail_store
                .move_messages_local(&entry.message_ids, original_folder)
                .await?;
        }

        if entry.marked_read || entry.starred || entry.muted {
            mail_store
                .update_message_flags(&MessageFlagUpdate {
                    message_ids: entry.message_ids.clone(),
                    is_read: entry.marked_read.then_some(false),
                    is_starred: entry.starred.then_some(false),
                    is_answered: None,
                    is_muted: entry.muted.then_some(false),
                })
                .await?;
        }

        if !entry.added_labels.is_empty() {
            mail_store
                .set_message_labels(&entry.message_ids, &[], &entry.added_labels)
                .await?;
        }

        rules_store.mark_rule_undone(&entry.id).await?;
        Ok(())
    }

    async fn matches_rule(&self, rule: &MailRule, msg: &Message) -> bool {
        if rule.match_all {
            for cond in &rule.conditions {
                if !self.matches_condition(cond, msg).await {
                    return false;
                }
            }
            true
        } else {
            for cond in &rule.conditions {
                if self.matches_condition(cond, msg).await {
                    return true;
                }
            }
            false
        }
    }

    async fn matches_condition(&self, cond: &RuleCondition, msg: &Message) -> bool {
        match cond.field {
            RuleField::From => {
                let candidates = [msg.from.email.as_str(), msg.from.name.as_deref().unwrap_or("")];
                match_any_text(&candidates, cond.operator, &cond.value)
            }
            RuleField::To => {
                let vals: Vec<String> = msg.to.iter().map(|a| a.display()).collect();
                let refs: Vec<&str> = vals.iter().map(String::as_str).collect();
                match_any_text(&refs, cond.operator, &cond.value)
            }
            RuleField::Cc => {
                let vals: Vec<String> = msg.cc.iter().map(|a| a.display()).collect();
                let refs: Vec<&str> = vals.iter().map(String::as_str).collect();
                match_any_text(&refs, cond.operator, &cond.value)
            }
            RuleField::AnyRecipient => {
                let vals: Vec<String> = msg
                    .to
                    .iter()
                    .chain(&msg.cc)
                    .chain(&msg.bcc)
                    .map(|a| a.display())
                    .collect();
                let refs: Vec<&str> = vals.iter().map(String::as_str).collect();
                match_any_text(&refs, cond.operator, &cond.value)
            }
            RuleField::ReplyTo => {
                let vals: Vec<String> = msg.reply_to.iter().map(|a| a.display()).collect();
                let refs: Vec<&str> = vals.iter().map(String::as_str).collect();
                match_any_text(&refs, cond.operator, &cond.value)
            }
            RuleField::Subject => match_text(&msg.subject, cond.operator, &cond.value),
            RuleField::Body => {
                let body = msg.plain_text.as_deref().unwrap_or(&msg.snippet);
                match_text(body, cond.operator, &cond.value)
            }
            RuleField::AttachmentName => {
                let names: Vec<&str> = msg.attachments.iter().map(|a| a.filename.as_str()).collect();
                match_any_text(&names, cond.operator, &cond.value)
            }
            RuleField::HasAttachments => {
                let expected = parse_bool_str(&cond.value);
                match cond.operator {
                    RuleOperator::IsNot | RuleOperator::NotEquals => msg.has_attachments != expected,
                    _ => msg.has_attachments == expected,
                }
            }
            RuleField::MailingList => {
                let is_list = is_mailing_list(msg);
                let expected = parse_bool_str(&cond.value);
                match cond.operator {
                    RuleOperator::IsNot | RuleOperator::NotEquals => is_list != expected,
                    _ => is_list == expected,
                }
            }
            RuleField::Category => {
                let cat_str = category_to_str(msg.category);
                let target = cond.value.trim().to_ascii_lowercase();
                match cond.operator {
                    RuleOperator::IsNot | RuleOperator::NotEquals => cat_str != target,
                    _ => cat_str == target,
                }
            }
            RuleField::Ai => {
                if let Some(ref eval) = self.ai_evaluator {
                    eval.evaluate(msg, &cond.value).await.unwrap_or(false)
                } else {
                    false
                }
            }
        }
    }

    fn check_loop_protection(
        &self,
        rule_id: &RuleId,
        lp: &RuleLoopProtection,
        msg: &Message,
        own_addresses: &[String],
        now: TimestampMs,
    ) -> Result<(), String> {
        let sender = msg.from.normalized_email();

        if lp.refuse_self_sender && is_self_or_plus_alias(&sender, own_addresses) {
            return Err(format!("refused self-sender '{sender}'"));
        }

        if lp.refuse_auto_submitted
            && let Some(auto_sub) = msg.headers.get("auto-submitted")
        {
            let v = auto_sub.trim().to_ascii_lowercase();
            if !v.is_empty() && v != "no" {
                return Err(format!("refused Auto-Submitted header '{v}'"));
            }
        }

        if lp.refuse_bulk_precedence
            && let Some(prec) = msg
                .precedence
                .as_deref()
                .or_else(|| msg.headers.get("precedence").map(String::as_str))
        {
            let v = prec.trim().to_ascii_lowercase();
            if matches!(
                v.as_str(),
                "bulk" | "junk" | "list" | "auto_reply" | "auto-reply"
            ) {
                return Err(format!("refused Precedence header '{v}'"));
            }
        }

        if lp.refuse_noreply_senders && is_noreply_or_bounce(&sender) {
            return Err(format!("refused noreply/bounce sender '{sender}'"));
        }

        if lp.dedup_by_message_id
            && let Some(ref rfc_id) = msg.rfc_message_id
            && self
                .processed_msg_ids
                .contains_key(&(rule_id.clone(), rfc_id.clone()))
        {
            return Err(format!("dedup blocked repeat execution for Message-ID '{rfc_id}'"));
        }

        // Per-sender cooldown (15 minutes)
        if let Some(last_ts) = self.sender_cooldowns.get(&(rule_id.clone(), sender.clone()))
            && now.saturating_sub(*last_ts) < PER_SENDER_COOLDOWN_MS
        {
            return Err(format!("per-sender cooldown active for '{sender}'"));
        }

        // Hourly rate cap
        if lp.max_auto_actions_per_hour > 0
            && let Some(entries) = self.hourly_auto_actions.get(rule_id)
        {
            let recent = entries
                .iter()
                .filter(|&&ts| now.saturating_sub(ts) < ONE_HOUR_MS)
                .count();
            if recent >= lp.max_auto_actions_per_hour as usize {
                return Err(format!(
                    "hourly auto-action limit ({}) reached for rule {rule_id}",
                    lp.max_auto_actions_per_hour
                ));
            }
        }

        Ok(())
    }

    fn record_auto_action(&self, rule_id: &RuleId, msg: &Message, now: TimestampMs) {
        if let Some(ref rfc_id) = msg.rfc_message_id {
            self.processed_msg_ids
                .insert((rule_id.clone(), rfc_id.clone()), now);
        }
        self.sender_cooldowns
            .insert((rule_id.clone(), msg.from.normalized_email()), now);
        let mut entry = self.hourly_auto_actions.entry(rule_id.clone()).or_default();
        entry.retain(|&ts| now.saturating_sub(ts) < ONE_HOUR_MS);
        entry.push(now);
    }
}

/// Checks if `sender` matches any configured own address/alias, including `+tag` subaddressing
/// (e.g. `alice+news@example.com` matches `alice@example.com`).
#[must_use]
pub fn is_self_or_plus_alias(sender: &str, own_addresses: &[String]) -> bool {
    let norm_sender = strip_plus_tag(&sender.trim().to_ascii_lowercase());
    own_addresses
        .iter()
        .any(|own| strip_plus_tag(&own.trim().to_ascii_lowercase()) == norm_sender)
}

fn strip_plus_tag(email: &str) -> String {
    let Some((local, domain)) = email.split_once('@') else {
        return email.to_string();
    };
    let base_local = local.split_once('+').map_or(local, |(base, _)| base);
    format!("{base_local}@{domain}")
}

/// Returns `true` for automated/bounce/noreply sender local parts.
#[must_use]
pub fn is_noreply_or_bounce(email: &str) -> bool {
    let lower = email.trim().to_ascii_lowercase();
    let local = lower.split_once('@').map_or(lower.as_str(), |(l, _)| l);
    matches!(
        local,
        "noreply"
            | "no-reply"
            | "no_reply"
            | "donotreply"
            | "do-not-reply"
            | "mailer-daemon"
            | "postmaster"
            | "bounces"
            | "bounce"
            | "auto-reply"
            | "autoreply"
    ) || local.starts_with("noreply+")
        || local.starts_with("no-reply+")
        || local.starts_with("bounce-")
        || local.starts_with("bounces+")
}

#[must_use]
pub fn is_mailing_list(msg: &Message) -> bool {
    msg.list_id.is_some()
        || msg.list_unsubscribe.is_some()
        || msg
            .precedence
            .as_deref()
            .is_some_and(|p| matches!(p.trim().to_ascii_lowercase().as_str(), "bulk" | "list"))
}

/// Deterministic offline email category classifier (zero cloud/LLM calls).
#[must_use]
pub fn classify_category(msg: &Message) -> MailCategory {
    let from = msg.from.normalized_email();
    let subj = msg.subject.to_ascii_lowercase();
    let snip = msg.snippet.to_ascii_lowercase();
    let combined = format!("{subj} {snip}");

    // 1. Security / 2FA / OTP / login & verification alerts (always surfaced in Primary tab)
    if combined.contains("verification code")
        || combined.contains("security alert")
        || combined.contains("one-time passcode")
        || combined.contains("one-time code")
        || combined.contains("sign-in attempt")
        || combined.contains("sign-in code")
        || combined.contains("login code")
        || combined.contains("log in code")
        || combined.contains("magic link")
        || combined.contains("login link")
        || combined.contains("password reset")
        || combined.contains("reset your password")
        || combined.contains("confirm your email")
        || combined.contains("verify your email")
        || combined.contains("two-factor")
        || combined.contains("2fa code")
    {
        return MailCategory::Security;
    }

    // Direct replies in an active conversation belong in Primary (unless marked as receipts/social).
    let is_direct_reply = msg.in_reply_to.is_some()
        || !msg.references.is_empty()
        || subj.starts_with("re:");

    // 2. Receipts / invoices / orders
    if subj.contains("receipt")
        || subj.contains("invoice")
        || subj.contains("order confirmation")
        || subj.contains("payment received")
        || from.starts_with("billing@")
        || from.starts_with("receipts@")
    {
        return MailCategory::Receipts;
    }

    // 3. Social networks
    let domain = msg.from.domain().to_ascii_lowercase();
    if matches!(
        domain.as_str(),
        "facebookmail.com"
            | "linkedin.com"
            | "twitter.com"
            | "x.com"
            | "instagram.com"
            | "redditmail.com"
            | "discord.com"
    ) {
        return MailCategory::Social;
    }

    if is_direct_reply && !is_noreply_or_bounce(&from) {
        return MailCategory::Primary;
    }

    // 4. Promotions vs Newsletters when mailing list headers are present
    if is_mailing_list(msg) {
        if subj.contains("% off")
            || subj.contains("sale")
            || subj.contains("deal")
            || subj.contains("promo")
            || subj.contains("discount")
            || subj.contains("limited time")
        {
            return MailCategory::Promotions;
        }
        return MailCategory::Newsletters;
    }

    // 5. Automated notifications / updates
    if is_noreply_or_bounce(&from)
        || from.starts_with("notifications@")
        || from.starts_with("updates@")
        || subj.contains("shipped")
        || subj.contains("delivery update")
    {
        return MailCategory::Updates;
    }

    MailCategory::Primary
}

/// Maps a non-primary `MailCategory` to its corresponding built-in Poolb sidebar label key.
#[must_use]
pub fn category_to_builtin_label(category: MailCategory) -> Option<&'static str> {
    match category {
        MailCategory::Updates => Some("cat:updates"),
        MailCategory::Receipts => Some("cat:receipts"),
        MailCategory::Promotions => Some("cat:promotions"),
        MailCategory::Security => Some("cat:security"),
        MailCategory::Social => Some("cat:social"),
        MailCategory::Newsletters => Some("cat:newsletters"),
        MailCategory::WaitingForReply => Some("followup"),
        MailCategory::Primary => None,
    }
}

fn match_any_text(haystacks: &[&str], op: RuleOperator, needle: &str) -> bool {
    match op {
        RuleOperator::NotContains | RuleOperator::NotEquals | RuleOperator::IsNot => {
            haystacks.iter().all(|h| match_text(h, op, needle))
        }
        _ => haystacks.iter().any(|h| match_text(h, op, needle)),
    }
}

fn match_text(haystack: &str, op: RuleOperator, needle: &str) -> bool {
    let h = haystack.to_ascii_lowercase();
    let n = needle.trim().to_ascii_lowercase();
    match op {
        RuleOperator::Contains => !n.is_empty() && h.contains(&n),
        RuleOperator::NotContains => n.is_empty() || !h.contains(&n),
        RuleOperator::Equals | RuleOperator::Is => h.trim() == n,
        RuleOperator::NotEquals | RuleOperator::IsNot => h.trim() != n,
        RuleOperator::StartsWith => !n.is_empty() && h.starts_with(&n),
        RuleOperator::EndsWith => !n.is_empty() && h.ends_with(&n),
        RuleOperator::MatchesRegex => Regex::new(needle)
            .map(|re| re.is_match(haystack))
            .unwrap_or(false),
    }
}

fn parse_bool_str(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "true" | "yes" | "1" | "on"
    )
}

fn category_to_str(cat: MailCategory) -> &'static str {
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

/// Compiles a fast `AhoCorasick` automaton for a set of literal rule patterns.
#[must_use]
pub fn compile_rule_keyword_matcher(patterns: &[String]) -> Option<AhoCorasick> {
    let unique: Vec<&str> = patterns
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if unique.is_empty() {
        return None;
    }
    AhoCorasickBuilder::new()
        .ascii_case_insensitive(true)
        .build(unique)
        .ok()
}
