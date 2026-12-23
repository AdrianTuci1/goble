//! macOS backend: a Rust provider over the bundled MIT-licensed Swift helper.
//!
//! The native Accessibility, CoreGraphics, ScreenCaptureKit, AppKit permission
//! prompt and window-directed input machinery lives in the signed
//! `goble-cua-helper.app` bundle (reused from DSH with attribution; see
//! `crates/goble-cua/native/macos/ATTRIBUTION.md`). This module launches the
//! helper through its stdio proxy and adapts the shared Goble protocol/DSH
//! semantics: Goble screenshots expose screenshot-pixel coordinates (mapped to
//! macOS window points), snapshots/held inputs/permission payloads are
//! normalized, and all Goble disruption-level gates are enforced.

pub mod helper;

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use fs2::FileExt;
use serde_json::{json, Value};

use self::helper::{resolve_helper_path, SwiftHelper};
use crate::backend::{BackendConfig, CuaBackend};
use crate::error::{CuaError, CuaResult};
use crate::policy::{DisruptionLevel, DisruptionLevelInfo};
use crate::protocol::*;

const DEFAULT_MAX_ELEMENTS: usize = 2000;
const DEFAULT_MAX_DEPTH: usize = 25;
const DEFAULT_DRAG_DURATION_MS: u64 = 400;
const DEFAULT_DRAG_STEPS: u32 = 20;
const DEFAULT_PASTE_MAX_BYTES: usize = 32 * 1024 * 1024;
const DEFAULT_PASTE_READ_TIMEOUT_MS: u64 = 1000;
const DEFAULT_PASTE_MAX_ELEMENTS: usize = 5000;
const DEFAULT_PASTE_MAX_DEPTH: usize = 50;
const DEFAULT_RUN_ID: &str = "goble";

#[derive(Debug, Clone)]
struct WindowObservation {
    bounds: Bounds,
    has_ax: bool,
    has_screenshot: bool,
    pixel_size: Option<(u32, u32)>,
}

#[derive(Debug, Clone)]
struct SnapshotInfo {
    id: String,
    window_id: Option<String>,
}

#[derive(Debug, Clone)]
struct HeldKey {
    key: String,
    app_handle: String,
    run_id: String,
}

#[derive(Debug, Clone)]
struct HeldButton {
    mouse_button: String,
    app_handle: String,
    window_id: String,
    system: bool,
}

struct DesktopLock {
    file: File,
}

impl Drop for DesktopLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

pub struct MacosBackend {
    config: BackendConfig,
    helper: Option<SwiftHelper>,
    helper_path_override: Option<PathBuf>,
    helper_timeout: Duration,
    observations: HashMap<String, WindowObservation>,
    snapshots: HashMap<String, SnapshotInfo>,
    running_handles: HashMap<String, bool>,
    held_keys: Vec<HeldKey>,
    held_buttons: Vec<HeldButton>,
}

impl MacosBackend {
    pub fn new(config: BackendConfig) -> Self {
        Self::build(config, None)
    }

    /// Construct with an explicit native helper executable/app path (used by
    /// verification/tests and embedders; `GOBLE_CUA_MACOS_HELPER` is the runtime
    /// override).
    pub fn with_helper_path(config: BackendConfig, helper_path: impl Into<PathBuf>) -> Self {
        Self::build(config, Some(helper_path.into()))
    }

    fn build(config: BackendConfig, helper_path_override: Option<PathBuf>) -> Self {
        let timeout_ms = std::env::var("GOBLE_CUA_MACOS_TIMEOUT_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(45_000)
            .clamp(1_000, 300_000);
        Self {
            config,
            helper: None,
            helper_path_override,
            helper_timeout: Duration::from_millis(timeout_ms),
            observations: HashMap::new(),
            snapshots: HashMap::new(),
            running_handles: HashMap::new(),
            held_keys: Vec::new(),
            held_buttons: Vec::new(),
        }
    }

    fn reset_helper(&mut self) {
        if let Some(mut helper) = self.helper.take() {
            helper.shutdown();
        }
        self.observations.clear();
        self.snapshots.clear();
        self.running_handles.clear();
        self.held_keys.clear();
        self.held_buttons.clear();
    }

    fn ensure_helper(&mut self) -> CuaResult<&mut SwiftHelper> {
        let dead = match self.helper.as_mut() {
            Some(helper) => !helper.is_alive(),
            None => false,
        };
        if dead {
            self.reset_helper();
        }
        if self.helper.is_none() {
            let path = resolve_helper_path(self.helper_path_override.as_deref())?;
            let helper = SwiftHelper::spawn(&path, self.helper_timeout)?;
            self.helper = Some(helper);
        }
        Ok(self
            .helper
            .as_mut()
            .expect("macOS native helper was just spawned"))
    }

    fn call_swift(&mut self, method: &str, params: Value) -> CuaResult<Value> {
        let outcome = {
            let helper = self.ensure_helper()?;
            helper.request(method, params)
        };
        match outcome {
            Ok(value) => Ok(value),
            Err(error) => {
                if matches!(
                    error.code.as_str(),
                    "NATIVE_EOF"
                        | "NATIVE_CLOSED"
                        | "NATIVE_IO"
                        | "NATIVE_TIMEOUT"
                        | "NATIVE_PROTOCOL"
                        | "NATIVE_STARTUP"
                ) {
                    // Drop the dead proxy; state owned by the old daemon connection
                    // is gone. The next request relaunches lazily without replaying
                    // uncertain input.
                    self.reset_helper();
                }
                Err(error)
            }
        }
    }

    fn require_system_input(&self) -> CuaResult<()> {
        if !self.config.allow_system_input {
            return Err(CuaError::system_input_disabled());
        }
        Ok(())
    }

    fn desktop_lock(&self) -> CuaResult<DesktopLock> {
        let path = std::env::temp_dir().join("goble-cua-desktop-macos.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| {
                CuaError::new("DESKTOP_LOCK", format!("Cannot open desktop lock: {error}"))
            })?;
        let started = Instant::now();
        loop {
            match file.try_lock_exclusive() {
                Ok(()) => return Ok(DesktopLock { file }),
                Err(_) if started.elapsed() < Duration::from_secs(5) => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => {
                    return Err(CuaError::new(
                        "DESKTOP_BUSY",
                        "Another computer-use operation holds the shared macOS desktop lock; observe and retry",
                    ))
                }
            }
        }
    }

    fn obs_key(app_handle: &str, window_id: &str) -> String {
        format!("{app_handle}\u{1f}{window_id}")
    }

    fn update_window_bounds(&mut self, app_handle: &str, window_id: &str, bounds: &Bounds) {
        let key = Self::obs_key(app_handle, window_id);
        let entry = self
            .observations
            .entry(key)
            .or_insert_with(|| WindowObservation {
                bounds: bounds.clone(),
                has_ax: false,
                has_screenshot: false,
                pixel_size: None,
            });
        if entry.bounds.width != bounds.width || entry.bounds.height != bounds.height {
            entry.has_ax = false;
            entry.has_screenshot = false;
            entry.pixel_size = None;
        }
        entry.bounds = bounds.clone();
    }

    fn mark_ax_observation(&mut self, app_handle: &str, window_id: &str, bounds: &Bounds) {
        self.update_window_bounds(app_handle, window_id, bounds);
        if let Some(observation) = self
            .observations
            .get_mut(&Self::obs_key(app_handle, window_id))
        {
            observation.has_ax = true;
        }
    }

    fn mark_screenshot_observation(
        &mut self,
        app_handle: &str,
        window_id: &str,
        bounds: &Bounds,
        pixel_width: u32,
        pixel_height: u32,
    ) {
        self.update_window_bounds(app_handle, window_id, bounds);
        if let Some(observation) = self
            .observations
            .get_mut(&Self::obs_key(app_handle, window_id))
        {
            observation.has_screenshot = true;
            observation.pixel_size = Some((pixel_width, pixel_height));
        }
    }

    fn check_snapshot(
        &self,
        app_handle: &str,
        snapshot_id: &str,
        window_id: Option<&str>,
    ) -> CuaResult<()> {
        let snapshot = self.snapshots.get(app_handle).ok_or_else(|| {
            CuaError::stale_snapshot(
                "No current accessibility snapshot for this application; call getState first",
            )
        })?;
        if snapshot.id != snapshot_id {
            return Err(CuaError::stale_snapshot(
                "Snapshot id is stale or unknown; use element ids from the latest successful getState read",
            ));
        }
        if let (Some(requested), Some(scope)) = (window_id, snapshot.window_id.as_deref()) {
            if requested != scope {
                return Err(CuaError::stale_snapshot(
                    "Snapshot belongs to a different window; read getState for the selected window",
                ));
            }
        }
        Ok(())
    }

    fn element_params(
        &self,
        app_handle: &str,
        window_id: Option<&str>,
        snapshot_id: Option<&str>,
        element_id: &str,
    ) -> CuaResult<Value> {
        let snapshot_id = snapshot_id
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                CuaError::stale_snapshot(
                    "Element target requires snapshotId from the latest getState read",
                )
            })?;
        let window_id = window_id.filter(|value| !value.trim().is_empty());
        self.check_snapshot(app_handle, snapshot_id, window_id)?;
        let mut params = json!({
            "appHandle": app_handle,
            "snapshotId": snapshot_id,
            "elementId": element_id,
        });
        if let Some(window_id) = window_id {
            params["windowId"] = json!(window_id);
        }
        Ok(params)
    }

    fn resolve_window_point(
        &self,
        app_handle: &str,
        window_id: Option<&str>,
        snapshot_id: Option<&str>,
        x: f64,
        y: f64,
        relative: Option<bool>,
    ) -> CuaResult<(String, f64, f64)> {
        let window_id = window_id
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                CuaError::new(
                    "WINDOW_REQUIRED",
                    "Pointer operations require an explicit windowId from listWindows",
                )
            })?
            .to_string();
        if let Some(snapshot_id) = snapshot_id.filter(|value| !value.trim().is_empty()) {
            self.check_snapshot(app_handle, snapshot_id, Some(&window_id))?;
        }
        let observation = self
            .observations
            .get(&Self::obs_key(app_handle, &window_id));
        if relative == Some(true) {
            let observation = observation.ok_or_else(|| {
                CuaError::new(
                    "OBSERVATION_REQUIRED",
                    "Relative coordinates require a successful AX observation covering the window or a screenshot",
                )
            })?;
            if !observation.has_ax && !observation.has_screenshot {
                return Err(CuaError::new(
                    "OBSERVATION_REQUIRED",
                    "Relative coordinates require a successful AX observation covering the window or a screenshot",
                ));
            }
            if !(0.0..=999.0).contains(&x) || !(0.0..=999.0).contains(&y) {
                return Err(CuaError::new(
                    "INVALID_PARAMS",
                    "Relative coordinates must be integers from 0 to 999",
                ));
            }
            let bounds = &observation.bounds;
            if bounds.width <= 0.0 || bounds.height <= 0.0 {
                return Err(CuaError::window_changed(
                    "Window has no usable bounds; read fresh state",
                ));
            }
            let point_x = (x / 1000.0 * bounds.width).clamp(0.0, (bounds.width - 1.0).max(0.0));
            let point_y = (y / 1000.0 * bounds.height).clamp(0.0, (bounds.height - 1.0).max(0.0));
            return Ok((window_id, point_x, point_y));
        }
        let observation = observation.ok_or_else(|| {
            CuaError::new(
                "SCREENSHOT_REQUIRED",
                "Absolute pixel coordinates require a screenshot of this window first",
            )
        })?;
        if !observation.has_screenshot {
            return Err(CuaError::new(
                "SCREENSHOT_REQUIRED",
                "Absolute pixel coordinates require a screenshot of this window first",
            ));
        }
        let (pixel_width, pixel_height) = observation.pixel_size.ok_or_else(|| {
            CuaError::new(
                "SCREENSHOT_REQUIRED",
                "Absolute pixel coordinates require a screenshot of this window first",
            )
        })?;
        if x >= f64::from(pixel_width) || y >= f64::from(pixel_height) {
            return Err(CuaError::new(
                "INVALID_PARAMS",
                format!(
                    "Point ({x}, {y}) lies outside the {pixel_width}x{pixel_height} window screenshot"
                ),
            ));
        }
        let bounds = &observation.bounds;
        if bounds.width <= 0.0 || bounds.height <= 0.0 || pixel_width == 0 || pixel_height == 0 {
            return Err(CuaError::window_changed(
                "Window has no usable bounds; read fresh state",
            ));
        }
        let mut point_x = x * bounds.width / f64::from(pixel_width);
        let mut point_y = y * bounds.height / f64::from(pixel_height);
        if point_x >= bounds.width {
            point_x = (bounds.width - 0.001).max(0.0);
        }
        if point_y >= bounds.height {
            point_y = (bounds.height - 0.001).max(0.0);
        }
        Ok((window_id, point_x, point_y))
    }

    fn insert_optional(window_params: &mut Value, key: &str, value: Option<Value>) {
        if let Some(value) = value {
            if !value.is_null() {
                window_params[key] = value;
            }
        }
    }

    fn parse_action_result(value: &Value) -> CuaResult<ActionResult> {
        if !value.is_object() {
            return Err(CuaError::new(
                "NATIVE_PROTOCOL",
                "macOS helper returned a non-object action result",
            ));
        }
        Ok(ActionResult {
            dispatched: value
                .get("dispatched")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            foreground_changed: value.get("foregroundChanged").and_then(Value::as_bool),
        })
    }

    fn normalize_permission_status(&self, value: Value) -> Value {
        let mut object = value.as_object().cloned().unwrap_or_default();
        object.insert("platform".to_string(), json!("macos"));
        object.insert(
            "systemPointer".to_string(),
            json!(self.config.allow_system_input),
        );
        object.insert(
            "systemInputAllowed".to_string(),
            json!(self.config.allow_system_input),
        );
        object.insert("helperAvailable".to_string(), json!(true));
        object.entry("status".to_string()).or_insert_with(|| {
            json!("macOS native helper reachable; Accessibility and Screen Recording are observed by the helper app")
        });
        Value::Object(object)
    }

    fn offline_permission_status(&self, reason: &CuaError) -> Value {
        json!({
            "platform": "macos",
            "accessibility": false,
            "screenRecording": false,
            "sessionLocked": null,
            "systemPointer": false,
            "systemInputAllowed": false,
            "helperAvailable": false,
            "status": format!("macOS native helper unavailable: {}: {}", reason.code, reason.message),
        })
    }

    fn offline_capabilities(&self, reason: String) -> CapabilitiesResult {
        CapabilitiesResult {
            platform: "macos".to_string(),
            permissions: Permissions {
                accessibility: false,
                screen_recording: false,
            },
            app_level_accessibility: false,
            system_pointer: false,
            keyboard: Vec::new(),
            session_locked: None,
            methods: vec![
                "getCapabilities".to_string(),
                "permissionStatus".to_string(),
                "requestPermission".to_string(),
                "openPermissionSettings".to_string(),
                "getHeldInputs".to_string(),
                "releaseHeldInputs".to_string(),
            ],
            coordinate_space: "screenshot-pixels".to_string(),
            browser: false,
            system_input_allowed: Some(false),
            disruption_levels: Some(
                DisruptionLevel::all()
                    .into_iter()
                    .map(|level| level.info())
                    .collect(),
            ),
            platform_status: Some(format!("macOS native helper unavailable: {reason}")),
            session_type: Some("macos".to_string()),
            portal_available: None,
            protocol_version: Some(PROTOCOL_VERSION),
        }
    }

    fn supported_methods(&self) -> Vec<String> {
        let mut methods: Vec<String> = PUBLIC_METHODS
            .iter()
            .chain(NATIVE_ONLY_METHODS.iter())
            .map(|method| (*method).to_string())
            .collect();
        methods.sort();
        methods.dedup();
        methods
    }

    fn validate_permission(permission: &str) -> CuaResult<&'static str> {
        match permission {
            "accessibility" => Ok("Accessibility"),
            "screenRecording" => Ok("Screen Recording"),
            other => Err(CuaError::new(
                "INVALID_PARAMS",
                format!("permission must be accessibility or screenRecording, got {other}"),
            )),
        }
    }

    fn permission_params(permission: &str, permission_label: &str) -> Value {
        json!({
            "permission": permission,
            "instruction": format!("Drag {{application}} to the list above to allow {permission_label}"),
            "backLabel": "Back",
            "finderLabel": "Show in Finder",
            "unavailableMessage": "Application unavailable. Enable Computer Use again and retry.",
            "settingsMessage": format!("Open System Settings > Privacy & Security > {permission_label} manually."),
            "pollIntervalMs": 1000,
        })
    }
}

impl Drop for MacosBackend {
    fn drop(&mut self) {
        if !self.held_keys.is_empty() || !self.held_buttons.is_empty() {
            let _ = self.release_held_inputs();
        }
        if let Some(mut helper) = self.helper.take() {
            helper.shutdown();
        }
    }
}

impl CuaBackend for MacosBackend {
    fn platform(&self) -> &'static str {
        "macos"
    }

    fn capabilities(&mut self) -> CuaResult<CapabilitiesResult> {
        let swift = match self.call_swift("getCapabilities", json!({})) {
            Ok(value) => value,
            Err(error) => {
                return Ok(self.offline_capabilities(format!("{}: {}", error.code, error.message)))
            }
        };
        let permissions = Permissions {
            accessibility: swift
                .pointer("/permissions/accessibility")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            screen_recording: swift
                .pointer("/permissions/screenRecording")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        let session_locked = swift.get("sessionLocked").and_then(Value::as_bool);
        let system_pointer = self.config.allow_system_input;
        let status = format!(
            "macOS native helper (goble-cua-helper.app) reachable; Accessibility {} / Screen Recording {}; keyboard input is app-focused, window-directed input moves no cursor, and system pointer/keyboard input is {} (useSystemPointer/useSystemInput opt-in)",
            if permissions.accessibility { "granted" } else { "not granted" },
            if permissions.screen_recording { "granted" } else { "not granted" },
            if self.config.allow_system_input { "enabled" } else { "disabled unless [cua] allow_system_input and --allow-system-input are enabled" },
        );
        Ok(CapabilitiesResult {
            platform: "macos".to_string(),
            permissions,
            app_level_accessibility: true,
            system_pointer,
            keyboard: vec!["app".to_string()],
            session_locked,
            methods: self.supported_methods(),
            coordinate_space: "screenshot-pixels".to_string(),
            browser: false,
            system_input_allowed: Some(system_pointer),
            disruption_levels: Some(
                DisruptionLevel::all()
                    .into_iter()
                    .map(|level| level.info())
                    .collect(),
            ),
            platform_status: Some(status),
            session_type: Some("macos".to_string()),
            portal_available: None,
            protocol_version: Some(PROTOCOL_VERSION),
        })
    }

    fn list_apps(&mut self) -> CuaResult<Vec<AppInfo>> {
        let value = self.call_swift("listApps", json!({}))?;
        let items = value.as_array().cloned().ok_or_else(|| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                "macOS helper listApps did not return an array",
            )
        })?;
        let mut apps = Vec::with_capacity(items.len());
        for item in items {
            let pid = item
                .get("pid")
                .and_then(Value::as_i64)
                .map(|pid| pid as i32);
            let bundle_id = item
                .get("bundleId")
                .and_then(Value::as_str)
                .map(str::to_string);
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| bundle_id.clone())
                .unwrap_or_default();
            let id = pid
                .map(|pid| pid.to_string())
                .or_else(|| bundle_id.clone())
                .filter(|id| !id.is_empty());
            apps.push(AppInfo {
                id,
                name,
                bundle_id,
                is_running: item
                    .get("isRunning")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                pid,
            });
        }
        Ok(apps)
    }

    fn find_apps(&mut self, query: &str, max_matches: usize) -> CuaResult<Vec<FoundApp>> {
        let value = self.call_swift(
            "findApps",
            json!({
                "query": query,
                "maxAppMatches": max_matches.clamp(1, 1000),
            }),
        )?;
        serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper findApps result: {error}"),
            )
        })
    }

    fn get_app(&mut self, selector: &str) -> CuaResult<AppResult> {
        let value = self.call_swift("getApp", json!({ "selector": selector }))?;
        let result: AppResult = serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper getApp result: {error}"),
            )
        })?;
        self.running_handles
            .insert(result.app_handle.clone(), result.running);
        Ok(result)
    }

    fn launch_app(&mut self, app_handle: &str) -> CuaResult<ActionResult> {
        if self.running_handles.get(app_handle).copied() == Some(true) {
            return Ok(ActionResult {
                dispatched: true,
                foreground_changed: None,
            });
        }
        let value = self.call_swift("launchApp", json!({ "appHandle": app_handle }))?;
        let result = Self::parse_action_result(&value)?;
        self.running_handles.insert(app_handle.to_string(), true);
        Ok(ActionResult {
            dispatched: true,
            foreground_changed: result.foreground_changed,
        })
    }

    fn activate(&mut self, app_handle: &str) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let value = self.call_swift("activate", json!({ "appHandle": app_handle }))?;
        Self::parse_action_result(&value)
    }

    fn show(&mut self, app_handle: &str, window_id: Option<&str>) -> CuaResult<ShowResult> {
        let _lock = self.desktop_lock()?;
        let mut params = json!({ "appHandle": app_handle });
        Self::insert_optional(
            &mut params,
            "windowId",
            window_id
                .filter(|value| !value.trim().is_empty())
                .map(|value| json!(value)),
        );
        let value = self.call_swift("show", params)?;
        serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper show result: {error}"),
            )
        })
    }

    fn list_windows(&mut self, app_handle: &str) -> CuaResult<Vec<WindowInfo>> {
        let value = self.call_swift("listWindows", json!({ "appHandle": app_handle }))?;
        let windows: Vec<WindowInfo> = serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper listWindows result: {error}"),
            )
        })?;
        for window in &windows {
            self.update_window_bounds(app_handle, &window.window_id, &window.bounds);
        }
        Ok(windows)
    }

    fn get_state(&mut self, params: &GetStateParams) -> CuaResult<StateResult> {
        let max_elements = params
            .traversal
            .max_elements
            .unwrap_or(DEFAULT_MAX_ELEMENTS)
            .clamp(1, 100_000);
        let max_depth = params
            .traversal
            .max_depth
            .unwrap_or(DEFAULT_MAX_DEPTH)
            .clamp(1, 512);
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "maxElements": max_elements,
            "maxDepth": max_depth,
        });
        Self::insert_optional(
            &mut swift_params,
            "windowId",
            params
                .window_id
                .clone()
                .filter(|value| !value.trim().is_empty())
                .map(Value::String),
        );
        Self::insert_optional(
            &mut swift_params,
            "includeMenus",
            params.traversal.include_menus.map(Value::Bool),
        );
        Self::insert_optional(
            &mut swift_params,
            "details",
            params.traversal.details.map(Value::Bool),
        );
        // Any new read replaces the previous Goble snapshot for this app; the
        // Swift helper also invalidates its own scope before projecting.
        self.snapshots.remove(&params.app_handle);
        let value = self.call_swift("getState", swift_params)?;
        let state: StateResult = serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper getState result: {error}"),
            )
        })?;
        self.snapshots.insert(
            params.app_handle.clone(),
            SnapshotInfo {
                id: state.snapshot_id.clone(),
                window_id: state.window_id.clone(),
            },
        );
        for window in &state.windows {
            self.update_window_bounds(&params.app_handle, &window.window_id, &window.bounds);
            if params.window_id.is_none()
                || params.window_id.as_deref() == Some(window.window_id.as_str())
            {
                self.mark_ax_observation(&params.app_handle, &window.window_id, &window.bounds);
            }
        }
        Ok(state)
    }

    fn list_actions(&mut self, params: &SnapshotParams) -> CuaResult<Vec<String>> {
        let window_id = params
            .window_id
            .as_deref()
            .filter(|value| !value.trim().is_empty());
        self.check_snapshot(&params.app_handle, &params.snapshot_id, window_id)?;
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "snapshotId": params.snapshot_id,
            "elementId": params.element_id,
        });
        Self::insert_optional(
            &mut swift_params,
            "windowId",
            window_id.map(|value| json!(value)),
        );
        let value = self.call_swift("listActions", swift_params)?;
        serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper listActions result: {error}"),
            )
        })
    }

    fn get_action_schema(&mut self, params: &ActionSchemaParams) -> CuaResult<ElementActionSchema> {
        let app_handle = params.app_handle.as_deref().ok_or_else(|| {
            CuaError::invalid_request("getActionSchema requires appHandle for an element")
        })?;
        let snapshot_id = params.snapshot_id.as_deref().ok_or_else(|| {
            CuaError::invalid_request("getActionSchema requires snapshotId for an element")
        })?;
        let element_id = params.element_id.as_deref().ok_or_else(|| {
            CuaError::invalid_request("getActionSchema requires elementId for an element")
        })?;
        let actions = self.list_actions(&SnapshotParams {
            app_handle: app_handle.to_string(),
            window_id: params.window_id.clone(),
            snapshot_id: snapshot_id.to_string(),
            element_id: element_id.to_string(),
        })?;
        let default_action = preferred_macos_action(&actions);
        let descriptors = actions
            .into_iter()
            .map(|name| ActionDescriptor {
                description: Some(format!("macOS Accessibility action {name}")),
                name,
                argument_schema: None,
            })
            .collect();
        Ok(ElementActionSchema {
            snapshot_id: Some(snapshot_id.to_string()),
            element_id: Some(element_id.to_string()),
            actions: descriptors,
            default_action,
            role: None,
            interfaces: None,
            disruption_levels: DisruptionLevel::all()
                .into_iter()
                .map(|level| level.info())
                .collect(),
        })
    }

    fn perform_action(&mut self, params: &PerformActionParams) -> CuaResult<ActionResult> {
        let mut swift_params = self.element_params(
            &params.app_handle,
            params.window_id.as_deref(),
            Some(&params.snapshot_id),
            &params.element_id,
        )?;
        swift_params["action"] = json!(params.action);
        Self::insert_optional(&mut swift_params, "argument", params.argument.clone());
        let value = self.call_swift("performAction", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn invoke(&mut self, params: &SnapshotParams) -> CuaResult<ActionResult> {
        let swift_params = self.element_params(
            &params.app_handle,
            params.window_id.as_deref(),
            Some(&params.snapshot_id),
            &params.element_id,
        )?;
        let value = self.call_swift("invoke", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn set_value(&mut self, params: &SetValueParams) -> CuaResult<ActionResult> {
        let mut swift_params = self.element_params(
            &params.app_handle,
            params.window_id.as_deref(),
            Some(&params.snapshot_id),
            &params.element_id,
        )?;
        swift_params["value"] = params.value.clone();
        let value = self.call_swift("setValue", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn select_text(&mut self, params: &SelectTextParams) -> CuaResult<ActionResult> {
        let mut swift_params = self.element_params(
            &params.app_handle,
            params.window_id.as_deref(),
            Some(&params.snapshot_id),
            &params.element_id,
        )?;
        swift_params["text"] = json!(params.text);
        Self::insert_optional(
            &mut swift_params,
            "prefix",
            params.prefix.clone().map(Value::String),
        );
        Self::insert_optional(
            &mut swift_params,
            "suffix",
            params.suffix.clone().map(Value::String),
        );
        Self::insert_optional(
            &mut swift_params,
            "selectionType",
            params.selection_type.clone().map(Value::String),
        );
        let value = self.call_swift("selectText", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn toggle_mouse(&mut self, params: &ToggleMouseParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let window_id = params
            .window_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                CuaError::new(
                    "WINDOW_REQUIRED",
                    "toggleMouse requires an explicit windowId from listWindows",
                )
            })?
            .to_string();
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "windowId": window_id,
            "mouseButton": params.mouse_button,
            "direction": params.direction,
        });
        if params.use_system_pointer.is_some() {
            swift_params["useSystemPointer"] = json!(system);
        }
        let value = self.call_swift("toggleMouse", swift_params)?;
        let result = Self::parse_action_result(&value)?;
        if params.direction == "down" {
            if !self.held_buttons.iter().any(|button| {
                button.app_handle == params.app_handle
                    && button.window_id == window_id
                    && button.mouse_button == params.mouse_button
            }) {
                self.held_buttons.push(HeldButton {
                    mouse_button: params.mouse_button.clone(),
                    app_handle: params.app_handle.clone(),
                    window_id,
                    system,
                });
            }
        } else {
            if let Some(index) = self.held_buttons.iter().position(|button| {
                button.app_handle == params.app_handle
                    && button.window_id == window_id
                    && button.mouse_button == params.mouse_button
            }) {
                self.held_buttons.remove(index);
            }
        }
        Ok(result)
    }

    fn mouse_move(&mut self, params: &MouseMoveParams) -> CuaResult<HoverResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let swift_params = if let Some(element_id) = params.element_id.as_deref() {
            let mut value = self.element_params(
                &params.app_handle,
                params.window_id.as_deref(),
                params.snapshot_id.as_deref(),
                element_id,
            )?;
            if params.use_system_pointer.is_some() {
                value["useSystemPointer"] = json!(system);
            }
            value
        } else {
            let (Some(x), Some(y)) = (params.x, params.y) else {
                return Err(CuaError::invalid_request("Missing coordinate target"));
            };
            let (window_id, point_x, point_y) = self.resolve_window_point(
                &params.app_handle,
                params.window_id.as_deref(),
                params.snapshot_id.as_deref(),
                x,
                y,
                params.relative,
            )?;
            let mut value = json!({
                "appHandle": params.app_handle,
                "windowId": window_id,
                "x": point_x,
                "y": point_y,
            });
            Self::insert_optional(
                &mut value,
                "snapshotId",
                params
                    .snapshot_id
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .map(Value::String),
            );
            if params.use_system_pointer.is_some() {
                value["useSystemPointer"] = json!(system);
            }
            value
        };
        let value = self.call_swift("mouseMove", swift_params)?;
        serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper mouseMove result: {error}"),
            )
        })
    }

    fn click(&mut self, params: &ClickParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let mut swift_params = if let Some(element_id) = params.element_id.as_deref() {
            self.element_params(
                &params.app_handle,
                params.window_id.as_deref(),
                params.snapshot_id.as_deref(),
                element_id,
            )?
        } else {
            let (Some(x), Some(y)) = (params.x, params.y) else {
                return Err(CuaError::invalid_request("Missing coordinate target"));
            };
            let (window_id, point_x, point_y) = self.resolve_window_point(
                &params.app_handle,
                params.window_id.as_deref(),
                params.snapshot_id.as_deref(),
                x,
                y,
                params.relative,
            )?;
            let mut value = json!({
                "appHandle": params.app_handle,
                "windowId": window_id,
                "x": point_x,
                "y": point_y,
            });
            Self::insert_optional(
                &mut value,
                "snapshotId",
                params
                    .snapshot_id
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .map(Value::String),
            );
            value
        };
        swift_params["mouseButton"] = json!(params.mouse_button);
        Self::insert_optional(
            &mut swift_params,
            "clickCount",
            params.click_count.map(|v| json!(v)),
        );
        Self::insert_optional(
            &mut swift_params,
            "holdMs",
            params.hold_ms.map(|v| json!(v)),
        );
        if !params.modifiers.is_empty() {
            swift_params["modifiers"] = json!(params.modifiers);
        }
        if params.use_system_pointer.is_some() {
            swift_params["useSystemPointer"] = json!(system);
        }
        let value = self.call_swift("click", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn drag(&mut self, params: &DragParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let (Some(from_x), Some(from_y), Some(to_x), Some(to_y)) =
            (params.from_x, params.from_y, params.to_x, params.to_y)
        else {
            return Err(CuaError::invalid_request(
                "drag requires fromX, fromY, toX and toY",
            ));
        };
        let window_id = params
            .window_id
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                CuaError::new(
                    "WINDOW_REQUIRED",
                    "Pointer operations require an explicit windowId from listWindows",
                )
            })?
            .to_string();
        if let Some(snapshot_id) = params
            .snapshot_id
            .as_deref()
            .filter(|v| !v.trim().is_empty())
        {
            self.check_snapshot(&params.app_handle, snapshot_id, Some(&window_id))?;
        }
        let (_, from_x, from_y) = self.resolve_window_point(
            &params.app_handle,
            Some(&window_id),
            params.snapshot_id.as_deref(),
            from_x,
            from_y,
            params.relative,
        )?;
        let (_, to_x, to_y) = self.resolve_window_point(
            &params.app_handle,
            Some(&window_id),
            params.snapshot_id.as_deref(),
            to_x,
            to_y,
            params.relative,
        )?;
        let duration_ms = params
            .duration_ms
            .unwrap_or(DEFAULT_DRAG_DURATION_MS)
            .clamp(1, 5000);
        let steps = params.steps.unwrap_or(DEFAULT_DRAG_STEPS).clamp(1, 240);
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "windowId": window_id,
            "fromX": from_x,
            "fromY": from_y,
            "toX": to_x,
            "toY": to_y,
            "durationMs": duration_ms,
            "steps": steps,
            "mouseButton": params.mouse_button,
        });
        Self::insert_optional(
            &mut swift_params,
            "snapshotId",
            params
                .snapshot_id
                .clone()
                .filter(|value| !value.trim().is_empty())
                .map(Value::String),
        );
        if !params.modifiers.is_empty() {
            swift_params["modifiers"] = json!(params.modifiers);
        }
        if params.use_system_pointer.is_some() {
            swift_params["useSystemPointer"] = json!(system);
        }
        let value = self.call_swift("drag", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn scroll(&mut self, params: &ScrollParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let (Some(x), Some(y)) = (params.x, params.y) else {
            return Err(CuaError::invalid_request("scroll requires x and y"));
        };
        let (window_id, point_x, point_y) = self.resolve_window_point(
            &params.app_handle,
            params.window_id.as_deref(),
            params.snapshot_id.as_deref(),
            x,
            y,
            params.relative,
        )?;
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "windowId": window_id,
            "x": point_x,
            "y": point_y,
            "deltaLinesX": params.delta_lines_x,
            "deltaLinesY": params.delta_lines_y,
        });
        Self::insert_optional(
            &mut swift_params,
            "snapshotId",
            params
                .snapshot_id
                .clone()
                .filter(|value| !value.trim().is_empty())
                .map(Value::String),
        );
        let value = self.call_swift("scroll", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn press_key(&mut self, params: &PressKeyParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_input.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "key": params.key,
        });
        if !params.modifiers.is_empty() {
            swift_params["modifiers"] = json!(params.modifiers);
        }
        if system || params.use_system_input.is_some() {
            swift_params["useSystemInput"] = json!(system);
        }
        let value = self.call_swift("pressKey", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn send_key_event(&mut self, params: &SendKeyEventParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_input.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let run_id = params
            .run_id
            .clone()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_RUN_ID.to_string());
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "key": params.key,
            "direction": params.direction,
            "runId": run_id,
        });
        if system || params.use_system_input.is_some() {
            swift_params["useSystemInput"] = json!(system);
        }
        let value = self.call_swift("sendKeyEvent", swift_params)?;
        let result = Self::parse_action_result(&value)?;
        if params.direction == "down" {
            if !self.held_keys.iter().any(|held| {
                held.key == params.key
                    && held.app_handle == params.app_handle
                    && held.run_id == run_id
            }) {
                self.held_keys.push(HeldKey {
                    key: params.key.clone(),
                    app_handle: params.app_handle.clone(),
                    run_id,
                });
            }
        } else if let Some(index) = self.held_keys.iter().position(|held| {
            held.key == params.key && held.app_handle == params.app_handle && held.run_id == run_id
        }) {
            self.held_keys.remove(index);
        }
        Ok(result)
    }

    fn type_text(&mut self, params: &TypeTextParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_input.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let mut swift_params = json!({
            "appHandle": params.app_handle,
            "text": params.text,
        });
        if system || params.use_system_input.is_some() {
            swift_params["useSystemInput"] = json!(system);
        }
        let value = self.call_swift("typeText", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn paste(&mut self, params: &PasteParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let max_bytes = params
            .max_clipboard_bytes
            .unwrap_or(DEFAULT_PASTE_MAX_BYTES);
        if params.text.len() > max_bytes {
            return Err(CuaError::new(
                "PASTE_TOO_LARGE",
                format!(
                    "Clipboard text is {} bytes (limit {max_bytes})",
                    params.text.len()
                ),
            ));
        }
        let max_bytes = max_bytes.max(1024);
        let read_timeout = params
            .paste_read_timeout_ms
            .unwrap_or(DEFAULT_PASTE_READ_TIMEOUT_MS)
            .clamp(1, i32::MAX as u64);
        let max_elements = params
            .max_elements
            .unwrap_or(DEFAULT_PASTE_MAX_ELEMENTS)
            .clamp(1, 100_000);
        let max_depth = params
            .max_depth
            .unwrap_or(DEFAULT_PASTE_MAX_DEPTH)
            .clamp(1, 512);
        // DSH native paste menu discovery uses app scope; windowId is accepted
        // by Goble but not forwarded because macOS keyboard/paste follows app focus.
        let swift_params = json!({
            "appHandle": params.app_handle,
            "text": params.text,
            "format": params.format.as_deref().unwrap_or("text"),
            "maxClipboardBytes": max_bytes,
            "pasteReadTimeoutMs": read_timeout,
            "maxElements": max_elements,
            "maxDepth": max_depth,
        });
        let value = self.call_swift("paste", swift_params)?;
        Self::parse_action_result(&value)
    }

    fn screenshot(&mut self, params: &ScreenshotParams) -> CuaResult<NativeScreenshotResult> {
        let _lock = self.desktop_lock()?;
        let value = self.call_swift(
            "screenshot",
            json!({
                "appHandle": params.app_handle,
                "windowId": params.window_id,
            }),
        )?;
        let mut value = value;
        if let Some(object) = value.as_object_mut() {
            object.insert("coordinateSpace".to_string(), json!("screenshot-pixels"));
        }
        let result: NativeScreenshotResult = serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid macOS helper screenshot result: {error}"),
            )
        })?;
        self.mark_screenshot_observation(
            &params.app_handle,
            &result.window_id,
            &result.bounds,
            result.pixel_width,
            result.pixel_height,
        );
        Ok(result)
    }

    fn permission_status(&mut self) -> CuaResult<Value> {
        match self.call_swift("permissionStatus", json!({})) {
            Ok(value) => {
                let mut status = self.normalize_permission_status(value);
                if let Some(object) = status.as_object_mut() {
                    object.remove("sessionLocked");
                }
                let locked = self
                    .call_swift("getCapabilities", json!({}))
                    .ok()
                    .and_then(|capabilities| capabilities.get("sessionLocked").cloned())
                    .unwrap_or(Value::Null);
                if let Some(object) = status.as_object_mut() {
                    object.insert("sessionLocked".to_string(), locked);
                }
                Ok(status)
            }
            Err(error) => Ok(self.offline_permission_status(&error)),
        }
    }

    fn request_permission(&mut self, permission: &str) -> CuaResult<Value> {
        let label = Self::validate_permission(permission)?;
        let params = Self::permission_params(permission, label);
        let value = self.call_swift("requestPermission", params)?;
        let granted = value
            .get(permission)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut status = self.normalize_permission_status(value);
        if let Some(object) = status.as_object_mut() {
            object.insert("permission".to_string(), json!(permission));
            object.insert("granted".to_string(), json!(granted));
            object.insert("opened".to_string(), json!(true));
        }
        Ok(status)
    }

    fn open_permission_settings(&mut self, permission: &str) -> CuaResult<Value> {
        let label = Self::validate_permission(permission)?;
        let value = self.call_swift(
            "openPermissionSettings",
            json!({
                "permission": permission,
                "settingsMessage": format!("Open System Settings > Privacy & Security > {label} manually."),
            }),
        )?;
        Ok(json!({
            "platform": "macos",
            "permission": permission,
            "opened": value.get("opened").and_then(Value::as_bool).unwrap_or(true),
            "message": format!("Opened macOS System Settings privacy pane for {label}"),
        }))
    }

    fn get_held_inputs(&mut self) -> CuaResult<Value> {
        let mut keys: Vec<String> = Vec::new();
        for held in &self.held_keys {
            if !keys.contains(&held.key) {
                keys.push(held.key.clone());
            }
        }
        let mut buttons: Vec<String> = Vec::new();
        for held in &self.held_buttons {
            if !buttons.contains(&held.mouse_button) {
                buttons.push(held.mouse_button.clone());
            }
        }
        Ok(json!({
            "keys": keys,
            "buttons": buttons,
            "count": keys.len() + buttons.len(),
        }))
    }

    fn release_held_inputs(&mut self) -> CuaResult<Value> {
        let keys: Vec<String> = self.held_keys.iter().map(|held| held.key.clone()).collect();
        let buttons: Vec<String> = self
            .held_buttons
            .iter()
            .map(|held| held.mouse_button.clone())
            .collect();
        let mut run_ids: Vec<String> = Vec::new();
        for held in &self.held_keys {
            if !run_ids.contains(&held.run_id) {
                run_ids.push(held.run_id.clone());
            }
        }
        let held_buttons = self.held_buttons.clone();
        let mut first_error: Option<CuaError> = None;
        for run_id in run_ids {
            if let Err(error) = self.call_swift("releaseHeldKeys", json!({ "runId": run_id })) {
                first_error.get_or_insert(error);
            }
        }
        let mut released_system_button = false;
        for button in held_buttons {
            if button.system {
                if !released_system_button {
                    if let Err(error) = self.call_swift("releaseSystemButton", json!({})) {
                        first_error.get_or_insert(error);
                    }
                    released_system_button = true;
                }
            } else if let Err(error) = self.call_swift(
                "toggleMouse",
                json!({
                    "appHandle": button.app_handle,
                    "windowId": button.window_id,
                    "mouseButton": button.mouse_button,
                    "direction": "up",
                }),
            ) {
                first_error.get_or_insert(error);
            }
        }
        self.held_keys.clear();
        self.held_buttons.clear();
        let released_all = first_error.is_none();
        if let Some(error) = first_error {
            return Err(error);
        }
        Ok(json!({
            "released": released_all,
            "keys": keys,
            "buttons": buttons,
        }))
    }

    fn application_icons(&mut self, paths: &[String]) -> CuaResult<Value> {
        self.call_swift("applicationIcons", json!({ "paths": paths }))
    }
}

fn preferred_macos_action(actions: &[String]) -> Option<String> {
    let preferred = [
        "axpress",
        "press",
        "axpick",
        "pick",
        "axshowmenu",
        "click",
        "activate",
        "toggle",
        "open",
    ];
    for wanted in preferred {
        if let Some(action) = actions
            .iter()
            .find(|name| name.eq_ignore_ascii_case(wanted))
        {
            return Some(action.clone());
        }
    }
    actions.first().cloned()
}

/// Expose disruption level helper used in docs/tests for macOS parity.
pub fn macos_disruption_levels() -> Vec<DisruptionLevelInfo> {
    DisruptionLevel::all()
        .into_iter()
        .map(|level| level.info())
        .collect()
}
