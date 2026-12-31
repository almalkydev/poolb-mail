//! Pooled async SMTP transport (`lettre` + `rustls`/`ring` + `mail-builder`),
//! strict `Sent | NotSent | MaybeSent` delivery outcome classification (NEVER auto-retrying
//! `MaybeSent`!), and the 1-second `OutboxWorker` handling Undo Send, Scheduled Send,
//! crash-safe transient retries, and graceful shutdown flushing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use lettre::address::Envelope;
use lettre::transport::smtp::PoolConfig;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use mail_builder::MessageBuilder;
use mail_builder::headers::address::Address as MbAddress;
use poolb_core::ipc::SendMessageRequest;
use poolb_core::{
    AccountStore, AppEvent, EmailAddress, EventBus, MailAccount, MailStore, OutboxEntry, OutboxId,
    OutboxStatus, PoolbError, PoolbResult, TimestampMs, TlsMode, new_id, now_ms,
};
use secrecy::{ExposeSecret, SecretString};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::tls::ensure_ring_crypto_provider;

/// Maximum automatic retry attempts for transient `NotSent` errors.
pub const MAX_OUTBOX_ATTEMPTS: u32 = 30;

/// Retry interval between transient `NotSent` attempts (60 seconds).
pub const OUTBOX_RETRY_INTERVAL_MS: i64 = 60_000;

/// Graceful shutdown flush deadline for due/in-flight unscheduled messages (15 seconds).
pub const OUTBOX_SHUTDOWN_FLUSH_TIMEOUT: Duration = Duration::from_secs(15);

/// Maximum size of a single outgoing email attachment read from disk (25 MiB).
pub const MAX_OUTGOING_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;

/// Maximum combined attachment size across a single outgoing email (50 MiB).
pub const MAX_TOTAL_OUTGOING_ATTACHMENTS_BYTES: usize = 50 * 1024 * 1024;

/// Validates a local attachment file path before reading it into an outgoing MIME message.
///
/// Defends against arbitrary file exfiltration (e.g., Poolb's own SQLite DB, OS credential stores,
/// SSH/cloud keys, UNC/device paths, symlinks, and oversized memory exhaustion reads).
pub fn validate_outgoing_attachment_path(
    raw_path: &str,
    forbidden_roots: &[PathBuf],
) -> PoolbResult<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(PoolbError::InvalidInput(
            "attachment file path cannot be empty".to_string(),
        ));
    }

    // Reject Windows UNC shares (\\server\share) and Win32 device namespaces (\\.\..., \\?\PIPE\...).
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err(PoolbError::PermissionDenied(
            "UNC and device paths are not permitted as email attachments".to_string(),
        ));
    }

    let path = Path::new(trimmed);
    let sym_meta = std::fs::symlink_metadata(path).map_err(|e| {
        PoolbError::InvalidInput(format!("attachment path is unreadable ({trimmed}): {e}"))
    })?;
    if sym_meta.file_type().is_symlink() {
        return Err(PoolbError::PermissionDenied(
            "symbolic links cannot be attached directly to outgoing mail".to_string(),
        ));
    }
    if !sym_meta.is_file() {
        return Err(PoolbError::InvalidInput(
            "attachment path must point to a regular file".to_string(),
        ));
    }
    if sym_meta.len() > MAX_OUTGOING_ATTACHMENT_BYTES {
        return Err(PoolbError::InvalidInput(format!(
            "attachment exceeds {} MiB size limit",
            MAX_OUTGOING_ATTACHMENT_BYTES / (1024 * 1024)
        )));
    }

    let canonical = std::fs::canonicalize(path).map_err(|e| {
        PoolbError::InvalidInput(format!("failed to resolve attachment path: {e}"))
    })?;
    for root in forbidden_roots {
        if let Ok(canon_root) = std::fs::canonicalize(root)
            && canonical.starts_with(&canon_root)
        {
            return Err(PoolbError::PermissionDenied(
                "attaching files from Poolb Mail internal data directory is blocked".to_string(),
            ));
        }
    }

    let norm = canonical
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let filename = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if matches!(
        filename.as_str(),
        "poolb.db" | "poolb.db-wal" | "poolb.db-shm" | "id_rsa" | "id_ed25519" | "id_ecdsa"
    ) || filename.ends_with(".poolbbackup")
        || filename.ends_with(".bloopbackup")
    {
        return Err(PoolbError::PermissionDenied(
            "attaching sensitive database, backup, or private key files is blocked".to_string(),
        ));
    }

    const FORBIDDEN_PATH_SEGMENTS: &[&str] = &[
        "/.ssh/",
        "/.gnupg/",
        "/.aws/",
        "/.kube/",
        "/.azure/",
        "/poolbmail/",
        "/appdata/roaming/microsoft/credentials/",
        "/appdata/roaming/microsoft/protect/",
        "/appdata/local/google/chrome/user data/",
        "/appdata/local/microsoft/edge/user data/",
        "/windows/system32/config/",
    ];
    if FORBIDDEN_PATH_SEGMENTS.iter().any(|seg| norm.contains(seg)) {
        return Err(PoolbError::PermissionDenied(
            "attaching files from protected system or credential directories is blocked"
                .to_string(),
        ));
    }

    Ok(canonical)
}

/// SMTP authentication credentials.
#[derive(Clone)]
pub enum SmtpAuth {
    Password {
        username: String,
        password: SecretString,
    },
    XOAuth2 {
        email: String,
        access_token: SecretString,
    },
}

impl std::fmt::Debug for SmtpAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password { username, .. } => f
                .debug_struct("SmtpAuth::Password")
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::XOAuth2 { email, .. } => f
                .debug_struct("SmtpAuth::XOAuth2")
                .field("email", email)
                .field("access_token", &"[REDACTED]")
                .finish(),
        }
    }
}

/// Critical SMTP delivery outcome taxonomy.
///
/// - `Sent`: Server accepted message with 2xx status.
/// - `NotSent`: Failed before/during envelope or pre-DATA phase; safe to retry if `retryable`.
/// - `MaybeSent`: Connection/timeout broke ambiguously during/after `DATA` flush;
///   **MUST NEVER be auto-retried** to prevent duplicate emails!
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    Sent {
        rfc_message_id: String,
    },
    NotSent {
        error: String,
        retryable: bool,
    },
    MaybeSent {
        rfc_message_id: String,
        error: String,
    },
}

/// Attachment bytes resolved from disk/CAS for MIME assembly.
#[derive(Debug, Clone)]
pub struct OutgoingAttachment {
    pub filename: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// Abstract outgoing mail dispatcher (implemented by [`SmtpSender`] and mockable in tests).
#[async_trait]
pub trait MailDispatcher: Send + Sync {
    async fn dispatch(
        &self,
        account: &MailAccount,
        entry: &OutboxEntry,
        attachments: &[OutgoingAttachment],
    ) -> SendOutcome;
}

/// Pooled `lettre` SMTP sender strictly using `rustls` + `ring` + `mail-builder`.
#[derive(Debug, Default, Clone)]
pub struct SmtpSender;

impl SmtpSender {
    #[must_use]
    pub fn new() -> Self {
        ensure_ring_crypto_provider();
        Self
    }

    /// Builds an RFC 5322 MIME byte payload using `mail-builder` and returns `(rfc_message_id, bytes)`.
    pub fn build_rfc5322_message(
        from: &EmailAddress,
        entry: &OutboxEntry,
        attachments: &[OutgoingAttachment],
    ) -> PoolbResult<(String, Vec<u8>)> {
        let domain = from.domain();
        let host = if domain.is_empty() {
            "poolb.local"
        } else {
            domain
        };
        let rfc_msg_id = format!("{}@{host}", new_id());

        let mut builder = MessageBuilder::new()
            .message_id(rfc_msg_id.as_str())
            .from(to_mb_address(from))
            .subject(entry.subject.as_str());

        if !entry.to.is_empty() {
            let addrs: Vec<MbAddress<'_>> = entry.to.iter().map(to_mb_address).collect();
            builder = builder.to(addrs);
        }
        if !entry.cc.is_empty() {
            let addrs: Vec<MbAddress<'_>> = entry.cc.iter().map(to_mb_address).collect();
            builder = builder.cc(addrs);
        }
        if !entry.bcc.is_empty() {
            let addrs: Vec<MbAddress<'_>> = entry.bcc.iter().map(to_mb_address).collect();
            builder = builder.bcc(addrs);
        }
        if let Some(ref irt) = entry.in_reply_to
            && !irt.trim().is_empty()
        {
            builder = builder.in_reply_to(irt.trim());
        }
        if !entry.references.is_empty() {
            let refs: Vec<&str> = entry.references.iter().map(String::as_str).collect();
            builder = builder.references(refs);
        }

        if !entry.plain_body.is_empty() {
            builder = builder.text_body(entry.plain_body.as_str());
        }
        if !entry.html_body.is_empty() {
            builder = builder.html_body(entry.html_body.as_str());
        }
        if entry.plain_body.is_empty() && entry.html_body.is_empty() {
            builder = builder.text_body("");
        }

        for att in attachments {
            builder = builder.attachment(
                att.content_type.as_str(),
                att.filename.as_str(),
                att.bytes.as_slice(),
            );
        }

        let bytes = builder
            .write_to_vec()
            .map_err(|e| PoolbError::Protocol(format!("failed building RFC 5322 MIME: {e}")))?;
        Ok((format!("<{rfc_msg_id}>"), bytes))
    }

    /// Builds a pooled `lettre::AsyncSmtpTransport` configured with strict `rustls` + `ring`.
    pub fn build_transport(
        host: &str,
        port: u16,
        tls_mode: TlsMode,
        auth: &SmtpAuth,
    ) -> PoolbResult<AsyncSmtpTransport<Tokio1Executor>> {
        ensure_ring_crypto_provider();
        let tls_params = TlsParameters::new_rustls(host.to_string())
            .map_err(|e| PoolbError::Network(format!("SMTP TLS config failed ({host}): {e}")))?;

        let mut builder = match tls_mode {
            TlsMode::ImplicitTls => {
                AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
                    .port(port)
                    .tls(Tls::Wrapper(tls_params))
            }
            TlsMode::StartTls => {
                AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
                    .port(port)
                    .tls(Tls::Required(tls_params))
            }
        };

        builder = builder
            .timeout(Some(Duration::from_secs(60)))
            .pool_config(PoolConfig::new().max_size(4).idle_timeout(Duration::from_secs(90)));

        builder = match auth {
            SmtpAuth::Password { username, password } => builder
                .credentials(Credentials::new(
                    username.clone(),
                    password.expose_secret().to_string(),
                ))
                .authentication(vec![Mechanism::Plain, Mechanism::Login]),
            SmtpAuth::XOAuth2 {
                email,
                access_token,
            } => builder
                .credentials(Credentials::new(
                    email.clone(),
                    access_token.expose_secret().to_string(),
                ))
                .authentication(vec![Mechanism::Xoauth2]),
        };

        Ok(builder.build())
    }

    /// Verifies SMTP connectivity, TLS handshake, and authentication.
    pub async fn test_connection(
        host: &str,
        port: u16,
        tls_mode: TlsMode,
        auth: &SmtpAuth,
    ) -> PoolbResult<bool> {
        let transport = Self::build_transport(host, port, tls_mode, auth)?;
        transport
            .test_connection()
            .await
            .map_err(|e| PoolbError::Network(format!("SMTP connection test failed: {e}")))
    }

    /// Sends an email via SMTP and classifies any failure into `NotSent` vs `MaybeSent`.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_via_smtp(
        &self,
        host: &str,
        port: u16,
        tls_mode: TlsMode,
        auth: &SmtpAuth,
        from: &EmailAddress,
        entry: &OutboxEntry,
        attachments: &[OutgoingAttachment],
    ) -> SendOutcome {
        self.send_via_smtp_with_mime(host, port, tls_mode, auth, from, entry, attachments)
            .await
            .0
    }

    /// Sends an email via SMTP and also returns the assembled RFC 5322 bytes on success so
    /// non-auto-saving IMAP providers can `IMAP APPEND` the exact sent message to `Sent`.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_via_smtp_with_mime(
        &self,
        host: &str,
        port: u16,
        tls_mode: TlsMode,
        auth: &SmtpAuth,
        from: &EmailAddress,
        entry: &OutboxEntry,
        attachments: &[OutgoingAttachment],
    ) -> (SendOutcome, Option<Vec<u8>>) {
        let (rfc_msg_id, raw_mime) = match Self::build_rfc5322_message(from, entry, attachments) {
            Ok(pair) => pair,
            Err(e) => {
                return (
                    SendOutcome::NotSent {
                        error: e.to_string(),
                        retryable: false,
                    },
                    None,
                );
            }
        };

        let sender_addr = match from.email.parse::<lettre::Address>() {
            Ok(a) => a,
            Err(e) => {
                return (
                    SendOutcome::NotSent {
                        error: format!("invalid sender address '{}': {e}", from.email),
                        retryable: false,
                    },
                    None,
                );
            }
        };

        let mut recipients = Vec::new();
        for r in entry.to.iter().chain(&entry.cc).chain(&entry.bcc) {
            match r.email.parse::<lettre::Address>() {
                Ok(a) => recipients.push(a),
                Err(e) => {
                    return (
                        SendOutcome::NotSent {
                            error: format!("invalid recipient address '{}': {e}", r.email),
                            retryable: false,
                        },
                        None,
                    );
                }
            }
        }
        if recipients.is_empty() {
            return (
                SendOutcome::NotSent {
                    error: "cannot send email with zero recipients".to_string(),
                    retryable: false,
                },
                None,
            );
        }

        let envelope = match Envelope::new(Some(sender_addr), recipients) {
            Ok(env) => env,
            Err(e) => {
                return (
                    SendOutcome::NotSent {
                        error: format!("invalid SMTP envelope: {e}"),
                        retryable: false,
                    },
                    None,
                );
            }
        };

        let transport = match Self::build_transport(host, port, tls_mode, auth) {
            Ok(t) => t,
            Err(e) => {
                return (
                    SendOutcome::NotSent {
                        error: e.to_string(),
                        retryable: true,
                    },
                    None,
                );
            }
        };

        match transport.send_raw(&envelope, &raw_mime).await {
            Ok(_) => (
                SendOutcome::Sent {
                    rfc_message_id: rfc_msg_id,
                },
                Some(raw_mime),
            ),
            Err(err) => (classify_smtp_error(err, rfc_msg_id), None),
        }
    }
}

/// Classifies a `lettre` SMTP error into `NotSent` vs `MaybeSent`.
///
/// If a timeout or unexpected EOF/connection-reset occurred after `DATA` transmission may have
/// started, we return `MaybeSent` so the outbox NEVER auto-retries and duplicates the email.
fn classify_smtp_error(err: lettre::transport::smtp::Error, rfc_msg_id: String) -> SendOutcome {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();

    if err.is_permanent() {
        return SendOutcome::NotSent {
            error: msg,
            retryable: false,
        };
    }

    if err.is_timeout()
        || lower.contains("unexpected eof")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
    {
        return SendOutcome::MaybeSent {
            rfc_message_id: rfc_msg_id,
            error: format!(
                "SMTP connection ended ambiguously during delivery; please verify Sent folder before retrying ({msg})"
            ),
        };
    }

    if err.is_transient() || lower.contains("temporar") || lower.contains("try again") {
        return SendOutcome::NotSent {
            error: msg,
            retryable: true,
        };
    }

    // Auth / TLS / DNS errors before DATA are definitely NotSent.
    let retryable = !lower.contains("auth") && !lower.contains("credentials");
    SendOutcome::NotSent {
        error: msg,
        retryable,
    }
}

fn to_mb_address(addr: &EmailAddress) -> MbAddress<'_> {
    match addr.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => (name, addr.email.as_str()).into(),
        None => addr.email.as_str().into(),
    }
}

/// Durable 1-second Outbox worker handling Undo Send hold windows, Scheduled Send,
/// transient retries, `MaybeSent` duplicate-prevention, and graceful shutdown flush.
pub struct OutboxWorker {
    mail_store: Arc<dyn MailStore>,
    account_store: Arc<dyn AccountStore>,
    events: Arc<dyn EventBus>,
    dispatcher: Arc<dyn MailDispatcher>,
}

impl OutboxWorker {
    #[must_use]
    pub fn new(
        mail_store: Arc<dyn MailStore>,
        account_store: Arc<dyn AccountStore>,
        events: Arc<dyn EventBus>,
        dispatcher: Arc<dyn MailDispatcher>,
    ) -> Self {
        Self {
            mail_store,
            account_store,
            events,
            dispatcher,
        }
    }

    /// Enqueues a `SendMessageRequest` into the durable Outbox respecting Undo Send delay
    /// or user-chosen Scheduled Send timestamp.
    pub async fn enqueue_send(
        &self,
        req: &SendMessageRequest,
        default_undo_secs: u16,
    ) -> PoolbResult<OutboxEntry> {
        let now = now_ms();
        let (status, undo_until, scheduled_at, send_at) = if let Some(sched) = req.scheduled_at {
            if sched > now {
                (OutboxStatus::Scheduled, None, Some(sched), sched)
            } else {
                (OutboxStatus::PendingUndo, None, None, now)
            }
        } else {
            let delay_secs = i64::from(req.undo_delay_secs.unwrap_or(default_undo_secs));
            if delay_secs > 0 {
                let until = now + delay_secs * 1000;
                (OutboxStatus::PendingUndo, Some(until), None, until)
            } else {
                (OutboxStatus::PendingUndo, None, None, now)
            }
        };

        let entry = OutboxEntry {
            id: new_id(),
            account_id: req.account_id.clone(),
            alias_id: req.alias_id.clone(),
            draft_id: req.draft_id.clone(),
            status,
            undo_until,
            scheduled_at,
            send_at,
            attempts: 0,
            last_attempt_at: None,
            failure_reason: None,
            reopens_compose: false,
            to: req.to.clone(),
            cc: req.cc.clone(),
            bcc: req.bcc.clone(),
            subject: req.subject.clone(),
            html_body: req.html_body.clone(),
            plain_body: req.plain_body.clone(),
            in_reply_to: req.in_reply_to.clone(),
            references: req.references.clone(),
            answering_message_id: req.answering_message_id.clone(),
            attachments: req.attachments.clone(),
            created_at: now,
            updated_at: now,
        };

        self.mail_store.upsert_outbox_entry(&entry).await?;
        self.events.emit(AppEvent::OutboxUpdated {
            entry: Box::new(entry.clone()),
        });
        Ok(entry)
    }

    /// Cancels an outbox entry while it is still in `PendingUndo` or `Scheduled` state
    /// (zero network dispatch!). Returns the cancelled entry so Compose can reopen it.
    pub async fn cancel_outbox_entry(&self, id: &OutboxId) -> PoolbResult<OutboxEntry> {
        let entry = self
            .mail_store
            .get_outbox_entry(id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("outbox entry {id} not found")))?;

        match entry.status {
            OutboxStatus::PendingUndo | OutboxStatus::Scheduled => {
                self.mail_store.delete_outbox_entry(id).await?;
                Ok(entry)
            }
            other => Err(PoolbError::InvalidInput(format!(
                "cannot cancel outbox entry in state {other:?}"
            ))),
        }
    }

    /// Processes all due outbox entries at timestamp `now`.
    pub async fn tick_once(&self, now: TimestampMs) -> PoolbResult<u32> {
        let due = self.mail_store.list_due_outbox_entries(now).await?;
        let mut processed = 0u32;

        for mut entry in due {
            // CRITICAL: Never auto-retry Sent, Failed, Sending, or MaybeSent!
            if !matches!(
                entry.status,
                OutboxStatus::PendingUndo | OutboxStatus::Scheduled
            ) {
                continue;
            }
            if entry.send_at > now {
                continue;
            }
            if let Some(last) = entry.last_attempt_at
                && entry.attempts > 0
                && now < last + OUTBOX_RETRY_INTERVAL_MS
            {
                continue;
            }

            let Some(account) = self.account_store.get_account(&entry.account_id).await? else {
                entry.status = OutboxStatus::Failed;
                entry.failure_reason = Some("Sending account no longer exists".to_string());
                entry.reopens_compose = true;
                entry.updated_at = now;
                self.mail_store.upsert_outbox_entry(&entry).await?;
                self.events.emit(AppEvent::OutboxUpdated {
                    entry: Box::new(entry),
                });
                continue;
            };

            entry.status = OutboxStatus::Sending;
            entry.attempts = entry.attempts.saturating_add(1);
            entry.last_attempt_at = Some(now);
            entry.updated_at = now;
            self.mail_store.upsert_outbox_entry(&entry).await?;
            self.events.emit(AppEvent::OutboxUpdated {
                entry: Box::new(entry.clone()),
            });

            // Load attachment bytes from CAS blob store or validated local file path.
            let mut resolved_atts = Vec::new();
            let mut total_att_bytes: usize = 0;
            let mut att_error: Option<String> = None;
            for att in &entry.attachments {
                if let Some(ref hash) = att.blob_hash
                    && let Ok(Some(bytes)) = self.mail_store.get_blob(hash).await
                {
                    if bytes.len() as u64 > MAX_OUTGOING_ATTACHMENT_BYTES
                        || total_att_bytes.saturating_add(bytes.len())
                            > MAX_TOTAL_OUTGOING_ATTACHMENTS_BYTES
                    {
                        att_error = Some("Attachment size exceeds maximum outgoing limit".to_string());
                        break;
                    }
                    total_att_bytes = total_att_bytes.saturating_add(bytes.len());
                    resolved_atts.push(OutgoingAttachment {
                        filename: att.filename.clone(),
                        content_type: att.content_type.clone(),
                        bytes,
                    });
                } else if let Some(ref path) = att.file_path {
                    match validate_outgoing_attachment_path(path, &[]) {
                        Ok(safe_path) => match tokio::fs::read(&safe_path).await {
                            Ok(bytes) => {
                                if bytes.len() as u64 > MAX_OUTGOING_ATTACHMENT_BYTES
                                    || total_att_bytes.saturating_add(bytes.len())
                                        > MAX_TOTAL_OUTGOING_ATTACHMENTS_BYTES
                                {
                                    att_error = Some(
                                        "Attachment size exceeds maximum outgoing limit".to_string(),
                                    );
                                    break;
                                }
                                total_att_bytes = total_att_bytes.saturating_add(bytes.len());
                                resolved_atts.push(OutgoingAttachment {
                                    filename: att.filename.clone(),
                                    content_type: att.content_type.clone(),
                                    bytes,
                                });
                            }
                            Err(e) => {
                                att_error = Some(format!(
                                    "Could not read attachment '{}': {e}",
                                    att.filename
                                ));
                                break;
                            }
                        },
                        Err(e) => {
                            att_error = Some(e.to_string());
                            break;
                        }
                    }
                }
            }

            if let Some(reason) = att_error {
                warn!(outbox_id = %entry.id, error = %reason, "Blocked or invalid outgoing attachment");
                entry.status = OutboxStatus::Failed;
                entry.failure_reason = Some(reason);
                entry.reopens_compose = true;
                entry.updated_at = now_ms();
                self.mail_store.upsert_outbox_entry(&entry).await?;
                self.events.emit(AppEvent::OutboxUpdated {
                    entry: Box::new(entry),
                });
                processed = processed.saturating_add(1);
                continue;
            }

            let outcome = self
                .dispatcher
                .dispatch(&account, &entry, &resolved_atts)
                .await;

            let finished_at = now_ms();
            match outcome {
                SendOutcome::Sent { rfc_message_id } => {
                    info!(outbox_id = %entry.id, msg_id = %rfc_message_id, "Outbox message sent");
                    entry.status = OutboxStatus::Sent;
                    entry.failure_reason = None;
                    entry.updated_at = finished_at;
                    self.mail_store.upsert_outbox_entry(&entry).await?;
                    if let Some(ref draft_id) = entry.draft_id {
                        let _ = self.mail_store.delete_draft(draft_id).await;
                    }
                    self.events.emit(AppEvent::OutboxUpdated {
                        entry: Box::new(entry),
                    });
                }
                SendOutcome::MaybeSent {
                    rfc_message_id,
                    error,
                } => {
                    // NEVER auto-retry MaybeSent!
                    warn!(outbox_id = %entry.id, msg_id = %rfc_message_id, error = %error, "Outbox message MaybeSent — halting retries");
                    entry.status = OutboxStatus::MaybeSent;
                    entry.failure_reason = Some(error);
                    entry.reopens_compose = false;
                    entry.updated_at = finished_at;
                    self.mail_store.upsert_outbox_entry(&entry).await?;
                    self.events.emit(AppEvent::OutboxUpdated {
                        entry: Box::new(entry),
                    });
                }
                SendOutcome::NotSent { error, retryable } => {
                    if retryable && entry.attempts < MAX_OUTBOX_ATTEMPTS {
                        warn!(outbox_id = %entry.id, attempt = entry.attempts, error = %error, "Transient SMTP error; scheduling retry");
                        entry.status = if entry.scheduled_at.is_some() {
                            OutboxStatus::Scheduled
                        } else {
                            OutboxStatus::PendingUndo
                        };
                        entry.send_at = finished_at + OUTBOX_RETRY_INTERVAL_MS;
                        entry.failure_reason = Some(error);
                        entry.updated_at = finished_at;
                    } else {
                        error!(outbox_id = %entry.id, error = %error, "Fatal SMTP send error");
                        entry.status = OutboxStatus::Failed;
                        entry.failure_reason = Some(error);
                        entry.reopens_compose = true;
                        entry.updated_at = finished_at;
                    }
                    self.mail_store.upsert_outbox_entry(&entry).await?;
                    self.events.emit(AppEvent::OutboxUpdated {
                        entry: Box::new(entry),
                    });
                }
            }
            processed = processed.saturating_add(1);
        }

        Ok(processed)
    }

    /// Recovers any stale `Sending` entries left behind by a hard crash/power loss by moving
    /// them to `MaybeSent` (never auto-retrying ambiguously transmitted mail!).
    pub async fn recover_crashed_sending(&self) -> PoolbResult<u32> {
        let all = self.mail_store.list_outbox().await?;
        let now = now_ms();
        let mut recovered = 0u32;
        for mut entry in all {
            if entry.status == OutboxStatus::Sending {
                warn!(outbox_id = %entry.id, "Recovering interrupted Outbox Sending entry as MaybeSent");
                entry.status = OutboxStatus::MaybeSent;
                entry.failure_reason = Some(
                    "App closed while sending this message. Check your Sent folder before retrying."
                        .to_string(),
                );
                entry.updated_at = now;
                self.mail_store.upsert_outbox_entry(&entry).await?;
                self.events.emit(AppEvent::OutboxUpdated {
                    entry: Box::new(entry),
                });
                recovered = recovered.saturating_add(1);
            }
        }
        Ok(recovered)
    }

    /// Runs the 1-second outbox tick loop until `cancel` triggers, then performs a graceful
    /// shutdown flush (up to 15s) for any ready unscheduled sends.
    pub async fn run(self: Arc<Self>, cancel: CancellationToken) {
        if let Err(e) = self.recover_crashed_sending().await {
            warn!(error = %e, "OutboxWorker startup crash recovery failed");
        }
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = interval.tick() => {
                    if let Err(e) = self.tick_once(now_ms()).await {
                        warn!(error = %e, "OutboxWorker tick error");
                    }
                }
            }
        }
        // Graceful shutdown flush for due entries.
        let _ = tokio::time::timeout(
            OUTBOX_SHUTDOWN_FLUSH_TIMEOUT,
            self.tick_once(now_ms() + 30_000),
        )
        .await;
    }
}
