//! Multi-provider streaming LLM router supporting:
//! - 5 HTTP API providers (`OpenAi`, `Anthropic`, `Gemini`, `Xai`, `Custom` with all 7 presets)
//! - 6 Local CLI ACP providers (`ClaudeCode`, `Codex`, `Antigravity`, `GrokCli`, `Fx`, `OpenCode`)
//! - Gemini 4-model Flash automatic fallback chain
//! - `reasoning_effort` auto-disable cache & Custom toolless fallback
//! - Jittered transient retries, first-token/quiet timeouts, and 6-hour model catalog cache.

pub mod acp;
pub mod anthropic;
pub mod openai;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Once};
use std::time::Duration;

use dashmap::DashSet;
use moka::sync::Cache;
use rand::RngExt;
use regex::Regex;
use reqwest::Client;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use url::Url;

use poolb_core::{
    AiModelInfo, AiProviderKind, AiProviderStatus, AppSettings, PoolbError, PoolbResult,
    SecretScope, SecretVault,
};

use self::acp::{AcpToolHandler, acp_provider_status, run_acp_prompt};
use self::anthropic::{fetch_anthropic_models, stream_anthropic};
use self::openai::{fetch_openai_models, stream_openai_compat};

/// Default per-chunk quiet timeout (90 seconds).
pub const DEFAULT_QUIET_TIMEOUT: Duration = Duration::from_secs(90);
/// Default first-token timeout for `-pro` models when fallbacks exist (60 seconds).
pub const DEFAULT_FIRST_TOKEN_PRO_TIMEOUT: Duration = Duration::from_secs(60);
/// Default first-token timeout for standard models when fallbacks exist (15 seconds).
pub const DEFAULT_FIRST_TOKEN_FAST_TIMEOUT: Duration = Duration::from_secs(15);

static RING_INIT: Once = Once::new();

/// Ensures `rustls` uses the audited `ring` crypto provider (zero `aws-lc-rs`).
#[allow(deprecated)]
pub fn ensure_rustls_ring_provider() {
    RING_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Role of a message in a provider-neutral LLM conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmRole {
    System,
    User,
    Assistant,
    Tool,
}

/// Base64-encoded image attachment for vision-capable API providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmImage {
    pub media_type: String,
    pub base64_data: String,
}

/// Tool call emitted by an LLM (including optional Gemini `extra_content` thought signatures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_content: Option<Value>,
}

/// Single conversation message passed to an LLM provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: LlmRole,
    pub content: String,
    #[serde(default)]
    pub images: Vec<LlmImage>,
    #[serde(default)]
    pub tool_calls: Vec<LlmToolCall>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
}

impl LlmMessage {
    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::User,
            content: content.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    #[must_use]
    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::Assistant,
            content: content.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }

    #[must_use]
    pub fn assistant_with_tools(content: impl Into<String>, tool_calls: Vec<LlmToolCall>) -> Self {
        Self {
            role: LlmRole::Assistant,
            content: content.into(),
            images: Vec::new(),
            tool_calls,
            tool_call_id: None,
        }
    }

    #[must_use]
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::Tool,
            content: content.into(),
            images: Vec::new(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
        }
    }
}

/// JSON Schema tool definition passed to LLM providers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// Tool choice constraint for an LLM turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolChoice {
    #[default]
    Auto,
    None,
}

/// Provider-neutral LLM generation request.
#[derive(Debug, Clone, Default)]
pub struct LlmRequest {
    pub system: Option<String>,
    pub messages: Vec<LlmMessage>,
    pub tools: Vec<LlmToolDefinition>,
    pub tool_choice: ToolChoice,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
    pub round: usize,
}

/// Streaming token/tool/usage event emitted while an LLM responds.
#[derive(Debug, Clone)]
pub enum LlmStreamDelta {
    Text(String),
    ToolCall(LlmToolCall),
    Usage {
        input_tokens: u32,
        output_tokens: u32,
    },
    Done,
}

/// Completed LLM turn output.
#[derive(Debug, Clone, Default)]
pub struct LlmResponse {
    pub text: String,
    pub tool_calls: Vec<LlmToolCall>,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub model_used: String,
}

/// Resolved target provider & endpoint configuration for a single call.
#[derive(Debug, Clone)]
pub struct ResolvedProvider {
    pub provider: AiProviderKind,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<SecretString>,
    pub gemini_fallback_enabled: bool,
}

/// Internal typed provider failure used by retry & Gemini failover state machines.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("HTTP {status}: {message}")]
    Http { status: u16, message: String },
    #[error("network error: {0}")]
    Network(String),
    #[error("timeout: {0}")]
    Timeout(String),
    #[error("provider not running: {0}")]
    NotRunning(String),
    #[error("provider not installed: {0}")]
    NotInstalled(String),
    #[error("provider signed out: {0}")]
    SignedOut(String),
    #[error("operation cancelled")]
    Cancelled,
    #[error("internal provider error: {0}")]
    Internal(String),
}

impl ProviderError {
    #[must_use]
    pub fn is_key_refused(&self) -> bool {
        if let Self::Http { status, message } = self {
            if *status == 401 {
                return true;
            }
            let lower = message.to_ascii_lowercase();
            let mentions_key = lower.contains("api key") || lower.contains("api_key");
            let refused = lower.contains("not valid")
                || lower.contains("invalid")
                || lower.contains("expired")
                || lower.contains("blocked")
                || lower.contains("leaked")
                || lower.contains("revoked")
                || lower.contains("suspended")
                || lower.contains("denied");
            return mentions_key && refused;
        }
        false
    }

    #[must_use]
    pub fn is_model_busy(&self) -> bool {
        if self.is_key_refused() {
            return false;
        }
        match self {
            Self::Timeout(_) => true,
            Self::Http { status, .. } => {
                matches!(*status, 404 | 408 | 429 | 500 | 502 | 503 | 504 | 529)
            }
            _ => false,
        }
    }

    #[must_use]
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Timeout(_) | Self::Network(_) => true,
            Self::Http { status, message } => {
                if matches!(*status, 408 | 500 | 502 | 503 | 504 | 529) {
                    return true;
                }
                if *status == 429 {
                    let lower = message.to_ascii_lowercase();
                    return !(lower.contains("quota")
                        || lower.contains("credit")
                        || lower.contains("billing")
                        || lower.contains("balance"));
                }
                false
            }
            Self::NotRunning(_)
            | Self::NotInstalled(_)
            | Self::SignedOut(_)
            | Self::Cancelled
            | Self::Internal(_) => false,
        }
    }

    #[must_use]
    pub fn into_poolb_error(self) -> PoolbError {
        match self {
            Self::Cancelled => PoolbError::Cancelled,
            Self::Timeout(m) => PoolbError::Timeout(m),
            Self::NotRunning(m) | Self::Network(m) => PoolbError::Network(m),
            Self::SignedOut(m) => PoolbError::Unauthorized(m),
            Self::NotInstalled(m) => PoolbError::NotFound(m),
            Self::Http { status: 401 | 403, message } => PoolbError::Unauthorized(message),
            Self::Http { status: 429, message } => PoolbError::RateLimited(message),
            Self::Http { status, message } => {
                PoolbError::AiProvider(format!("HTTP {status}: {message}"))
            }
            Self::Internal(m) => PoolbError::Internal(m),
        }
    }
}

/// Timeout & retry configuration (overridable in unit tests for instant deterministic runs).
#[derive(Debug, Clone, Copy)]
pub struct RouterTimeouts {
    pub first_token_pro: Duration,
    pub first_token_fast: Duration,
    pub quiet_limit: Duration,
    pub retry_base_ms: u64,
    pub max_attempts: usize,
}

impl Default for RouterTimeouts {
    fn default() -> Self {
        Self {
            first_token_pro: DEFAULT_FIRST_TOKEN_PRO_TIMEOUT,
            first_token_fast: DEFAULT_FIRST_TOKEN_FAST_TIMEOUT,
            quiet_limit: DEFAULT_QUIET_TIMEOUT,
            retry_base_ms: 800,
            max_attempts: 3,
        }
    }
}

/// Shared multi-provider streaming LLM router.
pub struct LlmRouter {
    client: Client,
    secrets: Arc<dyn SecretVault>,
    model_catalog_cache: Cache<String, Vec<AiModelInfo>>,
    reasoning_off_models: DashSet<String>,
    base_url_overrides: HashMap<AiProviderKind, String>,
    timeouts: RouterTimeouts,
}

impl LlmRouter {
    /// Creates a production `LlmRouter` with a shared HTTP/2 `reqwest` (`rustls` + `ring`) client.
    pub fn new(secrets: Arc<dyn SecretVault>) -> PoolbResult<Self> {
        ensure_rustls_ring_provider();

        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(90))
            .tcp_keepalive(Duration::from_secs(30))
            .http2_adaptive_window(true)
            .user_agent(format!("PoolbMail/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| PoolbError::Internal(format!("failed to build HTTP client: {e}")))?;

        let model_catalog_cache = Cache::builder()
            .max_capacity(64)
            .time_to_live(Duration::from_secs(6 * 3600))
            .build();

        Ok(Self {
            client,
            secrets,
            model_catalog_cache,
            reasoning_off_models: DashSet::new(),
            base_url_overrides: HashMap::new(),
            timeouts: RouterTimeouts::default(),
        })
    }

    /// Overrides the base URL for a specific provider (useful for mock Axum integration tests).
    #[must_use]
    pub fn with_base_url_override(
        mut self,
        provider: AiProviderKind,
        base_url: impl Into<String>,
    ) -> Self {
        self.base_url_overrides.insert(provider, base_url.into());
        self
    }

    /// Overrides router timeouts & retry timings (useful for fast deterministic tests).
    #[must_use]
    pub fn with_timeouts(mut self, timeouts: RouterTimeouts) -> Self {
        self.timeouts = timeouts;
        self
    }

    /// Exposes the shared HTTP client.
    #[must_use]
    pub fn http_client(&self) -> &Client {
        &self.client
    }

    /// Reads an API key exclusively from `SecretVault` (`PoolbMail/ai-key/<provider>` or
    /// `PoolbMail/ai/<provider>`). Zero hardcoded keys exist anywhere in Poolb Mail.
    pub async fn read_api_key(&self, provider: AiProviderKind) -> PoolbResult<Option<SecretString>> {
        if !provider.uses_api_key() {
            return Ok(None);
        }
        let raw_key = provider.raw_key();
        if let Some(sec) = self
            .secrets
            .get_secret(&SecretScope::AiApiKey, raw_key)
            .await?
        {
            return Ok(Some(sec));
        }
        // Compatibility lookup for `PoolbMail/ai/<provider>` and `"openai"` alias.
        if let Some(sec) = self
            .secrets
            .get_secret(&SecretScope::Custom("ai".to_string()), raw_key)
            .await?
        {
            return Ok(Some(sec));
        }
        if provider == AiProviderKind::OpenAi {
            if let Some(sec) = self
                .secrets
                .get_secret(&SecretScope::AiApiKey, "openai")
                .await?
            {
                return Ok(Some(sec));
            }
            if let Some(sec) = self
                .secrets
                .get_secret(&SecretScope::Custom("ai".to_string()), "openai")
                .await?
            {
                return Ok(Some(sec));
            }
        }
        Ok(None)
    }

    /// Resolves provider, model, base URL, and `SecretVault` API key from `AppSettings`.
    pub async fn resolve_provider(
        &self,
        settings: &AppSettings,
        provider_override: Option<AiProviderKind>,
        model_override: Option<&str>,
    ) -> PoolbResult<ResolvedProvider> {
        let provider = provider_override.unwrap_or(settings.ai.active_provider);

        let model = model_override
            .filter(|m| !m.trim().is_empty())
            .map(ToString::to_string)
            .or_else(|| {
                settings
                    .ai
                    .selected_models
                    .get(provider.raw_key())
                    .filter(|m| !m.trim().is_empty())
                    .cloned()
            })
            .or_else(|| {
                settings
                    .ai_providers
                    .provider_models
                    .get(provider.raw_key())
                    .filter(|m| !m.trim().is_empty())
                    .cloned()
            })
            .or_else(|| {
                if provider == AiProviderKind::Custom {
                    settings
                        .ai
                        .custom_model
                        .clone()
                        .filter(|m| !m.trim().is_empty())
                        .or_else(|| {
                            settings
                                .ai
                                .custom_preset
                                .and_then(|p| p.info().recommended_model)
                        })
                } else {
                    None
                }
            })
            .unwrap_or_else(|| provider.default_model().to_string());

        let base_url = if let Some(overridden) = self.base_url_overrides.get(&provider) {
            Some(normalize_custom_url(overridden))
        } else if provider == AiProviderKind::Custom {
            settings
                .ai
                .custom_base_url
                .as_deref()
                .filter(|u| !u.trim().is_empty())
                .map(normalize_custom_url)
                .or_else(|| {
                    settings
                        .ai
                        .custom_preset
                        .map(|p| normalize_custom_url(&p.info().base_url))
                })
        } else {
            provider.default_base_url().map(ToString::to_string)
        };

        let api_key = self.read_api_key(provider).await?;

        Ok(ResolvedProvider {
            provider,
            model,
            base_url,
            api_key,
            gemini_fallback_enabled: settings.ai_providers.gemini_fallback_enabled,
        })
    }

    /// Validates a Gemini API key live ("Set Up Free AI" flow) by querying `/v1beta/openai/models`.
    pub async fn validate_gemini_key(&self, api_key: &str) -> PoolbResult<Vec<AiModelInfo>> {
        let trimmed = api_key.trim();
        if trimmed.is_empty() {
            return Err(PoolbError::InvalidInput(
                "Gemini API key cannot be empty".to_string(),
            ));
        }
        let secret = SecretString::from(trimmed.to_string());
        let base_url = self
            .base_url_overrides
            .get(&AiProviderKind::Gemini)
            .cloned()
            .unwrap_or_else(|| {
                AiProviderKind::Gemini
                    .default_base_url()
                    .unwrap_or("https://generativelanguage.googleapis.com/v1beta/openai")
                    .to_string()
            });
        let raw = fetch_openai_models(&self.client, &base_url, Some(&secret)).await?;
        let filtered = filter_and_dedup_models(AiProviderKind::Gemini, raw);
        self.model_catalog_cache
            .insert(cache_key(AiProviderKind::Gemini, &base_url), filtered.clone());
        Ok(filtered)
    }

    /// Discovers, filters, deduplicates, and caches models for any provider (6-hour TTL).
    pub async fn discover_models(
        &self,
        provider: AiProviderKind,
        base_url_override: Option<&str>,
        api_key_override: Option<&SecretString>,
        force_refresh: bool,
    ) -> PoolbResult<Vec<AiModelInfo>> {
        if provider.is_subscription_cli() {
            let models = match provider {
                AiProviderKind::ClaudeCode => ["haiku", "sonnet", "opus"]
                    .into_iter()
                    .map(|id| AiModelInfo {
                        id: id.to_string(),
                        display_name: id.to_string(),
                        provider,
                        supports_images: false,
                        supports_tools: true,
                        context_window: None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            return Ok(models);
        }

        let base_url = base_url_override
            .filter(|s| !s.trim().is_empty())
            .map(normalize_custom_url)
            .or_else(|| self.base_url_overrides.get(&provider).cloned())
            .or_else(|| provider.default_base_url().map(ToString::to_string))
            .ok_or_else(|| {
                PoolbError::InvalidInput(format!(
                    "No base URL configured for {}",
                    provider.display_name()
                ))
            })?;

        if provider == AiProviderKind::Custom {
            validate_ai_base_url(&base_url)?;
        }

        let key = cache_key(provider, &base_url);
        if !force_refresh && let Some(cached) = self.model_catalog_cache.get(&key) {
            return Ok(cached);
        }

        let stored_key = if api_key_override.is_none() {
            self.read_api_key(provider).await?
        } else {
            None
        };
        let effective_key = api_key_override.or(stored_key.as_ref());

        let raw = if provider == AiProviderKind::Anthropic {
            let k = effective_key.ok_or_else(|| {
                PoolbError::Unauthorized("Anthropic API key is not configured".to_string())
            })?;
            fetch_anthropic_models(&self.client, &base_url, k).await?
        } else {
            fetch_openai_models(&self.client, &base_url, effective_key).await?
        };

        let models = filter_and_dedup_models(provider, raw);
        self.model_catalog_cache.insert(key, models.clone());
        Ok(models)
    }

    /// Computes the ordered unique fallback model list for a provider (max 4 models for Gemini).
    #[must_use]
    pub fn build_fallback_chain(
        &self,
        provider: AiProviderKind,
        selected_model: &str,
        gemini_fallback_enabled: bool,
    ) -> Vec<String> {
        let primary = if selected_model.trim().is_empty() {
            provider.default_model().to_string()
        } else {
            selected_model.trim().to_string()
        };

        if provider != AiProviderKind::Gemini || !gemini_fallback_enabled {
            return vec![primary];
        }

        let base_url = self
            .base_url_overrides
            .get(&AiProviderKind::Gemini)
            .cloned()
            .unwrap_or_else(|| {
                AiProviderKind::Gemini
                    .default_base_url()
                    .unwrap_or("")
                    .to_string()
            });
        let stable_flash = self
            .model_catalog_cache
            .get(&cache_key(AiProviderKind::Gemini, &base_url))
            .and_then(|models| pick_stable_flash(&models))
            .unwrap_or_else(|| "gemini-2.5-flash".to_string());

        let candidates = [
            primary,
            "gemini-flash-latest".to_string(),
            "gemini-flash-lite-latest".to_string(),
            stable_flash,
        ];

        let mut chain = Vec::with_capacity(4);
        for c in candidates {
            if !c.is_empty() && !chain.iter().any(|existing| existing == &c) {
                chain.push(c);
                if chain.len() == 4 {
                    break;
                }
            }
        }
        chain
    }

    /// Executes a streaming LLM request with full retry, fallback, `reasoning_effort` auto-off,
    /// Custom toolless fallback, and ACP CLI dispatch.
    pub async fn stream_chat(
        &self,
        resolved: &ResolvedProvider,
        request: &LlmRequest,
        delta_tx: Option<&mpsc::UnboundedSender<LlmStreamDelta>>,
        acp_tool_handler: Option<AcpToolHandler>,
        cancel: &CancellationToken,
    ) -> PoolbResult<LlmResponse> {
        if resolved.provider.is_subscription_cli() {
            return run_acp_prompt(
                resolved.provider,
                &resolved.model,
                request,
                acp_tool_handler,
                self.timeouts.quiet_limit,
                delta_tx,
                cancel,
            )
            .await
            .map_err(ProviderError::into_poolb_error);
        }

        let base_url = resolved.base_url.as_deref().ok_or_else(|| {
            PoolbError::InvalidInput(format!(
                "No base URL configured for {}",
                resolved.provider.display_name()
            ))
        })?;

        if resolved.provider == AiProviderKind::Custom {
            validate_ai_base_url(base_url)?;
        }

        if resolved.provider != AiProviderKind::Custom
            && resolved.api_key.is_none()
            && !is_local_url(base_url)
        {
            return Err(PoolbError::Unauthorized(format!(
                "{} API key is not configured. Add your key in Settings -> AI Providers.",
                resolved.provider.display_name()
            )));
        }

        let fallback_chain = self.build_fallback_chain(
            resolved.provider,
            &resolved.model,
            resolved.gemini_fallback_enabled,
        );

        let mut last_err: Option<ProviderError> = None;

        for (model_idx, model_id) in fallback_chain.iter().enumerate() {
            let can_fallback = model_idx + 1 < fallback_chain.len();
            let first_token_timeout = if can_fallback {
                if model_id.contains("-pro") {
                    self.timeouts.first_token_pro
                } else {
                    self.timeouts.first_token_fast
                }
            } else {
                self.timeouts.quiet_limit
            };

            // Disable hidden chain-of-thought thinking tokens by default on fast Gemini Flash
            // models (sets reasoning_effort="none" -> thinkingBudget=0) so replies, rewrites,
            // summaries, and chat respond in ~0.5s instead of stalling 10-20s!
            // If a model rejects `reasoning_effort` with HTTP 400, we cache it in
            // `reasoning_off_models` (meaning: omit reasoning_effort for this model) and retry.
            let is_fast_gemini = resolved.provider == AiProviderKind::Gemini
                && model_id.to_ascii_lowercase().contains("flash");
            let mut send_reasoning_none =
                is_fast_gemini && !self.reasoning_off_models.contains(model_id);
            let mut include_tools = !request.tools.is_empty();
            let mut custom_toolless_retried = false;
            let mut attempt = 0usize;

            loop {
                attempt += 1;
                let result = match resolved.provider {
                    AiProviderKind::Anthropic => {
                        let key = resolved.api_key.as_ref().ok_or_else(|| {
                            PoolbError::Unauthorized(
                                "Anthropic API key is not configured".to_string(),
                            )
                        })?;
                        stream_anthropic(
                            &self.client,
                            base_url,
                            key,
                            model_id,
                            request,
                            first_token_timeout,
                            self.timeouts.quiet_limit,
                            delta_tx,
                            cancel,
                        )
                        .await
                    }
                    _ => {
                        stream_openai_compat(
                            &self.client,
                            resolved.provider,
                            base_url,
                            resolved.api_key.as_ref(),
                            model_id,
                            request,
                            send_reasoning_none,
                            include_tools,
                            first_token_timeout,
                            self.timeouts.quiet_limit,
                            delta_tx,
                            cancel,
                        )
                        .await
                    }
                };

                match result {
                    Ok(resp) => return Ok(resp),
                    Err(err) => {
                        if matches!(err, ProviderError::Cancelled) {
                            return Err(PoolbError::Cancelled);
                        }

                        // If we sent `reasoning_effort: "none"` and got ANY HTTP 400 back,
                        // immediately omit `reasoning_effort`, cache the model, and retry cleanly.
                        if resolved.provider != AiProviderKind::Anthropic
                            && let ProviderError::Http {
                                status: 400,
                                ref message,
                            } = err
                        {
                            if send_reasoning_none {
                                self.reasoning_off_models.insert(model_id.clone());
                                send_reasoning_none = false;
                                continue;
                            } else if message.to_ascii_lowercase().contains("reasoning_effort")
                                && !self.reasoning_off_models.contains(model_id)
                            {
                                self.reasoning_off_models.insert(model_id.clone());
                                send_reasoning_none = true;
                                continue;
                            }
                        }

                        // Custom provider round-0 toolless fallback
                        if resolved.provider == AiProviderKind::Custom
                            && request.round == 0
                            && include_tools
                            && !custom_toolless_retried
                            && let ProviderError::Http { status, .. } = err
                            && matches!(status, 400 | 404 | 405 | 422 | 500 | 501)
                        {
                            include_tools = false;
                            custom_toolless_retried = true;
                            continue;
                        }

                        // Immediate failover on timeout or 429 when fallback models remain
                        let immediate_failover = can_fallback
                            && matches!(
                                err,
                                ProviderError::Timeout(_) | ProviderError::Http { status: 429, .. }
                            );

                        let max_attempts = if can_fallback && err.is_model_busy() {
                            self.timeouts.max_attempts.min(2)
                        } else {
                            self.timeouts.max_attempts
                        };

                        if !immediate_failover && err.is_transient() && attempt < max_attempts {
                            let mult = if attempt == 1 { 1 } else { 3 };
                            let jitter = if self.timeouts.retry_base_ms == 0 {
                                0
                            } else {
                                let lo = self.timeouts.retry_base_ms;
                                let hi = (self.timeouts.retry_base_ms * 3) / 2;
                                rand::rng().random_range(lo..=hi.max(lo)) * mult
                            };
                            if jitter > 0 {
                                tokio::select! {
                                    _ = cancel.cancelled() => return Err(PoolbError::Cancelled),
                                    _ = tokio::time::sleep(Duration::from_millis(jitter)) => {}
                                }
                            }
                            continue;
                        }

                        let should_failover = can_fallback
                            && (err.is_model_busy()
                                || (resolved.provider == AiProviderKind::Gemini
                                    && matches!(err, ProviderError::Http { status: 400, .. })));
                        last_err = Some(err);
                        if should_failover {
                            tracing::info!(
                                provider = ?resolved.provider,
                                failed_model = %model_id,
                                next_model = %fallback_chain[model_idx + 1],
                                "failing over to next Gemini fallback model"
                            );
                            break;
                        }
                        return Err(last_err
                            .take()
                            .unwrap_or_else(|| ProviderError::Internal("unknown error".into()))
                            .into_poolb_error());
                    }
                }
            }
        }

        Err(last_err
            .unwrap_or_else(|| ProviderError::Internal("no models available".into()))
            .into_poolb_error())
    }

    /// Computes live readiness status for a given provider.
    pub async fn provider_status(
        &self,
        provider: AiProviderKind,
        settings: &AppSettings,
    ) -> PoolbResult<AiProviderStatus> {
        if provider.is_subscription_cli() {
            return Ok(acp_provider_status(provider));
        }
        if provider == AiProviderKind::Custom {
            let url = settings
                .ai
                .custom_base_url
                .as_deref()
                .filter(|u| !u.trim().is_empty())
                .or_else(|| settings.ai.custom_preset.map(|_| "preset"));
            if url.is_none() {
                return Ok(AiProviderStatus::NotConfigured);
            }
            let effective = settings
                .ai
                .custom_base_url
                .as_deref()
                .filter(|u| !u.trim().is_empty())
                .map(normalize_custom_url)
                .or_else(|| {
                    settings
                        .ai
                        .custom_preset
                        .map(|p| normalize_custom_url(&p.info().base_url))
                })
                .unwrap_or_default();
            if is_local_url(&effective) || self.read_api_key(provider).await?.is_some() {
                return Ok(AiProviderStatus::Ready);
            }
            return Ok(AiProviderStatus::NotConfigured);
        }

        if self.read_api_key(provider).await?.is_some() {
            Ok(AiProviderStatus::Ready)
        } else {
            Ok(AiProviderStatus::NotConfigured)
        }
    }
}

fn cache_key(provider: AiProviderKind, base_url: &str) -> String {
    format!("{}:{}", provider.raw_key(), base_url.trim_end_matches('/'))
}

/// Validates a Custom AI provider base URL before outbound requests:
/// - Allows `https://` public endpoints and intentional loopback endpoints (`localhost`, `127.0.0.1`, `[::1]`)
///   for local LLM servers (Ollama, LM Studio, vLLM) and LAN `.local` hosts.
/// - Strictly rejects non-http(s) schemes (`file://`, `gopher://`), embedded credentials,
///   unspecified `0.0.0.0`, cloud metadata IMDS (`169.254.0.0/16`, `metadata.google.internal`,
///   `fd00:ec2::254`), and IPv6 link-local `fe80::/10`.
pub fn validate_ai_base_url(raw_url: &str) -> PoolbResult<Url> {
    let parsed = Url::parse(raw_url.trim())
        .map_err(|e| PoolbError::InvalidInput(format!("Invalid AI provider base URL: {e}")))?;

    if !matches!(parsed.scheme(), "https" | "http") {
        return Err(PoolbError::SsrfBlocked(format!(
            "AI base URL must use http or https (rejected scheme '{}')",
            parsed.scheme()
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(PoolbError::SsrfBlocked(
            "AI base URL cannot contain embedded credentials".to_string(),
        ));
    }

    let host = parsed
        .host()
        .ok_or_else(|| PoolbError::InvalidInput("AI base URL missing host".to_string()))?;

    match host {
        url::Host::Ipv4(v4) => {
            let [a, b, _, _] = v4.octets();
            if a == 0 || (a == 169 && b == 254) {
                return Err(PoolbError::SsrfBlocked(format!(
                    "AI base URL rejected reserved/metadata IPv4 address: {v4}"
                )));
            }
            if parsed.scheme() == "http" && a != 127 && a != 10 && !(a == 172 && (16..=31).contains(&b)) && !(a == 192 && b == 168) {
                return Err(PoolbError::SsrfBlocked(
                    "Remote AI base URLs must use HTTPS".to_string(),
                ));
            }
        }
        url::Host::Ipv6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                let [a, b, _, _] = v4.octets();
                if a == 0 || (a == 169 && b == 254) {
                    return Err(PoolbError::SsrfBlocked(format!(
                        "AI base URL rejected mapped metadata IPv6 address: {v6}"
                    )));
                }
            }
            let segs = v6.segments();
            // Reject unspecified (::), link-local (fe80::/10), and AWS IMDS IPv6 (fd00:ec2::254)
            if v6.is_unspecified()
                || (segs[0] & 0xffc0) == 0xfe80
                || (segs[0] == 0xfd00 && segs[1] == 0x0ec2)
            {
                return Err(PoolbError::SsrfBlocked(format!(
                    "AI base URL rejected reserved/link-local IPv6 address: {v6}"
                )));
            }
            if parsed.scheme() == "http" && !v6.is_loopback() && (segs[0] & 0xfe00) != 0xfc00 {
                return Err(PoolbError::SsrfBlocked(
                    "Remote AI base URLs must use HTTPS".to_string(),
                ));
            }
        }
        url::Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower == "metadata.google.internal"
                || lower == "metadata.goog"
                || lower == "instance-data"
                || lower.ends_with(".metadata.google.internal")
            {
                return Err(PoolbError::SsrfBlocked(format!(
                    "AI base URL rejected cloud metadata hostname: {domain}"
                )));
            }
            if parsed.scheme() == "http"
                && lower != "localhost"
                && !lower.ends_with(".localhost")
                && !lower.ends_with(".local")
            {
                return Err(PoolbError::SsrfBlocked(
                    "Remote AI base URLs must use HTTPS (use http:// only for localhost or .local servers)"
                        .to_string(),
                ));
            }
        }
    }

    Ok(parsed)
}

/// Normalizes a user-supplied Custom OpenAI-compatible base URL per `spec-ai.md` Section 1.1.
#[must_use]
pub fn normalize_custom_url(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return s;
    }

    if !s.contains("://") {
        let host_probe = s.split('/').next().unwrap_or("");
        let host_only = host_probe
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_local = matches!(
            host_only.as_str(),
            "localhost" | "127.0.0.1" | "0.0.0.0" | "::1" | "[::1]"
        ) || host_only.ends_with(".local");
        s = if is_local {
            format!("http://{s}")
        } else {
            format!("https://{s}")
        };
    }

    loop {
        let trimmed = s.trim_end_matches('/');
        if let Some(stripped) = trimmed.strip_suffix("/chat/completions") {
            s = stripped.to_string();
        } else if let Some(stripped) = trimmed.strip_suffix("/completions") {
            s = stripped.to_string();
        } else if let Some(stripped) = trimmed.strip_suffix("/models") {
            s = stripped.to_string();
        } else {
            s = trimmed.to_string();
            break;
        }
    }

    s
}

/// Returns `true` if `raw_url` points to a local machine loopback address.
#[must_use]
pub fn is_local_url(raw_url: &str) -> bool {
    let normalized = normalize_custom_url(raw_url);
    let Ok(parsed) = Url::parse(&normalized) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "localhost" | "127.0.0.1" | "0.0.0.0" | "::1" | "[::1]"
    )
}

static RE_DATED_SNAPSHOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-(\d{4}-\d{2}-\d{2}|\d{4}|\d{3})$").expect("valid snapshot regex"));

static RE_OPENAI_O_SERIES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^o\d").expect("valid o-series regex"));

static RE_FAMILY_VARIANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([a-z]+)-(\d+(?:\.\d+)*)([a-z]?)(?:-(.+))?$").expect("valid family regex")
});

static RE_STABLE_FLASH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^gemini-(\d+(?:\.\d+)*)-flash(-lite)?$").expect("valid stable flash regex")
});

/// Picks the newest stable `gemini-<ver>-flash` (preferring non-lite over lite) from a catalog.
#[must_use]
pub fn pick_stable_flash(models: &[AiModelInfo]) -> Option<String> {
    let mut best: Option<(Vec<u32>, bool, String)> = None;
    for m in models {
        if let Some(caps) = RE_STABLE_FLASH.captures(&m.id) {
            let ver: Vec<u32> = caps[1]
                .split('.')
                .filter_map(|p| p.parse::<u32>().ok())
                .collect();
            let is_non_lite = caps.get(2).is_none();
            let key = (ver, is_non_lite, m.id.clone());
            if best.as_ref().is_none_or(|b| key.0 > b.0 || (key.0 == b.0 && key.1 && !b.1)) {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, id)| id)
}

/// Applies per-provider model filtering & deduplication (`Useful` + `NewestOfEach`) per `spec-ai.md` Section 1.3.
#[must_use]
pub fn filter_and_dedup_models(
    provider: AiProviderKind,
    raw: Vec<(String, Option<String>)>,
) -> Vec<AiModelInfo> {
    let mut cleaned: Vec<(String, String)> = Vec::new();
    let mut seen = HashSet::new();

    for (raw_id, display) in raw {
        let id = if provider == AiProviderKind::Gemini {
            raw_id.strip_prefix("models/").unwrap_or(&raw_id).to_string()
        } else {
            raw_id
        };
        let lower = id.to_ascii_lowercase();

        let keep = match provider {
            AiProviderKind::OpenAi => {
                let starts_ok = lower.starts_with("gpt-") || RE_OPENAI_O_SERIES.is_match(&lower);
                let excluded = [
                    "embedding",
                    "audio",
                    "realtime",
                    "tts",
                    "transcribe",
                    "image",
                    "search",
                    "moderation",
                    "instruct",
                    "dall-e",
                    "whisper",
                ]
                .iter()
                .any(|ex| lower.contains(ex));
                starts_ok && !excluded
            }
            AiProviderKind::Xai => {
                lower.starts_with("grok") && !lower.contains("image") && !lower.contains("video")
            }
            AiProviderKind::Gemini => {
                let starts_ok = lower.starts_with("gemini");
                let excluded = [
                    "embedding",
                    "image",
                    "tts",
                    "audio",
                    "live",
                    "veo",
                    "imagen",
                    "gemma",
                    "aqa",
                ]
                .iter()
                .any(|ex| lower.contains(ex));
                starts_ok && !excluded
            }
            AiProviderKind::Anthropic | AiProviderKind::Custom => true,
            _ => false,
        };

        if !keep {
            continue;
        }

        if matches!(
            provider,
            AiProviderKind::OpenAi | AiProviderKind::Gemini | AiProviderKind::Xai
        ) && (RE_DATED_SNAPSHOT.is_match(&lower)
            || lower.starts_with("gpt-3.5")
            || lower.starts_with("gpt-4-")
            || lower == "gpt-4"
            || lower.contains("codex")
            || lower.contains("-live")
            || lower.starts_with("gpt-live")
            || lower.contains("chat-latest"))
        {
            continue;
        }

        if seen.insert(id.clone()) {
            let label = display
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| id.clone());
            cleaned.push((id, label));
        }
    }

    // Apply NewestOfEach for OpenAI / Gemini / xAI
    if matches!(
        provider,
        AiProviderKind::OpenAi | AiProviderKind::Gemini | AiProviderKind::Xai
    ) {
        cleaned = newest_of_each(provider, cleaned);
    }

    match provider {
        AiProviderKind::Gemini => {
            cleaned.sort_by(|a, b| {
                let a_preview = a.0.contains("preview") || a.0.contains("-exp");
                let b_preview = b.0.contains("preview") || b.0.contains("-exp");
                a_preview.cmp(&b_preview).then_with(|| b.0.cmp(&a.0))
            });
        }
        AiProviderKind::OpenAi | AiProviderKind::Xai => {
            cleaned.sort_by(|a, b| b.0.cmp(&a.0));
        }
        AiProviderKind::Custom => {
            cleaned.sort_by_key(|a| a.0.to_ascii_lowercase());
        }
        _ => {}
    }

    cleaned
        .into_iter()
        .map(|(id, display_name)| AiModelInfo {
            id,
            display_name,
            provider,
            supports_images: provider.sees_images(),
            supports_tools: true,
            context_window: None,
        })
        .collect()
}

fn newest_of_each(provider: AiProviderKind, items: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut latest_major_by_family: BTreeMap<String, u32> = BTreeMap::new();
    let mut has_gpt5_plus = false;

    for (id, _) in &items {
        let lower = id.to_ascii_lowercase();
        if let Some(caps) = RE_FAMILY_VARIANT.captures(&lower) {
            let family = caps[1].to_string();
            let major = caps[2]
                .split('.')
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            if family == "gpt" && major >= 5 {
                has_gpt5_plus = true;
            }
            latest_major_by_family
                .entry(family)
                .and_modify(|m| *m = (*m).max(major))
                .or_insert(major);
        }
    }

    type FamilyVariantKey = (String, String);
    type VersionedModelItem = (Vec<u32>, (String, String));
    let mut best_per_group: BTreeMap<FamilyVariantKey, VersionedModelItem> = BTreeMap::new();
    let mut ungrouped = Vec::new();

    for item in items {
        let lower = item.0.to_ascii_lowercase();
        if provider == AiProviderKind::OpenAi
            && has_gpt5_plus
            && RE_OPENAI_O_SERIES.is_match(&lower)
        {
            continue;
        }
        if let Some(caps) = RE_FAMILY_VARIANT.captures(&lower) {
            let family = caps[1].to_string();
            let ver: Vec<u32> = caps[2]
                .split('.')
                .filter_map(|p| p.parse::<u32>().ok())
                .collect();
            let major = ver.first().copied().unwrap_or(0);
            let latest_major = latest_major_by_family.get(&family).copied().unwrap_or(0);
            if latest_major >= 2 && major + 1 < latest_major {
                continue;
            }
            let variant = caps.get(4).map_or("", |m| m.as_str()).to_string();
            let group_key = (family, variant);
            match best_per_group.get(&group_key) {
                Some((existing_ver, _)) if existing_ver >= &ver => {}
                _ => {
                    best_per_group.insert(group_key, (ver, item));
                }
            }
        } else {
            ungrouped.push(item);
        }
    }

    ungrouped.extend(best_per_group.into_values().map(|(_, item)| item));
    ungrouped
}

#[cfg(test)]
mod tests {
    use super::*;
    use poolb_core::InMemorySecretVault;

    #[test]
    fn custom_url_normalization_and_local_detection() {
        assert_eq!(
            normalize_custom_url("localhost:11434/v1/chat/completions/"),
            "http://localhost:11434/v1"
        );
        assert_eq!(
            normalize_custom_url("api.deepseek.com/v1/models"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            normalize_custom_url("mybox.local:8080/v1/"),
            "http://mybox.local:8080/v1"
        );
        assert!(is_local_url("http://localhost:11434/v1"));
        assert!(is_local_url("http://127.0.0.1:1234/v1"));
        assert!(!is_local_url("https://openrouter.ai/api/v1"));

        // SSRF protection on custom AI base URLs
        assert!(validate_ai_base_url("http://localhost:11434/v1").is_ok());
        assert!(validate_ai_base_url("http://127.0.0.1:1234/v1").is_ok());
        assert!(validate_ai_base_url("https://openrouter.ai/api/v1").is_ok());
        assert!(validate_ai_base_url("http://169.254.169.254/latest/meta-data").is_err());
        assert!(validate_ai_base_url("http://metadata.google.internal/computeMetadata/v1").is_err());
        assert!(validate_ai_base_url("http://0.0.0.0:11434/v1").is_err());
        assert!(validate_ai_base_url("file:///etc/passwd").is_err());
        assert!(validate_ai_base_url("http://api.example.com/v1").is_err());
        assert!(validate_ai_base_url("https://user:pass@openrouter.ai/api/v1").is_err());
    }

    #[test]
    fn gemini_fallback_chain_has_4_unique_models() {
        let vault = Arc::new(InMemorySecretVault::new());
        let router = LlmRouter::new(vault).unwrap();
        let chain = router.build_fallback_chain(AiProviderKind::Gemini, "gemini-2.5-pro", true);
        assert_eq!(
            chain,
            vec![
                "gemini-2.5-pro",
                "gemini-flash-latest",
                "gemini-flash-lite-latest",
                "gemini-2.5-flash"
            ]
        );
        // Deduplicates when selected model is already gemini-flash-latest
        let dedup = router.build_fallback_chain(AiProviderKind::Gemini, "gemini-flash-latest", true);
        assert_eq!(
            dedup,
            vec![
                "gemini-flash-latest",
                "gemini-flash-lite-latest",
                "gemini-2.5-flash"
            ]
        );
    }

    #[test]
    fn model_filtering_removes_non_chat_and_dated_snapshots() {
        let raw = vec![
            ("models/gemini-2.5-flash".into(), None),
            ("models/gemini-2.5-flash-001".into(), None),
            ("models/gemini-embedding-001".into(), None),
            ("models/imagen-3.0".into(), None),
            ("models/gemini-2.5-pro-preview".into(), None),
        ];
        let filtered = filter_and_dedup_models(AiProviderKind::Gemini, raw);
        let ids: Vec<&str> = filtered.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["gemini-2.5-flash", "gemini-2.5-pro-preview"]);
    }
}
