//! Four disruption levels and the host-side operation gate.
//!
//! Levels (background-first; lower numbers are more disruptive to the user):
//! 1. system input (physical cursor / keyboard, disabled by default, explicit approval),
//! 2. explicit foreground activation,
//! 3. non-activating window restore,
//! 4. background AX / window-directed input with no cursor movement.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::consent::ConsentMode;
use crate::error::{CuaError, CuaResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisruptionLevel {
    SystemInput,
    ForegroundActivation,
    WindowRestore,
    Background,
}

impl DisruptionLevel {
    pub fn number(self) -> u8 {
        match self {
            DisruptionLevel::SystemInput => 1,
            DisruptionLevel::ForegroundActivation => 2,
            DisruptionLevel::WindowRestore => 3,
            DisruptionLevel::Background => 4,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            DisruptionLevel::SystemInput => "system_input",
            DisruptionLevel::ForegroundActivation => "foreground_activation",
            DisruptionLevel::WindowRestore => "window_restore",
            DisruptionLevel::Background => "background",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DisruptionLevel::SystemInput => "Level 1 — system input",
            DisruptionLevel::ForegroundActivation => "Level 2 — foreground activation",
            DisruptionLevel::WindowRestore => "Level 3 — window restore",
            DisruptionLevel::Background => "Level 4 — background",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            DisruptionLevel::SystemInput => {
                "Moves the real cursor or sends global keyboard/mouse input; disabled by default and requires explicit approval."
            }
            DisruptionLevel::ForegroundActivation => {
                "Explicitly activates or focuses the target application; changes the user's foreground app."
            }
            DisruptionLevel::WindowRestore => {
                "Restores an unhidden/unminimized window without requesting foreground activation."
            }
            DisruptionLevel::Background => {
                "AX invoke/set/select or window-directed input with no cursor movement; background-first default."
            }
        }
    }

    pub fn info(self) -> DisruptionLevelInfo {
        DisruptionLevelInfo {
            level: self.number(),
            key: self.key().to_string(),
            label: self.label().to_string(),
            description: self.description().to_string(),
        }
    }

    pub fn all() -> [DisruptionLevel; 4] {
        [
            DisruptionLevel::SystemInput,
            DisruptionLevel::ForegroundActivation,
            DisruptionLevel::WindowRestore,
            DisruptionLevel::Background,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisruptionLevelInfo {
    pub level: u8,
    pub key: String,
    pub label: String,
    pub description: String,
}

/// Classify one operation/params pair into its disruption level.
pub fn method_disruption_level(method: &str, params: &Value) -> DisruptionLevel {
    let system_pointer = params
        .get("useSystemPointer")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let system_input = params
        .get("useSystemInput")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if system_pointer || system_input {
        return DisruptionLevel::SystemInput;
    }
    match method {
        "activate" => DisruptionLevel::ForegroundActivation,
        "show" => DisruptionLevel::WindowRestore,
        _ => DisruptionLevel::Background,
    }
}

pub fn disruption_level_for(method: &str, params: &Value) -> DisruptionLevel {
    method_disruption_level(method, params)
}

/// `true` when the operation explicitly requests physical/system input.
pub fn requests_system_input(method: &str, params: &Value) -> bool {
    if matches!(method, "activate" | "show") {
        return false;
    }
    let pointer = params
        .get("useSystemPointer")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let input = params
        .get("useSystemInput")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    pointer || input
}

/// Host-side computer-use configuration/policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CuaPolicy {
    pub enabled: bool,
    pub allow_system_input: bool,
    pub consent: ConsentMode,
    /// Conversation/session identity used for session-scoped grants.
    pub session_id: String,
    /// Optional explicit helper executable path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_path: Option<std::path::PathBuf>,
    /// Optional consent-store JSON path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent_store_path: Option<std::path::PathBuf>,
}

impl Default for CuaPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_system_input: false,
            consent: ConsentMode::Ask,
            session_id: "default".to_string(),
            helper_path: None,
            consent_store_path: None,
        }
    }
}

impl CuaPolicy {
    pub fn require_enabled(&self) -> CuaResult<()> {
        if !self.enabled {
            return Err(CuaError::new(
                "CUA_DISABLED",
                "Computer use is disabled; enable it with [cua] enabled = true in config.toml (Plugins → Computer Use)",
            ));
        }
        Ok(())
    }

    /// Check policy for a request before it reaches the helper. This does not
    /// check per-app consent; the host checks that against the selected app.
    pub fn authorize_operation(
        &self,
        method: &str,
        params: &Value,
        is_subagent: bool,
    ) -> CuaResult<DisruptionLevel> {
        self.require_enabled()?;
        let level = method_disruption_level(method, params);
        if level == DisruptionLevel::SystemInput {
            if is_subagent {
                return Err(CuaError::new(
                    "SUBAGENT_SYSTEM_INPUT_FORBIDDEN",
                    "Delegated tasks cannot use system input; use background AX or window-directed actions",
                ));
            }
            if !self.allow_system_input {
                return Err(CuaError::system_input_disabled());
            }
        }
        Ok(level)
    }

    /// Whether system input operations are allowed for a caller.
    pub fn system_input_allowed(&self, is_subagent: bool) -> bool {
        self.enabled && self.allow_system_input && !is_subagent
    }
}
