//! Verifies the Rust macOS provider adapter against a fake Swift JSONL helper.
//! This runs on Linux too because the provider is a pure-Rust protocol adapter;
//! the real Swift/AppKit helper is built and verified on macOS by
//! `scripts/verify-macos-cua.sh`.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use goble_cua::backend::macos::MacosBackend;
use goble_cua::backend::BackendConfig;
use goble_cua::client::{CuaClient, LocalTransport};
use goble_cua::server::ServerConfig;
use serde_json::{json, Value};

fn python_available() -> bool {
    Command::new("python3")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

const FAKE_HELPER: &str = r#"#!/usr/bin/env python3
import json, os, sys
LOG_PATH = __LOG_PATH__
def log(entry):
    with open(LOG_PATH, "a", encoding="utf-8") as handle:
        handle.write(json.dumps(entry) + "\n")
log({"event": "start", "pid": os.getpid()})
def send(reply):
    sys.stdout.write(json.dumps(reply) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    request = json.loads(line)
    identifier = request["id"]
    method = request["method"]
    params = request.get("params", {})
    log({"event": "request", "method": method, "params": params, "id": identifier})
    if params.get("elementId") == "bad":
        send({"id": identifier, "error": {"code": "INVALID_ARGUMENT", "message": "bad element id"}})
        continue
    if method == "getCapabilities":
        result = {"permissions": {"accessibility": True, "screenRecording": True}, "sessionLocked": False}
    elif method == "listApps":
        result = [{"pid": 123, "name": "Fixture", "bundleId": "test.goble.fixture", "isRunning": True}]
    elif method == "findApps":
        result = [{"id": "test.goble.fixture", "displayName": "Fixture", "path": "/Applications/Fixture.app", "isRunning": True, "pid": 123}]
        if params.get("query") == "relaunch":
            send({"id": identifier, "result": result})
            log({"event": "exit"})
            sys.exit(0)
    elif method == "getApp":
        result = {
            "appHandle": "app-1", "running": True, "name": "Fixture",
            "bundleId": "test.goble.fixture", "pid": 123,
            "authorization": {
                "id": "a" * 64, "name": "Fixture",
                "executablePath": "/Applications/Fixture.app/Contents/MacOS/Fixture",
                "persistable": True,
            },
            "applicationIcon": "data:image/png;base64,AA==",
        }
    elif method == "launchApp":
        result = {"appHandle": params.get("appHandle"), "running": True, "name": "Fixture", "bundleId": "test.goble.fixture"}
    elif method == "activate":
        result = {"dispatched": True, "foregroundChanged": True}
    elif method == "show":
        result = {"dispatched": True, "windowId": "10", "foregroundChanged": False}
    elif method == "listWindows":
        result = [{
            "windowId": "10", "appName": "Fixture", "title": "Fixture Window",
            "bounds": {"x": 5.0, "y": 7.0, "width": 100.0, "height": 50.0},
            "isOnScreen": True, "onCurrentSpace": True,
        }]
    elif method == "getState":
        result = {
            "appHandle": params.get("appHandle"), "windowId": params.get("windowId"),
            "focusedWindowId": "10", "snapshotId": "snap-1",
            "tree": "AX scope=window offsets=UTF-16\n- [0] AXWindow",
            "windows": [{
                "windowId": "10", "appName": "Fixture", "title": "Fixture Window",
                "bounds": {"x": 5.0, "y": 7.0, "width": 100.0, "height": 50.0},
                "isOnScreen": True, "onCurrentSpace": True,
            }],
            "truncated": False,
        }
    elif method == "screenshot":
        result = {
            "mimeType": "image/png", "data": "iVBORw0KGgo=",
            "pixelWidth": 200, "pixelHeight": 100, "windowId": "10",
            "bounds": {"x": 5.0, "y": 7.0, "width": 100.0, "height": 50.0},
            "coordinateSpace": "window-points",
        }
    elif method == "mouseMove":
        result = {"dispatched": True, "hoverRoute": "accessibility", "systemPointerMoved": False}
    elif method == "listActions":
        result = ["AXPress", "AXShowMenu"]
    elif method in ("click", "toggleMouse", "drag", "scroll", "pressKey", "typeText", "sendKeyEvent", "paste", "performAction", "invoke", "setValue", "selectText", "releaseHeldKeys", "releaseSystemButton"):
        result = {"dispatched": True}
    elif method == "permissionStatus":
        result = {
            "platform": "darwin", "accessibility": True, "screenRecording": False,
            "helper": {"pid": 42}, "parent": {"pid": 41},
            "launchApplication": {"name": "goble-cua-helper.app", "path": "/Applications/goble-cua-helper.app", "bundleId": "com.goble.computer-use"},
        }
    elif method == "requestPermission":
        result = {"platform": "darwin", "accessibility": True, "screenRecording": False, "helper": {"pid": 42}, "parent": {"pid": 41}}
    elif method == "openPermissionSettings":
        result = {"opened": True}
    elif method == "applicationIcons":
        result = {path: "data:image/png;base64,AA==" for path in params.get("paths", [])}
    else:
        send({"id": identifier, "error": {"code": "UNSUPPORTED", "message": method}})
        continue
    send({"id": identifier, "result": result})
"#;

fn write_fake_helper(directory: &Path) -> PathBuf {
    let log = directory.join("requests.jsonl");
    let script = directory.join("fake-helper.py");
    let source = FAKE_HELPER.replace("__LOG_PATH__", &format!("{:?}", log.to_string_lossy()));
    std::fs::write(&script, source).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn client_for(helper: PathBuf, allow_system_input: bool) -> CuaClient {
    let backend = MacosBackend::with_helper_path(
        BackendConfig {
            allow_system_input,
            session_id: Some("test-session".to_string()),
        },
        helper,
    );
    CuaClient::from_transport(Box::new(LocalTransport::new(
        backend,
        ServerConfig { allow_system_input },
    )))
}

fn read_log(path: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn requests_for<'a>(entries: &'a [Value], method: &str) -> Vec<&'a Value> {
    entries
        .iter()
        .filter(|entry| entry["event"] == "request" && entry["method"].as_str() == Some(method))
        .collect()
}

#[test]
fn macos_adapter_translates_protocol_coordinates_and_held_inputs() {
    if !python_available() {
        eprintln!("skipping macOS adapter test: python3 is not available");
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let helper = write_fake_helper(temp.path());
    let log = temp.path().join("requests.jsonl");
    let mut client = client_for(helper, false);

    let caps = client.request("getCapabilities", json!({})).unwrap();
    assert_eq!(caps["platform"], "macos");
    assert_eq!(caps["permissions"]["accessibility"], true);
    assert_eq!(caps["coordinateSpace"], "screenshot-pixels");
    assert_eq!(caps["keyboard"], json!(["app"]));
    assert_eq!(caps["systemPointer"], false);
    assert_eq!(caps["systemInputAllowed"], false);
    assert_eq!(caps["disruptionLevels"].as_array().unwrap().len(), 4);
    assert!(caps["methods"]
        .as_array()
        .unwrap()
        .iter()
        .any(|method| method == "getState"));

    let status = client.request("permissionStatus", json!({})).unwrap();
    assert_eq!(status["platform"], "macos");
    assert_eq!(status["helperAvailable"], true);
    assert_eq!(status["accessibility"], true);
    assert_eq!(status["screenRecording"], false);
    assert_eq!(status["sessionLocked"], false);
    assert_eq!(
        status["launchApplication"]["bundleId"],
        "com.goble.computer-use"
    );

    let apps = client.request("listApps", json!({})).unwrap();
    assert_eq!(apps[0]["id"], "123");
    assert_eq!(apps[0]["name"], "Fixture");
    assert_eq!(apps[0]["isRunning"], true);
    let found = client.request("findApps", json!({"query": "fix"})).unwrap();
    assert_eq!(found[0]["displayName"], "Fixture");
    let app = client
        .request("getApp", json!({"selector": "Fixture"}))
        .unwrap();
    let handle = app["appHandle"].as_str().unwrap().to_string();
    assert_eq!(app["authorization"]["id"], "a".repeat(64));
    let icons = client
        .request(
            "applicationIcons",
            json!({"paths": ["/Applications/Fixture.app"]}),
        )
        .unwrap();
    assert!(icons["/Applications/Fixture.app"]
        .as_str()
        .unwrap()
        .starts_with("data:image/png"));

    let windows = client
        .request("listWindows", json!({"appHandle": handle}))
        .unwrap();
    let window_id = windows[0]["windowId"].as_str().unwrap().to_string();
    let state = client
        .request(
            "getState",
            json!({"appHandle": handle, "windowId": window_id}),
        )
        .unwrap();
    let snapshot = state["snapshotId"].as_str().unwrap().to_string();
    assert_eq!(state["windowId"], window_id);

    // Goble absolute pixel input requires a screenshot first.
    let error = client
        .request(
            "click",
            json!({"appHandle": handle, "windowId": window_id, "x": 10, "y": 10}),
        )
        .unwrap_err();
    assert_eq!(error.code, "SCREENSHOT_REQUIRED");

    // Relative thousandths map to macOS window points from the AX observation.
    let hover = client
        .request(
            "mouseMove",
            json!({
                "appHandle": handle, "windowId": window_id, "snapshotId": snapshot,
                "x": 500, "y": 500, "relative": true
            }),
        )
        .unwrap();
    assert_eq!(hover["hoverRoute"], "accessibility");
    assert_eq!(hover["systemPointerMoved"], false);

    let error = client
        .request(
            "listActions",
            json!({
                "appHandle": handle, "windowId": window_id,
                "snapshotId": "stale", "elementId": "0"
            }),
        )
        .unwrap_err();
    assert_eq!(error.code, "STALE_SNAPSHOT");

    let actions = client
        .request(
            "listActions",
            json!({
                "appHandle": handle, "windowId": window_id,
                "snapshotId": snapshot, "elementId": "0"
            }),
        )
        .unwrap();
    assert_eq!(actions[0], "AXPress");
    let schema = client
        .request(
            "getActionSchema",
            json!({
                "appHandle": handle, "windowId": window_id,
                "snapshotId": snapshot, "elementId": "0"
            }),
        )
        .unwrap();
    assert_eq!(schema["defaultAction"], "AXPress");

    let invoked = client
        .request(
            "invoke",
            json!({
                "appHandle": handle, "windowId": window_id,
                "snapshotId": snapshot, "elementId": "0"
            }),
        )
        .unwrap();
    assert_eq!(invoked["dispatched"], true);
    let performed = client
        .request(
            "performAction",
            json!({
                "appHandle": handle, "windowId": window_id, "snapshotId": snapshot,
                "elementId": "0", "action": "AXPress", "argument": {"x": 1}
            }),
        )
        .unwrap();
    assert_eq!(performed["dispatched"], true);
    let value = client
        .request(
            "setValue",
            json!({
                "appHandle": handle, "windowId": window_id, "snapshotId": snapshot,
                "elementId": "0", "value": "hello"
            }),
        )
        .unwrap();
    assert_eq!(value["dispatched"], true);
    let selected = client
        .request(
            "selectText",
            json!({
                "appHandle": handle, "windowId": window_id, "snapshotId": snapshot,
                "elementId": "0", "text": "hello", "selectionType": "text"
            }),
        )
        .unwrap();
    assert_eq!(selected["dispatched"], true);

    let error = client
        .request(
            "invoke",
            json!({
                "appHandle": handle, "windowId": window_id,
                "snapshotId": snapshot, "elementId": "bad"
            }),
        )
        .unwrap_err();
    assert_eq!(error.code, "INVALID_PARAMS");

    let shot = client
        .request(
            "screenshot",
            json!({"appHandle": handle, "windowId": window_id}),
        )
        .unwrap();
    assert_eq!(shot["coordinateSpace"], "screenshot-pixels");
    assert_eq!(shot["pixelWidth"], 200);
    assert_eq!(shot["pixelHeight"], 100);
    assert_eq!(shot["data"], "iVBORw0KGgo=");

    // 100,50 screenshot pixels on a 2x window map to 50,25 macOS window points.
    let clicked = client
        .request(
            "click",
            json!({"appHandle": handle, "windowId": window_id, "x": 100, "y": 50}),
        )
        .unwrap();
    assert_eq!(clicked["dispatched"], true);
    let dragged = client
        .request(
            "drag",
            json!({
                "appHandle": handle, "windowId": window_id,
                "fromX": 0, "fromY": 0, "toX": 100, "toY": 50
            }),
        )
        .unwrap();
    assert_eq!(dragged["dispatched"], true);
    let scrolled = client
        .request(
            "scroll",
            json!({
                "appHandle": handle, "windowId": window_id,
                "x": 100, "y": 50, "deltaLinesX": -2, "deltaLinesY": 3
            }),
        )
        .unwrap();
    assert_eq!(scrolled["dispatched"], true);

    let down = client
        .request(
            "toggleMouse",
            json!({
                "appHandle": handle, "windowId": window_id,
                "mouseButton": "left", "direction": "down"
            }),
        )
        .unwrap();
    assert_eq!(down["dispatched"], true);
    let held = client.request("getHeldInputs", json!({})).unwrap();
    assert_eq!(held["count"], 1);
    assert_eq!(held["buttons"][0], "left");

    client
        .request(
            "sendKeyEvent",
            json!({"appHandle": handle, "key": "w", "direction": "down"}),
        )
        .unwrap();
    let held = client.request("getHeldInputs", json!({})).unwrap();
    assert_eq!(held["keys"], json!(["w"]));
    let released = client.request("releaseHeldInputs", json!({})).unwrap();
    assert_eq!(released["released"], true);
    assert_eq!(released["keys"], json!(["w"]));
    let held = client.request("getHeldInputs", json!({})).unwrap();
    assert_eq!(held["count"], 0);

    let error = client
        .request(
            "typeText",
            json!({"appHandle": handle, "text": "x", "useSystemInput": true}),
        )
        .unwrap_err();
    assert_eq!(error.code, "SYSTEM_INPUT_DISABLED");

    let requested = client
        .request("requestPermission", json!({"permission": "accessibility"}))
        .unwrap();
    assert_eq!(requested["permission"], "accessibility");
    assert_eq!(requested["granted"], true);
    assert_eq!(requested["opened"], true);
    let opened = client
        .request(
            "openPermissionSettings",
            json!({"permission": "screenRecording"}),
        )
        .unwrap();
    assert_eq!(opened["opened"], true);

    let entries = read_log(&log);
    let get_state = requests_for(&entries, "getState");
    assert_eq!(get_state[0]["params"]["maxElements"], 2000);
    assert_eq!(get_state[0]["params"]["maxDepth"], 25);

    let clicks = requests_for(&entries, "click");
    let click_params = clicks[0]["params"].as_object().unwrap();
    let click_x = click_params["x"].as_f64().unwrap();
    let click_y = click_params["y"].as_f64().unwrap();
    assert!((click_x - 50.0).abs() < 0.001, "click x {click_x}");
    assert!((click_y - 25.0).abs() < 0.001, "click y {click_y}");
    assert!(!click_params.contains_key("relative"));

    let moves = requests_for(&entries, "mouseMove");
    let move_params = moves[0]["params"].as_object().unwrap();
    assert!((move_params["x"].as_f64().unwrap() - 50.0).abs() < 0.001);
    assert!((move_params["y"].as_f64().unwrap() - 25.0).abs() < 0.001);

    let keys = requests_for(&entries, "sendKeyEvent");
    let key_params = keys[0]["params"].as_object().unwrap();
    assert_eq!(key_params["runId"], "goble");
    assert!(!key_params.contains_key("windowId"));

    let releases = requests_for(&entries, "releaseHeldKeys");
    assert_eq!(releases[0]["params"]["runId"], "goble");
    let up = requests_for(&entries, "toggleMouse");
    assert!(up.iter().any(|entry| entry["params"]["direction"] == "up"));

    let permission_requests = requests_for(&entries, "requestPermission");
    let permission_params = permission_requests[0]["params"].as_object().unwrap();
    for field in [
        "instruction",
        "backLabel",
        "finderLabel",
        "unavailableMessage",
        "settingsMessage",
        "pollIntervalMs",
    ] {
        assert!(permission_params.contains_key(field), "missing {field}");
    }
}

#[test]
fn macos_adapter_relaunches_dead_helper_and_supports_system_input_opt_in() {
    if !python_available() {
        eprintln!("skipping macOS adapter test: python3 is not available");
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let helper = write_fake_helper(temp.path());
    let log = temp.path().join("requests.jsonl");
    let mut client = client_for(helper, true);

    let found = client
        .request("findApps", json!({"query": "relaunch"}))
        .unwrap();
    assert_eq!(found[0]["displayName"], "Fixture");
    std::thread::sleep(std::time::Duration::from_millis(150));
    // The next request relaunches the stale proxy without replaying anything.
    let apps = client.request("listApps", json!({})).unwrap();
    assert_eq!(apps[0]["name"], "Fixture");

    let app = client
        .request("getApp", json!({"selector": "Fixture"}))
        .unwrap();
    let handle = app["appHandle"].as_str().unwrap().to_string();
    let windows = client
        .request("listWindows", json!({"appHandle": handle}))
        .unwrap();
    let window_id = windows[0]["windowId"].as_str().unwrap().to_string();
    let state = client
        .request(
            "getState",
            json!({"appHandle": handle, "windowId": window_id}),
        )
        .unwrap();
    let snapshot = state["snapshotId"].as_str().unwrap().to_string();

    client
        .request(
            "pressKey",
            json!({
                "appHandle": handle, "windowId": window_id,
                "key": "Return", "modifiers": ["command"], "useSystemInput": true
            }),
        )
        .unwrap();
    client
        .request(
            "typeText",
            json!({
                "appHandle": handle, "windowId": window_id,
                "text": "hello", "useSystemInput": true
            }),
        )
        .unwrap();
    client
        .request(
            "sendKeyEvent",
            json!({
                "appHandle": handle, "windowId": window_id,
                "key": "d", "direction": "down", "useSystemInput": true
            }),
        )
        .unwrap();
    client
        .request(
            "sendKeyEvent",
            json!({
                "appHandle": handle, "windowId": window_id,
                "key": "d", "direction": "up", "useSystemInput": true
            }),
        )
        .unwrap();
    client
        .request(
            "paste",
            json!({"appHandle": handle, "windowId": window_id, "text": "paste"}),
        )
        .unwrap();
    let state = client
        .request(
            "getState",
            json!({"appHandle": handle, "windowId": window_id}),
        )
        .unwrap();
    let _snapshot = state["snapshotId"].as_str().unwrap().to_string();
    let clicked = client
        .request(
            "click",
            json!({
                "appHandle": handle, "windowId": window_id, "snapshotId": snapshot,
                "elementId": "0", "useSystemPointer": true
            }),
        )
        .unwrap();
    assert_eq!(clicked["dispatched"], true);

    let entries = read_log(&log);
    let starts = entries
        .iter()
        .filter(|entry| entry["event"] == "start")
        .count();
    assert!(starts >= 2, "helper was not relaunched: {starts} starts");

    for method in ["pressKey", "typeText", "sendKeyEvent"] {
        let request = requests_for(&entries, method);
        let params = request[0]["params"].as_object().unwrap();
        assert_eq!(params["useSystemInput"], true, "{method}");
        assert!(
            !params.contains_key("windowId"),
            "{method} forwarded windowId to Swift helper"
        );
    }
    let paste = requests_for(&entries, "paste");
    assert!(!paste[0]["params"]
        .as_object()
        .unwrap()
        .contains_key("windowId"));
    let clicks = requests_for(&entries, "click");
    assert_eq!(clicks[0]["params"]["useSystemPointer"], true);
}

#[test]
fn macos_adapter_reports_offline_capabilities_without_helper() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing-helper");
    let mut client = client_for(missing, false);
    let caps = client.request("getCapabilities", json!({})).unwrap();
    assert_eq!(caps["platform"], "macos");
    assert_eq!(caps["permissions"]["accessibility"], false);
    assert_eq!(caps["permissions"]["screenRecording"], false);
    assert!(caps["platformStatus"]
        .as_str()
        .unwrap()
        .contains("unavailable"));
    let status = client.request("permissionStatus", json!({})).unwrap();
    assert_eq!(status["platform"], "macos");
    assert_eq!(status["helperAvailable"], false);
    let held = client.request("getHeldInputs", json!({})).unwrap();
    assert_eq!(held["count"], 0);
    let error = client.request("listApps", json!({})).unwrap_err();
    assert_eq!(error.code, "HELPER_UNAVAILABLE");
}
