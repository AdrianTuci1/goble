use crate::agent::McpSource;
use crate::mcp_installer::McpInstaller;
use crate::store::Store;

use super::*;

use crate::mcp_manager::server::build_server_from_user_input;

#[test]
fn test_mcp_manager_update_meta_and_enabled_tools_filter() {
    use crate::agent::{McpManifest, McpRuntime, McpServer, McpSource};

    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        src.join("index.js"),
        include_str!("../../tests/mcp_mock_server.js"),
    )
    .unwrap();

    let server = McpServer {
        id: "mock-echo".to_string(),
        name: "Mock Echo".to_string(),
        source: McpSource::Local {
            path: src.to_string_lossy().to_string(),
        },
        manifest: McpManifest {
            schema_version: "1".to_string(),
            entrypoint: "index.js".to_string(),
            runtime: McpRuntime::V8Isolate,
            auth_schema: vec![],
            capabilities: vec!["tools".to_string()],
            config_schema: serde_json::json!({}),
        },
        credentials_key: None,
        installed_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };

    let store = Store::open_in_memory().unwrap();
    let manager = McpManager::new().with_installer(McpInstaller::new(tmp.path().join("cache")));
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(manager.install_mcp_server(
        &store,
        &server.id,
        &server.name,
        "local",
        Some(&src.to_string_lossy()),
        &[],
        Some(server.manifest.clone()),
    ))
    .unwrap();

    let listed = manager.list_mcp_servers(&store).unwrap();
    assert_eq!(listed[0].enabled_tools.len(), 0);

    // Discover defaults all tools as enabled.
    manager
        .discover_and_enable_all(&store, "mock-echo")
        .unwrap();
    let listed = manager.list_mcp_servers(&store).unwrap();
    assert_eq!(listed[0].enabled_tools, vec!["echo"]);

    // Disable the only tool.
    manager
        .update_mcp_server_meta(&store, "mock-echo", &[], &[])
        .unwrap();
    let tools = manager.refresh_from_store(&store).unwrap();
    let concrete: Vec<_> = tools
        .into_iter()
        .filter(|t| t.name == "mcp_mock_echo_echo")
        .collect();
    assert!(concrete.is_empty(), "disabled tool should not be exposed");

    // Re-enable and verify exposed again.
    manager
        .update_mcp_server_meta(&store, "mock-echo", &[], &["echo".to_string()])
        .unwrap();
    let tools = manager.refresh_from_store(&store).unwrap();
    assert!(
        tools.iter().any(|t| t.name == "mcp_mock_echo_echo"),
        "enabled tool should be exposed"
    );
}

#[test]
fn test_mcp_manager_secret_ids_persisted() {
    let tmp = tempfile::TempDir::new().unwrap();
    let store = Store::open_in_memory().unwrap();
    let manager = McpManager::new().with_installer(McpInstaller::new(tmp.path().join("cache")));
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(manager.install_mcp_server(
        &store,
        "mcp-sequential-thinking",
        "Sequential Thinking",
        "npm",
        Some("@modelcontextprotocol/server-sequential-thinking"),
        &[],
        None,
    ))
    .unwrap();

    manager
        .update_mcp_server_meta(
            &store,
            "mcp-sequential-thinking",
            &["openai_api_key".to_string()],
            &[],
        )
        .unwrap();

    let listed = manager.list_mcp_servers(&store).unwrap();
    assert_eq!(listed[0].secret_ids, vec!["openai_api_key"]);
}

#[test]
fn test_mcp_manager_generic_tool() {
    let tool = McpManager::generic_mcp_call_tool();
    assert_eq!(tool.name, "mcp_call");
}

#[test]
fn test_build_server_from_user_input() {
    let server = build_server_from_user_input(
        "mcp-sequential-thinking",
        "Sequential Thinking",
        "npm",
        Some("@modelcontextprotocol/server-sequential-thinking"),
        vec![],
        None,
    )
    .unwrap();
    assert_eq!(
        server.source,
        McpSource::Npm {
            package: "@modelcontextprotocol/server-sequential-thinking".to_string(),
            version: "latest".to_string(),
        }
    );
}

#[test]
fn test_mcp_manager_install_and_discover_local_mock() {
    use crate::agent::{McpManifest, McpRuntime, McpServer, McpSource};
    use chrono::Utc;

    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let server_path = src.join("index.js");
    let script = include_str!("../../tests/mcp_mock_server.js");
    std::fs::write(&server_path, script).unwrap();

    let server = McpServer {
        id: "mock-echo".to_string(),
        name: "Mock Echo".to_string(),
        source: McpSource::Local {
            path: src.to_string_lossy().to_string(),
        },
        manifest: McpManifest {
            schema_version: "1".to_string(),
            entrypoint: "index.js".to_string(),
            runtime: McpRuntime::V8Isolate,
            auth_schema: vec![],
            capabilities: vec!["tools".to_string()],
            config_schema: serde_json::json!({}),
        },
        credentials_key: None,
        installed_at: Utc::now(),
        updated_at: Utc::now(),
    };

    let store = Store::open_in_memory().unwrap();
    let manager = McpManager::new().with_installer(McpInstaller::new(tmp.path().join("cache")));
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(manager.install_mcp_server(
        &store,
        &server.id,
        &server.name,
        "local",
        Some(&src.to_string_lossy()),
        &[],
        Some(server.manifest.clone()),
    ))
    .unwrap();

    let listed = manager.list_mcp_servers(&store).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "mock-echo");

    manager
        .discover_and_enable_all(&store, "mock-echo")
        .unwrap();

    let tools = manager.refresh_from_store(&store).unwrap();
    let concrete = tools
        .iter()
        .find(|t| t.name == "mcp_mock_echo_echo")
        .cloned();
    assert!(
        concrete.is_some(),
        "concrete mcp tool should be exposed: got {:?}",
        tools.iter().map(|t| &t.name).collect::<Vec<_>>()
    );

    let result = manager
        .call_tool(
            "mcp_mock_echo_echo",
            serde_json::json!({ "message": "hello" }),
        )
        .unwrap();
    let text = result
        .get("content")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|o| o.get("text"))
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    assert_eq!(text, "echo: hello");

    manager.delete_mcp_server(&store, "mock-echo").unwrap();
    assert!(manager.list_mcp_servers(&store).unwrap().is_empty());
}

#[cfg(unix)]
fn write_test_mcp_server(
    dir: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("mock-mcp");
    let pid_file = dir.join("pid");
    let spawn_log = dir.join("spawns");
    let template = r#"#!/bin/sh
echo $$ >> __SPAWN_LOG__
echo $$ > __PID_FILE__
while IFS= read -r line; do
  [ -z "$line" ] && continue
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","serverInfo":{"name":"mock","version":"1"},"capabilities":{}}}\n' "$id"
      ;;
    *'"method":"tools/list"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"echo","inputSchema":{"type":"object","properties":{}}}]}}\n' "$id"
      ;;
    *'"method":"tools/call"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"mock echo"}]}}\n' "$id"
      ;;
    *)
      printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id"
      ;;
  esac
done
"#;
    let body = template
        .replace("__SPAWN_LOG__", &spawn_log.display().to_string())
        .replace("__PID_FILE__", &pid_file.display().to_string());
    std::fs::write(&script, body).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, pid_file, spawn_log)
}

#[cfg(unix)]
fn insert_script_server(store: &Store, id: &str, script: &std::path::Path) {
    use crate::agent::{McpManifest, McpRuntime};
    let manifest = McpManifest {
        schema_version: "1".to_string(),
        entrypoint: String::new(),
        runtime: McpRuntime::Binary {
            command: script.to_string_lossy().to_string(),
            args: vec![],
        },
        auth_schema: vec![],
        capabilities: vec!["tools".to_string()],
        config_schema: serde_json::json!({}),
    };
    let manifest_json = serde_json::to_string(&manifest).unwrap();
    let source_value = script.to_string_lossy().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    store
        .insert_mcp_server(
            id,
            id,
            "local",
            Some(&source_value),
            &manifest_json,
            None,
            "[]",
            r#"["echo"]"#,
            &now,
            &now,
        )
        .unwrap();
}

#[cfg(unix)]
fn read_pid(pid_file: &std::path::Path) -> u32 {
    std::fs::read_to_string(pid_file)
        .expect("server wrote its pid")
        .trim()
        .parse()
        .expect("numeric pid")
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .arg("-0")
        .arg(pid.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(unix)]
#[test]
fn deleting_a_server_kills_its_stdio_child_and_removes_its_tools() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (script, pid_file, _spawn_log) = write_test_mcp_server(tmp.path());
    let store = Store::open_in_memory().unwrap();
    insert_script_server(&store, "mock-echo", &script);
    let manager = McpManager::new();
    let tools = manager.refresh_from_store(&store).unwrap();
    assert!(tools.iter().any(|t| t.name == "mcp_mock_echo_echo"));
    let pid = read_pid(&pid_file);
    assert!(process_alive(pid));

    manager
        .call_tool(
            "mcp_mock_echo_echo",
            serde_json::json!({ "message": "hello" }),
        )
        .expect("tool call before delete");

    manager.delete_mcp_server(&store, "mock-echo").unwrap();
    assert!(!process_alive(pid), "delete must kill the child process");
    assert!(
        manager
            .call_tool("mcp_mock_echo_echo", serde_json::json!({}))
            .is_err(),
        "deleted server's tool mapping is gone"
    );
}

#[cfg(unix)]
#[test]
fn refresh_evicts_removed_clients_and_the_last_manager_drop_kills_them() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (script, pid_file, _spawn_log) = write_test_mcp_server(tmp.path());
    let store = Store::open_in_memory().unwrap();
    insert_script_server(&store, "mock-echo", &script);
    let manager = McpManager::new();
    manager.refresh_from_store(&store).unwrap();
    let pid = read_pid(&pid_file);
    assert!(process_alive(pid));

    // A row removed out of band is evicted on the next refresh.
    store.delete_mcp_server("mock-echo").unwrap();
    let tools = manager.refresh_from_store(&store).unwrap();
    assert!(tools.is_empty());
    assert!(!process_alive(pid), "refresh must kill stale client");

    // A fresh server lives until the last manager handle drops; a clone
    // (e.g. another turn's harness) must not tear it down early.
    insert_script_server(&store, "mock-echo", &script);
    manager.refresh_from_store(&store).unwrap();
    let pid = read_pid(&pid_file);
    assert!(process_alive(pid));
    let clone = manager.clone();
    drop(manager);
    assert!(process_alive(pid), "a live clone keeps the child alive");
    drop(clone);
    assert!(!process_alive(pid), "last drop must kill the child");
}

#[cfg(unix)]
#[test]
fn disabling_a_declared_server_kills_its_stdio_child() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (script, pid_file, _spawn_log) = write_test_mcp_server(tmp.path());
    let store = Store::open_in_memory().unwrap();
    let manager = McpManager::new();
    let path = script.to_string_lossy().to_string();
    let enabled = format!(
        "[mcp_servers.echo]\ncommand = {:?}\nargs = []\nenabled = true\n",
        path
    );
    let config = crate::config::GobleConfig::load_toml(&enabled).unwrap().0;
    manager.sync_from_config(&store, &config).unwrap();
    manager.refresh_from_store(&store).unwrap();
    let pid = read_pid(&pid_file);
    assert!(process_alive(pid));

    let disabled = format!(
        "[mcp_servers.echo]\ncommand = {:?}\nargs = []\nenabled = false\n",
        path
    );
    let config = crate::config::GobleConfig::load_toml(&disabled).unwrap().0;
    let outcome = manager.sync_from_config(&store, &config).unwrap();
    assert!(outcome.removed.contains(&"echo".to_string()), "{outcome:?}");
    assert!(!process_alive(pid), "disabling must kill the child process");
}

#[cfg(unix)]
#[test]
fn manager_shutdown_kills_all_live_stdio_children() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (script, pid_file, _spawn_log) = write_test_mcp_server(tmp.path());
    let store = Store::open_in_memory().unwrap();
    insert_script_server(&store, "mock-echo", &script);
    let manager = McpManager::new();
    manager.refresh_from_store(&store).unwrap();
    let pid = read_pid(&pid_file);
    assert!(process_alive(pid));
    manager.shutdown();
    assert!(!process_alive(pid), "shutdown must kill all clients");
    assert!(manager.list_mcp_servers(&store).is_ok());
}
