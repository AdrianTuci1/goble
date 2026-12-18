//! Stable machine-readable CUA error codes.

use serde::{Deserialize, Serialize};

/// One CUA failure. `code` is the stable machine-readable identifier; the
/// message is actionable prose and never carries a code prefix on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{code}: {message}")]
pub struct CuaError {
    pub code: String,
    pub message: String,
}

impl CuaError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new("INVALID_REQUEST", message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED", message)
    }

    pub fn platform_pending(platform: &str) -> Self {
        Self::new(
            "PLATFORM_PENDING",
            format!("The {platform} native computer-use backend is declared but not implemented in this phase"),
        )
    }

    pub fn stale_snapshot(message: impl Into<String>) -> Self {
        Self::new("STALE_SNAPSHOT", message)
    }

    pub fn stale_app(message: impl Into<String>) -> Self {
        Self::new("STALE_APP", message)
    }

    pub fn window_changed(message: impl Into<String>) -> Self {
        Self::new("WINDOW_CHANGED", message)
    }

    pub fn system_input_disabled() -> Self {
        Self::new(
            "SYSTEM_INPUT_DISABLED",
            "System input is disabled by default; enable it explicitly in config and pass useSystemPointer/useSystemInput on the operation",
        )
    }
}

pub type CuaResult<T> = Result<T, CuaError>;
