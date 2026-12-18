//! macOS backend declaration (next phase).
//!
//! The protocol and trait are identical to Linux; this stub reports clear
//! capability/permission status and returns `PLATFORM_PENDING` for native
//! operations until the signed `.app` helper phase lands (TODO JT2).

use serde_json::{json, Value};

use crate::backend::{BackendConfig, CuaBackend};
use crate::error::{CuaError, CuaResult};
use crate::policy::DisruptionLevel;
use crate::protocol::*;

pub struct MacosBackend {
    _config: BackendConfig,
}

impl MacosBackend {
    pub fn new(config: BackendConfig) -> Self {
        Self { _config: config }
    }
}

impl CuaBackend for MacosBackend {
    fn platform(&self) -> &'static str {
        "macos"
    }

    fn capabilities(&mut self) -> CuaResult<CapabilitiesResult> {
        Ok(CapabilitiesResult {
            platform: "darwin".to_string(),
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
                "macOS backend pending (TODO JT2): protocol and trait are declared; native AX/CG/helper app is the next phase".to_string(),
            ),
            session_type: Some("macos".to_string()),
            portal_available: None,
            protocol_version: Some(PROTOCOL_VERSION),
        })
    }

    fn list_apps(&mut self) -> CuaResult<Vec<AppInfo>> {
        Err(CuaError::platform_pending("macOS"))
    }
    fn permission_status(&mut self) -> CuaResult<Value> {
        Ok(json!({
            "platform": "darwin",
            "accessibility": false,
            "screenRecording": false,
            "sessionLocked": null,
            "pending": true,
            "status": "macOS backend pending (TODO JT2)"
        }))
    }
}
