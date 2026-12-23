//! Claude Code (and Cursor CLI) stream-json harness adapter.
//!
//! t3code's Claude provider drives the Claude Code CLI through the Agent SDK;
//! this crate speaks the CLI's own stable stream-json wire directly: spawn
//! `claude --print --output-format stream-json --input-format stream-json
//! --verbose --include-partial-messages`, pass the selected model and effort,
//! resume the per-chat session, stream partial text/thinking and tool events,
//! emit result token usage, and report install/sign-in errors clearly.
//!
//! The Cursor CLI exposes the same stream-json shape (t3code's Cursor provider
//! is a Node SDK runner, which is not available to the Rust daemon), so the
//! same adapter is configured for `cursor-agent` rather than duplicating the
//! framing.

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
use tokio::process::Command;
use tokio::sync::mpsc;

#[derive(Clone, Debug)]
pub struct ClaudeHarnessConfig {
    pub id: String,
    pub display_name: String,
    pub command: String,
    /// Provider CLI family: `claude` or `cursor`.
    pub flavor: ClaudeFlavor,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub missing_hint: String,
    pub sign_in_hint: String,
    /// Wall-clock limit for one turn (spawn through terminal event).
    pub turn_timeout: Duration,
    /// Bound on waiting for a killed child process group to be reaped.
    pub kill_timeout: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaudeFlavor {
    Claude,
    Cursor,
}

impl ClaudeHarnessConfig {
    pub fn claude() -> Self {
        Self {
            id: "claude".to_string(),
            display_name: "Claude".to_string(),
            command: "claude".to_string(),
            flavor: ClaudeFlavor::Claude,
            args: vec![
                "--print".to_string(),
                "--output-format".to_string(),
                "stream-json".to_string(),
                "--verbose".to_string(),
                "--include-partial-messages".to_string(),
                "--input-format".to_string(),
                "stream-json".to_string(),
            ],
            env: BTreeMap::new(),
            missing_hint:
                "Install Claude Code and run `claude auth login` before sending a turn.".to_string(),
            sign_in_hint: " (run `claude auth login`)".to_string(),
            turn_timeout: DEFAULT_TURN_TIMEOUT,
            kill_timeout: DEFAULT_KILL_TIMEOUT,
        }
    }

    pub fn cursor() -> Self {
        Self {
            id: "cursor".to_string(),
            display_name: "Cursor".to_string(),
            command: "cursor-agent".to_string(),
            flavor: ClaudeFlavor::Cursor,
            args: vec![
                "--print".to_string(),
                "--output-format".to_string(),
                "stream-json".to_string(),
            ],
            env: BTreeMap::new(),
            missing_hint:
                "Install Cursor CLI (`cursor-agent`) and run `cursor-agent login` before sending a turn."
                    .to_string(),
            sign_in_hint: " (run `cursor-agent login`)".to_string(),
            turn_timeout: DEFAULT_TURN_TIMEOUT,
            kill_timeout: DEFAULT_KILL_TIMEOUT,
        }
    }

    pub fn with_command(mut self, command: impl Into<String>) -> Self {
        self.command = command.into();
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

pub struct ClaudeHarness {
    config: ClaudeHarnessConfig,
    store: Option<goble_core::store::Store>,
    active_cancels: Mutex<Vec<Weak<AtomicBool>>>,
    sessions: Arc<Mutex<HashMap<String, String>>>,
}

impl ClaudeHarness {
    pub fn new(config: ClaudeHarnessConfig) -> anyhow::Result<Self> {
        if config.command.trim().is_empty() {
            anyhow::bail!("{} harness requires a command", config.display_name);
        }
        Ok(Self {
            config,
            store: None,
            active_cancels: Mutex::new(Vec::new()),
            sessions: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn with_store(mut self, store: goble_core::store::Store) -> Self {
        self.store = Some(store);
        self
    }

    pub fn config(&self) -> &ClaudeHarnessConfig {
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
        let sessions = Arc::clone(&self.sessions);
        let run_cancelled = Arc::new(AtomicBool::new(false));
        self.track_cancel(&run_cancelled);
        let harness_cancelled = Arc::clone(&run_cancelled);
        tokio::spawn(async move {
            let session_id = turn.session_id.clone();
            if let Some(store) = &store {
                persist_message(store, &session_id.0, "user", &turn.goal);
            }
            if let Err(message) = run_turn(
                config,
                turn,
                tx.clone(),
                cancel,
                harness_cancelled,
                store,
                sessions,
            )
            .await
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

impl HarnessRuntime for ClaudeHarness {
    fn id(&self) -> HarnessId {
        HarnessId::new(self.config.id.clone())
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

fn missing_cli_message(config: &ClaudeHarnessConfig) -> String {
    format!(
        "{} CLI `{}` was not found. {}",
        config.display_name, config.command, config.missing_hint
    )
}

fn sign_in_error(config: &ClaudeHarnessConfig, method: &str, detail: &str) -> String {
    format!(
        "Sign in to {} before sending a turn{}. {method} failed: {detail}",
        config.display_name, config.sign_in_hint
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
        log::warn!("persist harness {role} message for {chat_id}: {error}");
    }
}

fn normalize_effort(raw: &str) -> Option<String> {
    let normalized = raw.trim().to_ascii_lowercase().replace([' ', '_'], "-");
    if normalized.is_empty() || normalized == "on" || normalized == "off" {
        return None;
    }
    let mapped = match normalized.as_str() {
        "ultracode" => "xhigh",
        "ultrathink" => return None,
        "extra-high" | "x-high" | "xhigh" => "high",
        "maximum" => "max",
        other => other,
    };
    Some(mapped.to_string())
}

fn claude_permission_mode(mode: &str) -> &'static str {
    match mode {
        "always-approve" => "bypassPermissions",
        "plan" => "plan",
        "auto-review" | "manual" => "default",
        _ => "default",
    }
}

async fn next_line_or_cancel(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
) -> Result<Option<String>, String> {
    loop {
        if cancel.load(Ordering::Relaxed) || harness_cancelled.load(Ordering::Relaxed) {
            return Err("harness turn cancelled.".to_string());
        }
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_millis(100), reader.read_line(&mut line)).await {
            Ok(Ok(0)) => return Ok(None),
            Ok(Ok(_)) => return Ok(Some(line)),
            Ok(Err(error)) => return Err(format!("read from harness stdout: {error}")),
            Err(_) => continue,
        }
    }
}

struct CliTurn<'a> {
    config: &'a ClaudeHarnessConfig,
    session_id: SessionId,
    tx: &'a mpsc::Sender<HarnessServerEvent>,
    reasoning_started: bool,
    reasoning_text: String,
    assistant_text: String,
    started_tools: BTreeSet<String>,
    saw_stream_text: bool,
    native_session: Option<String>,
}

impl<'a> CliTurn<'a> {
    fn new(
        config: &'a ClaudeHarnessConfig,
        session_id: SessionId,
        tx: &'a mpsc::Sender<HarnessServerEvent>,
    ) -> Self {
        Self {
            config,
            session_id,
            tx,
            reasoning_started: false,
            reasoning_text: String::new(),
            assistant_text: String::new(),
            started_tools: BTreeSet::new(),
            saw_stream_text: false,
            native_session: None,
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

    fn check_auth_text(&self, text: &str) -> bool {
        let lowered = text.to_ascii_lowercase();
        lowered.contains("not logged in")
            || lowered.contains("sign in")
            || lowered.contains("sign-in")
            || lowered.contains("login required")
            || lowered.contains("authentication")
            || lowered.contains("invalid api key")
            || lowered.contains("unauthorized")
            || lowered.contains("401")
    }

    async fn handle_message(&mut self, message: &Value) -> Result<Option<String>, String> {
        let kind = message.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "system" => {
                if let Some(session) = message.get("session_id").and_then(Value::as_str) {
                    self.native_session = Some(session.to_string());
                }
                Ok(None)
            }
            "stream_event" => {
                let Some(event) = message.get("event") else {
                    return Ok(None);
                };
                match event.get("type").and_then(Value::as_str).unwrap_or("") {
                    "content_block_delta" => {
                        let Some(delta) = event.get("delta") else {
                            return Ok(None);
                        };
                        match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                            "text_delta" => {
                                if let Some(text) = delta.get("text").and_then(Value::as_str) {
                                    self.saw_stream_text = true;
                                    self.assistant(text.to_string()).await;
                                }
                            }
                            "thinking_delta" => {
                                if let Some(text) = delta.get("thinking").and_then(Value::as_str) {
                                    self.reasoning(text.to_string()).await;
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                Ok(None)
            }
            "assistant" => {
                let message_body = message.get("message").unwrap_or(&Value::Null);
                let blocks = message_body
                    .get("content")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for block in blocks {
                    match block.get("type").and_then(Value::as_str).unwrap_or("") {
                        "text" => {
                            if !self.saw_stream_text {
                                if let Some(text) = block.get("text").and_then(Value::as_str) {
                                    self.assistant(text.to_string()).await;
                                }
                            }
                        }
                        "thinking" => {
                            if !self.reasoning_started {
                                if let Some(text) = block.get("thinking").and_then(Value::as_str) {
                                    self.reasoning(text.to_string()).await;
                                }
                            }
                        }
                        "tool_use" => {
                            let id = block
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("tool")
                                .to_string();
                            let name = block
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("tool")
                                .to_string();
                            let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                            self.tool_start(id, name, input).await;
                        }
                        _ => {}
                    }
                }
                self.saw_stream_text = false;
                Ok(None)
            }
            "user" => {
                let message_body = message.get("message").unwrap_or(&Value::Null);
                let blocks = message_body
                    .get("content")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for block in blocks {
                    if block.get("type").and_then(Value::as_str) == Some("tool_result") {
                        let id = block
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .unwrap_or("tool")
                            .to_string();
                        let failed = block
                            .get("is_error")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let result = block
                            .get("content")
                            .map(render_content)
                            .unwrap_or_default();
                        self.tool_finish(id, result, failed).await;
                    }
                }
                Ok(None)
            }
            "result" => {
                self.finish_reasoning().await;
                let is_error = message
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || message
                        .get("subtype")
                        .and_then(Value::as_str)
                        .is_some_and(|subtype| subtype.starts_with("error"));
                let result_text = message
                    .get("result")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let error_text = message
                    .get("error")
                    .and_then(|error| {
                        error
                            .as_str()
                            .map(str::to_string)
                            .or_else(|| {
                                error
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .map(str::to_string)
                            })
                    })
                    .or_else(|| {
                        if result_text.trim().is_empty() {
                            None
                        } else {
                            Some(result_text.clone())
                        }
                    });
                if let Some(usage) = message.get("usage") {
                    let input = usage.get("input_tokens").and_then(Value::as_u64).unwrap_or(0)
                        + usage
                            .get("cache_creation_input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                        + usage
                            .get("cache_read_input_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                    let output = usage
                        .get("output_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let cached = usage
                        .get("cache_read_input_tokens")
                        .and_then(Value::as_u64);
                    if input > 0 || output > 0 {
                        self.send(HarnessServerEvent::TokenUsage {
                            session_id: self.session_id.clone(),
                            chat_id: self.session_id.0.clone(),
                            input,
                            cached,
                            output,
                        })
                        .await;
                    }
                }
                if is_error {
                    let detail = error_text.unwrap_or_else(|| "turn failed".to_string());
                    if self.check_auth_text(&detail) {
                        return Err(sign_in_error(
                            self.config,
                            "session/prompt",
                            &detail,
                        ));
                    }
                    return Err(format!(
                        "{} turn failed: {detail}",
                        self.config.display_name
                    ));
                }
                if !result_text.trim().is_empty()
                    && !self.assistant_text.contains(&result_text)
                {
                    self.assistant(result_text).await;
                }
                Ok(Some("done".to_string()))
            }
            _ => Ok(None),
        }
    }
}

fn render_content(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text.clone()),
                Value::Object(object) => object
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

async fn run_turn(
    config: ClaudeHarnessConfig,
    turn: HarnessTurn,
    tx: mpsc::Sender<HarnessServerEvent>,
    cancel: Arc<AtomicBool>,
    harness_cancelled: Arc<AtomicBool>,
    store: Option<goble_core::store::Store>,
    sessions: Arc<Mutex<HashMap<String, String>>>,
) -> Result<(), String> {
    let mut command = Command::new(&config.command);
    command
        .args(&config.args)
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
    if config.flavor == ClaudeFlavor::Claude {
        command.env("CLAUDE_CODE_ENTRYPOINT", "goble");
        for name in [
            "CLAUDECODE",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_CODE_HOST_SESSION_ID",
            "CLAUDE_CODE_CHILD_SESSION",
            "CLAUDE_CODE_SESSION_ATTENDED",
            "CLAUDE_CODE_MESSAGING_SOCKET",
            "CLAUDE_CODE_MESSAGING_TOKEN",
            "CLAUDE_CODE_EXECPATH",
            "CLAUDE_CODE_DESKTOP_APP_VERSION",
            "CLAUDE_EFFORT",
            "CLAUDE_PID",
            "CLAUDE_AGENT_SDK_VERSION",
        ] {
            command.env_remove(name);
        }
    }
    for (key, value) in &config.env {
        command.env(key, value);
    }

    let model = turn
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty() && *model != "default");
    if let Some(model) = model {
        command.arg("--model").arg(model);
    }
    if let Some(effort) = turn
        .thinking
        .as_deref()
        .and_then(normalize_effort)
    {
        command.arg("--effort").arg(effort);
    }
    if config.flavor == ClaudeFlavor::Claude {
        let mode = claude_permission_mode(&turn.permission_mode);
        command.arg("--permission-mode").arg(mode);
        if mode == "bypassPermissions" {
            command.arg("--dangerously-skip-permissions");
        }
    } else if turn.permission_mode == "always-approve" {
        command.arg("--force");
    }
    let resume = sessions
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&turn.session_id.0)
        .cloned();
    let new_session_id = if config.flavor == ClaudeFlavor::Claude {
        if let Some(resume) = resume {
            command.arg("--resume").arg(resume);
            None
        } else {
            let id = uuid::Uuid::new_v4().to_string();
            command.arg("--session-id").arg(&id);
            Some(id)
        }
    } else {
        if let Some(resume) = resume {
            command.arg("--resume").arg(resume);
        }
        None
    };

    let prompt_via_stdin = config.flavor == ClaudeFlavor::Claude;
    if !prompt_via_stdin {
        command.arg(&turn.goal);
    }

    let mut child = ProcessGroupChild::spawn(&mut command).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound
            || error.to_string().contains("No such file")
        {
            missing_cli_message(&config)
        } else {
            format!(
                "Could not start {} harness `{}`: {error}",
                config.display_name, config.command
            )
        }
    })?;
    let child_ref = child.child_mut();
    let mut stdin = child_ref
        .stdin
        .take()
        .ok_or_else(|| format!("{} harness stdin is not piped.", config.display_name))?;
    let stdout = child_ref
        .stdout
        .take()
        .ok_or_else(|| format!("{} harness stdout is not piped.", config.display_name))?;
    let stderr_pipe = child_ref
        .stderr
        .take()
        .ok_or_else(|| format!("{} harness stderr is not piped.", config.display_name))?;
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
    let mut turn_events = CliTurn::new(&config, turn.session_id.clone(), &tx);
    let mut finished = false;
    let result = match tokio::time::timeout(config.turn_timeout, async {
        if prompt_via_stdin {
            let mut input = json!({
                "type": "user",
                "message": {
                    "role": "user",
                    "content": [{ "type": "text", "text": turn.goal }],
                },
                "parent_tool_use_id": Value::Null,
            });
            if let Some(id) = new_session_id.as_ref().filter(|id| !id.is_empty()) {
                if let Some(object) = input.as_object_mut() {
                    object.insert("session_id".to_string(), json!(id));
                }
            }
            let mut line = serde_json::to_string(&input)
                .map_err(|error| format!("encode Claude prompt: {error}"))?;
            line.push('\n');
            stdin
                .write_all(line.as_bytes())
                .await
                .map_err(|error| format!("write Claude prompt: {error}"))?;
            stdin
                .flush()
                .await
                .map_err(|error| format!("flush Claude prompt: {error}"))?;
        }

        loop {
            match next_line_or_cancel(&mut reader, &cancel, &harness_cancelled).await {
                Ok(Some(line)) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                        continue;
                    };
                    match turn_events.handle_message(&message).await {
                        Ok(Some(_)) => {
                            finished = true;
                            break Ok(());
                        }
                        Ok(None) => {}
                        Err(error) => break Err(error),
                    }
                }
                Ok(None) => {
                    let suffix = stderr_suffix(&stderr_tail);
                    break Err(format!(
                        "{} harness exited before the turn completed.{suffix}",
                        config.display_name
                    ));
                }
                Err(error) => break Err(error),
            }
        }
    })
    .await
    {
        Ok(result) => result,
        Err(_) => Err(format!(
            "{} harness turn timed out after {:?}.",
            config.display_name, config.turn_timeout
        )),
    };
    // Always kill the process group and reap it (bounded) before settling the
    // turn, including on protocol errors, cancellation and timeout.
    child.terminate(config.kill_timeout).await;

    if let Some(session) = turn_events.native_session.clone() {
        sessions
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(turn.session_id.0.clone(), session);
    } else if let Some(id) = new_session_id {
        sessions
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(turn.session_id.0.clone(), id);
    }

    match result {
        Ok(()) if finished => {
            turn_events.finish_reasoning().await;
            if let Some(store) = &store {
                persist_message(
                    store,
                    &turn.session_id.0,
                    "assistant",
                    &turn_events.assistant_text,
                );
            }
            let _ = tx
                .send(HarnessServerEvent::Done {
                    session_id: turn.session_id.clone(),
                })
                .await;
        }
        Ok(()) => {}
        Err(error) => {
            if let Some(store) = &store {
                persist_message(
                    store,
                    &turn.session_id.0,
                    "assistant",
                    &turn_events.assistant_text,
                );
            }
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::path::{Path, PathBuf};

    fn mock_script(dir: &Path) -> PathBuf {
        let path = dir.join("mock-claude");
        let script = r#"#!/usr/bin/env python3
import json, os, sys

log_path = os.environ.get("MOCK_CLAUDE_LOG")
def record(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry) + "\n")

record({"kind": "spawn", "argv": sys.argv[1:], "env": {k: os.environ.get(k, "") for k in ("ANTHROPIC_API_KEY", "CLAUDE_CODE_ENTRYPOINT", "MOCK_ENV")}})

prompt = None
model = "unknown"
effort = "none"
argv = sys.argv[1:]
for i, a in enumerate(argv):
    if a == "--model" and i + 1 < len(argv): model = argv[i + 1]
    if a == "--effort" and i + 1 < len(argv): effort = argv[i + 1]

if "--input-format" in argv:
    line = sys.stdin.readline()
    if line:
        msg = json.loads(line)
        record({"kind": "stdin", "message": msg})
        prompt = msg["message"]["content"][0]["text"]
else:
    prompt = argv[-1]

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

send({"type": "system", "subtype": "init", "session_id": "native-session-1"})
tree_file = os.environ.get("MOCK_CLAUDE_TREE")
if tree_file:
    import subprocess, time
    child = subprocess.Popen(["sleep", "300"])
    with open(tree_file, "w", encoding="utf-8") as handle:
        handle.write("%d\n%d\n" % (os.getpid(), child.pid))
    while True:
        time.sleep(1)
if os.environ.get("MOCK_CLAUDE_ERROR"):
    send({"type": "result", "subtype": "error_during_execution", "is_error": True, "result": "Not logged in", "session_id": "native-session-1"})
else:
    send({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "thinking_delta", "thinking": "Checking via CLI."}}})
    text = "%s harness ran %s (%s)" % (os.environ.get("MOCK_CLAUDE_LABEL", "Claude"), model, effort)
    send({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}})
    send({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": text}, {"type": "tool_use", "id": "tool-1", "name": "Read", "input": {"path": "README.md"}}]}})
    send({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "tool-1", "content": "read it"}]}})
    send({"type": "result", "subtype": "success", "is_error": False, "result": text, "session_id": "native-session-1", "usage": {"input_tokens": 20, "cache_read_input_tokens": 5, "output_tokens": 7}})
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
    async fn claude_cli_runs_selected_model_effort_and_streams_tool_usage() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_CLAUDE_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("ANTHROPIC_API_KEY".to_string(), "sk-ant-test".to_string());
        env.insert("MOCK_ENV".to_string(), "forwarded".to_string());
        let harness = ClaudeHarness::new(
            ClaudeHarnessConfig::claude()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("claude"), SessionId::new("chat-claude"), "Say hi through Claude");
        turn.model = Some("claude-opus-5-5".to_string());
        turn.thinking = Some("high".to_string());
        turn.workspace_dir = Some(dir.path().to_string_lossy().to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::AssistantDelta { delta, .. }
                if delta == "Claude harness ran claude-opus-5-5 (high)"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::ToolCallStarted { id, name, .. } if id == "tool-1" && name == "Read"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::ToolCallFinished { id, result, .. } if id == "tool-1" && result == "read it"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::TokenUsage { input: 25, cached: Some(5), output: 7, .. }
        )), "{events:?}");
        assert!(matches!(events.last(), Some(HarnessServerEvent::Done { .. })));

        let frames: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let spawn = frames.iter().find(|frame| frame["kind"] == "spawn").unwrap();
        let argv: Vec<String> = spawn["argv"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert!(argv.contains(&"--print".to_string()));
        assert!(argv.contains(&"--output-format".to_string()));
        assert!(argv.contains(&"--input-format".to_string()));
        assert!(argv.windows(2).any(|pair| pair == ["--model", "claude-opus-5-5"]));
        assert!(argv.windows(2).any(|pair| pair == ["--effort", "high"]));
        assert_eq!(spawn["env"]["ANTHROPIC_API_KEY"], "sk-ant-test");
        assert_eq!(spawn["env"]["CLAUDE_CODE_ENTRYPOINT"], "goble");
        assert_eq!(spawn["env"]["MOCK_ENV"], "forwarded");
        assert!(frames.iter().any(|frame| {
            frame["kind"] == "stdin" && frame["message"]["message"]["content"][0]["text"] == "Say hi through Claude"
        }));
    }

    #[tokio::test]
    async fn cursor_cli_runs_through_the_shared_stream_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_CLAUDE_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("MOCK_CLAUDE_LABEL".to_string(), "Cursor".to_string());
        let harness = ClaudeHarness::new(
            ClaudeHarnessConfig::cursor()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("cursor"), SessionId::new("chat-cursor"), "Say hi through Cursor");
        turn.model = Some("auto".to_string());
        turn.thinking = Some("medium".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::AssistantDelta { delta, .. }
                if delta == "Cursor harness ran auto (medium)"
        )), "{events:?}");
        assert!(matches!(events.last(), Some(HarnessServerEvent::Done { .. })));
        let frames: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let spawn = frames.iter().find(|frame| frame["kind"] == "spawn").unwrap();
        let argv: Vec<String> = spawn["argv"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert!(argv.contains(&"--print".to_string()));
        assert_eq!(argv.last().map(String::as_str), Some("Say hi through Cursor"));
    }

    #[tokio::test]
    async fn missing_claude_cli_surfaces_install_and_login_error() {
        let dir = tempfile::tempdir().unwrap();
        let harness = ClaudeHarness::new(
            ClaudeHarnessConfig::claude()
                .with_command(dir.path().join("no-such-claude").to_string_lossy()),
        )
        .unwrap();
        let turn = HarnessTurn::new(HarnessId::new("claude"), SessionId::new("chat-missing"), "hello");
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("missing claude is an error event");
        assert!(message.contains("Claude CLI"), "{message}");
        assert!(message.contains("not found"), "{message}");
        assert!(message.contains("claude auth login"), "{message}");
    }

    #[tokio::test]
    async fn claude_auth_failure_is_surfaced_as_sign_in_error() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let mut env = BTreeMap::new();
        env.insert("MOCK_CLAUDE_ERROR".to_string(), "1".to_string());
        let harness = ClaudeHarness::new(
            ClaudeHarnessConfig::claude()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("claude"), SessionId::new("chat-auth"), "hello");
        turn.model = Some("claude-opus-5-5".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("auth failure is an error event");
        assert!(message.contains("Sign in to Claude"), "{message}");
    }
    #[tokio::test]
    async fn claude_turn_timeout_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert(
            "MOCK_CLAUDE_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let config = ClaudeHarnessConfig::claude()
            .with_command(script.to_string_lossy().to_string())
            .with_env(env)
            .with_turn_timeout(Duration::from_millis(500))
            .with_kill_timeout(Duration::from_secs(2));
        let harness = ClaudeHarness::new(config).unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("claude"),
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
    async fn claude_cancel_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert(
            "MOCK_CLAUDE_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let harness = ClaudeHarness::new(
            ClaudeHarnessConfig::claude()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("claude"),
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
