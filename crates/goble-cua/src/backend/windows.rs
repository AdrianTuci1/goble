//! Windows backend declaration (next phase).
//!
//! The protocol and trait are identical to Linux; this stub reports clear
//! capability/permission status and returns `PLATFORM_PENDING` for native
//! operations until the UIA/helper phase lands (TODO JT3).

use serde_json::{json, Value};

use crate::backend::{BackendConfig, CuaBackend};
use crate::error::{CuaError, CuaResult};
use crate::policy::DisruptionLevel;
use crate::protocol::*;

pub struct WindowsBackend {
    _config: BackendConfig,
}

impl WindowsBackend {
    pub fn new(config: BackendConfig) -> Self {
        Self { _config: config }
    }
}

impl CuaBackend for WindowsBackend {
    fn platform(&self) -> &'static str {
        "windows"
    }

    fn capabilities(&mut self) -> CuaResult<CapabilitiesResult> {
        Ok(CapabilitiesResult {
            platform: "windows".to_string(),
            permissions: Permissions {
                accessibility: false,
                screen_recording: false,
            },
            app_level_accessibility: false,
            system_pointer: false,
            keyboard: Vec::new(),
            session_locked: None,
            methods: vec!["getCapabilities".to_string(), "permissionStatus".to_string()],
            coordinate_space: "screenshot-pixels".to_string(),
            browser: false,
            system_input_allowed: Some(false),
            disruption_levels: Some(DisruptionLevel::all().into_iter().map(|l| l.info()).collect()),
            platform_status: Some(
                "Windows backend pending (TODO JT3): protocol and trait are declared; native UIA/helper is the next phase".to_string(),
            ),
            session_type: Some("windows".to_string()),
            portal_available: None,
            protocol_version: Some(PROTOCOL_VERSION),
        })
    }

    fn list_apps(&mut self) -> CuaResult<Vec<AppInfo>> {
        Err(CuaError::platform_pending("Windows"))
    }
    fn permission_status(&mut self) -> CuaResult<Value> {
        Ok(json!({
            "platform": "windows",
            "sessionLocked": null,
            "captureAvailable": false,
            "elevated": false,
            "pending": true,
            "status": "Windows backend pending (TODO JT3)"
        }))
    }
}
