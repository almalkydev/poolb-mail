//! Typed domain errors shared across all Poolb Mail crates and IPC boundaries.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use ts_rs::TS;

/// Stable machine-readable error code exposed across IPC and CLI boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotFound,
    AlreadyExists,
    InvalidInput,
    Unauthorized,
    PermissionDenied,
    SecretVault,
    Crypto,
    SsrfBlocked,
    Storage,
    Network,
    Protocol,
    RateLimited,
    AiProvider,
    Timeout,
    Cancelled,
    Internal,
}

/// Serializable error payload sent across Tauri IPC and CLI JSON-RPC boundaries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
}

/// Core domain error enum used by all Poolb Mail crates.
#[derive(Debug, Error)]
pub enum PoolbError {
    #[error("not found: {0}")]
    NotFound(String),

    #[error("already exists: {0}")]
    AlreadyExists(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("secret vault error: {0}")]
    SecretVault(String),

    #[error("cryptography error: {0}")]
    Crypto(String),

    #[error("blocked by SSRF policy: {0}")]
    SsrfBlocked(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("network error: {0}")]
    Network(String),

    #[error("protocol error: {0}")]
    Protocol(String),

    #[error("rate limited: {0}")]
    RateLimited(String),

    #[error("AI provider error: {0}")]
    AiProvider(String),

    #[error("operation timed out: {0}")]
    Timeout(String),

    #[error("operation cancelled")]
    Cancelled,

    #[error("internal error: {0}")]
    Internal(String),
}

impl PoolbError {
    #[must_use]
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::NotFound(_) => ErrorCode::NotFound,
            Self::AlreadyExists(_) => ErrorCode::AlreadyExists,
            Self::InvalidInput(_) => ErrorCode::InvalidInput,
            Self::Unauthorized(_) => ErrorCode::Unauthorized,
            Self::PermissionDenied(_) => ErrorCode::PermissionDenied,
            Self::SecretVault(_) => ErrorCode::SecretVault,
            Self::Crypto(_) => ErrorCode::Crypto,
            Self::SsrfBlocked(_) => ErrorCode::SsrfBlocked,
            Self::Storage(_) => ErrorCode::Storage,
            Self::Network(_) => ErrorCode::Network,
            Self::Protocol(_) => ErrorCode::Protocol,
            Self::RateLimited(_) => ErrorCode::RateLimited,
            Self::AiProvider(_) => ErrorCode::AiProvider,
            Self::Timeout(_) => ErrorCode::Timeout,
            Self::Cancelled => ErrorCode::Cancelled,
            Self::Internal(_) => ErrorCode::Internal,
        }
    }

    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Network(_) | Self::RateLimited(_) | Self::Timeout(_)
        )
    }

    #[must_use]
    pub fn to_payload(&self) -> ErrorPayload {
        ErrorPayload {
            code: self.code(),
            message: self.to_string(),
            retryable: self.is_retryable(),
        }
    }
}

impl From<serde_json::Error> for PoolbError {
    fn from(err: serde_json::Error) -> Self {
        Self::InvalidInput(err.to_string())
    }
}

impl From<std::io::Error> for PoolbError {
    fn from(err: std::io::Error) -> Self {
        Self::Storage(err.to_string())
    }
}

pub type PoolbResult<T> = Result<T, PoolbError>;
