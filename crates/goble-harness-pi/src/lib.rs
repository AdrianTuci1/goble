//! Pi coding agent RPC harness adapter.
//!
//! t3code's `provider-pi` drives `pi --mode rpc` with LF-delimited JSON
//! records: `get_state` / `set_model` / `set_thinking_level` / `prompt`
//! requests and `message_update` / `tool_execution_*` / `agent_settled`
//! events. This crate implements the turn path over that wire.

use std::collections::{BTreeMap, BTreeSet};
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
pub struct PiHarnessConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Wall-clock limit for one turn (spawn through terminal event).
    pub turn_timeout: Duration,
    /// Bound on waiting for a killed child process group to be reaped.
    pub kill_timeout: Duration,
}

impl Default for PiHarnessConfig {
    fn default() -> Self {
        Self {
            command: "pi".to_string(),
            args: vec!["--mode".to_string(), "rpc".to_string()],
            env: BTreeMap::new(),
            turn_timeout: DEFAULT_TURN_TIMEOUT,
            kill_timeout: DEFAULT_KILL_TIMEOUT,
        }
    }
}

impl PiHarnessConfig {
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

pub struct PiHarness {
    config: PiHarnessConfig,
    store: Option<goble_core::store::Store>,
    active_cancels: Mutex<Vec<Weak<AtomicBool>>>,
}

impl PiHarness {
    pub fn new(config: PiHarnessConfig) -> anyhow::Result<Self> {
        if config.command.trim().is_empty() {
            anyhow::bail!("Pi harness requires a command");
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

    pub fn config(&self) -> &PiHarnessConfig {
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

impl HarnessRuntime for PiHarness {
    fn id(&self) -> HarnessId {
        HarnessId::new("pi")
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
        "Pi CLI `{command}` was not found. Install Pi (`npm install -g --ignore-scripts @earendil-works/pi-coding-agent`) and sign in with `pi` before sending a turn."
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
        log::warn!("persist Pi {role} message for {chat_id}: {error}");
    }
}

fn format_error(operation: &str, detail: &str) -> String {
    let lowered = detail.to_ascii_lowercase();
    if lowered.contains("login")
        || lowered.contains("sign in")
        || lowered.contains("credentials")
        || lowered.contains("auth")
        || lowered.contains("api key")
    {
        return format!(
            "Sign in to Pi before sending a turn (run `pi` and use /login or configure an API key). Pi {operation} failed: {detail}"
        );
    }
    format!("Pi {operation} failed: {detail}")
}

async fn write_record(stdin: &mut ChildStdin, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_string(value)
        .map_err(|error| format!("encode Pi record: {error}"))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|error| format!("write to Pi stdin: {error}"))?;
    stdin
        .flush()
        .await
        .map_err(|error| format!("flush Pi stdin: {error}"))
}

async fn next_record_or_cancel(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
) -> Result<Option<Value>, String> {
    loop {
        if cancel.load(Ordering::Relaxed) || harness_cancelled.load(Ordering::Relaxed) {
            return Err("Pi turn cancelled.".to_string());
        }
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_millis(100), reader.read_line(&mut line)).await {
            Ok(Ok(0)) => return Ok(None),
            Ok(Ok(_)) => {
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(record) = serde_json::from_str::<Value>(trimmed) {
                    return Ok(Some(record));
                }
            }
            Ok(Err(error)) => return Err(format!("read from Pi stdout: {error}")),
            Err(_) => continue,
        }
    }
}

struct PiTurn<'a> {
    session_id: SessionId,
    tx: &'a mpsc::Sender<HarnessServerEvent>,
    reasoning_started: bool,
    reasoning_text: String,
    assistant_text: String,
    started_tools: BTreeSet<String>,
    settled: bool,
    failure: Option<String>,
}

impl<'a> PiTurn<'a> {
    fn new(session_id: SessionId, tx: &'a mpsc::Sender<HarnessServerEvent>) -> Self {
        Self {
            session_id,
            tx,
            reasoning_started: false,
            reasoning_text: String::new(),
            assistant_text: String::new(),
            started_tools: BTreeSet::new(),
            settled: false,
            failure: None,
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

    async fn handle_event(&mut self, record: &Value) {
        let kind = record.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "message_update" => {
                let Some(delta) = record.get("assistantMessageEvent") else {
                    return;
                };
                let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
                match delta_type {
                    "text_delta" => {
                        if let Some(text) = delta.get("delta").and_then(Value::as_str) {
                            self.assistant(text.to_string()).await;
                        }
                    }
                    "thinking_delta" => {
                        if let Some(text) = delta.get("delta").and_then(Value::as_str) {
                            self.reasoning(text.to_string()).await;
                        }
                    }
                    "text_end" => {
                        if let Some(text) = delta.get("content").and_then(Value::as_str) {
                            if !self.assistant_text.contains(text) {
                                self.assistant(text.to_string()).await;
                            }
                        }
                    }
                    "thinking_end" => {
                        if let Some(text) = delta
                            .get("thinking")
                            .or_else(|| delta.get("content"))
                            .and_then(Value::as_str)
                        {
                            if !self.reasoning_text.contains(text) {
                                self.reasoning(text.to_string()).await;
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(usage) = record.get("usage") {
                    self.emit_usage(usage).await;
                }
            }
            "message_end" => {
                let Some(message) = record.get("message") else {
                    return;
                };
                if message.get("role").and_then(Value::as_str) != Some("assistant") {
                    return;
                }
                if message.get("stopReason").and_then(Value::as_str) == Some("error") {
                    let detail = message
                        .get("errorMessage")
                        .and_then(Value::as_str)
                        .unwrap_or("Pi reported a model error.");
                    self.failure = Some(format_error("prompt", detail));
                }
                if self.assistant_text.is_empty() {
                    if let Some(content) = message.get("content").and_then(Value::as_array) {
                        let text: String = content
                            .iter()
                            .filter_map(|block| match block {
                                Value::String(text) => Some(text.clone()),
                                Value::Object(object)
                                    if object.get("type").and_then(Value::as_str) == Some("text") =>
                                {
                                    object.get("text").and_then(Value::as_str).map(str::to_string)
                                }
                                _ => None,
                            })
                            .collect();
                        if !text.is_empty() {
                            self.assistant(text).await;
                        }
                    }
                }
                if let Some(usage) = message.get("usage").or_else(|| record.get("usage")) {
                    self.emit_usage(usage).await;
                }
            }
            "tool_execution_start" => {
                let id = record
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let name = record
                    .get("toolName")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let arguments = record.get("args").cloned().unwrap_or_else(|| json!({}));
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
            "tool_execution_end" => {
                let id = record
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let failed = record
                    .get("isError")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let result = record
                    .get("result")
                    .map(render_tool_result)
                    .unwrap_or_default();
                self.started_tools.remove(&id);
                if failed {
                    self.send(HarnessServerEvent::ToolCallError {
                        session_id: self.session_id.clone(),
                        id,
                        message: if result.is_empty() {
                            "Pi tool failed".to_string()
                        } else {
                            result
                        },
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
            "agent_settled" => {
                self.settled = true;
                if record.get("aborted").and_then(Value::as_bool).unwrap_or(false)
                    && self.failure.is_none()
                {
                    self.failure = Some("Pi turn was cancelled.".to_string());
                }
            }
            "extension_error" => {
                let detail = record
                    .get("error")
                    .or_else(|| record.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("Pi extension error");
                self.failure = Some(format_error("extension", detail));
            }
            _ => {}
        }
    }

    async fn emit_usage(&mut self, usage: &Value) {
        let input = usage
            .get("inputTokens")
            .or_else(|| usage.get("input_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output = usage
            .get("outputTokens")
            .or_else(|| usage.get("output_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cached = usage
            .get("cacheRead")
            .or_else(|| usage.get("cachedTokens"))
            .or_else(|| usage.get("cache_read_input_tokens"))
            .and_then(Value::as_u64);
        if input == 0 && output == 0 && cached.is_none() {
            return;
        }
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

fn render_tool_result(result: &Value) -> String {
    if let Some(text) = result.as_str() {
        return text.to_string();
    }
    if let Some(content) = result.get("content") {
        return render_content(content);
    }
    serde_json::to_string(result).unwrap_or_default()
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

#[allow(clippy::too_many_arguments)]
async fn request(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    id: &str,
    command: Value,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
) -> Result<Value, String> {
    let operation = command
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("request")
        .to_string();
    let mut record = command;
    if let Some(object) = record.as_object_mut() {
        object.insert("id".to_string(), json!(id));
    }
    write_record(stdin, &record).await?;
    loop {
        let Some(message) = next_record_or_cancel(reader, cancel, harness_cancelled).await? else {
            return Err(format!(
                "Pi harness exited before answering {operation}.{}",
                stderr_suffix(stderr)
            ));
        };
        if message.get("type").and_then(Value::as_str) == Some("response")
            && message.get("id").and_then(Value::as_str) == Some(id)
        {
            if message.get("success").and_then(Value::as_bool) == Some(true) {
                return Ok(message.get("data").cloned().unwrap_or(Value::Null));
            }
            let detail = message
                .get("error")
                .map(|error| {
                    error
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| render_content(error))
                })
                .unwrap_or_else(|| "unknown error".to_string());
            return Err(format_error(&operation, &detail));
        }
    }
}

async fn run_turn(
    config: PiHarnessConfig,
    turn: HarnessTurn,
    tx: mpsc::Sender<HarnessServerEvent>,
    cancel: Arc<AtomicBool>,
    harness_cancelled: Arc<AtomicBool>,
    store: Option<goble_core::store::Store>,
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
    for (key, value) in &config.env {
        command.env(key, value);
    }

    let mut child = ProcessGroupChild::spawn(&mut command).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound
            || error.to_string().contains("No such file")
        {
            missing_cli_message(&config.command)
        } else {
            format!("Could not start Pi harness `{}`: {error}", config.command)
        }
    })?;
    let child_ref = child.child_mut();
    let mut stdin = child_ref
        .stdin
        .take()
        .ok_or_else(|| "Pi harness stdin is not piped.".to_string())?;
    let stdout = child_ref
        .stdout
        .take()
        .ok_or_else(|| "Pi harness stdout is not piped.".to_string())?;
    let stderr_pipe = child_ref
        .stderr
        .take()
        .ok_or_else(|| "Pi harness stderr is not piped.".to_string())?;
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
    let mut events = PiTurn::new(turn.session_id.clone(), &tx);
    let result = match tokio::time::timeout(config.turn_timeout, async {
        let model = turn
            .model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty() && *model != "default");
        if let Some(model) = model {
            let Some((provider, model_id)) = model.split_once('/') else {
                return Err(format!(
                    "Pi model '{model}' must use provider/model format."
                ));
            };
            if provider.is_empty() || model_id.is_empty() {
                return Err(format!(
                    "Pi model '{model}' must use provider/model format."
                ));
            }
            request(
                &mut reader,
                &mut stdin,
                "goble-model",
                json!({ "type": "set_model", "provider": provider, "modelId": model_id }),
                &cancel,
                &harness_cancelled,
                &stderr_tail,
            )
            .await?;
        }
        if let Some(thinking) = turn
            .thinking
            .as_deref()
            .map(str::trim)
            .filter(|thinking| !thinking.is_empty())
        {
            let level = match thinking.to_ascii_lowercase().replace([' ', '_'], "-").as_str() {
                "extra-high" | "x-high" => "xhigh".to_string(),
                "maximum" => "max".to_string(),
                other => other.to_string(),
            };
            request(
                &mut reader,
                &mut stdin,
                "goble-thinking",
                json!({ "type": "set_thinking_level", "level": level }),
                &cancel,
                &harness_cancelled,
                &stderr_tail,
            )
            .await?;
        }
        request(
            &mut reader,
            &mut stdin,
            "goble-prompt",
            json!({ "type": "prompt", "message": turn.goal }),
            &cancel,
            &harness_cancelled,
            &stderr_tail,
        )
        .await?;
        while !events.settled && events.failure.is_none() {
            let Some(record) =
                next_record_or_cancel(&mut reader, &cancel, &harness_cancelled).await?
            else {
                return Err(format!(
                    "Pi harness exited before the turn settled.{}",
                    stderr_suffix(&stderr_tail)
                ));
            };
            if record.get("type").and_then(Value::as_str) == Some("response") {
                continue;
            }
            events.handle_event(&record).await;
        }
        if let Some(failure) = events.failure.clone() {
            return Err(failure);
        }
        Ok(())
    })
    .await
    {
        Ok(result) => result,
        Err(_) => Err(format!(
            "Pi harness turn timed out after {:?}.",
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
            let _ = tx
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

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::path::{Path, PathBuf};

    fn mock_script(dir: &Path) -> PathBuf {
        let path = dir.join("mock-pi");
        let script = r#"#!/usr/bin/env python3
import json, os, sys

log_path = os.environ.get("MOCK_PI_LOG")
def record(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry) + "\n")

record({"kind": "spawn", "argv": sys.argv[1:], "env": {k: os.environ.get(k, "") for k in ("PI_API_KEY", "MOCK_ENV")}})

model = "unknown"
thinking = "none"
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    record({"kind": "frame", "record": msg})
    mid = msg.get("id")
    kind = msg.get("type")
    if kind == "set_model":
        model = msg.get("provider", "") + "/" + msg.get("modelId", "")
        send({"type": "response", "id": mid, "command": "set_model", "success": True, "data": {"model": model}})
    elif kind == "set_thinking_level":
        thinking = msg.get("level", thinking)
        send({"type": "response", "id": mid, "command": "set_thinking_level", "success": True, "data": {}})
    elif kind == "prompt":
        if os.environ.get("MOCK_PI_ERROR"):
            send({"type": "response", "id": mid, "command": "prompt", "success": False, "error": "credentials not configured"})
            continue
        send({"type": "response", "id": mid, "command": "prompt", "success": True, "data": {}})
        tree_file = os.environ.get("MOCK_PI_TREE")
        if tree_file:
            import subprocess, time
            child = subprocess.Popen(["sleep", "300"])
            with open(tree_file, "w", encoding="utf-8") as handle:
                handle.write("%d\n%d\n" % (os.getpid(), child.pid))
            while True:
                time.sleep(1)
        send({"type": "agent_start"})
        send({"type": "message_update", "assistantMessageEvent": {"type": "thinking_delta", "delta": "Thinking via Pi."}})
        send({"type": "tool_execution_start", "toolCallId": "t1", "toolName": "read", "args": {"path": "README.md"}})
        send({"type": "tool_execution_end", "toolCallId": "t1", "toolName": "read", "result": {"content": [{"type": "text", "text": "read it"}]}, "isError": False})
        text = "Pi harness ran %s (%s)" % (model, thinking)
        send({"type": "message_update", "assistantMessageEvent": {"type": "text_delta", "delta": text}, "usage": {"inputTokens": 9, "cachedTokens": 3, "outputTokens": 4}})
        send({"type": "agent_settled"})
    else:
        if mid is not None:
            send({"type": "response", "id": mid, "command": kind, "success": True, "data": {}})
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
    async fn pi_rpc_runs_selected_model_thinking_and_streams_events() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_PI_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("MOCK_ENV".to_string(), "forwarded".to_string());
        let harness = PiHarness::new(
            PiHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("pi"), SessionId::new("chat-pi"), "Say hi through Pi");
        turn.model = Some("anthropic/claude-opus-5-5".to_string());
        turn.thinking = Some("high".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::AssistantDelta { delta, .. }
                if delta == "Pi harness ran anthropic/claude-opus-5-5 (high)"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::ToolCallFinished { id, result, .. } if id == "t1" && result == "read it"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::TokenUsage { input: 9, cached: Some(3), output: 4, .. }
        )), "{events:?}");
        assert!(matches!(events.last(), Some(HarnessServerEvent::Done { .. })));
        let frames: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let spawn = frames.iter().find(|frame| frame["kind"] == "spawn").unwrap();
        assert_eq!(spawn["argv"][0], "--mode");
        assert_eq!(spawn["argv"][1], "rpc");
        assert_eq!(spawn["env"]["MOCK_ENV"], "forwarded");
    }

    #[tokio::test]
    async fn missing_pi_cli_surfaces_install_and_sign_in_error() {
        let dir = tempfile::tempdir().unwrap();
        let harness = PiHarness::new(
            PiHarnessConfig::new()
                .with_command(dir.path().join("no-such-pi").to_string_lossy()),
        )
        .unwrap();
        let turn = HarnessTurn::new(HarnessId::new("pi"), SessionId::new("chat-missing"), "hello");
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("missing pi is an error event");
        assert!(message.contains("Pi CLI"), "{message}");
        assert!(message.contains("not found"), "{message}");
    }

    #[tokio::test]
    async fn pi_auth_failure_is_surfaced_as_sign_in_error() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let mut env = BTreeMap::new();
        env.insert("MOCK_PI_ERROR".to_string(), "1".to_string());
        let harness = PiHarness::new(
            PiHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let turn = HarnessTurn::new(HarnessId::new("pi"), SessionId::new("chat-auth"), "hello");
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("auth failure is an error event");
        assert!(message.contains("Sign in to Pi"), "{message}");
    }
    #[tokio::test]
    async fn pi_turn_timeout_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert(
            "MOCK_PI_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let config = PiHarnessConfig::new()
            .with_command(script.to_string_lossy().to_string())
            .with_env(env)
            .with_turn_timeout(Duration::from_millis(500))
            .with_kill_timeout(Duration::from_secs(2));
        let harness = PiHarness::new(config).unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("pi"),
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
    async fn pi_cancel_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert(
            "MOCK_PI_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let harness = PiHarness::new(
            PiHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("pi"),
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
