//! 4-lane priority `SyncScheduler` (P0 interactive, P1 push/IDLE, P2 active sync,
//! P3 preemptible background backfill), 15-second `SnoozeWorker`, `FollowUpWorker`,
//! and crash-safe cross-account `TransferRunner`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use arc_swap::ArcSwap;
use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveTime, TimeZone, Weekday};
use futures_util::future::BoxFuture;
use poolb_core::{
    AccountId, AppEvent, AppSettings, EventBus, MailStore, MailboxRole, MessageFlagUpdate,
    MessageId, PoolbError, PoolbResult, SnoozePresetKind, SnoozedMessage, ThreadListQuery,
    TimestampMs, TransferItem, TransferJob, TransferStep, new_id, now_ms,
};
use rand::RngExt;
use tokio::sync::{Notify, Semaphore, mpsc};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

/// 4-lane scheduling priority per `arch-rfc.md` Section 5.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SyncPriority {
    /// Interactive UI commands (<16ms SLA).
    P0Interactive = 0,
    /// Real-time IMAP IDLE / Graph push / Undo Send expiry (<250ms SLA).
    P1RealtimePush = 1,
    /// Active account / visible folder header & flag sync.
    P2ActiveSync = 2,
    /// Preemptible historical backfill, body prefetch, offline indexing.
    P3Backfill = 3,
}

type BoxedJob = BoxFuture<'static, ()>;

/// 4-lane priority scheduler with explicit CPU-throttle semaphore (`Semaphore(2)`) for
/// background MIME/indexing work and preemption checks so P3 backfill yields immediately
/// whenever P0 or P1 work is pending.
pub struct SyncScheduler {
    p0_tx: mpsc::UnboundedSender<BoxedJob>,
    p1_tx: mpsc::UnboundedSender<BoxedJob>,
    p2_tx: mpsc::UnboundedSender<BoxedJob>,
    p3_tx: mpsc::UnboundedSender<BoxedJob>,
    high_priority_pending: Arc<AtomicUsize>,
    wake: Arc<Notify>,
    cpu_semaphore: Arc<Semaphore>,
    settings: Arc<ArcSwap<AppSettings>>,
}

impl SyncScheduler {
    /// Creates a new 4-lane `SyncScheduler` and spawns its dispatcher task.
    #[must_use]
    pub fn spawn(settings: Arc<ArcSwap<AppSettings>>, cancel: CancellationToken) -> Arc<Self> {
        let (p0_tx, mut p0_rx) = mpsc::unbounded_channel::<BoxedJob>();
        let (p1_tx, mut p1_rx) = mpsc::unbounded_channel::<BoxedJob>();
        let (p2_tx, mut p2_rx) = mpsc::unbounded_channel::<BoxedJob>();
        let (p3_tx, mut p3_rx) = mpsc::unbounded_channel::<BoxedJob>();

        let high_priority_pending = Arc::new(AtomicUsize::new(0));
        let wake = Arc::new(Notify::new());
        let cpu_semaphore = Arc::new(Semaphore::new(2));

        let hp_clone = Arc::clone(&high_priority_pending);
        let wake_clone = Arc::clone(&wake);
        tokio::spawn(async move {
            loop {
                if cancel.is_cancelled() {
                    break;
                }
                // Strict priority order: P0 -> P1 -> P2 -> P3.
                if let Ok(job) = p0_rx.try_recv() {
                    hp_clone.fetch_sub(1, Ordering::AcqRel);
                    tokio::spawn(job);
                    continue;
                }
                if let Ok(job) = p1_rx.try_recv() {
                    hp_clone.fetch_sub(1, Ordering::AcqRel);
                    tokio::spawn(job);
                    continue;
                }
                if let Ok(job) = p2_rx.try_recv() {
                    tokio::spawn(job);
                    continue;
                }
                if hp_clone.load(Ordering::Acquire) == 0
                    && let Ok(job) = p3_rx.try_recv()
                {
                    tokio::spawn(job);
                    continue;
                }

                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = wake_clone.notified() => {}
                }
            }
        });

        Arc::new(Self {
            p0_tx,
            p1_tx,
            p2_tx,
            p3_tx,
            high_priority_pending,
            wake,
            cpu_semaphore,
            settings,
        })
    }

    /// Submits an async job to the specified priority lane.
    pub fn submit<F>(&self, priority: SyncPriority, fut: F) -> PoolbResult<()>
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let boxed: BoxedJob = Box::pin(fut);
        let res = match priority {
            SyncPriority::P0Interactive => {
                self.high_priority_pending.fetch_add(1, Ordering::AcqRel);
                self.p0_tx.send(boxed)
            }
            SyncPriority::P1RealtimePush => {
                self.high_priority_pending.fetch_add(1, Ordering::AcqRel);
                self.p1_tx.send(boxed)
            }
            SyncPriority::P2ActiveSync => self.p2_tx.send(boxed),
            SyncPriority::P3Backfill => self.p3_tx.send(boxed),
        };
        res.map_err(|_| PoolbError::Cancelled)?;
        self.wake.notify_one();
        Ok(())
    }

    /// Returns `true` when P0/P1 work is queued and P3 backfill loops should yield.
    #[must_use]
    pub fn should_preempt_backfill(&self) -> bool {
        self.high_priority_pending.load(Ordering::Acquire) > 0
    }

    /// Acquires a permit from the bounded CPU semaphore (2 permits) for batch MIME/indexing.
    pub async fn acquire_cpu_permit(&self) -> PoolbResult<tokio::sync::OwnedSemaphorePermit> {
        Arc::clone(&self.cpu_semaphore)
            .acquire_owned()
            .await
            .map_err(|_| PoolbError::Cancelled)
    }

    /// Reads the current lock-free `AppSettings` snapshot.
    #[must_use]
    pub fn settings(&self) -> Arc<AppSettings> {
        self.settings.load_full()
    }

    /// Computes a randomized jitter duration around `base` (+/- 25%) for reconnects.
    #[must_use]
    pub fn jitter_duration(base: Duration) -> Duration {
        let mut rng = rand::rng();
        let factor: f64 = rng.random_range(0.75..=1.25);
        Duration::from_secs_f64((base.as_secs_f64() * factor).max(0.05))
    }
}

// ---------------------------------------------------------------------------
// SnoozeWorker (15-second wake timer + preset timestamp calculator)
// ---------------------------------------------------------------------------

/// Computes the target wake timestamp (UTC ms) for a [`SnoozePresetKind`].
#[must_use]
pub fn compute_snooze_until(kind: SnoozePresetKind, custom_until: Option<TimestampMs>) -> TimestampMs {
    let local_now = Local::now();
    match kind {
        SnoozePresetKind::Custom => custom_until.unwrap_or_else(|| now_ms() + 3 * 3_600_000),
        SnoozePresetKind::LaterToday => {
            let plus3 = local_now + ChronoDuration::hours(3);
            if local_now.hour_24() < 17 {
                plus3.timestamp_millis()
            } else {
                next_day_at(local_now, 1, 8, 0)
            }
        }
        SnoozePresetKind::ThisEvening => {
            if local_now.hour_24() < 18 {
                same_day_at(local_now, 18, 0)
            } else {
                next_day_at(local_now, 1, 18, 0)
            }
        }
        SnoozePresetKind::TomorrowMorning => next_day_at(local_now, 1, 8, 0),
        SnoozePresetKind::TomorrowAfternoon => next_day_at(local_now, 1, 13, 0),
        SnoozePresetKind::ThisWeekend => {
            let days_until_sat = match local_now.weekday() {
                Weekday::Sat => 7,
                Weekday::Sun => 6,
                wd => (5 - wd.num_days_from_monday() as i64).max(1),
            };
            next_day_at(local_now, days_until_sat, 8, 0)
        }
        SnoozePresetKind::NextWeek => {
            let days_until_mon = 7 - local_now.weekday().num_days_from_monday() as i64;
            next_day_at(local_now, days_until_mon.max(1), 8, 0)
        }
    }
}

trait Hour24 {
    fn hour_24(&self) -> u32;
}
impl Hour24 for chrono::DateTime<Local> {
    fn hour_24(&self) -> u32 {
        chrono::Timelike::hour(self)
    }
}

fn same_day_at(now: chrono::DateTime<Local>, hour: u32, minute: u32) -> TimestampMs {
    let time = NaiveTime::from_hms_opt(hour, minute, 0).expect("valid time");
    let naive = now.date_naive().and_time(time);
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|| now.timestamp_millis() + 3_600_000)
}

fn next_day_at(now: chrono::DateTime<Local>, add_days: i64, hour: u32, minute: u32) -> TimestampMs {
    let date = now.date_naive() + ChronoDuration::days(add_days);
    let time = NaiveTime::from_hms_opt(hour, minute, 0).expect("valid time");
    let naive = date.and_time(time);
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or_else(|| now.timestamp_millis() + add_days * 86_400_000)
}

/// 15-second background worker that wakes due snoozed messages, returns them to their
/// `return_folder` (e.g. `INBOX`), marks them unread, and emits fresh notifications.
pub struct SnoozeWorker {
    mail_store: Arc<dyn MailStore>,
    events: Arc<dyn EventBus>,
}

impl SnoozeWorker {
    #[must_use]
    pub fn new(mail_store: Arc<dyn MailStore>, events: Arc<dyn EventBus>) -> Self {
        Self { mail_store, events }
    }

    /// Snoozes a message locally until `until_ms`, moving it into the account's Snoozed folder
    /// (if present) and persisting a [`SnoozedMessage`] wake record.
    pub async fn snooze_message(
        &self,
        account_id: &AccountId,
        message_id: &MessageId,
        until_ms: TimestampMs,
    ) -> PoolbResult<SnoozedMessage> {
        let msg = self
            .mail_store
            .get_message(message_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("message {message_id} not found")))?;

        let folders = self.mail_store.list_folders(Some(account_id)).await?;
        let return_folder = folders
            .iter()
            .find(|f| f.id == msg.folder_id)
            .map(|f| f.id.clone())
            .unwrap_or_else(|| msg.folder_id.clone());

        let snooze_folder = folders
            .iter()
            .find(|f| f.role == MailboxRole::Snoozed)
            .map(|f| f.id.clone())
            .unwrap_or_else(|| "Snoozed".to_string());

        if folders.iter().any(|f| f.id == snooze_folder) {
            self.mail_store
                .move_messages_local(std::slice::from_ref(message_id), &snooze_folder)
                .await?;
        }

        let record = SnoozedMessage {
            id: new_id(),
            account_id: account_id.clone(),
            message_id: message_id.clone(),
            rfc_message_id: msg.rfc_message_id.unwrap_or_else(|| message_id.clone()),
            until: until_ms,
            snooze_folder,
            return_folder,
        };
        self.mail_store.upsert_snoozed(&record).await?;
        Ok(record)
    }

    /// Processes all due snoozed messages whose `until <= now`.
    pub async fn tick_once(&self, now: TimestampMs) -> PoolbResult<u32> {
        let due = self.mail_store.list_due_snoozed(now).await?;
        let mut woken = 0u32;

        for item in due {
            let _ = self
                .mail_store
                .move_messages_local(
                    std::slice::from_ref(&item.message_id),
                    &item.return_folder,
                )
                .await;
            let _ = self
                .mail_store
                .update_message_flags(&MessageFlagUpdate {
                    message_ids: vec![item.message_id.clone()],
                    is_read: Some(false),
                    is_starred: None,
                    is_answered: None,
                    is_muted: None,
                })
                .await;

            if let Ok(Some(msg)) = self.mail_store.get_message(&item.message_id).await {
                self.events.emit(AppEvent::NotificationTriggered {
                    id: format!("snooze_wake_{}", item.id),
                    account_id: item.account_id.clone(),
                    message_id: item.message_id.clone(),
                    title: format!("Snoozed: {}", msg.subject),
                    body: msg.snippet,
                    sender_email: msg.from.email,
                    actions: vec![],
                });
                self.events.emit(AppEvent::MessageUpdated {
                    account_id: item.account_id.clone(),
                    message_id: item.message_id.clone(),
                    thread_id: msg.thread_id,
                });
            }

            self.mail_store.delete_snoozed(&item.id).await?;
            woken = woken.saturating_add(1);
        }

        Ok(woken)
    }

    /// Runs the 15-second snooze wake loop until `cancel` is triggered.
    pub async fn run(self: Arc<Self>, cancel: CancellationToken) {
        let mut interval = tokio::time::interval(Duration::from_secs(15));
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = interval.tick() => {
                    if let Err(e) = self.tick_once(now_ms()).await {
                        warn!(error = %e, "SnoozeWorker tick error");
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// FollowUpWorker (Waiting for Reply detector)
// ---------------------------------------------------------------------------

/// Scans Sent messages within the past 30 days whose age exceeds `follow_up_days`,
/// containing a question (`?`) with no newer incoming reply in the same thread,
/// applying the `"followup"` synthetic label.
pub struct FollowUpWorker {
    mail_store: Arc<dyn MailStore>,
}

impl FollowUpWorker {
    #[must_use]
    pub fn new(mail_store: Arc<dyn MailStore>) -> Self {
        Self { mail_store }
    }

    /// Runs a single follow-up scan across an account's Sent threads.
    pub async fn scan_account(
        &self,
        account_id: &AccountId,
        own_email: &str,
        follow_up_days: u8,
        now: TimestampMs,
    ) -> PoolbResult<Vec<MessageId>> {
        if follow_up_days == 0 {
            return Ok(Vec::new());
        }

        let min_age_ms = i64::from(follow_up_days) * 86_400_000;
        let max_age_ms = 30i64 * 86_400_000;
        let own_lower = own_email.trim().to_ascii_lowercase();

        let page = self
            .mail_store
            .list_threads(&ThreadListQuery {
                account_ids: Some(vec![account_id.clone()]),
                mailbox_role: Some(MailboxRole::Sent),
                limit: 200,
                ..ThreadListQuery::default()
            })
            .await?;

        let mut flagged = Vec::new();
        for thread in page.items {
            let messages = self.mail_store.get_thread_messages(&thread.id).await?;
            let Some(latest) = messages.iter().max_by_key(|m| m.date) else {
                continue;
            };

            // Must be sent by us (no newer incoming reply from someone else).
            if latest.from.normalized_email() != own_lower {
                continue;
            }
            let age = now.saturating_sub(latest.date);
            if age < min_age_ms || age > max_age_ms {
                continue;
            }
            // Must ask a question (`?` in subject, snippet, or plain text).
            let asks_question = latest.subject.contains('?')
                || latest.snippet.contains('?')
                || latest
                    .plain_text
                    .as_deref()
                    .is_some_and(|t| t.contains('?'));
            if !asks_question {
                continue;
            }

            if !latest.label_keys.iter().any(|k| k == "followup") {
                self.mail_store
                    .set_message_labels(
                        std::slice::from_ref(&latest.id),
                        &["followup".to_string()],
                        &[],
                    )
                    .await?;
                flagged.push(latest.id.clone());
            }
        }

        Ok(flagged)
    }
}

// ---------------------------------------------------------------------------
// Crash-Safe Cross-Account TransferRunner (WAL state machine)
// ---------------------------------------------------------------------------

/// Crash-safe cross-account transfer runner implementing the durable WAL state machine:
/// `Waiting -> Placing -> Placed -> Done` (plus reversible `Undoing`).
///
/// Guarantees:
/// - Source messages are NEVER deleted/moved until target placement is durably confirmed.
/// - Deduplicates target placement by `rfc_message_id` (`already_existed_at_target`).
/// - Resumes seamlessly from persisted `TransferJob` state after a crash/restart.
pub struct TransferRunner {
    mail_store: Arc<dyn MailStore>,
}

impl TransferRunner {
    #[must_use]
    pub fn new(mail_store: Arc<dyn MailStore>) -> Self {
        Self { mail_store }
    }

    /// Creates and persists a new durable `TransferJob` WAL entry.
    pub async fn create_job(
        &self,
        source_account_id: AccountId,
        source_folder_path: String,
        target_account_id: AccountId,
        target_folder_path: String,
        is_copy: bool,
        items: Vec<TransferItem>,
    ) -> PoolbResult<TransferJob> {
        let now = now_ms();
        let job = TransferJob {
            id: new_id(),
            source_account_id,
            source_folder_path,
            source_uid_validity: 0,
            target_account_id,
            target_folder_path,
            target_uid_validity: 0,
            is_copy,
            undoing: false,
            items,
            created_at: now,
            updated_at: now,
        };
        self.mail_store.upsert_transfer_job(&job).await?;
        Ok(job)
    }

    /// Advances a `TransferJob` through its WAL state machine using pluggable download/append/delete
    /// hooks (allowing both real IMAP execution and deterministic crash-recovery tests).
    pub async fn execute_job<FDownload, FAppend, FDelete>(
        &self,
        mut job: TransferJob,
        mut download_source: FDownload,
        mut append_target: FAppend,
        mut delete_source: FDelete,
    ) -> PoolbResult<TransferJob>
    where
        FDownload: FnMut(u64) -> BoxFuture<'static, PoolbResult<Vec<u8>>>,
        FAppend: FnMut(Option<String>, Vec<u8>) -> BoxFuture<'static, PoolbResult<(u64, bool)>>,
        FDelete: FnMut(u64) -> BoxFuture<'static, PoolbResult<()>>,
    {
        for idx in 0..job.items.len() {
            if matches!(
                job.items[idx].step,
                TransferStep::Done | TransferStep::Failed
            ) {
                continue;
            }

            // Step 1: Waiting -> Placing (download source bytes to CAS blob store)
            if job.items[idx].step == TransferStep::Waiting {
                let source_uid = job.items[idx].source_uid;
                let raw = match download_source(source_uid).await {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        job.items[idx].step = TransferStep::Failed;
                        job.items[idx].error = Some(e.to_string());
                        continue;
                    }
                };
                let hash = self.mail_store.put_blob(&raw, true).await?;
                job.items[idx].temp_blob_hash = Some(hash);
                job.items[idx].step = TransferStep::Placing;
                job.updated_at = now_ms();
                self.mail_store.upsert_transfer_job(&job).await?;
            }

            // Step 2: Placing -> Placed (append to target with Message-ID dedup)
            if job.items[idx].step == TransferStep::Placing {
                let temp_hash = job.items[idx].temp_blob_hash.clone();
                let source_uid = job.items[idx].source_uid;
                let rfc_msg_id = job.items[idx].rfc_message_id.clone();
                let bytes = match temp_hash {
                    Some(h) => self
                        .mail_store
                        .get_blob(&h)
                        .await?
                        .ok_or_else(|| PoolbError::Storage("missing temp transfer blob".into()))?,
                    None => download_source(source_uid).await?,
                };
                match append_target(rfc_msg_id, bytes).await {
                    Ok((target_uid, existed)) => {
                        job.items[idx].target_uid = Some(target_uid);
                        job.items[idx].already_existed_at_target = existed;
                        job.items[idx].step = TransferStep::Placed;
                        job.updated_at = now_ms();
                        self.mail_store.upsert_transfer_job(&job).await?;
                    }
                    Err(e) => {
                        job.items[idx].step = TransferStep::Failed;
                        job.items[idx].error = Some(e.to_string());
                        continue;
                    }
                }
            }

            // Step 3: Placed -> Done (only delete source on Move AFTER target confirms!)
            if job.items[idx].step == TransferStep::Placed {
                let source_uid = job.items[idx].source_uid;
                if !job.is_copy
                    && let Err(e) = delete_source(source_uid).await
                {
                    job.items[idx].error =
                        Some(format!("target placed but source delete failed: {e}"));
                    job.items[idx].step = TransferStep::Failed;
                    continue;
                }
                job.items[idx].step = TransferStep::Done;
                job.updated_at = now_ms();
                self.mail_store.upsert_transfer_job(&job).await?;
            }
        }

        info!(job_id = %job.id, items = job.items.len(), "TransferJob execution pass finished");
        Ok(job)
    }

    /// Lists all pending/incomplete transfer jobs for crash recovery on app startup.
    pub async fn pending_jobs(&self) -> PoolbResult<Vec<TransferJob>> {
        let all = self.mail_store.list_transfer_jobs().await?;
        let pending: Vec<_> = all
            .into_iter()
            .filter(|j| {
                j.items
                    .iter()
                    .any(|it| !matches!(it.step, TransferStep::Done | TransferStep::Failed))
            })
            .collect();
        debug!(count = pending.len(), "Discovered pending transfer WAL jobs");
        Ok(pending)
    }
}
