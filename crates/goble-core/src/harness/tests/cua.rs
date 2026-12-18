use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use crate::config::{CuaConfig, GobleConfig};
use crate::harness::cua::{computer_use_methods, execute_computer_use, CuaToolRuntime};
use crate::harness::{
    execute_tool_call, Harness, MockCommandRunner, SubAgentHost, ToolTurnContext, COMPUTER_USE_TOOL,
};
use crate::llm::{CompletionResponse, LlmToolCall, MockProvider};
use crate::mcp_manager::McpManager;
use crate::store::Store;
use crate::subagent::SubagentLimits;
use crate::subagent_run::SubAgentRegistry;

use super::chat;

#[test]
fn cua_config_section_parses_with_safe_defaults() {
    let defaults = GobleConfig::default();
    assert!(!defaults.cua.enabled);
    assert!(!defaults.cua.allow_system_input);
    assert_eq!(defaults.cua.consent, "ask");
    assert_eq!(defaults.cua.consent_mode(), goble_cua::ConsentMode::Ask);

    let (config, problems) = GobleConfig::load_toml(
        "[cua]\nenabled = true\nallow_system_input = true\nconsent = \"always\"\n",
    )
    .unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert!(config.cua.enabled);
    assert!(config.cua.allow_system_input);
    assert_eq!(config.cua.consent_mode(), goble_cua::ConsentMode::Always);
    let rendered = config.to_toml().unwrap();
    assert!(rendered.contains("[cua]"), "{rendered}");
    assert!(rendered.contains("allow_system_input = true"), "{rendered}");
}

#[test]
fn tool_admission_requires_cua_enabled_and_exposes_discovery_definition() {
    let store = Store::open_in_memory().unwrap();
    let disabled = Harness::new(store.clone()).with_cua_config(CuaConfig::default(), "chat-1");
    assert!(disabled
        .list_tools()
        .iter()
        .all(|tool| tool.name != COMPUTER_USE_TOOL));

    // Building an enabled runtime is lazy: no helper process is needed to
    // discover the tool.
    let dir = tempfile::tempdir().unwrap();
    let enabled_config = CuaConfig {
        enabled: true,
        consent_store: Some(dir.path().join("consent.json").display().to_string()),
        ..CuaConfig::default()
    };
    let enabled = Harness::new(store).with_cua_config(enabled_config, "chat-1");
    let tools = enabled.list_tools();
    let tool = tools
        .iter()
        .find(|tool| tool.name == COMPUTER_USE_TOOL)
        .expect("computer_use is discovered when [cua] enabled = true");
    assert!(tool.description.contains("level 4"));
    let methods = computer_use_methods();
    for method in [
        "getCapabilities",
        "getApp",
        "getState",
        "screenshot",
        "getHeldInputs",
    ] {
        assert!(
            methods.iter().any(|candidate| candidate == method),
            "{method}"
        );
    }
    assert!(tool.parameters["properties"]["method"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .any(|value| value == "performAction"));
}

#[test]
fn computer_use_execution_is_policy_gated_in_process() {
    let dir = tempfile::tempdir().unwrap();
    let make = |enabled: bool, allow_system: bool| {
        let config = CuaConfig {
            enabled,
            allow_system_input: allow_system,
            consent: "always".into(),
            consent_store: Some(dir.path().join("consent.json").display().to_string()),
            audit_log: Some(dir.path().join("audit.jsonl").display().to_string()),
            ..CuaConfig::default()
        };
        let runtime = CuaToolRuntime::from_config(&config, "chat-test", true);
        Arc::new(runtime)
    };

    // Disabled runtime is refused before any helper dispatch.
    let disabled = make(false, false);
    let error = disabled
        .execute(&json!({"method": "getCapabilities", "params": {}}), 0)
        .unwrap_err();
    assert!(error.to_string().contains("CUA_DISABLED"), "{error}");

    let runtime = make(true, false);
    let output = runtime
        .execute(&json!({"method": "getCapabilities", "params": {}}), 0)
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&output).unwrap();
    let expected_platform = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    assert_eq!(parsed["platform"], expected_platform);
    assert_eq!(parsed["policy"]["enabled"], true);
    assert_eq!(parsed["policy"]["allowSystemInput"], false);
    assert_eq!(parsed["disruptionLevels"].as_array().unwrap().len(), 4);

    // System input is disabled by policy + helper before app consent/dispatch.
    let error = runtime
        .execute(
            &json!({"method": "mouseMove", "params": {
                "appHandle": "missing", "windowId": "1", "x": 10, "y": 10, "useSystemPointer": true
            }}),
            0,
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("SYSTEM_INPUT_DISABLED"),
        "{error}"
    );

    // Sub-agents cannot request system input even when allowed for the main agent.
    let allowed = make(true, true);
    let error = allowed
        .execute(
            &json!({"method": "mouseMove", "params": {
                "appHandle": "missing", "windowId": "1", "x": 10, "y": 10, "useSystemPointer": true
            }}),
            1,
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("SUBAGENT_SYSTEM_INPUT_FORBIDDEN"),
        "{error}"
    );

    // Unknown app handles are refused by host consent gating.
    let error = runtime
        .execute(
            &json!({"method": "listWindows", "params": {"appHandle": "missing"}}),
            0,
        )
        .unwrap_err();
    assert!(error.to_string().contains("APP_ACCESS_REQUIRED"), "{error}");

    // Audit log captured the calls.
    let audit = std::fs::read_to_string(dir.path().join("audit.jsonl")).unwrap();
    assert!(audit.contains("getCapabilities"), "{audit}");
    assert!(audit.contains("listWindows"), "{audit}");
}

#[test]
fn execute_tool_call_routes_computer_use_and_refuses_when_disabled() {
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let workspace = tempfile::tempdir().unwrap();
    let llm = Arc::new(MockProvider::new(
        "mock",
        CompletionResponse {
            content: String::new(),
            tool_calls: Vec::new(),
            usage: None,
        },
    ));
    let host_with = |cua: Option<Arc<CuaToolRuntime>>| SubAgentHost {
        store: store.clone(),
        runner: Arc::new(MockCommandRunner),
        llm: llm.clone(),
        deploy_sender: None,
        mcp_manager: McpManager::new(),
        docs_dir: workspace.path().to_path_buf(),
        skills_dirs: Vec::new(),
        worktrees_dir: workspace.path().to_path_buf(),
        registry: SubAgentRegistry::default(),
        parent_cancel: Arc::new(AtomicBool::new(false)),
        foreground_wait: Duration::from_secs(1),
        max_depth: SubagentLimits::default().max_depth,
        max_parallel: SubagentLimits::default().max_parallel,
        cua,
    };
    let call = LlmToolCall {
        id: "tc-cua".to_string(),
        name: COMPUTER_USE_TOOL.to_string(),
        arguments: json!({"method": "getHeldInputs", "params": {}}),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let host = host_with(None);
    let turn = ToolTurnContext {
        chat_id: &chat_id,
        provider: "mock",
        model: "mock",
        depth: 0,
        host: &host,
        skills_dirs: &host.skills_dirs,
    };
    let error = runtime
        .block_on(execute_tool_call(
            &store,
            &*host.runner,
            None,
            &host.mcp_manager,
            workspace.path(),
            &host.docs_dir,
            &call,
            &crate::harness::WebSearchConfig::default(),
            &turn,
        ))
        .unwrap_err();
    assert!(error.to_string().contains("CUA_DISABLED"), "{error}");

    let dir = tempfile::tempdir().unwrap();
    let config = CuaConfig {
        enabled: true,
        consent_store: Some(dir.path().join("consent.json").display().to_string()),
        ..CuaConfig::default()
    };
    let cua = Arc::new(CuaToolRuntime::from_config(&config, "chat-test", true));
    let host = host_with(Some(cua));
    let turn = ToolTurnContext {
        chat_id: &chat_id,
        provider: "mock",
        model: "mock",
        depth: 0,
        host: &host,
        skills_dirs: &host.skills_dirs,
    };
    let outcome = runtime
        .block_on(execute_tool_call(
            &store,
            &*host.runner,
            None,
            &host.mcp_manager,
            workspace.path(),
            &host.docs_dir,
            &call,
            &crate::harness::WebSearchConfig::default(),
            &turn,
        ))
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&outcome.output).unwrap();
    assert_eq!(parsed["count"], 0);
}

/// A 1x1 transparent PNG used to exercise screenshot admission without a GUI.
const TINY_PNG_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/l0w6WQAAAABJRU5ErkJggg==";

#[tokio::test]
async fn screenshot_is_admitted_to_the_attachment_store_and_model_history() {
    use crate::harness::cua::admit_cua_screenshot;
    use crate::harness::{ChatToolCall, ToolCallStatus};
    use crate::llm::{MessageImage, Role};
    use base64::Engine as _;

    let workspace = tempfile::tempdir().unwrap();
    let png = base64::engine::general_purpose::STANDARD
        .decode(TINY_PNG_BASE64)
        .unwrap();
    let mut result = json!({
        "mimeType": "image/png",
        "data": TINY_PNG_BASE64,
        "pixelWidth": 1,
        "pixelHeight": 1,
        "windowId": "atspi:1:/root",
        "bounds": {"x": 0.0, "y": 0.0, "width": 10.0, "height": 10.0},
        "coordinateSpace": "window-pixels",
    });
    admit_cua_screenshot(&mut result, Some(workspace.path())).unwrap();
    assert!(result.get("data").is_none(), "inline PNG bytes are stripped");
    assert_eq!(result["dataOmitted"], true);
    let saved_path = result["savedPath"].as_str().expect("savedPath");
    assert!(std::path::Path::new(saved_path).is_file());
    assert_eq!(std::fs::read(saved_path).unwrap(), png);
    assert_eq!(result["attachment"]["kind"], "image");
    assert_eq!(result["attachment"]["mimeType"], "image/png");
    assert_eq!(result["attachment"]["bytes"], png.len());
    assert_eq!(result["attachment"]["width"], 1);
    assert_eq!(result["attachment"]["height"], 1);
    assert_eq!(
        result["attachment"]["sha256"].as_str().unwrap().len(),
        64
    );
    assert!(result["markdown"]
        .as_str()
        .unwrap()
        .starts_with("![Computer-use screenshot"));
    assert!(
        saved_path.contains("/attachments/cua-screenshot-"),
        "stored in the workspace attachment directory: {saved_path}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(saved_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "screenshot attachments are owner-only");
    }

    // The same result row replayed into model history carries the image bytes
    // as a multimodal attachment, not just the JSON path text.
    let store = Store::open_in_memory().unwrap();
    let chat_id = chat(&store);
    let now = chrono::Utc::now().to_rfc3339();
    let record = ChatToolCall {
        id: "tc-shot".to_string(),
        name: COMPUTER_USE_TOOL.to_string(),
        arguments: json!({"method": "screenshot", "params": {}}),
        status: ToolCallStatus::Finished,
        result: Some(result.to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    store
        .insert_chat_message(
            "assistant-shot",
            &chat_id,
            "assistant",
            "",
            Some(&serde_json::to_string(&vec![record]).unwrap()),
            &now,
        )
        .unwrap();
    store
        .insert_chat_message(
            "tool-shot",
            &chat_id,
            "tool",
            &format!("tc-shot\n{}", result),
            None,
            &now,
        )
        .unwrap();
    let history = crate::reasoning::stored_history(&store, &chat_id).await;
    let tool_message = history
        .iter()
        .find(|message| message.role == Role::Tool)
        .expect("tool result message");
    assert_eq!(
        tool_message.images,
        vec![MessageImage::png(TINY_PNG_BASE64)],
        "history resolves the saved attachment into an image part"
    );
    assert!(!tool_message.content.contains(TINY_PNG_BASE64));
}
