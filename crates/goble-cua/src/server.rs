//! JSONL request parsing and helper dispatch over the platform backend trait.

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::backend::CuaBackend;
use crate::error::{CuaError, CuaResult};
use crate::policy::{requests_system_input, DisruptionLevel};
use crate::protocol::*;

/// Helper process configuration (mirrors CLI flags).
#[derive(Debug, Clone, Default)]
pub struct ServerConfig {
    pub allow_system_input: bool,
}

/// A parsed incoming JSONL frame.
#[derive(Debug, Clone)]
pub enum Incoming {
    Request(Request),
    Cancel(CancelFrame),
}

pub fn parse_incoming(line: &str) -> CuaResult<Incoming> {
    let value: Value = serde_json::from_str(line)
        .map_err(|error| CuaError::invalid_request(format!("Invalid JSON frame: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| CuaError::invalid_request("Expected a JSON object frame"))?;
    if object.get("type").and_then(Value::as_str) == Some("cancel") {
        let frame: CancelFrame = serde_json::from_value(value)
            .map_err(|error| CuaError::invalid_request(format!("Invalid cancel frame: {error}")))?;
        return Ok(Incoming::Cancel(frame));
    }
    // Enforce exactly id/method/params, as DSH does.
    let allowed = ["id", "method", "params"];
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(CuaError::invalid_request(
            "Expected exactly id, method and params",
        ));
    }
    if object.len() != 3 {
        return Err(CuaError::invalid_request(
            "Expected exactly id, method and params",
        ));
    }
    let request: Request = serde_json::from_value(value)
        .map_err(|error| CuaError::invalid_request(format!("Invalid request: {error}")))?;
    if request.id.is_empty() {
        return Err(CuaError::invalid_request("Request id must not be empty"));
    }
    if request.method.is_empty() {
        return Err(CuaError::invalid_request(
            "Request method must not be empty",
        ));
    }
    if !request.params.is_object() {
        return Err(CuaError::invalid_request(
            "Request params must be an object",
        ));
    }
    Ok(Incoming::Request(request))
}

pub fn parse_params<T: DeserializeOwned>(method: &str, params: Value) -> CuaResult<T> {
    serde_json::from_value(params).map_err(|error| {
        CuaError::new(
            "INVALID_PARAMS",
            format!("Invalid parameters for {method}: {error}"),
        )
    })
}

pub fn require_non_empty(method: &str, field: &str, value: &str) -> CuaResult<()> {
    if value.trim().is_empty() {
        return Err(CuaError::new(
            "INVALID_PARAMS",
            format!("{method} requires a non-empty {field}"),
        ));
    }
    Ok(())
}

fn to_value<T: serde::Serialize>(method: &str, value: T) -> CuaResult<Value> {
    serde_json::to_value(value).map_err(|error| {
        CuaError::new(
            "NATIVE_PROTOCOL",
            format!("Cannot encode {method}: {error}"),
        )
    })
}

fn ensure_system_input_allowed(
    config: &ServerConfig,
    method: &str,
    params: &Value,
) -> CuaResult<()> {
    if requests_system_input(method, params) && !config.allow_system_input {
        return Err(CuaError::system_input_disabled());
    }
    Ok(())
}

/// Dispatch one parsed request over a backend.
pub fn dispatch_request<B: CuaBackend + ?Sized>(
    backend: &mut B,
    config: &ServerConfig,
    request: &Request,
) -> CuaResult<Value> {
    let method = request.method.as_str();
    let params = request.params.clone();
    ensure_system_input_allowed(config, method, &params)?;
    match method {
        "getCapabilities" => {
            parse_params::<EmptyParams>(method, params)?;
            to_value(method, backend.capabilities()?)
        }
        "listApps" => {
            parse_params::<EmptyParams>(method, params)?;
            to_value(method, backend.list_apps()?)
        }
        "findApps" => {
            let parsed: FindAppsParams = parse_params(method, params)?;
            require_non_empty(method, "query", &parsed.query)?;
            let limit = parsed.max_app_matches.unwrap_or(20).clamp(1, 1000);
            to_value(method, backend.find_apps(&parsed.query, limit)?)
        }
        "getApp" => {
            let parsed: SelectorParams = parse_params(method, params)?;
            require_non_empty(method, "selector", &parsed.selector)?;
            to_value(method, backend.get_app(&parsed.selector)?)
        }
        "launchApp" => {
            let parsed: AppParams = parse_params(method, params)?;
            require_non_empty(method, "appHandle", &parsed.app_handle)?;
            to_value(method, backend.launch_app(&parsed.app_handle)?)
        }
        "activate" => {
            let parsed: AppParams = parse_params(method, params)?;
            require_non_empty(method, "appHandle", &parsed.app_handle)?;
            to_value(method, backend.activate(&parsed.app_handle)?)
        }
        "show" => {
            let parsed: ShowParams = parse_params(method, params)?;
            require_non_empty(method, "appHandle", &parsed.app_handle)?;
            to_value(
                method,
                backend.show(&parsed.app_handle, parsed.window_id.as_deref())?,
            )
        }
        "listWindows" => {
            let parsed: AppParams = parse_params(method, params)?;
            require_non_empty(method, "appHandle", &parsed.app_handle)?;
            to_value(method, backend.list_windows(&parsed.app_handle)?)
        }
        "getState" => {
            let parsed: GetStateParams = parse_params(method, params)?;
            require_non_empty(method, "appHandle", &parsed.app_handle)?;
            to_value(method, backend.get_state(&parsed)?)
        }
        "listActions" => {
            let parsed: SnapshotParams = parse_params(method, params)?;
            validate_snapshot_params(method, &parsed.snapshot_id, &parsed.element_id)?;
            to_value(method, backend.list_actions(&parsed)?)
        }
        "getActionSchema" => {
            let parsed: ActionSchemaParams = parse_params(method, params)?;
            if parsed.element_id.is_none() {
                // Global schema for the method vocabulary.
                let actions = PUBLIC_METHODS
                    .iter()
                    .map(|name| ActionDescriptor {
                        name: (*name).to_string(),
                        description: Some(format!(
                            "{} disruption level {}",
                            crate::policy::method_disruption_level(name, &json!({})).label(),
                            crate::policy::method_disruption_level(name, &json!({})).number()
                        )),
                        argument_schema: None,
                    })
                    .collect();
                return to_value(
                    method,
                    ElementActionSchema {
                        snapshot_id: parsed.snapshot_id,
                        element_id: parsed.element_id,
                        actions,
                        default_action: None,
                        role: None,
                        interfaces: None,
                        disruption_levels: DisruptionLevel::all()
                            .into_iter()
                            .map(|l| l.info())
                            .collect(),
                    },
                );
            }
            validate_snapshot_params(
                method,
                parsed.snapshot_id.as_deref().unwrap_or(""),
                parsed.element_id.as_deref().unwrap_or(""),
            )?;
            to_value(method, backend.get_action_schema(&parsed)?)
        }
        "performAction" => {
            let parsed: PerformActionParams = parse_params(method, params)?;
            validate_snapshot_params(method, &parsed.snapshot_id, &parsed.element_id)?;
            require_non_empty(method, "action", &parsed.action)?;
            to_value(method, backend.perform_action(&parsed)?)
        }
        "invoke" => {
            let parsed: SnapshotParams = parse_params(method, params)?;
            validate_snapshot_params(method, &parsed.snapshot_id, &parsed.element_id)?;
            to_value(method, backend.invoke(&parsed)?)
        }
        "setValue" => {
            let parsed: SetValueParams = parse_params(method, params)?;
            validate_snapshot_params(method, &parsed.snapshot_id, &parsed.element_id)?;
            to_value(method, backend.set_value(&parsed)?)
        }
        "selectText" => {
            let parsed: SelectTextParams = parse_params(method, params)?;
            validate_snapshot_params(method, &parsed.snapshot_id, &parsed.element_id)?;
            require_non_empty(method, "text", &parsed.text)?;
            to_value(method, backend.select_text(&parsed)?)
        }
        "toggleMouse" => {
            let parsed: ToggleMouseParams = parse_params(method, params)?;
            validate_button(&parsed.mouse_button)?;
            validate_direction(&parsed.direction)?;
            to_value(method, backend.toggle_mouse(&parsed)?)
        }
        "mouseMove" => {
            let parsed: MouseMoveParams = parse_params(method, params)?;
            validate_target(&parsed.element_id, parsed.x, parsed.y)?;
            to_value(method, backend.mouse_move(&parsed)?)
        }
        "click" => {
            let parsed: ClickParams = parse_params(method, params)?;
            validate_button(&parsed.mouse_button)?;
            validate_target(&parsed.element_id, parsed.x, parsed.y)?;
            if let Some(count) = parsed.click_count {
                if count != 1 && count != 2 {
                    return Err(CuaError::new(
                        "INVALID_PARAMS",
                        format!("click requires clickCount 1 or 2, got {count}"),
                    ));
                }
            }
            if parsed.mouse_button != "left" && parsed.click_count == Some(2) {
                return Err(CuaError::new(
                    "INVALID_PARAMS",
                    "double-click is only supported for the left mouse button",
                ));
            }
            to_value(method, backend.click(&parsed)?)
        }
        "drag" => {
            let parsed: DragParams = parse_params(method, params)?;
            validate_button(&parsed.mouse_button)?;
            if parsed.from_x.is_none()
                || parsed.from_y.is_none()
                || parsed.to_x.is_none()
                || parsed.to_y.is_none()
            {
                return Err(CuaError::new(
                    "INVALID_PARAMS",
                    "drag requires fromX, fromY, toX and toY",
                ));
            }
            to_value(method, backend.drag(&parsed)?)
        }
        "scroll" => {
            let parsed: ScrollParams = parse_params(method, params)?;
            if parsed.x.is_none() || parsed.y.is_none() {
                return Err(CuaError::new("INVALID_PARAMS", "scroll requires x and y"));
            }
            if parsed.delta_lines_x.abs() > 10 || parsed.delta_lines_y.abs() > 10 {
                return Err(CuaError::new(
                    "INVALID_PARAMS",
                    "scroll deltas must each be between -10 and 10",
                ));
            }
            if parsed.delta_lines_x == 0 && parsed.delta_lines_y == 0 {
                return Err(CuaError::new(
                    "INVALID_PARAMS",
                    "scroll requires at least one nonzero delta",
                ));
            }
            to_value(method, backend.scroll(&parsed)?)
        }
        "pressKey" => {
            let parsed: PressKeyParams = parse_params(method, params)?;
            require_non_empty(method, "key", &parsed.key)?;
            to_value(method, backend.press_key(&parsed)?)
        }
        "sendKeyEvent" => {
            let parsed: SendKeyEventParams = parse_params(method, params)?;
            require_non_empty(method, "key", &parsed.key)?;
            validate_direction(&parsed.direction)?;
            to_value(method, backend.send_key_event(&parsed)?)
        }
        "typeText" => {
            let parsed: TypeTextParams = parse_params(method, params)?;
            to_value(method, backend.type_text(&parsed)?)
        }
        "paste" => {
            let parsed: PasteParams = parse_params(method, params)?;
            if let Some(format) = &parsed.format {
                if format != "text" && format != "html" {
                    return Err(CuaError::new(
                        "INVALID_PARAMS",
                        "paste format must be text or html",
                    ));
                }
            }
            to_value(method, backend.paste(&parsed)?)
        }
        "screenshot" => {
            let parsed: ScreenshotParams = parse_params(method, params)?;
            require_non_empty(method, "windowId", &parsed.window_id)?;
            to_value(method, backend.screenshot(&parsed)?)
        }
        "permissionStatus" => {
            parse_params::<EmptyParams>(method, params)?;
            backend.permission_status()
        }
        "requestPermission" => {
            let parsed: PermissionParams = parse_params(method, params)?;
            let permission = parsed
                .permission
                .unwrap_or_else(|| "accessibility".to_string());
            backend.request_permission(&permission)
        }
        "openPermissionSettings" => {
            let parsed: PermissionParams = parse_params(method, params)?;
            let permission = parsed
                .permission
                .unwrap_or_else(|| "accessibility".to_string());
            backend.open_permission_settings(&permission)
        }
        "getHeldInputs" => {
            parse_params::<EmptyParams>(method, params)?;
            backend.get_held_inputs()
        }
        "releaseHeldInputs" | "releaseHeldKeys" | "releaseSystemButton" => {
            parse_params::<EmptyParams>(method, params)?;
            backend.release_held_inputs()
        }
        "applicationIcons" => {
            let parsed: IconsParams = parse_params(method, params)?;
            backend.application_icons(&parsed.paths)
        }
        other => Err(CuaError::new(
            "UNKNOWN_METHOD",
            format!("Unknown computer-use method {other}"),
        )),
    }
}

fn validate_snapshot_params(method: &str, snapshot_id: &str, element_id: &str) -> CuaResult<()> {
    require_non_empty(method, "snapshotId", snapshot_id)?;
    require_non_empty(method, "elementId", element_id)
}

fn validate_target(element_id: &Option<String>, x: Option<f64>, y: Option<f64>) -> CuaResult<()> {
    let has_element = element_id
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_point = x.is_some() && y.is_some();
    if has_element == has_point {
        return Err(CuaError::new(
            "INVALID_PARAMS",
            "Provide exactly one target: elementId or x/y coordinates",
        ));
    }
    if let (Some(x), Some(y)) = (x, y) {
        if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
            return Err(CuaError::new(
                "INVALID_PARAMS",
                "Coordinates must be finite nonnegative numbers",
            ));
        }
    }
    Ok(())
}

fn validate_button(button: &str) -> CuaResult<()> {
    if !matches!(button, "left" | "right" | "middle") {
        return Err(CuaError::new(
            "INVALID_PARAMS",
            format!("Unsupported mouse button {button}"),
        ));
    }
    Ok(())
}

fn validate_direction(direction: &str) -> CuaResult<()> {
    if !matches!(direction, "down" | "up") {
        return Err(CuaError::new(
            "INVALID_PARAMS",
            "direction must be down or up",
        ));
    }
    Ok(())
}

/// Dispatch a raw JSONL request line. Returns the response line, or `None` for
/// an accepted control frame (cancel has no reply; single-flight helper
/// finishes the active request before reading the next line).
pub fn dispatch_line<B: CuaBackend + ?Sized>(
    backend: &mut B,
    config: &ServerConfig,
    line: &str,
) -> Option<String> {
    let incoming = parse_incoming(line);
    match incoming {
        Ok(Incoming::Cancel(_)) => None,
        Ok(Incoming::Request(request)) => {
            let id = request.id.clone();
            let response = match dispatch_request(backend, config, &request) {
                Ok(result) => Response::ok(id, result),
                Err(error) => Response::error(id, error),
            };
            Some(serde_json::to_string(&response).unwrap_or_else(|error| {
                format!(
                    "{{\"id\":\"\",\"error\":{{\"code\":\"NATIVE_PROTOCOL\",\"message\":\"{error}\"}}}}"
                )
            }))
        }
        Err(error) => Some(
            serde_json::to_string(&Response::error("", error))
                .unwrap_or_else(|_| "{\"id\":\"\",\"error\":{\"code\":\"INVALID_REQUEST\",\"message\":\"Invalid request\"}}".to_string()),
        ),
    }
}

/// Stateful JSONL server wrapper (useful for in-process transport/tests).
pub struct CuaServer<B: CuaBackend> {
    backend: B,
    config: ServerConfig,
}

impl<B: CuaBackend> CuaServer<B> {
    pub fn new(backend: B, config: ServerConfig) -> Self {
        Self { backend, config }
    }

    pub fn backend(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        dispatch_line(&mut self.backend, &self.config, line)
    }
}
