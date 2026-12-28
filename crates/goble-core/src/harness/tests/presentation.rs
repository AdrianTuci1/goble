use crate::harness::*;

/// Each of this harness's tools parses into the family whose shape it draws:
/// the reference pager's families, mapped onto the names the harness defines.
#[test]
fn every_harness_tool_parses_into_a_family() {
    let cases = [
        ("run_command", ToolKind::Execute),
        ("read_file", ToolKind::Read),
        ("edit_file", ToolKind::Edit),
        ("write_file", ToolKind::Create),
        ("codebase_search", ToolKind::Search),
        ("search_store", ToolKind::Search),
        ("web_search", ToolKind::WebSearch),
        ("read_url", ToolKind::WebFetch),
        ("search_mcp_servers", ToolKind::SearchTools),
        ("create_agent", ToolKind::SubAgent),
        ("run_agent", ToolKind::SubAgent),
        (SPAWN_SUBAGENT_TOOL, ToolKind::SubAgent),
        ("delete_file", ToolKind::Delete),
        ("ask_user", ToolKind::Ask),
        // A tool with no family of its own is named by its own name.
        ("credentials", ToolKind::Other),
        ("memory_read", ToolKind::Other),
        ("mcp__srv__tool", ToolKind::Other),
    ];
    for (name, kind) in cases {
        assert_eq!(tool_kind_for(name), kind, "{name}");
    }
}

/// Every name the harness defines is claimed by the parse — either by a family
/// or by the fall-through that names the tool — so no tool is unparseable.
#[test]
fn the_parse_answers_for_every_defined_tool() {
    for definition in harness_tool_definitions() {
        let row = tool_row(&definition.name, &serde_json::json!({}), None);
        // A sub-agent's row is the child's own, and its subject comes from the
        // live record rather than from the call's arguments.
        let expected = if row.kind == ToolKind::SubAgent {
            String::new()
        } else {
            // A name reads as words, so no row draws an underscore.
            tool_display_name(&definition.name)
        };
        assert_eq!(
            row.subject, expected,
            "a call with no operand is named by its tool: {}",
            definition.name
        );
    }
}

/// Command rows name the real command and every argument it carries, unwrap
/// shell placeholders, accept the tool spellings other harnesses use, and name
/// the working directory when the call supplies one.
#[test]
fn command_rows_keep_args_target_and_workdir_and_unwrap_shells() {
    let row = tool_row(
        "run_command",
        &serde_json::json!({ "command": "ls", "args": ["-la", "/tmp/gl/repo"] }),
        None,
    );
    assert_eq!(row.kind, ToolKind::Execute);
    assert_eq!(row.subject, "ls -la /tmp/gl/repo");

    let wrapped = tool_row(
        "run_command",
        &serde_json::json!({ "command": "sh", "args": ["-c", "grep -rn needle src"] }),
        None,
    );
    assert_eq!(
        wrapped.subject, "grep -rn needle src",
        "a shell wrapper is unwrapped to the real command instead of a repeated `sh -c`"
    );

    let bash = tool_row(
        "bash",
        &serde_json::json!({
            "command": "cargo test -p goble-ui",
            "description": "Run the UI tests",
            "workdir": "/repo/crates/goble-ui"
        }),
        None,
    );
    assert_eq!(bash.kind, ToolKind::Execute);
    assert!(
        bash.subject.contains("cargo test -p goble-ui"),
        "{}",
        bash.subject
    );
    assert!(
        bash.subject.contains("/repo/crates/goble-ui"),
        "{}",
        bash.subject
    );

    let sh = tool_row(
        "sh",
        &serde_json::json!({ "command": "cat NOTES.md" }),
        None,
    );
    assert_eq!(sh.kind, ToolKind::Execute);
    assert_eq!(sh.subject, "cat NOTES.md");

    let cmd = tool_row(
        "run_command",
        &serde_json::json!({ "cmd": "echo", "args": ["one", "two"] }),
        None,
    );
    assert_eq!(cmd.subject, "echo one two");

    let cmd_wrapper = tool_row(
        "run_command",
        &serde_json::json!({ "command": "cmd", "args": ["/C", "dir /b"] }),
        None,
    );
    assert_eq!(
        cmd_wrapper.subject, "dir /b",
        "a cmd /C wrapper is unwrapped to the command it runs"
    );

    let powershell_wrapper = tool_row(
        "run_command",
        &serde_json::json!({
            "command": "powershell",
            "args": ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", "Get-ChildItem -Name"]
        }),
        None,
    );
    assert_eq!(
        powershell_wrapper.subject, "Get-ChildItem -Name",
        "PowerShell flags taking values are skipped when finding -Command"
    );
}
