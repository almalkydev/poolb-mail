//! `poolb-ai` — Multi-provider streaming LLM router, local CLI ACP adapter, Ask AI chat
//! orchestrator, Auto-Suggest Replies, on-device TF-IDF Reply Memory, 2-tier Email Classifier,
//! Inline Compose & Summarizer, and Offline-first Translation Engine for **Poolb Mail**.

pub mod chat;
pub mod classifier;
pub mod inline;
pub mod memory;
pub mod providers;
pub mod shield;
pub mod suggest;
pub mod tools;
pub mod translate;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use secrecy::SecretString;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use poolb_core::ipc::{
    AiApprovalDecisionRequest, AiChatSendRequest, AiExpandReplyRequest, AiProviderInfoResponse,
    AiRewriteRequest, AiSuggestRepliesRequest, AiSummarizeRequest, RuleAuthorRequest,
    SaveAiApiKeyRequest, TranslateMessageRequest,
};
use poolb_core::{
    AccountId, AccountStore, AiApprovalRequest, AiChatSession, AiModelInfo, AiProviderKind,
    AiProviderStatus, CalendarStore, EventBus, LanguagePack, MailCategory, MailRule, MailStore,
    MemoryStore, Message, MessageId, PoolbResult, ReplySuggestion, SecretHint, SecretScope,
    SecretVault, SettingsStore, TranslationResult, WritingStyleProfile,
};

use crate::chat::ChatOrchestrator;
use crate::classifier::EmailClassifier;
use crate::inline::InlineAiEngine;
use crate::memory::ReplyMemoryEngine;
use crate::providers::{LlmRouter, LlmStreamDelta, normalize_custom_url};
use crate::suggest::AutoSuggestEngine;
use crate::tools::{AiToolbox, ApprovalHub};
use crate::translate::TranslationService;

/// Hexagonal trait dependencies required to construct [`AiEngine`].
#[derive(Clone)]
pub struct AiEngineDeps {
    pub mail_store: Arc<dyn MailStore>,
    pub account_store: Arc<dyn AccountStore>,
    pub calendar_store: Arc<dyn CalendarStore>,
    pub memory_store: Arc<dyn MemoryStore>,
    pub settings_store: Arc<dyn SettingsStore>,
    pub secrets: Arc<dyn SecretVault>,
    pub event_bus: Arc<dyn EventBus>,
    pub translation_models_dir: Option<PathBuf>,
}

/// High-level facade wiring all Poolb Mail AI subsystems cleanly for `builder-desktop` and `poolb-mcp`.
pub struct AiEngine {
    router: Arc<LlmRouter>,
    approvals: Arc<ApprovalHub>,
    chat: Arc<ChatOrchestrator>,
    suggest: Arc<AutoSuggestEngine>,
    memory: Arc<ReplyMemoryEngine>,
    classifier: Arc<EmailClassifier>,
    inline: Arc<InlineAiEngine>,
    translator: Arc<TranslationService>,
    settings_store: Arc<dyn SettingsStore>,
    secrets: Arc<dyn SecretVault>,
}

impl AiEngine {
    /// Constructs a production [`AiEngine`] with a default HTTP/2 `LlmRouter`.
    pub fn new(deps: AiEngineDeps) -> PoolbResult<Self> {
        let router = Arc::new(LlmRouter::new(deps.secrets.clone())?);
        Ok(Self::with_router(deps, router))
    }

    /// Constructs an [`AiEngine`] using a custom-configured [`LlmRouter`] (e.g. for mock tests).
    #[must_use]
    pub fn with_router(deps: AiEngineDeps, router: Arc<LlmRouter>) -> Self {
        let approvals = Arc::new(ApprovalHub::new());
        let toolbox = Arc::new(AiToolbox::new(
            deps.mail_store.clone(),
            deps.account_store.clone(),
            deps.calendar_store.clone(),
            deps.settings_store.clone(),
            deps.event_bus.clone(),
            approvals.clone(),
        ));
        let memory = Arc::new(ReplyMemoryEngine::new(
            deps.mail_store.clone(),
            deps.memory_store.clone(),
            deps.settings_store.clone(),
        ));
        let chat = Arc::new(ChatOrchestrator::new(
            router.clone(),
            toolbox,
            deps.mail_store.clone(),
            deps.memory_store.clone(),
            deps.settings_store.clone(),
            deps.event_bus.clone(),
        ));
        let suggest = Arc::new(AutoSuggestEngine::new(
            router.clone(),
            deps.mail_store.clone(),
            deps.account_store.clone(),
            deps.settings_store.clone(),
            memory.clone(),
        ));
        let classifier = Arc::new(EmailClassifier::new(
            router.clone(),
            deps.mail_store.clone(),
            deps.account_store.clone(),
            deps.settings_store.clone(),
            deps.event_bus.clone(),
        ));
        let inline = Arc::new(InlineAiEngine::new(
            router.clone(),
            deps.mail_store.clone(),
            deps.account_store.clone(),
            deps.settings_store.clone(),
            memory.clone(),
        ));
        let translator = Arc::new(TranslationService::new(
            router.clone(),
            deps.mail_store.clone(),
            deps.settings_store.clone(),
            deps.translation_models_dir,
        ));

        Self {
            router,
            approvals,
            chat,
            suggest,
            memory,
            classifier,
            inline,
            translator,
            settings_store: deps.settings_store,
            secrets: deps.secrets,
        }
    }

    // -----------------------------------------------------------------------
    // Provider Management & "Set Up Free AI"
    // -----------------------------------------------------------------------

    /// Lists all 11 built-in AI providers with their live readiness status and masked key hint.
    pub async fn list_providers(&self) -> PoolbResult<Vec<AiProviderInfoResponse>> {
        let settings = self.settings_store.load_settings().await?;
        let mut out = Vec::with_capacity(AiProviderKind::all().len());

        for provider in AiProviderKind::all() {
            let status = self.router.provider_status(provider, &settings).await?;
            let key_hint = if provider.uses_api_key() {
                let raw = self.router.read_api_key(provider).await?;
                match raw {
                    Some(sec) => SecretHint::from_secret(secrecy::ExposeSecret::expose_secret(&sec)),
                    None => SecretHint::unconfigured(),
                }
            } else {
                SecretHint::unconfigured()
            };
            let active_model = settings
                .ai
                .selected_models
                .get(provider.raw_key())
                .cloned()
                .unwrap_or_else(|| provider.default_model().to_string());

            out.push(AiProviderInfoResponse {
                provider,
                display_name: provider.display_name().to_string(),
                uses_api_key: provider.uses_api_key(),
                sees_images: provider.sees_images(),
                status,
                key_hint,
                active_model,
                models: Vec::new(),
                error: None,
            });
        }

        Ok(out)
    }

    /// Validates (when `validate_live == true`) and saves an AI API key into `SecretVault`.
    pub async fn save_api_key(
        &self,
        req: SaveAiApiKeyRequest,
    ) -> PoolbResult<AiProviderInfoResponse> {
        let trimmed = req.api_key.trim().to_string();
        let secret = SecretString::from(trimmed.clone());

        let normalized_custom = req
            .custom_base_url
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(normalize_custom_url);

        let discovered_models = if req.validate_live {
            if req.provider == AiProviderKind::Gemini {
                self.router.validate_gemini_key(&trimmed).await?
            } else {
                self.router
                    .discover_models(
                        req.provider,
                        normalized_custom.as_deref(),
                        (!trimmed.is_empty()).then_some(&secret),
                        true,
                    )
                    .await?
            }
        } else {
            Vec::new()
        };

        if !trimmed.is_empty() {
            self.secrets
                .set_secret(&SecretScope::AiApiKey, req.provider.raw_key(), secret)
                .await?;
        }

        let mut settings = self.settings_store.load_settings().await?;
        settings.ai.active_provider = req.provider;
        if req.provider == AiProviderKind::Custom {
            if let Some(url) = normalized_custom {
                settings.ai.custom_base_url = Some(url);
            }
            if let Some(name) = req.custom_name {
                settings.ai.custom_name = Some(name);
            }
        }
        let active_model = discovered_models
            .first()
            .map(|m| m.id.clone())
            .unwrap_or_else(|| req.provider.default_model().to_string());
        if !active_model.is_empty() {
            settings
                .ai
                .selected_models
                .insert(req.provider.raw_key().to_string(), active_model.clone());
        }
        self.settings_store.save_settings(&settings).await?;

        Ok(AiProviderInfoResponse {
            provider: req.provider,
            display_name: req.provider.display_name().to_string(),
            uses_api_key: req.provider.uses_api_key(),
            sees_images: req.provider.sees_images(),
            status: AiProviderStatus::Ready,
            key_hint: SecretHint::from_secret(&trimmed),
            active_model,
            models: discovered_models,
            error: None,
        })
    }

    /// Removes a stored AI API key from `SecretVault`.
    pub async fn delete_api_key(&self, provider: AiProviderKind) -> PoolbResult<()> {
        self.secrets
            .delete_secret(&SecretScope::AiApiKey, provider.raw_key())
            .await
    }

    /// "Set Up Free AI" live Gemini API key validator.
    pub async fn validate_gemini_free_key(&self, api_key: &str) -> PoolbResult<Vec<AiModelInfo>> {
        self.router.validate_gemini_key(api_key).await
    }

    /// Discovers models for any provider (with 6-hour catalog cache).
    pub async fn discover_models(
        &self,
        provider: AiProviderKind,
        base_url_override: Option<&str>,
        force_refresh: bool,
    ) -> PoolbResult<Vec<AiModelInfo>> {
        self.router
            .discover_models(provider, base_url_override, None, force_refresh)
            .await
    }

    // -----------------------------------------------------------------------
    // Ask AI Chat & Human-in-the-Loop Approvals
    // -----------------------------------------------------------------------

    pub async fn send_chat(
        &self,
        req: AiChatSendRequest,
        cancel: CancellationToken,
    ) -> PoolbResult<AiChatSession> {
        self.chat.send_message(req, cancel).await
    }

    pub fn resolve_approval(&self, req: AiApprovalDecisionRequest) -> PoolbResult<()> {
        self.approvals.resolve(req)
    }

    #[must_use]
    pub fn pending_approvals(&self) -> Vec<AiApprovalRequest> {
        self.approvals.list_pending()
    }

    // -----------------------------------------------------------------------
    // Auto-Suggest Replies, Inline Compose & Summarizer
    // -----------------------------------------------------------------------

    pub async fn suggest_replies(
        &self,
        req: &AiSuggestRepliesRequest,
        cancel: &CancellationToken,
    ) -> PoolbResult<Vec<ReplySuggestion>> {
        self.suggest.suggest_replies(req, cancel).await
    }

    pub async fn expand_reply(
        &self,
        req: &AiExpandReplyRequest,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        if req.reply_mode == poolb_core::ReplyMode::New
            || req.message_id.trim().is_empty()
            || req.message_id == "new"
        {
            return self
                .inline
                .compose_freeform(
                    &req.instruction,
                    req.existing_draft.as_deref(),
                    None,
                    None,
                    req.has_signature,
                    delta_tx,
                    cancel,
                )
                .await;
        }
        self.suggest.expand_reply(req, delta_tx, cancel).await
    }

    pub async fn rewrite_text(
        &self,
        req: &AiRewriteRequest,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        self.inline.rewrite(req, delta_tx, cancel).await
    }

    pub async fn summarize(
        &self,
        req: &AiSummarizeRequest,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        self.inline.summarize(req, delta_tx, cancel).await
    }

    pub async fn catch_up_unread(
        &self,
        account_ids: Option<Vec<AccountId>>,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        cancel: &CancellationToken,
    ) -> PoolbResult<String> {
        self.inline
            .catch_up_unread(account_ids, delta_tx, cancel)
            .await
    }

    // -----------------------------------------------------------------------
    // Classifier & AI Rule Writer
    // -----------------------------------------------------------------------

    #[must_use]
    pub fn classify_message_local(&self, msg: &Message) -> MailCategory {
        self.classifier.classify_local(msg)
    }

    pub async fn classify_triage_batch(
        &self,
        messages: &[Message],
        cancel: &CancellationToken,
    ) -> PoolbResult<HashMap<MessageId, String>> {
        self.classifier.classify_triage_batch(messages, cancel).await
    }

    pub async fn judge_ai_rule(
        &self,
        condition_desc: &str,
        messages: &[Message],
        cancel: &CancellationToken,
    ) -> PoolbResult<Vec<bool>> {
        self.classifier
            .judge_ai_rule(condition_desc, messages, cancel)
            .await
    }

    pub async fn author_rule(
        &self,
        req: &RuleAuthorRequest,
        cancel: &CancellationToken,
    ) -> PoolbResult<MailRule> {
        self.classifier.author_rule(req, cancel).await
    }

    // -----------------------------------------------------------------------
    // Local TF-IDF AI Memory
    // -----------------------------------------------------------------------

    pub async fn index_reply_memory(&self, account_id: Option<&AccountId>) -> PoolbResult<usize> {
        self.memory.index_sent_mail(account_id).await
    }

    pub async fn writing_style_profile(&self) -> PoolbResult<WritingStyleProfile> {
        self.memory.writing_style_profile().await
    }

    pub async fn forget_memory_recipient(&self, email: &str) -> PoolbResult<u64> {
        self.memory.forget_recipient(email).await
    }

    pub async fn allow_memory_recipient(&self, email: &str) -> PoolbResult<()> {
        self.memory.allow_recipient(email).await
    }

    pub async fn forget_all_memory(&self) -> PoolbResult<()> {
        self.memory.forget_all().await
    }

    // -----------------------------------------------------------------------
    // Translation
    // -----------------------------------------------------------------------

    pub async fn translate_message(
        &self,
        req: &TranslateMessageRequest,
        cancel: &CancellationToken,
    ) -> PoolbResult<TranslationResult> {
        self.translator.translate_message(req, cancel).await
    }

    #[must_use]
    pub fn list_language_packs(&self) -> Vec<LanguagePack> {
        self.translator.list_language_packs()
    }

    // -----------------------------------------------------------------------
    // Subsystem Accessors
    // -----------------------------------------------------------------------

    #[must_use]
    pub fn router(&self) -> &Arc<LlmRouter> {
        &self.router
    }

    #[must_use]
    pub fn approvals(&self) -> &Arc<ApprovalHub> {
        &self.approvals
    }

    #[must_use]
    pub fn memory(&self) -> &Arc<ReplyMemoryEngine> {
        &self.memory
    }

    #[must_use]
    pub fn classifier(&self) -> &Arc<EmailClassifier> {
        &self.classifier
    }

    #[must_use]
    pub fn suggest(&self) -> &Arc<AutoSuggestEngine> {
        &self.suggest
    }

    #[must_use]
    pub fn inline(&self) -> &Arc<InlineAiEngine> {
        &self.inline
    }

    #[must_use]
    pub fn translator(&self) -> &Arc<TranslationService> {
        &self.translator
    }
}
