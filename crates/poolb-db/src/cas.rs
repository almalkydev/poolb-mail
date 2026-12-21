//! Content-addressed attachment & body blob store (`blake3` + `lz4_flex`)
//! paired with a bounded 32 MiB TinyLFU `moka` memory cache and quota trimmer.
//!
//! Blobs are stored at `<data_dir>/blobs/<h[0..2]>/<h>` where `<h>` is the 64-char
//! lowercase hex BLAKE3 digest of the original uncompressed payload. Each file carries
//! a 4-byte framing header (`PLZ4` or `PRAW`) so decompression is deterministic and
//! content integrity is verified via BLAKE3 on read.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use moka::sync::Cache;
use poolb_core::crypto::blake3_hex;
use poolb_core::{PoolbError, PoolbResult};
use uuid::Uuid;

/// Maximum in-memory TinyLFU body/blob cache weight: 32 MiB.
pub const BODY_CACHE_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Time-to-idle for cached blobs in RAM: 15 minutes.
pub const BODY_CACHE_TTI: Duration = Duration::from_secs(15 * 60);

/// Default disk cache cap before LRU trimming (1 GiB -> trims to 900 MiB per `spec-core.md`).
pub const DEFAULT_DISK_CAP_BYTES: u64 = 1024 * 1024 * 1024;
pub const DEFAULT_DISK_TRIM_TARGET_BYTES: u64 = 900 * 1024 * 1024;

/// 4-byte on-disk header identifying an LZ4-compressed CAS blob.
pub const BLOB_MAGIC_LZ4: &[u8; 4] = b"PLZ4";

/// 4-byte on-disk header identifying a raw (uncompressed) CAS blob.
pub const BLOB_MAGIC_RAW: &[u8; 4] = b"PRAW";

/// Minimum payload size worth attempting LZ4 compression on.
const MIN_COMPRESS_BYTES: usize = 64;

/// Maximum single blob cached in RAM (avoid a single 25 MiB attachment evicting the whole body cache).
const MAX_SINGLE_CACHED_BLOB_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone)]
struct CachedBlob {
    compressed: bool,
    data: Arc<Vec<u8>>,
}

/// Content-addressed blob store backed by `<data_dir>/blobs/<h[0..2]>/<h>` + 32 MiB TinyLFU cache.
#[derive(Clone)]
pub struct CasStore {
    blobs_dir: PathBuf,
    cache: Cache<String, CachedBlob>,
}

impl std::fmt::Debug for CasStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CasStore")
            .field("blobs_dir", &self.blobs_dir)
            .field("cached_entries", &self.cache.entry_count())
            .field("cached_bytes", &self.cache.weighted_size())
            .finish()
    }
}

impl CasStore {
    /// Initializes a CAS store rooted at `<data_dir>/blobs`.
    pub fn open(data_dir: impl AsRef<Path>) -> PoolbResult<Self> {
        let blobs_dir = data_dir.as_ref().join("blobs");
        fs::create_dir_all(&blobs_dir)?;
        let cache = Cache::builder()
            .max_capacity(BODY_CACHE_MAX_BYTES)
            .weigher(|_k: &String, v: &CachedBlob| -> u32 {
                v.data.len().min(u32::MAX as usize) as u32
            })
            .time_to_idle(BODY_CACHE_TTI)
            .build();
        Ok(Self { blobs_dir, cache })
    }

    /// Returns the root `<data_dir>/blobs` directory path.
    #[must_use]
    pub fn blobs_dir(&self) -> &Path {
        &self.blobs_dir
    }

    /// Determines whether a MIME type benefits from `lz4_flex` compression.
    ///
    /// Skips already-compressed formats including JPEG, PNG, WEBP, GIF, AVIF, ZIP,
    /// GZIP, ZSTD, MP4, WEBM, MP3, PDF, and OOXML archives.
    #[must_use]
    pub fn is_compressible_mime(mime_type: &str) -> bool {
        let normalized = mime_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();

        if normalized.is_empty() {
            return true;
        }
        if normalized.starts_with("video/") {
            return false;
        }
        if normalized.starts_with("audio/") && normalized != "audio/wav" && normalized != "audio/x-wav"
        {
            return false;
        }
        if normalized.starts_with("application/vnd.openxmlformats-") {
            return false;
        }

        !matches!(
            normalized.as_str(),
            "image/jpeg"
                | "image/jpg"
                | "image/png"
                | "image/webp"
                | "image/gif"
                | "image/avif"
                | "image/heic"
                | "image/heif"
                | "application/pdf"
                | "application/zip"
                | "application/x-zip-compressed"
                | "application/gzip"
                | "application/x-gzip"
                | "application/x-bzip2"
                | "application/x-xz"
                | "application/zstd"
                | "application/x-7z-compressed"
                | "application/x-rar-compressed"
                | "application/vnd.rar"
                | "application/java-archive"
                | "application/epub+zip"
                | "font/woff"
                | "font/woff2"
        )
    }

    /// Validates that a BLAKE3 hash is exactly 64 lowercase/uppercase ASCII hex characters
    /// to eliminate path-traversal risks.
    pub fn validate_hash(blake3_hash: &str) -> PoolbResult<()> {
        if blake3_hash.len() != 64 || !blake3_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(PoolbError::InvalidInput(format!(
                "invalid BLAKE3 blob hash: expected 64 hex chars, got length {}",
                blake3_hash.len()
            )));
        }
        Ok(())
    }

    /// Resolves `<data_dir>/blobs/<h[0..2]>/<h>` for a validated BLAKE3 hash.
    pub fn blob_path(&self, blake3_hash: &str) -> PoolbResult<PathBuf> {
        Self::validate_hash(blake3_hash)?;
        let lower = blake3_hash.to_ascii_lowercase();
        Ok(self.blobs_dir.join(&lower[0..2]).join(&lower))
    }

    /// Stores `bytes` using MIME-type compression selection (`lz4_flex` for compressible types,
    /// raw for JPEG/PNG/WEBP/ZIP/MP4/PDF/etc.) and returns the lowercase hex BLAKE3 hash.
    pub fn put_with_mime(&self, bytes: &[u8], mime_type: &str) -> PoolbResult<String> {
        self.put(bytes, Self::is_compressible_mime(mime_type))
    }

    /// Stores `bytes` in the content-addressed store, deduplicating identical payloads by BLAKE3.
    pub fn put(&self, bytes: &[u8], compress: bool) -> PoolbResult<String> {
        let hash = blake3_hex(bytes);
        let path = self.blob_path(&hash)?;

        // Prepare in-memory representation (LZ4-compressed when beneficial) so the 32 MiB
        // TinyLFU cache packs 3-4x more HTML/text email bodies.
        let (use_lz4, encoded_body) = if compress && bytes.len() >= MIN_COMPRESS_BYTES {
            let compressed = lz4_flex::compress_prepend_size(bytes);
            if compressed.len() < bytes.len() {
                (true, compressed)
            } else {
                (false, bytes.to_vec())
            }
        } else {
            (false, bytes.to_vec())
        };

        if !path.exists() {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let tmp_name = format!("{hash}.{}.tmp", Uuid::now_v7());
            let tmp_path = path.with_file_name(tmp_name);

            {
                let mut file = fs::File::create(&tmp_path)?;
                file.write_all(if use_lz4 {
                    BLOB_MAGIC_LZ4
                } else {
                    BLOB_MAGIC_RAW
                })?;
                file.write_all(&encoded_body)?;
                file.flush()?;
            }

            if let Err(err) = fs::rename(&tmp_path, &path) {
                let _ = fs::remove_file(&tmp_path);
                // Another concurrent writer may have committed the exact same content-addressed file.
                if !path.exists() {
                    return Err(PoolbError::Storage(format!(
                        "failed to commit CAS blob {hash}: {err}"
                    )));
                }
            }
        }

        if encoded_body.len() <= MAX_SINGLE_CACHED_BLOB_BYTES {
            self.cache.insert(
                hash.clone(),
                CachedBlob {
                    compressed: use_lz4,
                    data: Arc::new(encoded_body),
                },
            );
        }

        Ok(hash)
    }

    /// Retrieves and verifies a blob by its BLAKE3 hex hash (serving from the 32 MiB TinyLFU
    /// RAM cache first, falling back to `<data_dir>/blobs/<h[0..2]>/<h>`).
    pub fn get(&self, blake3_hash: &str) -> PoolbResult<Option<Vec<u8>>> {
        Self::validate_hash(blake3_hash)?;
        let hash = blake3_hash.to_ascii_lowercase();

        if let Some(cached) = self.cache.get(&hash) {
            return decode_cached_blob(&cached);
        }

        let path = self.blob_path(&hash)?;
        if !path.exists() {
            return Ok(None);
        }

        let raw_file = fs::read(&path)?;
        let (compressed, payload, decoded) = decode_and_verify_disk_blob(&hash, &raw_file)?;

        if payload.len() <= MAX_SINGLE_CACHED_BLOB_BYTES {
            self.cache.insert(
                hash,
                CachedBlob {
                    compressed,
                    data: Arc::new(payload),
                },
            );
        }

        Ok(Some(decoded))
    }

    /// Checks whether the blob exists on disk.
    #[must_use]
    pub fn contains(&self, blake3_hash: &str) -> bool {
        self.blob_path(blake3_hash)
            .map(|p| p.exists())
            .unwrap_or(false)
    }

    /// Reads the raw framed on-disk blob file (`PLZ4`/`PRAW` + body) for streaming backups
    /// and compression verification tests.
    pub fn read_raw_disk_file(&self, blake3_hash: &str) -> PoolbResult<Option<Vec<u8>>> {
        let path = self.blob_path(blake3_hash)?;
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(fs::read(path)?))
    }

    /// Verifies and installs a raw framed CAS blob file (used during `.poolbbackup` restore).
    pub fn write_raw_disk_file(&self, blake3_hash: &str, raw_file: &[u8]) -> PoolbResult<()> {
        Self::validate_hash(blake3_hash)?;
        let hash = blake3_hash.to_ascii_lowercase();
        let _ = decode_and_verify_disk_blob(&hash, raw_file)?;

        let path = self.blob_path(&hash)?;
        if path.exists() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = path.with_file_name(format!("{hash}.{}.tmp", Uuid::now_v7()));
        fs::write(&tmp_path, raw_file)?;
        if let Err(err) = fs::rename(&tmp_path, &path) {
            let _ = fs::remove_file(&tmp_path);
            if !path.exists() {
                return Err(PoolbError::Storage(format!(
                    "failed to restore CAS blob {hash}: {err}"
                )));
            }
        }
        self.cache.invalidate(&hash);
        Ok(())
    }

    /// Returns all valid 64-char hex blob hashes currently stored on disk.
    pub fn list_blob_hashes(&self) -> PoolbResult<Vec<String>> {
        let mut hashes = Vec::new();
        if !self.blobs_dir.exists() {
            return Ok(hashes);
        }
        for shard in fs::read_dir(&self.blobs_dir)? {
            let shard = shard?;
            if !shard.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(shard.path())? {
                let entry = entry?;
                if !entry.file_type()?.is_file() {
                    continue;
                }
                if let Some(name) = entry.file_name().to_str()
                    && Self::validate_hash(name).is_ok()
                {
                    hashes.push(name.to_ascii_lowercase());
                }
            }
        }
        hashes.sort();
        Ok(hashes)
    }

    /// Computes total on-disk bytes occupied by CAS blobs.
    pub fn total_disk_bytes(&self) -> PoolbResult<u64> {
        let mut total = 0u64;
        if !self.blobs_dir.exists() {
            return Ok(0);
        }
        for shard in fs::read_dir(&self.blobs_dir)? {
            let shard = shard?;
            if !shard.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(shard.path())? {
                let entry = entry?;
                if let Ok(meta) = entry.metadata()
                    && meta.is_file()
                {
                    total = total.saturating_add(meta.len());
                }
            }
        }
        Ok(total)
    }

    /// Removes a single blob from disk and the RAM cache, returning freed bytes.
    pub fn delete_blob(&self, blake3_hash: &str) -> PoolbResult<u64> {
        Self::validate_hash(blake3_hash)?;
        let hash = blake3_hash.to_ascii_lowercase();
        self.cache.invalidate(&hash);
        let path = self.blob_path(&hash)?;
        if !path.exists() {
            return Ok(0);
        }
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        fs::remove_file(&path)?;
        Ok(size)
    }

    /// Deletes all on-disk CAS blobs not present in `referenced_hashes`, returning freed bytes.
    pub fn delete_unreferenced(&self, referenced_hashes: &HashSet<String>) -> PoolbResult<u64> {
        let mut freed = 0u64;
        for hash in self.list_blob_hashes()? {
            if !referenced_hashes.contains(&hash) {
                freed = freed.saturating_add(self.delete_blob(&hash)?);
            }
        }
        Ok(freed)
    }

    /// Trims the CAS disk directory down to `target_bytes` whenever it exceeds `max_bytes`,
    /// evicting oldest-modified blobs first while preserving `protected_hashes`.
    pub fn trim_to_quota(
        &self,
        max_bytes: u64,
        target_bytes: u64,
        protected_hashes: &HashSet<String>,
    ) -> PoolbResult<u64> {
        let mut candidates: Vec<(SystemTime, u64, String, PathBuf)> = Vec::new();
        let mut total = 0u64;

        if !self.blobs_dir.exists() {
            return Ok(0);
        }

        for shard in fs::read_dir(&self.blobs_dir)? {
            let shard = shard?;
            if !shard.file_type()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(shard.path())? {
                let entry = entry?;
                let meta = match entry.metadata() {
                    Ok(m) if m.is_file() => m,
                    _ => continue,
                };
                let size = meta.len();
                total = total.saturating_add(size);

                if let Some(name) = entry.file_name().to_str()
                    && Self::validate_hash(name).is_ok()
                {
                    let hash = name.to_ascii_lowercase();
                    if !protected_hashes.contains(&hash) {
                        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                        candidates.push((mtime, size, hash, entry.path()));
                    }
                }
            }
        }

        if total <= max_bytes {
            return Ok(0);
        }

        // Evict oldest blobs first.
        candidates.sort_by_key(|(mtime, _, _, _)| *mtime);

        let mut freed = 0u64;
        for (_mtime, size, hash, path) in candidates {
            if total <= target_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                self.cache.invalidate(&hash);
                total = total.saturating_sub(size);
                freed = freed.saturating_add(size);
            }
        }

        Ok(freed)
    }

    /// Invalidates all entries in the in-memory TinyLFU cache.
    pub fn invalidate_cache(&self) {
        self.cache.invalidate_all();
        self.cache.run_pending_tasks();
    }

    /// Returns the current number of entries in the TinyLFU RAM cache.
    #[must_use]
    pub fn cache_entry_count(&self) -> u64 {
        self.cache.run_pending_tasks();
        self.cache.entry_count()
    }

    /// Returns the current weighted byte size of the TinyLFU RAM cache (always <= 32 MiB).
    #[must_use]
    pub fn cache_weighted_bytes(&self) -> u64 {
        self.cache.run_pending_tasks();
        self.cache.weighted_size()
    }
}

fn decode_cached_blob(cached: &CachedBlob) -> PoolbResult<Option<Vec<u8>>> {
    if cached.compressed {
        let decompressed = lz4_flex::decompress_size_prepended(&cached.data).map_err(|e| {
            PoolbError::Storage(format!("LZ4 decompression failed for cached blob: {e}"))
        })?;
        Ok(Some(decompressed))
    } else {
        Ok(Some((*cached.data).clone()))
    }
}

fn decode_and_verify_disk_blob(
    expected_hash: &str,
    raw_file: &[u8],
) -> PoolbResult<(bool, Vec<u8>, Vec<u8>)> {
    if raw_file.len() < 4 {
        return Err(PoolbError::Storage(format!(
            "corrupted CAS blob {expected_hash}: file too short"
        )));
    }
    let magic = &raw_file[0..4];
    let payload = &raw_file[4..];

    let (compressed, decoded) = if magic == BLOB_MAGIC_LZ4 {
        let out = lz4_flex::decompress_size_prepended(payload).map_err(|e| {
            PoolbError::Storage(format!(
                "corrupted LZ4 CAS blob {expected_hash}: {e}"
            ))
        })?;
        (true, out)
    } else if magic == BLOB_MAGIC_RAW {
        (false, payload.to_vec())
    } else {
        return Err(PoolbError::Storage(format!(
            "corrupted CAS blob {expected_hash}: unknown magic header"
        )));
    };

    let actual_hash = blake3_hex(&decoded);
    if actual_hash != expected_hash {
        return Err(PoolbError::Storage(format!(
            "CAS blob integrity mismatch: expected {expected_hash}, got {actual_hash}"
        )));
    }

    Ok((compressed, payload.to_vec(), decoded))
}
