use goble_cua::backend::{BackendConfig, PlatformBackend};
use goble_cua::client::{CuaClient, LocalTransport};
use goble_cua::consent::{
    app_identity_id, AppIdentity, ConsentDecision, ConsentMode, ConsentStore,
};
use goble_cua::policy::{method_disruption_level, CuaPolicy, DisruptionLevel};
use goble_cua::protocol::{
    CapabilitiesResult, Request, Response, NATIVE_ONLY_METHODS, PUBLIC_METHODS,
};
use goble_cua::server::{parse_incoming, Incoming, ServerConfig};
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
fn protocol_request_response_and_error_roundtrip() {
    let request = Request {
        id: "req-1".into(),
        method: "getState".into(),
        params: json!({"appHandle": "app-1", "maxElements": 100}),
    };
    let line = serde_json::to_string(&request).unwrap();
    let parsed = parse_incoming(&line).unwrap();
    match parsed {
        Incoming::Request(parsed) => {
            assert_eq!(parsed.id, "req-1");
            assert_eq!(parsed.method, "getState");
            assert_eq!(parsed.params["maxElements"], 100);
        }
        _ => panic!("expected request"),
    }
    let ok = Response::ok("req-1", json!({"dispatched": true}));
    let decoded: Response = serde_json::from_str(&serde_json::to_string(&ok).unwrap()).unwrap();
    assert!(decoded.error.is_none());
    assert_eq!(decoded.result.unwrap()["dispatched"], true);

    let err = Response::error(
        "req-2",
        goble_cua::CuaError::new("STALE_SNAPSHOT", "read fresh state"),
    );
    let decoded: Response = serde_json::from_str(&serde_json::to_string(&err).unwrap()).unwrap();
    assert_eq!(decoded.id, "req-2");
    assert_eq!(decoded.error.unwrap().code, "STALE_SNAPSHOT");
}

#[test]
fn protocol_rejects_bad_envelopes_and_accepts_cancel_controls() {
    assert!(parse_incoming(r#"{"id":"1","method":"listApps","params":{}}"#).is_ok());
    assert!(parse_incoming(r#"{"id":"1","method":"listApps","params":{},"extra":1}"#).is_err());
    assert!(parse_incoming(r#"{"id":"","method":"listApps","params":{}}"#).is_err());
    assert!(parse_incoming(r#"{"id":"1","method":"listApps","params":[]}"#).is_err());
    match parse_incoming(r#"{"type":"cancel","id":"1"}"#).unwrap() {
        Incoming::Cancel(frame) => assert_eq!(frame.id, "1"),
        _ => panic!("expected cancel frame"),
    }
}

#[test]
fn vocabulary_contains_every_required_operation_and_four_levels() {
    let required = [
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
    for method in required {
        assert!(
            PUBLIC_METHODS.contains(&method),
            "missing public method {method}"
        );
    }
    for method in [
        "permissionStatus",
        "requestPermission",
        "openPermissionSettings",
        "getHeldInputs",
        "releaseHeldInputs",
    ] {
        assert!(
            NATIVE_ONLY_METHODS.contains(&method),
            "missing native method {method}"
        );
    }
    assert_eq!(
        method_disruption_level("invoke", &json!({})),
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
        method_disruption_level("mouseMove", &json!({"useSystemPointer": true})),
        DisruptionLevel::SystemInput
    );
    let levels: Vec<u8> = DisruptionLevel::all()
        .iter()
        .map(|level| level.number())
        .collect();
    assert_eq!(levels, vec![1, 2, 3, 4]);
}

#[test]
fn system_input_is_disabled_by_default_and_subagents_cannot_use_it() {
    let policy = CuaPolicy {
        enabled: true,
        ..CuaPolicy::default()
    };
    assert!(policy
        .authorize_operation("click", &json!({}), false)
        .is_ok());
    let error = policy
        .authorize_operation("mouseMove", &json!({"useSystemPointer": true}), false)
        .unwrap_err();
    assert_eq!(error.code, "SYSTEM_INPUT_DISABLED");

    let allowed = CuaPolicy {
        enabled: true,
        allow_system_input: true,
        ..CuaPolicy::default()
    };
    assert!(allowed
        .authorize_operation("mouseMove", &json!({"useSystemPointer": true}), false)
        .is_ok());
    let error = allowed
        .authorize_operation("mouseMove", &json!({"useSystemPointer": true}), true)
        .unwrap_err();
    assert_eq!(error.code, "SUBAGENT_SYSTEM_INPUT_FORBIDDEN");

    let disabled = CuaPolicy::default();
    assert_eq!(
        disabled
            .authorize_operation("listApps", &json!({}), false)
            .unwrap_err()
            .code,
        "CUA_DISABLED"
    );
}

#[test]
fn helper_server_gates_system_input_before_dispatch() {
    let backend = PlatformBackend::new(BackendConfig {
        allow_system_input: false,
        session_id: None,
    });
    let mut server = goble_cua::server::CuaServer::new(
        backend,
        ServerConfig {
            allow_system_input: false,
        },
    );
    let line = r#"{"id":"1","method":"click","params":{"appHandle":"app-1","windowId":"1","x":1,"y":1,"useSystemPointer":true}}"#;
    let response = server.handle_line(line).expect("response");
    let response: Response = serde_json::from_str(&response).unwrap();
    assert_eq!(response.error.unwrap().code, "SYSTEM_INPUT_DISABLED");

    let caps_line = r#"{"id":"2","method":"getCapabilities","params":{}}"#;
    let response = server.handle_line(caps_line).unwrap();
    let response: Response = serde_json::from_str(&response).unwrap();
    let caps: CapabilitiesResult = serde_json::from_value(response.result.unwrap()).unwrap();
    assert_eq!(caps.platform, expected_platform());
    assert_eq!(caps.coordinate_space, "screenshot-pixels");
    assert_eq!(caps.disruption_levels.as_ref().unwrap().len(), 4);
    assert_eq!(caps.protocol_version, Some(1));
}

#[test]
fn mock_backend_dispatch_rejects_unknown_method_and_bad_params() {
    // Uses the real compiled platform backend; headless capability/list calls
    // still exercise the common JSON dispatch path.
    let mut client = goble_cua::client::local_platform_transport(false);
    let error = client.request("noSuchMethod", json!({})).unwrap_err();
    assert_eq!(error.code, "UNKNOWN_METHOD");
    let error = client
        .request("findApps", json!({"query": "   "}))
        .unwrap_err();
    assert_eq!(error.code, "INVALID_PARAMS");
    let schema = client.request("getActionSchema", json!({})).unwrap();
    assert_eq!(schema["disruptionLevels"].as_array().unwrap().len(), 4);
    assert!(schema["actions"].as_array().unwrap().len() >= 20);
    let error = client
        .request(
            "mouseMove",
            json!({"appHandle":"a","windowId":"1","x":1,"y":1,"useSystemPointer":true}),
        )
        .unwrap_err();
    assert_eq!(error.code, "SYSTEM_INPUT_DISABLED");
}

#[test]
fn consent_store_grants_denies_revokes_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConsentStore::new(dir.path().join("cua-consent.json"));
    let identity = AppIdentity {
        id: app_identity_id("linux:exe", "/usr/bin/demo"),
        name: "Demo".into(),
        executable_path: Some("/usr/bin/demo".into()),
        persistable: true,
    };
    assert_eq!(
        store.check(&identity, "chat-a").unwrap(),
        ConsentDecision::Ask
    );

    // Default ask mode refuses an unapproved app clearly.
    let error = store
        .authorize(ConsentMode::Ask, &identity, "chat-a")
        .unwrap_err();
    assert_eq!(error.code, "APP_APPROVAL_REQUIRED");

    store.grant_session(&identity, "chat-a").unwrap();
    assert_eq!(
        store.check(&identity, "chat-a").unwrap(),
        ConsentDecision::Allow
    );
    assert_eq!(
        store.check(&identity, "chat-b").unwrap(),
        ConsentDecision::Ask
    );

    store.grant_always(&identity, "chat-b").unwrap();
    assert_eq!(
        store.check(&identity, "chat-c").unwrap(),
        ConsentDecision::Allow
    );
    let status = store.status().unwrap();
    assert_eq!(status.allowed_apps.len(), 1);
    assert!(status.persistent_available);

    // A second store instance reads fresh locked state.
    let reopened = ConsentStore::new(dir.path().join("cua-consent.json"));
    assert_eq!(
        reopened.check(&identity, "chat-a").unwrap(),
        ConsentDecision::Allow
    );

    reopened.revoke(&identity.id).unwrap();
    assert_eq!(
        reopened.check(&identity, "chat-a").unwrap(),
        ConsentDecision::Deny
    );
    let error = reopened
        .require_access(ConsentMode::Always, &identity, "chat-a")
        .unwrap_err();
    assert_eq!(error.code, "APP_ACCESS_REVOKED");

    reopened.retry_approval(&identity.id).unwrap();
    assert_eq!(
        reopened.check(&identity, "chat-a").unwrap(),
        ConsentDecision::Ask
    );

    // Always mode records an explicit durable grant; Deny mode refuses all.
    let always = ConsentStore::new(dir.path().join("cua-consent.json"));
    always
        .authorize(ConsentMode::Always, &identity, "chat-d")
        .unwrap();
    assert_eq!(
        always.check(&identity, "chat-d").unwrap(),
        ConsentDecision::Allow
    );
    let error = always
        .authorize(ConsentMode::Deny, &identity, "chat-d")
        .unwrap_err();
    assert_eq!(error.code, "APP_ACCESS_DENIED");
}

#[test]
fn response_dispatch_roundtrips_through_local_transport() {
    let backend = PlatformBackend::new(BackendConfig {
        allow_system_input: false,
        session_id: None,
    });
    let transport = LocalTransport::new(
        backend,
        ServerConfig {
            allow_system_input: false,
        },
    );
    let mut client = CuaClient::from_transport(Box::new(transport));
    let expected_platform = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let caps = client.get_capabilities().unwrap();
    assert_eq!(caps["platform"], expected_platform());
    assert!(caps["disruptionLevels"].is_array());
    let status = client.permission_status().unwrap();
    assert_eq!(status["platform"], expected_platform());
    let held = client.request("getHeldInputs", json!({})).unwrap();
    assert_eq!(held["count"], 0);
}
