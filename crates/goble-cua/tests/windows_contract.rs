//! Common (platform-independent) contract tests for the Windows backend:
//! AUMID/executable consent identities, session/remembered grants and
//! revocation, helper result shapes, parameter wire shapes, and the
//! background-first four-level disruption policy. These run on Linux CI and
//! verify everything except the Windows-only UIA process itself.

use goble_cua::consent::{
    app_identity_id, AppIdentity, ConsentDecision, ConsentMode, ConsentStore,
};
use goble_cua::policy::{method_disruption_level, CuaPolicy, DisruptionLevel};
use goble_cua::protocol::{
    AppAuthorization, AppResult, ClickParams, DragParams, GetStateParams, PasteParams,
    PressKeyParams, SendKeyEventParams, TypeTextParams,
};
use serde_json::json;

fn windows_aumid_identity(aumid: &str, name: &str) -> AppIdentity {
    AppIdentity {
        id: app_identity_id("windows:aumid", aumid),
        name: name.into(),
        executable_path: None,
        persistable: true,
    }
}

fn windows_exe_identity(path: &str, name: &str) -> AppIdentity {
    AppIdentity {
        id: app_identity_id("windows:exe", path),
        name: name.into(),
        executable_path: Some(path.into()),
        persistable: true,
    }
}

#[test]
fn windows_aumid_and_executable_identity_hashes_match_the_helper_scheme() {
    let aumid = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
    assert_eq!(
        app_identity_id("windows:aumid", aumid),
        "97baf171aaa4744ff66875fa7ed6efa6433269bc739f485a5a30b0028741f8b7"
    );
    let exe = r"C:\Windows\System32\notepad.exe";
    assert_eq!(
        app_identity_id("windows:exe", exe),
        "f292d08af4a4b16c2f3bdcb3878c7bde5b7abea77a93cce4d19adad7b4b7ed10"
    );
    // AUMID and executable attributes never collide even for identical text.
    assert_ne!(
        app_identity_id("windows:aumid", "same"),
        app_identity_id("windows:exe", "same")
    );
}

#[test]
fn windows_identity_remembered_session_grants_and_revocation_persist() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cua-consent.json");
    let store = ConsentStore::new(&path);
    let aumid = windows_aumid_identity(
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        "Calculator",
    );

    // ask mode refuses until a grant is recorded.
    let error = store
        .authorize(ConsentMode::Ask, &aumid, "chat-a")
        .unwrap_err();
    assert_eq!(error.code, "APP_APPROVAL_REQUIRED");

    // Session grant is remembered for one conversation only.
    store.grant_session(&aumid, "chat-a").unwrap();
    assert_eq!(
        store.check(&aumid, "chat-a").unwrap(),
        ConsentDecision::Allow
    );
    assert_eq!(store.check(&aumid, "chat-b").unwrap(), ConsentDecision::Ask);

    // Always grant is remembered across conversations and processes.
    store.grant_always(&aumid, "chat-b").unwrap();
    let reopened = ConsentStore::new(&path);
    assert_eq!(
        reopened.check(&aumid, "chat-c").unwrap(),
        ConsentDecision::Allow
    );
    let status = reopened.status().unwrap();
    assert!(status
        .allowed_apps
        .iter()
        .any(|identity| identity.id == aumid.id && identity.name == "Calculator"));
    assert!(status.persistent_available);

    // Revocation invalidates old handles and forces re-approval.
    reopened.revoke(&aumid.id).unwrap();
    let error = reopened
        .require_access(ConsentMode::Always, &aumid, "chat-a")
        .unwrap_err();
    assert_eq!(error.code, "APP_ACCESS_REVOKED");
    reopened.retry_approval(&aumid.id).unwrap();
    assert_eq!(
        reopened.check(&aumid, "chat-a").unwrap(),
        ConsentDecision::Ask
    );

    // Executable-path attributes use a distinct durable identity.
    let exe = windows_exe_identity(r"C:\Windows\System32\notepad.exe", "notepad");
    reopened
        .authorize(ConsentMode::Always, &exe, "chat-a")
        .unwrap();
    assert_eq!(
        reopened.check(&exe, "chat-x").unwrap(),
        ConsentDecision::Allow
    );
    assert_eq!(
        reopened.check(&aumid, "chat-a").unwrap(),
        ConsentDecision::Ask
    );
}

#[test]
fn windows_helper_authorization_and_app_result_shapes_deserialize() {
    let value = json!({
        "appHandle": "abc123",
        "name": "Calculator",
        "running": true,
        "authorization": {
            "id": app_identity_id("windows:aumid", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            "name": "Calculator",
            "executablePath": null,
            "persistable": true
        }
    });
    let result: AppResult = serde_json::from_value(value).unwrap();
    assert!(result.running);
    assert_eq!(result.authorization.name, "Calculator");
    assert_eq!(result.authorization.executable_path, None);
    assert!(result.authorization.persistable);
    assert_eq!(
        result.authorization.id,
        app_identity_id(
            "windows:aumid",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        )
    );
    let auth: AppAuthorization = serde_json::from_value(json!({
        "id": "0123456789abcdef",
        "name": "notepad",
        "executablePath": "C:\\Windows\\System32\\notepad.exe",
        "persistable": true
    }))
    .unwrap();
    let identity = AppIdentity::from_authorization(&auth);
    assert_eq!(
        identity.executable_path.as_deref(),
        Some("C:\\Windows\\System32\\notepad.exe")
    );
}

#[test]
fn goble_windows_requests_serialize_with_camel_case_fields_and_optional_flags() {
    let state = GetStateParams {
        app_handle: "app".into(),
        window_id: Some("12345".into()),
        traversal: Default::default(),
    };
    let value = serde_json::to_value(&state).unwrap();
    assert_eq!(value["appHandle"], "app");
    assert_eq!(value["windowId"], "12345");

    let click = ClickParams {
        app_handle: "app".into(),
        window_id: Some("12345".into()),
        snapshot_id: None,
        element_id: None,
        x: Some(12.0),
        y: Some(34.0),
        relative: Some(false),
        mouse_button: "left".into(),
        click_count: Some(1),
        modifiers: vec!["ctrl".into()],
        hold_ms: None,
        use_system_pointer: Some(false),
    };
    let value = serde_json::to_value(&click).unwrap();
    assert_eq!(value["appHandle"], "app");
    assert_eq!(value["windowId"], "12345");
    assert_eq!(value["mouseButton"], "left");
    assert_eq!(value["useSystemPointer"], false);
    assert_eq!(value["modifiers"], json!(["ctrl"]));

    let drag = DragParams {
        app_handle: "app".into(),
        window_id: None,
        snapshot_id: None,
        from_x: Some(1.0),
        from_y: Some(2.0),
        to_x: Some(3.0),
        to_y: Some(4.0),
        relative: None,
        mouse_button: "left".into(),
        modifiers: vec![],
        duration_ms: Some(400),
        steps: Some(20),
        use_system_pointer: None,
    };
    let value = serde_json::to_value(&drag).unwrap();
    assert_eq!(value["fromX"], 1.0);
    assert_eq!(value["toY"], 4.0);
    assert_eq!(value["durationMs"], 400);
    assert_eq!(value["steps"], 20);

    let paste = PasteParams {
        app_handle: "app".into(),
        window_id: None,
        text: "hello".into(),
        format: Some("text".into()),
        use_system_input: Some(false),
        max_clipboard_bytes: Some(4096),
        paste_read_timeout_ms: Some(1000),
        max_elements: None,
        max_depth: None,
    };
    let value = serde_json::to_value(&paste).unwrap();
    assert_eq!(value["maxClipboardBytes"], 4096);
    assert_eq!(value["format"], "text");

    let press = PressKeyParams {
        app_handle: "app".into(),
        window_id: None,
        key: "c".into(),
        modifiers: vec!["ctrl".into()],
        use_system_input: Some(false),
    };
    let value = serde_json::to_value(&press).unwrap();
    assert_eq!(value["useSystemInput"], false);

    let key_event = SendKeyEventParams {
        app_handle: "app".into(),
        window_id: None,
        key: "a".into(),
        direction: "down".into(),
        run_id: None,
        use_system_input: Some(true),
    };
    let value = serde_json::to_value(&key_event).unwrap();
    assert_eq!(value["useSystemInput"], true);

    let text = TypeTextParams {
        app_handle: "app".into(),
        window_id: None,
        text: "你好".into(),
        use_system_input: None,
    };
    let value = serde_json::to_value(&text).unwrap();
    assert_eq!(value["text"], "你好");
}

#[test]
fn windows_background_first_policy_and_four_disruption_levels() {
    assert_eq!(
        method_disruption_level("click", &json!({})),
        DisruptionLevel::Background
    );
    assert_eq!(
        method_disruption_level("typeText", &json!({})),
        DisruptionLevel::Background
    );
    assert_eq!(
        method_disruption_level("pressKey", &json!({})),
        DisruptionLevel::Background
    );
    assert_eq!(
        method_disruption_level("drag", &json!({})),
        DisruptionLevel::Background
    );
    assert_eq!(
        method_disruption_level("scroll", &json!({})),
        DisruptionLevel::Background
    );
    assert_eq!(
        method_disruption_level("toggleMouse", &json!({})),
        DisruptionLevel::Background
    );
    assert_eq!(
        method_disruption_level("activate", &json!({})),
        DisruptionLevel::ForegroundActivation
    );
    assert_eq!(
        method_disruption_level("show", &json!({})),
        DisruptionLevel::WindowRestore
    );
    assert_eq!(
        method_disruption_level("click", &json!({"useSystemPointer": true})),
        DisruptionLevel::SystemInput
    );
    assert_eq!(
        method_disruption_level("sendKeyEvent", &json!({"useSystemInput": true})),
        DisruptionLevel::SystemInput
    );
    assert_eq!(
        method_disruption_level("scroll", &json!({"useSystemPointer": true})),
        DisruptionLevel::SystemInput
    );
    assert_eq!(
        method_disruption_level("paste", &json!({"useSystemInput": true})),
        DisruptionLevel::SystemInput
    );

    let defaults = CuaPolicy {
        enabled: true,
        ..CuaPolicy::default()
    };
    // Background-first paths are allowed without system-input approval.
    assert!(defaults
        .authorize_operation("click", &json!({}), false)
        .is_ok());
    let error = defaults
        .authorize_operation("typeText", &json!({"useSystemInput": true}), false)
        .unwrap_err();
    assert_eq!(error.code, "SYSTEM_INPUT_DISABLED");
    let approved = CuaPolicy {
        enabled: true,
        allow_system_input: true,
        ..CuaPolicy::default()
    };
    assert!(approved
        .authorize_operation("typeText", &json!({"useSystemInput": true}), false)
        .is_ok());
    let error = approved
        .authorize_operation("typeText", &json!({"useSystemInput": true}), true)
        .unwrap_err();
    assert_eq!(error.code, "SUBAGENT_SYSTEM_INPUT_FORBIDDEN");
}
