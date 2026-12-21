//! Cryptographic primitives for Poolb Mail:
//! - `.poolbbackup` `POOLB1` streaming 64 KiB AES-256-GCM AEAD + Argon2id encryption/decryption
//! - Read-only `.bloopbackup` v1/v2 (PBKDF2-HMAC-SHA256 310,000 iterations + AES-256-GCM) importer
//! - Constant-time token comparison and CSPRNG bearer/recovery key generators

use std::io::{Cursor, Read, Write};
use std::num::NonZeroU32;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::{PoolbError, PoolbResult};

/// Fixed 6-byte magic header for `.poolbbackup` v1 archives.
pub const POOLB_BACKUP_MAGIC: &[u8; 6] = b"POOLB1";
pub const POOLB_BACKUP_VERSION: u16 = 1;
pub const POOLB_CIPHER_AES_256_GCM: u8 = 1;
pub const POOLB_KDF_ARGON2ID: u8 = 1;
pub const POOLB_DEFAULT_CHUNK_SIZE: u32 = 64 * 1024;
pub const POOLB_HEADER_LEN: usize = 56;

/// Header flag bits for `.poolbbackup`.
pub const FLAG_INCLUDES_ATTACHMENTS: u16 = 1 << 0;
pub const FLAG_INCLUDES_CREDENTIALS: u16 = 1 << 1;
pub const FLAG_COMPRESSED_LZ4: u16 = 1 << 2;

/// Legacy PBKDF2 iteration count for read-only `.bloopbackup` migration.
pub const LEGACY_BLOOP_PBKDF2_ITERS: u32 = 310_000;

const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Constant-time byte-slice comparison safe against timing side-channels.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

/// Constant-time UTF-8 token comparison.
#[must_use]
pub fn constant_time_token_eq(expected: &str, provided: &str) -> bool {
    constant_time_eq(expected.as_bytes(), provided.as_bytes())
}

/// Computes the canonical lowercase hex BLAKE3 digest used for CAS attachment/body blobs.
#[must_use]
pub fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// Generates a 256-bit CSPRNG bearer token formatted as `<prefix>_<64 lowercase hex chars>`.
pub fn generate_bearer_token(prefix: &str) -> PoolbResult<SecretString> {
    let mut raw = Zeroizing::new([0u8; 32]);
    SystemRandom::new()
        .fill(raw.as_mut())
        .map_err(|_| PoolbError::Crypto("OS CSPRNG failure".to_string()))?;
    let hex_str = Zeroizing::new(hex::encode(*raw));
    Ok(SecretString::from(format!("{prefix}_{}", *hex_str)))
}

/// Generates a 24-character Crockford Base32 recovery key (`XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`, 120 bits).
pub fn generate_recovery_key() -> PoolbResult<SecretString> {
    let mut raw = Zeroizing::new([0u8; 24]);
    SystemRandom::new()
        .fill(raw.as_mut())
        .map_err(|_| PoolbError::Crypto("OS CSPRNG failure".to_string()))?;
    let mut out = Zeroizing::new(String::with_capacity(29));
    for (idx, b) in raw.iter().enumerate() {
        if idx > 0 && idx % 4 == 0 {
            out.push('-');
        }
        out.push(CROCKFORD_ALPHABET[(b & 0x1F) as usize] as char);
    }
    Ok(SecretString::from((*out).clone()))
}

/// Normalizes a Crockford Base32 recovery key (strips hyphens/spaces, uppercases, maps I/L->1, O->0).
#[must_use]
pub fn normalize_recovery_key(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'I' | 'L' => '1',
            'O' => '0',
            other => other,
        })
        .collect()
}

/// Argon2id parameters stored in the authenticated `POOLB1` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2Params {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Argon2Params {
    /// Production parameters per specification: `m = 64 MiB`, `t = 3`, `p = 4`.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            m_cost_kib: 65_536,
            t_cost: 3,
            p_cost: 4,
        }
    }

    /// Lightweight parameters strictly for unit tests (never use for production archives).
    #[cfg(test)]
    #[must_use]
    pub const fn fast_for_tests() -> Self {
        Self {
            m_cost_kib: 1024,
            t_cost: 1,
            p_cost: 1,
        }
    }
}

impl Default for Argon2Params {
    fn default() -> Self {
        Self::standard()
    }
}

/// Options controlling `.poolbbackup` creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolbBackupOptions {
    pub includes_attachments: bool,
    pub includes_credentials: bool,
    pub compress_lz4: bool,
    pub chunk_size: u32,
    pub kdf: Argon2Params,
}

impl Default for PoolbBackupOptions {
    fn default() -> Self {
        Self {
            includes_attachments: false,
            includes_credentials: false,
            compress_lz4: true,
            chunk_size: POOLB_DEFAULT_CHUNK_SIZE,
            kdf: Argon2Params::standard(),
        }
    }
}

/// Authenticated 56-byte header of a `.poolbbackup` (`POOLB1`) file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolbBackupHeader {
    pub version: u16,
    pub flags: u16,
    pub cipher_id: u8,
    pub kdf_id: u8,
    pub kdf: Argon2Params,
    pub salt: [u8; 16],
    pub base_nonce: [u8; 12],
    pub chunk_size: u32,
}

impl PoolbBackupHeader {
    #[must_use]
    pub fn includes_attachments(&self) -> bool {
        (self.flags & FLAG_INCLUDES_ATTACHMENTS) != 0
    }

    #[must_use]
    pub fn includes_credentials(&self) -> bool {
        (self.flags & FLAG_INCLUDES_CREDENTIALS) != 0
    }

    #[must_use]
    pub fn compressed_lz4(&self) -> bool {
        (self.flags & FLAG_COMPRESSED_LZ4) != 0
    }

    #[must_use]
    pub fn to_bytes(&self) -> [u8; POOLB_HEADER_LEN] {
        let mut buf = [0u8; POOLB_HEADER_LEN];
        buf[0..6].copy_from_slice(POOLB_BACKUP_MAGIC);
        buf[6..8].copy_from_slice(&self.version.to_be_bytes());
        buf[8..10].copy_from_slice(&self.flags.to_be_bytes());
        buf[10] = self.cipher_id;
        buf[11] = self.kdf_id;
        buf[12..16].copy_from_slice(&self.kdf.m_cost_kib.to_be_bytes());
        buf[16..20].copy_from_slice(&self.kdf.t_cost.to_be_bytes());
        buf[20..24].copy_from_slice(&self.kdf.p_cost.to_be_bytes());
        buf[24..40].copy_from_slice(&self.salt);
        buf[40..52].copy_from_slice(&self.base_nonce);
        buf[52..56].copy_from_slice(&self.chunk_size.to_be_bytes());
        buf
    }

    pub fn from_bytes(buf: &[u8; POOLB_HEADER_LEN]) -> PoolbResult<Self> {
        if &buf[0..6] != POOLB_BACKUP_MAGIC {
            return Err(PoolbError::Crypto(
                "invalid backup magic (expected POOLB1)".to_string(),
            ));
        }
        let version = u16::from_be_bytes([buf[6], buf[7]]);
        if version != POOLB_BACKUP_VERSION {
            return Err(PoolbError::Crypto(format!(
                "unsupported POOLB backup version {version}"
            )));
        }
        let flags = u16::from_be_bytes([buf[8], buf[9]]);
        let cipher_id = buf[10];
        if cipher_id != POOLB_CIPHER_AES_256_GCM {
            return Err(PoolbError::Crypto(format!(
                "unsupported backup cipher id {cipher_id}"
            )));
        }
        let kdf_id = buf[11];
        if kdf_id != POOLB_KDF_ARGON2ID {
            return Err(PoolbError::Crypto(format!(
                "unsupported backup KDF id {kdf_id}"
            )));
        }
        let m_cost_kib = u32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]);
        let t_cost = u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]);
        let p_cost = u32::from_be_bytes([buf[20], buf[21], buf[22], buf[23]]);
        if m_cost_kib == 0 || m_cost_kib > 2 * 1024 * 1024 || t_cost == 0 || t_cost > 64 || p_cost == 0 || p_cost > 32 {
            return Err(PoolbError::Crypto(
                "backup Argon2id parameters out of safe bounds".to_string(),
            ));
        }
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&buf[24..40]);
        let mut base_nonce = [0u8; 12];
        base_nonce.copy_from_slice(&buf[40..52]);
        let chunk_size = u32::from_be_bytes([buf[52], buf[53], buf[54], buf[55]]);
        if !(1024..=16 * 1024 * 1024).contains(&chunk_size) {
            return Err(PoolbError::Crypto(format!(
                "invalid backup chunk size {chunk_size}"
            )));
        }
        Ok(Self {
            version,
            flags,
            cipher_id,
            kdf_id,
            kdf: Argon2Params {
                m_cost_kib,
                t_cost,
                p_cost,
            },
            salt,
            base_nonce,
            chunk_size,
        })
    }
}

fn derive_argon2id_key(
    passphrase: &[u8],
    salt: &[u8; 16],
    kdf: Argon2Params,
) -> PoolbResult<Zeroizing<[u8; 32]>> {
    let params = Params::new(kdf.m_cost_kib, kdf.t_cost, kdf.p_cost, Some(32))
        .map_err(|e| PoolbError::Crypto(format!("invalid Argon2id params: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(passphrase, salt, key.as_mut())
        .map_err(|e| PoolbError::Crypto(format!("Argon2id derivation failed: {e}")))?;
    Ok(key)
}

fn chunk_nonce(base_nonce: &[u8; 12], chunk_index: u64) -> PoolbResult<Nonce> {
    if chunk_index == u64::MAX {
        return Err(PoolbError::Crypto("backup chunk counter overflow".to_string()));
    }
    let mut nonce = *base_nonce;
    let ctr = chunk_index.to_be_bytes();
    for i in 0..8 {
        nonce[4 + i] ^= ctr[i];
    }
    Ok(Nonce::assume_unique_for_key(nonce))
}

fn chunk_aad(header_bytes: &[u8; POOLB_HEADER_LEN], chunk_index: u64, is_final: bool) -> [u8; POOLB_HEADER_LEN + 9] {
    let mut aad = [0u8; POOLB_HEADER_LEN + 9];
    aad[0..POOLB_HEADER_LEN].copy_from_slice(header_bytes);
    aad[POOLB_HEADER_LEN..POOLB_HEADER_LEN + 8].copy_from_slice(&chunk_index.to_be_bytes());
    aad[POOLB_HEADER_LEN + 8] = u8::from(is_final);
    aad
}

fn read_chunk_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

/// Encrypts a stream into the `.poolbbackup` `POOLB1` 64 KiB streaming AES-256-GCM AEAD format.
///
/// Memory usage stays bounded regardless of archive size; chunk ordering, header fields,
/// and end-of-stream finality are authenticated in every AEAD tag.
pub fn encrypt_poolb_backup_stream<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    passphrase: &str,
    options: PoolbBackupOptions,
) -> PoolbResult<PoolbBackupHeader> {
    if passphrase.is_empty() {
        return Err(PoolbError::InvalidInput(
            "backup passphrase cannot be empty".to_string(),
        ));
    }
    if !(1024..=16 * 1024 * 1024).contains(&options.chunk_size) {
        return Err(PoolbError::InvalidInput(
            "backup chunk size must be between 1 KiB and 16 MiB".to_string(),
        ));
    }

    let rng = SystemRandom::new();
    let mut salt = [0u8; 16];
    let mut base_nonce = [0u8; 12];
    rng.fill(&mut salt)
        .map_err(|_| PoolbError::Crypto("OS CSPRNG failure".to_string()))?;
    rng.fill(&mut base_nonce)
        .map_err(|_| PoolbError::Crypto("OS CSPRNG failure".to_string()))?;

    let mut flags = 0u16;
    if options.includes_attachments {
        flags |= FLAG_INCLUDES_ATTACHMENTS;
    }
    if options.includes_credentials {
        flags |= FLAG_INCLUDES_CREDENTIALS;
    }
    if options.compress_lz4 {
        flags |= FLAG_COMPRESSED_LZ4;
    }

    let header = PoolbBackupHeader {
        version: POOLB_BACKUP_VERSION,
        flags,
        cipher_id: POOLB_CIPHER_AES_256_GCM,
        kdf_id: POOLB_KDF_ARGON2ID,
        kdf: options.kdf,
        salt,
        base_nonce,
        chunk_size: options.chunk_size,
    };
    let header_bytes = header.to_bytes();
    writer.write_all(&header_bytes)?;

    let key_bytes = derive_argon2id_key(passphrase.as_bytes(), &salt, options.kdf)?;
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes.as_ref())
        .map_err(|_| PoolbError::Crypto("failed to initialize AES-256-GCM key".to_string()))?;
    let key = LessSafeKey::new(unbound);

    let chunk_cap = options.chunk_size as usize;
    let mut curr = vec![0u8; chunk_cap];
    let mut next = vec![0u8; chunk_cap];
    let mut curr_len = read_chunk_exact_or_eof(&mut reader, &mut curr)?;
    let mut chunk_index: u64 = 0;

    loop {
        let next_len = if curr_len == 0 {
            0
        } else {
            read_chunk_exact_or_eof(&mut reader, &mut next)?
        };
        let is_final = next_len == 0;

        let mut payload = if options.compress_lz4 {
            lz4_flex::compress_prepend_size(&curr[..curr_len])
        } else {
            curr[..curr_len].to_vec()
        };

        let nonce = chunk_nonce(&header.base_nonce, chunk_index)?;
        let aad = chunk_aad(&header_bytes, chunk_index, is_final);
        key.seal_in_place_append_tag(nonce, Aad::from(aad), &mut payload)
            .map_err(|_| PoolbError::Crypto("AEAD seal failed".to_string()))?;

        let frame_len: u32 = payload
            .len()
            .try_into()
            .map_err(|_| PoolbError::Crypto("encrypted chunk exceeds u32 frame limit".to_string()))?;
        writer.write_all(&frame_len.to_be_bytes())?;
        writer.write_all(&payload)?;

        if is_final {
            break;
        }
        std::mem::swap(&mut curr, &mut next);
        curr_len = next_len;
        chunk_index += 1;
    }

    writer.flush()?;
    Ok(header)
}

/// Decrypts and authenticates a `.poolbbackup` `POOLB1` stream, verifying header integrity,
/// chunk ordering, and absence of truncation or trailing bytes.
pub fn decrypt_poolb_backup_stream<R: Read, W: Write>(
    mut reader: R,
    mut writer: W,
    passphrase: &str,
) -> PoolbResult<PoolbBackupHeader> {
    let mut header_bytes = [0u8; POOLB_HEADER_LEN];
    reader.read_exact(&mut header_bytes).map_err(|_| {
        PoolbError::Crypto("truncated backup header (fewer than 56 bytes)".to_string())
    })?;
    let header = PoolbBackupHeader::from_bytes(&header_bytes)?;

    let key_bytes = derive_argon2id_key(passphrase.as_bytes(), &header.salt, header.kdf)?;
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes.as_ref())
        .map_err(|_| PoolbError::Crypto("failed to initialize AES-256-GCM key".to_string()))?;
    let key = LessSafeKey::new(unbound);

    // Worst-case compressed frame overhead + 16B GCM tag.
    let max_frame_len = (header.chunk_size as usize)
        .saturating_add(header.chunk_size as usize / 16)
        .saturating_add(1024);

    let mut chunk_index: u64 = 0;
    let mut len_buf = [0u8; 4];

    // Read one frame ahead so we know whether the current frame is the final frame.
    reader
        .read_exact(&mut len_buf)
        .map_err(|_| PoolbError::Crypto("truncated backup: missing initial chunk".to_string()))?;
    let mut curr_frame_len = u32::from_be_bytes(len_buf) as usize;

    loop {
        if curr_frame_len < 16 || curr_frame_len > max_frame_len {
            return Err(PoolbError::Crypto(format!(
                "corrupted backup frame length: {curr_frame_len}"
            )));
        }
        let mut frame = vec![0u8; curr_frame_len];
        reader
            .read_exact(&mut frame)
            .map_err(|_| PoolbError::Crypto("truncated backup chunk payload".to_string()))?;

        // Peek next frame length (4 bytes) to determine if this chunk is final.
        let mut next_len_buf = [0u8; 4];
        let peeked = read_chunk_exact_or_eof(&mut reader, &mut next_len_buf)?;
        let is_final = match peeked {
            0 => true,
            4 => false,
            _ => {
                return Err(PoolbError::Crypto(
                    "trailing garbage bytes at end of backup stream".to_string(),
                ));
            }
        };

        let nonce = chunk_nonce(&header.base_nonce, chunk_index)?;
        let aad = chunk_aad(&header_bytes, chunk_index, is_final);
        let plaintext = key
            .open_in_place(nonce, Aad::from(aad), &mut frame)
            .map_err(|_| {
                PoolbError::Crypto(
                    "backup decryption failed (wrong passphrase, tampered, or truncated)"
                        .to_string(),
                )
            })?;

        if header.compressed_lz4() {
            if plaintext.len() < 4 {
                return Err(PoolbError::Crypto(
                    "corrupted LZ4 chunk header".to_string(),
                ));
            }
            let declared_size = u32::from_le_bytes([
                plaintext[0],
                plaintext[1],
                plaintext[2],
                plaintext[3],
            ]);
            if declared_size > header.chunk_size {
                return Err(PoolbError::Crypto(
                    "LZ4 chunk exceeds declared chunk size limit".to_string(),
                ));
            }
            let decompressed = lz4_flex::decompress_size_prepended(plaintext).map_err(|e| {
                PoolbError::Crypto(format!("LZ4 decompression failed: {e}"))
            })?;
            writer.write_all(&decompressed)?;
        } else {
            writer.write_all(plaintext)?;
        }

        if is_final {
            break;
        }
        curr_frame_len = u32::from_be_bytes(next_len_buf) as usize;
        chunk_index += 1;
    }

    writer.flush()?;
    Ok(header)
}

/// Convenience in-memory `.poolbbackup` encryption helper.
pub fn encrypt_poolb_backup(
    plaintext: &[u8],
    passphrase: &str,
    options: PoolbBackupOptions,
) -> PoolbResult<(PoolbBackupHeader, Vec<u8>)> {
    let mut out = Vec::new();
    let header = encrypt_poolb_backup_stream(Cursor::new(plaintext), &mut out, passphrase, options)?;
    Ok((header, out))
}

/// Convenience in-memory `.poolbbackup` decryption helper.
pub fn decrypt_poolb_backup(
    ciphertext: &[u8],
    passphrase: &str,
) -> PoolbResult<(PoolbBackupHeader, Zeroizing<Vec<u8>>)> {
    let mut out = Zeroizing::new(Vec::new());
    let header = decrypt_poolb_backup_stream(Cursor::new(ciphertext), &mut *out, passphrase)?;
    Ok((header, out))
}

// ---------------------------------------------------------------------------
// Read-only legacy `.bloopbackup` v1 / v2 decryptor (migration support)
// ---------------------------------------------------------------------------

/// Legacy PBKDF2-HMAC-SHA256 (310,000 iterations) + AES-256-GCM seal structure.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyBloopSeal {
    /// Base64-encoded 16-byte salt.
    pub salt: String,
    /// Base64-encoded `[12-byte nonce || ciphertext || 16-byte tag]`.
    #[serde(alias = "data", alias = "box", alias = "ciphertext")]
    pub sealed: String,
    /// Optional explicit iteration count (defaults to 310,000).
    pub iterations: Option<u32>,
}

/// Legacy `.bloopbackup` Format v2 encrypted outer envelope (`LockedBackup`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyLockedBackupEnvelope {
    /// Base64-encoded `[12-byte nonce || ciphertext || 16-byte tag]` encrypted under the master key.
    #[serde(rename = "box")]
    pub payload_box: String,
    pub by_password: Option<LegacyBloopSeal>,
    pub by_recovery_key: Option<LegacyBloopSeal>,
}

/// Decrypts raw `[12-byte nonce || ciphertext || 16-byte GCM tag]` using a 32-byte AES-256-GCM key.
pub fn decrypt_aes256_gcm_blob(
    key_bytes: &[u8; 32],
    nonce_ct_tag: &[u8],
) -> PoolbResult<Zeroizing<Vec<u8>>> {
    if nonce_ct_tag.len() < 12 + 16 {
        return Err(PoolbError::Crypto(
            "AES-256-GCM blob too short (must include 12-byte nonce and 16-byte tag)".to_string(),
        ));
    }
    let mut nonce_arr = [0u8; 12];
    nonce_arr.copy_from_slice(&nonce_ct_tag[..12]);
    let mut buf = Zeroizing::new(nonce_ct_tag[12..].to_vec());

    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| PoolbError::Crypto("invalid AES-256-GCM key".to_string()))?;
    let key = LessSafeKey::new(unbound);
    let plain_len = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_arr),
            Aad::empty(),
            buf.as_mut(),
        )
        .map_err(|_| {
            PoolbError::Crypto(
                "legacy backup decryption failed (wrong passphrase or corrupted seal)".to_string(),
            )
        })?
        .len();
    buf.truncate(plain_len);
    Ok(buf)
}

/// Read-only decryptor for a legacy PBKDF2-HMAC-SHA256 (310k) + AES-256-GCM seal.
pub fn decrypt_legacy_bloop_seal(
    seal: &LegacyBloopSeal,
    passphrase: &str,
) -> PoolbResult<Zeroizing<Vec<u8>>> {
    let salt = BASE64_STD
        .decode(seal.salt.trim())
        .map_err(|e| PoolbError::Crypto(format!("invalid base64 salt in legacy seal: {e}")))?;
    if salt.len() < 8 {
        return Err(PoolbError::Crypto("legacy seal salt too short".to_string()));
    }
    let blob = BASE64_STD
        .decode(seal.sealed.trim())
        .map_err(|e| PoolbError::Crypto(format!("invalid base64 ciphertext in legacy seal: {e}")))?;

    let iters = seal.iterations.unwrap_or(LEGACY_BLOOP_PBKDF2_ITERS);
    if !(10_000..=5_000_000).contains(&iters) {
        return Err(PoolbError::Crypto(format!(
            "legacy seal iteration count out of bounds: {iters}"
        )));
    }
    let nz_iters = NonZeroU32::new(iters)
        .ok_or_else(|| PoolbError::Crypto("zero PBKDF2 iterations".to_string()))?;

    let mut derived_key = Zeroizing::new([0u8; 32]);
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        nz_iters,
        &salt,
        passphrase.as_bytes(),
        derived_key.as_mut(),
    );

    decrypt_aes256_gcm_blob(&derived_key, &blob)
}

/// Read-only decryptor for a legacy `.bloopbackup` v2 locked envelope using either
/// the user's backup password or 24-char Crockford Base32 recovery key.
pub fn decrypt_legacy_bloopbackup_v2(
    envelope_json: &[u8],
    secret: &str,
) -> PoolbResult<Zeroizing<Vec<u8>>> {
    let env: LegacyLockedBackupEnvelope = serde_json::from_slice(envelope_json)?;
    let box_bytes = BASE64_STD
        .decode(env.payload_box.trim())
        .map_err(|e| PoolbError::Crypto(format!("invalid base64 box in legacy backup: {e}")))?;

    let mut master_key_vec = None;
    if let Some(pw_seal) = &env.by_password
        && let Ok(k) = decrypt_legacy_bloop_seal(pw_seal, secret)
    {
        master_key_vec = Some(k);
    }
    if master_key_vec.is_none()
        && let Some(rk_seal) = &env.by_recovery_key
    {
        let normalized = normalize_recovery_key(secret);
        if let Ok(k) = decrypt_legacy_bloop_seal(rk_seal, &normalized) {
            master_key_vec = Some(k);
        } else if let Ok(k) = decrypt_legacy_bloop_seal(rk_seal, secret) {
            master_key_vec = Some(k);
        }
    }

    let unwrapped = master_key_vec.ok_or_else(|| {
        PoolbError::Crypto("could not unlock legacy backup with provided passphrase or recovery key".to_string())
    })?;
    if unwrapped.len() != 32 {
        return Err(PoolbError::Crypto(format!(
            "unexpected master key length {} in legacy backup",
            unwrapped.len()
        )));
    }
    let mut master_key = Zeroizing::new([0u8; 32]);
    master_key.copy_from_slice(unwrapped.as_slice());

    decrypt_aes256_gcm_blob(&master_key, &box_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    #[test]
    fn constant_time_comparison_works() {
        assert!(constant_time_token_eq("poolb_secret123", "poolb_secret123"));
        assert!(!constant_time_token_eq("poolb_secret123", "poolb_secret124"));
        assert!(!constant_time_token_eq("poolb_secret123", "poolb_secret12"));
    }

    #[test]
    fn token_and_recovery_key_formats() {
        let tok = generate_bearer_token("poolb").unwrap();
        let s = tok.expose_secret();
        assert!(s.starts_with("poolb_"));
        assert_eq!(s.len(), "poolb_".len() + 64);

        let rk = generate_recovery_key().unwrap();
        assert_eq!(rk.expose_secret().len(), 29); // 24 chars + 5 hyphens
        assert_eq!(normalize_recovery_key(rk.expose_secret()).len(), 24);
        assert_eq!(normalize_recovery_key("iloo-1234"), "11001234");
    }

    #[test]
    fn poolb_backup_roundtrip_multi_chunk_and_empty() {
        let opts = PoolbBackupOptions {
            includes_attachments: true,
            includes_credentials: false,
            compress_lz4: true,
            chunk_size: 4096,
            kdf: Argon2Params::fast_for_tests(),
        };

        // Multi-chunk payload (> 3 chunks)
        let mut payload = Vec::with_capacity(15_000);
        for i in 0..15_000u32 {
            payload.push(((i * 31 + 7) % 251) as u8);
        }

        let (hdr, ct) = encrypt_poolb_backup(&payload, "correct-horse-battery", opts).unwrap();
        assert!(hdr.includes_attachments());
        assert!(!hdr.includes_credentials());
        assert!(hdr.compressed_lz4());

        let (dec_hdr, pt) = decrypt_poolb_backup(&ct, "correct-horse-battery").unwrap();
        assert_eq!(dec_hdr, hdr);
        assert_eq!(pt.as_slice(), payload.as_slice());

        // Wrong passphrase must fail
        assert!(decrypt_poolb_backup(&ct, "wrong-passphrase").is_err());

        // Empty payload roundtrip
        let (_, empty_ct) = encrypt_poolb_backup(b"", "pw", opts).unwrap();
        let (_, empty_pt) = decrypt_poolb_backup(&empty_ct, "pw").unwrap();
        assert!(empty_pt.is_empty());
    }

    #[test]
    fn poolb_backup_detects_tampering_truncation_and_reordering() {
        let opts = PoolbBackupOptions {
            compress_lz4: false,
            chunk_size: 1024,
            kdf: Argon2Params::fast_for_tests(),
            ..PoolbBackupOptions::default()
        };
        let payload = vec![0x42u8; 2500]; // 3 chunks
        let (_, ct) = encrypt_poolb_backup(&payload, "pw", opts).unwrap();

        // Tamper header flag bit
        let mut tampered_hdr = ct.clone();
        tampered_hdr[9] ^= 0x01;
        assert!(decrypt_poolb_backup(&tampered_hdr, "pw").is_err());

        // Truncate last chunk completely (removes chunk 2)
        let first_len = u32::from_be_bytes([ct[56], ct[57], ct[58], ct[59]]) as usize;
        let truncated = &ct[..56 + 4 + first_len];
        assert!(decrypt_poolb_backup(truncated, "pw").is_err());

        // Swap chunk 0 and chunk 1 frames (reordering attack)
        let c0_start = 56;
        let c0_end = c0_start + 4 + first_len;
        let second_len = u32::from_be_bytes([ct[c0_end], ct[c0_end + 1], ct[c0_end + 2], ct[c0_end + 3]]) as usize;
        let c1_end = c0_end + 4 + second_len;
        let mut reordered = Vec::with_capacity(ct.len());
        reordered.extend_from_slice(&ct[..56]);
        reordered.extend_from_slice(&ct[c0_end..c1_end]);
        reordered.extend_from_slice(&ct[c0_start..c0_end]);
        reordered.extend_from_slice(&ct[c1_end..]);
        assert!(decrypt_poolb_backup(&reordered, "pw").is_err());
    }

    #[test]
    fn poolb_backup_standard_argon2id_params_work() {
        let opts = PoolbBackupOptions::default();
        let (_, ct) = encrypt_poolb_backup(b"poolb standard kdf test", "strong-pw", opts).unwrap();
        let (_, pt) = decrypt_poolb_backup(&ct, "strong-pw").unwrap();
        assert_eq!(pt.as_slice(), b"poolb standard kdf test");
    }

    #[test]
    fn legacy_bloopbackup_v2_pbkdf2_310k_decrypts_cleanly() {
        // Synthesize a legacy v2 envelope encrypted with PBKDF2-HMAC-SHA256 310k + AES-256-GCM
        let rng = SystemRandom::new();
        let mut master_key = [0u8; 32];
        let mut salt = [0u8; 16];
        let mut seal_nonce = [0u8; 12];
        let mut box_nonce = [0u8; 12];
        rng.fill(&mut master_key).unwrap();
        rng.fill(&mut salt).unwrap();
        rng.fill(&mut seal_nonce).unwrap();
        rng.fill(&mut box_nonce).unwrap();

        let passphrase = "legacy-migration-password";
        let mut derived = [0u8; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            NonZeroU32::new(LEGACY_BLOOP_PBKDF2_ITERS).unwrap(),
            &salt,
            passphrase.as_bytes(),
            &mut derived,
        );

        let seal_key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &derived).unwrap());
        let mut sealed_mk = master_key.to_vec();
        seal_key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(seal_nonce),
                Aad::empty(),
                &mut sealed_mk,
            )
            .unwrap();
        let mut seal_blob = seal_nonce.to_vec();
        seal_blob.extend_from_slice(&sealed_mk);

        let box_key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &master_key).unwrap());
        let inner_json = br#"{"format":1,"accounts":[]}"#;
        let mut box_ct = inner_json.to_vec();
        box_key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(box_nonce),
                Aad::empty(),
                &mut box_ct,
            )
            .unwrap();
        let mut box_blob = box_nonce.to_vec();
        box_blob.extend_from_slice(&box_ct);

        let envelope = serde_json::json!({
            "box": BASE64_STD.encode(&box_blob),
            "byPassword": {
                "salt": BASE64_STD.encode(salt),
                "sealed": BASE64_STD.encode(&seal_blob),
            }
        });
        let env_bytes = serde_json::to_vec(&envelope).unwrap();

        let decrypted = decrypt_legacy_bloopbackup_v2(&env_bytes, passphrase).unwrap();
        assert_eq!(decrypted.as_slice(), inner_json);

        assert!(decrypt_legacy_bloopbackup_v2(&env_bytes, "bad-pw").is_err());
    }
}
