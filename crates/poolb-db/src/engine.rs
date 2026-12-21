//! 1-Writer + 4-Reader SQLite WAL Engine with priority-lane writes and pinned read-only pool.
//!
//! - Dedicated `poolb-db-writer` OS thread owns the sole read-write `rusqlite::Connection`.
//!   Interactive UI mutations (`WritePriority::Interactive`) strictly preempt bulk sync
//!   inserts (`WritePriority::Bulk`) on every dequeue step.
//! - Four dedicated `poolb-db-reader-0..3` OS threads each own a pinned `SQLITE_OPEN_READ_ONLY`
//!   connection reusing `prepare_cached` statements so reads execute concurrently in
//!   sub-millisecond latency even while bulk sync transactions commit.
//! - Applies exact WAL, cache, mmap, busy timeout, checkpoint, and shutdown `PRAGMA optimize`
//!   settings from `arch-rfc.md` Section 5.1.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use poolb_core::{PoolbError, PoolbResult};
use rusqlite::{Connection, OpenFlags};
use tokio::sync::oneshot;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::migrations;

/// Number of pinned read-only SQLite connections in the concurrent reader pool.
pub const READER_POOL_SIZE: usize = 4;

/// Default periodic passive WAL checkpoint interval (5 minutes).
pub const DEFAULT_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(300);

/// Write scheduling lane priority on the dedicated `poolb-db-writer` OS thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WritePriority {
    /// Interactive UI mutations (flag toggles, moves, label edits, drafts, settings).
    /// Always dequeued ahead of any queued `Bulk` work.
    Interactive,
    /// Preemptible bulk sync inserts, historical backfills, and FTS5 body backfills.
    Bulk,
}

/// Statistics returned by `PRAGMA wal_checkpoint(PASSIVE)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalCheckpointStats {
    pub busy: i64,
    pub log_frames: i64,
    pub checkpointed_frames: i64,
}

/// Live telemetry snapshot for diagnostics and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DbEngineMetrics {
    pub reader_pool_size: usize,
    pub interactive_writes: u64,
    pub bulk_writes: u64,
    pub reads_executed: u64,
    pub interactive_preemptions: u64,
    pub checkpoints_run: u64,
    pub schema_version: u32,
}

type WriteFn = Box<dyn FnOnce(&mut Connection) + Send + 'static>;
type ReadFn = Box<dyn FnOnce(&Connection) + Send + 'static>;

struct WriteQueue {
    interactive: VecDeque<WriteFn>,
    bulk: VecDeque<WriteFn>,
    closed: bool,
}

struct ReadQueue {
    jobs: VecDeque<ReadFn>,
    closed: bool,
}

struct EngineThreads {
    writer: Option<JoinHandle<()>>,
    readers: Vec<JoinHandle<()>>,
}

struct DbEngineInner {
    db_path: PathBuf,
    ephemeral_dir: Option<PathBuf>,
    write_queue: Mutex<WriteQueue>,
    write_cv: Condvar,
    read_queue: Mutex<ReadQueue>,
    read_cv: Condvar,
    threads: Mutex<EngineThreads>,
    shutdown_started: AtomicBool,
    stop_maintenance: Arc<AtomicBool>,
    interactive_writes: AtomicU64,
    bulk_writes: AtomicU64,
    reads_executed: AtomicU64,
    interactive_preemptions: AtomicU64,
    checkpoints_run: AtomicU64,
    schema_version: AtomicU64,
}

impl DbEngineInner {
    fn shutdown_threads(&self) {
        if self.shutdown_started.swap(true, Ordering::AcqRel) {
            return;
        }
        self.stop_maintenance.store(true, Ordering::Release);

        {
            let mut wq = self.write_queue.lock().expect("write queue mutex");
            wq.closed = true;
            self.write_cv.notify_all();
        }
        {
            let mut rq = self.read_queue.lock().expect("read queue mutex");
            rq.closed = true;
            self.read_cv.notify_all();
        }

        let (writer, readers) = {
            let mut guard = self.threads.lock().expect("engine threads mutex");
            (guard.writer.take(), std::mem::take(&mut guard.readers))
        };

        for handle in readers {
            let _ = handle.join();
        }
        if let Some(handle) = writer {
            let _ = handle.join();
        }
    }
}

impl Drop for DbEngineInner {
    fn drop(&mut self) {
        self.shutdown_threads();
        if let Some(dir) = &self.ephemeral_dir {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Thread-safe, cheaply cloneable handle to the 1-Writer + 4-Reader SQLite WAL engine.
#[derive(Clone)]
pub struct DbEngine {
    inner: Arc<DbEngineInner>,
}

impl std::fmt::Debug for DbEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbEngine")
            .field("db_path", &self.inner.db_path)
            .field("ephemeral", &self.inner.ephemeral_dir.is_some())
            .finish()
    }
}

impl DbEngine {
    /// Opens a file-backed SQLite WAL database at `db_path` with 1 dedicated writer thread
    /// and 4 pinned read-only reader threads, running all pending schema migrations.
    pub fn open(db_path: impl AsRef<Path>) -> PoolbResult<Self> {
        Self::open_internal(db_path.as_ref().to_path_buf(), None)
    }

    /// Opens a fast ephemeral SQLite WAL database in an auto-cleaned temporary directory.
    ///
    /// Uses real WAL mode and real 1-Writer + 4-Reader `SQLITE_OPEN_READ_ONLY` connections
    /// so tests exercise exact production concurrency semantics, deleting the temp directory
    /// automatically after all connections close on drop.
    pub fn open_ephemeral() -> PoolbResult<(Self, PathBuf)> {
        let dir = std::env::temp_dir().join(format!("poolb-db-test-{}", Uuid::now_v7()));
        fs::create_dir_all(&dir)?;
        let db_path = dir.join("poolb.db");
        let engine = Self::open_internal(db_path, Some(dir.clone()))?;
        Ok((engine, dir))
    }

    fn open_internal(db_path: PathBuf, ephemeral_dir: Option<PathBuf>) -> PoolbResult<Self> {
        if let Some(parent) = db_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        // Open writer connection synchronously first so pragmas & migrations succeed
        // before spawning the 4 SQLITE_OPEN_READ_ONLY connections.
        let mut writer_conn = open_writer_connection(&db_path)?;
        let schema_version = migrations::run_migrations(&mut writer_conn)?;
        let _ = run_wal_checkpoint_passive(&writer_conn);

        // Open all 4 read-only connections up front so errors propagate deterministically.
        let mut reader_conns = Vec::with_capacity(READER_POOL_SIZE);
        for _ in 0..READER_POOL_SIZE {
            reader_conns.push(open_reader_connection(&db_path)?);
        }

        let inner = Arc::new(DbEngineInner {
            db_path,
            ephemeral_dir,
            write_queue: Mutex::new(WriteQueue {
                interactive: VecDeque::new(),
                bulk: VecDeque::new(),
                closed: false,
            }),
            write_cv: Condvar::new(),
            read_queue: Mutex::new(ReadQueue {
                jobs: VecDeque::new(),
                closed: false,
            }),
            read_cv: Condvar::new(),
            threads: Mutex::new(EngineThreads {
                writer: None,
                readers: Vec::with_capacity(READER_POOL_SIZE),
            }),
            shutdown_started: AtomicBool::new(false),
            stop_maintenance: Arc::new(AtomicBool::new(false)),
            interactive_writes: AtomicU64::new(0),
            bulk_writes: AtomicU64::new(0),
            reads_executed: AtomicU64::new(0),
            interactive_preemptions: AtomicU64::new(0),
            checkpoints_run: AtomicU64::new(0),
            schema_version: AtomicU64::new(u64::from(schema_version)),
        });

        let writer_inner = Arc::clone(&inner);
        let writer_handle = thread::Builder::new()
            .name("poolb-db-writer".to_string())
            .spawn(move || writer_thread_loop(writer_conn, writer_inner))
            .map_err(|e| PoolbError::Storage(format!("failed to spawn poolb-db-writer: {e}")))?;

        let mut reader_handles = Vec::with_capacity(READER_POOL_SIZE);
        for (idx, reader_conn) in reader_conns.into_iter().enumerate() {
            let reader_inner = Arc::clone(&inner);
            let handle = thread::Builder::new()
                .name(format!("poolb-db-reader-{idx}"))
                .spawn(move || reader_thread_loop(reader_conn, reader_inner))
                .map_err(|e| {
                    PoolbError::Storage(format!("failed to spawn poolb-db-reader-{idx}: {e}"))
                })?;
            reader_handles.push(handle);
        }

        {
            let mut guard = inner.threads.lock().expect("engine threads mutex");
            guard.writer = Some(writer_handle);
            guard.readers = reader_handles;
        }

        let engine = Self { inner };
        engine.start_periodic_checkpoint_if_tokio(DEFAULT_CHECKPOINT_INTERVAL);
        Ok(engine)
    }

    /// Starts a lightweight background `PRAGMA wal_checkpoint(PASSIVE)` task when running
    /// inside a Tokio runtime. Holds only a `Weak` reference so it never blocks shutdown.
    pub fn start_periodic_checkpoint_if_tokio(&self, interval: Duration) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let weak: Weak<DbEngineInner> = Arc::downgrade(&self.inner);
            let stop = Arc::clone(&self.inner.stop_maintenance);
            handle.spawn(async move {
                let mut ticker = tokio::time::interval(interval);
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                // Consume the immediate initial tick so we checkpoint after `interval`.
                ticker.tick().await;
                loop {
                    ticker.tick().await;
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };
                    let engine = DbEngine { inner };
                    if let Err(err) = engine.checkpoint_passive().await {
                        warn!(%err, "background wal_checkpoint(PASSIVE) failed");
                    }
                }
            });
        }
    }

    /// Returns the filesystem path of the SQLite database file.
    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.inner.db_path
    }

    /// Returns live engine counters and schema version.
    #[must_use]
    pub fn metrics(&self) -> DbEngineMetrics {
        DbEngineMetrics {
            reader_pool_size: READER_POOL_SIZE,
            interactive_writes: self.inner.interactive_writes.load(Ordering::Relaxed),
            bulk_writes: self.inner.bulk_writes.load(Ordering::Relaxed),
            reads_executed: self.inner.reads_executed.load(Ordering::Relaxed),
            interactive_preemptions: self.inner.interactive_preemptions.load(Ordering::Relaxed),
            checkpoints_run: self.inner.checkpoints_run.load(Ordering::Relaxed),
            schema_version: self.inner.schema_version.load(Ordering::Relaxed) as u32,
        }
    }

    /// Executes a read-only closure on one of the 4 pinned `SQLITE_OPEN_READ_ONLY` connections.
    pub async fn read<F, T>(&self, f: F) -> PoolbResult<T>
    where
        F: FnOnce(&Connection) -> PoolbResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let job: ReadFn = Box::new(move |conn| {
            let _ = tx.send(f(conn));
        });

        {
            let mut rq = self.inner.read_queue.lock().expect("read queue mutex");
            if rq.closed {
                return Err(PoolbError::Storage("database engine is shut down".to_string()));
            }
            rq.jobs.push_back(job);
            self.inner.read_cv.notify_one();
        }

        rx.await
            .map_err(|_| PoolbError::Storage("reader worker channel dropped".to_string()))?
    }

    /// Executes a read-write closure on the dedicated `poolb-db-writer` thread at the given priority.
    pub async fn write<F, T>(&self, priority: WritePriority, f: F) -> PoolbResult<T>
    where
        F: FnOnce(&mut Connection) -> PoolbResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let job: WriteFn = Box::new(move |conn| {
            let _ = tx.send(f(conn));
        });

        {
            let mut wq = self.inner.write_queue.lock().expect("write queue mutex");
            if wq.closed {
                return Err(PoolbError::Storage("database engine is shut down".to_string()));
            }
            match priority {
                WritePriority::Interactive => wq.interactive.push_back(job),
                WritePriority::Bulk => wq.bulk.push_back(job),
            }
            self.inner.write_cv.notify_one();
        }

        rx.await
            .map_err(|_| PoolbError::Storage("writer worker channel dropped".to_string()))?
    }

    /// Convenience alias for `write(WritePriority::Interactive, f)`.
    pub async fn write_interactive<F, T>(&self, f: F) -> PoolbResult<T>
    where
        F: FnOnce(&mut Connection) -> PoolbResult<T> + Send + 'static,
        T: Send + 'static,
    {
        self.write(WritePriority::Interactive, f).await
    }

    /// Convenience alias for `write(WritePriority::Bulk, f)`.
    pub async fn write_bulk<F, T>(&self, f: F) -> PoolbResult<T>
    where
        F: FnOnce(&mut Connection) -> PoolbResult<T> + Send + 'static,
        T: Send + 'static,
    {
        self.write(WritePriority::Bulk, f).await
    }

    /// Runs `PRAGMA wal_checkpoint(PASSIVE)` on the writer connection.
    pub async fn checkpoint_passive(&self) -> PoolbResult<WalCheckpointStats> {
        let counter = Arc::clone(&self.inner);
        self.write_bulk(move |conn| {
            let stats = run_wal_checkpoint_passive(conn)?;
            counter.checkpoints_run.fetch_add(1, Ordering::Relaxed);
            Ok(stats)
        })
        .await
    }

    /// Runs `PRAGMA optimize;` on the writer connection.
    pub async fn optimize(&self) -> PoolbResult<()> {
        self.write_bulk(|conn| {
            conn.execute_batch("PRAGMA optimize;")
                .map_err(|e| PoolbError::Storage(format!("PRAGMA optimize failed: {e}")))
        })
        .await
    }

    /// Flushes remaining writes, runs `PRAGMA wal_checkpoint(PASSIVE)` and `PRAGMA optimize;`,
    /// and cleanly joins the writer and all 4 reader threads. Idempotent.
    pub fn shutdown(&self) {
        self.inner.shutdown_threads();
    }
}

/// Opens the sole read-write connection with exact startup pragmas from `arch-rfc.md` Section 5.1.
pub(crate) fn open_writer_connection(db_path: &Path) -> PoolbResult<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags)
        .map_err(|e| PoolbError::Storage(format!("failed to open writer SQLite DB: {e}")))?;

    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -65536;
         PRAGMA mmap_size = 268435456;
         PRAGMA temp_store = MEMORY;
         PRAGMA wal_autocheckpoint = 1000;
         PRAGMA journal_size_limit = 67108864;",
    )
    .map_err(|e| PoolbError::Storage(format!("failed to apply writer pragmas: {e}")))?;

    Ok(conn)
}

/// Opens a pinned read-only connection with exact reader pragmas from `arch-rfc.md` Section 5.1.
fn open_reader_connection(db_path: &Path) -> PoolbResult<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags)
        .map_err(|e| PoolbError::Storage(format!("failed to open reader SQLite DB: {e}")))?;

    conn.execute_batch(
        "PRAGMA query_only = ON;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -16384;
         PRAGMA mmap_size = 268435456;
         PRAGMA temp_store = MEMORY;",
    )
    .map_err(|e| PoolbError::Storage(format!("failed to apply reader pragmas: {e}")))?;

    Ok(conn)
}

pub(crate) fn run_wal_checkpoint_passive(conn: &Connection) -> PoolbResult<WalCheckpointStats> {
    conn.query_row("PRAGMA wal_checkpoint(PASSIVE);", [], |row| {
        Ok(WalCheckpointStats {
            busy: row.get(0)?,
            log_frames: row.get(1)?,
            checkpointed_frames: row.get(2)?,
        })
    })
    .map_err(|e| PoolbError::Storage(format!("PRAGMA wal_checkpoint(PASSIVE) failed: {e}")))
}

fn writer_thread_loop(mut conn: Connection, inner: Arc<DbEngineInner>) {
    loop {
        let next_job: Option<(WriteFn, WritePriority)> = {
            let mut wq = inner.write_queue.lock().expect("write queue mutex");
            loop {
                if let Some(job) = wq.interactive.pop_front() {
                    if !wq.bulk.is_empty() {
                        inner
                            .interactive_preemptions
                            .fetch_add(1, Ordering::Relaxed);
                    }
                    break Some((job, WritePriority::Interactive));
                }
                if let Some(job) = wq.bulk.pop_front() {
                    break Some((job, WritePriority::Bulk));
                }
                if wq.closed {
                    break None;
                }
                wq = inner.write_cv.wait(wq).expect("write condvar wait");
            }
        };

        let Some((job, priority)) = next_job else {
            break;
        };

        job(&mut conn);
        match priority {
            WritePriority::Interactive => {
                inner.interactive_writes.fetch_add(1, Ordering::Relaxed);
            }
            WritePriority::Bulk => {
                inner.bulk_writes.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    // Graceful shutdown maintenance: passive WAL checkpoint + query planner optimize.
    if let Err(err) = run_wal_checkpoint_passive(&conn) {
        debug!(%err, "shutdown wal_checkpoint(PASSIVE) skipped");
    }
    if let Err(err) = conn.execute_batch("PRAGMA optimize;") {
        debug!(%err, "shutdown PRAGMA optimize skipped");
    }
}

fn reader_thread_loop(conn: Connection, inner: Arc<DbEngineInner>) {
    loop {
        let next_job: Option<ReadFn> = {
            let mut rq = inner.read_queue.lock().expect("read queue mutex");
            loop {
                if let Some(job) = rq.jobs.pop_front() {
                    break Some(job);
                }
                if rq.closed {
                    break None;
                }
                rq = inner.read_cv.wait(rq).expect("read condvar wait");
            }
        };

        let Some(job) = next_job else {
            break;
        };

        job(&conn);
        inner.reads_executed.fetch_add(1, Ordering::Relaxed);
    }
}
