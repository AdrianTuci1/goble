//! Compile-time per-OS native backend selection and the backend trait.

use serde_json::Value;

use crate::error::{CuaError, CuaResult};
use crate::protocol::*;

#[cfg(target_os = "linux")]
pub mod linux;

// The macOS provider is a pure-Rust adapter over the bundled Swift helper, so
// it is compiled (and unit-testable) on Linux too; only the platform alias is
// selected by `cfg(target_os = "macos")`.
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("goble-cua supports Linux, macOS and Windows backends only");

#[cfg(target_os = "linux")]
pub use linux::LinuxBackend as PlatformBackend;
#[cfg(target_os = "macos")]
pub use macos::MacosBackend as PlatformBackend;
#[cfg(target_os = "windows")]
pub use windows::WindowsBackend as PlatformBackend;

/// Process-level helper configuration.
#[derive(Debug, Clone, Default)]
pub struct BackendConfig {
    /// System/XTEST input is disabled unless the helper was launched with
    /// `--allow-system-input` (which the host only passes after policy approval).
    pub allow_system_input: bool,
    /// Optional session identifier for logs/diagnostics.
    pub session_id: Option<String>,
}

/// The native platform surface. Every OS backend implements the same trait;
/// the JSONL server dispatches over it, so the helper has no per-OS copy.
pub trait CuaBackend: Send {
    fn platform(&self) -> &'static str;
    fn capabilities(&mut self) -> CuaResult<CapabilitiesResult>;

    fn list_apps(&mut self) -> CuaResult<Vec<AppInfo>> {
        Err(CuaError::unsupported(
            "listApps is not implemented on this backend",
        ))
    }
    fn find_apps(&mut self, _query: &str, _max_matches: usize) -> CuaResult<Vec<FoundApp>> {
        Err(CuaError::unsupported(
            "findApps is not implemented on this backend",
        ))
    }
    fn get_app(&mut self, _selector: &str) -> CuaResult<AppResult> {
        Err(CuaError::unsupported(
            "getApp is not implemented on this backend",
        ))
    }
    fn launch_app(&mut self, _app_handle: &str) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "launchApp is not implemented on this backend",
        ))
    }
    fn activate(&mut self, _app_handle: &str) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "activate is not implemented on this backend",
        ))
    }
    fn show(&mut self, _app_handle: &str, _window_id: Option<&str>) -> CuaResult<ShowResult> {
        Err(CuaError::unsupported(
            "show is not implemented on this backend",
        ))
    }
    fn list_windows(&mut self, _app_handle: &str) -> CuaResult<Vec<WindowInfo>> {
        Err(CuaError::unsupported(
            "listWindows is not implemented on this backend",
        ))
    }
    fn get_state(&mut self, _params: &GetStateParams) -> CuaResult<StateResult> {
        Err(CuaError::unsupported(
            "getState is not implemented on this backend",
        ))
    }
    fn list_actions(&mut self, _params: &SnapshotParams) -> CuaResult<Vec<String>> {
        Err(CuaError::unsupported(
            "listActions is not implemented on this backend",
        ))
    }
    fn get_action_schema(
        &mut self,
        _params: &ActionSchemaParams,
    ) -> CuaResult<ElementActionSchema> {
        Err(CuaError::unsupported(
            "getActionSchema is not implemented on this backend",
        ))
    }
    fn perform_action(&mut self, _params: &PerformActionParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "performAction is not implemented on this backend",
        ))
    }
    fn invoke(&mut self, _params: &SnapshotParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "invoke is not implemented on this backend",
        ))
    }
    fn set_value(&mut self, _params: &SetValueParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "setValue is not implemented on this backend",
        ))
    }
    fn select_text(&mut self, _params: &SelectTextParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "selectText is not implemented on this backend",
        ))
    }
    fn toggle_mouse(&mut self, _params: &ToggleMouseParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "toggleMouse is not implemented on this backend",
        ))
    }
    fn mouse_move(&mut self, _params: &MouseMoveParams) -> CuaResult<HoverResult> {
        Err(CuaError::unsupported(
            "mouseMove is not implemented on this backend",
        ))
    }
    fn click(&mut self, _params: &ClickParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "click is not implemented on this backend",
        ))
    }
    fn drag(&mut self, _params: &DragParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "drag is not implemented on this backend",
        ))
    }
    fn scroll(&mut self, _params: &ScrollParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "scroll is not implemented on this backend",
        ))
    }
    fn press_key(&mut self, _params: &PressKeyParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "pressKey is not implemented on this backend",
        ))
    }
    fn send_key_event(&mut self, _params: &SendKeyEventParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "sendKeyEvent is not implemented on this backend",
        ))
    }
    fn type_text(&mut self, _params: &TypeTextParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "typeText is not implemented on this backend",
        ))
    }
    fn paste(&mut self, _params: &PasteParams) -> CuaResult<ActionResult> {
        Err(CuaError::unsupported(
            "paste is not implemented on this backend",
        ))
    }
    fn screenshot(&mut self, _params: &ScreenshotParams) -> CuaResult<NativeScreenshotResult> {
        Err(CuaError::unsupported(
            "screenshot is not implemented on this backend",
        ))
    }
    fn permission_status(&mut self) -> CuaResult<Value> {
        Err(CuaError::unsupported(
            "permissionStatus is not implemented on this backend",
        ))
    }
    fn request_permission(&mut self, _permission: &str) -> CuaResult<Value> {
        Err(CuaError::unsupported(
            "requestPermission is not implemented on this backend",
        ))
    }
    fn open_permission_settings(&mut self, _permission: &str) -> CuaResult<Value> {
        Err(CuaError::unsupported(
            "openPermissionSettings is not implemented on this backend",
        ))
    }
    fn get_held_inputs(&mut self) -> CuaResult<Value> {
        Err(CuaError::unsupported(
            "getHeldInputs is not implemented on this backend",
        ))
    }
    fn release_held_inputs(&mut self) -> CuaResult<Value> {
        Err(CuaError::unsupported(
            "releaseHeldInputs is not implemented on this backend",
        ))
    }
    fn application_icons(&mut self, _paths: &[String]) -> CuaResult<Value> {
        Ok(serde_json::json!({}))
    }
}
