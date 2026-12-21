//! Command error type serialized across the Tauri IPC boundary as a typed `ErrorPayload`.

use poolb_core::{ErrorPayload, PoolbError};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct CmdError(pub ErrorPayload);

impl From<PoolbError> for CmdError {
    fn from(e: PoolbError) -> Self {
        Self(e.to_payload())
    }
}

impl From<String> for CmdError {
    fn from(message: String) -> Self {
        Self::from(PoolbError::Internal(message))
    }
}

impl From<serde_json::Error> for CmdError {
    fn from(e: serde_json::Error) -> Self {
        Self::from(PoolbError::from(e))
    }
}

pub type CmdResult<T> = Result<T, CmdError>;
