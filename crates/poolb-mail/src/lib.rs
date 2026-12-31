//! `poolb-mail` — Mail protocols (IMAP/SMTP/MS Graph/JMAP), OAuth2 PKCE loopback,
//! 4-lane sync scheduler, zero-copy MIME parser, defense-in-depth HTML sanitizer &
//! tracker shield, SSRF-hardened image/bookmark proxy, deterministic rules engine,
//! iCalendar/vCard engines, LAN device sync, and high-level [`MailEngine`] facade.

pub mod calendar;
pub mod contacts;
pub mod engine;
pub mod graph;
pub mod imap;
pub mod jmap;
pub mod lan_sync;
pub mod mime;
pub mod oauth;
pub mod providers;
pub mod proxy;
pub mod resend;
pub mod rules;
pub mod sanitize;
pub mod smtp;
pub mod sync;
pub mod tls;

pub use calendar::{CalendarSyncClient, build_ics_event, build_ics_rsvp, expand_rrule_occurrences, parse_ics_events, parse_ics_invite};
pub use contacts::{ContactsEngine, UpcomingBirthday};
pub use engine::{MailEngine, MailStores};
pub use graph::{GraphDeltaResult, GraphMailClient, GraphSendAttachment, GraphSendMailPayload};
pub use imap::{IdleWakeSignal, ImapAuth, ImapCapabilities, ImapClient, ImapDeltaResult, ImapFetchedMessage, ImapFlagChange, ImapIdleWatcher, decode_modified_utf7, infer_mailbox_role};
pub use jmap::{JmapIdentity, JmapIdentityClient, JmapSession};
pub use lan_sync::{LanSyncEnvelope, LanSyncSession, PairingMode, PairingQrPayload, PendingLanHandshake, PoolbLanSync};
pub use mime::{ExtractedBlob, MimeParser, ParseContext, ParsedEmail, compute_thread_key, is_safe_inline_image_magic, normalize_subject, parse_auth_status};
pub use oauth::{OAuthCallbackResult, OAuthFlowConfig, OAuthLoopbackServer, OAuthTokenManager, PkceChallenge, StoredOAuthTokens, format_xoauth2_sasl_base64, format_xoauth2_sasl_bytes};
pub use providers::{DetectedProviderConfig, MxRecord, MxResolver, OAuthProviderEndpoints, ProviderRegistry, SystemMxResolver, ZohoRegion, detect_from_mx_records};
pub use proxy::{BookmarkFetcher, BookmarkMetadata, ImageProxy, ProxiedImage};
pub use resend::{RESEND_API_BASE, RESEND_SMTP_HOST, RESEND_SMTP_PORT, RESEND_SMTP_USERNAME, ResendClient, ResendEmailDetail, ResendEmailPage, ResendEmailSummary, ResendInbox, ResendInboxMessage, ResendInboxThread, ResendInboxThreadsPage, ResendKeyVerification};
pub use rules::{AiRuleEvaluator, RuleExecutionOutcome, RulesEngine, classify_category, is_mailing_list, is_noreply_or_bounce, is_self_or_plus_alias};
pub use sanitize::{HtmlSanitizer, SanitizeOptions, SanitizedEmailHtml, is_tracker_url};
pub use smtp::{MailDispatcher, OutboxWorker, OutgoingAttachment, SendOutcome, SmtpAuth, SmtpSender};
pub use sync::{FollowUpWorker, SnoozeWorker, SyncPriority, SyncScheduler, TransferRunner, compute_snooze_until};
pub use tls::{SsrfPolicy, build_http_client, build_ssrf_pinned_client, build_tls_config, build_tls_connector, ensure_ring_crypto_provider};
