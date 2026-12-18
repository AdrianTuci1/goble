//! Linux backend: X11 first (EWMH discovery, AT-SPI tree, XGetImage capture,
//! window-directed input, opt-in XTEST system input, clipboard paste) with
//! honest Wayland capability reporting and AT-SPI observation.

pub mod atspi;
pub mod dbus;
pub mod keys;
pub mod wayland;
pub mod x11;

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use fs2::FileExt;
use serde_json::{json, Value};

use crate::backend::linux::atspi::{AccessibleRef, AtspiApp, ElementSnapshot, TreeOptions};
use crate::backend::linux::wayland::{detect_session, wayland_status, DisplaySession, SessionInfo};
use crate::backend::linux::x11::{
    installed_applications, running_applications, InstalledApp, X11Client, X11Window,
};
use crate::backend::{BackendConfig, CuaBackend};
use crate::consent::app_identity_id;
use crate::error::{CuaError, CuaResult};
use crate::policy::{DisruptionLevel, DisruptionLevelInfo};
use crate::protocol::*;

#[derive(Debug, Clone)]
struct AppEntry {
    auth: AppAuthorization,
    pid: Option<i32>,
    wm_class: Option<String>,
    installed: Option<InstalledApp>,
    name: String,
    app_level: bool,
}

#[derive(Debug, Clone)]
struct SnapshotState {
    snapshot_id: String,
    window_id: Option<String>,
    elements: HashMap<String, ElementSnapshot>,
}

#[derive(Debug, Clone)]
struct WindowObservation {
    geometry: (i32, i32, i32, i32),
    has_ax: bool,
    has_screenshot: bool,
    screenshot_size: Option<(u32, u32)>,
}

/// Cross-process lock for one shared desktop/display. Input, activation and
/// capture serialize through it so two helpers/agents cannot interleave
/// pointer gestures on the same user session.
struct DesktopLock {
    file: File,
}

impl Drop for DesktopLock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

pub struct LinuxBackend {
    config: BackendConfig,
    session: SessionInfo,
    x11: Option<X11Client>,
    atspi: Option<atspi::AtspiClient>,
    atspi_attempted: bool,
    handles: HashMap<String, AppEntry>,
    next_handle: u64,
    snapshots: HashMap<String, SnapshotState>,
    observations: HashMap<String, WindowObservation>,
    next_snapshot: u64,
    atspi_windows: HashMap<String, (AccessibleRef, String, Bounds)>,
}

impl LinuxBackend {
    pub fn new(config: BackendConfig) -> Self {
        let session = detect_session();
        let x11 = if matches!(session.session, DisplaySession::X11) {
            X11Client::connect().ok()
        } else {
            None
        };
        Self {
            config,
            session,
            x11,
            atspi: None,
            atspi_attempted: false,
            handles: HashMap::new(),
            next_handle: 1,
            snapshots: HashMap::new(),
            observations: HashMap::new(),
            next_snapshot: 1,
            atspi_windows: HashMap::new(),
        }
    }

    fn ensure_atspi(&mut self) -> bool {
        if self.atspi.is_none() && !self.atspi_attempted {
            self.atspi_attempted = true;
            self.atspi = atspi::AtspiClient::connect().ok();
        }
        self.atspi.is_some()
    }

    fn atspi_available(&mut self) -> bool {
        if !self.ensure_atspi() {
            return false;
        }
        self.atspi
            .as_mut()
            .map(|client| client.projection_available())
            .unwrap_or(false)
    }

    fn require_x11(&self) -> CuaResult<&X11Client> {
        self.x11.as_ref().ok_or_else(|| {
            if matches!(self.session.session, DisplaySession::Wayland) {
                CuaError::new(
                    "UNSUPPORTED_ON_WAYLAND",
                    wayland_status(&self.session, self.atspi_attempted),
                )
            } else {
                CuaError::new("DISPLAY_UNAVAILABLE", "No X11 display is available")
            }
        })
    }

    fn require_x11_mut(&mut self) -> CuaResult<&mut X11Client> {
        if self.x11.is_none() {
            if matches!(self.session.session, DisplaySession::Wayland) {
                return Err(CuaError::new(
                    "UNSUPPORTED_ON_WAYLAND",
                    wayland_status(&self.session, self.atspi_attempted),
                ));
            }
            return Err(CuaError::new(
                "DISPLAY_UNAVAILABLE",
                "No X11 display is available",
            ));
        }
        Ok(self.x11.as_mut().unwrap())
    }

    fn require_system_input(&self) -> CuaResult<()> {
        if !self.config.allow_system_input {
            return Err(CuaError::system_input_disabled());
        }
        Ok(())
    }

    fn entry(&self, handle: &str) -> CuaResult<&AppEntry> {
        self.handles.get(handle).ok_or_else(|| {
            CuaError::stale_app(format!(
                "Unknown or expired application handle {handle:?}; call getApp again"
            ))
        })
    }

    fn register_app(&mut self, entry: AppEntry) -> String {
        // Reuse an existing handle for the same identity + pid + installed app.
        if let Some((handle, _)) = self.handles.iter().find(|(_, existing)| {
            existing.auth.id == entry.auth.id
                && existing.pid == entry.pid
                && existing.installed.as_ref().map(|a| &a.id)
                    == entry.installed.as_ref().map(|a| &a.id)
        }) {
            return handle.clone();
        }
        let handle = format!("app-{}", self.next_handle);
        self.next_handle += 1;
        self.handles.insert(handle.clone(), entry);
        handle
    }

    fn windows_for_entry(&self, entry: &AppEntry) -> Vec<X11Window> {
        if matches!(self.session.session, DisplaySession::Wayland) && self.x11.is_none() {
            return Vec::new();
        }
        let Some(client) = self.x11.as_ref() else {
            return Vec::new();
        };
        let windows = client.list_windows();
        if let Some(pid) = entry.pid {
            let mut matched: Vec<X11Window> = windows
                .iter()
                .filter(|window| window.pid == Some(pid))
                .cloned()
                .collect();
            if matched.is_empty() {
                if let Some(expected) = entry.auth.executable_path.as_deref() {
                    matched = windows
                        .iter()
                        .filter(|window| {
                            window
                                .pid
                                .and_then(|pid| client.executable_path(pid))
                                .map(|path| path == expected)
                                .unwrap_or(false)
                        })
                        .cloned()
                        .collect();
                }
            }
            if matched.is_empty() {
                if let Some(class) = entry.wm_class.as_deref() {
                    matched = windows
                        .iter()
                        .filter(|window| !class.is_empty() && window.wm_class == class)
                        .cloned()
                        .collect();
                }
            }
            matched
        } else if let Some(installed) = &entry.installed {
            match &installed.executable_path {
                Some(exe) => windows
                    .into_iter()
                    .filter(|window| {
                        window
                            .pid
                            .and_then(|pid| client.executable_path(pid))
                            .map(|path| path == *exe)
                            .unwrap_or(false)
                    })
                    .collect(),
                None => Vec::new(),
            }
        } else if let Some(class) = entry.wm_class.as_deref() {
            windows
                .into_iter()
                .filter(|window| !class.is_empty() && window.wm_class == class)
                .collect()
        } else {
            Vec::new()
        }
    }

    fn resolve_pointer_window(&self, handle: &str, window_id: Option<&str>) -> CuaResult<u32> {
        let entry = self.entry(handle)?;
        let Some(window_id) = window_id.filter(|value| !value.trim().is_empty()) else {
            return Err(CuaError::new(
                "WINDOW_REQUIRED",
                "Pointer operations require an explicit windowId from listWindows",
            ));
        };
        let window: u32 = window_id.parse().map_err(|_| {
            CuaError::new(
                "WINDOW_CHANGED",
                format!("Unknown or expired window id {window_id:?}"),
            )
        })?;
        let owned = self
            .windows_for_entry(entry)
            .iter()
            .any(|candidate| candidate.id == window);
        if !owned && !entry.app_level {
            return Err(CuaError::window_changed(format!(
                "Window {window_id} does not belong to application {}",
                entry.name
            )));
        }
        if self
            .x11
            .as_ref()
            .and_then(|client| client.geometry(window))
            .is_none()
        {
            return Err(CuaError::window_changed(format!(
                "Window {window_id} no longer exists"
            )));
        }
        Ok(window)
    }

    fn resolve_keyboard_window(
        &self,
        handle: &str,
        window_id: Option<&str>,
    ) -> CuaResult<Option<u32>> {
        let entry = self.entry(handle)?;
        if let Some(window_id) = window_id.filter(|value| !value.trim().is_empty()) {
            let window: u32 = window_id.parse().map_err(|_| {
                CuaError::new(
                    "WINDOW_CHANGED",
                    format!("Unknown or expired window id {window_id:?}"),
                )
            })?;
            let windows = self.windows_for_entry(entry);
            if !windows.iter().any(|candidate| candidate.id == window) && !entry.app_level {
                return Err(CuaError::window_changed(format!(
                    "Window {window_id} does not belong to application {}",
                    entry.name
                )));
            }
            if self.require_x11()?.geometry(window).is_none() {
                return Err(CuaError::window_changed(format!(
                    "Window {window_id} no longer exists"
                )));
            }
            return Ok(Some(window));
        }
        let client = self.require_x11()?;
        let windows = self.windows_for_entry(entry);
        if let Some(active) = client.active_window() {
            if windows.iter().any(|candidate| candidate.id == active) {
                return Ok(Some(active));
            }
        }
        Ok(windows
            .iter()
            .find(|window| window.is_on_screen)
            .or_else(|| windows.first())
            .map(|window| window.id))
    }

    fn window_info(&self, window: &X11Window) -> WindowInfo {
        WindowInfo {
            window_id: window.id.to_string(),
            app_name: window.app_name.clone(),
            title: window.title.clone(),
            bounds: Bounds {
                x: f64::from(window.bounds.0),
                y: f64::from(window.bounds.1),
                width: f64::from(window.bounds.2),
                height: f64::from(window.bounds.3),
            },
            is_on_screen: window.is_on_screen,
            on_current_space: window.on_current_space,
            cache_only: None,
        }
    }

    fn record_observation(
        &mut self,
        window_id: u32,
        geometry: (i32, i32, i32, i32),
        has_ax: bool,
        has_screenshot: bool,
        screenshot_size: Option<(u32, u32)>,
    ) {
        let key = window_id.to_string();
        let entry = self.observations.entry(key).or_insert(WindowObservation {
            geometry,
            has_ax: false,
            has_screenshot: false,
            screenshot_size: None,
        });
        if entry.geometry != geometry {
            // A resize or move after the previous observation invalidates the
            // screenshot coordinate mapping; callers need a fresh observation.
            entry.geometry = geometry;
            entry.has_screenshot = false;
            entry.screenshot_size = None;
        }
        if has_ax {
            entry.has_ax = true;
        }
        if has_screenshot {
            entry.has_screenshot = true;
            entry.screenshot_size = screenshot_size;
        }
    }

    fn validate_window_observation(&mut self, window_id: u32) -> CuaResult<(i32, i32, i32, i32)> {
        let geometry = self
            .require_x11()?
            .geometry(window_id)
            .ok_or_else(|| CuaError::window_changed("Window no longer exists"))?;
        if let Some(observation) = self.observations.get(&window_id.to_string()) {
            if observation.geometry != geometry {
                self.observations.insert(
                    window_id.to_string(),
                    WindowObservation {
                        geometry,
                        has_ax: false,
                        has_screenshot: false,
                        screenshot_size: None,
                    },
                );
                return Err(CuaError::window_changed(
                    "Window geometry changed since the last observation; read fresh state or take a screenshot before coordinate input",
                ));
            }
        }
        Ok(geometry)
    }

    fn resolve_coordinates(&mut self, params: &CoordinateInput<'_>) -> CuaResult<(u32, f64, f64)> {
        let window_id = self.resolve_pointer_window(params.app_handle, params.window_id)?;
        let geometry = self.validate_window_observation(window_id)?;
        if let Some(element_id) = params.element_id {
            let snapshot_id = params.snapshot_id.ok_or_else(|| {
                CuaError::stale_snapshot(
                    "Element target requires snapshotId from the latest getState read",
                )
            })?;
            let snapshot = self.current_snapshot(params.app_handle, snapshot_id)?;
            let element = snapshot.elements.get(element_id).cloned().ok_or_else(|| {
                CuaError::stale_snapshot(format!(
                    "Element {element_id:?} is not in the current {}-snapshot; read fresh state",
                    params.app_handle
                ))
            })?;
            if let Some(snapshot_window) = snapshot.window_id.as_deref() {
                if snapshot_window != window_id.to_string() {
                    return Err(CuaError::window_changed(
                        "Element belongs to a different window than the requested windowId",
                    ));
                }
            }
            let (ex, ey, ew, eh) = element.extents.ok_or_else(|| {
                CuaError::new(
                    "ELEMENT_BOUNDS_UNAVAILABLE",
                    format!("Element {element_id:?} did not report screen bounds"),
                )
            })?;
            let x = f64::from(ex) + f64::from(ew) / 2.0 - f64::from(geometry.0);
            let y = f64::from(ey) + f64::from(eh) / 2.0 - f64::from(geometry.1);
            if x < 0.0 || y < 0.0 || x >= f64::from(geometry.2) || y >= f64::from(geometry.3) {
                return Err(CuaError::new(
                    "ELEMENT_OUTSIDE_WINDOW",
                    "Element center is outside the selected window; take a screenshot and click a visible point",
                ));
            }
            return Ok((window_id, x, y));
        }
        let (Some(x), Some(y)) = (params.x, params.y) else {
            return Err(CuaError::invalid_request("Missing coordinate target"));
        };
        let (width, height) = (f64::from(geometry.2), f64::from(geometry.3));
        let observation = self.observations.get(&window_id.to_string());
        let relative = params.relative == Some(true);
        if relative {
            let has_observation = observation
                .map(|obs| obs.has_ax || obs.has_screenshot)
                .unwrap_or(false);
            if !has_observation {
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
            return Ok((
                window_id,
                (x / 1000.0 * width).clamp(0.0, (width - 1.0).max(0.0)),
                (y / 1000.0 * height).clamp(0.0, (height - 1.0).max(0.0)),
            ));
        }
        let has_screenshot = observation.map(|obs| obs.has_screenshot).unwrap_or(false);
        if !has_screenshot {
            return Err(CuaError::new(
                "SCREENSHOT_REQUIRED",
                "Absolute pixel coordinates require a screenshot of this window first",
            ));
        }
        if x >= width || y >= height {
            return Err(CuaError::new(
                "INVALID_PARAMS",
                format!(
                    "Point ({x}, {y}) lies outside the {}x{} window screenshot",
                    width, height
                ),
            ));
        }
        Ok((window_id, x, y))
    }

    fn current_snapshot(&self, app_handle: &str, snapshot_id: &str) -> CuaResult<&SnapshotState> {
        let snapshot = self.snapshots.get(app_handle).ok_or_else(|| {
            CuaError::stale_snapshot(
                "No current accessibility snapshot for this application; call getState first",
            )
        })?;
        if snapshot.snapshot_id != snapshot_id {
            return Err(CuaError::stale_snapshot(
                "Snapshot id is stale or unknown; use element ids from the latest successful getState read",
            ));
        }
        Ok(snapshot)
    }

    fn resolve_element(
        &mut self,
        app_handle: &str,
        window_id: Option<&str>,
        snapshot_id: &str,
        element_id: &str,
    ) -> CuaResult<(ElementSnapshot, Option<String>)> {
        let snapshot = self.current_snapshot(app_handle, snapshot_id)?;
        if let Some(window_id) = window_id {
            if let Some(snapshot_window) = snapshot.window_id.as_deref() {
                if snapshot_window != window_id {
                    return Err(CuaError::stale_snapshot(
                        "Snapshot belongs to a different window; read getState for the selected window",
                    ));
                }
            }
        }
        let element = snapshot.elements.get(element_id).cloned().ok_or_else(|| {
            CuaError::stale_snapshot(format!(
                "Element {element_id:?} is not part of the current snapshot; read fresh state"
            ))
        })?;
        let snapshot_window = snapshot.window_id.clone();
        if !self.ensure_atspi() {
            return Err(CuaError::new(
                "ACCESSIBILITY_UNAVAILABLE",
                "AT-SPI accessibility is unavailable on this desktop session",
            ));
        }
        Ok((element, snapshot_window))
    }

    fn synthetic_state(
        &mut self,
        app_handle: &str,
        entry: &AppEntry,
        window_id: Option<&str>,
        windows: &[X11Window],
        reason: &str,
    ) -> StateResult {
        self.next_snapshot += 1;
        let snapshot_id = format!("s-{}", self.next_snapshot);
        let focused = self
            .x11
            .as_ref()
            .and_then(|client| client.active_window())
            .filter(|active| windows.iter().any(|window| window.id == *active))
            .map(|id| id.to_string());
        let mut lines = Vec::new();
        let mut selected = windows;
        if let Some(window_id) = window_id {
            selected = std::slice::from_ref(
                windows
                    .iter()
                    .find(|window| window.id.to_string() == window_id)
                    .unwrap_or(&windows[0]),
            );
            if windows
                .iter()
                .all(|window| window.id.to_string() != window_id)
            {
                selected = &[];
            }
        }
        for window in selected {
            lines.push(format!(
                "window {:?} id={} bounds=({},{},{},{}) windowId={}",
                window.title,
                window.app_name,
                window.bounds.0,
                window.bounds.1,
                window.bounds.2,
                window.bounds.3,
                window.id
            ));
        }
        lines.push(format!("[accessibility unavailable: {reason}]"));
        self.snapshots.insert(
            app_handle.to_string(),
            SnapshotState {
                snapshot_id: snapshot_id.clone(),
                window_id: window_id.map(str::to_string),
                elements: HashMap::new(),
            },
        );
        let _ = entry;
        StateResult {
            app_handle: app_handle.to_string(),
            window_id: window_id.map(str::to_string),
            focused_window_id: focused,
            snapshot_id,
            tree: lines.join("\n"),
            windows: windows
                .iter()
                .map(|window| self.window_info(window))
                .collect(),
            truncated: false,
            has_unreadable_elements: Some(true),
        }
    }

    fn method_list(&mut self) -> Vec<String> {
        let x11 = self.x11.is_some();
        let atspi = self.atspi_available();
        let mut methods: Vec<String> = vec![
            "getCapabilities",
            "findApps",
            "getActionSchema",
            "permissionStatus",
            "requestPermission",
            "openPermissionSettings",
            "getHeldInputs",
            "releaseHeldInputs",
            "permissionStatus",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        if x11 {
            for method in PUBLIC_METHODS {
                if !matches!(
                    *method,
                    "listActions" | "performAction" | "invoke" | "setValue" | "selectText"
                ) {
                    methods.push((*method).to_string());
                }
            }
            if atspi {
                for method in [
                    "listActions",
                    "performAction",
                    "invoke",
                    "setValue",
                    "selectText",
                ] {
                    methods.push(method.to_string());
                }
            }
        } else if atspi {
            for method in [
                "listApps",
                "getApp",
                "listWindows",
                "getState",
                "listActions",
                "performAction",
                "invoke",
                "setValue",
                "selectText",
            ] {
                methods.push(method.to_string());
            }
        }
        methods.sort();
        methods.dedup();
        methods
    }

    fn desktop_lock(&self) -> CuaResult<DesktopLock> {
        let key = self
            .session
            .x11_display
            .clone()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| self.session.session_type.clone());
        let safe: String = key
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                    ch
                } else {
                    '_'
                }
            })
            .collect();
        let path = std::env::temp_dir().join(format!("goble-cua-desktop-{safe}.lock"));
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
                        "Another computer-use operation holds the shared desktop lock; observe and retry",
                    ))
                }
            }
        }
    }

    fn input_result(&self) -> ActionResult {
        ActionResult::dispatched()
    }
}

struct CoordinateInput<'a> {
    app_handle: &'a str,
    window_id: Option<&'a str>,
    snapshot_id: Option<&'a str>,
    element_id: Option<&'a str>,
    x: Option<f64>,
    y: Option<f64>,
    relative: Option<bool>,
}

impl CuaBackend for LinuxBackend {
    fn platform(&self) -> &'static str {
        "linux"
    }

    fn capabilities(&mut self) -> CuaResult<CapabilitiesResult> {
        let x11 = self.x11.is_some();
        let atspi = self.atspi_available();
        let session_locked = self.x11.as_ref().and_then(|client| client.session_locked());
        let system_pointer = self
            .x11
            .as_ref()
            .map(|client| client.xtest_available && self.config.allow_system_input)
            .unwrap_or(false);
        let keyboard = if x11 {
            vec!["app".to_string(), "window".to_string()]
        } else {
            Vec::new()
        };
        let screen_recording = x11;
        let status = match self.session.session {
            DisplaySession::Wayland => wayland_status(&self.session, atspi),
            DisplaySession::Headless => {
                "Headless Linux session: no X11 display is reachable; app discovery from desktop files works, but windows, AX trees, capture and input are unavailable".to_string()
            }
            DisplaySession::X11 => {
                let mut text = format!(
                    "Linux X11 session on display {}: EWMH window discovery and XGetImage capture available; AT-SPI accessibility {}",
                    self.x11
                        .as_ref()
                        .map(|client| client.display_name().to_string())
                        .unwrap_or_default(),
                    if atspi { "available" } else { "unavailable (install/launch at-spi2-registryd)" }
                );
                if !self.config.allow_system_input {
                    text.push_str("; system/XTEST input disabled unless [cua] allow_system_input and --allow-system-input are enabled");
                }
                text
            }
        };
        Ok(CapabilitiesResult {
            platform: "linux".to_string(),
            permissions: Permissions {
                accessibility: atspi,
                screen_recording,
            },
            app_level_accessibility: atspi,
            system_pointer,
            keyboard,
            session_locked,
            methods: self.method_list(),
            coordinate_space: "screenshot-pixels".to_string(),
            browser: false,
            system_input_allowed: Some(system_pointer),
            disruption_levels: Some(
                DisruptionLevel::all()
                    .into_iter()
                    .map(|l| l.info())
                    .collect(),
            ),
            platform_status: Some(status),
            session_type: Some(self.session.session_type.clone()),
            portal_available: Some(self.session.portal_available),
            protocol_version: Some(PROTOCOL_VERSION),
        })
    }

    fn list_apps(&mut self) -> CuaResult<Vec<AppInfo>> {
        if let Some(client) = self.x11.as_ref() {
            let windows = client.list_windows();
            let mut apps = Vec::new();
            for (id, name, pid, _) in running_applications(&windows) {
                apps.push(AppInfo {
                    id: Some(id),
                    name,
                    bundle_id: None,
                    is_running: true,
                    pid: (pid > 0).then_some(pid),
                });
            }
            return Ok(apps);
        }
        if self.atspi_available() {
            let atspi = self.atspi.as_mut().unwrap();
            let mut apps = Vec::new();
            for app in atspi.list_applications()? {
                apps.push(AppInfo {
                    id: app.pid.map(|pid| pid.to_string()),
                    name: app.name.clone(),
                    bundle_id: None,
                    is_running: true,
                    pid: app.pid,
                });
            }
            return Ok(apps);
        }
        Err(CuaError::new(
            "DISPLAY_UNAVAILABLE",
            "No display session is available for running app discovery",
        ))
    }

    fn find_apps(&mut self, query: &str, max_matches: usize) -> CuaResult<Vec<FoundApp>> {
        let needle = query.trim().to_ascii_lowercase();
        let running = if let Some(client) = self.x11.as_ref() {
            client
                .list_windows()
                .into_iter()
                .filter_map(|window| {
                    let pid = window.pid?;
                    let exe = client.executable_path(pid).unwrap_or_default();
                    Some((pid, window.app_name, exe, window.wm_class))
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let installed = installed_applications();
        let mut out: Vec<FoundApp> = Vec::new();
        for app in &installed {
            let haystack = format!(
                "{} {} {} {}",
                app.id,
                app.name,
                app.exec,
                app.executable_path.clone().unwrap_or_default()
            )
            .to_ascii_lowercase();
            if !haystack.contains(&needle) {
                continue;
            }
            let running_match = app.executable_path.as_deref().and_then(|exe| {
                running
                    .iter()
                    .find(|(_, _, running_exe, _)| {
                        running_exe == exe || running_exe.ends_with(&app.name)
                    })
                    .cloned()
            });
            let (is_running, pid) = match running_match {
                Some((pid, _, _, _)) => (true, Some(pid)),
                None => (false, None),
            };
            out.push(FoundApp {
                id: app.id.clone(),
                display_name: app.name.clone(),
                path: app.desktop_path.clone(),
                is_running,
                pid,
            });
        }
        // Running apps that have no desktop entry still need to be selectable.
        for (pid, name, exe, _) in &running {
            let haystack = format!("{pid} {name} {exe}").to_ascii_lowercase();
            if !haystack.contains(&needle) {
                continue;
            }
            if out.iter().any(|found| found.pid == Some(*pid)) {
                continue;
            }
            out.push(FoundApp {
                id: pid.to_string(),
                display_name: name.clone(),
                path: exe.clone(),
                is_running: true,
                pid: Some(*pid),
            });
        }
        out.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
        });
        if out.len() > max_matches {
            return Err(CuaError::new(
                "APP_QUERY_TOO_BROAD",
                format!(
                    "{} applications matched {query:?}; narrow the query (limit {max_matches})",
                    out.len()
                ),
            ));
        }
        Ok(out)
    }

    fn get_app(&mut self, selector: &str) -> CuaResult<AppResult> {
        let selector = selector.trim();
        if selector.is_empty() {
            return Err(CuaError::invalid_request("getApp requires a selector"));
        }
        let running = self.x11.as_ref().map(|client| {
            let windows = client.list_windows();
            running_applications(&windows)
                .into_iter()
                .map(|(id, name, pid, class)| {
                    let exe = client.executable_path(pid);
                    (id, name, pid, class, exe)
                })
                .collect::<Vec<_>>()
        });
        let installed = installed_applications();

        // Running matches: PID, exact/ci name, wm_class, executable path/basename.
        let mut running_matches = Vec::new();
        if let Some(running) = &running {
            let lower = selector.to_ascii_lowercase();
            for (id, name, pid, class, exe) in running {
                let exe_name = exe
                    .as_deref()
                    .and_then(|path| std::path::Path::new(path).file_name())
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                let exact = selector == id
                    || selector == pid.to_string()
                    || name.eq_ignore_ascii_case(selector)
                    || (!class.is_empty() && class.eq_ignore_ascii_case(selector))
                    || exe.as_deref().map(|path| path == selector).unwrap_or(false);
                let loose = name.to_ascii_lowercase().contains(&lower)
                    || exe_name.to_ascii_lowercase().contains(&lower)
                    || (!class.is_empty() && class.to_ascii_lowercase().contains(&lower));
                if exact {
                    running_matches.push((
                        id.clone(),
                        name.clone(),
                        *pid,
                        class.clone(),
                        exe.clone(),
                        true,
                    ));
                } else if loose {
                    running_matches.push((
                        id.clone(),
                        name.clone(),
                        *pid,
                        class.clone(),
                        exe.clone(),
                        false,
                    ));
                }
            }
            if running_matches.len() > 1 {
                let exact: Vec<_> = running_matches.iter().filter(|m| m.5).cloned().collect();
                if exact.len() == 1 {
                    running_matches = exact;
                }
            }
        }
        if running_matches.len() == 1 {
            let (_, name, pid, class, exe, _) = running_matches.remove(0);
            let (auth_id, executable_path, persistable) = if let Some(exe) = exe.clone() {
                let canonical = std::fs::canonicalize(&exe)
                    .map(|path| path.to_string_lossy().to_string())
                    .unwrap_or(exe);
                (
                    app_identity_id("linux:exe", &canonical),
                    Some(canonical),
                    true,
                )
            } else if !class.is_empty() {
                (app_identity_id("linux:wmclass", &class), None, true)
            } else {
                (app_identity_id("linux:pid", &pid.to_string()), None, false)
            };
            let auth = AppAuthorization {
                id: auth_id,
                name: name.clone(),
                executable_path,
                persistable,
            };
            let handle = self.register_app(AppEntry {
                auth: auth.clone(),
                pid: Some(pid),
                wm_class: (!class.is_empty()).then_some(class),
                installed: None,
                name: name.clone(),
                app_level: false,
            });
            return Ok(AppResult {
                app_handle: handle,
                name,
                bundle_id: None,
                running: true,
                pid: Some(pid),
                authorization: auth,
                application_icon: None,
            });
        }
        if running_matches.len() > 1 {
            return Err(CuaError::new(
                "APP_AMBIGUOUS",
                format!("Selector {selector:?} matches multiple running applications; pass the pid or exact id"),
            ));
        }

        // Installed (possible launch) matches.
        let lower = selector.to_ascii_lowercase();
        let mut installed_matches: Vec<(InstalledApp, i32)> = Vec::new();
        for app in &installed {
            let all_matches: Vec<(
                &(String, String, i32, String, Option<String>),
                &InstalledApp,
            )> = running
                .as_ref()
                .map(|running| {
                    running
                        .iter()
                        .filter(|(_, _, _, _, exe)| {
                            app.executable_path.is_some()
                                && exe.as_deref() == app.executable_path.as_deref()
                        })
                        .map(|entry| (entry, app))
                        .collect()
                })
                .unwrap_or_default();
            let exact = selector == app.id
                || app.name.eq_ignore_ascii_case(selector)
                || selector == app.desktop_path
                || app
                    .executable_path
                    .as_deref()
                    .map(|path| path == selector)
                    .unwrap_or(false);
            let loose = app.name.to_ascii_lowercase().contains(&lower)
                || app.id.to_ascii_lowercase().contains(&lower);
            if exact || loose {
                let pid = all_matches.first().map(|(entry, _)| entry.2).unwrap_or(0);
                installed_matches.push((app.clone(), pid));
            }
        }
        if installed_matches.len() > 1 {
            let exact: Vec<_> = installed_matches
                .iter()
                .filter(|(app, _)| {
                    selector == app.id
                        || app.name.eq_ignore_ascii_case(selector)
                        || app.desktop_path == selector
                        || app.executable_path.as_deref() == Some(selector)
                })
                .cloned()
                .collect();
            if exact.len() == 1 {
                installed_matches = exact;
            }
        }
        if installed_matches.len() > 1 {
            return Err(CuaError::new(
                "APP_AMBIGUOUS",
                format!("Selector {selector:?} matches multiple installed applications; narrow it"),
            ));
        }
        if let Some((app, pid)) = installed_matches.pop() {
            let auth_id = app_identity_id("linux:desktop", &app.id);
            let auth = AppAuthorization {
                id: auth_id,
                name: app.name.clone(),
                executable_path: app.executable_path.clone(),
                persistable: true,
            };
            let running_now = pid > 0;
            let handle = self.register_app(AppEntry {
                auth: auth.clone(),
                pid: running_now.then_some(pid),
                wm_class: None,
                installed: Some(app.clone()),
                name: app.name.clone(),
                app_level: false,
            });
            return Ok(AppResult {
                app_handle: handle,
                name: app.name,
                bundle_id: None,
                running: running_now,
                pid: running_now.then_some(pid),
                authorization: auth,
                application_icon: None,
            });
        }

        // Wayland/AT-SPI-only fallback: select a running accessibility app by
        // name/pid without X11 window discovery.
        if self.atspi_available() {
            let apps = self.atspi.as_mut().unwrap().list_applications()?;
            let lower = selector.to_ascii_lowercase();
            let matches: Vec<AtspiApp> = apps
                .into_iter()
                .filter(|app| {
                    app.name.eq_ignore_ascii_case(selector)
                        || app.name.to_ascii_lowercase().contains(&lower)
                        || app
                            .pid
                            .map(|pid| pid.to_string() == selector)
                            .unwrap_or(false)
                })
                .collect();
            if matches.len() == 1 {
                let app = matches.into_iter().next().unwrap();
                let auth = AppAuthorization {
                    id: app_identity_id("linux:atspi", &app.name),
                    name: app.name.clone(),
                    executable_path: None,
                    persistable: false,
                };
                let handle = self.register_app(AppEntry {
                    auth: auth.clone(),
                    pid: app.pid,
                    wm_class: Some(app.name.clone()),
                    installed: None,
                    name: app.name.clone(),
                    app_level: true,
                });
                return Ok(AppResult {
                    app_handle: handle,
                    name: app.name,
                    bundle_id: None,
                    running: true,
                    pid: app.pid,
                    authorization: auth,
                    application_icon: None,
                });
            }
            if matches.len() > 1 {
                return Err(CuaError::new(
                    "APP_AMBIGUOUS",
                    "Selector matches multiple AT-SPI applications",
                ));
            }
        }
        Err(CuaError::new(
            "APP_UNAVAILABLE",
            format!("No running or installed application matches selector {selector:?}"),
        ))
    }

    fn launch_app(&mut self, app_handle: &str) -> CuaResult<ActionResult> {
        let entry = self.entry(app_handle)?.clone();
        if let Some(pid) = entry.pid {
            if let Some(client) = self.x11.as_ref() {
                if !client.windows_for_pid(pid).is_empty() {
                    return Ok(self.input_result());
                }
            }
        }
        let Some(installed) = entry.installed.clone() else {
            return Err(CuaError::stale_app(
                "launchApp requires a pending installed application selection from getApp",
            ));
        };
        let tokens = x11::shell_split(&installed.exec);
        let Some(program) = tokens.first() else {
            return Err(CuaError::new(
                "LAUNCH_FAILED",
                "Application desktop entry has an empty Exec",
            ));
        };
        let mut command = Command::new(program);
        command.args(&tokens[1..]);
        command.stdin(std::process::Stdio::null());
        command.stdout(std::process::Stdio::null());
        command.stderr(std::process::Stdio::null());
        let mut child = command.spawn().map_err(|error| {
            CuaError::new(
                "LAUNCH_FAILED",
                format!("Could not launch {}: {error}", installed.name),
            )
        })?;
        // Wait briefly for a window/process to appear so the pending handle
        // becomes usable without requiring a second getApp call.
        let started = Instant::now();
        let mut pid = entry.pid;
        while started.elapsed() < Duration::from_millis(1500) {
            if let Ok(Some(status)) = child.try_wait() {
                if !status.success() {
                    return Err(CuaError::new(
                        "LAUNCH_FAILED",
                        format!("{} exited immediately with {status}", installed.name),
                    ));
                }
                break;
            }
            if let Some(client) = self.x11.as_ref() {
                if let Some(exe) = installed.executable_path.as_deref() {
                    for window in client.list_windows() {
                        if let Some(candidate) = window.pid {
                            if client.executable_path(candidate).as_deref() == Some(exe)
                                || window.app_name.eq_ignore_ascii_case(&installed.name)
                            {
                                pid = Some(candidate);
                                break;
                            }
                        }
                    }
                } else if let Some(window) = client
                    .list_windows()
                    .into_iter()
                    .find(|window| window.app_name.eq_ignore_ascii_case(&installed.name))
                {
                    pid = window.pid;
                }
            }
            if pid.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if let Some(entry) = self.handles.get_mut(app_handle) {
            entry.pid = pid;
            if let Some(installed) = &entry.installed {
                if let Some(exe) = installed.executable_path.clone() {
                    entry.auth.executable_path = Some(exe);
                }
            }
        }
        Ok(self.input_result())
    }

    fn activate(&mut self, app_handle: &str) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let entry = self.entry(app_handle)?.clone();
        let windows = self.windows_for_entry(&entry);
        let Some(window) = windows
            .iter()
            .find(|window| window.is_on_screen)
            .or_else(|| windows.first())
        else {
            return Err(CuaError::new(
                "NO_WINDOWS",
                format!("Application {} has no windows to activate", entry.name),
            ));
        };
        let window_id = window.id;
        let changed = self.require_x11_mut()?.activate_window(window_id)?;
        Ok(ActionResult {
            dispatched: true,
            foreground_changed: Some(changed),
        })
    }

    fn show(&mut self, app_handle: &str, window_id: Option<&str>) -> CuaResult<ShowResult> {
        let _lock = self.desktop_lock()?;
        let entry = self.entry(app_handle)?.clone();
        let windows = self.windows_for_entry(&entry);
        if windows.is_empty() {
            return Err(CuaError::new(
                "NO_WINDOWS",
                "Application has no windows to restore",
            ));
        }
        let target = match window_id {
            Some(id) => windows
                .iter()
                .find(|window| window.id.to_string() == id)
                .cloned()
                .ok_or_else(|| {
                    CuaError::window_changed(
                        "Selected window does not belong to this application or is closed",
                    )
                })?,
            None => windows
                .iter()
                .find(|window| window.minimized)
                .or_else(|| windows.iter().find(|window| window.is_on_screen))
                .or_else(|| windows.first())
                .cloned()
                .unwrap(),
        };
        let before = self.require_x11()?.active_window();
        self.require_x11_mut()?.show_window(target.id)?;
        thread::sleep(Duration::from_millis(20));
        let after = self.require_x11()?.active_window();
        Ok(ShowResult {
            dispatched: true,
            window_id: Some(target.id.to_string()),
            foreground_changed: Some(before != after),
        })
    }

    fn list_windows(&mut self, app_handle: &str) -> CuaResult<Vec<WindowInfo>> {
        let entry = self.entry(app_handle)?.clone();
        if self.x11.is_some() {
            let windows = self.windows_for_entry(&entry);
            return Ok(windows
                .iter()
                .map(|window| self.window_info(window))
                .collect());
        }
        if self.atspi_available() {
            return self.list_atspi_windows(&entry);
        }
        Err(CuaError::new(
            "DISPLAY_UNAVAILABLE",
            "No display session is available for window discovery",
        ))
    }

    fn get_state(&mut self, params: &GetStateParams) -> CuaResult<StateResult> {
        let entry = self.entry(&params.app_handle)?.clone();
        let max_elements = params
            .traversal
            .max_elements
            .unwrap_or(2000)
            .clamp(1, 10000);
        let max_depth = params.traversal.max_depth.unwrap_or(25).clamp(1, 100);
        if self.x11.is_some() {
            let windows = self.windows_for_entry(&entry);
            if let Some(window_id) = params.window_id.as_deref() {
                if windows
                    .iter()
                    .all(|window| window.id.to_string() != window_id)
                {
                    return Err(CuaError::window_changed(format!(
                        "Window {window_id:?} does not belong to application {} or no longer exists",
                        entry.name
                    )));
                }
            }
            let focused = self
                .x11
                .as_ref()
                .and_then(|client| client.active_window())
                .filter(|active| windows.iter().any(|window| window.id == *active))
                .map(|id| id.to_string());
            let selected_window = params.window_id.as_deref().and_then(|window_id| {
                windows
                    .iter()
                    .find(|window| window.id.to_string() == window_id)
                    .cloned()
            });
            // Refresh observation geometry for the windows covered by this read.
            let observed_windows: Vec<X11Window> = if selected_window.is_some() {
                vec![selected_window.clone().unwrap()]
            } else {
                windows.clone()
            };
            let atspi_ok = self.ensure_atspi();
            let mut tree_result: Option<crate::backend::linux::atspi::TreeBuild> = None;
            if atspi_ok {
                let app_pid = entry.pid;
                let app_name = entry.name.clone();
                if let Some(client) = self.atspi.as_mut() {
                    if let Some(atspi_app) = client.find_app(app_pid, &app_name) {
                        let options = TreeOptions {
                            include_menus: params.traversal.include_menus.unwrap_or(false),
                            details: params.traversal.details.unwrap_or(false),
                            max_elements,
                            max_depth,
                            window_title: selected_window
                                .as_ref()
                                .map(|window| window.title.clone()),
                            window_bounds: selected_window.as_ref().map(|window| window.bounds),
                        };
                        tree_result = client.build_tree(&atspi_app, &options).ok();
                    }
                }
            }
            self.next_snapshot += 1;
            let snapshot_id = format!("s-{}", self.next_snapshot);
            if let Some(built) = tree_result {
                for window in &observed_windows {
                    self.record_observation(window.id, window.bounds, true, false, None);
                }
                let result = StateResult {
                    app_handle: params.app_handle.clone(),
                    window_id: params.window_id.clone(),
                    focused_window_id: focused,
                    snapshot_id: snapshot_id.clone(),
                    tree: built.tree,
                    windows: windows
                        .iter()
                        .map(|window| self.window_info(window))
                        .collect(),
                    truncated: built.truncated,
                    has_unreadable_elements: built.unreadable.then_some(true),
                };
                self.snapshots.insert(
                    params.app_handle.clone(),
                    SnapshotState {
                        snapshot_id,
                        window_id: params.window_id.clone(),
                        elements: built.elements,
                    },
                );
                return Ok(result);
            }
            let reason = if atspi_ok {
                format!(
                    "AT-SPI has no accessible application matching {}",
                    entry.name
                )
            } else {
                "AT-SPI accessibility bus is unavailable".to_string()
            };
            let state = self.synthetic_state(
                &params.app_handle,
                &entry,
                params.window_id.as_deref(),
                &windows,
                &reason,
            );
            for window in &observed_windows {
                self.record_observation(window.id, window.bounds, false, false, None);
            }
            return Ok(state);
        }
        // Wayland/headless: AT-SPI-only state if available, otherwise error.
        if self.atspi_available() {
            let app_pid = entry.pid;
            let app_name = entry.name.clone();
            let selected_window = params.window_id.clone();
            let windows = self.list_atspi_windows(&entry)?;
            let bounds = params
                .window_id
                .as_deref()
                .and_then(|id| windows.iter().find(|window| window.window_id == id))
                .map(|window| {
                    (
                        window.bounds.x as i32,
                        window.bounds.y as i32,
                        window.bounds.width as i32,
                        window.bounds.height as i32,
                    )
                });
            let title = params
                .window_id
                .as_deref()
                .and_then(|id| windows.iter().find(|window| window.window_id == id))
                .map(|window| window.title.clone());
            let build = {
                let client = self.atspi.as_mut().unwrap();
                let app = client.find_app(app_pid, &app_name).ok_or_else(|| {
                    CuaError::new(
                        "APP_UNAVAILABLE",
                        "Application is not registered with AT-SPI",
                    )
                })?;
                client.build_tree(
                    &app,
                    &TreeOptions {
                        include_menus: params.traversal.include_menus.unwrap_or(false),
                        details: params.traversal.details.unwrap_or(false),
                        max_elements,
                        max_depth,
                        window_title: title,
                        window_bounds: bounds,
                    },
                )?
            };
            self.next_snapshot += 1;
            let snapshot_id = format!("s-{}", self.next_snapshot);
            let focused = None;
            let result = StateResult {
                app_handle: params.app_handle.clone(),
                window_id: selected_window.clone(),
                focused_window_id: focused,
                snapshot_id: snapshot_id.clone(),
                tree: build.tree,
                windows,
                truncated: build.truncated,
                has_unreadable_elements: build.unreadable.then_some(true),
            };
            self.snapshots.insert(
                params.app_handle.clone(),
                SnapshotState {
                    snapshot_id,
                    window_id: selected_window,
                    elements: build.elements,
                },
            );
            return Ok(result);
        }
        Err(CuaError::new(
            "DISPLAY_UNAVAILABLE",
            "No display session is available for accessibility observation",
        ))
    }

    fn list_actions(&mut self, params: &SnapshotParams) -> CuaResult<Vec<String>> {
        let (element, _) = self.resolve_element(
            &params.app_handle,
            params.window_id.as_deref(),
            &params.snapshot_id,
            &params.element_id,
        )?;
        if let Some(client) = self.atspi.as_mut() {
            return client.list_actions(&element);
        }
        Err(CuaError::new(
            "ACCESSIBILITY_UNAVAILABLE",
            "AT-SPI is unavailable",
        ))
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
        let (element, _) = self.resolve_element(
            app_handle,
            params.window_id.as_deref(),
            snapshot_id,
            element_id,
        )?;
        let actions = match self.atspi.as_mut() {
            Some(client) => client
                .list_actions(&element)
                .unwrap_or_else(|_| element.actions.clone()),
            None => element.actions.clone(),
        };
        let descriptors: Vec<ActionDescriptor> = actions
            .into_iter()
            .map(|name| ActionDescriptor {
                description: Some(format!("AT-SPI action {name}")),
                name,
                argument_schema: None,
            })
            .collect();
        let default_action = preferred_action(&element.actions);
        Ok(ElementActionSchema {
            snapshot_id: Some(snapshot_id.to_string()),
            element_id: Some(element_id.to_string()),
            actions: descriptors,
            default_action,
            role: Some(element.role.clone()),
            interfaces: Some(element.interfaces.clone()),
            disruption_levels: DisruptionLevel::all()
                .into_iter()
                .map(|l| l.info())
                .collect(),
        })
    }

    fn perform_action(&mut self, params: &PerformActionParams) -> CuaResult<ActionResult> {
        let (element, _) = self.resolve_element(
            &params.app_handle,
            params.window_id.as_deref(),
            &params.snapshot_id,
            &params.element_id,
        )?;
        let client = self
            .atspi
            .as_mut()
            .ok_or_else(|| CuaError::new("ACCESSIBILITY_UNAVAILABLE", "AT-SPI is unavailable"))?;
        client.perform_action(&element, &params.action, params.argument.as_ref())
    }

    fn invoke(&mut self, params: &SnapshotParams) -> CuaResult<ActionResult> {
        let (element, _) = self.resolve_element(
            &params.app_handle,
            params.window_id.as_deref(),
            &params.snapshot_id,
            &params.element_id,
        )?;
        let client = self
            .atspi
            .as_mut()
            .ok_or_else(|| CuaError::new("ACCESSIBILITY_UNAVAILABLE", "AT-SPI is unavailable"))?;
        client.invoke(&element)
    }

    fn set_value(&mut self, params: &SetValueParams) -> CuaResult<ActionResult> {
        let (element, _) = self.resolve_element(
            &params.app_handle,
            params.window_id.as_deref(),
            &params.snapshot_id,
            &params.element_id,
        )?;
        let client = self
            .atspi
            .as_mut()
            .ok_or_else(|| CuaError::new("ACCESSIBILITY_UNAVAILABLE", "AT-SPI is unavailable"))?;
        client.set_value(&element, &params.value)
    }

    fn select_text(&mut self, params: &SelectTextParams) -> CuaResult<ActionResult> {
        let (element, _) = self.resolve_element(
            &params.app_handle,
            params.window_id.as_deref(),
            &params.snapshot_id,
            &params.element_id,
        )?;
        let client = self
            .atspi
            .as_mut()
            .ok_or_else(|| CuaError::new("ACCESSIBILITY_UNAVAILABLE", "AT-SPI is unavailable"))?;
        client.select_text(
            &element,
            &params.text,
            params.prefix.as_deref(),
            params.suffix.as_deref(),
            params.selection_type.as_deref(),
        )
    }

    fn toggle_mouse(&mut self, params: &ToggleMouseParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let window_id =
            self.resolve_pointer_window(&params.app_handle, params.window_id.as_deref())?;
        self.validate_window_observation(window_id)?;
        let down = params.direction == "down";
        self.require_x11_mut()?
            .toggle_button(window_id, &params.mouse_button, down, system)?;
        Ok(self.input_result())
    }

    fn mouse_move(&mut self, params: &MouseMoveParams) -> CuaResult<HoverResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let (window_id, x, y) = self.resolve_coordinates(&CoordinateInput {
            app_handle: &params.app_handle,
            window_id: params.window_id.as_deref(),
            snapshot_id: params.snapshot_id.as_deref(),
            element_id: params.element_id.as_deref(),
            x: params.x,
            y: params.y,
            relative: params.relative,
        })?;
        if system {
            self.require_x11_mut()?
                .pointer_move_system(window_id, x, y)?;
            Ok(HoverResult {
                dispatched: true,
                foreground_changed: None,
                hover_route: "system-pointer".to_string(),
                system_pointer_moved: true,
            })
        } else {
            self.require_x11_mut()?
                .pointer_move_background(window_id, x, y)?;
            Ok(HoverResult {
                dispatched: true,
                foreground_changed: None,
                hover_route: "accessibility".to_string(),
                system_pointer_moved: false,
            })
        }
    }

    fn click(&mut self, params: &ClickParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let (window_id, x, y) = self.resolve_coordinates(&CoordinateInput {
            app_handle: &params.app_handle,
            window_id: params.window_id.as_deref(),
            snapshot_id: params.snapshot_id.as_deref(),
            element_id: params.element_id.as_deref(),
            x: params.x,
            y: params.y,
            relative: params.relative,
        })?;
        let click_count = params.click_count.unwrap_or(1).clamp(1, 2);
        let hold_ms = params.hold_ms.unwrap_or(0).min(5000);
        self.require_x11_mut()?.click(
            window_id,
            x,
            y,
            &params.mouse_button,
            click_count,
            &params.modifiers,
            hold_ms,
            system,
        )?;
        Ok(self.input_result())
    }

    fn drag(&mut self, params: &DragParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_pointer.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let (window_id, from_x, from_y) = self.resolve_coordinates(&CoordinateInput {
            app_handle: &params.app_handle,
            window_id: params.window_id.as_deref(),
            snapshot_id: params.snapshot_id.as_deref(),
            element_id: None,
            x: params.from_x,
            y: params.from_y,
            relative: params.relative,
        })?;
        let (_, to_x, to_y) = self.resolve_coordinates(&CoordinateInput {
            app_handle: &params.app_handle,
            window_id: params.window_id.as_deref(),
            snapshot_id: params.snapshot_id.as_deref(),
            element_id: None,
            x: params.to_x,
            y: params.to_y,
            relative: params.relative,
        })?;
        let steps = params.steps.unwrap_or(20).clamp(1, 240);
        let duration = params.duration_ms.unwrap_or(400).min(5000);
        self.require_x11_mut()?.drag(
            window_id,
            (from_x, from_y),
            (to_x, to_y),
            &params.mouse_button,
            &params.modifiers,
            steps,
            duration,
            system,
        )?;
        Ok(self.input_result())
    }

    fn scroll(&mut self, params: &ScrollParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let (window_id, x, y) = self.resolve_coordinates(&CoordinateInput {
            app_handle: &params.app_handle,
            window_id: params.window_id.as_deref(),
            snapshot_id: params.snapshot_id.as_deref(),
            element_id: None,
            x: params.x,
            y: params.y,
            relative: params.relative,
        })?;
        self.require_x11_mut()?.scroll(
            window_id,
            x,
            y,
            params.delta_lines_x,
            params.delta_lines_y,
        )?;
        Ok(self.input_result())
    }

    fn press_key(&mut self, params: &PressKeyParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_input.unwrap_or(false);
        if system {
            self.require_system_input()?;
            self.require_x11_mut()?
                .key_chord_system(&params.key, &params.modifiers)?;
        } else {
            let target =
                self.resolve_keyboard_window(&params.app_handle, params.window_id.as_deref())?;
            self.require_x11_mut()?
                .key_chord_background(target, &params.key, &params.modifiers)?;
        }
        Ok(self.input_result())
    }

    fn send_key_event(&mut self, params: &SendKeyEventParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_input.unwrap_or(false);
        if system {
            self.require_system_input()?;
        }
        let target =
            self.resolve_keyboard_window(&params.app_handle, params.window_id.as_deref())?;
        self.require_x11_mut()?.key_event(
            target,
            &params.key,
            params.direction == "down",
            system,
        )?;
        Ok(self.input_result())
    }

    fn type_text(&mut self, params: &TypeTextParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let system = params.use_system_input.unwrap_or(false);
        if system {
            self.require_system_input()?;
            self.require_x11_mut()?.type_text_system(&params.text)?;
        } else {
            let target =
                self.resolve_keyboard_window(&params.app_handle, params.window_id.as_deref())?;
            self.require_x11_mut()?
                .type_text_background(target, &params.text)?;
        }
        Ok(self.input_result())
    }

    fn paste(&mut self, params: &PasteParams) -> CuaResult<ActionResult> {
        let _lock = self.desktop_lock()?;
        let max_bytes = params.max_clipboard_bytes.unwrap_or(32 * 1024 * 1024);
        if params.text.len() > max_bytes {
            return Err(CuaError::new(
                "PASTE_TOO_LARGE",
                format!(
                    "Clipboard text is {} bytes (limit {max_bytes})",
                    params.text.len()
                ),
            ));
        }
        let format = params.format.as_deref().unwrap_or("text");
        let target = self
            .resolve_keyboard_window(&params.app_handle, params.window_id.as_deref())?
            .ok_or_else(|| CuaError::new("NO_WINDOWS", "Application has no window for paste"))?;
        let timeout = params.paste_read_timeout_ms.unwrap_or(1000);
        self.require_x11_mut()?
            .clipboard_paste(target, &params.text, format, timeout)?;
        Ok(self.input_result())
    }

    fn screenshot(&mut self, params: &ScreenshotParams) -> CuaResult<NativeScreenshotResult> {
        let _lock = self.desktop_lock()?;
        let entry = self.entry(&params.app_handle)?.clone();
        if self.x11.is_none() {
            if matches!(self.session.session, DisplaySession::Wayland) {
                return Err(CuaError::new(
                    "UNSUPPORTED_ON_WAYLAND",
                    wayland_status(&self.session, self.atspi_attempted),
                ));
            }
            return Err(CuaError::new(
                "DISPLAY_UNAVAILABLE",
                "No X11 display for capture",
            ));
        }
        let window_id: u32 = params.window_id.parse().map_err(|_| {
            CuaError::window_changed(format!("Unknown window id {:?}", params.window_id))
        })?;
        let windows = self.windows_for_entry(&entry);
        if !windows.iter().any(|window| window.id == window_id) {
            return Err(CuaError::window_changed(format!(
                "Window {} does not belong to application {} or no longer exists",
                params.window_id, entry.name
            )));
        }
        let geometry = self.validate_window_observation(window_id)?;
        let image = self.require_x11_mut()?.screenshot(window_id)?;
        let mut png = Vec::new();
        let rgba =
            image::RgbaImage::from_raw(image.width, image.height, image.rgba).ok_or_else(|| {
                CuaError::new(
                    "CAPTURE_FAILED",
                    "Captured image buffer had an unexpected size",
                )
            })?;
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|error| {
                CuaError::new("CAPTURE_FAILED", format!("PNG encoding failed: {error}"))
            })?;
        self.record_observation(
            window_id,
            geometry,
            false,
            true,
            Some((image.width, image.height)),
        );
        let data = base64::engine::general_purpose::STANDARD.encode(&png);
        Ok(NativeScreenshotResult {
            mime_type: "image/png".to_string(),
            data,
            pixel_width: image.width,
            pixel_height: image.height,
            window_id: window_id.to_string(),
            bounds: Bounds {
                x: f64::from(geometry.0),
                y: f64::from(geometry.1),
                width: f64::from(geometry.2),
                height: f64::from(geometry.3),
            },
            coordinate_space: "window-pixels".to_string(),
        })
    }

    fn permission_status(&mut self) -> CuaResult<Value> {
        let atspi = self.atspi_available();
        let x11 = self.x11.is_some();
        let session_locked = self.x11.as_ref().and_then(|client| client.session_locked());
        let xtest = self
            .x11
            .as_ref()
            .map(|client| client.xtest_available)
            .unwrap_or(false);
        let system_input_allowed = self.config.allow_system_input && xtest;
        Ok(json!({
            "platform": "linux",
            "sessionType": self.session.session_type,
            "display": self.session.x11_display,
            "waylandDisplay": self.session.wayland_display,
            "accessibility": atspi,
            "screenRecording": x11,
            "sessionLocked": session_locked,
            "systemPointer": system_input_allowed,
            "systemInputAllowed": system_input_allowed,
            "xtestAvailable": xtest,
            "portalAvailable": self.session.portal_available,
            "status": match self.session.session {
                DisplaySession::Wayland => wayland_status(&self.session, atspi),
                _ => if x11 { "X11 display reachable".to_string() } else { "No X11 display reachable".to_string() },
            },
        }))
    }

    fn request_permission(&mut self, permission: &str) -> CuaResult<Value> {
        let status = self.permission_status()?;
        let granted = match permission {
            "accessibility" => status["accessibility"].as_bool().unwrap_or(false),
            "screenRecording" => status["screenRecording"].as_bool().unwrap_or(false),
            "systemInput" => status["systemInputAllowed"].as_bool().unwrap_or(false),
            _ => false,
        };
        Ok(json!({
            "platform": "linux",
            "permission": permission,
            "granted": granted,
            "opened": false,
            "status": status,
            "message": "Linux desktop permissions are owned by the display session/desktop portal; AT-SPI and X11 access are observed directly and system input requires [cua] allow_system_input plus explicit approval",
        }))
    }

    fn open_permission_settings(&mut self, permission: &str) -> CuaResult<Value> {
        Ok(json!({
            "permission": permission,
            "opened": false,
            "message": "Linux has no single permission settings pane; use the desktop's Accessibility settings for AT-SPI and Goble's Plugins → Computer Use for enablement, system input and application consent",
        }))
    }

    fn get_held_inputs(&mut self) -> CuaResult<Value> {
        let (keys, buttons) = match self.x11.as_ref() {
            Some(client) => (client.held_keys.clone(), client.held_buttons.clone()),
            None => (Vec::new(), Vec::new()),
        };
        Ok(json!({
            "keys": keys,
            "buttons": buttons,
            "count": keys.len() + buttons.len(),
        }))
    }

    fn release_held_inputs(&mut self) -> CuaResult<Value> {
        let released = self.get_held_inputs()?;
        if let Some(client) = self.x11.as_mut() {
            client.release_held()?;
            client.held_keys.clear();
            client.held_buttons.clear();
        }
        Ok(json!({
            "released": true,
            "keys": released["keys"],
            "buttons": released["buttons"],
        }))
    }

    fn application_icons(&mut self, _paths: &[String]) -> CuaResult<Value> {
        Ok(json!({}))
    }
}

impl LinuxBackend {
    fn list_atspi_windows(&mut self, entry: &AppEntry) -> CuaResult<Vec<WindowInfo>> {
        let app_pid = entry.pid;
        let app_name = entry.name.clone();
        let Some(client) = self.atspi.as_mut() else {
            return Err(CuaError::new(
                "ACCESSIBILITY_UNAVAILABLE",
                "AT-SPI is unavailable",
            ));
        };
        let Some(app) = client.find_app(app_pid, &app_name) else {
            return Ok(Vec::new());
        };
        let tree = client.build_tree(
            &app,
            &TreeOptions {
                include_menus: false,
                details: true,
                max_elements: 80,
                max_depth: 3,
                window_title: None,
                window_bounds: None,
            },
        )?;
        let mut windows = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for element in tree.elements.values() {
            if !matches!(
                element.role.as_str(),
                "frame" | "window" | "dialog" | "alert"
            ) {
                continue;
            }
            let Some((x, y, w, h)) = element.extents else {
                continue;
            };
            if w <= 0 || h <= 0 {
                continue;
            }
            let key = format!("atspi:{}:{}", element.reference.bus, element.reference.path);
            if !seen.insert(key.clone()) {
                continue;
            }
            self.atspi_windows.insert(
                key.clone(),
                (
                    element.reference.clone(),
                    element.name.clone(),
                    Bounds {
                        x: f64::from(x),
                        y: f64::from(y),
                        width: f64::from(w),
                        height: f64::from(h),
                    },
                ),
            );
            windows.push(WindowInfo {
                window_id: key,
                app_name: entry.name.clone(),
                title: element.name.clone(),
                bounds: Bounds {
                    x: f64::from(x),
                    y: f64::from(y),
                    width: f64::from(w),
                    height: f64::from(h),
                },
                is_on_screen: element
                    .states
                    .iter()
                    .any(|state| state == "visible" || state == "showing"),
                on_current_space: None,
                cache_only: None,
            });
        }
        Ok(windows)
    }
}

fn preferred_action(actions: &[String]) -> Option<String> {
    let preferred = ["click", "press", "activate", "toggle", "open"];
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

/// Expose disruption level helper used in docs/tests.
pub fn linux_disruption_levels() -> Vec<DisruptionLevelInfo> {
    DisruptionLevel::all()
        .into_iter()
        .map(|l| l.info())
        .collect()
}

/// Unused helper retained for parity diagnostics.
#[allow(dead_code)]
fn _ref_check(_: &AccessibleRef) {}
