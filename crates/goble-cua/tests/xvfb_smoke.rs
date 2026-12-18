//! Headless X11 backend smoke test. Runs under Xvfb when available (CI/remote
//! has xvfb + x11-utils); skips cleanly when no X server can be started.
#![cfg(target_os = "linux")]

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc as StdArc;
use std::thread;
use std::time::Duration;

use goble_cua::backend::{BackendConfig, PlatformBackend};
use goble_cua::client::CuaClient;
use serde_json::json;

fn find_xvfb() -> Option<String> {
    for candidate in ["Xvfb", "/usr/bin/Xvfb"] {
        if Command::new(candidate)
            .arg("-help")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
        {
            return Some(candidate.to_string());
        }
    }
    None
}

struct XvfbGuard(std::process::Child, #[allow(dead_code)] u32);
impl Drop for XvfbGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn xvfb_window_discovery_screenshot_and_background_input() {
    let existing = std::env::var("DISPLAY").ok().filter(|d| !d.is_empty());
    let guard = if existing.is_some() {
        None
    } else {
        let Some(xvfb) = find_xvfb() else {
            eprintln!("skipping Xvfb smoke: Xvfb is not installed and DISPLAY is unset");
            return;
        };
        let display_num = 90 + (std::process::id() % 100) as u32;
        let child = Command::new(xvfb)
            .args(["-screen", "0", "640x480x24", "-nolisten", "tcp"])
            .arg(format!(":{display_num}"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn Xvfb");
        std::env::set_var("DISPLAY", format!(":{display_num}"));
        // Wait for the X socket to appear.
        for _ in 0..100 {
            if std::path::Path::new(&format!("/tmp/.X11-unix/X{display_num}")).exists() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        Some(XvfbGuard(child, display_num))
    };

    // Create a real client window with WM_CLASS/title on the X server.
    let (window_id, pressed) = create_test_window();
    thread::sleep(Duration::from_millis(50));

    let backend = PlatformBackend::new(BackendConfig {
        allow_system_input: false,
        session_id: None,
    });
    let mut client = CuaClient::from_transport(Box::new(goble_cua::client::LocalTransport::new(
        backend,
        goble_cua::server::ServerConfig {
            allow_system_input: false,
        },
    )));
    let caps = client.get_capabilities().unwrap();
    assert_eq!(caps["platform"], "linux");
    assert_eq!(caps["permissions"]["screenRecording"], true);

    let apps = client.request("listApps", json!({})).unwrap();
    assert!(!apps.as_array().unwrap().is_empty(), "apps: {apps}");
    let app = client
        .request("getApp", json!({"selector": "GobleSmoke"}))
        .unwrap();
    let handle = app["appHandle"].as_str().unwrap().to_string();
    let windows = client
        .request("listWindows", json!({"appHandle": handle}))
        .unwrap();
    let window_list = windows.as_array().unwrap();
    assert!(!window_list.is_empty(), "windows: {windows}");
    let window_id_str = window_list[0]["windowId"].as_str().unwrap().to_string();
    assert_eq!(window_id_str, window_id.to_string());

    let state = client
        .request(
            "getState",
            json!({"appHandle": handle, "windowId": window_id_str}),
        )
        .unwrap();
    assert_eq!(state["windows"].as_array().unwrap().len(), 1);
    assert!(state["snapshotId"].as_str().unwrap().starts_with("s-"));

    let shot = client
        .request(
            "screenshot",
            json!({"appHandle": handle, "windowId": window_id_str}),
        )
        .unwrap();
    assert_eq!(shot["mimeType"], "image/png");
    assert_eq!(shot["pixelWidth"], 120);
    assert_eq!(shot["pixelHeight"], 80);
    assert!(!shot["data"].as_str().unwrap().is_empty());

    // Background click: coordinates use screenshot pixels after capture.
    let click = client
        .request(
            "click",
            json!({"appHandle": handle, "windowId": window_id_str, "x": 20, "y": 20}),
        )
        .unwrap();
    assert_eq!(click["dispatched"], true);
    // The window must have received the button press via XSendEvent.
    for _ in 0..50 {
        if pressed.load(Ordering::SeqCst) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        pressed.load(Ordering::SeqCst),
        "test window did not receive background click"
    );

    // Relative coordinates work after the AX observation (getState).
    let hover = client
        .request(
            "mouseMove",
            json!({"appHandle": handle, "windowId": window_id_str, "snapshotId": state["snapshotId"], "x": 500, "y": 500, "relative": true}),
        )
        .unwrap();
    assert_eq!(hover["hoverRoute"], "accessibility");
    assert_eq!(hover["systemPointerMoved"], false);

    // System pointer request is rejected while system input is disabled.
    let err = client
        .request(
            "mouseMove",
            json!({"appHandle": handle, "windowId": window_id_str, "x": 10, "y": 10, "useSystemPointer": true}),
        )
        .unwrap_err();
    assert_eq!(err.code, "SYSTEM_INPUT_DISABLED");

    drop(client);
    let _ = std::env::var("DISPLAY");
    drop(guard);
}

fn create_test_window() -> (u32, StdArc<AtomicBool>) {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::*;
    use x11rb::protocol::Event;
    use x11rb::wrapper::ConnectionExt as _;
    let (conn, screen_num) = x11rb::rust_connection::RustConnection::connect(None).unwrap();
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    let win = conn.generate_id().unwrap();
    let aux = CreateWindowAux::new()
        .background_pixel(0x0044aa)
        .event_mask(
            EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::EXPOSURE
                | EventMask::STRUCTURE_NOTIFY,
        );
    conn.create_window(
        0,
        win,
        root,
        10,
        10,
        120,
        80,
        0,
        WindowClass::INPUT_OUTPUT,
        screen.root_visual,
        &aux,
    )
    .unwrap();
    let wm_class = conn
        .intern_atom(false, b"WM_CLASS")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let wm_name = conn
        .intern_atom(false, b"WM_NAME")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let net_wm_pid = conn
        .intern_atom(false, b"_NET_WM_PID")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let class_data = b"goblesmoke\0GobleSmoke\0";
    conn.change_property8(
        PropMode::REPLACE,
        win,
        wm_class,
        AtomEnum::STRING,
        class_data,
    )
    .unwrap();
    conn.change_property8(
        PropMode::REPLACE,
        win,
        wm_name,
        AtomEnum::STRING,
        b"Goble Smoke Window",
    )
    .unwrap();
    let pid = std::process::id();
    conn.change_property32(
        PropMode::REPLACE,
        win,
        net_wm_pid,
        AtomEnum::CARDINAL,
        &[pid],
    )
    .unwrap();
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    // Keep the connection alive only long enough to confirm the window exists,
    // then hand the window ID to the backend's independent connection.
    thread::sleep(Duration::from_millis(30));
    // Close our connection: the window is destroyed when its creator exits, so
    // instead keep a thread alive owning the connection for the test duration.
    // Simpler: store the connection in a leaked thread that sleeps.
    let received = StdArc::new(AtomicBool::new(false));
    let flag = StdArc::clone(&received);
    std::thread::spawn(move || {
        let conn = conn;
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(25) {
            while let Ok(Some(event)) = conn.poll_for_event() {
                if let Event::ButtonPress(_) = event {
                    flag.store(true, Ordering::SeqCst);
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    });
    (win, received)
}
