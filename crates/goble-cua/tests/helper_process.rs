//! Verifies the separate `goble-cua-helper` process and JSONL protocol.

use std::time::Duration;

use goble_cua::client::{CuaClient, HelperConfig};
use serde_json::json;

#[test]
fn helper_process_roundtrips_capabilities_permissions_and_errors() {
    let helper = env!("CARGO_BIN_EXE_goble-cua-helper");
    let config = HelperConfig {
        helper_path: helper.into(),
        allow_system_input: false,
        timeout: Duration::from_secs(10),
    };
    let mut client = CuaClient::spawn(&config).expect("spawn helper");
    let caps = client.get_capabilities().expect("capabilities");
    assert_eq!(caps["platform"], "linux");
    assert_eq!(caps["coordinateSpace"], "screenshot-pixels");
    assert_eq!(caps["browser"], false);
    assert_eq!(caps["disruptionLevels"].as_array().unwrap().len(), 4);

    let status = client.permission_status().expect("permission status");
    assert_eq!(status["platform"], "linux");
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
