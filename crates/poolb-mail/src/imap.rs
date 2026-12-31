//! Async IMAP4rev1 client (`async-imap` over `tokio-rustls` with `rustls` + `ring` +
//! `rustls-platform-verifier`), `CONDSTORE`/`QRESYNC` delta fetch, Gmail `X-GM-EXT-1`
//! (`X-GM-THRID`, `X-GM-LABELS`), RFC 3501 Modified UTF-7 decoding, `SPECIAL-USE`
//! folder role inference, and persistent `IDLE` watcher (4-minute re-IDLE / 30-second
//! `NOOP` fallback + exponential jitter reconnect).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use async_imap::types::{Flag, Mailbox, NameAttribute};
use async_imap::{Authenticator, Client, Session};
use backoff::ExponentialBackoff;
use backoff::backoff::Backoff;
use futures_util::TryStreamExt;
use poolb_core::{
    AccountId, Folder, MailAccount, MailboxRole, PoolbError, PoolbResult, TlsMode,
};
use rustls::pki_types::ServerName;
use secrecy::{ExposeSecret, SecretString};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::client::TlsStream;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::oauth::format_xoauth2_sasl_bytes;
use crate::tls::build_tls_connector;

/// RFC 2177 safe re-IDLE interval (4 minutes — well below typical 5-29 min NAT drops).
pub const IMAP_IDLE_CYCLE_DURATION: Duration = Duration::from_secs(4 * 60);

/// Fallback `NOOP` polling interval when the server does not advertise `IDLE`.
pub const IMAP_NOOP_POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Burst coalescing quiet period after an `IDLE` untagged arrival.
pub const IDLE_COALESCE_QUIET: Duration = Duration::from_millis(400);

/// Maximum burst coalescing delay before triggering a sync pass.
pub const IDLE_COALESCE_MAX: Duration = Duration::from_millis(2500);

/// IMAP authentication credentials.
#[derive(Clone)]
pub enum ImapAuth {
    Password {
        username: String,
        password: SecretString,
    },
    XOAuth2 {
        email: String,
        access_token: SecretString,
    },
}

impl std::fmt::Debug for ImapAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password { username, .. } => f
                .debug_struct("ImapAuth::Password")
                .field("username", username)
                .field("password", &"[REDACTED]")
                .finish(),
            Self::XOAuth2 { email, .. } => f
                .debug_struct("ImapAuth::XOAuth2")
                .field("email", email)
                .field("access_token", &"[REDACTED]")
                .finish(),
        }
    }
}

struct XOAuth2Authenticator {
    payload: Vec<u8>,
}

impl Authenticator for XOAuth2Authenticator {
    type Response = Vec<u8>;

    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        self.payload.clone()
    }
}

/// Capabilities advertised by the connected IMAP server.
#[derive(Debug, Clone, Default)]
pub struct ImapCapabilities {
    pub idle: bool,
    pub condstore: bool,
    pub qresync: bool,
    pub gmail_ext: bool,
    pub uidplus: bool,
    pub move_ext: bool,
    pub special_use: bool,
}

/// Lightweight message metadata fetched during `CONDSTORE` / delta sync.
#[derive(Debug, Clone)]
pub struct ImapFetchedMessage {
    pub uid: u32,
    pub modseq: Option<u64>,
    pub size: Option<u32>,
    pub internal_date_ms: Option<i64>,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_answered: bool,
    pub is_draft: bool,
    pub is_forwarded: bool,
    pub gmail_thread_id: Option<u64>,
    pub gmail_labels: Vec<String>,
    pub raw_rfc822: Option<Vec<u8>>,
}

/// Lightweight flag update returned by `CONDSTORE` `CHANGEDSINCE` queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapFlagChange {
    pub uid: u32,
    pub is_read: bool,
    pub is_starred: bool,
    pub is_answered: bool,
}

/// Delta sync result for a single IMAP mailbox.
#[derive(Debug, Clone)]
pub struct ImapDeltaResult {
    pub uid_validity: u32,
    pub uid_next: u32,
    pub highest_modseq: Option<u64>,
    pub exists: u32,
    pub unseen: Option<u32>,
    pub full_resync_required: bool,
    pub messages: Vec<ImapFetchedMessage>,
    /// Lightweight flag updates for already-synced UIDs whose flags changed via `CONDSTORE`.
    pub flag_updates: Vec<ImapFlagChange>,
    /// True if more new UIDs exist above the fetched window (caller should NOT jump `uid_next`
    /// past unfetched messages).
    pub has_more_new: bool,
}

/// High-level async IMAP4rev1 session wrapper strictly over TLS (`tokio-rustls`).
pub struct ImapClient {
    session: Session<TlsStream<TcpStream>>,
    capabilities: ImapCapabilities,
}

impl ImapClient {
    /// Connects to an IMAP server using strict `rustls` (`ring`) + `rustls-platform-verifier`
    /// TLS (either Implicit TLS on 993 or STARTTLS upgrade), authenticates, and inspects capabilities.
    pub async fn connect(
        host: &str,
        port: u16,
        tls_mode: TlsMode,
        auth: &ImapAuth,
    ) -> PoolbResult<Self> {
        let tcp = tokio::time::timeout(
            Duration::from_secs(20),
            TcpStream::connect((host, port)),
        )
        .await
        .map_err(|_| PoolbError::Timeout(format!("IMAP connect timed out to {host}:{port}")))?
        .map_err(|e| PoolbError::Network(format!("IMAP TCP connect failed ({host}:{port}): {e}")))?;

        let _ = tcp.set_nodelay(true);

        let tls_stream = match tls_mode {
            TlsMode::ImplicitTls => upgrade_to_tls(tcp, host).await?,
            TlsMode::StartTls => {
                let upgraded = negotiate_starttls(tcp, host).await?;
                upgrade_to_tls(upgraded, host).await?
            }
        };

        let mut client = Client::new(tls_stream);
        // Read initial server greeting banner.
        let _greeting = client
            .read_response()
            .await
            .map_err(|e| PoolbError::Protocol(format!("failed reading IMAP greeting: {e}")))?
            .ok_or_else(|| PoolbError::Protocol("IMAP server closed before greeting".into()))?;

        let mut session = match auth {
            ImapAuth::Password { username, password } => client
                .login(username, password.expose_secret())
                .await
                .map_err(|(e, _)| map_imap_auth_error(e))?,
            ImapAuth::XOAuth2 {
                email,
                access_token,
            } => {
                let sasl = format_xoauth2_sasl_bytes(email, access_token.expose_secret());
                let authenticator = XOAuth2Authenticator {
                    payload: sasl.to_vec(),
                };
                client
                    .authenticate("XOAUTH2", authenticator)
                    .await
                    .map_err(|(e, _)| map_imap_auth_error(e))?
            }
        };

        let caps = query_capabilities(&mut session).await?;
        Ok(Self {
            session,
            capabilities: caps,
        })
    }

    /// Tests IMAP connectivity and authentication cleanly, then logs out.
    pub async fn test_connection(
        host: &str,
        port: u16,
        tls_mode: TlsMode,
        auth: &ImapAuth,
    ) -> PoolbResult<ImapCapabilities> {
        let client = Self::connect(host, port, tls_mode, auth).await?;
        let caps = client.capabilities.clone();
        let _ = client.logout().await;
        Ok(caps)
    }

    #[must_use]
    pub fn capabilities(&self) -> &ImapCapabilities {
        &self.capabilities
    }

    /// Lists all folders on the server, decodes Modified UTF-7 names, infers `MailboxRole`
    /// from `SPECIAL-USE` attributes or folder names, and fetches `STATUS (MESSAGES UNSEEN)`.
    pub async fn list_folders(&mut self, account_id: &AccountId) -> PoolbResult<Vec<Folder>> {
        let names: Vec<_> = {
            let stream = self
                .session
                .list(Some(""), Some("*"))
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP LIST failed: {e}")))?;
            stream
                .try_collect()
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP LIST stream error: {e}")))?
        };

        let mut folders = Vec::with_capacity(names.len());
        for (idx, item) in names.into_iter().enumerate() {
            let raw_path = item.name().to_string();
            let delimiter = item.delimiter().map(str::to_string);
            let attrs = item.attributes();
            let is_selectable = !attrs.iter().any(|a| matches!(a, NameAttribute::NoSelect));
            let decoded_path = decode_modified_utf7(&raw_path);
            let display_name = delimiter
                .as_deref()
                .and_then(|d| decoded_path.rsplit(d).next())
                .unwrap_or(&decoded_path)
                .to_string();
            let role = infer_mailbox_role(attrs, &decoded_path);

            let is_system_role = matches!(
                role,
                MailboxRole::Inbox
                    | MailboxRole::Drafts
                    | MailboxRole::Sent
                    | MailboxRole::Archive
                    | MailboxRole::Junk
                    | MailboxRole::Trash
                    | MailboxRole::Flagged
            );

            // Only query STATUS on primary system folders to avoid 100+ sequential
            // round-trips on large Gmail label trees during initial sync.
            let (total_count, unread_count) = if is_selectable && is_system_role {
                match tokio::time::timeout(
                    Duration::from_secs(5),
                    self.session.status(&raw_path, "(MESSAGES UNSEEN)"),
                )
                .await
                {
                    Ok(Ok(st)) => (st.exists, st.unseen.unwrap_or(0)),
                    _ => (0, 0),
                }
            } else {
                (0, 0)
            };

            let folder_id = format!(
                "fld_{}",
                &blake3::hash(format!("{account_id}:{raw_path}").as_bytes()).to_hex()[..20]
            );

            folders.push(Folder {
                id: folder_id,
                account_id: account_id.clone(),
                path: raw_path,
                name: display_name,
                delimiter,
                role,
                is_selectable,
                show_in_sidebar: true,
                uid_validity: 0,
                uid_next: 0,
                highest_modseq: None,
                delta_link: None,
                unread_count,
                total_count,
                sort_order: idx as i32,
            });
        }

        Ok(folders)
    }

    /// Selects `mailbox_path` and fetches a bounded sequence-number window counting back from
    /// the newest message (`offset_from_newest = 0` starts at `EXISTS`).
    ///
    /// This avoids downloading the entire mailbox (`1:*`) on initial sync and enables instant
    /// progressive multi-chunk sync (e.g. newest 25 first, then 25..50, 50..75, etc.).
    pub async fn fetch_recent_window(
        &mut self,
        mailbox_path: &str,
        offset_from_newest: u32,
        count: usize,
        include_body: bool,
    ) -> PoolbResult<ImapDeltaResult> {
        let mb: Mailbox = tokio::time::timeout(Duration::from_secs(20), async {
            if self.capabilities.condstore {
                self.session
                    .select_condstore(mailbox_path)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP SELECT CONDSTORE failed: {e}")))
            } else {
                self.session
                    .select(mailbox_path)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP SELECT failed: {e}")))
            }
        })
        .await
        .map_err(|_| PoolbError::Timeout(format!("IMAP SELECT timed out for {mailbox_path}")))??;

        let uid_validity = mb.uid_validity.unwrap_or(0);
        let uid_next = mb.uid_next.unwrap_or(1);
        let highest_modseq = mb.highest_modseq;

        if mb.exists == 0 || count == 0 || offset_from_newest >= mb.exists {
            return Ok(ImapDeltaResult {
                uid_validity,
                uid_next,
                highest_modseq,
                exists: mb.exists,
                unseen: mb.unseen,
                full_resync_required: false,
                messages: Vec::new(),
                flag_updates: Vec::new(),
                has_more_new: false,
            });
        }

        let end_seq = mb.exists.saturating_sub(offset_from_newest);
        let span = u32::try_from(count.saturating_sub(1)).unwrap_or(u32::MAX);
        let start_seq = end_seq.saturating_sub(span).max(1);
        let seq_set = format!("{start_seq}:{end_seq}");
        let fetch_attr = self.build_fetch_attr(include_body, None);

        let fetched: Vec<_> = tokio::time::timeout(Duration::from_secs(45), async {
            let stream = self
                .session
                .fetch(&seq_set, &fetch_attr)
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP FETCH {seq_set} failed: {e}")))?;
            stream
                .try_collect()
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP FETCH stream error: {e}")))
        })
        .await
        .map_err(|_| PoolbError::Timeout(format!("IMAP FETCH timed out for {mailbox_path}")))??;

        let messages = Self::parse_fetched_items(fetched, count);
        let effective_uid_next = messages
            .iter()
            .map(|m| m.uid.saturating_add(1))
            .max()
            .map_or(uid_next, |m| uid_next.max(m));
        Ok(ImapDeltaResult {
            uid_validity,
            uid_next: effective_uid_next,
            highest_modseq,
            exists: mb.exists,
            unseen: mb.unseen,
            full_resync_required: false,
            messages,
            flag_updates: Vec::new(),
            has_more_new: false,
        })
    }

    fn build_fetch_attr(&self, include_body: bool, changed_since: Option<u64>) -> String {
        let mut query_items = vec!["UID", "FLAGS", "INTERNALDATE", "RFC822.SIZE"];
        if self.capabilities.condstore {
            query_items.push("MODSEQ");
        }
        if self.capabilities.gmail_ext {
            query_items.push("X-GM-LABELS");
        }
        if include_body {
            query_items.push("BODY.PEEK[]");
        } else {
            query_items.push("BODY.PEEK[HEADER]");
        }

        if self.capabilities.condstore
            && let Some(modseq) = changed_since
            && modseq > 0
        {
            format!("({}) (CHANGEDSINCE {modseq})", query_items.join(" "))
        } else {
            format!("({})", query_items.join(" "))
        }
    }

    /// Merges interleaved untagged `FETCH` responses sharing the same UID (e.g. a server sending
    /// a `FLAGS`/`MODSEQ` update interleaved with `BODY[]`) so no message body is ever lost.
    fn parse_fetched_items(
        fetched: Vec<async_imap::types::Fetch>,
        max_messages: usize,
    ) -> Vec<ImapFetchedMessage> {
        let mut by_uid: std::collections::BTreeMap<u32, ImapFetchedMessage> =
            std::collections::BTreeMap::new();
        for item in fetched {
            let Some(uid) = item.uid else {
                continue;
            };
            let mut is_read = false;
            let mut is_starred = false;
            let mut is_answered = false;
            let mut is_draft = false;
            let mut is_forwarded = false;

            for flag in item.flags() {
                match flag {
                    Flag::Seen => is_read = true,
                    Flag::Flagged => is_starred = true,
                    Flag::Answered => is_answered = true,
                    Flag::Draft => is_draft = true,
                    Flag::Custom(c) if c.eq_ignore_ascii_case("$Forwarded") => {
                        is_forwarded = true;
                    }
                    _ => {}
                }
            }

            let gmail_labels: Vec<String> = item
                .gmail_labels()
                .map(|labels| labels.iter().map(|l| l.to_string()).collect())
                .unwrap_or_default();

            let raw_rfc822 = item
                .body()
                .or_else(|| item.header())
                .map(|b| b.to_vec());

            by_uid
                .entry(uid)
                .and_modify(|existing| {
                    if existing.raw_rfc822.is_none() && raw_rfc822.is_some() {
                        existing.raw_rfc822 = raw_rfc822.clone();
                    }
                    if existing.modseq.is_none() {
                        existing.modseq = item.modseq;
                    }
                    if existing.size.is_none() {
                        existing.size = item.size;
                    }
                    if existing.internal_date_ms.is_none() {
                        existing.internal_date_ms =
                            item.internal_date().map(|d| d.timestamp_millis());
                    }
                    if existing.gmail_labels.is_empty() && !gmail_labels.is_empty() {
                        existing.gmail_labels = gmail_labels.clone();
                    }
                    existing.is_read |= is_read;
                    existing.is_starred |= is_starred;
                    existing.is_answered |= is_answered;
                    existing.is_draft |= is_draft;
                    existing.is_forwarded |= is_forwarded;
                })
                .or_insert_with(|| ImapFetchedMessage {
                    uid,
                    modseq: item.modseq,
                    size: item.size,
                    internal_date_ms: item.internal_date().map(|d| d.timestamp_millis()),
                    is_read,
                    is_starred,
                    is_answered,
                    is_draft,
                    is_forwarded,
                    // Note: async-imap 0.12 only exposes X-GM-MSGID (per-message, not per-thread);
                    // leave gmail_thread_id None so RFC References/In-Reply-To/Subject threads accurately.
                    gmail_thread_id: None,
                    gmail_labels,
                    raw_rfc822,
                });
        }

        // Return newest UIDs first, bounded to `max_messages`.
        by_uid
            .into_values()
            .rev()
            .take(max_messages)
            .collect()
    }

    /// Performs a zero-loss `CONDSTORE` / UID delta sync on `mailbox_path`.
    ///
    /// - Initial syncs (`known_uid_next <= 1` or `UIDVALIDITY` reset) fetch ONLY the bounded
    ///   newest sequence range `(EXISTS - max_messages + 1):EXISTS` instead of `1:*`.
    /// - Incremental syncs handle servers that omit `UIDNEXT`, fetch ALL new UIDs in safe
    ///   25-message chunks via `UID SEARCH` + `UID FETCH`, never advance `uid_next` past
    ///   unfetched messages, and sync `CONDSTORE` flag updates (`\Seen`, `\Flagged`) when
    ///   `HIGHESTMODSEQ` advanced.
    pub async fn fetch_delta(
        &mut self,
        mailbox_path: &str,
        known_uid_validity: u32,
        known_uid_next: u32,
        known_highest_modseq: Option<u64>,
        include_body: bool,
        max_messages: usize,
    ) -> PoolbResult<ImapDeltaResult> {
        let mb: Mailbox = tokio::time::timeout(Duration::from_secs(20), async {
            if self.capabilities.condstore {
                self.session
                    .select_condstore(mailbox_path)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP SELECT CONDSTORE failed: {e}")))
            } else {
                self.session
                    .select(mailbox_path)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP SELECT failed: {e}")))
            }
        })
        .await
        .map_err(|_| PoolbError::Timeout(format!("IMAP SELECT timed out for {mailbox_path}")))??;

        let uid_validity = mb.uid_validity.unwrap_or(0);
        let server_uid_next = mb.uid_next;
        let uid_next = server_uid_next.unwrap_or(known_uid_next.max(1));
        let highest_modseq = mb.highest_modseq;
        let full_resync_required = known_uid_validity != 0 && known_uid_validity != uid_validity;

        if mb.exists == 0 || max_messages == 0 {
            return Ok(ImapDeltaResult {
                uid_validity,
                uid_next,
                highest_modseq,
                exists: 0,
                unseen: mb.unseen,
                full_resync_required,
                messages: Vec::new(),
                flag_updates: Vec::new(),
                has_more_new: false,
            });
        }

        // Initial sync or UIDVALIDITY reset: fetch ONLY the newest bounded sequence window!
        if full_resync_required || known_uid_next <= 1 {
            let span = u32::try_from(max_messages.saturating_sub(1)).unwrap_or(u32::MAX);
            let start_seq = mb.exists.saturating_sub(span).max(1);
            let seq_set = format!("{start_seq}:{}", mb.exists);
            let fetch_attr = self.build_fetch_attr(include_body, None);

            let fetched: Vec<_> = tokio::time::timeout(Duration::from_secs(45), async {
                let stream = self
                    .session
                    .fetch(&seq_set, &fetch_attr)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP FETCH failed: {e}")))?;
                stream
                    .try_collect()
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP FETCH stream error: {e}")))
            })
            .await
            .map_err(|_| PoolbError::Timeout(format!("IMAP FETCH timed out for {mailbox_path}")))??;

            let messages = Self::parse_fetched_items(fetched, max_messages);
            let effective_uid_next = messages
                .iter()
                .map(|m| m.uid.saturating_add(1))
                .max()
                .map_or(uid_next, |m| uid_next.max(m));
            return Ok(ImapDeltaResult {
                uid_validity,
                uid_next: effective_uid_next,
                highest_modseq,
                exists: mb.exists,
                unseen: mb.unseen,
                full_resync_required,
                messages,
                flag_updates: Vec::new(),
                has_more_new: false,
            });
        }

        let modseq_changed = self.capabilities.condstore
            && known_highest_modseq.is_some()
            && highest_modseq.is_some_and(|h| known_highest_modseq.is_some_and(|k| h > k));

        // Fast short-circuit ONLY when the server explicitly returned UIDNEXT <= known_uid_next
        // AND HIGHESTMODSEQ did not advance.
        if server_uid_next.is_some_and(|u| u <= known_uid_next) && !modseq_changed {
            return Ok(ImapDeltaResult {
                uid_validity,
                uid_next,
                highest_modseq,
                exists: mb.exists,
                unseen: mb.unseen,
                full_resync_required: false,
                messages: Vec::new(),
                flag_updates: Vec::new(),
                has_more_new: false,
            });
        }

        // 1. Fetch strictly new UIDs >= known_uid_next (also covers servers that omit UIDNEXT!).
        let mut messages = Vec::new();
        let mut has_more_new = false;
        let mut next_uid_cursor = uid_next;

        let check_new_uids = server_uid_next.is_none() || uid_next > known_uid_next;
        if check_new_uids {
            let search_query = format!("UID {known_uid_next}:*");
            let mut new_uids: Vec<u32> = match tokio::time::timeout(
                Duration::from_secs(20),
                self.session.uid_search(&search_query),
            )
            .await
            {
                Ok(Ok(set)) => set.into_iter().filter(|&u| u >= known_uid_next).collect(),
                _ => Vec::new(),
            };
            new_uids.sort_unstable();

            if new_uids.is_empty() && server_uid_next.is_some_and(|u| u > known_uid_next) {
                // Fallback direct UID FETCH if UID SEARCH was unsupported or returned empty despite UIDNEXT jump
                let uid_set = format!("{known_uid_next}:*");
                let fetch_attr = self.build_fetch_attr(include_body, None);
                if let Ok(Ok(fetched)) = tokio::time::timeout(Duration::from_secs(45), async {
                    let stream = self
                        .session
                        .uid_fetch(&uid_set, &fetch_attr)
                        .await
                        .map_err(|e| PoolbError::Protocol(format!("IMAP UID FETCH failed: {e}")))?;
                    stream
                        .try_collect::<Vec<_>>()
                        .await
                        .map_err(|e| PoolbError::Protocol(format!("IMAP UID FETCH stream error: {e}")))
                })
                .await
                {
                    messages = Self::parse_fetched_items(fetched, max_messages)
                        .into_iter()
                        .filter(|m| m.uid >= known_uid_next)
                        .collect();
                }
            } else if !new_uids.is_empty() {
                // Fetch oldest-to-newest up to `max_messages` in 25-UID chunks so nothing is skipped!
                if new_uids.len() > max_messages {
                    has_more_new = true;
                    new_uids.truncate(max_messages);
                }
                let fetch_attr = self.build_fetch_attr(include_body, None);
                for chunk in new_uids.chunks(25) {
                    let uid_set = join_uids(chunk);
                    let fetched: Vec<_> = tokio::time::timeout(Duration::from_secs(45), async {
                        let stream = self
                            .session
                            .uid_fetch(&uid_set, &fetch_attr)
                            .await
                            .map_err(|e| PoolbError::Protocol(format!("IMAP UID FETCH failed: {e}")))?;
                        stream
                            .try_collect()
                            .await
                            .map_err(|e| PoolbError::Protocol(format!("IMAP UID FETCH stream error: {e}")))
                    })
                    .await
                    .map_err(|_| PoolbError::Timeout(format!("IMAP UID FETCH timed out for {mailbox_path}")))??;

                    let chunk_msgs = Self::parse_fetched_items(fetched, chunk.len());
                    messages.extend(chunk_msgs.into_iter().filter(|m| m.uid >= known_uid_next));
                }
                // Sort newest-first to match caller expectation
                messages.sort_by(|a, b| b.uid.cmp(&a.uid));

                if has_more_new {
                    // Only advance cursor to the highest UID we actually fetched (+ 1) so remaining
                    // new UIDs are fetched cleanly on the very next pass instead of being lost!
                    if let Some(max_uid) = messages.iter().map(|m| m.uid).max() {
                        next_uid_cursor = max_uid.saturating_add(1);
                    } else {
                        next_uid_cursor = known_uid_next;
                    }
                } else if let Some(max_uid) = messages.iter().map(|m| m.uid).max() {
                    next_uid_cursor = uid_next.max(max_uid.saturating_add(1));
                }
            }
        }

        // 2. Sync CONDSTORE flag updates (\Seen, \Flagged, \Answered) for already-synced UIDs.
        let mut flag_updates = Vec::new();
        if modseq_changed
            && let Some(prev_modseq) = known_highest_modseq
            && known_uid_next > 1
        {
            let range = format!("1:{}", known_uid_next.saturating_sub(1));
            let attr = format!("(UID FLAGS) (CHANGEDSINCE {prev_modseq})");
            if let Ok(Ok(fetched)) = tokio::time::timeout(Duration::from_secs(20), async {
                let stream = self
                    .session
                    .uid_fetch(&range, &attr)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP CONDSTORE flags failed: {e}")))?;
                stream
                    .try_collect::<Vec<_>>()
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP CONDSTORE stream error: {e}")))
            })
            .await
            {
                for item in fetched {
                    let Some(uid) = item.uid else {
                        continue;
                    };
                    if uid >= known_uid_next {
                        continue;
                    }
                    let mut is_read = false;
                    let mut is_starred = false;
                    let mut is_answered = false;
                    for flag in item.flags() {
                        match flag {
                            Flag::Seen => is_read = true,
                            Flag::Flagged => is_starred = true,
                            Flag::Answered => is_answered = true,
                            _ => {}
                        }
                    }
                    flag_updates.push(ImapFlagChange {
                        uid,
                        is_read,
                        is_starred,
                        is_answered,
                    });
                }
            }
        }

        Ok(ImapDeltaResult {
            uid_validity,
            uid_next: next_uid_cursor,
            highest_modseq,
            exists: mb.exists,
            unseen: mb.unseen,
            full_resync_required: false,
            messages,
            flag_updates,
            has_more_new,
        })
    }

    /// Fetches up to `count` older messages strictly below `before_uid` (`UID < before_uid`),
    /// returning them newest-first so "Load older messages" works seamlessly on Gmail & IMAP.
    pub async fn fetch_older_before_uid(
        &mut self,
        mailbox_path: &str,
        before_uid: u32,
        count: usize,
        include_body: bool,
    ) -> PoolbResult<Vec<ImapFetchedMessage>> {
        if before_uid <= 1 || count == 0 {
            return Ok(Vec::new());
        }
        let mb: Mailbox = tokio::time::timeout(Duration::from_secs(20), async {
            self.session
                .examine(mailbox_path)
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP EXAMINE failed: {e}")))
        })
        .await
        .map_err(|_| PoolbError::Timeout(format!("IMAP EXAMINE timed out for {mailbox_path}")))??;

        if mb.exists == 0 {
            return Ok(Vec::new());
        }

        let search_query = format!("UID 1:{}", before_uid.saturating_sub(1));
        let mut older_uids: Vec<u32> = tokio::time::timeout(
            Duration::from_secs(20),
            self.session.uid_search(&search_query),
        )
        .await
        .map_err(|_| PoolbError::Timeout(format!("IMAP UID SEARCH timed out for {mailbox_path}")))?
        .map_err(|e| PoolbError::Protocol(format!("IMAP UID SEARCH failed: {e}")))?
        .into_iter()
        .filter(|&u| u < before_uid)
        .collect();

        if older_uids.is_empty() {
            return Ok(Vec::new());
        }

        older_uids.sort_unstable_by(|a, b| b.cmp(a));
        older_uids.truncate(count);

        let fetch_attr = self.build_fetch_attr(include_body, None);
        let mut out = Vec::with_capacity(older_uids.len());
        for chunk in older_uids.chunks(25) {
            let uid_set = join_uids(chunk);
            let fetched: Vec<_> = tokio::time::timeout(Duration::from_secs(45), async {
                let stream = self
                    .session
                    .uid_fetch(&uid_set, &fetch_attr)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP UID FETCH older failed: {e}")))?;
                stream
                    .try_collect()
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP UID FETCH older stream error: {e}")))
            })
            .await
            .map_err(|_| PoolbError::Timeout(format!("IMAP UID FETCH older timed out for {mailbox_path}")))??;
            out.extend(Self::parse_fetched_items(fetched, chunk.len()));
        }
        out.sort_by(|a, b| b.uid.cmp(&a.uid));
        Ok(out)
    }

    /// Fetches the complete raw RFC 5322 bytes for a single UID.
    pub async fn fetch_raw_message(
        &mut self,
        mailbox_path: &str,
        uid: u32,
    ) -> PoolbResult<Option<Vec<u8>>> {
        self.session
            .examine(mailbox_path)
            .await
            .map_err(|e| PoolbError::Protocol(format!("IMAP EXAMINE failed: {e}")))?;
        let fetched: Vec<_> = {
            let stream = self
                .session
                .uid_fetch(uid.to_string(), "BODY.PEEK[]")
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP UID FETCH body failed: {e}")))?;
            stream
                .try_collect()
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP body stream error: {e}")))?
        };
        Ok(fetched.into_iter().next().and_then(|f| f.body().map(|b| b.to_vec())))
    }

    /// Sets or clears IMAP flags (`+FLAGS.SILENT` / `-FLAGS.SILENT`) on a UID set.
    pub async fn update_flags(
        &mut self,
        mailbox_path: &str,
        uids: &[u32],
        add_flags: &[&str],
        remove_flags: &[&str],
    ) -> PoolbResult<()> {
        if uids.is_empty() {
            return Ok(());
        }
        self.session
            .select(mailbox_path)
            .await
            .map_err(|e| PoolbError::Protocol(format!("IMAP SELECT failed: {e}")))?;

        for chunk in uids.chunks(100) {
            let uid_set = join_uids(chunk);
            if !add_flags.is_empty() {
                let query = format!("+FLAGS.SILENT ({})", add_flags.join(" "));
                let stream = self
                    .session
                    .uid_store(&uid_set, &query)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP UID STORE +FLAGS failed: {e}")))?;
                let _: Vec<_> = stream.try_collect().await.map_err(|e| {
                    PoolbError::Protocol(format!("IMAP UID STORE stream error: {e}"))
                })?;
            }
            if !remove_flags.is_empty() {
                let query = format!("-FLAGS.SILENT ({})", remove_flags.join(" "));
                let stream = self
                    .session
                    .uid_store(&uid_set, &query)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP UID STORE -FLAGS failed: {e}")))?;
                let _: Vec<_> = stream.try_collect().await.map_err(|e| {
                    PoolbError::Protocol(format!("IMAP UID STORE stream error: {e}"))
                })?;
            }
        }
        Ok(())
    }

    /// Permanently removes `uids` from `mailbox_path` (`+FLAGS.SILENT (\Deleted)` + `UID EXPUNGE` / `EXPUNGE`).
    pub async fn delete_uids(&mut self, mailbox_path: &str, uids: &[u32]) -> PoolbResult<()> {
        if uids.is_empty() {
            return Ok(());
        }
        self.update_flags(mailbox_path, uids, &["\\Deleted"], &[])
            .await?;
        if self.capabilities.uidplus {
            for chunk in uids.chunks(100) {
                let uid_set = join_uids(chunk);
                let stream = self
                    .session
                    .uid_expunge(&uid_set)
                    .await
                    .map_err(|e| PoolbError::Protocol(format!("IMAP UID EXPUNGE failed: {e}")))?;
                let _: Vec<_> = stream.try_collect().await.map_err(|e| {
                    PoolbError::Protocol(format!("IMAP UID EXPUNGE stream error: {e}"))
                })?;
            }
        } else {
            let stream = self
                .session
                .expunge()
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP EXPUNGE failed: {e}")))?;
            let _: Vec<_> = stream.try_collect().await.map_err(|e| {
                PoolbError::Protocol(format!("IMAP EXPUNGE stream error: {e}"))
            })?;
        }
        Ok(())
    }

    /// Moves UIDs from `source_path` to `target_path` using RFC 6851 `UID MOVE` when supported,
    /// falling back to `UID COPY` + `STORE +FLAGS (\Deleted)` + `EXPUNGE`.
    pub async fn move_uids(
        &mut self,
        source_path: &str,
        uids: &[u32],
        target_path: &str,
    ) -> PoolbResult<()> {
        if uids.is_empty() {
            return Ok(());
        }
        self.session
            .select(source_path)
            .await
            .map_err(|e| PoolbError::Protocol(format!("IMAP SELECT failed: {e}")))?;
        let uid_set = join_uids(uids);

        if self.capabilities.move_ext {
            self.session
                .uid_mv(&uid_set, target_path)
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP UID MOVE failed: {e}")))?;
        } else {
            self.session
                .uid_copy(&uid_set, target_path)
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP UID COPY failed: {e}")))?;
            self.update_flags(source_path, uids, &["\\Deleted"], &[])
                .await?;
            let stream = self
                .session
                .expunge()
                .await
                .map_err(|e| PoolbError::Protocol(format!("IMAP EXPUNGE failed: {e}")))?;
            let _: Vec<_> = stream.try_collect().await.map_err(|e| {
                PoolbError::Protocol(format!("IMAP EXPUNGE stream error: {e}"))
            })?;
        }
        Ok(())
    }

    /// Appends a raw RFC 5322 message to `mailbox_path` (e.g. Sent, Drafts, or cross-account Transfer).
    pub async fn append_message(
        &mut self,
        mailbox_path: &str,
        flags: Option<&str>,
        raw_rfc822: &[u8],
    ) -> PoolbResult<()> {
        self.session
            .append(mailbox_path, flags, None, raw_rfc822)
            .await
            .map_err(|e| PoolbError::Protocol(format!("IMAP APPEND failed: {e}")))
    }

    /// Searches a folder for messages matching an RFC `Message-ID` (used by Snooze wake & Transfer dedup).
    pub async fn search_by_message_id(
        &mut self,
        mailbox_path: &str,
        rfc_message_id: &str,
    ) -> PoolbResult<Vec<u32>> {
        self.session
            .examine(mailbox_path)
            .await
            .map_err(|e| PoolbError::Protocol(format!("IMAP EXAMINE failed: {e}")))?;
        let sanitized = rfc_message_id.replace(['"', '\r', '\n'], "");
        let uids: HashSet<u32> = self
            .session
            .uid_search(format!("HEADER Message-ID \"{sanitized}\""))
            .await
            .map_err(|e| PoolbError::Protocol(format!("IMAP UID SEARCH failed: {e}")))?;
        Ok(uids.into_iter().collect())
    }

    /// Ensures a mailbox folder exists on the server (e.g. `Snoozed`), ignoring "already exists".
    pub async fn ensure_mailbox(&mut self, mailbox_path: &str) -> PoolbResult<()> {
        match self.session.create(mailbox_path).await {
            Ok(()) => Ok(()),
            Err(e) if e.to_string().to_ascii_lowercase().contains("exists") => Ok(()),
            Err(e) => Err(PoolbError::Protocol(format!(
                "IMAP CREATE '{mailbox_path}' failed: {e}"
            ))),
        }
    }

    /// Gracefully closes the IMAP session.
    pub async fn logout(mut self) -> PoolbResult<()> {
        self.session
            .logout()
            .await
            .map_err(|e| PoolbError::Protocol(format!("IMAP LOGOUT failed: {e}")))
    }

    /// Consumes the client to run a single `IDLE` cycle (4-min timeout) or 30s `NOOP` fallback,
    /// returning `(Self, arrived_new_data)`.
    pub async fn idle_once(
        mut self,
        cancel: CancellationToken,
    ) -> PoolbResult<(Self, bool)> {
        if !self.capabilities.idle {
            tokio::select! {
                _ = cancel.cancelled() => return Err(PoolbError::Cancelled),
                _ = tokio::time::sleep(IMAP_NOOP_POLL_INTERVAL) => {}
            }
            self.session
                .noop()
                .await
                .map_err(|e| PoolbError::Network(format!("IMAP NOOP keepalive failed: {e}")))?;
            return Ok((self, true));
        }

        let caps = self.capabilities;
        let mut handle = self.session.idle();
        handle
            .init()
            .await
            .map_err(|e| PoolbError::Network(format!("IMAP IDLE init failed: {e}")))?;

        let (wait_fut, stop_source) = handle.wait_with_timeout(IMAP_IDLE_CYCLE_DURATION);
        let outcome = tokio::select! {
            _ = cancel.cancelled() => {
                drop(stop_source);
                let _ = handle.done().await;
                return Err(PoolbError::Cancelled);
            }
            res = wait_fut => res,
        };

        let new_data = match outcome {
            Ok(async_imap::extensions::idle::IdleResponse::NewData(_)) => true,
            Ok(async_imap::extensions::idle::IdleResponse::Timeout) => false,
            Ok(async_imap::extensions::idle::IdleResponse::ManualInterrupt) => false,
            Err(e) => {
                return Err(PoolbError::Network(format!("IMAP IDLE wait error: {e}")));
            }
        };

        let session = handle
            .done()
            .await
            .map_err(|e| PoolbError::Network(format!("IMAP IDLE DONE failed: {e}")))?;

        Ok((
            Self {
                session,
                capabilities: caps,
            },
            new_data,
        ))
    }
}

/// Signal emitted by [`ImapIdleWatcher`] when an account's `INBOX` has new activity.
#[derive(Debug, Clone)]
pub struct IdleWakeSignal {
    pub account_id: AccountId,
    pub folder_path: String,
}

/// Persistent `IDLE` watcher maintaining an `EXAMINE INBOX` connection per account with:
/// - 4-minute RFC 2177 re-IDLE cycling (30-second `NOOP` fallback if server lacks `IDLE`)
/// - Exponential jitter reconnect backoff (`0.5s -> 60s` transient, `60s -> 3600s` auth error)
/// - Burst coalescing (`400ms` quiet window) before emitting wake signals.
pub struct ImapIdleWatcher {
    account: MailAccount,
    auth_provider: Arc<dyn Fn() -> futures_util::future::BoxFuture<'static, PoolbResult<ImapAuth>> + Send + Sync>,
    wake_tx: mpsc::Sender<IdleWakeSignal>,
}

impl ImapIdleWatcher {
    pub fn new(
        account: MailAccount,
        auth_provider: Arc<
            dyn Fn() -> futures_util::future::BoxFuture<'static, PoolbResult<ImapAuth>>
                + Send
                + Sync,
        >,
        wake_tx: mpsc::Sender<IdleWakeSignal>,
    ) -> Self {
        Self {
            account,
            auth_provider,
            wake_tx,
        }
    }

    /// Runs the persistent watcher loop until `cancel` is triggered.
    pub async fn run(self, cancel: CancellationToken) {
        let mut transient_backoff = ExponentialBackoff {
            initial_interval: Duration::from_millis(500),
            max_interval: Duration::from_secs(60),
            randomization_factor: 0.35,
            max_elapsed_time: None,
            ..ExponentialBackoff::default()
        };
        let mut auth_backoff = ExponentialBackoff {
            initial_interval: Duration::from_secs(60),
            max_interval: Duration::from_secs(3600),
            randomization_factor: 0.25,
            max_elapsed_time: None,
            ..ExponentialBackoff::default()
        };

        while !cancel.is_cancelled() {
            let auth = match (self.auth_provider)().await {
                Ok(a) => a,
                Err(e) => {
                    warn!(account_id = %self.account.id, error = %e, "IMAP IDLE auth lookup failed");
                    let delay = auth_backoff.next_backoff().unwrap_or(Duration::from_secs(60));
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(delay) => continue,
                    }
                }
            };

            let mut client = match ImapClient::connect(
                &self.account.imap_host,
                self.account.imap_port,
                self.account.imap_tls,
                &auth,
            )
            .await
            {
                Ok(c) => {
                    transient_backoff.reset();
                    auth_backoff.reset();
                    c
                }
                Err(e) => {
                    let is_auth = matches!(e, PoolbError::Unauthorized(_));
                    warn!(account_id = %self.account.id, error = %e, "IMAP IDLE connect failed");
                    let delay = if is_auth {
                        auth_backoff.next_backoff().unwrap_or(Duration::from_secs(60))
                    } else {
                        transient_backoff
                            .next_backoff()
                            .unwrap_or(Duration::from_secs(30))
                    };
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(delay) => continue,
                    }
                }
            };

            if let Err(e) = client.session.examine("INBOX").await {
                warn!(account_id = %self.account.id, error = %e, "IMAP EXAMINE INBOX failed");
                continue;
            }

            info!(account_id = %self.account.id, "IMAP IDLE watcher connected to INBOX");
            loop {
                match client.idle_once(cancel.clone()).await {
                    Ok((next_client, arrived)) => {
                        client = next_client;
                        if arrived {
                            // 400ms quiet coalescing window before triggering sync.
                            tokio::select! {
                                _ = cancel.cancelled() => break,
                                _ = tokio::time::sleep(IDLE_COALESCE_QUIET) => {}
                            }
                            let _ = self
                                .wake_tx
                                .send(IdleWakeSignal {
                                    account_id: self.account.id.clone(),
                                    folder_path: "INBOX".to_string(),
                                })
                                .await;
                        }
                    }
                    Err(PoolbError::Cancelled) => return,
                    Err(e) => {
                        debug!(account_id = %self.account.id, error = %e, "IMAP IDLE loop dropped; reconnecting");
                        break;
                    }
                }
            }
        }
    }
}

async fn upgrade_to_tls(tcp: TcpStream, host: &str) -> PoolbResult<TlsStream<TcpStream>> {
    let connector = build_tls_connector()?;
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| PoolbError::InvalidInput(format!("invalid TLS server hostname: {host}")))?;
    connector
        .connect(server_name, tcp)
        .await
        .map_err(|e| PoolbError::Network(format!("IMAP TLS handshake failed ({host}): {e}")))
}

async fn negotiate_starttls(tcp: TcpStream, host: &str) -> PoolbResult<TcpStream> {
    let mut reader = BufReader::new(tcp);
    let mut line = String::new();

    // Read greeting
    reader
        .read_line(&mut line)
        .await
        .map_err(|e| PoolbError::Network(format!("IMAP STARTTLS greeting failed ({host}): {e}")))?;

    // Send STARTTLS
    reader
        .get_mut()
        .write_all(b"A001 STARTTLS\r\n")
        .await
        .map_err(|e| PoolbError::Network(format!("IMAP STARTTLS send failed: {e}")))?;
    reader
        .get_mut()
        .flush()
        .await
        .map_err(|e| PoolbError::Network(format!("IMAP STARTTLS flush failed: {e}")))?;

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await.map_err(|e| {
            PoolbError::Network(format!("IMAP STARTTLS response failed ({host}): {e}"))
        })?;
        if n == 0 {
            return Err(PoolbError::Protocol(
                "IMAP server closed connection during STARTTLS".to_string(),
            ));
        }
        if line.starts_with("A001 OK") {
            return Ok(reader.into_inner());
        }
        if line.starts_with("A001 NO") || line.starts_with("A001 BAD") {
            return Err(PoolbError::Protocol(format!(
                "IMAP server rejected STARTTLS (plaintext fallback forbidden): {}",
                line.trim()
            )));
        }
    }
}

async fn query_capabilities(
    session: &mut Session<TlsStream<TcpStream>>,
) -> PoolbResult<ImapCapabilities> {
    let caps = session
        .capabilities()
        .await
        .map_err(|e| PoolbError::Protocol(format!("IMAP CAPABILITY failed: {e}")))?;

    Ok(ImapCapabilities {
        idle: caps.has_str("IDLE"),
        condstore: caps.has_str("CONDSTORE"),
        qresync: caps.has_str("QRESYNC"),
        gmail_ext: caps.has_str("X-GM-EXT-1"),
        uidplus: caps.has_str("UIDPLUS"),
        move_ext: caps.has_str("MOVE"),
        special_use: caps.has_str("SPECIAL-USE"),
    })
}

fn map_imap_auth_error(err: async_imap::error::Error) -> PoolbError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("auth")
        || lower.contains("login")
        || lower.contains("credentials")
        || lower.contains("invalid")
        || lower.contains("not connected")
    {
        PoolbError::Unauthorized(format!("IMAP authentication failed: {msg}"))
    } else {
        PoolbError::Network(format!("IMAP login error: {msg}"))
    }
}

fn join_uids(uids: &[u32]) -> String {
    uids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Infers semantic `MailboxRole` from IMAP RFC 6154 `SPECIAL-USE` attributes or folder path.
#[must_use]
pub fn infer_mailbox_role(attrs: &[NameAttribute<'_>], path: &str) -> MailboxRole {
    for attr in attrs {
        match attr {
            NameAttribute::Sent => return MailboxRole::Sent,
            NameAttribute::Drafts => return MailboxRole::Drafts,
            NameAttribute::Archive => return MailboxRole::Archive,
            NameAttribute::All => return MailboxRole::All,
            NameAttribute::Junk => return MailboxRole::Junk,
            NameAttribute::Trash => return MailboxRole::Trash,
            NameAttribute::Flagged => return MailboxRole::Flagged,
            NameAttribute::Extension(c) if c.eq_ignore_ascii_case("\\Important") => {
                return MailboxRole::Important;
            }
            _ => {}
        }
    }

    let leaf = path
        .rsplit(['/', '.'])
        .next()
        .unwrap_or(path)
        .trim()
        .to_ascii_lowercase();

    match leaf.as_str() {
        "inbox" => MailboxRole::Inbox,
        "sent" | "sent mail" | "sent items" | "sent messages" => MailboxRole::Sent,
        "drafts" | "draft" => MailboxRole::Drafts,
        "archive" | "archives" => MailboxRole::Archive,
        "all mail" => MailboxRole::All,
        "junk" | "spam" | "junk e-mail" | "junk email" | "bulk mail" => MailboxRole::Junk,
        "trash" | "deleted" | "deleted items" | "deleted messages" | "bin" => MailboxRole::Trash,
        "starred" | "flagged" => MailboxRole::Flagged,
        "important" => MailboxRole::Important,
        "snoozed" => MailboxRole::Snoozed,
        "scheduled" => MailboxRole::Scheduled,
        _ => MailboxRole::Other,
    }
}

/// Decodes RFC 3501 Section 5.1.3 Modified UTF-7 IMAP mailbox names (e.g. `&-` -> `&`,
/// `&ZeVnLIqe-` -> `日本語`).
#[must_use]
pub fn decode_modified_utf7(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'&' {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        // Find closing '-'
        let start = i + 1;
        let Some(rel_end) = bytes[start..].iter().position(|&b| b == b'-') else {
            out.push('&');
            i += 1;
            continue;
        };
        let end = start + rel_end;
        if end == start {
            // `&-` represents a literal `&`.
            out.push('&');
            i = end + 1;
            continue;
        }

        // Convert Modified Base64 (',' -> '/') and decode UTF-16BE units.
        let mut b64: String = input[start..end].replace(',', "/");
        while !b64.len().is_multiple_of(4) {
            b64.push('=');
        }
        use base64::Engine as _;
        if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(&b64) {
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            if let Ok(decoded) = String::from_utf16(&units) {
                out.push_str(&decoded);
                i = end + 1;
                continue;
            }
        }
        // Fallback if malformed: keep verbatim.
        out.push_str(&input[i..=end]);
        i = end + 1;
    }

    out
}
