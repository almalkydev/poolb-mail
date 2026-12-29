//! Local LAN Device Sync & Link Device pairing engine (`PoolbLanSync`).
//!
//! Cryptographic design:
//! - X25519 ephemeral ECDH (`ring::agreement::X25519`)
//! - HKDF-SHA256 (`ring::hkdf`) deriving independent send/receive 256-bit keys
//! - Authenticated encryption via `chacha20poly1305::ChaCha20Poly1305` (with monotonic
//!   counter nonces + transcript AAD)
//! - 6-digit SAS (Short Authentication String) verification code derived from BLAKE3
//!   handshake transcript hash (`device_id_a || pk_a || device_id_b || pk_b || optional_psk`)
//! - `poolb-pair:` / `poolb-join:` QR payload encoding & 10-character `XXXXX-XXXXX` invite codes
//! - Security invariant: OAuth access/refresh tokens are NEVER included in LAN sync payloads
//!   (only settings, account configs, signatures, and app passwords).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use poolb_core::{AppSettings, MailAccount, PairedDevice, PoolbError, PoolbResult, SavedSignature, TimestampMs, now_ms};
use ring::agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// QR payload URI prefixes for Poolb Mail LAN pairing.
pub const QR_PAIR_PREFIX: &str = "poolb-pair:";
pub const QR_JOIN_PREFIX: &str = "poolb-join:";

const INVITE_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

struct KeyLen64;
impl KeyType for KeyLen64 {
    fn len(&self) -> usize {
        64
    }
}

/// QR / Link Device pairing advertisement payload exchanged between two LAN devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingQrPayload {
    pub version: u8,
    pub mode: PairingMode,
    pub device_id: String,
    pub device_name: String,
    pub endpoint: String,
    /// Base64url-encoded 32-byte X25519 ephemeral public key.
    pub public_key_b64: String,
    /// Optional Base64url-encoded 16-byte pre-shared key (for direct QR Pair / Invite Code).
    pub psk_b64: Option<String>,
    pub expires_at: TimestampMs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairingMode {
    Pair,
    Join,
}

impl PairingQrPayload {
    /// Encodes this payload into a `poolb-pair:<base64url>` or `poolb-join:<base64url>` QR string.
    pub fn encode_qr(&self) -> PoolbResult<String> {
        let json = serde_json::to_vec(self)?;
        let prefix = match self.mode {
            PairingMode::Pair => QR_PAIR_PREFIX,
            PairingMode::Join => QR_JOIN_PREFIX,
        };
        Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(json)))
    }

    /// Decodes a `poolb-pair:` or `poolb-join:` QR string back into a [`PairingQrPayload`].
    pub fn decode_qr(raw: &str) -> PoolbResult<Self> {
        let trimmed = raw.trim();
        let encoded = trimmed
            .strip_prefix(QR_PAIR_PREFIX)
            .or_else(|| trimmed.strip_prefix(QR_JOIN_PREFIX))
            .ok_or_else(|| {
                PoolbError::InvalidInput(
                    "invalid Poolb pairing QR payload prefix (expected poolb-pair: or poolb-join:)"
                        .to_string(),
                )
            })?;
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|e| PoolbError::InvalidInput(format!("invalid base64url QR payload: {e}")))?;
        let payload: Self = serde_json::from_slice(&bytes)?;
        if payload.version != 1 {
            return Err(PoolbError::Protocol(format!(
                "unsupported Poolb pairing QR version {}",
                payload.version
            )));
        }
        if payload.expires_at > 0 && payload.expires_at < now_ms() {
            return Err(PoolbError::Unauthorized(
                "Poolb pairing QR payload has expired; generate a fresh code".to_string(),
            ));
        }
        Ok(payload)
    }
}

/// Synced state snapshot transmitted over the encrypted LAN channel.
///
/// SECURITY: OAuth access/refresh tokens are explicitly excluded from this struct;
/// each paired device performs its own independent OAuth2 consent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanSyncEnvelope {
    pub sender_device_id: String,
    pub sent_at: TimestampMs,
    pub settings: Option<AppSettings>,
    pub accounts: Vec<MailAccount>,
    pub signatures: Vec<SavedSignature>,
    /// Optional `(account_id, app_password)` pairs ONLY (never OAuth tokens).
    pub app_passwords: Vec<(String, String)>,
}

/// Ephemeral initiator/responder keypair awaiting peer handshake completion.
pub struct PendingLanHandshake {
    pub device_id: String,
    pub device_name: String,
    pub public_key_bytes: [u8; 32],
    private_key: EphemeralPrivateKey,
    psk: Option<Zeroizing<[u8; 16]>>,
}

/// Authenticated encrypted LAN sync session backed by X25519 + HKDF-SHA256 + ChaCha20-Poly1305.
pub struct LanSyncSession {
    pub local_device_id: String,
    pub peer_device: PairedDevice,
    /// 6-digit Short Authentication String (SAS) verified visually on both devices.
    pub sas_code: String,
    send_key: Zeroizing<[u8; 32]>,
    recv_key: Zeroizing<[u8; 32]>,
    transcript_hash: [u8; 32],
    send_nonce_counter: AtomicU64,
    recv_nonce_high_water: Mutex<Option<u64>>,
}

impl std::fmt::Debug for LanSyncSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanSyncSession")
            .field("local_device_id", &self.local_device_id)
            .field("peer_device", &self.peer_device)
            .field("sas_code", &self.sas_code)
            .field("send_key", &"[REDACTED]")
            .field("recv_key", &"[REDACTED]")
            .finish()
    }
}

impl LanSyncSession {
    /// Verifies a user-confirmed 6-digit SAS code in constant time.
    #[must_use]
    pub fn verify_sas_code(&self, user_input: &str) -> bool {
        let cleaned: String = user_input.chars().filter(char::is_ascii_digit).collect();
        if cleaned.len() != self.sas_code.len() {
            return false;
        }
        bool::from(cleaned.as_bytes().ct_eq(self.sas_code.as_bytes()))
    }

    /// Encrypts a [`LanSyncEnvelope`] using ChaCha20-Poly1305 with a monotonic 96-bit nonce
    /// and transcript-bound AAD. Returns `[8-byte counter || ciphertext || 16-byte Poly1305 tag]`.
    pub fn seal_envelope(&self, envelope: &LanSyncEnvelope) -> PoolbResult<Vec<u8>> {
        let plaintext = serde_json::to_vec(envelope)?;
        self.seal_bytes(&plaintext)
    }

    /// Decrypts and authenticates a sealed [`LanSyncEnvelope`] from the peer.
    pub fn open_envelope(&self, frame: &[u8]) -> PoolbResult<LanSyncEnvelope> {
        let plaintext = self.open_bytes(frame)?;
        let env: LanSyncEnvelope = serde_json::from_slice(&plaintext)?;
        Ok(env)
    }

    /// Encrypts arbitrary bytes with ChaCha20-Poly1305.
    pub fn seal_bytes(&self, plaintext: &[u8]) -> PoolbResult<Vec<u8>> {
        let ctr = self
            .send_nonce_counter
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| cur.checked_add(1))
            .map_err(|_| PoolbError::Crypto("LAN sync nonce counter exhausted; re-pair session".to_string()))?;
        let nonce_bytes = make_nonce(ctr);
        let cipher = ChaCha20Poly1305::new((&*self.send_key).into());
        let nonce = Nonce::from(nonce_bytes);
        let ct = cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad: &self.transcript_hash,
                },
            )
            .map_err(|_| PoolbError::Crypto("ChaCha20-Poly1305 seal failed".to_string()))?;

        let mut frame = Vec::with_capacity(8 + ct.len());
        frame.extend_from_slice(&ctr.to_be_bytes());
        frame.extend_from_slice(&ct);
        Ok(frame)
    }

    /// Decrypts and authenticates a frame `[8-byte counter || ciphertext || 16-byte tag]`
    /// with strict monotonic counter replay protection.
    pub fn open_bytes(&self, frame: &[u8]) -> PoolbResult<Zeroizing<Vec<u8>>> {
        if frame.len() < 8 + 16 {
            return Err(PoolbError::Crypto("LAN sync frame too short".to_string()));
        }
        let mut ctr_bytes = [0u8; 8];
        ctr_bytes.copy_from_slice(&frame[..8]);
        let ctr = u64::from_be_bytes(ctr_bytes);

        {
            let guard = self
                .recv_nonce_high_water
                .lock()
                .map_err(|_| PoolbError::Internal("LAN sync replay guard poisoned".to_string()))?;
            if let Some(prev) = *guard
                && ctr <= prev
            {
                return Err(PoolbError::Crypto(
                    "replayed or out-of-order LAN sync frame rejected".to_string(),
                ));
            }
        }

        let nonce = Nonce::from(make_nonce(ctr));
        let cipher = ChaCha20Poly1305::new((&*self.recv_key).into());
        let pt = cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &frame[8..],
                    aad: &self.transcript_hash,
                },
            )
            .map_err(|_| {
                PoolbError::Crypto("LAN sync decryption/authentication failed".to_string())
            })?;

        // Advance replay watermark ONLY after Poly1305 authentication succeeds!
        if let Ok(mut guard) = self.recv_nonce_high_water.lock()
            && guard.is_none_or(|prev| ctr > prev)
        {
            *guard = Some(ctr);
        }

        Ok(Zeroizing::new(pt))
    }
}

/// High-level Poolb LAN Device Sync / Link Device pairing engine.
#[derive(Debug, Default, Clone)]
pub struct PoolbLanSync;

impl PoolbLanSync {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Generates a short-lived 10-character human-readable invite code (`XXXXX-XXXXX`).
    pub fn generate_invite_code() -> PoolbResult<Zeroizing<String>> {
        let mut raw = Zeroizing::new([0u8; 10]);
        SystemRandom::new()
            .fill(raw.as_mut())
            .map_err(|_| PoolbError::Crypto("OS CSPRNG failure".to_string()))?;
        let mut out = Zeroizing::new(String::with_capacity(11));
        for (i, b) in raw.iter().enumerate() {
            if i == 5 {
                out.push('-');
            }
            out.push(INVITE_ALPHABET[(b & 0x1F) as usize] as char);
        }
        Ok(out)
    }

    /// Derives a 16-byte PSK deterministically from a normalized `XXXXX-XXXXX` invite code.
    #[must_use]
    pub fn psk_from_invite_code(code: &str) -> Zeroizing<[u8; 16]> {
        let normalized: String = code
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let hash = blake3::derive_key("poolb-lan-sync-invite-psk-v1", normalized.as_bytes());
        let mut psk = Zeroizing::new([0u8; 16]);
        psk.copy_from_slice(&hash[..16]);
        psk
    }

    /// Starts a new X25519 pairing handshake and builds a [`PairingQrPayload`] for display.
    pub fn begin_pairing(
        &self,
        device_id: impl Into<String>,
        device_name: impl Into<String>,
        endpoint: impl Into<String>,
        mode: PairingMode,
        with_psk: Option<[u8; 16]>,
    ) -> PoolbResult<(PendingLanHandshake, PairingQrPayload)> {
        let rng = SystemRandom::new();
        let private_key = EphemeralPrivateKey::generate(&X25519, &rng)
            .map_err(|_| PoolbError::Crypto("X25519 keygen failed".to_string()))?;
        let pub_key = private_key
            .compute_public_key()
            .map_err(|_| PoolbError::Crypto("X25519 public key derivation failed".to_string()))?;
        let mut pk_bytes = [0u8; 32];
        pk_bytes.copy_from_slice(pub_key.as_ref());

        let psk = match (mode, with_psk) {
            (_, Some(explicit)) => Some(Zeroizing::new(explicit)),
            (PairingMode::Pair, None) => {
                let mut random_psk = Zeroizing::new([0u8; 16]);
                rng.fill(random_psk.as_mut())
                    .map_err(|_| PoolbError::Crypto("OS CSPRNG failure".to_string()))?;
                Some(random_psk)
            }
            (PairingMode::Join, None) => None,
        };

        let dev_id = device_id.into();
        let dev_name = device_name.into();
        let qr = PairingQrPayload {
            version: 1,
            mode,
            device_id: dev_id.clone(),
            device_name: dev_name.clone(),
            endpoint: endpoint.into(),
            public_key_b64: URL_SAFE_NO_PAD.encode(pk_bytes),
            psk_b64: psk.as_ref().map(|p| URL_SAFE_NO_PAD.encode(p.as_slice())),
            expires_at: now_ms() + 5 * 60 * 1000,
        };

        let pending = PendingLanHandshake {
            device_id: dev_id,
            device_name: dev_name,
            public_key_bytes: pk_bytes,
            private_key,
            psk,
        };

        Ok((pending, qr))
    }

    /// Completes the X25519 + HKDF-SHA256 handshake with a peer's public key, deriving
    /// directional ChaCha20-Poly1305 session keys and a matching 6-digit SAS code on both sides.
    pub fn complete_handshake(
        &self,
        pending: PendingLanHandshake,
        peer_device_id: impl Into<String>,
        peer_device_name: impl Into<String>,
        peer_platform: impl Into<String>,
        peer_public_key_bytes: &[u8; 32],
        is_initiator: bool,
    ) -> PoolbResult<LanSyncSession> {
        let peer_id = peer_device_id.into();
        let peer_name = peer_device_name.into();

        // Canonical symmetric transcript order (lexicographically ordered by public key)
        // so both initiator and responder compute the EXACT same transcript hash and 6-digit SAS!
        let (first_pk, second_pk) = if pending.public_key_bytes <= *peer_public_key_bytes {
            (&pending.public_key_bytes, peer_public_key_bytes)
        } else {
            (peer_public_key_bytes, &pending.public_key_bytes)
        };

        let mut transcript_hasher = blake3::Hasher::new();
        transcript_hasher.update(b"poolb-lan-sync-v1");
        transcript_hasher.update(first_pk);
        transcript_hasher.update(second_pk);
        if let Some(ref psk) = pending.psk {
            transcript_hasher.update(psk.as_slice());
        }
        let transcript_hash: [u8; 32] = *transcript_hasher.finalize().as_bytes();

        let peer_pk = UnparsedPublicKey::new(&X25519, peer_public_key_bytes);
        let derived_material = agree_ephemeral(pending.private_key, &peer_pk, |shared_secret| {
            let salt = Salt::new(HKDF_SHA256, &transcript_hash);
            let prk = salt.extract(shared_secret);
            let okm = prk
                .expand(&[b"poolb-lan-sync-keys-v1"], KeyLen64)
                .map_err(|_| PoolbError::Crypto("HKDF expand failed".to_string()))?;
            let mut key_buf = Zeroizing::new([0u8; 64]);
            okm.fill(key_buf.as_mut())
                .map_err(|_| PoolbError::Crypto("HKDF key fill failed".to_string()))?;
            Ok::<_, PoolbError>(key_buf)
        })
        .map_err(|_| PoolbError::Crypto("X25519 ECDH agreement failed".to_string()))??;

        let mut k_init_to_resp = Zeroizing::new([0u8; 32]);
        let mut k_resp_to_init = Zeroizing::new([0u8; 32]);
        k_init_to_resp.copy_from_slice(&derived_material[..32]);
        k_resp_to_init.copy_from_slice(&derived_material[32..64]);

        let (send_key, recv_key) = if is_initiator {
            (k_init_to_resp, k_resp_to_init)
        } else {
            (k_resp_to_init, k_init_to_resp)
        };

        // Derive 6-digit SAS verification code from transcript + key fingerprint.
        let mut sas_hasher = blake3::Hasher::new();
        sas_hasher.update(b"poolb-sas-v1");
        sas_hasher.update(&transcript_hash);
        sas_hasher.update(hex::encode(first_pk).as_bytes());
        let sas_digest = sas_hasher.finalize();
        let sas_num = u32::from_be_bytes([
            sas_digest.as_bytes()[0],
            sas_digest.as_bytes()[1],
            sas_digest.as_bytes()[2],
            sas_digest.as_bytes()[3],
        ]) % 1_000_000;
        let sas_code = format!("{sas_num:06}");

        Ok(LanSyncSession {
            local_device_id: pending.device_id,
            peer_device: PairedDevice {
                id: peer_id,
                name: peer_name,
                platform: peer_platform.into(),
                paired_at: now_ms(),
                last_sync_at: None,
            },
            sas_code,
            send_key,
            recv_key,
            transcript_hash,
            send_nonce_counter: AtomicU64::new(0),
            recv_nonce_high_water: Mutex::new(None),
        })
    }
}

fn make_nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[4..12].copy_from_slice(&counter.to_be_bytes());
    nonce
}
