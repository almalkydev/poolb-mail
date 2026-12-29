//! Streaming `.poolbbackup` (`POOLB1`) export & verified restore engine, plus
//! read-only `.bloopbackup` v1/v2 migration importer.
//!
//! - Uses SQLite's online backup API (`rusqlite::backup::Backup`) to capture a
//!   consistent database snapshot without blocking readers.
//! - Wraps the manifest, SQLite snapshot, and optional CAS blobs in a streaming
//!   `PARC0001` container fed straight into `poolb_core::crypto::encrypt_poolb_backup_stream`
//!   (Argon2id + 64 KiB streaming AES-256-GCM AEAD + LZ4), keeping RAM bounded.
//! - Verified restore authenticates every AEAD chunk, validates the SQLite snapshot's
//!   BLAKE3 digest and `PRAGMA integrity_check`, and restores atomically into the live DB.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use poolb_core::crypto::{
    PoolbBackupOptions, decrypt_legacy_bloopbackup_v2, decrypt_poolb_backup_stream,
    encrypt_poolb_backup_stream, generate_recovery_key,
};
use poolb_core::{
    AccountStore, AuthMode, Bookmark, Contact, ContactSource, EmailTemplate, LabelColor,
    MailAccount, MailLabel, MailProvider, MailRule, MailStore, Note, NoteBookmarkStore,
    PoolbError, PoolbResult, RulesStore, SavedSignature, SearchFolder, TimestampMs, TlsMode,
    new_id, now_ms, ContactStore,
};
use rusqlite::{Connection, OpenFlags, backup::Backup};
use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::PoolbDb;
use crate::cas::CasStore;
use crate::codec::map_sql_err;
use crate::engine::run_wal_checkpoint_passive;
use crate::migrations;

const ARCHIVE_MAGIC: &[u8; 8] = b"PARC0001";
const TAG_MANIFEST: u8 = 0x01;
const TAG_SQLITE_DB: u8 = 0x02;
const TAG_CAS_BLOB: u8 = 0x03;
const TAG_EOF: u8 = 0xFF;

/// Upper safety limits during backup restore / legacy import to prevent archive-bomb DoS.
const MAX_BACKUP_DB_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_BACKUP_BLOB_COUNT: u64 = 100_000;
const MAX_LEGACY_BLOOP_BACKUP_BYTES: u64 = 128 * 1024 * 1024;

/// Authenticated JSON manifest stored as entry 1 inside a `.poolbbackup` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub format_version: u32,
    pub app_version: String,
    pub created_at: TimestampMs,
    pub schema_version: u32,
    pub db_size_bytes: u64,
    pub db_blake3: String,
    pub includes_attachments: bool,
    pub blob_count: u64,
    pub account_count: u64,
    pub message_count: u64,
}

/// Result summary returned after exporting a `.poolbbackup` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupExportResult {
    pub file_path: PathBuf,
    pub size_bytes: u64,
    pub manifest: BackupManifest,
    pub recovery_key: Option<String>,
}

/// Result summary returned after restoring a `.poolbbackup` archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupRestoreResult {
    pub manifest: BackupManifest,
    pub restored_blobs: u64,
}

/// Summary returned after importing a read-only legacy `.bloopbackup` v1/v2 archive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BloopImportReport {
    pub format_version: u32,
    pub accounts_imported: usize,
    pub labels_imported: usize,
    pub contacts_imported: usize,
    pub notes_imported: usize,
    pub bookmarks_imported: usize,
    pub rules_imported: usize,
    pub signatures_imported: usize,
    pub templates_imported: usize,
    pub search_folders_imported: usize,
    pub credentials_skipped: bool,
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> PoolbResult<Self> {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::now_v7()));
        fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn blake3_file(path: &Path) -> PoolbResult<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, hasher.finalize().to_hex().to_string()))
}

/// Streaming `Read` adapter that feeds `PARC0001` frames directly into `encrypt_poolb_backup_stream`
/// without loading the SQLite snapshot or CAS blobs into RAM.
struct ArchiveStreamReader {
    prefix_buf: Vec<u8>,
    prefix_pos: usize,
    db_file: Option<BufReader<File>>,
    blobs: Vec<(String, PathBuf, u64)>,
    blob_idx: usize,
    curr_blob_header: Vec<u8>,
    curr_blob_header_pos: usize,
    curr_blob_file: Option<BufReader<File>>,
    eof_written: bool,
}

impl ArchiveStreamReader {
    fn new(
        manifest_bytes: Vec<u8>,
        db_path: &Path,
        db_size: u64,
        blobs: Vec<(String, PathBuf, u64)>,
    ) -> PoolbResult<Self> {
        let mut prefix_buf = Vec::with_capacity(8 + 1 + 8 + manifest_bytes.len() + 1 + 8);
        prefix_buf.extend_from_slice(ARCHIVE_MAGIC);
        prefix_buf.push(TAG_MANIFEST);
        prefix_buf.extend_from_slice(&(manifest_bytes.len() as u64).to_be_bytes());
        prefix_buf.extend_from_slice(&manifest_bytes);
        prefix_buf.push(TAG_SQLITE_DB);
        prefix_buf.extend_from_slice(&db_size.to_be_bytes());

        let db_file = BufReader::with_capacity(64 * 1024, File::open(db_path)?);
        Ok(Self {
            prefix_buf,
            prefix_pos: 0,
            db_file: Some(db_file),
            blobs,
            blob_idx: 0,
            curr_blob_header: Vec::new(),
            curr_blob_header_pos: 0,
            curr_blob_file: None,
            eof_written: false,
        })
    }
}

impl Read for ArchiveStreamReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }

        // 1. Stream header + manifest + db frame header
        if self.prefix_pos < self.prefix_buf.len() {
            let avail = &self.prefix_buf[self.prefix_pos..];
            let n = avail.len().min(out.len());
            out[..n].copy_from_slice(&avail[..n]);
            self.prefix_pos += n;
            return Ok(n);
        }

        // 2. Stream SQLite snapshot file
        if let Some(ref mut db_reader) = self.db_file {
            let n = db_reader.read(out)?;
            if n > 0 {
                return Ok(n);
            }
            self.db_file = None;
        }

        // 3. Stream CAS blobs
        loop {
            if self.curr_blob_header_pos < self.curr_blob_header.len() {
                let avail = &self.curr_blob_header[self.curr_blob_header_pos..];
                let n = avail.len().min(out.len());
                out[..n].copy_from_slice(&avail[..n]);
                self.curr_blob_header_pos += n;
                return Ok(n);
            }

            if let Some(ref mut bf) = self.curr_blob_file {
                let n = bf.read(out)?;
                if n > 0 {
                    return Ok(n);
                }
                self.curr_blob_file = None;
            }

            if self.blob_idx < self.blobs.len() {
                let (hash, path, size) = &self.blobs[self.blob_idx];
                self.blob_idx += 1;

                let hash_bytes = hash.as_bytes();
                let mut hdr = Vec::with_capacity(1 + 2 + hash_bytes.len() + 8);
                hdr.push(TAG_CAS_BLOB);
                hdr.extend_from_slice(&(hash_bytes.len() as u16).to_be_bytes());
                hdr.extend_from_slice(hash_bytes);
                hdr.extend_from_slice(&size.to_be_bytes());

                self.curr_blob_header = hdr;
                self.curr_blob_header_pos = 0;
                self.curr_blob_file = Some(BufReader::with_capacity(64 * 1024, File::open(path)?));
                continue;
            }

            break;
        }

        // 4. Final EOF tag
        if !self.eof_written {
            self.eof_written = true;
            out[0] = TAG_EOF;
            return Ok(1);
        }

        Ok(0)
    }
}

fn read_exact_u64<R: Read>(r: &mut R) -> PoolbResult<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)
        .map_err(|e| PoolbError::Crypto(format!("truncated backup archive length: {e}")))?;
    Ok(u64::from_be_bytes(b))
}

fn read_exact_u16<R: Read>(r: &mut R) -> PoolbResult<u16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)
        .map_err(|e| PoolbError::Crypto(format!("truncated backup archive field: {e}")))?;
    Ok(u16::from_be_bytes(b))
}

fn copy_exact_streaming<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    mut remaining: u64,
    mut hasher: Option<&mut blake3::Hasher>,
) -> PoolbResult<()> {
    let mut buf = [0u8; 64 * 1024];
    while remaining > 0 {
        let to_read = (remaining as usize).min(buf.len());
        let n = reader
            .read(&mut buf[..to_read])
            .map_err(|e| PoolbError::Crypto(format!("truncated backup payload: {e}")))?;
        if n == 0 {
            return Err(PoolbError::Crypto(
                "unexpected EOF inside backup archive entry".to_string(),
            ));
        }
        if let Some(ref mut h) = hasher {
            h.update(&buf[..n]);
        }
        writer.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    writer.flush()?;
    Ok(())
}

impl PoolbDb {
    /// Exports an encrypted `.poolbbackup` (`POOLB1`) archive using production Argon2id parameters
    /// (`m=65536 KiB, t=3, p=4`) + 64 KiB streaming AES-256-GCM AEAD + LZ4.
    pub async fn export_poolb_backup(
        &self,
        destination_path: impl AsRef<Path>,
        passphrase: &str,
        include_attachments: bool,
        generate_recovery: bool,
    ) -> PoolbResult<BackupExportResult> {
        let options = PoolbBackupOptions {
            includes_attachments: include_attachments,
            includes_credentials: false,
            compress_lz4: true,
            ..PoolbBackupOptions::default()
        };
        self.export_poolb_backup_with_options(
            destination_path,
            passphrase,
            options,
            generate_recovery,
        )
        .await
    }

    /// Exports an encrypted `.poolbbackup` archive with explicit `PoolbBackupOptions`.
    pub async fn export_poolb_backup_with_options(
        &self,
        destination_path: impl AsRef<Path>,
        passphrase: &str,
        options: PoolbBackupOptions,
        generate_recovery: bool,
    ) -> PoolbResult<BackupExportResult> {
        let dest = destination_path.as_ref().to_path_buf();
        if let Some(parent) = dest.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let staging = TempDirGuard::new("poolb-backup-export")?;
        let snapshot_path = staging.path().join("snapshot.db");
        let snapshot_path_clone = snapshot_path.clone();

        // Step 1: Online consistent SQLite backup on the writer connection.
        let (schema_version, account_count, message_count) = self
            .engine
            .write_bulk(move |src_conn| {
                let mut dst_conn = Connection::open(&snapshot_path_clone).map_err(map_sql_err)?;
                {
                    let backup = Backup::new(src_conn, &mut dst_conn).map_err(map_sql_err)?;
                    backup
                        .run_to_completion(100, Duration::from_millis(2), None)
                        .map_err(map_sql_err)?;
                }
                let schema_ver = migrations::current_schema_version(&dst_conn)?;
                let acc_cnt: i64 = dst_conn
                    .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
                    .map_err(map_sql_err)?;
                let msg_cnt: i64 = dst_conn
                    .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
                    .map_err(map_sql_err)?;
                Ok((schema_ver, acc_cnt.max(0) as u64, msg_cnt.max(0) as u64))
            })
            .await?;

        let (db_size_bytes, db_blake3) = blake3_file(&snapshot_path)?;

        // Step 2: Gather optional CAS blobs list.
        let mut blobs: Vec<(String, PathBuf, u64)> = Vec::new();
        if options.includes_attachments {
            for hash in self.cas.list_blob_hashes()? {
                let p = self.cas.blob_path(&hash)?;
                if let Ok(meta) = fs::metadata(&p)
                    && meta.is_file()
                {
                    blobs.push((hash, p, meta.len()));
                }
            }
        }

        let manifest = BackupManifest {
            format_version: 1,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            created_at: now_ms(),
            schema_version,
            db_size_bytes,
            db_blake3,
            includes_attachments: options.includes_attachments,
            blob_count: blobs.len() as u64,
            account_count,
            message_count,
        };
        let manifest_bytes = serde_json::to_vec(&manifest)?;

        // Step 3: Stream PARC0001 archive directly into POOLB1 streaming AEAD writer.
        let tmp_out = dest.with_file_name(format!(
            "{}.{}.tmp",
            dest.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("backup"),
            Uuid::now_v7()
        ));

        let reader = ArchiveStreamReader::new(manifest_bytes, &snapshot_path, db_size_bytes, blobs)?;
        {
            let out_file = BufWriter::with_capacity(64 * 1024, File::create(&tmp_out)?);
            encrypt_poolb_backup_stream(reader, out_file, passphrase, options)?;
        }

        if dest.exists() {
            let _ = fs::remove_file(&dest);
        }
        fs::rename(&tmp_out, &dest)?;

        let size_bytes = fs::metadata(&dest)?.len();
        let recovery_key = if generate_recovery {
            Some(generate_recovery_key()?.expose_secret().to_string())
        } else {
            None
        };

        Ok(BackupExportResult {
            file_path: dest,
            size_bytes,
            manifest,
            recovery_key,
        })
    }

    /// Decrypts, verifies (AEAD tags, BLAKE3 digest, `PRAGMA integrity_check`), and atomically
    /// restores a `.poolbbackup` (`POOLB1`) archive into this live `PoolbDb` instance.
    pub async fn restore_poolb_backup(
        &self,
        source_path: impl AsRef<Path>,
        passphrase: &str,
    ) -> PoolbResult<BackupRestoreResult> {
        let src_path = source_path.as_ref().to_path_buf();
        let staging = TempDirGuard::new("poolb-backup-restore")?;
        let decrypted_archive_path = staging.path().join("archive.parc");

        // Step 1: Stream-decrypt & authenticate every 64 KiB AEAD chunk.
        {
            let in_file = BufReader::with_capacity(64 * 1024, File::open(&src_path)?);
            let out_file = BufWriter::with_capacity(64 * 1024, File::create(&decrypted_archive_path)?);
            decrypt_poolb_backup_stream(in_file, out_file, passphrase)?;
        }

        // Step 2: Parse PARC0001 container, verify DB BLAKE3 and CAS blobs.
        let staged_db_path = staging.path().join("restored.db");
        let staged_blobs_dir = staging.path().join("blobs");
        let staged_cas = CasStore::open(staging.path())?;

        let mut reader = BufReader::with_capacity(64 * 1024, File::open(&decrypted_archive_path)?);
        let mut magic = [0u8; 8];
        reader
            .read_exact(&mut magic)
            .map_err(|e| PoolbError::Crypto(format!("truncated archive magic: {e}")))?;
        if &magic != ARCHIVE_MAGIC {
            return Err(PoolbError::Crypto(
                "invalid inner backup archive magic (expected PARC0001)".to_string(),
            ));
        }

        let mut manifest: Option<BackupManifest> = None;
        let mut saw_db = false;
        let mut restored_blobs: u64 = 0;

        loop {
            let mut tag = [0u8; 1];
            reader
                .read_exact(&mut tag)
                .map_err(|e| PoolbError::Crypto(format!("unexpected EOF reading entry tag: {e}")))?;
            match tag[0] {
                TAG_MANIFEST => {
                    let len = read_exact_u64(&mut reader)?;
                    if len > 4 * 1024 * 1024 {
                        return Err(PoolbError::Crypto("backup manifest exceeds 4 MiB limit".to_string()));
                    }
                    let mut buf = vec![0u8; len as usize];
                    reader.read_exact(&mut buf)?;
                    let parsed: BackupManifest = serde_json::from_slice(&buf)?;
                    manifest = Some(parsed);
                }
                TAG_SQLITE_DB => {
                    let len = read_exact_u64(&mut reader)?;
                    if len > MAX_BACKUP_DB_BYTES {
                        return Err(PoolbError::Crypto(format!(
                            "backup SQLite database exceeds {} GiB safety limit",
                            MAX_BACKUP_DB_BYTES / (1024 * 1024 * 1024)
                        )));
                    }
                    let mut out = BufWriter::with_capacity(64 * 1024, File::create(&staged_db_path)?);
                    let mut hasher = blake3::Hasher::new();
                    copy_exact_streaming(&mut reader, &mut out, len, Some(&mut hasher))?;
                    let actual_hash = hasher.finalize().to_hex().to_string();
                    if let Some(ref m) = manifest
                        && actual_hash != m.db_blake3
                    {
                        return Err(PoolbError::Crypto(format!(
                            "restored database BLAKE3 mismatch: expected {}, got {actual_hash}",
                            m.db_blake3
                        )));
                    }
                    saw_db = true;
                }
                TAG_CAS_BLOB => {
                    if restored_blobs >= MAX_BACKUP_BLOB_COUNT {
                        return Err(PoolbError::Crypto(format!(
                            "backup exceeds maximum CAS blob count ({MAX_BACKUP_BLOB_COUNT})"
                        )));
                    }
                    let hash_len = read_exact_u16(&mut reader)? as usize;
                    if hash_len != 64 {
                        return Err(PoolbError::Crypto(format!(
                            "invalid CAS blob hash length {hash_len} in backup"
                        )));
                    }
                    let mut hash_buf = vec![0u8; hash_len];
                    reader.read_exact(&mut hash_buf)?;
                    let hash = String::from_utf8(hash_buf)
                        .map_err(|_| PoolbError::Crypto("non-UTF8 CAS hash in backup".to_string()))?;
                    CasStore::validate_hash(&hash)?;

                    let blob_len = read_exact_u64(&mut reader)?;
                    if blob_len > 256 * 1024 * 1024 {
                        return Err(PoolbError::Crypto(
                            "CAS blob in backup exceeds 256 MiB safety limit".to_string(),
                        ));
                    }
                    let mut raw_blob = vec![0u8; blob_len as usize];
                    reader.read_exact(&mut raw_blob)?;
                    staged_cas.write_raw_disk_file(&hash, &raw_blob)?;
                    restored_blobs = restored_blobs.saturating_add(1);
                }
                TAG_EOF => break,
                other => {
                    return Err(PoolbError::Crypto(format!(
                        "unknown archive entry tag 0x{other:02x}"
                    )));
                }
            }
        }

        let manifest = manifest
            .ok_or_else(|| PoolbError::Crypto("backup archive missing manifest".to_string()))?;
        if !saw_db {
            return Err(PoolbError::Crypto(
                "backup archive missing SQLite snapshot".to_string(),
            ));
        }

        // Step 3: Verify SQLite integrity before touching the live DB!
        {
            let check_conn =
                Connection::open_with_flags(&staged_db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .map_err(map_sql_err)?;
            let integrity: String = check_conn
                .query_row("PRAGMA integrity_check;", [], |r| r.get(0))
                .map_err(map_sql_err)?;
            if !integrity.eq_ignore_ascii_case("ok") {
                return Err(PoolbError::Crypto(format!(
                    "restored SQLite database failed integrity_check: {integrity}"
                )));
            }
        }

        // Step 4: Atomically restore staged SQLite snapshot onto the live writer connection.
        let staged_db_clone = staged_db_path.clone();
        self.engine
            .write_interactive(move |live_conn| {
                let src_conn =
                    Connection::open_with_flags(&staged_db_clone, OpenFlags::SQLITE_OPEN_READ_ONLY)
                        .map_err(map_sql_err)?;
                {
                    let backup = Backup::new(&src_conn, live_conn).map_err(map_sql_err)?;
                    backup
                        .run_to_completion(200, Duration::from_millis(1), None)
                        .map_err(map_sql_err)?;
                }
                migrations::run_migrations(live_conn)?;
                let _ = run_wal_checkpoint_passive(live_conn);
                Ok(())
            })
            .await?;

        // Step 5: Install verified CAS blobs into live CAS store and invalidate RAM cache.
        if staged_blobs_dir.exists() {
            for hash in staged_cas.list_blob_hashes()? {
                if let Some(raw) = staged_cas.read_raw_disk_file(&hash)? {
                    self.cas.write_raw_disk_file(&hash, &raw)?;
                }
            }
        }
        self.cas.invalidate_cache();

        Ok(BackupRestoreResult {
            manifest,
            restored_blobs,
        })
    }

    /// Read-only migration importer for legacy `.bloopbackup` v1 and v2 archives.
    ///
    /// - Format v2 (`LockedBackup` with `box` + `byPassword`/`byRecoveryKey`) is decrypted via
    ///   `poolb_core::crypto::decrypt_legacy_bloopbackup_v2` (PBKDF2-HMAC-SHA256 310k + AES-256-GCM).
    /// - Format v1 JSON is imported directly into `PoolbDb`; legacy credentials (`secrets`) are
    ///   strictly skipped for security.
    pub async fn import_bloop_backup(
        &self,
        source_path: impl AsRef<Path>,
        passphrase_or_recovery_key: Option<&str>,
    ) -> PoolbResult<BloopImportReport> {
        let meta = fs::metadata(source_path.as_ref())?;
        if meta.len() > MAX_LEGACY_BLOOP_BACKUP_BYTES {
            return Err(PoolbError::InvalidInput(format!(
                "legacy backup file exceeds {} MiB safety limit",
                MAX_LEGACY_BLOOP_BACKUP_BYTES / (1024 * 1024)
            )));
        }
        let raw_bytes = fs::read(source_path.as_ref())?;
        let outer: serde_json::Value = serde_json::from_slice(&raw_bytes)?;

        let (format_version, v1_bytes): (u32, Vec<u8>) = if outer.get("box").is_some() {
            let secret = passphrase_or_recovery_key.ok_or_else(|| {
                PoolbError::InvalidInput(
                    "passphrase or recovery key is required for encrypted .bloopbackup v2"
                        .to_string(),
                )
            })?;
            let decrypted = decrypt_legacy_bloopbackup_v2(&raw_bytes, secret)?;
            (2, decrypted.to_vec())
        } else {
            let fmt = outer
                .get("format")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as u32;
            (fmt, raw_bytes)
        };

        let payload: LegacyBloopV1Payload = serde_json::from_slice(&v1_bytes)?;
        let mut report = BloopImportReport {
            format_version,
            credentials_skipped: payload.secrets.is_some(),
            ..BloopImportReport::default()
        };

        let now = now_ms();

        // Import accounts (metadata only — credentials are never imported).
        for acc in payload.accounts {
            let provider = MailProvider::detect_from_email(&acc.email);
            let preset = provider.preset();
            let account = MailAccount {
                id: acc.id.unwrap_or_else(new_id),
                provider,
                auth_mode: preset.default_auth_mode,
                email: acc.email.clone(),
                display_name: acc.display_name.unwrap_or_else(|| acc.email.clone()),
                account_name: acc.account_name.unwrap_or_else(|| acc.email.clone()),
                username: acc.username.unwrap_or_else(|| acc.email.clone()),
                imap_host: acc.imap_host.unwrap_or(preset.imap_host),
                imap_port: acc.imap_port.unwrap_or(preset.imap_port),
                imap_tls: if acc.imap_use_start_tls.unwrap_or(false) {
                    TlsMode::StartTls
                } else {
                    preset.imap_tls
                },
                smtp_host: acc.smtp_host.unwrap_or(preset.smtp_host),
                smtp_port: acc.smtp_port.unwrap_or(preset.smtp_port),
                smtp_tls: if acc.smtp_use_start_tls.unwrap_or(true) {
                    TlsMode::StartTls
                } else {
                    preset.smtp_tls
                },
                use_graph: acc.use_graph.unwrap_or(false),
                oauth_client_id_override: None,
                oauth_tenant_id_override: None,
                color_index: acc.color_index.unwrap_or(0),
                avatar_url: None,
                enabled: acc.enabled.unwrap_or(true),
                sort_order: 0,
                workspace_ids: Vec::new(),
                signature_id: acc.signature_id,
                reply_signature_id: None,
                default_alias_id: None,
                aliases: Vec::new(),
                default_calendar_id: None,
                notification_mode: Default::default(),
                unread_count: 0,
                sync_state: Default::default(),
                created_at: now,
            };
            // Ensure AuthMode imported cleanly
            let _ = AuthMode::AppPassword;
            self.upsert_account(&account).await?;
            report.accounts_imported += 1;
        }

        // Import labels
        for lbl in payload.labels {
            let color_idx = lbl.color.unwrap_or(5) as usize;
            let all_colors = LabelColor::all();
            let color = all_colors[color_idx % all_colors.len()];
            let label = MailLabel {
                key: lbl.key,
                name: lbl.name,
                color,
                icon: "tag".to_string(),
                is_default: lbl.is_default.unwrap_or(false),
                show_in_sidebar: true,
                sort_order: lbl.sort_order.unwrap_or(0),
            };
            self.upsert_label(&label).await?;
            report.labels_imported += 1;
        }

        // Import notes
        for note in payload.notes {
            let lines: Vec<&str> = note.text.lines().collect();
            let title = lines
                .iter()
                .find(|l| !l.trim().is_empty())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| "Untitled Note".to_string());
            let preview = lines
                .iter()
                .filter(|l| !l.trim().is_empty())
                .nth(1)
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let n = Note {
                id: note.id.unwrap_or_else(new_id),
                title,
                text: note.text,
                preview,
                is_pinned: note.is_pinned.unwrap_or(false),
                linked_message_id: None,
                tags: Vec::new(),
                created_at: note.created.unwrap_or(now),
                updated_at: note.modified.unwrap_or(now),
            };
            self.upsert_note(&n).await?;
            report.notes_imported += 1;
        }

        // Import bookmarks (strictly sanitize URLs to public http/https to prevent javascript:/file:/SSRF)
        for bm in payload.bookmarks {
            let safe_url = bm.url.and_then(|raw| {
                poolb_core::ssrf::validate_outbound_url(raw.trim(), false)
                    .ok()
                    .map(|u| u.to_string())
            });
            let b = Bookmark {
                id: bm.id.unwrap_or_else(new_id),
                title: bm.title,
                url: safe_url,
                excerpt: String::new(),
                favicon_url: None,
                email_ref: None,
                note: bm.note.unwrap_or_default(),
                tags: Vec::new(),
                folder: None,
                created_at: bm.added.unwrap_or(now),
                updated_at: bm.added.unwrap_or(now),
            };
            self.upsert_bookmark(&b).await?;
            report.bookmarks_imported += 1;
        }

        // Import contacts
        for c in payload.contacts {
            let display_name = c.display_name.unwrap_or_else(|| {
                format!(
                    "{} {}",
                    c.given_name.as_deref().unwrap_or(""),
                    c.family_name.as_deref().unwrap_or("")
                )
                .trim()
                .to_string()
            });
            let primary_email = c.primary_email.or_else(|| c.emails.first().cloned());
            let contact = Contact {
                id: c.id.unwrap_or_else(new_id),
                source: ContactSource::Imported,
                display_name,
                given_name: c.given_name,
                family_name: c.family_name,
                nickname: None,
                company: c.company,
                job_title: c.job_title,
                primary_email,
                emails: c
                    .emails
                    .into_iter()
                    .map(|e| poolb_core::LabeledValue {
                        label: "work".to_string(),
                        value: e,
                    })
                    .collect(),
                phones: Vec::new(),
                addresses: Vec::new(),
                urls: Vec::new(),
                birthday: c.birthday,
                notes: c.notes.unwrap_or_default(),
                avatar_blob_hash: None,
                is_vip: false,
                is_starred: false,
                is_hidden: false,
                frequency: 0,
                last_contacted_at: None,
                created_at: now,
                updated_at: now,
            };
            self.upsert_contact(&contact).await?;
            report.contacts_imported += 1;
        }

        // Import any Poolb-compatible rules, signatures, templates, and search folders if present
        for r in payload.rules {
            self.upsert_rule(&r).await?;
            report.rules_imported += 1;
        }
        for s in payload.signatures {
            self.upsert_signature(&s).await?;
            report.signatures_imported += 1;
        }
        for t in payload.templates {
            self.upsert_template(&t).await?;
            report.templates_imported += 1;
        }
        for sf in payload.search_folders {
            self.upsert_search_folder(&sf).await?;
            report.search_folders_imported += 1;
        }

        Ok(report)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyBloopV1Payload {
    #[serde(default, alias = "Accounts")]
    accounts: Vec<LegacyBloopAccount>,
    #[serde(default, alias = "Labels")]
    labels: Vec<LegacyBloopLabel>,
    #[serde(default, alias = "Notes")]
    notes: Vec<LegacyBloopNote>,
    #[serde(default, alias = "Bookmarks")]
    bookmarks: Vec<LegacyBloopBookmark>,
    #[serde(default, alias = "Contacts")]
    contacts: Vec<LegacyBloopContact>,
    #[serde(default, alias = "Rules")]
    rules: Vec<MailRule>,
    #[serde(default, alias = "Signatures")]
    signatures: Vec<SavedSignature>,
    #[serde(default, alias = "Templates")]
    templates: Vec<EmailTemplate>,
    #[serde(default, alias = "SearchFolders")]
    search_folders: Vec<SearchFolder>,
    #[serde(default, alias = "Secrets")]
    secrets: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyBloopAccount {
    #[serde(alias = "Id")]
    id: Option<String>,
    #[serde(alias = "Email")]
    email: String,
    #[serde(alias = "DisplayName")]
    display_name: Option<String>,
    #[serde(alias = "AccountName")]
    account_name: Option<String>,
    #[serde(alias = "Username")]
    username: Option<String>,
    #[serde(alias = "ImapHost")]
    imap_host: Option<String>,
    #[serde(alias = "ImapPort")]
    imap_port: Option<u16>,
    #[serde(alias = "ImapUseStartTls")]
    imap_use_start_tls: Option<bool>,
    #[serde(alias = "SmtpHost")]
    smtp_host: Option<String>,
    #[serde(alias = "SmtpPort")]
    smtp_port: Option<u16>,
    #[serde(alias = "SmtpUseStartTls")]
    smtp_use_start_tls: Option<bool>,
    #[serde(alias = "UseGraph")]
    use_graph: Option<bool>,
    #[serde(alias = "ColorIndex")]
    color_index: Option<u8>,
    #[serde(alias = "Enabled")]
    enabled: Option<bool>,
    #[serde(alias = "SignatureId")]
    signature_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyBloopLabel {
    #[serde(alias = "Key")]
    key: String,
    #[serde(alias = "Name")]
    name: String,
    #[serde(alias = "Color")]
    color: Option<u32>,
    #[serde(alias = "IsDefault")]
    is_default: Option<bool>,
    #[serde(alias = "SortOrder")]
    sort_order: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyBloopNote {
    #[serde(alias = "Id")]
    id: Option<String>,
    #[serde(alias = "Text")]
    text: String,
    #[serde(alias = "IsPinned")]
    is_pinned: Option<bool>,
    #[serde(alias = "Created")]
    created: Option<i64>,
    #[serde(alias = "Modified")]
    modified: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyBloopBookmark {
    #[serde(alias = "Id")]
    id: Option<String>,
    #[serde(alias = "Title")]
    title: String,
    #[serde(alias = "Url")]
    url: Option<String>,
    #[serde(alias = "Note")]
    note: Option<String>,
    #[serde(alias = "Added")]
    added: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyBloopContact {
    #[serde(alias = "Id")]
    id: Option<String>,
    #[serde(alias = "DisplayName")]
    display_name: Option<String>,
    #[serde(alias = "GivenName")]
    given_name: Option<String>,
    #[serde(alias = "FamilyName")]
    family_name: Option<String>,
    #[serde(alias = "Company")]
    company: Option<String>,
    #[serde(alias = "JobTitle")]
    job_title: Option<String>,
    #[serde(alias = "PrimaryEmail")]
    primary_email: Option<String>,
    #[serde(default, alias = "Emails")]
    emails: Vec<String>,
    #[serde(alias = "Birthday")]
    birthday: Option<String>,
    #[serde(alias = "Notes")]
    notes: Option<String>,
}
