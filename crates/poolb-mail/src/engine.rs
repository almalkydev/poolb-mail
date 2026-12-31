//! High-level [`MailEngine`] facade wiring all `poolb-mail` subsystems (providers, OAuth2 PKCE,
//! IMAP, MS Graph, JMAP, SMTP/Outbox, 4-lane SyncScheduler, Snooze, Follow-Ups, TransferRunner,
//! MIME parser, HTML sanitizer, SSRF ImageProxy & BookmarkFetcher, RulesEngine, Calendar,
//! Contacts, and LAN Device Sync) against `poolb-core` hexagonal traits.

use std::sync::Arc;

use arc_swap::ArcSwap;
use async_trait::async_trait;
use chrono::NaiveDate;
use poolb_core::ipc::{
    AddAccountRequest, OAuthStartRequest, SendMessageRequest, TestAccountConnectionResponse,
};
use poolb_core::{
    AccountId, AccountStore, AccountSyncState, AppEvent, AppSettings, AuthMode, CalendarEvent,
    CalendarStore, Contact, ContactStore, EmailAddress, EventBus, MailAccount, MailProvider,
    MailStore, OutboxEntry, OutboxId, PoolbError, PoolbResult, ProviderPreset, RuleUndoEntry,
    RulesStore, SecretScope, SecretVault, SettingsStore, SnoozedMessage, SyncStatus, TimestampMs,
    new_id, now_ms,
};
use secrecy::SecretString;
use tokio_util::sync::CancellationToken;

use crate::calendar::CalendarSyncClient;
use crate::contacts::{ContactsEngine, UpcomingBirthday};
use crate::graph::{GraphMailClient, GraphSendAttachment, GraphSendMailPayload};
use crate::imap::{ImapAuth, ImapClient};
use crate::jmap::JmapIdentityClient;
use crate::lan_sync::PoolbLanSync;
use crate::mime::{MimeParser, ParseContext, ParsedEmail};
use crate::oauth::{OAuthFlowConfig, OAuthLoopbackServer, OAuthTokenManager};
use crate::providers::{DetectedProviderConfig, ProviderRegistry};
use crate::proxy::{BookmarkFetcher, BookmarkMetadata, ImageProxy, ProxiedImage};
use crate::resend::{RESEND_SMTP_HOST, RESEND_SMTP_PORT, RESEND_SMTP_USERNAME, ResendClient};
use crate::rules::{RuleExecutionOutcome, RulesEngine};
use crate::sanitize::{HtmlSanitizer, SanitizeOptions, SanitizedEmailHtml};
use crate::smtp::{MailDispatcher, OutboxWorker, OutgoingAttachment, SendOutcome, SmtpAuth, SmtpSender};
use crate::sync::{FollowUpWorker, SnoozeWorker, SyncScheduler, TransferRunner};
use crate::tls::ensure_ring_crypto_provider;

/// Bundle of `poolb-core` persistence ports required by [`MailEngine`].
#[derive(Clone)]
pub struct MailStores {
    pub mail: Arc<dyn MailStore>,
    pub accounts: Arc<dyn AccountStore>,
    pub calendar: Arc<dyn CalendarStore>,
    pub contacts: Arc<dyn ContactStore>,
    pub rules: Arc<dyn RulesStore>,
    pub settings: Arc<dyn SettingsStore>,
}

impl MailStores {
    /// Convenience constructor when a single storage engine (such as `PoolbDb`)
    /// implements all 6 `poolb-core` store traits.
    #[must_use]
    pub fn from_unified<S>(store: Arc<S>) -> Self
    where
        S: MailStore
            + AccountStore
            + CalendarStore
            + ContactStore
            + RulesStore
            + SettingsStore
            + 'static,
    {
        Self {
            mail: store.clone(),
            accounts: store.clone(),
            calendar: store.clone(),
            contacts: store.clone(),
            rules: store.clone(),
            settings: store,
        }
    }
}

/// Default production [`MailDispatcher`] routing sends through Microsoft Graph
/// `/me/sendMail` (for `use_graph` accounts), Resend SMTP (`smtp.resend.com` with automatic
/// HTTPS `POST /emails` fallback), or pooled `SmtpSender` (with best-effort IMAP `APPEND`
/// to `Sent` for providers that do not auto-save SMTP sends).
struct DefaultMailDispatcher {
    smtp: SmtpSender,
    graph: Arc<GraphMailClient>,
    resend: Arc<ResendClient>,
    mail_store: Arc<dyn MailStore>,
    vault: Arc<dyn SecretVault>,
    oauth: OAuthTokenManager,
}

#[async_trait]
impl MailDispatcher for DefaultMailDispatcher {
    async fn dispatch(
        &self,
        account: &MailAccount,
        entry: &OutboxEntry,
        attachments: &[OutgoingAttachment],
    ) -> SendOutcome {
        if account.use_graph {
            let token = match self.oauth.get_valid_access_token(&account.id).await {
                Ok(t) => t,
                Err(e) => {
                    return SendOutcome::NotSent {
                        error: e.to_string(),
                        retryable: false,
                    };
                }
            };
            let payload = GraphSendMailPayload {
                to: entry.to.clone(),
                cc: entry.cc.clone(),
                bcc: entry.bcc.clone(),
                subject: entry.subject.clone(),
                html_body: entry.html_body.clone(),
                plain_body: entry.plain_body.clone(),
                save_to_sent_items: true,
                in_reply_to: entry.in_reply_to.clone(),
                references: entry.references.clone(),
                attachments: attachments
                    .iter()
                    .map(|a| GraphSendAttachment {
                        filename: a.filename.clone(),
                        content_type: a.content_type.clone(),
                        bytes: a.bytes.clone(),
                    })
                    .collect(),
            };
            return match self.graph.send_mail(&token, &payload).await {
                Ok(()) => SendOutcome::Sent {
                    rfc_message_id: format!("<graph-{}@poolb.local>", entry.id),
                },
                Err(e) => SendOutcome::NotSent {
                    retryable: e.is_retryable(),
                    error: e.to_string(),
                },
            };
        }

        let from = EmailAddress::new(
            account.email.clone(),
            (!account.display_name.is_empty()).then(|| account.display_name.clone()),
        );

        if account.provider == MailProvider::Resend {
            let api_key = match self
                .vault
                .get_secret(&SecretScope::MailPassword, &account.id)
                .await
            {
                Ok(Some(key)) => key,
                Ok(None) => {
                    return SendOutcome::NotSent {
                        error: "missing Resend API key in SecretVault".to_string(),
                        retryable: false,
                    };
                }
                Err(e) => {
                    return SendOutcome::NotSent {
                        error: e.to_string(),
                        retryable: false,
                    };
                }
            };
            let smtp_host = if account.smtp_host.trim().is_empty() {
                RESEND_SMTP_HOST
            } else {
                account.smtp_host.trim()
            };
            let smtp_port = if account.smtp_port == 0 {
                RESEND_SMTP_PORT
            } else {
                account.smtp_port
            };
            let resend_auth = SmtpAuth::Password {
                username: RESEND_SMTP_USERNAME.to_string(),
                password: api_key.clone(),
            };
            let smtp_outcome = self
                .smtp
                .send_via_smtp(
                    smtp_host,
                    smtp_port,
                    account.smtp_tls,
                    &resend_auth,
                    &from,
                    entry,
                    attachments,
                )
                .await;
            if matches!(smtp_outcome, SendOutcome::Sent { .. } | SendOutcome::MaybeSent { .. }) {
                return smtp_outcome;
            }
            // Fall back transparently to Resend's official HTTPS REST API (`POST /emails`)
            // on any non-auth pre-DATA SMTP failure (e.g. port 465/587 blocked or TLS error).
            let is_auth_rejection = matches!(
                &smtp_outcome,
                SendOutcome::NotSent { error, .. }
                    if error.contains("535") || error.to_ascii_lowercase().contains("auth")
            );
            if !is_auth_rejection {
                return match self
                    .resend
                    .send_email_api(&api_key, &from, entry, attachments)
                    .await
                {
                    Ok(rfc_message_id) => SendOutcome::Sent { rfc_message_id },
                    Err(e) => SendOutcome::NotSent {
                        retryable: e.is_retryable(),
                        error: e.to_string(),
                    },
                };
            }
            return smtp_outcome;
        }

        let (smtp_auth, imap_auth) = match account.auth_mode {
            AuthMode::OAuth2Pkce => match self.oauth.get_valid_access_token(&account.id).await {
                Ok(access_token) => (
                    SmtpAuth::XOAuth2 {
                        email: account.email.clone(),
                        access_token: access_token.clone(),
                    },
                    ImapAuth::XOAuth2 {
                        email: account.email.clone(),
                        access_token,
                    },
                ),
                Err(e) => {
                    return SendOutcome::NotSent {
                        error: e.to_string(),
                        retryable: false,
                    };
                }
            },
            _ => match self
                .vault
                .get_secret(&SecretScope::MailPassword, &account.id)
                .await
            {
                Ok(Some(password)) => (
                    SmtpAuth::Password {
                        username: account.username.clone(),
                        password: password.clone(),
                    },
                    ImapAuth::Password {
                        username: account.username.clone(),
                        password,
                    },
                ),
                Ok(None) => {
                    return SendOutcome::NotSent {
                        error: "missing mail account password in SecretVault".to_string(),
                        retryable: false,
                    };
                }
                Err(e) => {
                    return SendOutcome::NotSent {
                        error: e.to_string(),
                        retryable: false,
                    };
                }
            },
        };

        let (outcome, raw_mime) = self
            .smtp
            .send_via_smtp_with_mime(
                &account.smtp_host,
                account.smtp_port,
                account.smtp_tls,
                &smtp_auth,
                &from,
                entry,
                attachments,
            )
            .await;

        // For providers that do NOT auto-save SMTP sends to the IMAP Sent folder (iCloud, Yahoo,
        // AOL, Fastmail, Zoho, custom IMAP), best-effort IMAP APPEND the sent message to Sent!
        if matches!(outcome, SendOutcome::Sent { .. })
            && !account.provider.preset().auto_saves_sent
            && !account.imap_host.trim().is_empty()
            && let Some(mime_bytes) = raw_mime
        {
            if let Ok(folders) = self.mail_store.list_folders(Some(&account.id)).await
                && let Some(sent_folder) = folders
                    .iter()
                    .find(|f| f.role == poolb_core::MailboxRole::Sent && f.is_selectable)
            {
                let sent_path = sent_folder.path.clone();
                if let Ok(mut imap) = ImapClient::connect(
                    &account.imap_host,
                    account.imap_port,
                    account.imap_tls,
                    &imap_auth,
                )
                .await
                {
                    if let Err(e) = imap
                        .append_message(&sent_path, Some(r"(\Seen)"), &mime_bytes)
                        .await
                    {
                        tracing::debug!("post-send IMAP APPEND to '{sent_path}' skipped: {e}");
                    }
                    let _ = imap.logout().await;
                }
            }
        }

        outcome
    }
}

/// Top-level facade for all mail, sync, MIME, sanitization, proxy, rules, calendar,
/// contacts, and LAN pairing capabilities in `poolb-mail`.
pub struct MailEngine {
    pub stores: MailStores,
    pub vault: Arc<dyn SecretVault>,
    pub events: Arc<dyn EventBus>,
    pub settings: Arc<ArcSwap<AppSettings>>,
    pub providers: ProviderRegistry,
    pub oauth: OAuthTokenManager,
    pub graph: Arc<GraphMailClient>,
    pub resend: Arc<ResendClient>,
    pub jmap: JmapIdentityClient,
    pub smtp: SmtpSender,
    pub outbox: Arc<OutboxWorker>,
    pub scheduler: Arc<SyncScheduler>,
    pub snoozer: Arc<SnoozeWorker>,
    pub follow_ups: Arc<FollowUpWorker>,
    pub transfers: Arc<TransferRunner>,
    pub mime: MimeParser,
    pub sanitizer: HtmlSanitizer,
    pub image_proxy: ImageProxy,
    pub bookmark_fetcher: BookmarkFetcher,
    pub rules: RulesEngine,
    pub calendar: CalendarSyncClient,
    pub contacts: ContactsEngine,
    pub lan_sync: PoolbLanSync,
    cancel: CancellationToken,
}

impl MailEngine {
    /// Constructs a [`MailEngine`] wired to `stores`, `vault`, and `events`,
    /// initializing the `rustls` `ring` crypto provider and spawning the 4-lane scheduler.
    #[must_use]
    pub fn new(
        stores: MailStores,
        vault: Arc<dyn SecretVault>,
        events: Arc<dyn EventBus>,
    ) -> Self {
        ensure_ring_crypto_provider();
        let cancel = CancellationToken::new();
        let settings = Arc::new(ArcSwap::from_pointee(AppSettings::default()));
        let providers = ProviderRegistry::new();
        let oauth = OAuthTokenManager::new(Arc::clone(&vault));
        let graph = Arc::new(GraphMailClient::new());
        let resend = Arc::new(ResendClient::new());
        let jmap = JmapIdentityClient::fastmail();
        let smtp = SmtpSender::new();

        let dispatcher: Arc<dyn MailDispatcher> = Arc::new(DefaultMailDispatcher {
            smtp: smtp.clone(),
            graph: Arc::clone(&graph),
            resend: Arc::clone(&resend),
            mail_store: Arc::clone(&stores.mail),
            vault: Arc::clone(&vault),
            oauth: oauth.clone(),
        });

        let outbox = Arc::new(OutboxWorker::new(
            Arc::clone(&stores.mail),
            Arc::clone(&stores.accounts),
            Arc::clone(&events),
            dispatcher,
        ));
        let scheduler = SyncScheduler::spawn(Arc::clone(&settings), cancel.clone());
        let snoozer = Arc::new(SnoozeWorker::new(
            Arc::clone(&stores.mail),
            Arc::clone(&events),
        ));
        let follow_ups = Arc::new(FollowUpWorker::new(Arc::clone(&stores.mail)));
        let transfers = Arc::new(TransferRunner::new(Arc::clone(&stores.mail)));
        let calendar = CalendarSyncClient::new(Arc::clone(&stores.calendar), Arc::clone(&graph));

        Self {
            stores,
            vault,
            events,
            settings,
            providers,
            oauth,
            graph,
            resend,
            jmap,
            smtp,
            outbox,
            scheduler,
            snoozer,
            follow_ups,
            transfers,
            mime: MimeParser::new(),
            sanitizer: HtmlSanitizer::new(),
            image_proxy: ImageProxy::new(),
            bookmark_fetcher: BookmarkFetcher::new(),
            rules: RulesEngine::new(),
            calendar,
            contacts: ContactsEngine::new(),
            lan_sync: PoolbLanSync::new(),
            cancel,
        }
    }

    /// Convenience constructor when a single storage type implements all `poolb-core` stores.
    #[must_use]
    pub fn from_unified<S>(
        store: Arc<S>,
        vault: Arc<dyn SecretVault>,
        events: Arc<dyn EventBus>,
    ) -> Self
    where
        S: MailStore
            + AccountStore
            + CalendarStore
            + ContactStore
            + RulesStore
            + SettingsStore
            + 'static,
    {
        Self::new(MailStores::from_unified(store), vault, events)
    }

    /// Starts the background Outbox (1s) and Snooze (15s) workers.
    pub fn start_background_workers(&self) {
        let outbox = Arc::clone(&self.outbox);
        let cancel_outbox = self.cancel.clone();
        tokio::spawn(async move {
            outbox.run(cancel_outbox).await;
        });

        let snoozer = Arc::clone(&self.snoozer);
        let cancel_snooze = self.cancel.clone();
        tokio::spawn(async move {
            snoozer.run(cancel_snooze).await;
        });
    }

    /// Refreshes the lock-free `AppSettings` snapshot from `SettingsStore`.
    pub async fn reload_settings(&self) -> PoolbResult<AppSettings> {
        let loaded = self.stores.settings.load_settings().await?;
        self.settings.store(Arc::new(loaded.clone()));
        Ok(loaded)
    }

    /// Signals all background workers and the 4-lane scheduler to shut down cleanly.
    pub fn shutdown(&self) {
        self.cancel.cancel();
    }

    /// Lists all 8 provider presets.
    #[must_use]
    pub fn provider_presets(&self) -> Vec<ProviderPreset> {
        ProviderRegistry::all_presets()
    }

    /// Auto-detects provider & server settings for an email address (including Zoho MX lookup).
    pub async fn detect_provider(&self, email: &str) -> DetectedProviderConfig {
        self.providers.detect_with_mx(email).await
    }

    /// Starts an OAuth2 PKCE S256 ephemeral loopback server (`127.0.0.1:0`) for Gmail or Outlook.
    pub async fn start_oauth_loopback(
        &self,
        req: &OAuthStartRequest,
    ) -> PoolbResult<OAuthLoopbackServer> {
        let endpoints = ProviderRegistry::oauth_endpoints(
            req.provider,
            req.tenant_id_override.as_deref(),
        )
        .ok_or_else(|| {
            PoolbError::InvalidInput(format!(
                "provider {:?} does not support OAuth2 PKCE",
                req.provider
            ))
        })?;

        let client_id = ProviderRegistry::resolve_oauth_client_id(
            req.provider,
            req.client_id_override.as_deref(),
        )?;

        let mut cfg = OAuthFlowConfig::new(req.provider, client_id, endpoints);
        cfg.login_hint = req.login_hint.clone();
        OAuthLoopbackServer::start(cfg).await
    }

    /// Persists a new mail account (or updates an existing matching email on re-authentication)
    /// and stores its normalized password in `SecretVault`.
    pub async fn add_account(&self, req: &AddAccountRequest) -> PoolbResult<MailAccount> {
        let detected = self.providers.detect_with_mx(&req.email).await;
        let normalized_email = req.email.trim().to_string();
        let existing = self
            .stores
            .accounts
            .list_accounts()
            .await?
            .into_iter()
            .find(|a| a.email.eq_ignore_ascii_case(&normalized_email));
        let account_id = existing.as_ref().map(|a| a.id.clone()).unwrap_or_else(new_id);

        if let Some(ref raw_pw) = req.password
            && !raw_pw.is_empty()
        {
            let normalized = ProviderRegistry::normalize_password(req.provider, raw_pw);
            self.vault
                .set_secret(
                    &SecretScope::MailPassword,
                    &account_id,
                    SecretString::from(normalized),
                )
                .await?;
        }

        let use_graph =
            req.provider == MailProvider::Outlook && req.auth_mode == AuthMode::OAuth2Pkce;
        let is_resend = req.provider == MailProvider::Resend;
        let effective_auth_mode = if is_resend {
            AuthMode::ApiKey
        } else {
            req.auth_mode
        };
        let default_smtp_host = if is_resend {
            RESEND_SMTP_HOST.to_string()
        } else {
            detected.smtp_host
        };
        let default_smtp_port = if is_resend {
            RESEND_SMTP_PORT
        } else {
            detected.smtp_port
        };
        let resolved_imap_port = req.imap_port.unwrap_or(detected.imap_port);
        let default_imap_tls = match resolved_imap_port {
            143 => poolb_core::TlsMode::StartTls,
            993 => poolb_core::TlsMode::ImplicitTls,
            _ => detected.imap_tls,
        };
        let resolved_smtp_port = req.smtp_port.unwrap_or(default_smtp_port);
        let default_smtp_tls = match resolved_smtp_port {
            587 | 2587 => poolb_core::TlsMode::StartTls,
            465 => poolb_core::TlsMode::ImplicitTls,
            _ => detected.smtp_tls,
        };

        let account = if let Some(mut prev) = existing {
            prev.provider = req.provider;
            prev.auth_mode = effective_auth_mode;
            prev.use_graph = use_graph;
            if let Some(dn) = req.display_name.clone().filter(|s| !s.is_empty()) {
                prev.display_name = dn;
            }
            if let Some(an) = req.account_name.clone().filter(|s| !s.is_empty()) {
                prev.account_name = an;
            }
            if is_resend {
                prev.username = RESEND_SMTP_USERNAME.to_string();
                prev.imap_host = String::new();
            } else if let Some(u) = req.username.clone().filter(|s| !s.is_empty()) {
                prev.username = u;
            }
            if !is_resend
                && let Some(h) = req.imap_host.clone().filter(|s| !s.is_empty())
            {
                prev.imap_host = h;
            }
            if let Some(p) = req.imap_port {
                prev.imap_port = p;
                if req.imap_tls.is_none() {
                    prev.imap_tls = default_imap_tls;
                }
            }
            if let Some(t) = req.imap_tls {
                prev.imap_tls = t;
            }
            if let Some(h) = req.smtp_host.clone().filter(|s| !s.is_empty()) {
                prev.smtp_host = h;
            } else if is_resend {
                prev.smtp_host = RESEND_SMTP_HOST.to_string();
            }
            if let Some(p) = req.smtp_port {
                prev.smtp_port = p;
                if req.smtp_tls.is_none() {
                    prev.smtp_tls = default_smtp_tls;
                }
            }
            if let Some(t) = req.smtp_tls {
                prev.smtp_tls = t;
            } else if is_resend {
                prev.smtp_tls = default_smtp_tls;
            }
            if req.oauth_client_id_override.is_some() {
                prev.oauth_client_id_override = req.oauth_client_id_override.clone();
            }
            if req.oauth_tenant_id_override.is_some() {
                prev.oauth_tenant_id_override = req.oauth_tenant_id_override.clone();
            }
            prev.sync_state.status = SyncStatus::Idle;
            prev.sync_state.last_error = None;
            prev
        } else {
            MailAccount {
                id: account_id,
                provider: req.provider,
                auth_mode: effective_auth_mode,
                email: normalized_email.clone(),
                display_name: req.display_name.clone().unwrap_or_default(),
                account_name: req
                    .account_name
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| {
                        if is_resend {
                            "Resend".to_string()
                        } else {
                            normalized_email.clone()
                        }
                    }),
                username: if is_resend {
                    RESEND_SMTP_USERNAME.to_string()
                } else {
                    req.username
                        .clone()
                        .unwrap_or_else(|| normalized_email.clone())
                },
                imap_host: if is_resend {
                    String::new()
                } else {
                    req.imap_host.clone().unwrap_or(detected.imap_host)
                },
                imap_port: resolved_imap_port,
                imap_tls: req.imap_tls.unwrap_or(default_imap_tls),
                smtp_host: req
                    .smtp_host
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(default_smtp_host),
                smtp_port: resolved_smtp_port,
                smtp_tls: req.smtp_tls.unwrap_or(default_smtp_tls),
                use_graph,
                oauth_client_id_override: req.oauth_client_id_override.clone(),
                oauth_tenant_id_override: req.oauth_tenant_id_override.clone(),
                color_index: 0,
                avatar_url: None,
                enabled: true,
                sort_order: 0,
                workspace_ids: Vec::new(),
                signature_id: None,
                reply_signature_id: None,
                default_alias_id: None,
                aliases: Vec::new(),
                default_calendar_id: None,
                notification_mode: Default::default(),
                unread_count: 0,
                sync_state: AccountSyncState {
                    status: SyncStatus::Idle,
                    ..AccountSyncState::default()
                },
                created_at: now_ms(),
            }
        };

        self.stores.accounts.upsert_account(&account).await?;
        Ok(account)
    }

    /// Tests IMAP & SMTP connectivity for an account (with Resend API+SMTP & Outlook Graph handling).
    pub async fn test_account_connection(
        &self,
        account: &MailAccount,
        password_override: Option<SecretString>,
    ) -> TestAccountConnectionResponse {
        if account.provider == MailProvider::Resend {
            let api_key = match password_override {
                Some(p) => p,
                None => match self
                    .vault
                    .get_secret(&SecretScope::MailPassword, &account.id)
                    .await
                {
                    Ok(Some(p)) => p,
                    Ok(None) => {
                        return TestAccountConnectionResponse {
                            imap_ok: false,
                            smtp_ok: false,
                            graph_fallback: false,
                            error: Some(
                                "Please paste your Resend API key (starts with re_).".to_string(),
                            ),
                        };
                    }
                    Err(e) => {
                        return TestAccountConnectionResponse {
                            imap_ok: false,
                            smtp_ok: false,
                            graph_fallback: false,
                            error: Some(e.to_string()),
                        };
                    }
                },
            };

            let smtp_host = if account.smtp_host.trim().is_empty() {
                RESEND_SMTP_HOST
            } else {
                account.smtp_host.trim()
            };
            let smtp_port = if account.smtp_port == 0 {
                RESEND_SMTP_PORT
            } else {
                account.smtp_port
            };
            let smtp_auth = SmtpAuth::Password {
                username: RESEND_SMTP_USERNAME.to_string(),
                password: api_key.clone(),
            };

            let (api_res, smtp_res) = tokio::join!(
                self.resend.verify_api_key(&api_key),
                SmtpSender::test_connection(smtp_host, smtp_port, account.smtp_tls, &smtp_auth),
            );

            return match (api_res, smtp_res) {
                (Err(PoolbError::Unauthorized(msg)), _) => TestAccountConnectionResponse {
                    imap_ok: false,
                    smtp_ok: false,
                    graph_fallback: false,
                    error: Some(msg),
                },
                (_, Ok(true)) => TestAccountConnectionResponse {
                    imap_ok: true,
                    smtp_ok: true,
                    graph_fallback: false,
                    error: None,
                },
                (Ok(cap), _) if cap.valid => TestAccountConnectionResponse {
                    imap_ok: true,
                    smtp_ok: true,
                    graph_fallback: false,
                    error: None,
                },
                (Err(api_err), Err(smtp_err)) => TestAccountConnectionResponse {
                    imap_ok: false,
                    smtp_ok: false,
                    graph_fallback: false,
                    error: Some(friendly_connection_error(
                        MailProvider::Resend,
                        "SMTP",
                        &format!("{api_err}; {smtp_err}"),
                    )),
                },
                (_, Ok(false)) => TestAccountConnectionResponse {
                    imap_ok: false,
                    smtp_ok: false,
                    graph_fallback: false,
                    error: Some(
                        "Resend rejected this API key on smtp.resend.com. Verify your key starts with re_ at resend.com/api-keys.".to_string(),
                    ),
                },
                (Ok(_), Err(e)) => TestAccountConnectionResponse {
                    imap_ok: false,
                    smtp_ok: false,
                    graph_fallback: false,
                    error: Some(friendly_connection_error(
                        MailProvider::Resend,
                        "SMTP",
                        &e.to_string(),
                    )),
                },
            };
        }

        let (imap_auth, smtp_auth) = match account.auth_mode {
            AuthMode::OAuth2Pkce => match self.oauth.get_valid_access_token(&account.id).await {
                Ok(token) => (
                    ImapAuth::XOAuth2 {
                        email: account.email.clone(),
                        access_token: token.clone(),
                    },
                    SmtpAuth::XOAuth2 {
                        email: account.email.clone(),
                        access_token: token,
                    },
                ),
                Err(e) => {
                    return TestAccountConnectionResponse {
                        imap_ok: false,
                        smtp_ok: false,
                        graph_fallback: false,
                        error: Some(e.to_string()),
                    };
                }
            },
            _ => {
                let pw = match password_override {
                    Some(p) => p,
                    None => match self
                        .vault
                        .get_secret(&SecretScope::MailPassword, &account.id)
                        .await
                    {
                        Ok(Some(p)) => p,
                        Ok(None) => {
                            return TestAccountConnectionResponse {
                                imap_ok: false,
                                smtp_ok: false,
                                graph_fallback: false,
                                error: Some("No password stored for account".to_string()),
                            };
                        }
                        Err(e) => {
                            return TestAccountConnectionResponse {
                                imap_ok: false,
                                smtp_ok: false,
                                graph_fallback: false,
                                error: Some(e.to_string()),
                            };
                        }
                    },
                };
                (
                    ImapAuth::Password {
                        username: account.username.clone(),
                        password: pw.clone(),
                    },
                    SmtpAuth::Password {
                        username: account.username.clone(),
                        password: pw,
                    },
                )
            }
        };

        // Run IMAP and SMTP connectivity checks concurrently to cut sign-in wait time in half.
        let (imap_res, smtp_res) = tokio::join!(
            ImapClient::test_connection(
                &account.imap_host,
                account.imap_port,
                account.imap_tls,
                &imap_auth,
            ),
            SmtpSender::test_connection(
                &account.smtp_host,
                account.smtp_port,
                account.smtp_tls,
                &smtp_auth,
            ),
        );

        let graph_fallback = account.provider == MailProvider::Outlook
            && imap_res
                .as_ref()
                .err()
                .is_some_and(|e| e.to_string().to_ascii_lowercase().contains("not connected"));

        let error = match (&imap_res, &smtp_res) {
            (Ok(_), Ok(true)) => None,
            (Err(e), _) => Some(friendly_connection_error(account.provider, "IMAP", &e.to_string())),
            (_, Err(e)) => Some(friendly_connection_error(account.provider, "SMTP", &e.to_string())),
            (_, Ok(false)) => Some(format!(
                "{} SMTP rejected sign-in. Double-check your app password and server port.",
                account.provider.display_name()
            )),
        };

        TestAccountConnectionResponse {
            imap_ok: imap_res.is_ok(),
            smtp_ok: matches!(smtp_res, Ok(true)),
            graph_fallback,
            error,
        }
    }

    /// Enqueues an outgoing email respecting Undo Send / Scheduled Send settings.
    pub async fn send_message(&self, req: &SendMessageRequest) -> PoolbResult<OutboxEntry> {
        let undo_secs = self.settings.load().composing.undo_send_secs;
        self.outbox.enqueue_send(req, undo_secs).await
    }

    /// Cancels an Undo Send or Scheduled Send outbox item before dispatch.
    pub async fn cancel_send(&self, outbox_id: &OutboxId) -> PoolbResult<OutboxEntry> {
        self.outbox.cancel_outbox_entry(outbox_id).await
    }

    /// Snoozes a message until `until_ms`.
    pub async fn snooze_message(
        &self,
        account_id: &AccountId,
        message_id: &poolb_core::MessageId,
        until_ms: TimestampMs,
    ) -> PoolbResult<SnoozedMessage> {
        self.snoozer
            .snooze_message(account_id, message_id, until_ms)
            .await
    }

    /// Parses raw RFC 5322 bytes using the zero-copy MIME parser + HTML sanitizer.
    pub fn parse_raw_email(&self, raw: &[u8], ctx: &ParseContext) -> PoolbResult<ParsedEmail> {
        self.mime.parse_message(raw, ctx)
    }

    /// Sanitizes HTML email body with tracker shield, remote-image blocking, and phishing checks.
    #[must_use]
    pub fn sanitize_html(&self, html: &str, opts: &SanitizeOptions) -> SanitizedEmailHtml {
        self.sanitizer.sanitize(html, opts)
    }

    /// Fetches a remote image safely through the SSRF-hardened `ImageProxy`.
    pub async fn proxy_image(&self, url: &str) -> PoolbResult<ProxiedImage> {
        self.image_proxy.fetch_image(url).await
    }

    /// Fetches web bookmark metadata safely through the SSRF-hardened `BookmarkFetcher`.
    pub async fn fetch_bookmark_metadata(&self, url: &str) -> PoolbResult<BookmarkMetadata> {
        self.bookmark_fetcher.fetch_metadata(url).await
    }

    /// Runs all enabled mail rules against a newly synced message and records a reversible undo entry.
    pub async fn run_rules_on_message(
        &self,
        message: &poolb_core::Message,
        own_addresses: &[String],
    ) -> PoolbResult<(RuleExecutionOutcome, Option<RuleUndoEntry>)> {
        let rules = self.stores.rules.list_rules().await?;
        self.rules
            .apply_to_message(
                &rules,
                message,
                own_addresses,
                self.stores.mail.as_ref(),
                self.stores.rules.as_ref(),
            )
            .await
    }

    /// Undoes a previously applied rule execution.
    pub async fn undo_rule(&self, entry: &RuleUndoEntry) -> PoolbResult<()> {
        self.rules
            .undo_rule_execution(
                entry,
                self.stores.mail.as_ref(),
                self.stores.rules.as_ref(),
            )
            .await
    }

    /// Imports RFC 6350 vCard contacts and persists them into `ContactStore`.
    pub async fn import_vcards(&self, vcf_text: &str) -> PoolbResult<Vec<Contact>> {
        let parsed = self.contacts.import_vcards(vcf_text);
        for c in &parsed {
            self.stores.contacts.upsert_contact(c).await?;
        }
        Ok(parsed)
    }

    /// Computes upcoming birthdays within the next 14 days.
    #[must_use]
    pub fn upcoming_birthdays_14d(
        &self,
        contacts: &[Contact],
        today: NaiveDate,
    ) -> Vec<UpcomingBirthday> {
        self.contacts.upcoming_birthdays(contacts, today, 14)
    }

    /// Syncs remote calendars (Google or Outlook) for an OAuth account into `CalendarStore`.
    pub async fn sync_account_calendar(
        &self,
        account: &MailAccount,
        start_ms: TimestampMs,
        end_ms: TimestampMs,
    ) -> PoolbResult<Vec<CalendarEvent>> {
        let token = self.oauth.get_valid_access_token(&account.id).await?;
        match account.provider {
            MailProvider::Gmail => {
                self.calendar
                    .sync_google_calendar(&account.id, &token, start_ms, end_ms)
                    .await
            }
            MailProvider::Outlook => {
                self.calendar
                    .sync_outlook_calendar(&account.id, &token, start_ms, end_ms)
                    .await
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Discovers Fastmail JMAP aliases for an account using its stored `FastmailJmapToken`.
    pub async fn discover_fastmail_aliases(
        &self,
        account: &MailAccount,
    ) -> PoolbResult<Vec<poolb_core::AccountAlias>> {
        let token = self
            .vault
            .get_secret(&SecretScope::FastmailJmapToken, &account.id)
            .await?
            .ok_or_else(|| {
                PoolbError::Unauthorized("Fastmail JMAP API token not configured".to_string())
            })?;
        self.jmap
            .discover_aliases(&account.id, &account.email, &token)
            .await
    }

    /// Emits a sync status update event for an account.
    pub fn emit_sync_status(&self, account_id: AccountId, state: AccountSyncState) {
        self.events
            .emit(AppEvent::AccountSyncStatus { account_id, state });
    }
}

/// Translates raw IMAP/SMTP network or auth failures into actionable plain-English hints.
fn friendly_connection_error(provider: MailProvider, proto: &str, raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("application-specific password")
        || lower.contains("app password")
        || lower.contains("authenticationfailed")
        || lower.contains("invalid credentials")
        || lower.contains("535")
        || lower.contains("login failed")
        || lower.contains("authentication failed")
    {
        return match provider {
            MailProvider::Gmail => "Google rejected sign-in. Make sure 2-Step Verification is enabled and paste a 16-character Google App Password (not your regular password).".to_string(),
            MailProvider::ICloud => "iCloud rejected sign-in. Generate an app-specific password at account.apple.com and paste it with hyphens included.".to_string(),
            MailProvider::Outlook => "Microsoft rejected sign-in. For personal Outlook/Hotmail accounts, use Sign in with Microsoft (OAuth2) or verify IMAP + app password access.".to_string(),
            MailProvider::Yahoo | MailProvider::Aol => format!("{} rejected sign-in. Generate an App Password in your account security settings instead of your normal password.", provider.display_name()),
            MailProvider::Fastmail => "Fastmail rejected sign-in. Create an App Password with IMAP + SMTP access in Settings -> Privacy & Security -> Integrations.".to_string(),
            MailProvider::Zoho => "Zoho rejected sign-in. Enable IMAP access in Zoho Mail settings and use an App-Specific Password if 2FA is active.".to_string(),
            MailProvider::Resend => "Resend rejected this API key. Copy a valid key starting with re_ from resend.com/api-keys (SMTP username is always 'resend' on smtp.resend.com:465).".to_string(),
            MailProvider::Other => format!("{proto} rejected these credentials. Double-check your username, password, and server settings."),
        };
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return format!(
            "{proto} server timed out. Check your internet connection or try port 993 (IMAP) / 465 or 587 (SMTP)."
        );
    }
    if lower.contains("connection refused") || lower.contains("failed to lookup") || lower.contains("dns") {
        return format!(
            "Could not reach the {proto} server. Verify the server hostname and port."
        );
    }
    if lower.contains("tls") || lower.contains("certificate") || lower.contains("handshake") {
        return format!(
            "TLS handshake failed on {proto}. Verify whether this server uses Implicit TLS (993/465) or STARTTLS (143/587)."
        );
    }
    format!("{proto} connection failed: {raw}")
}
