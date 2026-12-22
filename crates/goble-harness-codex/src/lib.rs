//! Codex app-server harness adapter.
//!
//! t3code's Codex provider speaks the `effect-codex-app-server` JSON-RPC
//! protocol to `codex app-server -c thread_unload_delay_secs=0`. This crate
//! drives one turn over the same wire: initialize, thread/start, turn/start,
//! stream assistant/reasoning/tool/token notifications and surface app-server
//! errors and sign-in failures clearly. It never falls back to the API model.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use goble_harness_protocol::HarnessServerEvent;
use goble_harness_runtime::{
    cancel_on_drop_stream, HarnessRun, HarnessRuntime, ProcessGroupChild, DEFAULT_KILL_TIMEOUT,
    DEFAULT_TURN_TIMEOUT,
};
use goble_harness_types::{
    HarnessCapabilities, HarnessCatalog, HarnessId, HarnessTurn, SessionId,
};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::mpsc;

#[derive(Clone, Debug)]
pub struct CodexHarnessConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Wall-clock limit for one turn (spawn through terminal event).
    pub turn_timeout: Duration,
    /// Bound on waiting for a killed child process group to be reaped.
    pub kill_timeout: Duration,
}

impl Default for CodexHarnessConfig {
    fn default() -> Self {
        Self {
            command: "codex".to_string(),
            args: vec![
                "app-server".to_string(),
                "-c".to_string(),
                "thread_unload_delay_secs=0".to_string(),
            ],
            env: BTreeMap::new(),
            turn_timeout: DEFAULT_TURN_TIMEOUT,
            kill_timeout: DEFAULT_KILL_TIMEOUT,
        }
    }
}

impl CodexHarnessConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_command(mut self, command: impl Into<String>) -> Self {
        self.command = command.into();
        self
    }

    pub fn with_args(mut self, args: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_env(mut self, env: BTreeMap<String, String>) -> Self {
        self.env = env;
        self
    }

    /// Override the per-turn wall-clock timeout.
    pub fn with_turn_timeout(mut self, timeout: Duration) -> Self {
        self.turn_timeout = timeout;
        self
    }

    /// Override the bounded wait after killing the child group.
    pub fn with_kill_timeout(mut self, timeout: Duration) -> Self {
        self.kill_timeout = timeout;
        self
    }
}

pub struct CodexHarness {
    config: CodexHarnessConfig,
    store: Option<goble_core::store::Store>,
    active_cancels: Mutex<Vec<Weak<AtomicBool>>>,
}

impl CodexHarness {
    pub fn new(config: CodexHarnessConfig) -> anyhow::Result<Self> {
        if config.command.trim().is_empty() {
            anyhow::bail!("Codex harness requires a command");
        }
        Ok(Self {
            config,
            store: None,
            active_cancels: Mutex::new(Vec::new()),
        })
    }

    pub fn with_store(mut self, store: goble_core::store::Store) -> Self {
        self.store = Some(store);
        self
    }

    pub fn config(&self) -> &CodexHarnessConfig {
        &self.config
    }

    fn track_cancel(&self, flag: &Arc<AtomicBool>) {
        let mut flags = self
            .active_cancels
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        flags.retain(|weak| weak.strong_count() > 0);
        flags.push(Arc::downgrade(flag));
    }

    fn drive(&self, turn: HarnessTurn, cancel: Arc<AtomicBool>) -> HarnessRun {
        let (tx, rx) = mpsc::channel::<HarnessServerEvent>(64);
        let config = self.config.clone();
        let store = self.store.clone();
        let run_cancelled = Arc::new(AtomicBool::new(false));
        self.track_cancel(&run_cancelled);
        let harness_cancelled = Arc::clone(&run_cancelled);
        tokio::spawn(async move {
            let session_id = turn.session_id.clone();
            if let Some(store) = &store {
                persist_message(store, &session_id.0, "user", &turn.goal);
            }
            if let Err(message) =
                run_turn(config, turn, tx.clone(), cancel, harness_cancelled, store).await
            {
                let _ = tx
                    .send(HarnessServerEvent::Error {
                        session_id,
                        message,
                    })
                    .await;
            }
        });
        let stream = futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        });
        HarnessRun {
            events: cancel_on_drop_stream(stream, run_cancelled),
        }
    }
}

impl HarnessRuntime for CodexHarness {
    fn id(&self) -> HarnessId {
        HarnessId::new("codex")
    }

    fn capabilities(&self) -> HarnessCapabilities {
        HarnessCapabilities::internal()
    }

    fn catalog(&self) -> HarnessCatalog {
        HarnessCatalog::empty()
    }

    fn run(&self, turn: HarnessTurn, cancel: Arc<AtomicBool>) -> HarnessRun {
        self.drive(turn, cancel)
    }

    fn cancel(&self) {
        let mut flags = self
            .active_cancels
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        flags.retain(|weak| {
            if let Some(flag) = weak.upgrade() {
                flag.store(true, Ordering::SeqCst);
                true
            } else {
                false
            }
        });
    }
}

fn missing_cli_message(command: &str) -> String {
    format!(
        "Codex CLI `{command}` was not found. Install Codex CLI and run `codex login` before sending a turn."
    )
}

fn stderr_suffix(stderr: &Arc<Mutex<String>>) -> String {
    let tail = stderr
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .trim()
        .to_string();
    if tail.is_empty() {
        String::new()
    } else {
        format!(" ({tail})")
    }
}

fn persist_message(store: &goble_core::store::Store, chat_id: &str, role: &str, content: &str) {
    if content.trim().is_empty() {
        return;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    if let Err(error) = store.insert_chat_message(&id, chat_id, role, content, None, &now) {
        log::warn!("persist Codex {role} message for {chat_id}: {error}");
    }
}

fn format_rpc_error(method: &str, error: &Value) -> String {
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("unknown error")
        .trim();
    let details = error
        .get("data")
        .and_then(|d| d.get("details").or_else(|| d.get("message")))
        .and_then(Value::as_str)
        .or_else(|| error.get("data").and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let combined = match details {
        Some(details) if !message.eq_ignore_ascii_case(details) => {
            format!("{message}: {details}")
        }
        _ => message.to_string(),
    };
    let lowered = combined.to_ascii_lowercase();
    if lowered.contains("login")
        || lowered.contains("logged in")
        || lowered.contains("logged out")
        || lowered.contains("sign in")
        || lowered.contains("sign-in")
        || lowered.contains("auth")
        || lowered.contains("unauthorized")
        || lowered.contains("api key")
        || lowered.contains("401")
    {
        return format!(
            "Sign in to Codex before sending a turn (run `codex login`). {method} failed: {combined}"
        );
    }
    format!("Codex {method} failed: {combined}")
}

async fn write_json(stdin: &mut ChildStdin, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_string(value)
        .map_err(|error| format!("encode Codex frame: {error}"))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|error| format!("write to Codex app-server stdin: {error}"))?;
    stdin
        .flush()
        .await
        .map_err(|error| format!("flush Codex app-server stdin: {error}"))
}

async fn send_request(
    stdin: &mut ChildStdin,
    id: u64,
    method: &str,
    params: Value,
) -> Result<(), String> {
    write_json(
        stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }),
    )
    .await
}

async fn next_line_or_cancel(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
) -> Result<Option<String>, String> {
    loop {
        if cancel.load(Ordering::Relaxed) || harness_cancelled.load(Ordering::Relaxed) {
            return Err("Codex turn cancelled.".to_string());
        }
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_millis(100), reader.read_line(&mut line)).await {
            Ok(Ok(0)) => return Ok(None),
            Ok(Ok(_)) => return Ok(Some(line)),
            Ok(Err(error)) => return Err(format!("read from Codex app-server stdout: {error}")),
            Err(_) => continue,
        }
    }
}

struct TurnEvents<'a> {
    session_id: SessionId,
    tx: &'a mpsc::Sender<HarnessServerEvent>,
    reasoning_started: bool,
    reasoning_text: String,
    assistant_text: String,
    started_tools: BTreeSet<String>,
    tool_output: HashMap<String, String>,
    turn_completed: bool,
    turn_error: Option<String>,
    seen_delta: bool,
}

impl<'a> TurnEvents<'a> {
    fn new(session_id: SessionId, tx: &'a mpsc::Sender<HarnessServerEvent>) -> Self {
        Self {
            session_id,
            tx,
            reasoning_started: false,
            reasoning_text: String::new(),
            assistant_text: String::new(),
            started_tools: BTreeSet::new(),
            tool_output: HashMap::new(),
            turn_completed: false,
            turn_error: None,
            seen_delta: false,
        }
    }

    async fn send(&self, event: HarnessServerEvent) {
        let _ = self.tx.send(event).await;
    }

    async fn assistant(&mut self, delta: String) {
        if delta.is_empty() {
            return;
        }
        self.finish_reasoning().await;
        self.assistant_text.push_str(&delta);
        self.send(HarnessServerEvent::AssistantDelta {
            session_id: self.session_id.clone(),
            delta,
        })
        .await;
    }

    async fn reasoning(&mut self, delta: String) {
        if delta.is_empty() {
            return;
        }
        if !self.reasoning_started {
            self.reasoning_started = true;
            self.send(HarnessServerEvent::ReasoningStarted {
                session_id: self.session_id.clone(),
                step: 0,
                mode: "contemplating".to_string(),
            })
            .await;
        }
        self.reasoning_text.push_str(&delta);
        self.send(HarnessServerEvent::ReasoningDelta {
            session_id: self.session_id.clone(),
            delta,
        })
        .await;
    }

    async fn finish_reasoning(&mut self) {
        if !self.reasoning_started {
            return;
        }
        self.reasoning_started = false;
        let content = std::mem::take(&mut self.reasoning_text);
        self.send(HarnessServerEvent::ReasoningDone {
            session_id: self.session_id.clone(),
            step: 0,
            mode: "contemplating".to_string(),
            content,
            decision: "\"execute\"".to_string(),
        })
        .await;
    }

    async fn tool_start(&mut self, id: String, name: String, arguments: Value) {
        if self.started_tools.insert(id.clone()) {
            self.send(HarnessServerEvent::ToolCallStarted {
                session_id: self.session_id.clone(),
                id,
                name,
                arguments,
                auto_approved_sensitive: false,
            })
            .await;
        }
    }

    async fn tool_finish(&mut self, id: String, result: String, failed: bool) {
        self.started_tools.remove(&id);
        if failed {
            self.send(HarnessServerEvent::ToolCallError {
                session_id: self.session_id.clone(),
                id,
                message: result,
            })
            .await;
        } else {
            self.send(HarnessServerEvent::ToolCallFinished {
                session_id: self.session_id.clone(),
                id,
                result,
            })
            .await;
        }
    }

    async fn handle_notification(&mut self, method: &str, params: &Value) {
        match method {
            "item/agentMessage/delta" => {
                if let Some(delta) = params.get("delta").and_then(Value::as_str) {
                    self.seen_delta = true;
                    self.assistant(delta.to_string()).await;
                }
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                if let Some(delta) = params.get("delta").and_then(Value::as_str) {
                    self.reasoning(delta.to_string()).await;
                }
            }
            "item/commandExecution/outputDelta" => {
                let id = params
                    .get("itemId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if let Some(delta) = params.get("delta").and_then(Value::as_str) {
                    self.tool_output.entry(id).or_default().push_str(delta);
                }
            }
            "item/started" => {
                if let Some(item) = params.get("item") {
                    let id = item
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_string();
                    let kind = item.get("type").and_then(Value::as_str).unwrap_or("tool");
                    let (name, arguments) = match kind {
                        "commandExecution" => (
                            "bash".to_string(),
                            json!({
                                "command": item.get("command").cloned().unwrap_or(Value::Null),
                                "cwd": item.get("cwd").cloned().unwrap_or(Value::Null),
                            }),
                        ),
                        "fileChange" => (
                            "apply_patch".to_string(),
                            json!({ "changes": item.get("changes").cloned().unwrap_or(json!([])) }),
                        ),
                        "mcpToolCall" | "dynamicToolCall" => (
                            item.get("tool")
                                .or_else(|| item.get("name"))
                                .and_then(Value::as_str)
                                .unwrap_or(kind)
                                .to_string(),
                            item.get("arguments").cloned().unwrap_or_else(|| json!({})),
                        ),
                        "webSearch" => (
                            "web_search".to_string(),
                            json!({ "query": item.get("query").cloned().unwrap_or(Value::Null) }),
                        ),
                        _ => (kind.to_string(), item.get("arguments").cloned().unwrap_or_else(|| json!({}))),
                    };
                    self.tool_start(id, name, arguments).await;
                }
            }
            "item/completed" => {
                if let Some(item) = params.get("item") {
                    let id = item
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_string();
                    let kind = item.get("type").and_then(Value::as_str).unwrap_or("tool");
                    if kind == "agentMessage" {
                        if !self.seen_delta {
                            if let Some(text) = item.get("text").and_then(Value::as_str) {
                                self.assistant(text.to_string()).await;
                            }
                        }
                        return;
                    }
                    if kind == "reasoning" {
                        self.finish_reasoning().await;
                        return;
                    }
                    let status = item.get("status").and_then(Value::as_str).unwrap_or("completed");
                    let failed = matches!(status, "failed" | "declined" | "cancelled" | "interrupted");
                    let result = if kind == "commandExecution" {
                        self.tool_output
                            .remove(&id)
                            .filter(|output| !output.is_empty())
                            .or_else(|| {
                                item.get("aggregatedOutput")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                            .or_else(|| {
                                item.get("error")
                                    .and_then(|error| error.get("message"))
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                            .unwrap_or_default()
                    } else if kind == "mcpToolCall" || kind == "dynamicToolCall" {
                        item.get("result")
                            .or_else(|| item.get("output"))
                            .map(render_value)
                            .or_else(|| {
                                item.get("error")
                                    .and_then(|error| error.get("message"))
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                            .unwrap_or_default()
                    } else if kind == "fileChange" {
                        item.get("status").and_then(Value::as_str).unwrap_or("completed").to_string()
                    } else {
                        item.get("result").map(render_value).unwrap_or_default()
                    };
                    self.tool_finish(id, result, failed).await;
                }
            }
            "thread/tokenUsage/updated" => {
                let Some(last) = params
                    .get("tokenUsage")
                    .and_then(|usage| usage.get("last"))
                else {
                    return;
                };
                let input = last
                    .get("inputTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output = last
                    .get("outputTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cached = last
                    .get("cachedInputTokens")
                    .and_then(Value::as_u64);
                self.send(HarnessServerEvent::TokenUsage {
                    session_id: self.session_id.clone(),
                    chat_id: self.session_id.0.clone(),
                    input,
                    cached,
                    output,
                })
                .await;
            }
            "turn/completed" => {
                self.finish_reasoning().await;
                self.turn_completed = true;
                if let Some(turn) = params.get("turn") {
                    let status = turn
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("completed");
                    if matches!(status, "failed" | "error") {
                        let message = turn
                            .get("error")
                            .and_then(|error| error.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("Codex ended the turn with an error.")
                            .to_string();
                        self.turn_error = Some(format_rpc_error("turn/completed", &json!({ "message": message })));
                    } else if matches!(status, "interrupted" | "cancelled") {
                        self.turn_error = Some("Codex turn was interrupted.".to_string());
                    }
                }
            }
            "error" => {
                self.finish_reasoning().await;
                let message = params
                    .get("error")
                    .and_then(|error| error.get("message"))
                    .or_else(|| params.get("message"))
                    .and_then(Value::as_str)
                    .or_else(|| params.as_str())
                    .unwrap_or("Codex reported an error.");
                self.turn_error = Some(format_rpc_error("error", &json!({ "message": message })));
            }
            _ => {}
        }
    }
}

fn render_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

async fn respond_client_request(
    stdin: &mut ChildStdin,
    id: &Value,
    method: &str,
    params: &Value,
    permission_mode: &str,
) -> Result<(), String> {
    let result = match method {
        "item/commandExecution/requestApproval"
        | "item/fileChange/requestApproval"
        | "execCommandApproval"
        | "applyPatchApproval" => {
            if permission_mode == "always-approve" {
                json!({ "decision": "acceptForSession" })
            } else {
                json!({ "decision": "accept" })
            }
        }
        "item/permissions/requestApproval" => {
            let permissions = params.get("permissions").cloned().unwrap_or_else(|| json!({}));
            json!({ "permissions": permissions, "scope": "turn" })
        }
        "item/tool/requestUserInput" => {
            json!({ "answers": {} })
        }
        _ => {
            return write_json(
                stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("method not supported by Goble: {method}") },
                }),
            )
            .await;
        }
    };
    write_json(
        stdin,
        &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn wait_response(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    expected_id: u64,
    method: &str,
    permission_mode: &str,
    events: &mut TurnEvents<'_>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
) -> Result<Value, String> {
    loop {
        let Some(line) = next_line_or_cancel(reader, cancel, harness_cancelled).await? else {
            return Err(format!(
                "Codex harness exited before answering {method}.{}",
                stderr_suffix(stderr)
            ));
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(id) = message.get("id") {
            if id.as_u64() == Some(expected_id) {
                if let Some(error) = message.get("error") {
                    return Err(format_rpc_error(method, error));
                }
                return Ok(message.get("result").cloned().unwrap_or(Value::Null));
            }
            if let Some(method) = message.get("method").and_then(Value::as_str) {
                respond_client_request(
                    stdin,
                    id,
                    method,
                    message.get("params").unwrap_or(&Value::Null),
                    permission_mode,
                )
                .await?;
            }
            continue;
        }
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            events
                .handle_notification(method, message.get("params").unwrap_or(&Value::Null))
                .await;
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn rpc_request(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    id: u64,
    method: &str,
    params: Value,
    permission_mode: &str,
    events: &mut TurnEvents<'_>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
) -> Result<Value, String> {
    send_request(stdin, id, method, params).await?;
    wait_response(
        reader,
        stdin,
        id,
        method,
        permission_mode,
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await
}

fn runtime_policy(permission_mode: &str) -> (Value, Value, &'static str) {
    match permission_mode {
        "always-approve" => (
            json!({
                "granular": {
                    "mcp_elicitations": true,
                    "request_permissions": false,
                    "rules": false,
                    "sandbox_approval": false,
                    "skill_approval": false
                }
            }),
            json!({ "type": "dangerFullAccess" }),
            "user",
        ),
        "plan" | "auto-review" => (
            json!("untrusted"),
            json!({ "type": "readOnly" }),
            "user",
        ),
        _ => (
            json!("on-request"),
            json!({ "type": "workspaceWrite" }),
            "user",
        ),
    }
}

async fn run_turn(
    config: CodexHarnessConfig,
    turn: HarnessTurn,
    tx: mpsc::Sender<HarnessServerEvent>,
    cancel: Arc<AtomicBool>,
    harness_cancelled: Arc<AtomicBool>,
    store: Option<goble_core::store::Store>,
) -> Result<(), String> {
    let mut command = Command::new(&config.command);
    command
        .args(&config.args)
        .env("CODEX_INTERNAL_ORIGINATOR_OVERRIDE", "Goble")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = turn
        .workspace_dir
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
    {
        command.current_dir(dir);
    }
    for (key, value) in &config.env {
        command.env(key, value);
    }

    let mut child = ProcessGroupChild::spawn(&mut command).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound
            || error.to_string().contains("No such file")
        {
            missing_cli_message(&config.command)
        } else {
            format!(
                "Could not start Codex harness `{}`: {error}",
                config.command
            )
        }
    })?;
    let child_ref = child.child_mut();
    let mut stdin = child_ref
        .stdin
        .take()
        .ok_or_else(|| "Codex harness stdin is not piped.".to_string())?;
    let stdout = child_ref
        .stdout
        .take()
        .ok_or_else(|| "Codex harness stdout is not piped.".to_string())?;
    let stderr_pipe = child_ref
        .stderr
        .take()
        .ok_or_else(|| "Codex harness stderr is not piped.".to_string())?;
    let stderr_tail = Arc::new(Mutex::new(String::new()));
    {
        let tail = Arc::clone(&stderr_tail);
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr_pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut buffer = tail.lock().unwrap_or_else(|poison| poison.into_inner());
                if !buffer.is_empty() {
                    buffer.push('\n');
                }
                buffer.push_str(&line);
                if buffer.len() > 4000 {
                    let keep_from = buffer.len() - 4000;
                    let boundary = buffer
                        .char_indices()
                        .find(|(index, _)| *index >= keep_from)
                        .map(|(index, _)| index)
                        .unwrap_or(0);
                    *buffer = buffer[boundary..].to_string();
                }
            }
        });
    }

    let mut reader = BufReader::new(stdout);
    let mut events = TurnEvents::new(turn.session_id.clone(), &tx);
    let mut next_id = 0u64;
    let permission_mode = turn.permission_mode.clone();

    let result = match tokio::time::timeout(
        config.turn_timeout,
        run_protocol(
            &turn,
            &mut reader,
            &mut stdin,
            &mut events,
            &permission_mode,
            &cancel,
            &harness_cancelled,
            &stderr_tail,
            &mut next_id,
        ),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err(format!(
            "Codex harness turn timed out after {:?}.",
            config.turn_timeout
        )),
    };

    // Always kill the process group and reap it (bounded) before settling the
    // turn, including on protocol errors, cancellation and timeout.
    child.terminate(config.kill_timeout).await;

    match result {
        Ok(()) => {
            events.finish_reasoning().await;
            if let Some(store) = &store {
                persist_message(store, &turn.session_id.0, "assistant", &events.assistant_text);
            }
            events
                .send(HarnessServerEvent::Done {
                    session_id: turn.session_id.clone(),
                })
                .await;
        }
        Err(error) => {
            if let Some(store) = &store {
                persist_message(store, &turn.session_id.0, "assistant", &events.assistant_text);
            }
            return Err(error);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_protocol(
    turn: &HarnessTurn,
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    events: &mut TurnEvents<'_>,
    permission_mode: &str,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
    next_id: &mut u64,
) -> Result<(), String> {
    *next_id += 1;
    rpc_request(
        reader,
        stdin,
        *next_id,
        "initialize",
        json!({
            "clientInfo": {
                "name": "goble",
                "title": "Goble",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "capabilities": { "experimentalApi": true },
        }),
        permission_mode,
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await?;
    write_json(
        stdin,
        &json!({ "jsonrpc": "2.0", "method": "initialized" }),
    )
    .await?;

    let cwd = turn
        .workspace_dir
        .clone()
        .filter(|dir| !dir.trim().is_empty())
        .unwrap_or_else(|| {
            std::env::current_dir()
                .map(|dir| dir.to_string_lossy().to_string())
                .unwrap_or_else(|_| ".".to_string())
        });
    let (approval_policy, sandbox_policy, reviewer) = runtime_policy(permission_mode);
    let model = turn
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty() && *model != "default");
    *next_id += 1;
    let mut thread_params = json!({
        "cwd": cwd,
        "approvalPolicy": approval_policy,
        "sandbox": sandbox_policy,
        "approvalsReviewer": reviewer,
        "config": {},
    });
    if let Some(model) = model {
        if let Some(object) = thread_params.as_object_mut() {
            object.insert("model".to_string(), json!(model));
        }
    }
    let thread_response = rpc_request(
        reader,
        stdin,
        *next_id,
        "thread/start",
        thread_params,
        permission_mode,
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await?;
    let thread_id = thread_response
        .get("thread")
        .and_then(|thread| thread.get("id"))
        .or_else(|| thread_response.get("threadId"))
        .or_else(|| thread_response.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "Codex thread/start returned no thread id.".to_string())?
        .to_string();

    let effort = turn
        .thinking
        .as_deref()
        .map(str::trim)
        .filter(|effort| !effort.is_empty() && *effort != "on" && *effort != "off");
    *next_id += 1;
    let mut turn_params = json!({
        "threadId": thread_id,
        "input": [{ "type": "text", "text": turn.goal }],
        "cwd": cwd,
        "summary": "auto",
        "approvalPolicy": approval_policy,
        "sandboxPolicy": sandbox_policy,
        "approvalsReviewer": reviewer,
    });
    if let Some(object) = turn_params.as_object_mut() {
        if let Some(model) = model {
            object.insert("model".to_string(), json!(model));
        }
        if let Some(effort) = effort {
            object.insert("effort".to_string(), json!(effort));
        }
    }
    let started = rpc_request(
        reader,
        stdin,
        *next_id,
        "turn/start",
        turn_params,
        permission_mode,
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await?;
    if let Some(error) = started.get("error").filter(|value| !value.is_null()) {
        return Err(format_rpc_error("turn/start", error));
    }

    while !events.turn_completed {
        let Some(line) = next_line_or_cancel(reader, cancel, harness_cancelled).await? else {
            let suffix = stderr_suffix(stderr);
            if let Some(error) = events.turn_error.clone() {
                return Err(error);
            }
            return Err(format!(
                "Codex harness exited before the turn completed.{suffix}"
            ));
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(id) = message.get("id") {
            if let Some(method) = message.get("method").and_then(Value::as_str) {
                respond_client_request(
                    stdin,
                    id,
                    method,
                    message.get("params").unwrap_or(&Value::Null),
                    permission_mode,
                )
                .await?;
            }
            continue;
        }
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            events
                .handle_notification(method, message.get("params").unwrap_or(&Value::Null))
                .await;
        }
        if let Some(error) = events.turn_error.clone().filter(|_| events.turn_completed) {
            return Err(error);
        }
    }
    if let Some(error) = events.turn_error.clone() {
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::path::{Path, PathBuf};

    fn mock_script(dir: &Path) -> PathBuf {
        let path = dir.join("mock-codex");
        let script = r#"#!/usr/bin/env python3
import json, os, sys

log_path = os.environ.get("MOCK_CODEX_LOG")
def record(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry) + "\n")

record({"kind": "spawn", "argv": sys.argv[1:], "env": {k: os.environ.get(k, "") for k in ("OPENAI_API_KEY", "MOCK_ENV")}})

current_model = None
current_effort = None
thread_id = "codex-thread-1"

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    mid = msg.get("id")
    params = msg.get("params") or {}
    record({"kind": "frame", "method": method, "id": mid, "params": params})
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"userAgent": "codex-cli/0.160.0", "codexHome": "/tmp/.codex"}})
    elif method == "initialized":
        continue
    elif method == "thread/start":
        current_model = params.get("model")
        send({"jsonrpc": "2.0", "id": mid, "result": {"thread": {"id": thread_id, "model": current_model}, "model": current_model}})
    elif method == "turn/start":
        current_model = params.get("model") or current_model
        current_effort = params.get("effort")
        turn_id = "turn-1"
        send({"jsonrpc": "2.0", "id": mid, "result": {"turn": {"id": turn_id, "status": "inProgress"}}})
        tree_file = os.environ.get("MOCK_CODEX_TREE")
        if tree_file:
            import subprocess, time
            child = subprocess.Popen(["sleep", "300"])
            with open(tree_file, "w", encoding="utf-8") as handle:
                handle.write("%d\n%d\n" % (os.getpid(), child.pid))
            while True:
                time.sleep(1)
        if os.environ.get("MOCK_CODEX_ERROR"):
            send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": thread_id, "turn": {"id": turn_id, "status": "failed", "error": {"message": "Not logged in"}}}})
            continue
        send({"jsonrpc": "2.0", "method": "turn/started", "params": {"threadId": thread_id, "turn": {"id": turn_id}}})
        send({"jsonrpc": "2.0", "method": "item/reasoning/summaryTextDelta", "params": {"threadId": thread_id, "turnId": turn_id, "itemId": "r1", "summaryIndex": 0, "delta": "Thinking via Codex."}})
        send({"jsonrpc": "2.0", "method": "item/started", "params": {"threadId": thread_id, "turnId": turn_id, "startedAtMs": 1, "item": {"id": "c1", "type": "commandExecution", "command": "echo hi", "status": "inProgress"}}})
        send({"jsonrpc": "2.0", "method": "item/commandExecution/outputDelta", "params": {"threadId": thread_id, "turnId": turn_id, "itemId": "c1", "delta": "hi\n"}})
        send({"jsonrpc": "2.0", "method": "item/completed", "params": {"threadId": thread_id, "turnId": turn_id, "completedAtMs": 2, "item": {"id": "c1", "type": "commandExecution", "command": "echo hi", "status": "completed", "aggregatedOutput": "hi\n"}}})
        text = "Codex app-server ran %s (%s)" % (current_model, current_effort)
        send({"jsonrpc": "2.0", "method": "item/agentMessage/delta", "params": {"threadId": thread_id, "turnId": turn_id, "itemId": "a1", "delta": text}})
        send({"jsonrpc": "2.0", "method": "thread/tokenUsage/updated", "params": {"threadId": thread_id, "turnId": turn_id, "tokenUsage": {"last": {"inputTokens": 12, "cachedInputTokens": 2, "outputTokens": 5}, "total": {"inputTokens": 12, "cachedInputTokens": 2, "outputTokens": 5}}}})
        send({"jsonrpc": "2.0", "method": "item/completed", "params": {"threadId": thread_id, "turnId": turn_id, "completedAtMs": 3, "item": {"id": "a1", "type": "agentMessage", "text": text}}})
        send({"jsonrpc": "2.0", "method": "turn/completed", "params": {"threadId": thread_id, "turn": {"id": turn_id, "status": "completed"}}})
    elif mid is not None:
        send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32601, "message": "method not found"}})
"#;
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms).unwrap();
        }
        path
    }

    async fn collect(run: HarnessRun) -> Vec<HarnessServerEvent> {
        let mut events = Vec::new();
        let mut stream = run.events;
        while let Some(event) = stream.next().await {
            let terminal = matches!(
                event,
                HarnessServerEvent::Done { .. } | HarnessServerEvent::Error { .. }
            );
            events.push(event);
            if terminal {
                break;
            }
        }
        events
    }

    fn read_tree_pids(path: &Path) -> (u32, u32) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(path) {
                let pids: Vec<u32> = text
                    .lines()
                    .filter_map(|line| line.trim().parse().ok())
                    .collect();
                if pids.len() >= 2 {
                    return (pids[0], pids[1]);
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "fixture did not write parent/grandchild pids"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn process_alive(pid: u32) -> bool {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some(close) = stat.rfind(')') else {
            return true;
        };
        let state = stat[close + 1..]
            .split_whitespace()
            .next()
            .unwrap_or("R");
        !matches!(state, "Z" | "X" | "x")
    }

    async fn assert_process_gone(pid: u32) {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if !process_alive(pid) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("process {pid} survived cleanup");
    }

    #[tokio::test]
    async fn codex_app_server_runs_selected_model_variant_and_streams_events() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_CODEX_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("OPENAI_API_KEY".to_string(), "sk-test".to_string());
        env.insert("MOCK_ENV".to_string(), "forwarded".to_string());
        let harness = CodexHarness::new(
            CodexHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("codex"), SessionId::new("chat-codex"), "Say hi through Codex");
        turn.model = Some("gpt-6-astra".to_string());
        turn.thinking = Some("high".to_string());
        turn.workspace_dir = Some(dir.path().to_string_lossy().to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::AssistantDelta { delta, .. }
                if delta == "Codex app-server ran gpt-6-astra (high)"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::ToolCallFinished { id, result, .. } if id == "c1" && result == "hi\n"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::TokenUsage { input: 12, cached: Some(2), output: 5, .. }
        )), "{events:?}");
        assert!(matches!(events.last(), Some(HarnessServerEvent::Done { .. })));

        let frames: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let spawn = frames.iter().find(|frame| frame["kind"] == "spawn").unwrap();
        assert_eq!(spawn["argv"][0], "app-server");
        assert_eq!(spawn["env"]["OPENAI_API_KEY"], "sk-test");
        assert_eq!(spawn["env"]["MOCK_ENV"], "forwarded");
        assert!(frames.iter().any(|frame| frame["method"] == "initialize"));
        assert!(frames.iter().any(|frame| frame["method"] == "initialized"));
        assert!(frames.iter().any(|frame| frame["method"] == "thread/start" && frame["params"]["model"] == "gpt-6-astra"));
        assert!(frames.iter().any(|frame| {
            frame["method"] == "turn/start"
                && frame["params"]["model"] == "gpt-6-astra"
                && frame["params"]["effort"] == "high"
                && frame["params"]["input"][0]["text"] == "Say hi through Codex"
        }));
    }

    #[tokio::test]
    async fn missing_codex_cli_surfaces_install_and_login_error() {
        let dir = tempfile::tempdir().unwrap();
        let harness = CodexHarness::new(
            CodexHarnessConfig::new().with_command(dir.path().join("no-such-codex").to_string_lossy()),
        )
        .unwrap();
        let turn = HarnessTurn::new(HarnessId::new("codex"), SessionId::new("chat-missing"), "hello");
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("missing codex is an error event");
        assert!(message.contains("Codex CLI"), "{message}");
        assert!(message.contains("not found"), "{message}");
        assert!(message.contains("codex login"), "{message}");
    }

    #[tokio::test]
    async fn codex_auth_failure_is_surfaced_as_sign_in_error() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let mut env = BTreeMap::new();
        env.insert("MOCK_CODEX_ERROR".to_string(), "1".to_string());
        let harness = CodexHarness::new(
            CodexHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("codex"), SessionId::new("chat-auth"), "hello");
        turn.model = Some("gpt-6-astra".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("auth failure is an error event");
        assert!(message.contains("Sign in to Codex"), "{message}");
    }
    #[tokio::test]
    async fn codex_turn_timeout_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert(
            "MOCK_CODEX_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let config = CodexHarnessConfig::new()
            .with_command(script.to_string_lossy().to_string())
            .with_env(env)
            .with_turn_timeout(Duration::from_millis(500))
            .with_kill_timeout(Duration::from_secs(2));
        let harness = CodexHarness::new(config).unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("codex"),
            SessionId::new("chat-tree-timeout"),
            "hang",
        );
        let events = tokio::time::timeout(
            Duration::from_secs(5),
            collect(harness.run(turn, Arc::new(AtomicBool::new(false)))),
        )
        .await
        .expect("timed out turn settles promptly");
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("timeout error event");
        assert!(message.contains("timed out"), "{message}");
        let (parent, grandchild) = read_tree_pids(&pid_file);
        assert_process_gone(parent).await;
        assert_process_gone(grandchild).await;
    }

    #[tokio::test]
    async fn codex_cancel_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert(
            "MOCK_CODEX_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let harness = CodexHarness::new(
            CodexHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("codex"),
            SessionId::new("chat-tree-cancel"),
            "hang",
        );
        let run = harness.run(turn, Arc::new(AtomicBool::new(false)));
        let (parent, grandchild) = tokio::task::spawn_blocking({
            let pid_file = pid_file.clone();
            move || read_tree_pids(&pid_file)
        })
        .await
        .unwrap();
        harness.cancel();
        let events = tokio::time::timeout(Duration::from_secs(5), collect(run))
            .await
            .expect("cancelled turn settles promptly");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::Error { message, .. } if message.contains("cancelled")
        )));
        assert_process_gone(parent).await;
        assert_process_gone(grandchild).await;
    }

}
