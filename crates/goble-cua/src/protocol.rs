//! Shared JSON protocol and data-transfer objects for every platform backend.
//!
//! Requests are `{"id","method","params"}`; replies are `{"id","result"}` or
//! `{"id","error":{"code","message"}}`. The field names mirror the DSH CUA
//! operation vocabulary so hosts and models see the same shapes on every OS.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CuaError;
use crate::policy::DisruptionLevelInfo;

pub const PROTOCOL_VERSION: u32 = 1;

/// Every public model/host CUA operation, in documentation order.
pub const PUBLIC_METHODS: &[&str] = &[
    "getCapabilities",
    "listApps",
    "findApps",
    "getApp",
    "launchApp",
    "activate",
    "show",
    "listWindows",
    "getState",
    "listActions",
    "getActionSchema",
    "performAction",
    "invoke",
    "setValue",
    "selectText",
    "toggleMouse",
    "mouseMove",
    "click",
    "drag",
    "scroll",
    "pressKey",
    "sendKeyEvent",
    "typeText",
    "paste",
    "screenshot",
];

/// Native-only operations for permissions, held-input cleanup, and icons.
pub const NATIVE_ONLY_METHODS: &[&str] = &[
    "permissionStatus",
    "requestPermission",
    "openPermissionSettings",
    "getHeldInputs",
    "releaseHeldInputs",
    "applicationIcons",
    // DSH-compatible cleanup aliases.
    "releaseHeldKeys",
    "releaseSystemButton",
];

/// Whether `method` is part of the shared public vocabulary.
pub fn is_public_method(method: &str) -> bool {
    PUBLIC_METHODS.contains(&method)
}

/// A single JSONL request envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// A single JSONL response envelope. Exactly one of `result` or `error` is set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<CuaError>,
}

impl Response {
    pub fn ok(id: impl Into<String>, result: Value) -> Self {
        Self {
            id: id.into(),
            result: Some(result),
            error: None,
        }
    }

    pub fn error(id: impl Into<String>, error: CuaError) -> Self {
        Self {
            id: id.into(),
            result: None,
            error: Some(error),
        }
    }
}

/// Host-to-helper cancellation frame.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CancelFrame {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    pub accessibility: bool,
    pub screen_recording: bool,
}

/// Raw `getCapabilities` result, extended with the four disruption levels and
/// platform status details. Unknown extra fields are ignored by consumers that
/// only know the DSH subset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitiesResult {
    pub platform: String,
    pub permissions: Permissions,
    pub app_level_accessibility: bool,
    #[serde(default)]
    pub system_pointer: bool,
    pub keyboard: Vec<String>,
    pub session_locked: Option<bool>,
    pub methods: Vec<String>,
    pub coordinate_space: String,
    pub browser: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_input_allowed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disruption_levels: Option<Vec<DisruptionLevelInfo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portal_available: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default = "default_true")]
    pub is_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundApp {
    pub id: String,
    pub display_name: String,
    pub path: String,
    #[serde(default = "default_true")]
    pub is_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppAuthorization {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<String>,
    pub persistable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppResult {
    pub app_handle: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<i32>,
    pub authorization: AppAuthorization,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application_icon: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub window_id: String,
    pub app_name: String,
    pub title: String,
    pub bounds: Bounds,
    pub is_on_screen: bool,
    pub on_current_space: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_only: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraversalParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_menus: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_elements: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateResult {
    pub app_handle: String,
    pub window_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused_window_id: Option<String>,
    pub snapshot_id: String,
    pub tree: String,
    pub windows: Vec<WindowInfo>,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_unreadable_elements: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub dispatched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground_changed: Option<bool>,
}

impl ActionResult {
    pub fn dispatched() -> Self {
        Self {
            dispatched: true,
            foreground_changed: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HoverResult {
    pub dispatched: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground_changed: Option<bool>,
    pub hover_route: String,
    pub system_pointer_moved: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowResult {
    pub dispatched: bool,
    pub window_id: Option<String>,
    pub foreground_changed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeScreenshotResult {
    pub mime_type: String,
    pub data: String,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub window_id: String,
    pub bounds: Bounds,
    pub coordinate_space: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionDescriptor {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argument_schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementActionSchema {
    pub snapshot_id: Option<String>,
    pub element_id: Option<String>,
    pub actions: Vec<ActionDescriptor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interfaces: Option<Vec<String>>,
    pub disruption_levels: Vec<DisruptionLevelInfo>,
}

/// Parameter shapes. Optional fields default to `None`; missing required
/// fields are rejected during deserialization with `INVALID_REQUEST`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmptyParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindAppsParams {
    pub query: String,
    #[serde(default)]
    pub max_app_matches: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectorParams {
    pub selector: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppParams {
    pub app_handle: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetStateParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(flatten, default)]
    pub traversal: TraversalParams,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub snapshot_id: String,
    pub element_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionSchemaParams {
    #[serde(default)]
    pub app_handle: Option<String>,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(default)]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub element_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformActionParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub snapshot_id: String,
    pub element_id: String,
    pub action: String,
    #[serde(default)]
    pub argument: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetValueParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub snapshot_id: String,
    pub element_id: String,
    pub value: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectTextParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub snapshot_id: String,
    pub element_id: String,
    pub text: String,
    #[serde(default)]
    pub prefix: Option<String>,
    #[serde(default)]
    pub suffix: Option<String>,
    #[serde(default)]
    pub selection_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleMouseParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(default = "default_button")]
    pub mouse_button: String,
    pub direction: String,
    #[serde(default)]
    pub use_system_pointer: Option<bool>,
}

fn default_button() -> String {
    "left".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseMoveParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(default)]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub element_id: Option<String>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub relative: Option<bool>,
    #[serde(default)]
    pub use_system_pointer: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClickParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(default)]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub element_id: Option<String>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub relative: Option<bool>,
    #[serde(default = "default_button")]
    pub mouse_button: String,
    #[serde(default)]
    pub click_count: Option<u32>,
    #[serde(default)]
    pub modifiers: Vec<String>,
    #[serde(default)]
    pub hold_ms: Option<u64>,
    #[serde(default)]
    pub use_system_pointer: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(default)]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub from_x: Option<f64>,
    #[serde(default)]
    pub from_y: Option<f64>,
    #[serde(default)]
    pub to_x: Option<f64>,
    #[serde(default)]
    pub to_y: Option<f64>,
    #[serde(default)]
    pub relative: Option<bool>,
    #[serde(default = "default_button")]
    pub mouse_button: String,
    #[serde(default)]
    pub modifiers: Vec<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub use_system_pointer: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(default)]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub relative: Option<bool>,
    #[serde(default)]
    pub delta_lines_x: i32,
    #[serde(default)]
    pub delta_lines_y: i32,
    #[serde(default)]
    pub use_system_pointer: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeTextParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub use_system_input: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub text: String,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub use_system_input: Option<bool>,
    #[serde(default)]
    pub max_clipboard_bytes: Option<usize>,
    #[serde(default)]
    pub paste_read_timeout_ms: Option<u64>,
    #[serde(default)]
    pub max_elements: Option<usize>,
    #[serde(default)]
    pub max_depth: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PressKeyParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub key: String,
    #[serde(default)]
    pub modifiers: Vec<String>,
    #[serde(default)]
    pub use_system_input: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendKeyEventParams {
    pub app_handle: String,
    #[serde(default)]
    pub window_id: Option<String>,
    pub key: String,
    pub direction: String,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub use_system_input: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotParams {
    pub app_handle: String,
    pub window_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionParams {
    #[serde(default)]
    pub permission: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IconsParams {
    pub paths: Vec<String>,
}

/// Helper output for `applicationIcons`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IconsResult {
    #[serde(flatten)]
    pub icons: std::collections::BTreeMap<String, String>,
}
