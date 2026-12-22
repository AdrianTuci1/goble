//! Shared Agent Client Protocol (ACP) harness adapter.
//!
//! ACP is the protocol t3code's `effect-acp` / `provider-acp` pair speaks and
//! several provider packages expose: Grok (`grok agent stdio`), Kiro
//! (`kiro-cli acp`), fx (`fx acp`), OpenCode (`opencode acp`), the arbitrary
//! ACP Registry agents, and Antigravity (`agy acp`). This crate owns the one
//! implementation: spawn the CLI, initialize, authenticate, open a session,
//! select the exact model and reasoning variant the composer picked, stream
//! `session/prompt` updates into `HarnessServerEvent`s, and turn every failure
//! into a clear user-facing message (missing CLI, signed-out account,
//! unavailable model/variant, early exit with stderr).
//!
//! Per-provider launch and wording live in [`AcpHarnessConfig`]; no provider
//! gets its own copy of the JSON-RPC framing.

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

/// Configuration for one ACP-backed harness.
#[derive(Clone, Debug)]
pub struct AcpHarnessConfig {
    /// Harness id the daemon registers this adapter under.
    pub id: String,
    /// Human-facing provider name used in errors (`Grok`, `Kiro`, `Antigravity`).
    pub display_name: String,
    /// CLI to spawn.
    pub command: String,
    /// Arguments passed to the CLI.
    pub args: Vec<String>,
    /// Environment variables added on top of the inherited environment.
    pub env: BTreeMap<String, String>,
    /// Preferred ACP authentication method id.
    pub auth_method: Option<String>,
    /// Second auth method tried when the first fails and one of its env vars is set.
    pub fallback_auth_method: Option<String>,
    /// Environment variable names that satisfy [`Self::fallback_auth_method`].
    pub fallback_auth_env: Vec<String>,
    /// Extra env aliases: `(source, target)` copies source into target when the
    /// target is not already set.
    pub env_aliases: Vec<(String, String)>,
    /// Model slugs that mean "keep the agent's current model" (never sent).
    pub default_model_slugs: Vec<String>,
    /// Reject a selected model the session does not advertise.
    pub strict_model_validation: bool,
    /// Reject a selected reasoning variant the session does not advertise.
    pub strict_variant_validation: bool,
    /// Send a model id even when the session's advertised list omits it.
    pub allow_unlisted_model: bool,
    /// Prefix used in the missing-CLI message (`Antigravity CLI`).
    pub cli_label: String,
    /// Install/sign-in instruction appended to the missing-CLI message.
    pub missing_hint: String,
    /// Login instruction interpolated in the sign-in error (with leading punctuation).
    pub sign_in_hint: String,
    /// Initialize `_meta` payload some agents expect (`Grok` client type).
    pub initialize_meta: Option<Value>,
    /// Send a reasoning variant through `session/set_model._meta.reasoningEffort`
    /// when the session has no thought-level config option (Grok protocol v1).
    pub variant_via_set_model_meta: bool,
    /// Set Kiro's `autopilot` session option from the turn permission mode.
    pub permission_autopilot: bool,
    /// Retry `session/prompt` briefly when the agent reports it is still busy.
    pub prompt_busy_retry: bool,
    /// Wall-clock limit for one turn (spawn through terminal event).
    pub turn_timeout: Duration,
    /// Bound on waiting for a killed child process group to be reaped.
    pub kill_timeout: Duration,
}

impl Default for AcpHarnessConfig {
    fn default() -> Self {
        Self {
            id: "antigravity".to_string(),
            display_name: "Antigravity".to_string(),
            command: "agy".to_string(),
            args: vec!["acp".to_string()],
            env: BTreeMap::new(),
            auth_method: Some("oauth-personal".to_string()),
            fallback_auth_method: Some("gemini-api-key".to_string()),
            fallback_auth_env: vec![
                "GEMINI_API_KEY".to_string(),
                "ANTIGRAVITY_API_KEY".to_string(),
            ],
            env_aliases: vec![(
                "ANTIGRAVITY_API_KEY".to_string(),
                "GEMINI_API_KEY".to_string(),
            )],
            default_model_slugs: vec!["antigravity-default".to_string()],
            strict_model_validation: true,
            strict_variant_validation: true,
            allow_unlisted_model: false,
            cli_label: "Antigravity CLI".to_string(),
            missing_hint: "Install Antigravity and run `agy login` before sending a turn."
                .to_string(),
            sign_in_hint: " (run `agy login`)".to_string(),
            initialize_meta: None,
            variant_via_set_model_meta: false,
            permission_autopilot: false,
            prompt_busy_retry: false,
            turn_timeout: DEFAULT_TURN_TIMEOUT,
            kill_timeout: DEFAULT_KILL_TIMEOUT,
        }
    }
}

impl AcpHarnessConfig {
    pub fn new(
        id: impl Into<String>,
        display_name: impl Into<String>,
        command: impl Into<String>,
        args: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let id = id.into();
        let display_name = display_name.into();
        let command = command.into();
        Self {
            id,
            display_name: display_name.clone(),
            command,
            args: args.into_iter().map(Into::into).collect(),
            auth_method: None,
            fallback_auth_method: None,
            fallback_auth_env: Vec::new(),
            env_aliases: Vec::new(),
            default_model_slugs: vec!["default".to_string()],
            strict_model_validation: true,
            strict_variant_validation: true,
            allow_unlisted_model: false,
            cli_label: format!("{display_name} CLI"),
            missing_hint: format!("Install {display_name} CLI before sending a turn."),
            sign_in_hint: String::new(),
            initialize_meta: None,
            variant_via_set_model_meta: false,
            permission_autopilot: false,
            prompt_busy_retry: false,
            turn_timeout: DEFAULT_TURN_TIMEOUT,
            kill_timeout: DEFAULT_KILL_TIMEOUT,
            env: BTreeMap::new(),
        }
    }

    pub fn with_env(mut self, env: BTreeMap<String, String>) -> Self {
        self.env = env;
        self
    }

    pub fn with_auth_method(mut self, method: impl Into<String>) -> Self {
        self.auth_method = Some(method.into());
        self
    }

    pub fn with_error_wording(
        mut self,
        cli_label: impl Into<String>,
        missing_hint: impl Into<String>,
        sign_in_hint: impl Into<String>,
    ) -> Self {
        self.cli_label = cli_label.into();
        self.missing_hint = missing_hint.into();
        self.sign_in_hint = sign_in_hint.into();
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

/// An ACP harness registered under [`AcpHarnessConfig::id`].
pub struct AcpHarness {
    config: AcpHarnessConfig,
    store: Option<goble_core::store::Store>,
    active_cancels: Mutex<Vec<Weak<AtomicBool>>>,
}

impl AcpHarness {
    pub fn new(config: AcpHarnessConfig) -> anyhow::Result<Self> {
        if config.command.trim().is_empty() {
            anyhow::bail!("{} harness requires a command", config.display_name);
        }
        if config.id.trim().is_empty() {
            anyhow::bail!("ACP harness requires an id");
        }
        Ok(Self {
            config,
            store: None,
            active_cancels: Mutex::new(Vec::new()),
        })
    }

    pub fn from_config(config: AcpHarnessConfig) -> anyhow::Result<Self> {
        Self::new(config)
    }

    pub fn with_store(mut self, store: goble_core::store::Store) -> Self {
        self.store = Some(store);
        self
    }

    pub fn config(&self) -> &AcpHarnessConfig {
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
        let stream = futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        });
        HarnessRun {
            events: cancel_on_drop_stream(stream, run_cancelled),
        }
    }
}

impl HarnessRuntime for AcpHarness {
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
        let category = self.category.to_ascii_lowercase();
        let id = self.id.to_ascii_lowercase();
        category == "thought_level"
            || category == "thinking"
            || category == "reasoning"
            || id.contains("think")
            || id.contains("reason")
            || id.contains("effort")
            || id == "variant"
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
            .or_else(|| entry.get("label"))
            .and_then(Value::as_str)
            .unwrap_or(value)
            .to_string();
        labels.push((value.to_string(), label));
    }
}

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
                        .or_else(|| item.get("id"))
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

fn format_rpc_error(config: &AcpHarnessConfig, method: &str, error: &Value) -> String {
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
        || lowered.contains("sign-in")
        || lowered.contains("authentication required")
        || lowered.contains("unauthenticated")
        || lowered.contains("not authenticated")
        || lowered.contains("not logged in")
        || lowered.contains("login required")
    {
        return format!(
            "Sign in to {} before sending a turn{}. {method} failed: {combined}",
            config.display_name, config.sign_in_hint
        );
    }
    format!("{} {method} failed: {combined}", config.display_name)
}

fn missing_cli_message(config: &AcpHarnessConfig) -> String {
    format!(
        "{} `{}` was not found. {}",
        config.cli_label, config.command, config.missing_hint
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

fn non_empty_env(value: &str) -> bool {
    !value.trim().is_empty()
}

/// Apply `[harness.<id>] env`, provider env aliases, and inherited environment.
fn apply_environment(
    command: &mut Command,
    config: &AcpHarnessConfig,
) -> Result<(), String> {
    for (key, value) in &config.env {
        command.env(key, value);
    }
    for (from, to) in &config.env_aliases {
        let target_set = config
            .env
            .get(to)
            .map(String::as_str)
            .is_some_and(non_empty_env)
            || std::env::var(to).ok().is_some_and(|v| non_empty_env(&v));
        if target_set {
            continue;
        }
        let source = config
            .env
            .get(from)
            .cloned()
            .or_else(|| std::env::var(from).ok());
        if let Some(value) = source.filter(|v| non_empty_env(v)) {
            command.env(to, value);
        }
    }
    Ok(())
}

async fn write_json(stdin: &mut ChildStdin, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_string(value)
        .map_err(|error| format!("encode ACP frame: {error}"))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|error| format!("write to ACP stdin: {error}"))?;
    stdin
        .flush()
        .await
        .map_err(|error| format!("flush ACP stdin: {error}"))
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
            return Err("ACP turn cancelled.".to_string());
        }
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_millis(100), reader.read_line(&mut line)).await {
            Ok(Ok(0)) => return Ok(None),
            Ok(Ok(_)) => return Ok(Some(line)),
            Ok(Err(error)) => return Err(format!("read from ACP stdout: {error}")),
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
        log::warn!("persist harness {role} message for {chat_id}: {error}");
    }
}

struct TurnEvents<'a> {
    session_id: SessionId,
    tx: &'a mpsc::Sender<HarnessServerEvent>,
    reasoning_started: bool,
    reasoning_text: String,
    assistant_text: String,
    started_tools: BTreeSet<String>,
    saw_message_chunk: bool,
    state_idle: bool,
    stop_reason: Option<String>,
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
            saw_message_chunk: false,
            state_idle: false,
            stop_reason: None,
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

    async fn usage(&mut self, usage: &Value) {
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
            .get("cachedReadTokens")
            .or_else(|| usage.get("cache_read_input_tokens"))
            .or_else(|| usage.get("cachedInputTokens"))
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

    async fn handle_notification(&mut self, method: &str, params: &Value) {
        if method != "session/update" {
            return;
        }
        let Some(update) = params.get("update") else {
            return;
        };
        let kind = update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("");
        match kind {
            "agent_message_chunk" => {
                if let Some(text) = content_text(update.get("content")) {
                    self.saw_message_chunk = true;
                    self.assistant(text).await;
                }
            }
            "agent_message" => {
                if !self.saw_message_chunk {
                    if let Some(text) = content_text(update.get("content")) {
                        self.assistant(text).await;
                    }
                }
            }
            "agent_thought_chunk" | "agent_thought" => {
                if kind == "agent_thought" && self.reasoning_started {
                    return;
                }
                if let Some(text) = content_text(update.get("content")) {
                    self.reasoning_delta(text).await;
                }
            }
            "state_update" => {
                let state = update.get("state").and_then(Value::as_str).unwrap_or("");
                if state == "idle" {
                    if let Some(reason) = update.get("stopReason").and_then(Value::as_str) {
                        self.stop_reason = Some(reason.to_string());
                    }
                    if let Some(usage) = update.get("usage") {
                        self.usage(usage).await;
                    }
                    self.state_idle = true;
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
                        self.started_tools.remove(&id);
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
                        self.started_tools.remove(&id);
                        self.send(HarnessServerEvent::ToolCallError {
                            session_id: self.session_id.clone(),
                            id,
                            message,
                        })
                        .await;
                    }
                    _ => {
                        if self.started_tools.insert(id.clone()) {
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
                    options.iter().find(|option| {
                        option.get("kind").and_then(Value::as_str) == Some("allow_always")
                    })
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

#[allow(clippy::too_many_arguments)]
async fn wait_response(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    expected_id: u64,
    method: &str,
    config: &AcpHarnessConfig,
    events: &mut TurnEvents<'_>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
) -> Result<Value, String> {
    loop {
        let Some(line) = next_line_or_cancel(reader, cancel, harness_cancelled).await? else {
            let suffix = stderr_suffix(stderr);
            return Err(format!(
                "{} harness exited before answering {method}.{suffix}",
                config.display_name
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
                    return Err(format_rpc_error(config, method, error));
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

#[allow(clippy::too_many_arguments)]
async fn rpc_request(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    id: u64,
    method: &str,
    params: Value,
    config: &AcpHarnessConfig,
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
        config,
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await
}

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

#[allow(clippy::too_many_arguments)]
async fn apply_model_and_variant(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    acp_session_id: &str,
    requested_model: &str,
    requested_variant: &str,
    permission_mode: &str,
    new_session: &Value,
    mut options: Vec<AcpOption>,
    config: &AcpHarnessConfig,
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
    let mut current_model = model_option
        .as_ref()
        .and_then(|option| option.current.clone())
        .or_else(|| legacy_current.clone());

    let desired_model = requested_model.trim();
    let skip_model = desired_model.is_empty()
        || config
            .default_model_slugs
            .iter()
            .any(|slug| slug.eq_ignore_ascii_case(desired_model));
    if !skip_model {
        let model_route = if let Some(model_option) = model_option.as_ref() {
            let exact = offered_models.iter().any(|value| value == desired_model);
            let legacy = !exact && legacy_family(&offered_models, desired_model).is_some();
            if !exact && !legacy && !config.allow_unlisted_model {
                if offered_models.is_empty() && current_model.is_some() {
                    Some(("option", None))
                } else {
                    return Err(format!(
                        "{} model '{desired_model}' is unavailable for this account. Select an available model.",
                        config.display_name
                    ));
                }
            } else {
                Some(("option", Some(model_option.id.clone())))
            }
        } else if !legacy_available.is_empty() || config.allow_unlisted_model {
            let exact = legacy_available.iter().any(|value| value == desired_model);
            let legacy = !exact && legacy_family(&legacy_available, desired_model).is_some();
            if !exact && !legacy && !config.allow_unlisted_model {
                return Err(format!(
                    "{} model '{desired_model}' is unavailable for this account. Select an available model.",
                    config.display_name
                ));
            }
            Some(("legacy", None))
        } else {
            None
        };
        if let Some((route, model_config_id)) = model_route {
            if current_model.as_deref() != Some(desired_model) {
                *next_id += 1;
                if route == "option" {
                    let config_id = model_config_id.unwrap_or_else(|| "model".to_string());
                    let result = rpc_request(
                        reader,
                        stdin,
                        *next_id,
                        "session/set_config_option",
                        json!({
                            "sessionId": acp_session_id,
                            "configId": config_id,
                            "value": desired_model,
                        }),
                        config,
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
                } else {
                    rpc_request(
                        reader,
                        stdin,
                        *next_id,
                        "session/set_model",
                        json!({
                            "sessionId": acp_session_id,
                            "modelId": desired_model,
                        }),
                        config,
                        events,
                        cancel,
                        harness_cancelled,
                        stderr,
                    )
                    .await?;
                }
                current_model = Some(desired_model.to_string());
            }
        }
    }

    let variant = requested_variant.trim();
    let mut variant_applied = false;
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
            match picked {
                Some(value) => {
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
                            config,
                            events,
                            cancel,
                            harness_cancelled,
                            stderr,
                        )
                        .await?;
                    }
                    variant_applied = true;
                }
                None if !thought.values.is_empty() && config.strict_variant_validation => {
                    return Err(format!(
                        "{} model '{}' does not offer reasoning variant '{}'. Available: {}.",
                        config.display_name,
                        if desired_model.is_empty() {
                            "selected"
                        } else {
                            desired_model
                        },
                        variant,
                        thought.values.join(", ")
                    ));
                }
                None => {}
            }
        }
    }

    if config.variant_via_set_model_meta && !variant.is_empty() && !variant_applied {
        if let Some(target) = current_model.clone().or_else(|| {
            (!desired_model.is_empty()).then(|| desired_model.to_string())
        }) {
            if target != "default" {
                *next_id += 1;
                rpc_request(
                    reader,
                    stdin,
                    *next_id,
                    "session/set_model",
                    json!({
                        "sessionId": acp_session_id,
                        "modelId": target,
                        "_meta": { "reasoningEffort": variant },
                    }),
                    config,
                    events,
                    cancel,
                    harness_cancelled,
                    stderr,
                )
                .await?;
            }
        }
    }

    if config.permission_autopilot {
        let autopilot = if permission_mode == "always-approve" {
            "on"
        } else {
            "off"
        };
        let current = options
            .iter()
            .find(|option| option.id == "autopilot")
            .and_then(|option| option.current.clone());
        if current.as_deref() != Some(autopilot) {
            *next_id += 1;
            let _ = rpc_request(
                reader,
                stdin,
                *next_id,
                "session/set_config_option",
                json!({
                    "sessionId": acp_session_id,
                    "configId": "autopilot",
                    "value": autopilot,
                }),
                config,
                events,
                cancel,
                harness_cancelled,
                stderr,
            )
            .await;
        }
    }
    Ok(())
}

async fn wait_state_idle(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    stdin: &mut ChildStdin,
    config: &AcpHarnessConfig,
    events: &mut TurnEvents<'_>,
    cancel: &AtomicBool,
    harness_cancelled: &AtomicBool,
    stderr: &Arc<Mutex<String>>,
) -> Result<(), String> {
    while !events.state_idle {
        let Some(line) = next_line_or_cancel(reader, cancel, harness_cancelled).await? else {
            let suffix = stderr_suffix(stderr);
            return Err(format!(
                "{} harness exited before the turn finished.{suffix}",
                config.display_name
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
    Ok(())
}

async fn run_turn_acp(
    config: AcpHarnessConfig,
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
    apply_environment(&mut command, &config)?;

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
    let mut events = TurnEvents::new(turn.session_id.clone(), &tx);
    let mut next_id = 0u64;

    let result = match tokio::time::timeout(
        config.turn_timeout,
        run_protocol(
            &config,
            &turn,
            &mut reader,
            &mut stdin,
            &mut events,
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
            "{} harness turn timed out after {:?}.",
            config.display_name, config.turn_timeout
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
    config: &AcpHarnessConfig,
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
    let mut initialize_params = json!({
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
    });
    if let Some(meta) = &config.initialize_meta {
        initialize_params
            .as_object_mut()
            .map(|object| object.insert("_meta".to_string(), meta.clone()));
    }
    let initialize = rpc_request(
        reader,
        stdin,
        *next_id,
        "initialize",
        initialize_params,
        config,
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
        let preferred = match &config.auth_method {
            Some(method) if advertised_auth.iter().any(|known| known == method) => {
                Some(method.clone())
            }
            _ => advertised_auth.first().cloned(),
        };
        if let Some(preferred) = preferred {
            *next_id += 1;
            let auth_result = rpc_request(
                reader,
                stdin,
                *next_id,
                "authenticate",
                json!({ "methodId": preferred }),
                config,
                events,
                cancel,
                harness_cancelled,
                stderr,
            )
            .await;
            if let Err(error) = auth_result {
                let fallback_available = config.fallback_auth_method.as_deref().is_some_and(
                    |method| {
                        advertised_auth.iter().any(|known| known == method)
                            && config.fallback_auth_env.iter().any(|name| {
                                config
                                    .env
                                    .get(name)
                                    .is_some_and(|key| non_empty_env(key))
                                    || std::env::var(name)
                                        .ok()
                                        .is_some_and(|key| non_empty_env(&key))
                            })
                    },
                );
                if fallback_available {
                    if let Some(method) = &config.fallback_auth_method {
                        *next_id += 1;
                        rpc_request(
                            reader,
                            stdin,
                            *next_id,
                            "authenticate",
                            json!({ "methodId": method }),
                            config,
                            events,
                            cancel,
                            harness_cancelled,
                            stderr,
                        )
                        .await?;
                    }
                } else {
                    return Err(error);
                }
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
        config,
        events,
        cancel,
        harness_cancelled,
        stderr,
    )
    .await?;
    let acp_session_id = shared_value(&new_session, "sessionId")
        .or_else(|| shared_value(&new_session, "session_id"))
        .ok_or_else(|| format!("{} session/new returned no sessionId.", config.display_name))?;
    let options = parse_config_options(&new_session);
    apply_model_and_variant(
        reader,
        stdin,
        &acp_session_id,
        turn.model.as_deref().unwrap_or(""),
        turn.thinking.as_deref().unwrap_or(""),
        &turn.permission_mode,
        &new_session,
        options,
        config,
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
    let mut attempts = 0;
    loop {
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
        match wait_response(
            reader,
            stdin,
            prompt_id,
            "session/prompt",
            config,
            events,
            cancel,
            harness_cancelled,
            stderr,
        )
        .await
        {
            Ok(result) => {
                if let Some(usage) = result.get("usage").filter(|usage| !usage.is_null()) {
                    events.usage(usage).await;
                }
                if let Some(error) = result.get("error").filter(|value| !value.is_null()) {
                    return Err(format_rpc_error(config, "session/prompt", error));
                }
                let stop_reason = result
                    .get("stopReason")
                    .and_then(Value::as_str)
                    .or_else(|| events.stop_reason.as_deref());
                if let Some(reason) = stop_reason {
                    if reason == "error" || reason == "refusal" {
                        return Err(format!(
                            "{} ended the turn with an error.",
                            config.display_name
                        ));
                    }
                    if reason == "cancelled" || reason == "canceled" {
                        return Err(format!("{} turn cancelled.", config.display_name));
                    }
                } else {
                    wait_state_idle(
                        reader,
                        stdin,
                        config,
                        events,
                        cancel,
                        harness_cancelled,
                        stderr,
                    )
                    .await?;
                    if events
                        .stop_reason
                        .as_deref()
                        .is_some_and(|reason| reason == "error" || reason == "refusal")
                    {
                        return Err(format!(
                            "{} ended the turn with an error.",
                            config.display_name
                        ));
                    }
                }
                return Ok(());
            }
            Err(error)
                if config.prompt_busy_retry
                    && attempts < 20
                    && error.to_ascii_lowercase().contains("already processing") =>
            {
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::path::{Path, PathBuf};

    fn mock_acp_script(dir: &Path) -> PathBuf {
        let path = dir.join("mock-acp");
        let script = r#"#!/usr/bin/env python3
import json, os, sys

log_path = os.environ.get("MOCK_ACP_LOG")
def record(entry):
    if log_path:
        with open(log_path, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(entry) + "\n")

record({"kind": "spawn", "argv": sys.argv[1:], "env": {k: os.environ.get(k, "") for k in ("XAI_API_KEY", "MOCK_ENV", "GROK_OAUTH2_REFERRER")}})

model = os.environ.get("MOCK_ACP_INITIAL_MODEL", "grok-4.5")
thought = "medium"
autopilot = "on"
def options():
    return [
        {"configId": os.environ.get("MOCK_MODEL_ID", "model"), "name": "Model", "category": "model", "type": "select",
         "currentValue": model, "options": [{"value": "grok-4.5", "name": "Grok 4.5"}, {"value": "grok-code-fast", "name": "Grok Code Fast"}]},
        {"configId": os.environ.get("MOCK_THOUGHT_ID", "thought_level"), "name": "Reasoning", "category": "thought_level", "type": "select",
         "currentValue": thought, "options": [{"value": "low", "name": "Low"}, {"value": "medium", "name": "Medium"}, {"value": "high", "name": "High"}]},
        {"configId": "autopilot", "name": "Autopilot", "category": "mode", "type": "select",
         "currentValue": autopilot, "options": [{"value": "on", "name": "On"}, {"value": "off", "name": "Off"}]},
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
    mid = msg.get("id")
    params = msg.get("params") or {}
    record({"kind": "frame", "method": method, "id": mid, "params": params})
    if method == "initialize":
        if os.environ.get("MOCK_ACP_NO_AUTH"):
            auth = []
        else:
            auth = [{"id": "cached_token", "name": "Grok account"}, {"id": "xai.api_key", "name": "xAI API key"}]
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 2, "authMethods": auth, "agentInfo": {"name": "mock-acp", "version": "1.0.0"}}})
    elif method == "authenticate":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "acp-session-1", "configOptions": options()}})
    elif method == "session/set_config_option":
        cid = params.get("configId")
        value = params.get("value")
        if cid in ("model", "provider", os.environ.get("MOCK_MODEL_ID", "model")):
            model = value
        elif cid in ("thought_level", "reasoning", "effort", os.environ.get("MOCK_THOUGHT_ID", "thought_level")):
            thought = value
        elif cid == "autopilot":
            autopilot = value
        send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": options()}})
    elif method == "session/set_model":
        model = params.get("modelId", model)
        effort = (params.get("_meta") or {}).get("reasoningEffort")
        if effort:
            thought = effort
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/prompt":
        tree_file = os.environ.get("MOCK_ACP_TREE")
        if tree_file:
            import subprocess, time
            child = subprocess.Popen(["sleep", "300"])
            with open(tree_file, "w", encoding="utf-8") as handle:
                handle.write("%d\n%d\n" % (os.getpid(), child.pid))
            while True:
                time.sleep(1)
        if os.environ.get("MOCK_ACP_ERROR"):
            send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32000, "message": "Sign in required"}})
            continue
        if os.environ.get("MOCK_ACP_TOOL"):
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "acp-session-1", "update": {"sessionUpdate": "tool_call", "toolCallId": "tool-1", "title": "Read", "status": "in_progress", "rawInput": {"path": "README.md"}}}})
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "acp-session-1", "update": {"sessionUpdate": "tool_call_update", "toolCallId": "tool-1", "title": "Read", "status": "completed", "rawOutput": "read it"}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "acp-session-1", "update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Checking via ACP."}}}})
        text = "%s harness ran %s (%s, autopilot=%s)" % (os.environ.get("MOCK_ACP_LABEL", "ACP"), model, thought, autopilot)
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "acp-session-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "acp-session-1", "update": {"sessionUpdate": "state_update", "state": "idle", "usage": {"inputTokens": 14, "outputTokens": 6, "cachedReadTokens": 4}}}})
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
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

    fn grok_config(script: &Path, env: BTreeMap<String, String>) -> AcpHarnessConfig {
        AcpHarnessConfig::new(
            "grok",
            "Grok",
            script.to_string_lossy().to_string(),
            ["agent", "stdio"],
        )
        .with_env(env)
        .with_error_wording(
            "Grok CLI",
            "Install Grok CLI and run `grok login` before sending a turn.",
            " (run `grok login`)",
        )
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
    async fn shared_acp_adapter_runs_model_variant_and_streams_tool_and_usage() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_acp_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_ACP_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("MOCK_ACP_TOOL".to_string(), "1".to_string());
        env.insert("MOCK_ACP_LABEL".to_string(), "Grok".to_string());
        env.insert("MOCK_ENV".to_string(), "forwarded".to_string());
        env.insert("MOCK_ACP_INITIAL_MODEL".to_string(), "grok-code-fast".to_string());
        let mut config = grok_config(&script, env).with_auth_method("cached_token");
        config.default_model_slugs = vec!["default".to_string(), "grok-build".to_string()];
        config.strict_variant_validation = false;
        config.variant_via_set_model_meta = true;
        let harness = AcpHarness::new(config).unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("grok"), SessionId::new("chat-grok"), "Say hi via Grok");
        turn.model = Some("grok-4.5".to_string());
        turn.thinking = Some("high".to_string());
        turn.workspace_dir = Some(dir.path().to_string_lossy().to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::AssistantDelta { delta, .. }
                if delta == "Grok harness ran grok-4.5 (high, autopilot=on)"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::ToolCallFinished { id, result, .. } if id == "tool-1" && result == "read it"
        )), "{events:?}");
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::TokenUsage { input: 14, cached: Some(4), output: 6, .. }
        )), "{events:?}");
        assert!(matches!(events.last(), Some(HarnessServerEvent::Done { .. })));
        let frames: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let spawn = frames.iter().find(|frame| frame["kind"] == "spawn").unwrap();
        assert_eq!(spawn["argv"][0], "agent");
        assert_eq!(spawn["argv"][1], "stdio");
        assert_eq!(spawn["env"]["MOCK_ENV"], "forwarded");
        assert!(frames.iter().any(|frame| {
            frame["method"] == "session/set_config_option"
                && frame["params"]["configId"] == "model"
                && frame["params"]["value"] == "grok-4.5"
        }));
        assert!(frames.iter().any(|frame| {
            frame["method"] == "session/set_config_option"
                && frame["params"]["configId"] == "thought_level"
                && frame["params"]["value"] == "high"
        }));
    }

    #[tokio::test]
    async fn shared_acp_adapter_honors_kiro_style_options_and_autopilot() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_acp_script(dir.path());
        let mut env = BTreeMap::new();
        env.insert("MOCK_ACP_NO_AUTH".to_string(), "1".to_string());
        env.insert("MOCK_ACP_LABEL".to_string(), "Kiro".to_string());
        env.insert("MOCK_THOUGHT_ID".to_string(), "effortLevel".to_string());
        let mut config = AcpHarnessConfig::new(
            "kiro",
            "Kiro",
            script.to_string_lossy().to_string(),
            ["acp", "--agent-engine=v3", "--auth-method=cli"],
        )
        .with_env(env);
        config.default_model_slugs = vec!["default".to_string(), "auto".to_string()];
        config.allow_unlisted_model = true;
        config.strict_variant_validation = false;
        config.permission_autopilot = true;
        let harness = AcpHarness::new(config).unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("kiro"), SessionId::new("chat-kiro"), "Say hi via Kiro");
        turn.model = Some("grok-4.5".to_string());
        turn.thinking = Some("high".to_string());
        turn.permission_mode = "manual".to_string();
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::AssistantDelta { delta, .. }
                if delta == "Kiro harness ran grok-4.5 (high, autopilot=off)"
        )), "{events:?}");
    }

    #[tokio::test]
    async fn default_model_slug_keeps_the_agents_current_model() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_acp_script(dir.path());
        let log = dir.path().join("requests.jsonl");
        let mut env = BTreeMap::new();
        env.insert("MOCK_ACP_LOG".to_string(), log.to_string_lossy().to_string());
        env.insert("MOCK_ACP_NO_AUTH".to_string(), "1".to_string());
        env.insert("MOCK_ACP_LABEL".to_string(), "ACP".to_string());
        let config = AcpHarnessConfig::new(
            "acp-registry",
            "ACP Registry",
            script.to_string_lossy().to_string(),
            Vec::<String>::new(),
        )
        .with_env(env);
        let harness = AcpHarness::new(config).unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("acp-registry"), SessionId::new("chat-acp"), "hello");
        turn.model = Some("default".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(events.iter().any(|event| matches!(
            event,
            HarnessServerEvent::AssistantDelta { delta, .. }
                if delta == "ACP harness ran grok-4.5 (medium, autopilot=on)"
        )), "{events:?}");
        let frames: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(
            !frames
                .iter()
                .any(|frame| frame["method"] == "session/set_config_option"
                    && frame["params"]["configId"] == "model"),
            "the default slug never writes a model: {frames:?}"
        );
    }

    #[tokio::test]
    async fn acp_missing_cli_and_sign_in_errors_are_clear() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-such-acp");
        let harness = AcpHarness::new(grok_config(&missing, BTreeMap::new())).unwrap();
        let turn = HarnessTurn::new(HarnessId::new("grok"), SessionId::new("chat-missing"), "hello");
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("missing CLI error");
        assert!(message.contains("Grok CLI"), "{message}");
        assert!(message.contains("not found"), "{message}");
        assert!(message.contains("grok login"), "{message}");

        let script = mock_acp_script(dir.path());
        let mut env = BTreeMap::new();
        env.insert("MOCK_ACP_ERROR".to_string(), "1".to_string());
        let harness = AcpHarness::new(grok_config(&script, env)).unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("grok"), SessionId::new("chat-auth"), "hello");
        turn.model = Some("grok-4.5".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("auth error");
        assert!(message.contains("Sign in to Grok"), "{message}");
    }

    #[tokio::test]
    async fn unavailable_model_is_rejected_before_prompting() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_acp_script(dir.path());
        let mut config = grok_config(&script, BTreeMap::new());
        config.allow_unlisted_model = false;
        let harness = AcpHarness::new(config).unwrap();
        let mut turn = HarnessTurn::new(HarnessId::new("grok"), SessionId::new("chat-model"), "hello");
        turn.model = Some("not-a-model".to_string());
        let events = collect(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        let message = events
            .iter()
            .find_map(|event| match event {
                HarnessServerEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .expect("model error");
        assert!(message.contains("Grok model 'not-a-model' is unavailable"), "{message}");
    }
    #[tokio::test]
    async fn acp_turn_timeout_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_acp_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert("MOCK_ACP_NO_AUTH".to_string(), "1".to_string());
        env.insert(
            "MOCK_ACP_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let config = grok_config(&script, env)
            .with_turn_timeout(Duration::from_millis(500))
            .with_kill_timeout(Duration::from_secs(2));
        let harness = AcpHarness::new(config).unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("grok"),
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
    async fn acp_cancel_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_acp_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert("MOCK_ACP_NO_AUTH".to_string(), "1".to_string());
        env.insert(
            "MOCK_ACP_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let harness = AcpHarness::new(grok_config(&script, env)).unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("grok"),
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

    #[tokio::test]
    async fn acp_dropped_stream_kills_child_and_grandchild_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let script = mock_acp_script(dir.path());
        let pid_file = dir.path().join("tree.pids");
        let mut env = BTreeMap::new();
        env.insert("MOCK_ACP_NO_AUTH".to_string(), "1".to_string());
        env.insert(
            "MOCK_ACP_TREE".to_string(),
            pid_file.to_string_lossy().to_string(),
        );
        let harness = AcpHarness::new(grok_config(&script, env)).unwrap();
        let turn = HarnessTurn::new(
            HarnessId::new("grok"),
            SessionId::new("chat-tree-drop"),
            "hang",
        );
        let run = harness.run(turn, Arc::new(AtomicBool::new(false)));
        let (parent, grandchild) = tokio::task::spawn_blocking({
            let pid_file = pid_file.clone();
            move || read_tree_pids(&pid_file)
        })
        .await
        .unwrap();
        drop(run);
        assert_process_gone(parent).await;
        assert_process_gone(grandchild).await;
    }

}
