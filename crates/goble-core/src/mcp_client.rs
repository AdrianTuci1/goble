use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use futures::StreamExt;
use serde::{Deserialize, Serialize};

/// How long a stdio request waits for its response before aborting the child.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Minimal MCP JSON-RPC client over stdio or SSE.
///
/// The stdio client owns its child process. Dropping the last reference closes
/// stdin, kills the process group, and waits for the child; a request whose
/// response does not arrive within the request timeout aborts the same way so a
/// hung server can never hold a turn open or leak a child process.
pub struct McpClient {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
    /// Complete stdout lines, read off the child by a dedicated thread so a
    /// blocking pipe read can be bounded by `recv_timeout` in `request`.
    lines: Mutex<mpsc::Receiver<std::io::Result<String>>>,
    next_id: Mutex<u64>,
    /// Serializes requests: one JSON-RPC response is expected at a time.
    request_lock: Mutex<()>,
    request_timeout: Duration,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcRequest<T> {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    pub params: T,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: u64,
    #[serde(default)]
    pub result: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum McpToolInputSchema {
    Object {
        #[serde(rename = "type")]
        typ: String,
        properties: Option<serde_json::Map<String, serde_json::Value>>,
        required: Option<Vec<String>>,
    },
    Other(serde_json::Value),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "inputSchema")]
    pub input_schema: McpToolInputSchema,
}

impl McpClient {
    pub fn spawn(
        command: &str,
        args: &[impl AsRef<str>],
        env: HashMap<String, String>,
    ) -> Result<Self> {
        Self::spawn_with_timeout(command, args, env, DEFAULT_REQUEST_TIMEOUT)
    }

    pub fn spawn_with_timeout(
        command: &str,
        args: &[impl AsRef<str>],
        env: HashMap<String, String>,
        timeout: Duration,
    ) -> Result<Self> {
        let owned_args: Vec<String> = args.iter().map(|s| s.as_ref().to_string()).collect();
        Self::spawn_owned_with_timeout(command, &owned_args, env, timeout)
    }

    pub fn spawn_owned(
        command: &str,
        args: &[String],
        env: HashMap<String, String>,
    ) -> Result<Self> {
        Self::spawn_owned_with_timeout(command, args, env, DEFAULT_REQUEST_TIMEOUT)
    }

    pub fn spawn_owned_with_timeout(
        command: &str,
        args: &[String],
        env: HashMap<String, String>,
        timeout: Duration,
    ) -> Result<Self> {
        let mut cmd = std::process::Command::new(command);
        cmd.args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Own process group: a timeout/drop kills the wrapper (npx, shell)
            // and every server child it started, not only the direct pid.
            cmd.process_group(0);
        }
        let mut child = cmd.spawn().context("failed to spawn mcp process")?;
        let stdin = match child.stdin.take().context("missing stdin") {
            Ok(stdin) => stdin,
            Err(error) => {
                kill_child(&mut child);
                return Err(error);
            }
        };
        let stdout = match child.stdout.take().context("missing stdout") {
            Ok(stdout) => stdout,
            Err(error) => {
                drop(stdin);
                kill_child(&mut child);
                return Err(error);
            }
        };
        let (line_tx, line_rx) = mpsc::channel();
        let reader = std::thread::Builder::new()
            .name(format!("goble-mcp-reader-{}", child.id()))
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {
                            if line_tx.send(Ok(line)).is_err() {
                                break;
                            }
                        }
                        Err(error) => {
                            let _ = line_tx.send(Err(error));
                            break;
                        }
                    }
                }
            });
        if let Err(error) = reader {
            drop(stdin);
            kill_child(&mut child);
            return Err(error).context("failed to spawn mcp stdout reader");
        }
        Ok(Self {
            stdin: Mutex::new(Some(stdin)),
            child: Mutex::new(Some(child)),
            lines: Mutex::new(line_rx),
            next_id: Mutex::new(1),
            request_lock: Mutex::new(()),
            request_timeout: timeout,
        })
    }

    /// The child process id while the client is still alive.
    pub fn pid(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().map(Child::id)
    }

    /// Close stdin, kill the child's process group, and reap it. Idempotent;
    /// also called from `Drop`.
    pub fn shutdown(&self) {
        // Closing stdin first gives a well-behaved server a chance to exit on
        // EOF; the kill below is the guarantee for a stuck one.
        self.stdin.lock().unwrap().take();
        let mut guard = self.child.lock().unwrap();
        if let Some(mut child) = guard.take() {
            kill_child(&mut child);
        }
    }

    pub fn request<T: Serialize>(&self, method: &str, params: T) -> Result<serde_json::Value> {
        let _serial = self.request_lock.lock().unwrap();
        let id = {
            let mut guard = self.next_id.lock().unwrap();
            let id = *guard;
            *guard += 1;
            id
        };
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id,
            method: method.to_string(),
            params,
        };
        let line = serde_json::to_string(&req)?;
        {
            let mut guard = self.stdin.lock().unwrap();
            let stdin = guard.as_mut().context("mcp client is closed")?;
            writeln!(stdin, "{}", line)?;
            stdin.flush()?;
        }

        let deadline = Instant::now() + self.request_timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.shutdown();
                anyhow::bail!(
                    "mcp request `{method}` timed out after {:?}",
                    self.request_timeout
                );
            }
            let received = {
                let lines = self.lines.lock().unwrap();
                lines.recv_timeout(remaining)
            };
            match received {
                Ok(Ok(line)) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let value: serde_json::Value = serde_json::from_str(trimmed)
                        .with_context(|| format!("invalid jsonrpc response: {}", trimmed))?;
                    // A notification has no id; an unrelated response (e.g. a
                    // late answer from an aborted request) does not match this
                    // request. Keep reading until our id arrives or time is up.
                    if value.get("id").and_then(serde_json::Value::as_u64) != Some(id) {
                        continue;
                    }
                    let resp: JsonRpcResponse = serde_json::from_value(value)
                        .with_context(|| format!("invalid jsonrpc response: {}", trimmed))?;
                    if let Some(err) = resp.error {
                        anyhow::bail!("mcp error {}: {}", err.code, err.message);
                    }
                    return Ok(resp.result.unwrap_or(serde_json::Value::Null));
                }
                Ok(Err(error)) => {
                    anyhow::bail!("mcp stdout read failed: {error}");
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.shutdown();
                    anyhow::bail!(
                        "mcp request `{method}` timed out after {:?}",
                        self.request_timeout
                    );
                }
                Err(RecvTimeoutError::Disconnected) => {
                    anyhow::bail!("mcp server closed stdout before answering `{method}`");
                }
            }
        }
    }

    pub fn initialize(&self) -> Result<serde_json::Value> {
        self.request(
            "initialize",
            serde_json::json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "goble", "version": "0.1.0" }
            }),
        )
    }

    pub fn list_tools(&self) -> Result<Vec<McpTool>> {
        let res = self.request("tools/list", serde_json::json!({}))?;
        let tools: Vec<serde_json::Value> = res
            .get("tools")
            .and_then(|v: &serde_json::Value| v.as_array())
            .cloned()
            .unwrap_or_default();
        tools
            .into_iter()
            .map(|v| serde_json::from_value::<McpTool>(v).context("invalid mcp tool"))
            .collect()
    }

    pub fn call_tool(&self, name: &str, arguments: serde_json::Value) -> Result<serde_json::Value> {
        self.request(
            "tools/call",
            serde_json::json!({ "name": name, "arguments": arguments }),
        )
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn kill_child(child: &mut Child) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{kill, Signal};
        use nix::unistd::Pid;
        // The child leads its own group (`process_group(0)`), so the negative
        // pid reaches everything it spawned as well.
        let pid = child.id() as i32;
        let _ = kill(Pid::from_raw(-pid), Signal::SIGKILL);
        let _ = kill(Pid::from_raw(pid), Signal::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// SSE-based MCP client. Each request posts JSON-RPC and waits for a matching id on the SSE stream.
pub struct McpSseClient {
    base_url: String,
    client: reqwest::Client,
    next_id: Mutex<u64>,
}

impl McpSseClient {
    pub fn new(base_url: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("build client"),
            next_id: Mutex::new(1),
        }
    }

    pub async fn initialize(&self) -> Result<serde_json::Value> {
        self.request(
            "initialize",
            serde_json::json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "goble", "version": "0.1.0" }
            }),
        )
        .await
    }

    pub async fn list_tools(&self) -> Result<Vec<McpTool>> {
        let res = self.request("tools/list", serde_json::json!({})).await?;
        let tools: Vec<serde_json::Value> = res
            .get("tools")
            .and_then(|v: &serde_json::Value| v.as_array())
            .cloned()
            .unwrap_or_default();
        tools
            .into_iter()
            .map(|v| serde_json::from_value::<McpTool>(v).context("invalid mcp tool"))
            .collect()
    }

    pub async fn call_tool(
        &self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        self.request(
            "tools/call",
            serde_json::json!({ "name": name, "arguments": arguments }),
        )
        .await
    }

    async fn request<T: Serialize>(&self, method: &str, params: T) -> Result<serde_json::Value> {
        let id = {
            let mut guard = self.next_id.lock().unwrap();
            let id = *guard;
            *guard += 1;
            id
        };
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id,
            method: method.to_string(),
            params,
        };
        let post_url = format!("{}/message", self.base_url);
        let _ = self
            .client
            .post(&post_url)
            .json(&req)
            .send()
            .await
            .context("mcp sse post failed")?;

        let sse_url = format!("{}/sse", self.base_url);
        let resp = self
            .client
            .get(&sse_url)
            .send()
            .await
            .context("mcp sse stream failed")?;
        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        let timeout = tokio::time::Duration::from_secs(30);
        let result = tokio::time::timeout(timeout, async {
            while let Some(chunk) = stream.next().await {
                let chunk: bytes::Bytes = chunk.context("sse chunk failed")?;
                buffer.push_str(&String::from_utf8_lossy(&chunk));
                for line in buffer.split('\n') {
                    if let Some(data) = line.strip_prefix("data: ") {
                        if let Ok(rpc) = serde_json::from_str::<JsonRpcResponse>(data) {
                            if rpc.id == id {
                                return Ok(rpc);
                            }
                        }
                    }
                }
                if buffer.len() > 200_000 {
                    buffer.clear();
                }
            }
            anyhow::bail!("sse stream closed without response for id {}", id)
        })
        .await
        .context("mcp sse request timed out")?;

        let resp = result?;
        if let Some(err) = resp.error {
            anyhow::bail!("mcp sse error {}: {}", err.code, err.message);
        }
        Ok(resp.result.unwrap_or(serde_json::Value::Null))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mcp_client_spawn_node_echo() {
        let client = McpClient::spawn(
            "node",
            &["-e", "process.stdin.once('data', () => {})"],
            HashMap::new(),
        );
        assert!(client.is_err() || client.unwrap().pid().unwrap() > 0);
    }

    #[cfg(unix)]
    fn hanging_server(dir: &std::path::Path) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("hang-mcp");
        std::fs::write(&script, "#!/bin/sh\nsleep 60\n").unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
        script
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
    fn dropping_the_client_kills_and_reaps_its_child() {
        let dir = tempfile::tempdir().unwrap();
        let script = hanging_server(dir.path());
        let client = McpClient::spawn_owned(script.to_str().unwrap(), &[], HashMap::new()).unwrap();
        let pid = client.pid().expect("child pid");
        assert!(process_alive(pid));
        drop(client);
        assert!(!process_alive(pid), "drop must kill and reap the child");
    }

    #[cfg(unix)]
    #[test]
    fn a_timed_out_request_aborts_and_kills_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let script = hanging_server(dir.path());
        let client = McpClient::spawn_owned_with_timeout(
            script.to_str().unwrap(),
            &[],
            HashMap::new(),
            Duration::from_millis(200),
        )
        .unwrap();
        let pid = client.pid().expect("child pid");
        let started = Instant::now();
        let error = client.initialize().unwrap_err();
        assert!(
            error.to_string().contains("timed out"),
            "expected a timeout error, got: {error:#}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "bounded read returned too late: {:?}",
            started.elapsed()
        );
        assert!(client.pid().is_none(), "timed out client is closed");
        assert!(!process_alive(pid), "timed out request must kill the child");
    }

    #[test]
    fn test_jsonrpc_serialize() {
        let req = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: 1,
            method: "initialize".to_string(),
            params: serde_json::json!({"a": 1}),
        };
        let s = serde_json::to_string(&req).unwrap();
        assert!(s.contains("initialize"));
    }

    #[test]
    fn test_mcp_tool_deserialization() {
        let json = serde_json::json!({
            "name": "read_file",
            "description": "Read a file",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        });
        let tool: McpTool = serde_json::from_value(json).unwrap();
        assert_eq!(tool.name, "read_file");
    }
}
