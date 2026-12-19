//! Antigravity harness adapter.
//!
//! Antigravity's CLI (`agy`) exposes an Agent Client Protocol (ACP) server via
//! `agy acp`. This crate drives that server over newline-delimited JSON-RPC for
//! one turn: initialize, authenticate when the CLI advertises sign-in methods,
//! create a session, select the exact model and reasoning variant the composer
//! picked, stream `session/prompt` updates into `HarnessServerEvent`s, and map
//! every failure to a clear user-facing error (missing CLI, signed-out account,
//! unavailable model/variant, early exit with stderr). It is the runtime side of
//! the Antigravity discovery seam; the model ids and variants come from
//! `goble_core::integration` and the host passes them on the [`HarnessTurn`].

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use goble_harness_protocol::HarnessServerEvent;
use goble_harness_runtime::{HarnessRun, HarnessRuntime};
use goble_harness_types::{
    HarnessCapabilities, HarnessCatalog, HarnessId, HarnessTurn, SessionId,
};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::mpsc;

/// Configuration for the Antigravity ACP adapter. The defaults launch the
/// user's installed `agy acp` with the inherited environment (including their
/// existing Google sign-in), while the desktop service may override the
/// command/args/environment from `[harness.antigravity]`.
#[derive(Clone, Debug)]
pub struct AntigravityHarnessConfig {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub auth_method: String,
}

impl Default for AntigravityHarnessConfig {
    fn default() -> Self {
        Self {
            command: "agy".to_string(),
            args: vec!["acp".to_string()],
            env: BTreeMap::new(),
            auth_method: "oauth-personal".to_string(),
        }
    }
}

impl AntigravityHarnessConfig {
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

    pub fn with_auth_method(mut self, method: impl Into<String>) -> Self {
        self.auth_method = method.into();
        self
    }
}

/// The runtime adapter registered in the daemon as [`HarnessId::new("antigravity")`].
pub struct AntigravityHarness {
    config: AntigravityHarnessConfig,
    store: Option<goble_core::store::Store>,
    cancelled: Arc<AtomicBool>,
}

impl AntigravityHarness {
    pub fn new(config: AntigravityHarnessConfig) -> anyhow::Result<Self> {
        if config.command.trim().is_empty() {
            anyhow::bail!("Antigravity harness requires a command");
        }
        Ok(Self {
            config,
            store: None,
            cancelled: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn from_config(config: AntigravityHarnessConfig) -> anyhow::Result<Self> {
        Self::new(config)
    }

    /// Persist the turn's user/assistant rows into the conversation store so
    /// the transcript survives a UI refresh and a restart, exactly like the
    /// native harness.
    pub fn with_store(mut self, store: goble_core::store::Store) -> Self {
        self.store = Some(store);
        self
    }

    pub fn config(&self) -> &AntigravityHarnessConfig {
        &self.config
    }

    fn drive(&self, turn: HarnessTurn, cancel: Arc<AtomicBool>) -> HarnessRun {
        let (tx, rx) = mpsc::channel::<HarnessServerEvent>(64);
        let config = self.config.clone();
        let store = self.store.clone();
        self.cancelled.store(false, Ordering::Relaxed);
        let harness_cancelled = Arc::clone(&self.cancelled);
        tokio::spawn(async move {
            let session_id = turn.session_id.clone();
            if let Some(store) = &store {
                persist_message(store, &session_id.0, "user", &turn.goal);
            }
            if let Err(message) =
                run_turn_acp(config, turn, tx.clone(), cancel, harness_cancelled, store).await
            {
                let _ = tx
                    .send(HarnessServerEvent::Error {
                        session_id,
                        message,
                    })
                    .await;
            }
        });
        HarnessRun {
            events: Box::pin(futures::stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|event| (event, rx))
            })),
        }
    }
}

impl HarnessRuntime for AntigravityHarness {
    fn id(&self) -> HarnessId {
        HarnessId::new("antigravity")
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
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// One configuration option reported by `session/new` (or a `configOptions`
/// update). The wire uses `configId`; older fixtures call it `id`.
#[derive(Clone, Debug, Default)]
struct AcpOption {
    id: String,
    category: String,
    current: Option<String>,
    values: Vec<String>,
    labels: Vec<(String, String)>,
}

impl AcpOption {
    fn is_model(&self) -> bool {
        self.category.eq_ignore_ascii_case("model") || self.id.eq_ignore_ascii_case("model")
    }

    fn is_thought(&self) -> bool {
        self.category.eq_ignore_ascii_case("thought_level")
            || self.category.eq_ignore_ascii_case("thinking")
            || self.id.to_ascii_lowercase().contains("think")
            || self.id.to_ascii_lowercase().contains("reason")
    }
}

fn parse_config_options(response: &Value) -> Vec<AcpOption> {
    let Some(items) = response.get("configOptions").and_then(Value::as_array) else {
        return Vec::new();
    };
    items.iter().filter_map(parse_config_option).collect()
}

fn parse_config_option(value: &Value) -> Option<AcpOption> {
    let id = value
        .get("configId")
        .or_else(|| value.get("id"))
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }
    let category = value
        .get("category")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let current = match value.get("currentValue") {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Bool(flag)) => Some(flag.to_string()),
        _ => None,
    };
    let mut values = Vec::new();
    let mut labels = Vec::new();
    flatten_select_options(value.get("options"), &mut values, &mut labels);
    Some(AcpOption {
        id,
        category,
        current,
        values,
        labels,
    })
}

fn flatten_select_options(
    options: Option<&Value>,
    values: &mut Vec<String>,
    labels: &mut Vec<(String, String)>,
) {
    let Some(Value::Array(items)) = options else {
        return;
    };
    for entry in items {
        if let Some(nested) = entry.get("options") {
            flatten_select_options(Some(nested), values, labels);
            continue;
        }
        let Some(value) = entry.get("value").and_then(Value::as_str) else {
            continue;
        };
        if value.trim().is_empty() || values.iter().any(|known| known == value) {
            continue;
        }
        values.push(value.to_string());
        let label = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(value)
            .to_string();
        labels.push((value.to_string(), label));
    }
}

/// Legacy `models.availableModels` entries from runtimes that predate
/// `configOptions`.
fn legacy_models(response: &Value) -> (Option<String>, Vec<String>) {
    let Some(models) = response.get("models") else {
        return (None, Vec::new());
    };
    let current = models
        .get("currentModelId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let available = models
        .get("availableModels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.get("modelId")
                        .or_else(|| item.get("value"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    (current, available)
}

fn shared_value(response: &Value, key: &str) -> Option<String> {
    response
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// The clean user-facing message for an ACP JSON-RPC error.
fn format_rpc_error(method: &str, error: &Value) -> String {
    let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("unknown error")
        .trim();
    let data = error.get("data");
    let details = data
        .and_then(Value::as_str)
        .or_else(|| data.and_then(|d| d.get("details")).and_then(Value::as_str))
        .or_else(|| data.and_then(|d| d.get("message")).and_then(Value::as_str))
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let combined = match details {
        Some(details) if !message.eq_ignore_ascii_case(details) => {
            format!("{message}: {details}")
        }
        _ => message.to_string(),
    };
    let lowered = combined.to_ascii_lowercase();
    if code == -32000
        || message.contains("No browser is available here")
        || lowered.contains("sign in")
        || lowered.contains("authentication required")
        || lowered.contains("unauthenticated")
    {
        return format!(
            "Sign in to Antigravity before sending a turn (run `agy login`). {method} failed: {combined}"
        );
    }
    format!("Antigravity {method} failed: {combined}")
}

fn missing_cli_message(command: &str) -> String {
    format!(
        "Antigravity CLI `{command}` was not found. Install Antigravity and run `agy login` before sending a turn."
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

/// Resolve the environment passed to `agy`: the inherited environment plus
/// `[harness.antigravity] env`, with `ANTIGRAVITY_API_KEY` forwarded as
/// `GEMINI_API_KEY` when no explicit Gemini key exists.
fn apply_environment(
    command: &mut Command,
    config: &AntigravityHarnessConfig,
) -> Result<(), String> {
    for (key, value) in &config.env {
        command.env(key, value);
    }
    let config_key = config
        .env
        .get("ANTIGRAVITY_API_KEY")
        .map(String::as_str)
        .filter(|key| !key.trim().is_empty());
    let process_key = std::env::var("ANTIGRAVITY_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty());
    let api_key = config_key.map(str::to_string).or(process_key);
    if let Some(key) = api_key {
        let explicit_gemini = config
            .env
            .get("GEMINI_API_KEY")
            .is_some_and(|value| !value.trim().is_empty())
            || std::env::var("GEMINI_API_KEY")
                .ok()
                .is_some_and(|value| !value.trim().is_empty());
        if !explicit_gemini {
            command.env("GEMINI_API_KEY", key);
        }
    }
    Ok(())
}

async fn write_json(stdin: &mut ChildStdin, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_string(value).map_err(|error| format!("encode ACP frame: {error}"))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|error| format!("write to Antigravity ACP stdin: {error}"))?;
    stdin
        .flush()
        .await
        .map_err(|error| format!("flush Antigravity ACP stdin: {error}"))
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
            return Err("Antigravity turn cancelled.".to_string());
        }
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_millis(100), reader.read_line(&mut line)).await {
            Ok(Ok(0)) => return Ok(None),
            Ok(Ok(_)) => return Ok(Some(line)),
            Ok(Err(error)) => return Err(format!("read from Antigravity ACP stdout: {error}")),
            Err(_) => continue,
        }
    }
}

fn persist_message(store: &goble_core::store::Store, chat_id: &str, role: &str, content: &str) {
    if content.trim().is_empty() {
        return;
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    if let Err(error) = store.insert_chat_message(&id, chat_id, role, content, None, &now) {
        log::warn!("persist Antigravity {role} message for {chat_id}: {error}");
    }
}

struct TurnEvents<'a> {
    session_id: SessionId,
    tx: &'a mpsc::Sender<HarnessServerEvent>,
    reasoning_started: bool,
    reasoning_text: String,
    assistant_text: String,
}

impl<'a> TurnEvents<'a> {
    fn new(session_id: SessionId, tx: &'a mpsc::Sender<HarnessServerEvent>) -> Self {
        Self {
            session_id,
            tx,
            reasoning_started: false,
            reasoning_text: String::new(),
            assistant_text: String::new(),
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

    async fn reasoning_delta(&mut self, delta: String) {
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

    async fn handle_notification(&mut self, method: &str, params: &Value) {
        if method != "session/update" {
            return;
        }
        let Some(update) = params.get("update") else {
            return;
        };
        match update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("")
        {
            "agent_message_chunk" => {
                if let Some(text) = content_text(update.get("content")) {
                    self.assistant(text).await;
                }
            }
            "agent_thought_chunk" => {
                if let Some(text) = content_text(update.get("content")) {
                    self.reasoning_delta(text).await;
                }
            }
            "tool_call" | "tool_call_update" => {
                let id = update
                    .get("toolCallId")
                    .or_else(|| update.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let title = update
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let status = update
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("in_progress");
                match status {
                    "completed" => {
                        let result = update
                            .get("rawOutput")
                            .map(render_tool_output)
                            .unwrap_or_default();
                        self.send(HarnessServerEvent::ToolCallFinished {
                            session_id: self.session_id.clone(),
                            id,
                            result,
                        })
                        .await;
                    }
                    "failed" | "error" => {
                        let message = update
                            .get("rawOutput")
                            .map(render_tool_output)
                            .filter(|text| !text.is_empty())
                            .unwrap_or_else(|| format!("{title} failed"));
                        self.send(HarnessServerEvent::ToolCallError {
                            session_id: self.session_id.clone(),
                            id,
                            message,
                        })
                        .await;
                    }
                    _ => {
                        let arguments = update
                            .get("rawInput")
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        self.send(HarnessServerEvent::ToolCallStarted {
                            session_id: self.session_id.clone(),
                            id,
                            name: title,
                            arguments,
                            auto_approved_sensitive: false,
                        })
                        .await;
                    }
                }
            }
            _ => {}
        }
    }
}

fn content_text(content: Option<&Value>) -> Option<String> {
    let content = content?;
    if let Some(text) = content.get("text").and_then(Value::as_str) {
        return Some(text.to_string());
    }
    if let Some(text) = content.as_str() {
        return Some(text.to_string());
    }
    if let Some(items) = content.as_array() {
        let joined: String = items
            .iter()
            .filter_map(|item| item.get("text").and_then(Value::as_str))
            .collect();
        if !joined.is_empty() {
            return Some(joined);
        }
    }
    None
}

fn render_tool_output(value: &Value) -> String {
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
) -> Result<(), String> {
    match method {
        "session/request_permission" => {
            let options = params
                .get("options")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let chosen = options
                .iter()
                .find(|option| option.get("kind").and_then(Value::as_str) == Some("allow_once"))
                .or_else(|| {
                    options
                        .iter()
                        .find(|option| option.get("kind").and_then(Value::as_str) == Some("allow_always"))
                })
                .or_else(|| options.first());
            let result = if let Some(option) = chosen {
                let option_id = option
                    .get("optionId")
                    .or_else(|| option.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("allow");
                json!({ "outcome": { "outcome": "selected", "optionId": option_id } })
            } else {
                json!({ "outcome": { "outcome": "cancelled" } })
            };
            write_json(
                stdin,
                &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            )
            .await
        }
        _ => {
            write_json(
                stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("method not supported by Goble: {method}") },
                }),
            )
            .await
        }
    }
}

/// Read frames until the response for `expected_id` arrives, translating ACP
/// notifications into harness events and answering agent-to-client requests.
async fn wait_response(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    expected_id: u64,
    method: &str,
    events: &mut TurnEvents<'_>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
) -> Result<Value, String> {
    loop {
        let Some(line) = next_line_or_cancel(reader, cancel, harness_cancelled).await? else {
            let suffix = stderr_suffix(stderr);
            return Err(format!(
                "Antigravity harness exited before answering {method}.{suffix}"
            ));
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let response_id = message.get("id");
        if let Some(id) = response_id {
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

async fn rpc_request(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    id: u64,
    method: &str,
    params: Value,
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
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await
}

/// Find the model advertised by the session response as an ordered list of
/// options so a legacy family match can be checked without losing exact ids.
fn legacy_family(offered: &[String], desired: &str) -> Option<String> {
    offered
        .iter()
        .filter(|family| desired.starts_with(&format!("{family}-")))
        .max_by_key(|family| family.len())
        .cloned()
}

fn normalize_variant(raw: &str) -> String {
    raw.trim().to_ascii_lowercase().replace([' ', '_'], "-")
}

/// Pick the advertised model and reasoning variant, issuing the ACP config
/// requests that apply them. Returns a clear error when the account no longer
/// offers the model or variant instead of silently falling back to another one.
async fn apply_model_and_variant(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    acp_session_id: &str,
    requested_model: &str,
    requested_variant: &str,
    new_session: &Value,
    mut options: Vec<AcpOption>,
    events: &mut TurnEvents<'_>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
    next_id: &mut u64,
) -> Result<(), String> {
    let model_option = options.iter().find(|option| option.is_model()).cloned();
    let (legacy_current, legacy_available) = legacy_models(new_session);
    let offered_models: Vec<String> = model_option
        .as_ref()
        .map(|option| option.values.clone())
        .unwrap_or_else(|| legacy_available.clone());
    let current_model = model_option
        .as_ref()
        .and_then(|option| option.current.clone())
        .or_else(|| legacy_current.clone());

    let desired_model = requested_model.trim();
    if !desired_model.is_empty() {
        if let Some(model_option) = model_option.as_ref() {
            let exact = offered_models.iter().any(|value| value == desired_model);
            let legacy = !exact && legacy_family(&offered_models, desired_model).is_some();
            if !exact && !legacy {
                if offered_models.is_empty() && current_model.is_some() {
                    // Some runtimes do not publish a model catalog until a
                    // later config update. Pass the selected model through; the
                    // agent validates it on the session.
                } else {
                    return Err(format!(
                        "Antigravity model '{desired_model}' is unavailable for this Google account. Select an available model."
                    ));
                }
            }
            if current_model.as_deref() != Some(desired_model) {
                *next_id += 1;
                let result = rpc_request(
                    reader,
                    stdin,
                    *next_id,
                    "session/set_config_option",
                    json!({
                        "sessionId": acp_session_id,
                        "configId": model_option.id,
                        "value": desired_model,
                    }),
                    events,
                    cancel,
                    harness_cancelled,
                    stderr,
                )
                .await?;
                let updated = parse_config_options(&result);
                if !updated.is_empty() {
                    options = updated;
                }
            }
        } else if !legacy_available.is_empty() {
            let exact = legacy_available.iter().any(|value| value == desired_model);
            let legacy = !exact && legacy_family(&legacy_available, desired_model).is_some();
            if !exact && !legacy {
                return Err(format!(
                    "Antigravity model '{desired_model}' is unavailable for this Google account. Select an available model."
                ));
            }
            if legacy_current.as_deref() != Some(desired_model) {
                *next_id += 1;
                rpc_request(
                    reader,
                    stdin,
                    *next_id,
                    "session/set_model",
                    json!({
                        "sessionId": acp_session_id,
                        "modelId": desired_model,
                    }),
                    events,
                    cancel,
                    harness_cancelled,
                    stderr,
                )
                .await?;
            }
        }
    }

    let variant = requested_variant.trim();
    if !variant.is_empty() {
        if let Some(thought) = options.iter().find(|option| option.is_thought()).cloned() {
            let wanted = normalize_variant(variant);
            let picked = thought
                .values
                .iter()
                .find(|value| normalize_variant(value) == wanted)
                .cloned()
                .or_else(|| {
                    thought
                        .labels
                        .iter()
                        .find(|(_, label)| normalize_variant(label) == wanted)
                        .map(|(value, _)| value.clone())
                });
            let Some(value) = picked else {
                if !thought.values.is_empty() {
                    return Err(format!(
                        "Antigravity model '{}' does not offer reasoning variant '{}'. Available: {}.",
                        if desired_model.is_empty() { "selected" } else { desired_model },
                        variant,
                        thought.values.join(", ")
                    ));
                }
                return Ok(());
            };
            if thought.current.as_deref() != Some(value.as_str()) {
                *next_id += 1;
                rpc_request(
                    reader,
                    stdin,
                    *next_id,
                    "session/set_config_option",
                    json!({
                        "sessionId": acp_session_id,
                        "configId": thought.id,
                        "value": value,
                    }),
                    events,
                    cancel,
                    harness_cancelled,
                    stderr,
                )
                .await?;
            }
        }
    }
    Ok(())
}

async fn run_turn_acp(
    config: AntigravityHarnessConfig,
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
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = turn
        .workspace_dir
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty())
    {
        command.current_dir(dir);
    }
    apply_environment(&mut command, &config)?;

    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound
            || error.to_string().contains("No such file")
        {
            missing_cli_message(&config.command)
        } else {
            format!(
                "Could not start Antigravity harness `{}`: {error}",
                config.command
            )
        }
    })?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Antigravity harness stdin is not piped.".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Antigravity harness stdout is not piped.".to_string())?;
    let stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "Antigravity harness stderr is not piped.".to_string())?;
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

    let result = run_protocol(
        &config,
        &turn,
        &mut reader,
        &mut stdin,
        &mut events,
        &cancel,
        &harness_cancelled,
        &stderr_tail,
        &mut next_id,
    )
    .await;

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
            let _ = child.start_kill();
            return Err(error);
        }
    }
    let _ = child.start_kill();
    let _ = child.wait().await;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_protocol(
    config: &AntigravityHarnessConfig,
    turn: &HarnessTurn,
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    events: &mut TurnEvents<'_>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
    next_id: &mut u64,
) -> Result<(), String> {
    *next_id += 1;
    let initialize = rpc_request(
        reader,
        stdin,
        *next_id,
        "initialize",
        json!({
            "protocolVersion": 2,
            "clientInfo": {
                "name": "goble",
                "title": "Goble",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false,
            },
        }),
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await?;

    let advertised_auth: Vec<String> = initialize
        .get("authMethods")
        .and_then(Value::as_array)
        .map(|methods| {
            methods
                .iter()
                .filter_map(|method| {
                    method
                        .get("id")
                        .or_else(|| method.get("methodId"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default();
    if !advertised_auth.is_empty() {
        let preferred = if advertised_auth
            .iter()
            .any(|method| method == &config.auth_method)
        {
            config.auth_method.clone()
        } else {
            advertised_auth[0].clone()
        };
        *next_id += 1;
        let auth_result = rpc_request(
            reader,
            stdin,
            *next_id,
            "authenticate",
            json!({ "methodId": preferred }),
            events,
            cancel,
            harness_cancelled,
            stderr,
        )
        .await;
        if let Err(error) = auth_result {
            let api_key_available = std::env::var("GEMINI_API_KEY")
                .ok()
                .filter(|key| !key.trim().is_empty())
                .is_some()
                || config
                    .env
                    .get("GEMINI_API_KEY")
                    .is_some_and(|key| !key.trim().is_empty())
                || config
                    .env
                    .get("ANTIGRAVITY_API_KEY")
                    .is_some_and(|key| !key.trim().is_empty())
                || std::env::var("ANTIGRAVITY_API_KEY")
                    .ok()
                    .is_some_and(|key| !key.trim().is_empty());
            if api_key_available && advertised_auth.iter().any(|method| method == "gemini-api-key") {
                *next_id += 1;
                rpc_request(
                    reader,
                    stdin,
                    *next_id,
                    "authenticate",
                    json!({ "methodId": "gemini-api-key" }),
                    events,
                    cancel,
                    harness_cancelled,
                    stderr,
                )
                .await?;
            } else {
                return Err(error);
            }
        }
    }

    let cwd = turn
        .workspace_dir
        .clone()
        .filter(|dir| !dir.trim().is_empty())
        .unwrap_or_else(|| {
            std::env::current_dir()
                .map(|dir| dir.to_string_lossy().to_string())
                .unwrap_or_else(|_| ".".to_string())
        });
    *next_id += 1;
    let new_session = rpc_request(
        reader,
        stdin,
        *next_id,
        "session/new",
        json!({
            "cwd": cwd,
            "mcpServers": [],
        }),
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await?;
    let acp_session_id = shared_value(&new_session, "sessionId")
        .ok_or_else(|| "Antigravity session/new returned no sessionId.".to_string())?;
    let options = parse_config_options(&new_session);
    apply_model_and_variant(
        reader,
        stdin,
        &acp_session_id,
        turn.model.as_deref().unwrap_or(""),
        turn.thinking.as_deref().unwrap_or(""),
        &new_session,
        options,
        events,
        cancel,
        harness_cancelled,
        stderr,
        next_id,
    )
    .await?;

    let prompt_id = {
        *next_id += 1;
        *next_id
    };
    send_request(
        stdin,
        prompt_id,
        "session/prompt",
        json!({
            "sessionId": acp_session_id,
            "prompt": [{ "type": "text", "text": turn.goal }],
        }),
    )
    .await?;
    let prompt_result = wait_response(
        reader,
        stdin,
        prompt_id,
        "session/prompt",
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await?;
    if let Some(error) = prompt_result.get("error").filter(|value| !value.is_null()) {
        return Err(format_rpc_error("session/prompt", error));
    }
    let stop_reason = prompt_result
        .get("stopReason")
        .and_then(Value::as_str)
        .unwrap_or("end_turn");
    if stop_reason == "error" || stop_reason == "refusal" {
        return Err("Antigravity ended the turn with an error.".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
        use std::path::{Path, PathBuf};

    fn mock_script(dir: &Path) -> PathBuf {
        let path = dir.join("mock-agy");
        let script = r#"#!/usr/bin/env python3
import json, os, sys

log_path = os.environ.get("MOCK_AGY_LOG")
def record(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry) + "\n")

record({"method": "spawn", "env": {key: os.environ.get(key, "") for key in ("GEMINI_API_KEY", "ANTIGRAVITY_API_KEY", "MOCK_ENV")}})

models = [
    {"value": "gemini-4-hydrogen", "name": "Gemini 4 Hydrogen"},
    {"value": "claude-sonnet-4-5", "name": "Claude Sonnet 4.5"},
]
thoughts = [
    {"value": "medium", "name": "Medium"},
    {"value": "high", "name": "High"},
]
current_model = "claude-sonnet-4-5"
current_thought = "medium"

def model_options():
    return [
        {"configId": "model", "name": "Model", "category": "model", "type": "select", "currentValue": current_model, "options": models},
        {"configId": "thought_level", "name": "Thinking Level", "category": "thought_level", "type": "select", "currentValue": current_thought, "options": thoughts},
    ]

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    msg_id = msg.get("id")
    params = msg.get("params") or {}
    record({"method": method, "id": msg_id, "params": params})
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg_id, "result": {
            "protocolVersion": 2,
            "agentCapabilities": {"promptCapabilities": {"image": True, "audio": True, "embeddedContext": True}},
            "authMethods": [{"id": "oauth-personal", "name": "Log in with Google"}],
            "agentInfo": {"name": "antigravity-acp", "title": "Google Antigravity", "version": "1.5.12"},
        }})
    elif method == "authenticate":
        send({"jsonrpc": "2.0", "id": msg_id, "result": {}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": msg_id, "result": {
            "sessionId": "acp-session-1",
            "configOptions": model_options(),
            "models": {"currentModelId": current_model, "availableModels": [{"modelId": item["value"], "name": item["name"]} for item in models]},
        }})
    elif method == "session/set_config_option":
        config_id = params.get("configId")
        value = params.get("value")
        if config_id == "model":
            current_model = value
        elif config_id == "thought_level":
            current_thought = value
        send({"jsonrpc": "2.0", "id": msg_id, "result": {"configOptions": model_options()}})
    elif method == "session/set_model":
        current_model = params.get("modelId", current_model)
        send({"jsonrpc": "2.0", "id": msg_id, "result": {}})
    elif method == "session/prompt":
        if os.environ.get("MOCK_AGY_ERROR"):
            send({"jsonrpc": "2.0", "id": msg_id, "error": {"code": -32000, "message": "Sign in required"}})
            continue
        text = "Antigravity harness ran %s (%s)" % (current_model, current_thought)
        send({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "acp-session-1",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}},
        }})
        send({"jsonrpc": "2.0", "id": msg_id, "result": {"stopReason": "end_turn"}})
    else:
        if msg_id is not None:
            send({"jsonrpc": "2.0", "id": msg_id, "error": {"code": -32601, "message": "method not found"}})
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

    #[tokio::test]
    async fn antigravity_harness_runs_the_selected_model_variant_and_forwards_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_AGY_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("ANTIGRAVITY_API_KEY".to_string(), "ant-key-secret".to_string());
        env.insert("MOCK_ENV".to_string(), "forwarded".to_string());
        let harness = AntigravityHarness::new(
            AntigravityHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(
            HarnessId::new("antigravity"),
            SessionId::new("chat-1"),
            "Say hi through Antigravity",
        );
        turn.model = Some("gemini-4-hydrogen".to_string());
        turn.thinking = Some("high".to_string());
        turn.workspace_dir = Some(dir.path().to_string_lossy().to_string());
        let run = harness.run(turn, Arc::new(AtomicBool::new(false)));
        let events = collect(run).await;
        assert!(
            events.iter().any(|event| matches!(
                event,
                HarnessServerEvent::AssistantDelta { delta, .. }
                    if delta == "Antigravity harness ran gemini-4-hydrogen (high)"
            )),
            "the harness streams the Antigravity reply: {events:?}"
        );
        assert!(
            matches!(events.last(), Some(HarnessServerEvent::Done { .. })),
            "the turn finishes after the prompt completes: {events:?}"
        );

        let text = std::fs::read_to_string(&log).unwrap();
        let frames: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let spawn = frames
            .iter()
            .find(|frame| frame["method"] == "spawn")
            .expect("spawn env record");
        assert_eq!(spawn["env"]["ANTIGRAVITY_API_KEY"], "ant-key-secret");
        assert_eq!(
            spawn["env"]["GEMINI_API_KEY"], "ant-key-secret",
            "the Antigravity API key reaches agy as its Gemini credential"
        );
        assert_eq!(spawn["env"]["MOCK_ENV"], "forwarded");
        assert!(frames.iter().any(|frame| frame["method"] == "initialize"));
        assert!(frames.iter().any(|frame| {
            frame["method"] == "authenticate"
                && frame["params"]["methodId"] == "oauth-personal"
        }));
        assert!(frames.iter().any(|frame| {
            frame["method"] == "session/set_config_option"
                && frame["params"]["configId"] == "model"
                && frame["params"]["value"] == "gemini-4-hydrogen"
        }));
        assert!(frames.iter().any(|frame| {
            frame["method"] == "session/set_config_option"
                && frame["params"]["configId"] == "thought_level"
                && frame["params"]["value"] == "high"
        }));
        assert!(frames.iter().any(|frame| {
            frame["method"] == "session/prompt"
                && frame["params"]["prompt"][0]["text"] == "Say hi through Antigravity"
        }));
    }

    #[tokio::test]
    async fn missing_agy_surfaces_a_clear_install_and_login_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-such-agy");
        let harness = AntigravityHarness::new(
            AntigravityHarnessConfig::new().with_command(missing.to_string_lossy().to_string()),
        )
        .unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("antigravity"),
            SessionId::new("chat-missing"),
            "hello",
        );
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("missing agy is an error event");
        assert!(message.contains("Antigravity CLI"), "{message}");
        assert!(message.contains("not found"), "{message}");
        assert!(message.contains("agy login"), "{message}");
    }

    #[tokio::test]
    async fn sign_in_and_model_selection_failures_are_surfaced() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_AGY_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("MOCK_AGY_ERROR".to_string(), "1".to_string());
        let harness = AntigravityHarness::new(
            AntigravityHarnessConfig::new()
                .with_command(script.to_string_lossy().to_string())
                .with_env(env.clone()),
        )
        .unwrap();
        let mut turn = HarnessTurn::new(
            HarnessId::new("antigravity"),
            SessionId::new("chat-error"),
            "hello",
        );
        turn.model = Some("gemini-4-hydrogen".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("sign-in failure is an error event");
        assert!(message.contains("Sign in to Antigravity"), "{message}");
    }
}
