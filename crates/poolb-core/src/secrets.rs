//! Secret storage abstraction (`SecretVault`), Windows Credential Manager implementation,
//! and in-memory mock vault for deterministic tests.

use std::collections::HashMap;
use std::sync::RwLock;

use async_trait::async_trait;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use zeroize::Zeroize;

use crate::error::{PoolbError, PoolbResult};

/// Maximum Windows Credential Manager Generic credential blob size in UTF-16 bytes (512 * 5).
const MAX_WIN_CRED_BYTES: usize = 2560;

/// Logical credential namespace under `PoolbMail/<scope>/<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SecretScope {
    MailPassword,
    OAuthTokens,
    AliasSmtpPassword,
    FastmailJmapToken,
    AiApiKey,
    ClassifierApiKey,
    McpBearerToken,
    CliBearerToken,
    DeviceSyncKey,
    Custom(String),
}

impl SecretScope {
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::MailPassword => "mail-password",
            Self::OAuthTokens => "oauth-tokens",
            Self::AliasSmtpPassword => "alias-smtp",
            Self::FastmailJmapToken => "fastmail-jmap",
            Self::AiApiKey => "ai-key",
            Self::ClassifierApiKey => "classifier-key",
            Self::McpBearerToken => "mcp-token",
            Self::CliBearerToken => "cli-token",
            Self::DeviceSyncKey => "device-sync",
            Self::Custom(s) => s.as_str(),
        }
    }

    /// Formats the canonical Windows Credential Manager target name: `PoolbMail/<scope>/<id>`.
    #[must_use]
    pub fn target_name(&self, id: &str) -> String {
        format!("PoolbMail/{}/{}", self.as_str(), id)
    }
}

/// Safe non-secret hint sent to the UI over IPC. Raw secrets never cross IPC.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SecretHint {
    pub configured: bool,
    pub hint: Option<String>,
}

impl SecretHint {
    #[must_use]
    pub fn unconfigured() -> Self {
        Self {
            configured: false,
            hint: None,
        }
    }

    /// Computes a safe masked hint (e.g. `sk-••••4f2a` or `••••4f2a`) without leaking secret material.
    #[must_use]
    pub fn from_secret(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Self::unconfigured();
        }
        let chars: Vec<char> = trimmed.chars().collect();
        let hint = if chars.len() <= 8 {
            "••••".to_string()
        } else {
            let tail: String = chars[chars.len() - 4..].iter().collect();
            let prefix = if trimmed.starts_with("sk-ant-") {
                "sk-ant-"
            } else if trimmed.starts_with("sk-") {
                "sk-"
            } else if trimmed.starts_with("re_") {
                "re_"
            } else if trimmed.starts_with("AIza") {
                "AIza"
            } else if trimmed.starts_with("xai-") {
                "xai-"
            } else if trimmed.starts_with("poolb_") {
                "poolb_"
            } else {
                ""
            };
            format!("{prefix}••••{tail}")
        };
        Self {
            configured: true,
            hint: Some(hint),
        }
    }
}

/// Hexagonal port for OS-backed credential storage.
#[async_trait]
pub trait SecretVault: Send + Sync {
    async fn set_secret(
        &self,
        scope: &SecretScope,
        id: &str,
        secret: SecretString,
    ) -> PoolbResult<()>;

    async fn get_secret(
        &self,
        scope: &SecretScope,
        id: &str,
    ) -> PoolbResult<Option<SecretString>>;

    async fn delete_secret(&self, scope: &SecretScope, id: &str) -> PoolbResult<()>;

    async fn has_secret(&self, scope: &SecretScope, id: &str) -> PoolbResult<bool> {
        Ok(self.get_secret(scope, id).await?.is_some())
    }

    async fn secret_hint(&self, scope: &SecretScope, id: &str) -> PoolbResult<SecretHint> {
        match self.get_secret(scope, id).await? {
            Some(sec) => Ok(SecretHint::from_secret(sec.expose_secret())),
            None => Ok(SecretHint::unconfigured()),
        }
    }
}

/// Production Windows Credential Manager vault backed by `keyring` (`windows-native`).
///
/// Persists every credential under DPAPI user-scoped Windows Generic Credentials with
/// target name `PoolbMail/<scope>/<id>`.
#[derive(Debug, Default)]
pub struct WindowsCredentialVault;

impl WindowsCredentialVault {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    fn entry(scope: &SecretScope, id: &str) -> PoolbResult<keyring::Entry> {
        if id.trim().is_empty() {
            return Err(PoolbError::InvalidInput(
                "secret identifier cannot be empty".to_string(),
            ));
        }
        let target = scope.target_name(id);
        keyring::Entry::new_with_target(&target, "PoolbMail", id)
            .map_err(|e| PoolbError::SecretVault(format!("failed to construct keyring entry: {e}")))
    }
}

#[async_trait]
impl SecretVault for WindowsCredentialVault {
    async fn set_secret(
        &self,
        scope: &SecretScope,
        id: &str,
        secret: SecretString,
    ) -> PoolbResult<()> {
        let utf16_bytes = secret.expose_secret().encode_utf16().count() * 2;
        if utf16_bytes > MAX_WIN_CRED_BYTES {
            return Err(PoolbError::SecretVault(format!(
                "credential exceeds Windows Credential Manager 2560-byte limit ({utf16_bytes} bytes)"
            )));
        }
        let entry = Self::entry(scope, id)?;
        entry
            .set_password(secret.expose_secret())
            .map_err(|e| PoolbError::SecretVault(format!("failed to store credential: {e}")))
    }

    async fn get_secret(
        &self,
        scope: &SecretScope,
        id: &str,
    ) -> PoolbResult<Option<SecretString>> {
        let entry = Self::entry(scope, id)?;
        match entry.get_password() {
            Ok(mut pw) => {
                let sec = SecretString::from(pw.clone());
                pw.zeroize();
                Ok(Some(sec))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(PoolbError::SecretVault(format!(
                "failed to read credential: {e}"
            ))),
        }
    }

    async fn delete_secret(&self, scope: &SecretScope, id: &str) -> PoolbResult<()> {
        let entry = Self::entry(scope, id)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(PoolbError::SecretVault(format!(
                "failed to delete credential: {e}"
            ))),
        }
    }
}

/// Thread-safe in-memory secret vault for unit and integration tests.
#[derive(Debug, Default)]
pub struct InMemorySecretVault {
    entries: RwLock<HashMap<String, SecretString>>,
}

impl InMemorySecretVault {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl SecretVault for InMemorySecretVault {
    async fn set_secret(
        &self,
        scope: &SecretScope,
        id: &str,
        secret: SecretString,
    ) -> PoolbResult<()> {
        if id.trim().is_empty() {
            return Err(PoolbError::InvalidInput(
                "secret identifier cannot be empty".to_string(),
            ));
        }
        let mut guard = self
            .entries
            .write()
            .map_err(|_| PoolbError::SecretVault("in-memory vault lock poisoned".to_string()))?;
        guard.insert(scope.target_name(id), secret);
        Ok(())
    }

    async fn get_secret(
        &self,
        scope: &SecretScope,
        id: &str,
    ) -> PoolbResult<Option<SecretString>> {
        let guard = self
            .entries
            .read()
            .map_err(|_| PoolbError::SecretVault("in-memory vault lock poisoned".to_string()))?;
        Ok(guard.get(&scope.target_name(id)).cloned())
    }

    async fn delete_secret(&self, scope: &SecretScope, id: &str) -> PoolbResult<()> {
        let mut guard = self
            .entries
            .write()
            .map_err(|_| PoolbError::SecretVault("in-memory vault lock poisoned".to_string()))?;
        guard.remove(&scope.target_name(id));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_scope_target_name_matches_spec() {
        assert_eq!(
            SecretScope::AiApiKey.target_name("gemini"),
            "PoolbMail/ai-key/gemini"
        );
        assert_eq!(
            SecretScope::McpBearerToken.target_name("default"),
            "PoolbMail/mcp-token/default"
        );
    }

    #[test]
    fn secret_hint_masks_safely() {
        let hint = SecretHint::from_secret("sk-proj-abcdefghijklmnopqrstuvwxyz4f2a");
        assert!(hint.configured);
        assert_eq!(hint.hint.as_deref(), Some("sk-••••4f2a"));

        let short = SecretHint::from_secret("123456");
        assert!(short.configured);
        assert_eq!(short.hint.as_deref(), Some("••••"));

        let empty = SecretHint::from_secret("   ");
        assert!(!empty.configured);
        assert_eq!(empty.hint, None);
    }

    #[tokio::test]
    async fn in_memory_vault_crud() {
        let vault = InMemorySecretVault::new();
        assert!(!vault.has_secret(&SecretScope::AiApiKey, "openai").await.unwrap());

        vault
            .set_secret(
                &SecretScope::AiApiKey,
                "openai",
                SecretString::from("sk-test-1234567890abcd".to_string()),
            )
            .await
            .unwrap();

        assert!(vault.has_secret(&SecretScope::AiApiKey, "openai").await.unwrap());
        let fetched = vault
            .get_secret(&SecretScope::AiApiKey, "openai")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(fetched.expose_secret(), "sk-test-1234567890abcd");

        let hint = vault
            .secret_hint(&SecretScope::AiApiKey, "openai")
            .await
            .unwrap();
        assert_eq!(hint.hint.as_deref(), Some("sk-••••abcd"));

        vault
            .delete_secret(&SecretScope::AiApiKey, "openai")
            .await
            .unwrap();
        assert!(!vault.has_secret(&SecretScope::AiApiKey, "openai").await.unwrap());
    }
}
