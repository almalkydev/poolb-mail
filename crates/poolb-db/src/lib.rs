//! `poolb-db` — High-performance 1-Writer + 4-Reader SQLite WAL + FTS5 storage engine,
//! `blake3` + `lz4_flex` content-addressed blob store, 32 MiB TinyLFU body cache,
//! structured search query parser, and streaming `.poolbbackup` / `.bloopbackup` engine.

pub mod backup;
pub mod cas;
mod codec;
pub mod engine;
pub mod migrations;
pub mod search;
pub mod seed;
pub mod stores;

use std::fs;
use std::path::{Path, PathBuf};

use poolb_core::PoolbResult;

pub use backup::{BackupExportResult, BackupManifest, BackupRestoreResult, BloopImportReport};
pub use cas::{BODY_CACHE_MAX_BYTES, CasStore};
pub use engine::{
    DEFAULT_CHECKPOINT_INTERVAL, DbEngine, DbEngineMetrics, READER_POOL_SIZE, WalCheckpointStats,
    WritePriority,
};
pub use migrations::LATEST_SCHEMA_VERSION;
pub use search::{BuiltSearchSql, FolderFilter, ParsedSearchQuery, build_search_sql, parse_search_query};
pub use seed::DemoFixtureSummary;
pub use stores::mail::{FollowUpRecord, MAX_AI_SUMMARIES};
pub use stores::settings_rules::MAX_RULE_UNDO_LOG_ENTRIES;

/// Primary storage facade implementing all 9 `poolb-core` store traits:
/// `MailStore`, `AccountStore`, `CalendarStore`, `ContactStore`, `NoteBookmarkStore`,
/// `SettingsStore`, `RulesStore`, `MemoryStore`, and `AuditStore`.
///
/// Cheaply cloneable (`Arc`-backed); safe to share across Tauri commands, sync workers,
/// AI tools, and MCP handlers.
#[derive(Clone, Debug)]
pub struct PoolbDb {
    data_dir: PathBuf,
    pub(crate) engine: DbEngine,
    pub(crate) cas: CasStore,
}

impl PoolbDb {
    /// Opens a persistent file-backed `PoolbDb` rooted at `data_dir`.
    ///
    /// Creates `<data_dir>/poolb.db` (WAL mode, 1 dedicated writer thread + 4 pinned
    /// read-only connections) and `<data_dir>/blobs/` (BLAKE3 CAS store), applying all
    /// pending schema migrations automatically.
    pub fn open(data_dir: impl AsRef<Path>) -> PoolbResult<Self> {
        let data_dir = data_dir.as_ref().to_path_buf();
        fs::create_dir_all(&data_dir)?;
        let db_path = data_dir.join("poolb.db");
        let engine = DbEngine::open(&db_path)?;
        let cas = CasStore::open(&data_dir)?;
        Ok(Self {
            data_dir,
            engine,
            cas,
        })
    }

    /// Opens a fast ephemeral test `PoolbDb` backed by an auto-cleaned temporary WAL directory.
    ///
    /// Exercises genuine SQLite WAL mode, 1-Writer + 4-Reader concurrent reads, FTS5,
    /// CAS blobs, and online backups; cleans up automatically on drop after all connections close.
    pub fn open_in_memory() -> PoolbResult<Self> {
        let (engine, temp_dir) = DbEngine::open_ephemeral()?;
        let cas = CasStore::open(&temp_dir)?;
        Ok(Self {
            data_dir: temp_dir,
            engine,
            cas,
        })
    }

    /// Returns the root data directory (`poolb.db` + `blobs/`).
    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Returns the SQLite database file path.
    #[must_use]
    pub fn db_path(&self) -> &Path {
        self.engine.db_path()
    }

    /// Returns a reference to the underlying 1W/4R SQLite WAL engine.
    #[must_use]
    pub fn engine(&self) -> &DbEngine {
        &self.engine
    }

    /// Returns a reference to the `blake3` + `lz4_flex` CAS store & 32 MiB TinyLFU cache.
    #[must_use]
    pub fn cas(&self) -> &CasStore {
        &self.cas
    }

    /// Returns live engine counters and applied schema version.
    #[must_use]
    pub fn metrics(&self) -> DbEngineMetrics {
        self.engine.metrics()
    }

    /// Runs `PRAGMA wal_checkpoint(PASSIVE)` on the writer thread.
    pub async fn checkpoint_passive(&self) -> PoolbResult<WalCheckpointStats> {
        self.engine.checkpoint_passive().await
    }

    /// Runs `PRAGMA optimize;` on the writer thread.
    pub async fn optimize(&self) -> PoolbResult<()> {
        self.engine.optimize().await
    }

    /// Gracefully flushes remaining writes, runs `PRAGMA wal_checkpoint(PASSIVE)` and
    /// `PRAGMA optimize;`, and joins the writer + 4 reader threads.
    pub fn shutdown(&self) {
        self.engine.shutdown();
    }
}
