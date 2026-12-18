//! Opt-in live Windows desktop smoke test against the private WinForms fixture.
//!
//! It never touches existing documents or applications. Enable on an unlocked,
//! interactive Windows desktop (Windows CI with a desktop or a local Windows VM):
//!
//! ```powershell
//! $env:GOBLE_CUA_WINDOWS_DESKTOP_TEST = '1'
//! $env:GOBLE_CUA_WINDOWS_FIXTURE = '<repo>\target\release\goble-cua-desktop-fixture.exe'
//! cargo test -p goble-cua --release --test windows_smoke -- --nocapture
//! ```
#![cfg(target_os = "windows")]

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use goble_cua::client::{CuaClient, HelperConfig};
use serde_json::{json, Value};

fn fixture_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("GOBLE_CUA_WINDOWS_FIXTURE") {
        let path = PathBuf::from(explicit);
        if path.exists() {
            return Some(path);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut directory = exe.parent();
        for _ in 0..4 {
            let Some(dir) = directory else { break };
            let candidate = dir.join("goble-cua-desktop-fixture.exe");
            if candidate.exists() {
                return Some(candidate);
            }
            directory = dir.parent();
        }
    }
    None
}

struct Fixture {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Fixture {
    fn spawn(path: &PathBuf) -> Fixture {
        let mut child = Command::new(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn Windows desktop fixture");
        let stdin = child.stdin.take().expect("fixture stdin");
        let stdout = child.stdout.take().expect("fixture stdout");
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) if !line.trim().is_empty() => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        });
        Fixture {
            child,
            stdin: Some(stdin),
            lines: receiver,
        }
    }

    fn read_timeout(&self, timeout: Duration) -> Value {
        let line = self
            .lines
            .recv_timeout(timeout)
            .expect("fixture reply timed out");
        serde_json::from_str(&line).expect("fixture JSON reply")
    }

    fn command(&mut self, command: &str) -> Value {
        let stdin = self.stdin.as_mut().expect("fixture stdin open");
        writeln!(stdin, "{command}").expect("write fixture command");
        stdin.flush().expect("flush fixture command");
        self.read_timeout(Duration::from_secs(10))
    }

    fn close(mut self) {
        let _ = self.command("release-input");
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "close");
            let _ = stdin.flush();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn element_id(tree: &str, needle: &str) -> String {
    let line = tree
        .lines()
        .find(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("missing UIA row for {needle} in tree:\n{tree}"));
    let start = line.find('[').expect("element id opening bracket") + 1;
    let end = line[start..]
        .find(']')
        .map(|offset| start + offset)
        .expect("element id closing bracket");
    line[start..end].to_string()
}

fn cursor(state: &Value) -> (i64, i64) {
    (
        state["cursor"]["x"].as_i64().unwrap_or(-1),
        state["cursor"]["y"].as_i64().unwrap_or(-1),
    )
}

#[test]
fn windows_desktop_fixture_smoke() {
    if std::env::var("GOBLE_CUA_WINDOWS_DESKTOP_TEST").as_deref() != Ok("1") {
        eprintln!("skipping live Windows desktop smoke: set GOBLE_CUA_WINDOWS_DESKTOP_TEST=1 on an unlocked desktop");
        return;
    }
    let Some(fixture_path) = fixture_path() else {
        eprintln!("skipping live Windows desktop smoke: goble-cua-desktop-fixture.exe not found");
        return;
    };
    let mut fixture = Fixture::spawn(&fixture_path);
    let initial = fixture.read_timeout(Duration::from_secs(15));
    let window_id = initial["state"]["window"]
        .as_str()
        .expect("fixture window id")
        .to_string();
    let baseline_clicks = initial["state"]["clicks"].as_i64().unwrap_or(0);
    let baseline_cursor = cursor(&initial["state"]);

    let helper = PathBuf::from(env!("CARGO_BIN_EXE_goble-cua-helper"));
    let mut client = CuaClient::spawn(&HelperConfig {
        helper_path: helper,
        allow_system_input: false,
        timeout: Duration::from_secs(60),
    })
    .expect("spawn goble-cua-helper");
    let capabilities = client.get_capabilities().expect("getCapabilities");
    assert_eq!(capabilities["platform"], "windows");
    assert_eq!(capabilities["coordinateSpace"], "screenshot-pixels");
    assert_eq!(
        capabilities["disruptionLevels"].as_array().unwrap().len(),
        4
    );
    if capabilities["sessionLocked"].as_bool() == Some(true) {
        eprintln!("skipping live Windows desktop smoke: session is locked");
        fixture.close();
        return;
    }
    let status = client.permission_status().expect("permissionStatus");
    assert_eq!(status["platform"], "windows");
    assert!(status["helperAvailable"].as_bool().unwrap_or(true));
    assert_eq!(
        client
            .request("getHeldInputs", json!({}))
            .expect("getHeldInputs")["count"],
        0
    );

    let app_path = std::fs::canonicalize(&fixture_path)
        .unwrap_or_else(|_| fixture_path.clone())
        .display()
        .to_string();
    let app = client
        .request("getApp", json!({ "selector": app_path }))
        .expect("getApp fixture");
    let app_handle = app["appHandle"].as_str().expect("appHandle").to_string();
    assert_eq!(app["authorization"]["persistable"], true);
    assert_eq!(
        app["authorization"]["id"]
            .as_str()
            .unwrap_or_default()
            .len(),
        64
    );
    assert_eq!(
        app["authorization"]["executablePath"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase(),
        app_path.to_lowercase()
    );
    let windows = client
        .request("listWindows", json!({ "appHandle": app_handle }))
        .expect("listWindows");
    assert!(
        windows
            .as_array()
            .unwrap()
            .iter()
            .any(|window| window["windowId"] == window_id),
        "fixture window missing from listWindows: {windows}"
    );

    let state = client
        .request(
            "getState",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "maxElements": 200,
                "maxDepth": 20,
                "details": true
            }),
        )
        .expect("getState");
    let tree = state["tree"].as_str().expect("tree");
    assert!(tree.contains("CUA test text"), "{tree}");
    let snapshot_id = state["snapshotId"]
        .as_str()
        .expect("snapshotId")
        .to_string();
    let button_id = element_id(tree, "Record click");

    if capabilities["permissions"]["screenRecording"] == true {
        let shot = client
            .request(
                "screenshot",
                json!({ "appHandle": app_handle, "windowId": window_id }),
            )
            .expect("screenshot");
        assert_eq!(shot["mimeType"], "image/png");
        assert!(!shot["data"].as_str().unwrap_or_default().is_empty());
        assert!(shot["pixelWidth"].as_u64().unwrap_or(0) > 0);
    }

    // Background click (default level 4) must not move the cursor and must
    // reach the fixture button without requiring system pointer input.
    let clicked = client
        .request(
            "click",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "snapshotId": snapshot_id,
                "elementId": button_id
            }),
        )
        .expect("background click");
    assert_eq!(clicked["dispatched"], true);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut clicks = baseline_clicks;
    while Instant::now() < deadline {
        let inspected = fixture.command("inspect");
        clicks = inspected["clicks"].as_i64().unwrap_or(0);
        assert_eq!(
            cursor(&inspected),
            baseline_cursor,
            "background click moved the cursor"
        );
        if clicks > baseline_clicks {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        clicks > baseline_clicks,
        "background click did not reach fixture button"
    );

    // Background typing into the focused fixture editor, still without moving
    // the cursor. The fixture focus command only gives the editor keyboard
    // focus inside its own window; input itself is background window messages.
    let focused = fixture.command("focus");
    assert_eq!(focused["window"], window_id);
    let typed = client
        .request(
            "typeText",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "text": "goble background 文本"
            }),
        )
        .expect("background typeText");
    assert_eq!(typed["dispatched"], true);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut inserted = false;
    while Instant::now() < deadline {
        let inspected = fixture.command("inspect");
        assert_eq!(
            cursor(&inspected),
            baseline_cursor,
            "background typing moved the cursor"
        );
        if inspected["text"]
            .as_str()
            .unwrap_or_default()
            .contains("goble background")
        {
            inserted = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(inserted, "background typeText did not reach fixture editor");

    // Relative hover after AX observation uses the non-system route.
    let hover = client
        .request(
            "mouseMove",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "snapshotId": snapshot_id,
                "x": 500,
                "y": 500,
                "relative": true
            }),
        )
        .expect("relative background hover");
    assert_eq!(hover["hoverRoute"], "accessibility");
    assert_eq!(hover["systemPointerMoved"], false);
    let inspected = fixture.command("inspect");
    assert_eq!(
        cursor(&inspected),
        baseline_cursor,
        "background hover moved the cursor"
    );

    // Scroll and drag dispatch through window messages (no cursor movement).
    let scrolled = client
        .request(
            "scroll",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "x": 100,
                "y": 80,
                "deltaLinesY": -1
            }),
        )
        .expect("background scroll");
    assert_eq!(scrolled["dispatched"], true);
    let dragged = client
        .request(
            "drag",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "fromX": 30,
                "fromY": 40,
                "toX": 90,
                "toY": 40,
                "durationMs": 120,
                "steps": 6
            }),
        )
        .expect("background drag");
    assert_eq!(dragged["dispatched"], true);
    let inspected = fixture.command("inspect");
    assert_eq!(
        cursor(&inspected),
        baseline_cursor,
        "background scroll/drag moved the cursor"
    );

    // Held input tracking and release for a background key event.
    let key_down = client
        .request(
            "sendKeyEvent",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "key": "a",
                "direction": "down"
            }),
        )
        .expect("background key down");
    assert_eq!(key_down["dispatched"], true);
    let held = client
        .request("getHeldInputs", json!({}))
        .expect("getHeldInputs after down");
    assert!(
        held["keys"]
            .as_array()
            .unwrap()
            .iter()
            .any(|key| key == "a"),
        "held key missing: {held}"
    );
    let released = client
        .request("releaseHeldInputs", json!({}))
        .expect("releaseHeldInputs");
    assert_eq!(released["released"], true);
    assert_eq!(
        client
            .request("getHeldInputs", json!({}))
            .expect("getHeldInputs after release")["count"],
        0
    );

    // Level-1 system input stays gated while the helper lacks
    // --allow-system-input (and the host would also require explicit policy).
    let error = client
        .request(
            "click",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "x": 10,
                "y": 10,
                "useSystemPointer": true
            }),
        )
        .unwrap_err();
    assert_eq!(error.code, "SYSTEM_INPUT_DISABLED");
    let error = client
        .request(
            "typeText",
            json!({
                "appHandle": app_handle,
                "windowId": window_id,
                "text": "x",
                "useSystemInput": true
            }),
        )
        .unwrap_err();
    assert_eq!(error.code, "SYSTEM_INPUT_DISABLED");

    drop(client);
    fixture.close();
}
