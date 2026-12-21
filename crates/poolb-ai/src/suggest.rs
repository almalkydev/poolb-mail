//! Auto-Suggest Replies (`AutoSuggestEngine`):
//! - Generates 3 stance-distinct short replies (< 7 words) for Primary + support Updates messages.
//! - Follow-up mode returns 3 instant static chips with zero LLM calls.
//! - Bounded 256-entry `moka` cache (24h TTL) keyed by `(message_id, is_follow_up, provider, model)`.
//! - Stage-2 reply expansion preserves stance, injects `ReplyMemory` notes, and cleans output.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use moka::sync::Cache;
use regex::Regex;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use poolb_core::ipc::{AiExpandReplyRequest, AiSuggestRepliesRequest};
use poolb_core::{
    AccountStore, AppSettings, MailCategory,
    MailStore, Message, PoolbError, PoolbResult, ReplyMode, ReplySuggestion, SettingsStore, new_id,
};

use crate::classifier::classify_local;
use crate::memory::ReplyMemoryEngine;
use crate::providers::{
    LlmMessage, LlmRequest, LlmRouter, LlmStreamDelta, LlmToolDefinition, ToolChoice,
};
use crate::shield::{extract_readable_body, is_message_otp_shielded, truncate_chars};

const MAX_SUGGEST_CACHE_ENTRIES: u64 = 256;
const MAX_SUGGEST_BODY_CHARS: usize = 3000;
const MAX_EXPAND_ROUNDS: usize = 4;

const NO_REPLY_AND_AUTOMATED_LOCALS: &[&str] = &[
    "noreply",
    "no-reply",
    "donotreply",
    "do-not-reply",
    "mailer-daemon",
    "notifications",
    "notification",
    "notify",
    "alerts",
    "alert",
    "newsletter",
    "news",
    "updates",
    "info",
    "marketing",
    "bounce",
    "postmaster",
];

static RE_LEADING_BULLET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[-*•]|\d+[.)])\s*").expect("valid bullet regex"));

static RE_SUBJECT_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^subject\s*:").expect("valid subject line regex"));

static RE_PLACEHOLDER_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[[^\]]+\]$").expect("valid placeholder regex"));

/// Evaluates whether an incoming message qualifies for automatic reply suggestions
/// (`spec-ai.md` Section 3.1).
#[must_use]
pub fn should_auto_suggest(msg: &Message, settings: &AppSettings) -> bool {
    if !settings.ai.enabled || !settings.auto_suggest.enabled {
        return false;
    }
    if msg.is_answered || msg.is_draft || is_message_otp_shielded(msg) {
        return false;
    }
    let local = msg.from.local_part().to_ascii_lowercase();
    if NO_REPLY_AND_AUTOMATED_LOCALS
        .iter()
        .any(|p| local == *p || local.starts_with(&format!("{p}+")) || local.starts_with(&format!("{p}-")))
    {
        return false;
    }

    let effective_cat = if msg.category == MailCategory::Primary {
        classify_local(msg)
    } else {
        msg.category
    };

    match effective_cat {
        MailCategory::Primary => true,
        MailCategory::Updates => msg
            .from
            .email
            .trim()
            .to_ascii_lowercase()
            .starts_with("support"),
        _ => false,
    }
}

/// Returns the 3 static follow-up chips (zero LLM cost).
#[must_use]
pub fn static_follow_up_suggestions() -> Vec<ReplySuggestion> {
    [
        ("A gentle nudge", "gentle"),
        ("Ask for an update", "update"),
        ("Check it arrived", "check"),
    ]
    .into_iter()
    .map(|(gist, stance)| ReplySuggestion {
        id: new_id(),
        gist: gist.to_string(),
        stance: stance.to_string(),
        is_follow_up: true,
    })
    .collect()
}

/// Parses up to 3 clean short reply lines (`1..=50` chars, stripped of bullets/numbers/quotes).
#[must_use]
pub fn parse_suggestion_lines(raw: &str) -> Vec<ReplySuggestion> {
    let stances = ["agree", "interested", "decline_or_ask"];
    let mut out = Vec::with_capacity(3);
    for line in raw.lines() {
        let stripped = RE_LEADING_BULLET.replace(line.trim(), "");
        let cleaned = stripped
            .trim()
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | '`'))
            .trim();
        let len = cleaned.chars().count();
        if (1..=50).contains(&len) {
            let stance = stances.get(out.len()).copied().unwrap_or("option");
            out.push(ReplySuggestion {
                id: new_id(),
                gist: cleaned.to_string(),
                stance: stance.to_string(),
                is_follow_up: false,
            });
            if out.len() == 3 {
                break;
            }
        }
    }
    out
}

/// Post-processes AI-generated compose/reply prose: strips accidental `Subject:` first line,
/// removes standalone `[placeholder]` lines, and strips trailing user name if `has_signature`.
#[must_use]
pub fn cleaned_reply(raw: &str, user_display_name: Option<&str>, has_signature: bool) -> String {
    let mut lines: Vec<&str> = raw.trim().lines().collect();

    // Strip accidental `Subject:` first line (plus following blank line)
    if let Some(first) = lines.first()
        && RE_SUBJECT_LINE.is_match(first.trim())
    {
        lines.remove(0);
        while lines.first().is_some_and(|l| l.trim().is_empty()) {
            lines.remove(0);
        }
    }

    // Remove standalone `[placeholder]` lines
    lines.retain(|l| !RE_PLACEHOLDER_LINE.is_match(l.trim()));

    // Strip trailing user display name when a signature will be appended automatically
    if has_signature
        && let Some(name) = user_display_name.map(str::trim).filter(|n| !n.is_empty())
    {
        let first_name = name.split_whitespace().next().unwrap_or(name);
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        if let Some(last) = lines.last() {
            let lt = last.trim();
            if lt.eq_ignore_ascii_case(name) || lt.eq_ignore_ascii_case(first_name) {
                lines.pop();
            }
        }
    }

    lines.join("\n").trim().to_string()
}

/// Auto-Suggest Replies & Stage-2 Reply Expansion Engine.
pub struct AutoSuggestEngine {
    router: Arc<LlmRouter>,
    mail_store: Arc<dyn MailStore>,
    account_store: Arc<dyn AccountStore>,
    settings_store: Arc<dyn SettingsStore>,
    memory: Arc<ReplyMemoryEngine>,
    cache: Cache<String, Vec<ReplySuggestion>>,
}

impl AutoSuggestEngine {
    #[must_use]
    pub fn new(
        router: Arc<LlmRouter>,
        mail_store: Arc<dyn MailStore>,
        account_store: Arc<dyn AccountStore>,
        settings_store: Arc<dyn SettingsStore>,
        memory: Arc<ReplyMemoryEngine>,
    ) -> Self {
        let cache = Cache::builder()
            .max_capacity(MAX_SUGGEST_CACHE_ENTRIES)
            .time_to_live(Duration::from_secs(24 * 3600))
            .build();
        Self {
            router,
            mail_store,
            account_store,
            settings_store,
            memory,
            cache,
        }
    }

    /// Generates (or returns cached) 3 stance-distinct reply chips for a message.
    pub async fn suggest_replies(
        &self,
        req: &AiSuggestRepliesRequest,
        cancel: &CancellationToken,
    ) -> PoolbResult<Vec<ReplySuggestion>> {
        if req.is_follow_up {
            return Ok(static_follow_up_suggestions());
        }

        let settings = self.settings_store.load_settings().await?;
        if !settings.ai.enabled {
            return Ok(Vec::new());
        }

        let msg = self
            .mail_store
            .get_message(&req.message_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("message {}", req.message_id)))?;

        if is_message_otp_shielded(&msg) {
            return Ok(Vec::new());
        }

        let resolved = self.router.resolve_provider(&settings, None, None).await?;
        let key = format!(
            "{}:{}:{}",
            msg.id,
            resolved.provider.raw_key(),
            resolved.model
        );
        if let Some(cached) = self.cache.get(&key) {
            return Ok(cached);
        }

        let body = extract_readable_body(&msg, MAX_SUGGEST_BODY_CHARS);
        let mut system = String::from(
            "You suggest replies to an email, for the person who received it. \
             Give exactly three short replies they might send, each under 7 words, and each a different stance: \
             for example agreeing, showing interest without committing, declining or asking a question. \
             Say each one's commitment plainly, so \"Interested, tell me more\" and \"Yes, I'll do it\" are clearly different. \
             Put each on its own line, with no numbers, bullets or quotation marks. Write them in the language of the email.",
        );

        if settings.ai_memory.enabled
            && let Some(notes) = self
                .memory
                .answer_notes(
                    &format!("{}\n{}", msg.subject, body),
                    Some(&msg.from.email),
                    Some(&msg.account_id),
                )
                .await?
        {
            system.push_str(&notes);
        }

        let prompt = format!(
            "From: {}\nSubject: {}\n\n{}",
            msg.from.display(),
            msg.subject,
            body
        );

        let llm_req = LlmRequest {
            system: Some(system),
            messages: vec![LlmMessage::user(prompt)],
            tools: Vec::new(),
            tool_choice: ToolChoice::None,
            max_tokens: Some(120),
            temperature: Some(0.4),
            round: 0,
        };

        let resp = self
            .router
            .stream_chat(&resolved, &llm_req, None, None, cancel)
            .await?;
        let suggestions = parse_suggestion_lines(&resp.text);
        if !suggestions.is_empty() {
            self.cache.insert(key, suggestions.clone());
        }
        Ok(suggestions)
    }

    /// Stage 2: expands a chosen suggestion chip or freeform reply instruction into a complete
    /// ready-to-send reply, optionally using `ReplyMemory` agentic lookup tools (up to 4 rounds).
    pub async fn expand_reply(
        &self,
        req: &AiExpandReplyRequest,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        let settings = self.settings_store.load_settings().await?;
        let msg = self
            .mail_store
            .get_message(&req.message_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("message {}", req.message_id)))?;

        if is_message_otp_shielded(&msg) {
            return Err(PoolbError::PermissionDenied(
                "Sign-in and verification emails are shielded from AI.".to_string(),
            ));
        }

        let account = self.account_store.get_account(&msg.account_id).await?;
        let user_name = account
            .as_ref()
            .map(|a| a.display_name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "the user".to_string());
        let sender_name = msg
            .from
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| msg.from.local_part().to_string());

        let body = extract_readable_body(&msg, 8000);
        let mut system = format!(
            "You write emails for {user_name}. Write only the body of the email, ready to send: \
             no Subject: line, no commentary, and no bracketed placeholders like [Name] or [Date]. \
             Never invent facts, dates, prices, or commitments not given by {user_name}. \
             Match the language of the email."
        );
        if req.has_signature {
            system.push_str(
                " The person has a signature that will be appended automatically, so end with a sign-off word only and omit their name after it.",
            );
        }

        if settings.ai_memory.enabled
            && let Some(notes) = self
                .memory
                .writing_notes(
                    &format!("{}\n{}", msg.subject, body),
                    Some(&msg.from.email),
                    Some(&msg.account_id),
                    &settings,
                )
                .await?
        {
            system.push_str(&notes);
        }

        let user_prompt = if req.is_suggestion_gist {
            format!(
                "Incoming email:\nFrom: {}\nSubject: {}\n\n{}\n\n---\n\n\
                 {user_name} picked this as the gist of the reply: \"{}\". \
                 Write {user_name}'s whole reply to {sender_name} from it, ready to send: \
                 greet them by first name, say it in two to four friendly, clear sentences, then sign off. \
                 Don't just repeat the gist. Keep exactly the stance and commitment of the gist: \
                 if it shows interest, asks something or holds off, don't turn it into a yes, a promise or a no. \
                 Say nothing {user_name} didn't pick, and take nothing they decide from their past emails.",
                msg.from.display(),
                msg.subject,
                body,
                req.instruction
            )
        } else {
            let mode_label = match req.reply_mode {
                ReplyMode::Forward => "Write a brief forward note",
                ReplyMode::FollowUp => "Write a polite follow-up email",
                ReplyMode::New => "Write a new email",
                ReplyMode::Reply | ReplyMode::ReplyAll => "Write a reply",
            };
            let draft_ctx = req
                .existing_draft
                .as_deref()
                .filter(|d| !d.trim().is_empty())
                .map(|d| format!("\n\nExisting draft to revise (preserve facts not asked to change):\n{d}"))
                .unwrap_or_default();
            format!(
                "Incoming email:\nFrom: {}\nSubject: {}\n\n{}{draft_ctx}\n\n---\n\n{mode_label} following {user_name}'s instructions: {}",
                msg.from.display(),
                msg.subject,
                body,
                req.instruction
            )
        };

        let resolved = self.router.resolve_provider(&settings, None, None).await?;
        let use_lookup_tools = settings.ai_memory.enabled
            && settings.ai_memory.allow_agentic_lookups
            && resolved.provider.uses_api_key();

        let tools = if use_lookup_tools {
            reply_memory_lookup_tools()
        } else {
            Vec::new()
        };

        let mut messages = vec![LlmMessage::user(user_prompt)];
        let mut final_text = String::new();

        for round in 0..MAX_EXPAND_ROUNDS {
            let is_last = round + 1 == MAX_EXPAND_ROUNDS;
            let llm_req = LlmRequest {
                system: Some(system.clone()),
                messages: messages.clone(),
                tools: tools.clone(),
                tool_choice: if is_last || tools.is_empty() {
                    ToolChoice::None
                } else {
                    ToolChoice::Auto
                },
                max_tokens: Some(1500),
                temperature: Some(0.5),
                round,
            };

            let resp = self
                .router
                .stream_chat(&resolved, &llm_req, delta_tx, None, cancel)
                .await?;

            if resp.tool_calls.is_empty() || is_last {
                final_text = resp.text;
                break;
            }

            messages.push(LlmMessage::assistant_with_tools(
                resp.text,
                resp.tool_calls.clone(),
            ));

            for tc in resp.tool_calls {
                let args: serde_json::Value =
                    serde_json::from_str(&tc.arguments_json).unwrap_or_else(|_| serde_json::json!({}));
                let output = match tc.name.as_str() {
                    "search_past_replies" => {
                        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                        let r = args.get("recipient").and_then(|v| v.as_str());
                        self.memory
                            .tool_search_past_replies(q, r, Some(&msg.account_id))
                            .await
                            .map(|v| v.to_string())
                            .unwrap_or_else(|e| format!("error: {e}"))
                    }
                    "writing_style" => {
                        let r = args
                            .get("recipient")
                            .and_then(|v| v.as_str())
                            .unwrap_or(&msg.from.email);
                        self.memory
                            .tool_writing_style(r)
                            .await
                            .map(|v| v.to_string())
                            .unwrap_or_else(|e| format!("error: {e}"))
                    }
                    "search_mailbox" => {
                        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                        self.memory
                            .tool_search_mailbox(q, Some(&msg.account_id))
                            .await
                            .map(|v| v.to_string())
                            .unwrap_or_else(|e| format!("error: {e}"))
                    }
                    other => format!("unknown tool: {other}"),
                };
                messages.push(LlmMessage::tool_result(
                    tc.id,
                    truncate_chars(&output, 8000),
                ));
            }
        }

        Ok(cleaned_reply(
            &final_text,
            Some(&user_name),
            req.has_signature,
        ))
    }

    /// Returns current cache size (useful for diagnostics & tests).
    #[must_use]
    pub fn cached_entries_count(&self) -> u64 {
        self.cache.run_pending_tasks();
        self.cache.entry_count()
    }
}

fn reply_memory_lookup_tools() -> Vec<LlmToolDefinition> {
    vec![
        LlmToolDefinition {
            name: "search_past_replies".to_string(),
            description: "Search the user's past sent replies for similar questions or style examples."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Topic or keywords to look up" },
                    "recipient": { "type": "string", "description": "Optional recipient email" }
                },
                "required": ["query"]
            }),
        },
        LlmToolDefinition {
            name: "writing_style".to_string(),
            description: "Inspect the user's greeting, sign-off, and typical reply length for a recipient."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "recipient": { "type": "string", "description": "Recipient email address" }
                },
                "required": ["recipient"]
            }),
        },
        LlmToolDefinition {
            name: "search_mailbox".to_string(),
            description: "Search local mailbox snippets for dates, prices, or agreements."
                .to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Keywords to search" }
                },
                "required": ["query"]
            }),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use poolb_core::EmailAddress;
    use std::collections::BTreeMap;

    fn test_msg(from: &str, cat: MailCategory) -> Message {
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
            thread_key: "t".into(),
            from: EmailAddress::new(from, None),
            to: vec![],
            cc: vec![],
            bcc: vec![],
            reply_to: vec![],
            subject: "Hello".into(),
            snippet: "Can we meet tomorrow?".into(),
            sanitized_html: None,
            plain_text: None,
            headers: BTreeMap::new(),
            date: 0,
            internal_date: 0,
            size_bytes: 0,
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
            category: cat,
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
    fn auto_suggest_trigger_rules_match_spec() {
        let settings = AppSettings::default();
        assert!(should_auto_suggest(
            &test_msg("alice@acme.io", MailCategory::Primary),
            &settings
        ));
        assert!(should_auto_suggest(
            &test_msg("support@vendor.com", MailCategory::Updates),
            &settings
        ));
        assert!(!should_auto_suggest(
            &test_msg("noreply@vendor.com", MailCategory::Updates),
            &settings
        ));
        assert!(!should_auto_suggest(
            &test_msg("promo@shop.com", MailCategory::Promotions),
            &settings
        ));
    }

    #[test]
    fn parse_suggestion_lines_and_cleaned_reply() {
        let parsed = parse_suggestion_lines(
            "1. \"Yes, Tuesday works great\"\n- Interested, tell me more\n3) Can't make it this week\n4. Extra line ignored",
        );
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].gist, "Yes, Tuesday works great");
        assert_eq!(parsed[1].gist, "Interested, tell me more");
        assert_eq!(parsed[2].gist, "Can't make it this week");

        let cleaned = cleaned_reply(
            "Subject: Re: Hello\n\nHi Alice,\n\nSounds good!\n[Insert link]\n\nBest,\nAlex",
            Some("Alex Rivera"),
            true,
        );
        assert!(!cleaned.contains("Subject:"));
        assert!(!cleaned.contains("[Insert link]"));
        assert!(!cleaned.ends_with("Alex"));
        assert!(cleaned.ends_with("Best,"));
    }
}
