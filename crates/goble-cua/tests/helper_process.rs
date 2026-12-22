//! Verifies the separate `goble-cua-helper` process and JSONL protocol.

use std::time::Duration;

use goble_cua::client::{CuaClient, HelperConfig};
use serde_json::json;

fn expected_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

#[test]
fn helper_process_roundtrips_capabilities_permissions_and_errors() {
    let helper = env!("CARGO_BIN_EXE_goble-cua-helper");
    let config = HelperConfig {
        helper_path: helper.into(),
        allow_system_input: false,
        timeout: Duration::from_secs(30),
    };
    let mut client = CuaClient::spawn(&config).expect("spawn helper");
    let caps = client.get_capabilities().expect("capabilities");
    assert_eq!(caps["platform"], expected_platform());
    assert_eq!(caps["coordinateSpace"], "screenshot-pixels");
    assert_eq!(caps["browser"], false);
    assert_eq!(caps["disruptionLevels"].as_array().unwrap().len(), 4);

    let status = client.permission_status().expect("permission status");
    assert_eq!(status["platform"], expected_platform());
    assert!(status.get("accessibility").is_some());

    let held = client
        .request("getHeldInputs", json!({}))
        .expect("held inputs");
    assert_eq!(held["count"], 0);

    let error = client
        .request(
            "click",
            json!({"appHandle":"app-1","windowId":"1","x":10,"y":10,"useSystemPointer":true}),
        )
        .unwrap_err();
    assert_eq!(error.code, "SYSTEM_INPUT_DISABLED");

    let error = client.request("bogusMethod", json!({})).unwrap_err();
    assert_eq!(error.code, "UNKNOWN_METHOD");
}

#[cfg(unix)]
mod mock_helper {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Instant;

    fn python_available() -> bool {
        Command::new("python3")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn write_script(directory: &Path, name: &str, source: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let path = directory.join(name);
        std::fs::write(&path, source).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn process_alive(pid: u32) -> bool {
        Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    fn wait_until(mut ready: impl FnMut() -> bool, timeout: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            if ready() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    const HANG_HELPER: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
with open(__PID_PATH__, "w", encoding="utf-8") as handle:
    handle.write(str(os.getpid()))
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    request = json.loads(line)
    # Stall the single-flight helper past the client timeout before replying.
    time.sleep(30)
    json.dump({"id": request["id"], "result": {}}, sys.stdout)
    sys.stdout.write("\n")
    sys.stdout.flush()
"#;

    const GRACEFUL_HELPER: &str = r#"#!/usr/bin/env python3
import json, sys, time
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    request = json.loads(line)
    json.dump({"id": request["id"], "result": {"ok": True}}, sys.stdout)
    sys.stdout.write("\n")
    sys.stdout.flush()
# stdin EOF: release held inputs before exiting, as the real helper does.
with open(__MARKER_PATH__, "w", encoding="utf-8") as handle:
    handle.write("released")
time.sleep(0.15)
with open(__MARKER_PATH__, "a", encoding="utf-8") as handle:
    handle.write(" done")
"#;

    #[test]
    fn timeout_kills_waits_and_closes_the_helper_client() {
        if !python_available() {
            eprintln!("skipping CUA timeout test: python3 is not available");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let pid_path = dir.path().join("helper.pid");
        let source = HANG_HELPER.replace(
            "__PID_PATH__",
            &format!("{:?}", pid_path.to_string_lossy()),
        );
        let helper = write_script(dir.path(), "hang-helper.py", &source);
        let mut client = CuaClient::spawn(&HelperConfig {
            helper_path: helper,
            allow_system_input: false,
            timeout: Duration::from_millis(500),
        })
        .expect("spawn helper");
        let started = Instant::now();
        let error = client
            .request("getCapabilities", json!({}))
            .expect_err("the helper stalls past the timeout");
        assert_eq!(error.code, "NATIVE_TIMEOUT");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the timeout is enforced promptly"
        );
        assert!(
            wait_until(|| pid_path.exists(), Duration::from_secs(2)),
            "the helper wrote its pid before stalling"
        );
        let pid: u32 = std::fs::read_to_string(&pid_path)
            .unwrap()
            .trim()
            .parse()
            .expect("pid");
        assert!(
            wait_until(|| !process_alive(pid), Duration::from_secs(2)),
            "the stalled helper was killed and reaped by the timeout path"
        );
        // The client was reset: subsequent calls refuse with NATIVE_CLOSED
        // instead of blocking on a dead helper forever.
        let error = client
            .request("getCapabilities", json!({}))
            .expect_err("a timed-out helper client is closed");
        assert_eq!(error.code, "NATIVE_CLOSED");
    }

    #[test]
    fn graceful_shutdown_closes_stdin_and_waits_for_held_inputs_to_release() {
        if !python_available() {
            eprintln!("skipping CUA graceful shutdown test: python3 is not available");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("released.marker");
        let source = GRACEFUL_HELPER.replace(
            "__MARKER_PATH__",
            &format!("{:?}", marker.to_string_lossy()),
        );
        let helper = write_script(dir.path(), "graceful-helper.py", &source);
        let mut client = CuaClient::spawn(&HelperConfig {
            helper_path: helper,
            allow_system_input: false,
            timeout: Duration::from_secs(5),
        })
        .expect("spawn helper");
        let result = client
            .request("getCapabilities", json!({}))
            .expect("helper replies");
        assert_eq!(result["ok"], true);
        drop(client);
        let marker = std::fs::read_to_string(&marker).unwrap_or_default();
        assert_eq!(
            marker, "released done",
            "stdin close lets the helper release held inputs and exit before SIGKILL"
        );
    }
}
