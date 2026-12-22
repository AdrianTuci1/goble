//! Windows backend: `goble-cua-helper` (this Rust helper) speaks the shared
//! Goble JSONL protocol and delegates native Windows operations to the
//! separately packaged MIT-licensed DSH-derived `.NET`/UIA helper
//! (`goble-cua-windows.exe`, source under `native/windows/`).
//!
//! The host/client surface is identical to Linux and macOS: the same methods,
//! envelopes, consent identities, disruption levels and background-first
//! policy. This module is compiled only with `cfg(target_os = "windows")`;
//! Linux builds compile the common protocol/consent/policy crate and never
//! compile UIA code.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::backend::{BackendConfig, CuaBackend};
use crate::error::{CuaError, CuaResult};
use crate::policy::DisruptionLevel;
use crate::protocol::*;

const DEFAULT_HELPER_TIMEOUT: Duration = Duration::from_secs(60);
const INNER_HELPER_NAME: &str = "goble-cua-windows.exe";
const ENV_INNER_HELPER: &str = "GOBLE_CUA_WINDOWS_HELPER";
const ENV_INPUT_GAP: &str = "GOBLE_CUA_INPUT_GAP_MS";

/// Locate the `.NET` Windows helper beside the Rust helper/app, in parent
/// directories (for `cargo test` binaries under `target/<profile>/deps`), or
/// via an explicit environment override.
pub fn default_windows_helper_path() -> PathBuf {
    if let Ok(explicit) = std::env::var(ENV_INNER_HELPER) {
        if !explicit.trim().is_empty() {
            return PathBuf::from(explicit);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut directory = exe.parent();
        for _ in 0..4 {
            let Some(dir) = directory else { break };
            let candidate = dir.join(INNER_HELPER_NAME);
            if candidate.exists() {
                return candidate;
            }
            directory = dir.parent();
        }
        if let Some(dir) = exe.parent() {
            return dir.join(INNER_HELPER_NAME);
        }
    }
    PathBuf::from(INNER_HELPER_NAME)
}

fn is_transport_error(error: &CuaError) -> bool {
    matches!(
        error.code.as_str(),
        "HELPER_UNAVAILABLE"
            | "NATIVE_EOF"
            | "NATIVE_IO"
            | "NATIVE_PROTOCOL"
            | "NATIVE_TIMEOUT"
            | "NATIVE_STARTUP"
    )
}

struct WindowsHelper {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    timeout: Duration,
    next_id: u64,
}

impl WindowsHelper {
    fn spawn(path: &Path, allow_system_input: bool) -> CuaResult<Self> {
        let mut command = Command::new(path);
        command.arg("--goble-stdio");
        if allow_system_input {
            command.arg("--allow-system-input");
        }
        if let Ok(gap) = std::env::var(ENV_INPUT_GAP) {
            if let Ok(gap) = gap.trim().parse::<u32>() {
                if gap <= 1000 {
                    command.arg("--input-gap-ms").arg(gap.to_string());
                }
            }
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = command.spawn().map_err(|error| {
            CuaError::new(
                "HELPER_UNAVAILABLE",
                format!(
                    "Cannot start Windows computer-use helper {} (set GOBLE_CUA_WINDOWS_HELPER or build it with scripts/cua-windows-build.ps1): {error}",
                    path.display()
                ),
            )
        })?;
        let stdin = child.stdin.take().ok_or_else(|| {
            CuaError::new(
                "HELPER_UNAVAILABLE",
                "Windows helper stdin is not available",
            )
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            CuaError::new(
                "HELPER_UNAVAILABLE",
                "Windows helper stdout is not available",
            )
        })?;
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("goble-cua-windows-helper-reader".to_string())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if sender.send(line.trim_end().to_string()).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .map_err(|error| {
                CuaError::new(
                    "HELPER_UNAVAILABLE",
                    format!("Windows helper reader failed: {error}"),
                )
            })?;
        Ok(Self {
            child,
            stdin: Some(stdin),
            lines: receiver,
            timeout: DEFAULT_HELPER_TIMEOUT,
            next_id: 1,
        })
    }

    fn request(&mut self, method: &str, params: Value) -> CuaResult<Value> {
        let id = format!("win-{}", self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let frame = serde_json::to_string(&Request {
            id: id.clone(),
            method: method.to_string(),
            params,
        })
        .map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Cannot encode Windows helper request: {error}"),
            )
        })?;
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(CuaError::new(
                "NATIVE_CLOSED",
                "Windows helper is closed; acquire fresh application handles",
            ));
        };
        let write = writeln!(stdin, "{frame}").and_then(|_| stdin.flush());
        if let Err(error) = write {
            let failure = CuaError::new(
                "NATIVE_IO",
                format!("Writing Windows helper request failed: {error}"),
            );
            self.terminate();
            return Err(failure);
        }
        loop {
            let line = match self.lines.recv_timeout(self.timeout) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let failure = CuaError::new(
                        "NATIVE_TIMEOUT",
                        format!(
                            "Windows helper {method} exceeded {} ms",
                            self.timeout.as_millis()
                        ),
                    );
                    self.terminate();
                    return Err(failure);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let failure = CuaError::new(
                        "NATIVE_EOF",
                        "Windows helper connection ended; acquire fresh application handles",
                    );
                    self.terminate();
                    return Err(failure);
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            let response: Response = match serde_json::from_str(&line) {
                Ok(response) => response,
                Err(error) => {
                    let failure = CuaError::new(
                        "NATIVE_PROTOCOL",
                        format!("Invalid Windows helper response: {error}"),
                    );
                    self.terminate();
                    return Err(failure);
                }
            };
            if response.id != id {
                continue;
            }
            if let Some(error) = response.error {
                return Err(error);
            }
            return Ok(response.result.unwrap_or(Value::Null));
        }
    }

    /// Close stdin and give the helper its grace period to release held inputs
    /// before killing and reaping it.
    fn stop(&mut self) {
        self.stdin.take();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Kill and reap immediately after a timeout or transport failure.
    fn terminate(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for WindowsHelper {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct WindowsBackend {
    config: BackendConfig,
    helper: Option<WindowsHelper>,
    helper_path: PathBuf,
    last_helper_error: Option<String>,
}

impl WindowsBackend {
    pub fn new(config: BackendConfig) -> Self {
        Self {
            config,
            helper: None,
            helper_path: default_windows_helper_path(),
            last_helper_error: None,
        }
    }

    fn ensure_helper(&mut self) -> CuaResult<&mut WindowsHelper> {
        if self.helper.is_none() {
            let path = default_windows_helper_path();
            self.helper_path = path.clone();
            match WindowsHelper::spawn(&path, self.config.allow_system_input) {
                Ok(helper) => {
                    self.helper = Some(helper);
                    self.last_helper_error = None;
                }
                Err(error) => {
                    self.last_helper_error = Some(error.message.clone());
                    return Err(error);
                }
            }
        }
        Ok(self.helper.as_mut().expect("helper was just ensured"))
    }

    fn send_value(&mut self, method: &str, params: Value) -> CuaResult<Value> {
        let result = {
            let helper = self.ensure_helper()?;
            helper.request(method, params)
        };
        if let Err(error) = &result {
            if is_transport_error(error) {
                self.last_helper_error = Some(error.message.clone());
                self.helper = None;
            }
        }
        result
    }

    fn send_typed<T: DeserializeOwned>(&mut self, method: &str, params: Value) -> CuaResult<T> {
        let value = self.send_value(method, params)?;
        serde_json::from_value(value).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid {method} result from Windows helper: {error}"),
            )
        })
    }

    fn degraded_capabilities(&mut self, error: &CuaError) -> CapabilitiesResult {
        let status = format!(
            "Windows UIA helper {} is unavailable: {}. Build it with scripts/cua-windows-build.ps1 or set GOBLE_CUA_WINDOWS_HELPER; \
             the common Goble protocol is available but AppsFolder/UIA/capture/input are unavailable until the helper starts",
            self.helper_path.display(),
            error.message
        );
        CapabilitiesResult {
            platform: "windows".to_string(),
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
            platform_status: Some(status),
            session_type: Some("windows".to_string()),
            portal_available: None,
            protocol_version: Some(PROTOCOL_VERSION),
        }
    }

    fn degraded_permission_status(&self, error: Option<&str>) -> Value {
        let status = match error {
            Some(error) => format!(
                "Windows UIA helper {} is unavailable: {error}",
                self.helper_path.display()
            ),
            None => "Windows UIA helper is unavailable".to_string(),
        };
        json!({
            "platform": "windows",
            "sessionLocked": null,
            "captureAvailable": false,
            "accessibility": false,
            "screenRecording": false,
            "elevated": false,
            "systemInputAllowed": false,
            "systemPointer": false,
            "helperAvailable": false,
            "helper": {
                "name": "goble-cua-windows",
                "available": false,
                "path": self.helper_path.display().to_string(),
            },
            "status": status,
        })
    }

    fn empty_held_inputs() -> Value {
        json!({ "keys": [], "buttons": [], "count": 0 })
    }
}

impl CuaBackend for WindowsBackend {
    fn platform(&self) -> &'static str {
        "windows"
    }

    fn capabilities(&mut self) -> CuaResult<CapabilitiesResult> {
        match self.send_typed::<CapabilitiesResult>("getCapabilities", json!({})) {
            Ok(mut capabilities) => {
                capabilities.system_input_allowed = Some(self.config.allow_system_input);
                Ok(capabilities)
            }
            Err(error) if is_transport_error(&error) => Ok(self.degraded_capabilities(&error)),
            Err(error) => Err(error),
        }
    }

    fn list_apps(&mut self) -> CuaResult<Vec<AppInfo>> {
        self.send_typed("listApps", json!({}))
    }

    fn find_apps(&mut self, query: &str, max_matches: usize) -> CuaResult<Vec<FoundApp>> {
        self.send_typed(
            "findApps",
            json!({ "query": query, "maxAppMatches": max_matches }),
        )
    }

    fn get_app(&mut self, selector: &str) -> CuaResult<AppResult> {
        self.send_typed("getApp", json!({ "selector": selector }))
    }

    fn launch_app(&mut self, app_handle: &str) -> CuaResult<ActionResult> {
        self.send_typed("launchApp", json!({ "appHandle": app_handle }))
    }

    fn activate(&mut self, app_handle: &str) -> CuaResult<ActionResult> {
        self.send_typed("activate", json!({ "appHandle": app_handle }))
    }

    fn show(&mut self, app_handle: &str, window_id: Option<&str>) -> CuaResult<ShowResult> {
        let mut params = json!({ "appHandle": app_handle });
        if let Some(window_id) = window_id {
            params["windowId"] = json!(window_id);
        }
        self.send_typed("show", params)
    }

    fn list_windows(&mut self, app_handle: &str) -> CuaResult<Vec<WindowInfo>> {
        self.send_typed("listWindows", json!({ "appHandle": app_handle }))
    }

    fn get_state(&mut self, params: &GetStateParams) -> CuaResult<StateResult> {
        self.send_typed("getState", serde_to_value(params)?)
    }

    fn list_actions(&mut self, params: &SnapshotParams) -> CuaResult<Vec<String>> {
        self.send_typed("listActions", serde_to_value(params)?)
    }

    fn get_action_schema(&mut self, params: &ActionSchemaParams) -> CuaResult<ElementActionSchema> {
        self.send_typed("getActionSchema", serde_to_value(params)?)
    }

    fn perform_action(&mut self, params: &PerformActionParams) -> CuaResult<ActionResult> {
        self.send_typed("performAction", serde_to_value(params)?)
    }

    fn invoke(&mut self, params: &SnapshotParams) -> CuaResult<ActionResult> {
        self.send_typed("invoke", serde_to_value(params)?)
    }

    fn set_value(&mut self, params: &SetValueParams) -> CuaResult<ActionResult> {
        self.send_typed("setValue", serde_to_value(params)?)
    }

    fn select_text(&mut self, params: &SelectTextParams) -> CuaResult<ActionResult> {
        self.send_typed("selectText", serde_to_value(params)?)
    }

    fn toggle_mouse(&mut self, params: &ToggleMouseParams) -> CuaResult<ActionResult> {
        self.send_typed("toggleMouse", serde_to_value(params)?)
    }

    fn mouse_move(&mut self, params: &MouseMoveParams) -> CuaResult<HoverResult> {
        self.send_typed("mouseMove", serde_to_value(params)?)
    }

    fn click(&mut self, params: &ClickParams) -> CuaResult<ActionResult> {
        self.send_typed("click", serde_to_value(params)?)
    }

    fn drag(&mut self, params: &DragParams) -> CuaResult<ActionResult> {
        self.send_typed("drag", serde_to_value(params)?)
    }

    fn scroll(&mut self, params: &ScrollParams) -> CuaResult<ActionResult> {
        self.send_typed("scroll", serde_to_value(params)?)
    }

    fn press_key(&mut self, params: &PressKeyParams) -> CuaResult<ActionResult> {
        self.send_typed("pressKey", serde_to_value(params)?)
    }

    fn send_key_event(&mut self, params: &SendKeyEventParams) -> CuaResult<ActionResult> {
        self.send_typed("sendKeyEvent", serde_to_value(params)?)
    }

    fn type_text(&mut self, params: &TypeTextParams) -> CuaResult<ActionResult> {
        self.send_typed("typeText", serde_to_value(params)?)
    }

    fn paste(&mut self, params: &PasteParams) -> CuaResult<ActionResult> {
        self.send_typed("paste", serde_to_value(params)?)
    }

    fn screenshot(&mut self, params: &ScreenshotParams) -> CuaResult<NativeScreenshotResult> {
        self.send_typed("screenshot", serde_to_value(params)?)
    }

    fn permission_status(&mut self) -> CuaResult<Value> {
        match self.send_value("permissionStatus", json!({})) {
            Ok(value) => Ok(value),
            Err(error) if is_transport_error(&error) => {
                Ok(self.degraded_permission_status(Some(&error.message)))
            }
            Err(error) => Err(error),
        }
    }

    fn request_permission(&mut self, permission: &str) -> CuaResult<Value> {
        match self.send_value("requestPermission", json!({ "permission": permission })) {
            Ok(value) => Ok(value),
            Err(error) if is_transport_error(&error) => {
                let status = self.degraded_permission_status(Some(&error.message));
                Ok(json!({
                    "platform": "windows",
                    "permission": permission,
                    "granted": false,
                    "opened": false,
                    "status": status,
                    "message": "Windows helper is unavailable; build goble-cua-windows.exe and retry",
                }))
            }
            Err(error) => Err(error),
        }
    }

    fn open_permission_settings(&mut self, permission: &str) -> CuaResult<Value> {
        match self.send_value(
            "openPermissionSettings",
            json!({ "permission": permission }),
        ) {
            Ok(value) => Ok(value),
            Err(error) if is_transport_error(&error) => Ok(json!({
                "permission": permission,
                "opened": false,
                "message": "Windows computer use has no per-permission settings pane; unlock the interactive desktop and adjust Goble Plugins → Computer Use and application consent.",
            })),
            Err(error) => Err(error),
        }
    }

    fn get_held_inputs(&mut self) -> CuaResult<Value> {
        if self.helper.is_none() {
            return Ok(Self::empty_held_inputs());
        }
        let result = self
            .helper
            .as_mut()
            .expect("helper present")
            .request("getHeldInputs", json!({}));
        match result {
            Ok(value) => Ok(value),
            Err(error) if is_transport_error(&error) => {
                self.last_helper_error = Some(error.message.clone());
                self.helper = None;
                Ok(Self::empty_held_inputs())
            }
            Err(error) => Err(error),
        }
    }

    fn release_held_inputs(&mut self) -> CuaResult<Value> {
        let Some(helper) = self.helper.as_mut() else {
            return Ok(json!({ "released": true, "keys": [], "buttons": [] }));
        };
        let result = helper.request("releaseHeldInputs", json!({}));
        match result {
            Ok(value) => Ok(value),
            Err(error) if is_transport_error(&error) => {
                self.last_helper_error = Some(error.message.clone());
                self.helper = None;
                Ok(json!({ "released": true, "keys": [], "buttons": [] }))
            }
            Err(error) => Err(error),
        }
    }

    fn application_icons(&mut self, paths: &[String]) -> CuaResult<Value> {
        match self.send_value("applicationIcons", json!({ "paths": paths })) {
            Ok(value) => Ok(value),
            Err(error) if is_transport_error(&error) => Ok(json!({})),
            Err(error) => Err(error),
        }
    }
}

fn serde_to_value<T: serde::Serialize>(value: &T) -> CuaResult<Value> {
    serde_json::to_value(value).map_err(|error| {
        CuaError::new(
            "NATIVE_PROTOCOL",
            format!("Cannot encode Windows helper parameters: {error}"),
        )
    })
}
