//! Antigravity harness adapter.
//!
//! Antigravity's CLI (`agy`) exposes an Agent Client Protocol (ACP) server via
//! `agy acp`. The shared `goble-harness-acp` crate owns the JSON-RPC framing;
//! this crate keeps the Antigravity identity, configuration surface and error
//! wording so the daemon registers it as [`HarnessId::new("antigravity")`].

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use goble_harness_acp::{AcpHarness, AcpHarnessConfig};
use goble_harness_runtime::{HarnessRun, HarnessRuntime};
use goble_harness_types::{HarnessCapabilities, HarnessCatalog, HarnessId, HarnessTurn};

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

    fn acp_config(&self) -> AcpHarnessConfig {
        AcpHarnessConfig {
            id: "antigravity".to_string(),
            display_name: "Antigravity".to_string(),
            command: self.command.clone(),
            args: self.args.clone(),
            env: self.env.clone(),
            auth_method: Some(self.auth_method.clone()),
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
            missing_hint:
                "Install Antigravity and run `agy login` before sending a turn.".to_string(),
            sign_in_hint: " (run `agy login`)".to_string(),
            initialize_meta: None,
            variant_via_set_model_meta: false,
            permission_autopilot: false,
            prompt_busy_retry: false,
            turn_timeout: goble_harness_runtime::DEFAULT_TURN_TIMEOUT,
            kill_timeout: goble_harness_runtime::DEFAULT_KILL_TIMEOUT,
        }
    }
}

/// The runtime adapter registered in the daemon as [`HarnessId::new("antigravity")`].
pub struct AntigravityHarness {
    config: AntigravityHarnessConfig,
    inner: AcpHarness,
    cancelled: Arc<AtomicBool>,
}

impl AntigravityHarness {
    pub fn new(config: AntigravityHarnessConfig) -> anyhow::Result<Self> {
        if config.command.trim().is_empty() {
            anyhow::bail!("Antigravity harness requires a command");
        }
        let inner = AcpHarness::new(config.acp_config())?;
        Ok(Self {
            config,
            inner,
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
        self.inner = self.inner.with_store(store);
        self
    }

    pub fn config(&self) -> &AntigravityHarnessConfig {
        &self.config
    }
}

impl HarnessRuntime for AntigravityHarness {
    fn id(&self) -> HarnessId {
        HarnessId::new("antigravity")
    }

    fn capabilities(&self) -> HarnessCapabilities {
        self.inner.capabilities()
    }

    fn catalog(&self) -> HarnessCatalog {
        HarnessCatalog::empty()
    }

    fn run(&self, turn: HarnessTurn, cancel: Arc<AtomicBool>) -> HarnessRun {
        self.inner.run(turn, cancel)
    }

    fn cancel(&self) {
        self.cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
        self.inner.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use goble_harness_protocol::HarnessServerEvent;
    use goble_harness_types::SessionId;
    use serde_json::Value;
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
