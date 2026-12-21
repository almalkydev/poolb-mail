//! Inline Ask AI Compose & Reading Assistant (`InlineAiEngine` + `MessageSummarizer`):
//! - Freeform compose / revise with `ReplyMemory` style injection & post-processing cleanup.
//! - All 5 one-click `RewriteStyle`s (`MyVoice`, `Shorter`, `Friendlier`, `Formal`, `Proofread`).
//! - Single-email & thread summarizer cached in a bounded 2,000-entry FIFO store + `MailStore`.
//! - Unread Inbox Digest (`catch_up_unread`).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use poolb_core::ipc::{AiRewriteRequest, AiSummarizeRequest};
use poolb_core::{
    AccountId, AccountStore, MailStore, MailboxRole,
    PoolbError, PoolbResult, RewriteStyle, SettingsStore, ThreadListQuery,
};

use crate::memory::ReplyMemoryEngine;
use crate::providers::{LlmMessage, LlmRequest, LlmRouter, LlmStreamDelta, ToolChoice};
use crate::shield::{extract_readable_body, is_message_otp_shielded, truncate_chars};
use crate::suggest::cleaned_reply;

/// Maximum cached summaries retained in FIFO order (`spec-ai.md` Section 6.2).
pub const MAX_SUMMARY_CACHE_ENTRIES: usize = 2000;
const MAX_SUMMARY_BODY_CHARS: usize = 8000;
const SUMMARY_CACHE_KV_KEY: &str = "ai_summary_cache_v1";

/// Bounded 2,000-entry FIFO summary cache (in-memory + optional KV persistence).
#[derive(Debug, Default)]
struct SummaryFifoCache {
    order: VecDeque<String>,
    map: HashMap<String, String>,
}

impl SummaryFifoCache {
    fn get(&self, key: &str) -> Option<&String> {
        self.map.get(key)
    }

    fn insert(&mut self, key: String, summary: String) {
        if let Some(existing) = self.map.get_mut(&key) {
            *existing = summary;
            return;
        }
        if self.order.len() >= MAX_SUMMARY_CACHE_ENTRIES
            && let Some(oldest) = self.order.pop_front()
        {
            self.map.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, summary);
    }

    fn len(&self) -> usize {
        self.map.len()
    }
}

/// Returns the exact rewrite instruction fragment for each of the 5 `RewriteStyle`s.
#[must_use]
pub const fn rewrite_style_instruction(style: RewriteStyle) -> &'static str {
    match style {
        RewriteStyle::MyVoice => {
            "so it sounds like the person wrote it: their usual greeting, sign-off, length and way of putting things"
        }
        RewriteStyle::Shorter => {
            "to be shorter and more direct, keeping every point that matters"
        }
        RewriteStyle::Friendlier => "to sound warmer and friendlier, without getting longer",
        RewriteStyle::Formal => "to sound more formal and professional",
        RewriteStyle::Proofread => {
            "with spelling, grammar and punctuation fixed, changing nothing else"
        }
    }
}

/// Inline Compose AI assistant (freeform write/revise + 5 rewrite styles) and `MessageSummarizer`.
pub struct InlineAiEngine {
    router: Arc<LlmRouter>,
    mail_store: Arc<dyn MailStore>,
    account_store: Arc<dyn AccountStore>,
    settings_store: Arc<dyn SettingsStore>,
    memory: Arc<ReplyMemoryEngine>,
    summary_cache: Mutex<SummaryFifoCache>,
}

impl InlineAiEngine {
    #[must_use]
    pub fn new(
        router: Arc<LlmRouter>,
        mail_store: Arc<dyn MailStore>,
        account_store: Arc<dyn AccountStore>,
        settings_store: Arc<dyn SettingsStore>,
        memory: Arc<ReplyMemoryEngine>,
    ) -> Self {
        Self {
            router,
            mail_store,
            account_store,
            settings_store,
            memory,
            summary_cache: Mutex::new(SummaryFifoCache::default()),
        }
    }

    /// Rewrites an email draft using one of the 5 `RewriteStyle`s.
    /// Note: `RewriteStyle::Proofread` deliberately skips `ReplyMemory` (pure copy-edit).
    pub async fn rewrite(
        &self,
        req: &AiRewriteRequest,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        if req.text.trim().is_empty() {
            return Err(PoolbError::InvalidInput(
                "Cannot rewrite empty text".to_string(),
            ));
        }

        let settings = self.settings_store.load_settings().await?;
        let resolved = self.router.resolve_provider(&settings, None, None).await?;

        let user_name = if let Some(ref aid) = req.account_id {
            self.account_store
                .get_account(aid)
                .await?
                .map(|a| a.display_name)
                .filter(|n| !n.trim().is_empty())
        } else {
            None
        };

        let style_fragment = rewrite_style_instruction(req.style);
        let mut system = format!(
            "You rewrite email drafts. Rewrite the draft {style_fragment}. \
             Output ONLY the rewritten email body: no Subject: line, no commentary, no quotation marks, \
             and no bracketed placeholders. Preserve all facts, names, dates, numbers, and the original language."
        );

        if req.has_signature && req.style == RewriteStyle::MyVoice {
            system.push_str(
                " The person has a signature that will be appended automatically, so end with a sign-off word only and omit their name after it.",
            );
        }

        if req.style.uses_reply_memory()
            && settings.ai_memory.enabled
            && let Some(notes) = self
                .memory
                .writing_notes(
                    &req.text,
                    req.recipient_email.as_deref(),
                    req.account_id.as_ref(),
                    &settings,
                )
                .await?
        {
            system.push_str(&notes);
        }

        let llm_req = LlmRequest {
            system: Some(system),
            messages: vec![LlmMessage::user(req.text.clone())],
            tools: Vec::new(),
            tool_choice: ToolChoice::None,
            max_tokens: Some(1500),
            temperature: Some(if req.style == RewriteStyle::Proofread {
                0.1
            } else {
                0.4
            }),
            round: 0,
        };

        let resp = self
            .router
            .stream_chat(&resolved, &llm_req, delta_tx, None, cancel)
            .await?;

        Ok(cleaned_reply(
            &resp.text,
            user_name.as_deref(),
            req.has_signature && req.style == RewriteStyle::MyVoice,
        ))
    }

    /// Freeform compose or revise for a brand-new email (not tied to an incoming message).
    #[allow(clippy::too_many_arguments)]
    pub async fn compose_freeform(
        &self,
        instruction: &str,
        existing_draft: Option<&str>,
        account_id: Option<&AccountId>,
        recipient_email: Option<&str>,
        has_signature: bool,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        if instruction.trim().is_empty() {
            return Err(PoolbError::InvalidInput(
                "Compose instruction cannot be empty".to_string(),
            ));
        }
        let settings = self.settings_store.load_settings().await?;
        let resolved = self.router.resolve_provider(&settings, None, None).await?;

        let user_name = if let Some(aid) = account_id {
            self.account_store
                .get_account(aid)
                .await?
                .map(|a| a.display_name)
                .filter(|n| !n.trim().is_empty())
        } else {
            None
        };

        let name_label = user_name.as_deref().unwrap_or("the user");
        let mut system = format!(
            "You write emails for {name_label}. Write only the body of the email, ready to send: \
             no Subject: line, no commentary, and no bracketed placeholders like [Name] or [Date]. \
             Never invent facts, dates, or commitments not given in the instruction."
        );
        if has_signature {
            system.push_str(
                " End with a sign-off word only and omit their name after it (a signature is appended automatically).",
            );
        }

        if settings.ai_memory.enabled
            && let Some(notes) = self
                .memory
                .writing_notes(instruction, recipient_email, account_id, &settings)
                .await?
        {
            system.push_str(&notes);
        }

        let prompt = match existing_draft.filter(|d| !d.trim().is_empty()) {
            Some(draft) => format!(
                "Existing draft (preserve facts not asked to change):\n{draft}\n\n---\n\nInstruction: {instruction}"
            ),
            None => instruction.to_string(),
        };

        let llm_req = LlmRequest {
            system: Some(system),
            messages: vec![LlmMessage::user(prompt)],
            tools: Vec::new(),
            tool_choice: ToolChoice::None,
            max_tokens: Some(1500),
            temperature: Some(0.5),
            round: 0,
        };

        let resp = self
            .router
            .stream_chat(&resolved, &llm_req, delta_tx, None, cancel)
            .await?;

        Ok(cleaned_reply(
            &resp.text,
            user_name.as_deref(),
            has_signature,
        ))
    }

    /// Summarizes a single email or an entire thread, caching up to 2,000 entries FIFO
    /// and persisting per-message summaries via `MailStore::set_message_ai_summary`.
    pub async fn summarize(
        &self,
        req: &AiSummarizeRequest,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        let settings = self.settings_store.load_settings().await?;
        let reply_lang = if settings.general.language.trim().is_empty() {
            "en"
        } else {
            settings.general.language.as_str()
        };

        if let Some(ref message_id) = req.message_id {
            let msg = self
                .mail_store
                .get_message(message_id)
                .await?
                .ok_or_else(|| PoolbError::NotFound(format!("message {message_id}")))?;

            if is_message_otp_shielded(&msg) {
                return Err(PoolbError::PermissionDenied(
                    "Sign-in and verification emails are shielded from AI.".to_string(),
                ));
            }

            let cache_key = format!("msg:{}", msg.id);
            if !req.force_refresh {
                if let Ok(guard) = self.summary_cache.lock()
                    && let Some(hit) = guard.get(&cache_key)
                {
                    return Ok(hit.clone());
                }
                if let Some(existing) = &msg.ai_summary
                    && !existing.trim().is_empty()
                {
                    if let Ok(mut guard) = self.summary_cache.lock() {
                        guard.insert(cache_key, existing.clone());
                    }
                    return Ok(existing.clone());
                }
            }

            let body = extract_readable_body(&msg, MAX_SUMMARY_BODY_CHARS);
            let system = format!(
                "You summarise emails for the person who received them. \
                 Write two or three short, plain sentences: what the email is about, and anything they're asked to do, \
                 with dates or amounts if there are any. Don't add a heading or introduction, and don't mention that it's a summary. \
                 Write in {reply_lang}, whatever language the email is in."
            );
            let prompt = format!(
                "Subject: {}\nFrom: {}\n\n{}",
                msg.subject,
                msg.from.display(),
                body
            );

            let resolved = self.router.resolve_provider(&settings, None, None).await?;
            let llm_req = LlmRequest {
                system: Some(system),
                messages: vec![LlmMessage::user(prompt)],
                tools: Vec::new(),
                tool_choice: ToolChoice::None,
                max_tokens: Some(400),
                temperature: Some(0.2),
                round: 0,
            };

            let resp = self
                .router
                .stream_chat(&resolved, &llm_req, delta_tx, None, cancel)
                .await?;
            let summary = resp.text.trim().to_string();

            if !summary.is_empty() {
                let _ = self
                    .mail_store
                    .set_message_ai_summary(&msg.id, &summary)
                    .await;
                self.cache_summary(cache_key, summary.clone()).await;
            }
            return Ok(summary);
        }

        if let Some(ref thread_id) = req.thread_id {
            let cache_key = format!("thread:{thread_id}");
            if !req.force_refresh
                && let Ok(guard) = self.summary_cache.lock()
                && let Some(hit) = guard.get(&cache_key)
            {
                return Ok(hit.clone());
            }

            let messages = self.mail_store.get_thread_messages(thread_id).await?;
            let visible: Vec<_> = messages
                .into_iter()
                .filter(|m| !is_message_otp_shielded(m))
                .collect();
            if visible.is_empty() {
                return Err(PoolbError::NotFound(format!(
                    "no visible messages in thread {thread_id}"
                )));
            }

            let mut thread_text = String::new();
            for m in visible.iter().rev().take(15).rev() {
                let body = extract_readable_body(m, 2000);
                thread_text.push_str(&format!(
                    "From: {}\nSubject: {}\n{}\n---\n",
                    m.from.display(),
                    m.subject,
                    body
                ));
            }
            let thread_text = truncate_chars(&thread_text, MAX_SUMMARY_BODY_CHARS).to_string();

            let system = format!(
                "You summarise email threads for the person who received them. \
                 Write two to four short, plain sentences covering the main topic, decisions made, and any pending actions with dates or amounts. \
                 Don't add a heading or introduction, and don't mention that it's a summary. \
                 Write in {reply_lang}, whatever language the thread is in."
            );

            let resolved = self.router.resolve_provider(&settings, None, None).await?;
            let llm_req = LlmRequest {
                system: Some(system),
                messages: vec![LlmMessage::user(thread_text)],
                tools: Vec::new(),
                tool_choice: ToolChoice::None,
                max_tokens: Some(500),
                temperature: Some(0.2),
                round: 0,
            };

            let resp = self
                .router
                .stream_chat(&resolved, &llm_req, delta_tx, None, cancel)
                .await?;
            let summary = resp.text.trim().to_string();
            if !summary.is_empty() {
                self.cache_summary(cache_key, summary.clone()).await;
            }
            return Ok(summary);
        }

        Err(PoolbError::InvalidInput(
            "Either messageId or threadId must be provided to summarize".to_string(),
        ))
    }

    /// Produces a 3–5 sentence Unread Inbox Digest (`MessageSummarizer.CatchUp`).
    pub async fn catch_up_unread(
        &self,
        account_ids: Option<Vec<AccountId>>,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        let settings = self.settings_store.load_settings().await?;
        let reply_lang = if settings.general.language.trim().is_empty() {
            "en"
        } else {
            settings.general.language.as_str()
        };

        let query = ThreadListQuery {
            account_ids,
            mailbox_role: Some(MailboxRole::Inbox),
            unread_only: true,
            limit: 40,
            ..ThreadListQuery::default()
        };
        let page = self.mail_store.list_threads(&query).await?;
        let mut digest_input = String::new();
        let mut included = 0usize;
        for t in page.items {
            if crate::shield::is_sign_in_or_otp_email(&t.subject, &t.snippet) {
                continue;
            }
            included += 1;
            digest_input.push_str(&format!(
                "{}. From: {} | Category: {:?} | Subject: {} | Preview: {}\n",
                included,
                t.last_sender.display(),
                t.category,
                t.subject,
                truncate_chars(&t.snippet, 200)
            ));
        }

        if included == 0 {
            return Ok("You have no unread emails in your inbox.".to_string());
        }

        let system = format!(
            "You catch someone up on the unread emails in their inbox. \
             Write three to five short, plain sentences: first what needs them (questions to answer, things to do, with dates), \
             then the rest in a few words, grouping newsletters, notifications and receipts together. \
             Name people by their first names. Don't add a heading or introduction, and don't list every email. \
             Write in {reply_lang}, whatever language the emails are in."
        );

        let resolved = self.router.resolve_provider(&settings, None, None).await?;
        let llm_req = LlmRequest {
            system: Some(system),
            messages: vec![LlmMessage::user(digest_input)],
            tools: Vec::new(),
            tool_choice: ToolChoice::None,
            max_tokens: Some(600),
            temperature: Some(0.3),
            round: 0,
        };

        let resp = self
            .router
            .stream_chat(&resolved, &llm_req, delta_tx, None, cancel)
            .await?;
        Ok(resp.text.trim().to_string())
    }

    async fn cache_summary(&self, key: String, summary: String) {
        let snapshot = {
            let Ok(mut guard) = self.summary_cache.lock() else {
                return;
            };
            guard.insert(key, summary);
            serde_json::to_string(&guard.map).ok()
        };
        if let Some(json_val) = snapshot {
            let _ = self
                .settings_store
                .set_kv(SUMMARY_CACHE_KV_KEY, &json_val)
                .await;
        }
    }

    /// Returns number of summaries currently cached in memory (max 2,000 FIFO).
    #[must_use]
    pub fn cached_summary_count(&self) -> usize {
        self.summary_cache.lock().map_or(0, |g| g.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_fifo_cache_evicts_at_2000() {
        let mut cache = SummaryFifoCache::default();
        for i in 0..(MAX_SUMMARY_CACHE_ENTRIES + 5) {
            cache.insert(format!("k{i}"), format!("summary {i}"));
        }
        assert_eq!(cache.len(), MAX_SUMMARY_CACHE_ENTRIES);
        assert!(cache.get("k0").is_none());
        assert!(cache.get("k4").is_none());
        assert_eq!(cache.get("k5").map(String::as_str), Some("summary 5"));
    }

    #[test]
    fn all_5_rewrite_styles_have_distinct_instructions() {
        let mut seen = std::collections::HashSet::new();
        for style in RewriteStyle::all() {
            let frag = rewrite_style_instruction(style);
            assert!(!frag.is_empty());
            assert!(seen.insert(frag));
        }
        assert!(!RewriteStyle::Proofread.uses_reply_memory());
        assert!(RewriteStyle::MyVoice.uses_reply_memory());
    }
}
