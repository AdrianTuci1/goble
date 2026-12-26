use super::*;
use crate::harness::*;

#[test]
fn test_list_tools() {
    let store = Store::open_in_memory().unwrap();
    let harness = Harness::new(store);
    let tools = harness.list_tools();
    assert!(tools.iter().any(|t| t.name == "create_agent"));
    assert!(tools.iter().any(|t| t.name == "search_store"));
    assert!(tools.iter().any(|t| t.name == "deploy_agent"));
    assert!(tools.iter().any(|t| t.name == "read_file"));
    assert!(
        tools.iter().any(|t| t.name == "update_plan"),
        "the plan tool is part of the real harness catalog"
    );
}

/// The harness exposes the tool set the transcript's grok-build families can
/// name. `execute_python_code` was a leftover outside that set: it rendered as
/// a raw tool name and failed when called.
#[test]
fn the_python_tool_is_not_defined() {
    assert!(harness_tool_definitions()
        .iter()
        .all(|definition| definition.name != "execute_python_code"));
}

/// A `cat` of a credentials file is a tool result like any other, and the
/// transcript is both read by people and replayed to the provider: the prompt
/// has to say that a value it finds stays out of the reply.
#[test]
fn the_system_prompt_keeps_a_found_secret_out_of_the_reply() {
    let prompt = harness_system_prompt();
    assert!(prompt.contains("Never print a secret"), "{prompt}");
    assert!(prompt.contains("explicitly asks"), "{prompt}");
    // The placeholder the runner expands at execution time, written the way the
    // model has to write it: one pair of braces, not an escaped pair.
    assert!(prompt.contains("{{credential:<name>}}"), "{prompt}");
    assert!(!prompt.contains("{{{{credential"), "{prompt}");
}

/// A reply is for the user, not a transcript of the harness: the prompt asks
/// for natural conversational prose with the outcome first and no internal
/// jargon, raw logs or absolute paths.
#[test]
fn the_system_prompt_asks_for_natural_user_facing_language() {
    let prompt = harness_system_prompt();
    for needle in [
        "natural conversational language",
        "lead with the outcome",
        "plain and concise",
        "tool names",
        "raw command or log output",
        "absolute filesystem paths",
    ] {
        assert!(prompt.contains(needle), "missing {needle:?}: {prompt}");
    }
}

/// File mentions are a clickable tag, not a file dump: the prompt keeps them
/// sparse and names the exact inline-code convention the clients recognise
/// (a workspace-relative path, optionally with a `:line` suffix).
#[test]
fn the_system_prompt_guides_sparse_inline_code_file_mentions() {
    let prompt = harness_system_prompt();
    for needle in [
        "Mention a file only when it is genuinely useful",
        "do not list every file",
        "workspace-relative path in inline code",
        "`path/to/file.rs`",
        "`path/to/file.rs:42`",
        "clickable file tag",
        "bare filename in inline code stays plain code",
    ] {
        assert!(prompt.contains(needle), "missing {needle:?}: {prompt}");
    }
    // The worker appends RICH_TEXT_GUIDE on its own, so the contract cannot
    // rely on HARNESS_BASE_PROMPT to carry the mention syntax.
    assert!(RICH_TEXT_GUIDE.contains("`path/to/file.rs`"));
    assert!(RICH_TEXT_GUIDE.contains("`path/to/file.rs:42`"));
    assert!(RICH_TEXT_GUIDE.contains("Mention a file only when it is genuinely useful"));
    assert!(!prompt.contains("goble-file:"), "{prompt}");
}

/// The new conversational guidance sits alongside the existing rules rather
/// than replacing them: tools, plan cards, prose clarifications, secrets and
/// the rich-text markers all stay in the system prompt.
#[test]
fn the_natural_language_prompt_keeps_existing_rules() {
    let prompt = harness_system_prompt();
    for needle in [
        "Only call a tool when the user explicitly asks",
        "update_plan",
        "Ask clarifying questions in normal prose by default",
        "Never print a secret",
        "**bold**",
        "{color:#rrggbb}",
    ] {
        assert!(prompt.contains(needle), "missing {needle:?}: {prompt}");
    }
}

/// The plan tool is what makes the plan card executable rather than a preview:
/// the model gets the schema, calls it, and dispatch accepts the call.
#[test]
fn update_plan_is_declared_with_its_three_state_checklist() {
    let definition = harness_tool_definitions()
        .into_iter()
        .find(|definition| definition.name == "update_plan")
        .expect("update_plan is defined");
    let properties = definition.parameters["properties"]
        .as_object()
        .expect("an object schema");
    assert!(properties.contains_key("plan"));
    let step = &properties["plan"]["items"];
    let status = &step["properties"]["status"]["enum"];
    assert_eq!(
        status,
        &serde_json::json!(["pending", "in_progress", "completed"])
    );
    assert!(step["required"]
        .as_array()
        .expect("required fields")
        .iter()
        .any(|field| field.as_str() == Some("step")));
}

#[test]
fn spawn_subagent_is_declared_with_its_schema() {
    let definition = harness_tool_definitions()
        .into_iter()
        .find(|definition| definition.name == SPAWN_SUBAGENT_TOOL)
        .expect("spawn_subagent is defined");
    let properties = definition.parameters["properties"]
        .as_object()
        .expect("an object schema");
    for field in [
        "description",
        "prompt",
        "subagent_type",
        "run_in_background",
        "max_steps",
        "cwd",
    ] {
        assert!(properties.contains_key(field), "{field} is declared");
    }
    let required = definition.parameters["required"]
        .as_array()
        .expect("a required list");
    for field in [
        "description",
        "prompt",
        "subagent_type",
        "run_in_background",
    ] {
        assert!(
            required.iter().any(|r| r.as_str() == Some(field)),
            "{field} is required"
        );
    }
    assert!(
        !required.iter().any(|r| r.as_str() == Some("cwd")),
        "cwd is optional"
    );
}

/// Every tool the harness advertises reaches a handler. A definition without a
/// dispatch arm hands the model a tool that can only fail as "unknown tool",
/// which is the shape of a turn that goes nowhere: this test calls each
/// advertised name through the real dispatch and fails on that error alone
/// (arguments are empty, so every tool is free to reject them for its own
/// reason).
#[tokio::test]
async fn every_advertised_tool_reaches_a_handler() {
    use crate::harness::{execute_tool_call, MockCommandRunner, ToolTurnContext, WebSearchConfig};
    use crate::llm::{CompletionResponse, LlmToolCall, MockProvider};
    use crate::mcp_manager::McpManager;
    use crate::subagent_run::SubAgentHost;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::Duration;

    let store = Store::open_in_memory().unwrap();
    let workspace = tempfile::TempDir::new().expect("temp workspace");
    let chat_id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    store
        .insert_chat(&chat_id, "tools", None, None, &now, &now)
        .expect("chat row");
    let host = SubAgentHost {
        store: store.clone(),
        runner: Arc::new(MockCommandRunner),
        llm: Arc::new(MockProvider::new(
            "mock",
            CompletionResponse {
                content: String::new(),
                tool_calls: Vec::new(),
                usage: None,
            },
        )),
        deploy_sender: None,
        mcp_manager: McpManager::new(),
        docs_dir: workspace.path().to_path_buf(),
        skills_dirs: Vec::new(),
        worktrees_dir: workspace.path().to_path_buf(),
        registry: Default::default(),
        parent_cancel: Arc::new(AtomicBool::new(false)),
        foreground_wait: Duration::from_secs(5),
        max_depth: crate::subagent::SubagentLimits::default().max_depth,
        max_parallel: crate::subagent::SubagentLimits::default().max_parallel,
        cua: None,
    };
    let turn = ToolTurnContext {
        chat_id: &chat_id,
        provider: "mock",
        model: "mock",
        depth: 0,
        host: &host,
        skills_dirs: &host.skills_dirs,
    };
    let mcp_manager = McpManager::new();

    for definition in harness_tool_definitions() {
        let name = definition.name.clone();
        let call = LlmToolCall {
            id: format!("tc-{name}"),
            name: name.clone(),
            arguments: serde_json::json!({}),
        };
        let result = execute_tool_call(
            &store,
            &MockCommandRunner,
            None,
            &mcp_manager,
            workspace.path(),
            workspace.path(),
            &call,
            &WebSearchConfig::default(),
            &turn,
        )
        .await;
        if let Err(error) = result {
            assert!(
                !error.to_string().contains("unknown tool"),
                "{name} is advertised but has no handler: {error}"
            );
        }
    }
}
