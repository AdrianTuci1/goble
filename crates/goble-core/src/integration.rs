//! T3 Code's integration seam, in Rust: one adapter per agent integration,
//! exposing detection, auth/connect state, models and effort levels to the
//! composer selector and Settings.
//!
//! The registry is deliberately data-driven: `AntigravityAdapter` reads the
//! real `agy` CLI (`--version`, `models`, config/auth), while the generic CLI
//! adapters only report PATH/version state. Nothing here invents model rows.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::harness::{path_dirs, resolve_command_in};
use serde_json::{json, Value};

/// What an integration reports about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntegrationHealth {
    /// Installed, authenticated and able to run models.
    Connected,
    /// Installed but its sign-in state cannot be verified locally.
    Installed,
    /// Installed but signed out.
    NotAuthenticated,
    /// The CLI is not on PATH.
    NotFound,
    /// Disabled by the user's harness config.
    Disabled,
}

impl IntegrationHealth {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Installed => "installed · sign-in not checked",
            Self::NotAuthenticated => "needs auth",
            Self::NotFound => "not found",
            Self::Disabled => "disabled",
        }
    }
}

/// One model an integration can run, with the effort levels it supports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationModel {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
}

/// The snapshot both the selector and Settings render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationSnapshot {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub installed: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub health: IntegrationHealth,
    pub auth: String,
    pub models: Vec<IntegrationModel>,
    pub config_path: Option<String>,
    pub detail: String,
}

impl IntegrationSnapshot {
    pub fn model_names(&self) -> Vec<String> {
        self.models.iter().map(|model| model.name.clone()).collect()
    }
}

/// One command's captured output, including a non-zero exit for auth probes.
#[derive(Clone, Debug, Default)]
pub struct ProbeOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Interactions that need a live stdio session (ACP session/new, Codex
/// app-server model/list, Pi RPC get_available_models) rather than one-shot
/// `--version`/`models` output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionProbeProtocol {
    Acp,
    CodexAppServer,
    PiRpc,
}

#[derive(Clone, Debug)]
pub struct SessionProbeRequest {
    pub protocol: SessionProbeProtocol,
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct SessionProbeResult {
    pub models: Vec<IntegrationModel>,
    pub authenticated: Option<bool>,
    pub auth_label: Option<String>,
    pub detail: Option<String>,
}

/// Filesystem/process access, injectable so adapter tests use fixtures.
pub trait Probe {
    fn resolve(&self, command: &str) -> Option<PathBuf>;
    fn run(&self, program: &Path, args: &[&str]) -> Option<String>;
    fn exists(&self, path: &Path) -> bool;
    fn home(&self) -> Option<PathBuf>;

    /// Run a command and keep its exit code and stderr (auth probes).
    fn run_output(&self, program: &Path, args: &[&str]) -> Option<ProbeOutput> {
        self.run(program, args).map(|stdout| ProbeOutput {
            success: true,
            code: Some(0),
            stdout,
            stderr: String::new(),
        })
    }

    /// Probe live models/auth over a provider's stdio protocol.
    fn session_probe(&self, _request: &SessionProbeRequest) -> Option<SessionProbeResult> {
        None
    }
}

/// Wall-clock bound for one one-shot detection probe (`--version`, `models`,
/// `whoami`, ...). A hung CLI must not hold the detection thread forever.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

thread_local! {
    /// The cancellation flag of the detection pass running on this thread, if
    /// any. `SystemProbe` consults it so shutdown kills an in-flight probe
    /// promptly instead of waiting for the timeout.
    static ACTIVE_PROBE_CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

fn current_probe_cancel() -> Option<Arc<AtomicBool>> {
    ACTIVE_PROBE_CANCEL.with(|slot| slot.borrow().clone())
}

struct ProbeCancelGuard {
    previous: Option<Arc<AtomicBool>>,
}

impl Drop for ProbeCancelGuard {
    fn drop(&mut self) {
        ACTIVE_PROBE_CANCEL.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

fn with_probe_cancel<R>(cancel: Arc<AtomicBool>, work: impl FnOnce() -> R) -> R {
    let previous = ACTIVE_PROBE_CANCEL.with(|slot| slot.borrow_mut().replace(cancel));
    let _guard = ProbeCancelGuard { previous };
    work()
}

fn run_probe_command(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Option<std::process::Output> {
    let cancel = current_probe_cancel();
    if cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::SeqCst))
    {
        return None;
    }
    let mut command = Command::new(program);
    command.args(args);
    crate::process_guard::run_command_with_input_cancellable(
        command,
        None,
        timeout,
        "integration probe",
        cancel.as_deref(),
    )
    .ok()
}

/// The real machine probe: PATH, `Command` and the filesystem.
pub struct SystemProbe;

impl Probe for SystemProbe {
    fn resolve(&self, command: &str) -> Option<PathBuf> {
        resolve_command_in(command, &path_dirs())
    }

    fn run(&self, program: &Path, args: &[&str]) -> Option<String> {
        let output = run_probe_command(program, args, PROBE_TIMEOUT)?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn run_output(&self, program: &Path, args: &[&str]) -> Option<ProbeOutput> {
        let output = run_probe_command(program, args, PROBE_TIMEOUT)?;
        Some(ProbeOutput {
            success: output.status.success(),
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn home(&self) -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
    }

    fn session_probe(&self, request: &SessionProbeRequest) -> Option<SessionProbeResult> {
        live_session_probe(request)
    }
}

/// One integration's adapter. The registry is a `Vec<Box<dyn ...>>`, so adding
/// a provider is a new adapter, not a new branch in the composer.
pub trait IntegrationAdapter {
    fn id(&self) -> &'static str;
    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot;
}

/// Antigravity's adapter: `agy` on PATH, its version, local config/auth state,
/// and the model list the CLI reports. Models are runtime data — on a machine
/// without `agy` the adapter reports `not found` and no models.
pub struct AntigravityAdapter;

impl IntegrationAdapter for AntigravityAdapter {
    fn id(&self) -> &'static str {
        "antigravity"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let command = "agy";
        let path = probe.resolve(command);
        let config_candidates = config_candidates(probe);
        let config_path = config_candidates
            .iter()
            .find(|path| probe.exists(path))
            .cloned()
            .or_else(|| config_candidates.first().cloned());
        let version = path
            .as_ref()
            .and_then(|binary| probe.run(binary, &["--version"]))
            .map(|output| output.lines().next().unwrap_or("").trim().to_string())
            .filter(|line| !line.is_empty());
        let models = path
            .as_ref()
            .and_then(|binary| probe.run(binary, &["models"]))
            .map(|output| parse_model_lines(&output))
            .unwrap_or_default();
        let auth = auth_label(probe, config_path.as_deref(), &models);
        let health = match (&path, auth.as_str()) {
            (None, _) => IntegrationHealth::NotFound,
            (Some(_), "not authenticated") => IntegrationHealth::NotAuthenticated,
            (Some(_), _) if !models.is_empty() => IntegrationHealth::Connected,
            (Some(_), _) => IntegrationHealth::Installed,
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`agy` was not found on PATH. Install Antigravity and run `agy login`.".to_string()
            }
            IntegrationHealth::NotAuthenticated => {
                "`agy` is installed but not signed in. Run `agy login` to connect.".to_string()
            }
            IntegrationHealth::Installed => {
                "`agy` is installed. Sign-in is checked when a session starts.".to_string()
            }
            IntegrationHealth::Connected => {
                format!("`agy` is connected and reports {} model(s).", models.len())
            }
            IntegrationHealth::Disabled => {
                "Antigravity is disabled in the harness config.".to_string()
            }
        };
        IntegrationSnapshot {
            id: "antigravity".to_string(),
            name: "Antigravity".to_string(),
            icon: "harness-antigravity".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

fn config_candidates(probe: &dyn Probe) -> Vec<PathBuf> {
    let Some(home) = probe.home() else {
        return Vec::new();
    };
    vec![
        home.join(".config").join("antigravity"),
        home.join(".config").join("agy"),
        home.join(".antigravity"),
        home.join(".gemini").join("antigravity"),
    ]
}

fn auth_label(
    probe: &dyn Probe,
    config_path: Option<&Path>,
    models: &[IntegrationModel],
) -> String {
    if std::env::var_os("ANTIGRAVITY_API_KEY").is_some_and(|key| !key.is_empty()) {
        return "authenticated · API key".to_string();
    }
    if config_path.is_some_and(|path| probe.exists(path)) {
        // Antigravity's local check verifies installation, not Google sign-in;
        // T3 labels this "Sign-in not checked" rather than a false connected.
        return "sign-in not checked".to_string();
    }
    if !models.is_empty() {
        return "authenticated · CLI session".to_string();
    }
    "not authenticated".to_string()
}

/// Parse `agy models` (and ACP model-list fixtures): one model per non-empty
/// line, tolerating bullet/indent prefixes, `id<TAB>name`, `id - name`, and
/// JSON lines/shapes. Reasoning variants arrive either as a trailing
/// parenthetical in a model name (`Gemini 4 Hydrogen (Medium)`) or as a
/// reasoning suffix on the id (`gemini-3.8-flash-high`); the parser folds those
/// into one model with its `efforts` list and keeps the display name clean, so
/// the picker does not render a stale `(Medium)` label.
pub fn parse_model_lines(output: &str) -> Vec<IntegrationModel> {
    let trimmed = output.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
            let mut models = Vec::new();
            parse_model_json(&value, &mut models);
            if !models.is_empty() {
                return models;
            }
        }
    }
    let mut models: Vec<IntegrationModel> = Vec::new();
    for raw in output.lines() {
        let line = raw.trim().trim_start_matches(['-', '*', '•']).trim();
        if line.is_empty()
            || line.ends_with(':')
            || line.to_ascii_lowercase().contains("available models")
        {
            continue;
        }
        if line.starts_with('{') || line.starts_with('[') {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                parse_model_json(&value, &mut models);
                continue;
            }
        }
        let (raw_id, raw_name) = if let Some((id, name)) = line.split_once('\t') {
            (id.trim(), name.trim())
        } else if let Some((id, name)) = line.split_once(" - ") {
            (id.trim(), name.trim())
        } else {
            (line, line)
        };
        if raw_id.is_empty() {
            continue;
        }
        let (name, name_variant) = split_trailing_variant(raw_name);
        let (id, id_variant) = split_id_variant(raw_id);
        let variant = name_variant.or(id_variant);
        let display_name = if name.is_empty() {
            id.clone()
        } else {
            name
        };
        add_model_entry(&mut models, &id, &display_name, variant);
    }
    models
}

/// Fold a parsed model entry into the result: an entry with a reasoning variant
/// merges into the base model that owns the same id (or clean display name),
/// appending the variant in encounter order.
fn add_model_entry(
    models: &mut Vec<IntegrationModel>,
    id: &str,
    name: &str,
    variant: Option<String>,
) {
    if id.is_empty() {
        return;
    }
    if let Some(existing) = models
        .iter_mut()
        .find(|model| model.id == id || model.name.eq_ignore_ascii_case(name))
    {
        // Keep the cleanest display name: a later variantless base line wins
        // over an earlier parenthetical variant name for the same model.
        if existing.name.contains('(') && !name.contains('(') {
            existing.name = name.to_string();
        }
        if let Some(variant) = variant {
            if !existing.efforts.iter().any(|effort| effort == &variant) {
                existing.efforts.push(variant);
            }
        }
        return;
    }
    models.push(IntegrationModel {
        id: id.to_string(),
        name: name.to_string(),
        efforts: variant.into_iter().collect(),
    });
}

/// A reasoning label's machine id, when `raw` names one.
fn reasoning_level_id(raw: &str) -> Option<String> {
    let normalized = raw
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_'], "-");
    let id = match normalized.as_str() {
        "off" => "off",
        "minimal" => "minimal",
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "extra-high" | "xhigh" | "x-high" => "xhigh",
        "max" | "maximum" => "max",
        "on" => "on",
        _ => return None,
    };
    Some(id.to_string())
}

/// Split a trailing reasoning parenthetical from a model display name:
/// `Gemini 3.8 Flash (High)` -> (`Gemini 3.8 Flash`, `Some("high")`). Other
/// parentheticals (such as `(preview)`) stay in the name.
fn split_trailing_variant(name: &str) -> (String, Option<String>) {
    let trimmed = name.trim();
    if let Some(open) = trimmed.rfind('(') {
        if trimmed.ends_with(')') && open + 1 < trimmed.len() {
            let inner = &trimmed[open + 1..trimmed.len() - 1];
            if let Some(variant) = reasoning_level_id(inner) {
                let base = trimmed[..open].trim_end();
                if !base.is_empty() {
                    return (base.to_string(), Some(variant));
                }
            }
        }
    }
    (trimmed.to_string(), None)
}

/// Split a legacy reasoning suffix from a model id:
/// `gemini-3.8-flash-high` -> (`gemini-3.8-flash`, `Some("high")`). A suffix
/// only counts when it names a known reasoning level and leaves a base id.
fn split_id_variant(id: &str) -> (String, Option<String>) {
    let trimmed = id.trim();
    if let Some((base, suffix)) = trimmed.rsplit_once('-') {
        if !base.is_empty() {
            if let Some(variant) = reasoning_level_id(suffix) {
                return (base.to_string(), Some(variant));
            }
        }
    }
    (trimmed.to_string(), None)
}

/// Parse JSON model lists: a plain array, an object with `models`, or an ACP
/// session/config JSON (`configOptions` / `models.availableModels`).
fn parse_model_json(value: &serde_json::Value, models: &mut Vec<IntegrationModel>) {
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                parse_model_json(item, models);
            }
        }
        serde_json::Value::Object(object) => {
            if let Some(models_value) = object.get("models") {
                if let Some(items) = models_value.as_array() {
                    for item in items {
                        parse_model_json(item, models);
                    }
                    return;
                }
                if models_value.is_object() {
                    if let Some(available) = models_value
                        .get("availableModels")
                        .and_then(|v| v.as_array())
                    {
                        for item in available {
                            parse_model_json(item, models);
                        }
                    }
                    if let Some(available) = models_value
                        .get("available_models")
                        .and_then(|v| v.as_array())
                    {
                        for item in available {
                            parse_model_json(item, models);
                        }
                    }
                    return;
                }
            }
            if let Some(items) = object
                .get("configOptions")
                .and_then(|v| v.as_array())
            {
                let mut found = Vec::new();
                let mut thought_levels = Vec::new();
                for option in items {
                    let id = option
                        .get("configId")
                        .or_else(|| option.get("id"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let category = option
                        .get("category")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let is_thought = category.eq_ignore_ascii_case("thought_level")
                        || category.eq_ignore_ascii_case("thinking")
                        || id.to_ascii_lowercase().contains("think")
                        || id.to_ascii_lowercase().contains("reason");
                    if is_thought {
                        if let Some(options) = option.get("options").and_then(|v| v.as_array()) {
                            for entry in options {
                                let Some(value) = entry
                                    .get("value")
                                    .and_then(|v| v.as_str())
                                    .and_then(reasoning_level_id)
                                else {
                                    continue;
                                };
                                if !thought_levels.contains(&value) {
                                    thought_levels.push(value);
                                }
                            }
                        }
                    } else if id.eq_ignore_ascii_case("model") || category == "model" {
                        if let Some(options) = option.get("options") {
                            parse_model_json(options, &mut found);
                        }
                    }
                }
                if !thought_levels.is_empty() {
                    for model in &mut found {
                        for level in &thought_levels {
                            if !model.efforts.contains(level) {
                                model.efforts.push(level.clone());
                            }
                        }
                    }
                }
                models.extend(found);
                return;
            }
            if let Some(available) = object
                .get("availableModels")
                .and_then(|v| v.as_array())
            {
                for item in available {
                    parse_model_json(item, models);
                }
                return;
            }
            let id = object
                .get("value")
                .or_else(|| object.get("id"))
                .or_else(|| object.get("slug"))
                .or_else(|| object.get("modelId"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            if id.is_empty() {
                // A grouped select option wraps its entries under `options`.
                if let Some(options) = object.get("options").and_then(|v| v.as_array()) {
                    for item in options {
                        parse_model_json(item, models);
                    }
                }
                return;
            }
            let raw_name = object
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(id);
            let (name, name_variant) = split_trailing_variant(raw_name);
            let (base_id, id_variant) = split_id_variant(id);
            let mut variant = name_variant.or(id_variant);
            let meta = object.get("_meta").and_then(Value::as_object);
            let meta_efforts = meta
                .and_then(|meta| {
                    meta.get("reasoningEfforts")
                        .or_else(|| meta.get("efforts"))
                        .or_else(|| meta.get("variants"))
                        .and_then(Value::as_array)
                })
                .cloned();
            if let Some(efforts) = object
                .get("efforts")
                .or_else(|| object.get("thinking"))
                .or_else(|| object.get("variants"))
                .and_then(|v| v.as_array())
                .cloned()
                .or(meta_efforts)
            {
                let levels: Vec<String> = efforts
                    .iter()
                    .filter_map(|entry| {
                        entry
                            .as_str()
                            .and_then(reasoning_level_id)
                            .or_else(|| {
                                entry
                                    .as_object()
                                    .and_then(|o| {
                                        o.get("value")
                                            .or_else(|| o.get("id"))
                                            .and_then(|v| v.as_str())
                                    })
                                    .and_then(reasoning_level_id)
                            })
                    })
                    .collect();
                if !levels.is_empty() {
                    add_model_entry(models, &base_id, &name, variant.take());
                    if let Some(existing) = models.iter_mut().rev().find(|m| m.id == base_id) {
                        for level in levels {
                            if !existing.efforts.contains(&level) {
                                existing.efforts.push(level);
                            }
                        }
                    }
                    return;
                }
            }
            add_model_entry(models, &base_id, &name, variant);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Live stdio probes (ACP session/new, Codex app-server model/list, Pi RPC)
// ---------------------------------------------------------------------------

const LIVE_PROBE_RESPONSE_TIMEOUT: Duration = Duration::from_secs(5);

struct LiveProcess {
    child: Child,
    pid: u32,
    stdin: std::process::ChildStdin,
    lines: mpsc::Receiver<String>,
    stderr: Arc<Mutex<String>>,
    cancel: Option<Arc<AtomicBool>>,
    deadline: Instant,
    next_id: u64,
    next_record_id: u64,
}

impl LiveProcess {
    fn spawn(
        request: &SessionProbeRequest,
        extra_env: &[(&str, &str)],
    ) -> Option<Self> {
        let cancel = current_probe_cancel();
        if cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
        {
            return None;
        }
        let mut command = Command::new(&request.command);
        command
            .args(&request.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = request.cwd.as_ref() {
            command.current_dir(cwd);
        }
        for (key, value) in &request.env {
            command.env(key, value);
        }
        for (key, value) in extra_env {
            command.env(key, value);
        }
        crate::process_guard::configure_process_group(&mut command);
        let mut child = command.spawn().ok()?;
        let pid = child.id();
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let stderr = child.stderr.take()?;
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let tail = Arc::new(Mutex::new(String::new()));
        {
            let tail = Arc::clone(&tail);
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines() {
                    let Ok(line) = line else { break };
                    let mut buffer = tail.lock().unwrap_or_else(|poison| poison.into_inner());
                    if !buffer.is_empty() {
                        buffer.push('\n');
                    }
                    buffer.push_str(&line);
                    if buffer.len() > 2000 {
                        let keep_from = buffer.len() - 2000;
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
        Some(Self {
            child,
            pid,
            stdin,
            lines,
            stderr: tail,
            cancel,
            deadline: Instant::now() + Duration::from_secs(10),
            next_id: 0,
            next_record_id: 0,
        })
    }

    fn is_cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    /// Wait for one line from stdout, waking often enough to honor
    /// cancellation and never blocking past `deadline`.
    fn next_line(&self, deadline: Instant) -> Option<String> {
        let deadline = deadline.min(self.deadline);
        loop {
            if self.is_cancelled() {
                return None;
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            let slice = (deadline - now).min(Duration::from_millis(25));
            match self.lines.recv_timeout(slice) {
                Ok(line) => return Some(line),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    fn write_value(&mut self, value: &Value) -> Option<()> {
        if self.is_cancelled() {
            return None;
        }
        let mut line = serde_json::to_string(value).ok()?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).ok()?;
        self.stdin.flush().ok()?;
        Some(())
    }

    fn send_rpc_request(&mut self, method: &str, params: Value) -> Option<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.write_value(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        Some(id)
    }

    fn notify_rpc(&mut self, method: &str, params: Option<Value>) -> Option<()> {
        let mut message = json!({
            "jsonrpc": "2.0",
            "method": method,
        });
        if let Some(params) = params {
            message
                .as_object_mut()?
                .insert("params".to_string(), params);
        }
        self.write_value(&message)
    }

    fn request_rpc(&mut self, method: &str, params: Value) -> Option<Value> {
        let id = self.send_rpc_request(method, params)?;
        self.wait_rpc_response(id, LIVE_PROBE_RESPONSE_TIMEOUT)
    }

    fn wait_rpc_response(&mut self, id: u64, timeout: Duration) -> Option<Value> {
        let deadline = (Instant::now() + timeout).min(self.deadline);
        loop {
            let line = self.next_line(deadline)?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if let Some(rid) = message.get("id") {
                let matches = rid.as_u64() == Some(id)
                    || rid.as_str() == Some(id.to_string().as_str());
                if matches {
                    if let Some(error) = message.get("error") {
                        log::debug!("live probe {id} error: {error}");
                        return None;
                    }
                    return Some(message.get("result").cloned().unwrap_or(Value::Null));
                }
                if let Some(method) = message.get("method").and_then(Value::as_str) {
                    let mut stdin_ok = true;
                    let response = json!({
                        "jsonrpc": "2.0",
                        "id": rid,
                        "error": { "code": -32601, "message": format!("probe does not implement {method}") },
                    });
                    if self.write_value(&response).is_none() {
                        stdin_ok = false;
                    }
                    if !stdin_ok {
                        return None;
                    }
                }
            }
        }
    }

    fn request_record(&mut self, record: Value) -> Option<Value> {
        self.next_record_id += 1;
        let id = format!("goble-probe-{}", self.next_record_id);
        let mut record = record;
        record
            .as_object_mut()?
            .insert("id".to_string(), json!(id));
        self.write_value(&record)?;
        let deadline = (Instant::now() + LIVE_PROBE_RESPONSE_TIMEOUT).min(self.deadline);
        loop {
            let line = self.next_line(deadline)?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if message.get("type").and_then(Value::as_str) == Some("response")
                && message.get("id").and_then(Value::as_str) == Some(id.as_str())
            {
                if message.get("success").and_then(Value::as_bool) == Some(true) {
                    return Some(message.get("data").cloned().unwrap_or(Value::Null));
                }
                return None;
            }
        }
    }

    fn stderr_tail(&self) -> String {
        self.stderr
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .trim()
            .to_string()
    }
}

impl Drop for LiveProcess {
    fn drop(&mut self) {
        // The child leads its own process group, so the whole group goes —
        // including helper processes the probe CLI spawned.
        crate::process_guard::kill_process_group(self.pid);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn parse_acp_session_models(response: &Value) -> Vec<IntegrationModel> {
    let mut models = Vec::new();
    parse_model_json(response, &mut models);
    if let Some(models_state) = response.get("models").filter(|value| value.is_object()) {
        parse_model_json(models_state, &mut models);
    }
    models
}

fn probe_acp_live(request: &SessionProbeRequest) -> Option<SessionProbeResult> {
    let mut process = LiveProcess::spawn(request, &[("GROK_OAUTH2_REFERRAL", "goble")])?;
    let initialize = process.request_rpc(
        "initialize",
        json!({
            "protocolVersion": 2,
            "clientInfo": { "name": "goble", "title": "Goble", "version": env!("CARGO_PKG_VERSION") },
            "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
        }),
    );
    let cwd = request
        .cwd
        .clone()
        .or_else(|| std::env::current_dir().ok())
        .map(|path| path.to_string_lossy().to_string())
        .unwrap_or_else(|| ".".to_string());
    let mut session = process.request_rpc(
        "session/new",
        json!({ "cwd": cwd, "mcpServers": [] }),
    );
    if session.is_none() {
        let auth_methods: Vec<String> = initialize
            .as_ref()
            .and_then(|init| init.get("authMethods"))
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
        if let Some(method) = auth_methods.first() {
            let _ = process.request_rpc("authenticate", json!({ "methodId": method }));
            session = process.request_rpc(
                "session/new",
                json!({ "cwd": cwd, "mcpServers": [] }),
            );
        }
    }
    let session = session?;
    let models = parse_acp_session_models(&session);
    if models.is_empty() {
        None
    } else {
        Some(SessionProbeResult {
            models,
            ..Default::default()
        })
    }
}

fn probe_codex_live(request: &SessionProbeRequest) -> Option<SessionProbeResult> {
    let mut process = LiveProcess::spawn(request, &[("CODEX_INTERNAL_ORIGINATOR_OVERRIDE", "Goble")])?;
    let _ = process.request_rpc(
        "initialize",
        json!({
            "clientInfo": { "name": "goble", "title": "Goble", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true },
        }),
    )?;
    process.notify_rpc("initialized", None)?;
    let mut result = SessionProbeResult::default();
    if let Some(list) = process.request_rpc("model/list", json!({})) {
        let data = list
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for model in data {
            let Some(id) = model
                .get("model")
                .or_else(|| model.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            let name = model
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(id)
                .to_string();
            let mut efforts: Vec<String> = Vec::new();
            if let Some(list) = model
                .get("supportedReasoningEfforts")
                .and_then(Value::as_array)
            {
                for entry in list {
                    let Some(effort) = entry
                        .get("reasoningEffort")
                        .or_else(|| entry.get("id"))
                        .or_else(|| entry.as_str().map(|_| entry))
                        .and_then(Value::as_str)
                    else {
                        continue;
                    };
                    if !effort.trim().is_empty() && !efforts.iter().any(|known| known == effort) {
                        efforts.push(effort.to_string());
                    }
                }
            }
            if let Some(default_effort) = model.get("defaultReasoningEffort").and_then(Value::as_str)
            {
                if let Some(index) = efforts.iter().position(|effort| effort == default_effort) {
                    efforts.remove(index);
                    efforts.insert(0, default_effort.to_string());
                }
            }
            if !result.models.iter().any(|existing| existing.id == id) {
                result.models.push(IntegrationModel {
                    id: id.to_string(),
                    name,
                    efforts,
                });
            }
        }
    }
    if let Some(account) = process.request_rpc("account/read", json!({})) {
        if let Some(account_value) = account.get("account") {
            if account_value.is_null() {
                if account
                    .get("requiresOpenaiAuth")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    result.authenticated = Some(false);
                } else {
                    result.authenticated = Some(true);
                    result.auth_label = Some("authenticated · local Codex".to_string());
                }
            } else {
                result.authenticated = Some(true);
                let account_type = account_value.get("type").and_then(Value::as_str).unwrap_or("");
                if account_type == "apiKey" {
                    result.auth_label = Some("authenticated · OpenAI API key".to_string());
                } else if account_type == "amazonBedrock" {
                    result.auth_label = Some("authenticated · Amazon Bedrock".to_string());
                } else if account_type == "chatgpt" {
                    let plan = account_value
                        .get("planType")
                        .and_then(Value::as_str)
                        .map(codex_plan_label)
                        .unwrap_or("ChatGPT");
                    let email = account_value
                        .get("email")
                        .and_then(Value::as_str)
                        .map(|email| format!(" ({email})"))
                        .unwrap_or_default();
                    result.auth_label = Some(format!("authenticated · {plan}{email}"));
                } else {
                    result.auth_label = Some("authenticated · Codex account".to_string());
                }
            }
        }
    }
    if result.models.is_empty() && result.authenticated.is_none() {
        None
    } else {
        Some(result)
    }
}

fn codex_plan_label(plan: &str) -> &'static str {
    match plan {
        "free" => "ChatGPT Free",
        "go" => "ChatGPT Go",
        "plus" => "ChatGPT Plus",
        "pro" => "ChatGPT Pro",
        "prolite" => "ChatGPT Pro 100",
        "promax" => "ChatGPT Pro 500",
        "team" | "business" | "self_serve_business_usage_based" => "ChatGPT Business",
        "ent26" | "enterprise" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" => {
            "ChatGPT Enterprise"
        }
        "edu" | "edu_plus" | "edu_pro" => "ChatGPT Edu",
        "unknown" => "ChatGPT",
        _ => "ChatGPT",
    }
}

fn pi_thinking_levels(model: &Value) -> Vec<String> {
    if model.get("reasoning").and_then(Value::as_bool) != Some(true) {
        return Vec::new();
    }
    let map = model.get("thinkingLevelMap").and_then(Value::as_object);
    let mut levels = Vec::new();
    for level in ["off", "minimal", "low", "medium", "high", "xhigh", "max"] {
        if let Some(map) = map {
            if map.get(level).is_some_and(Value::is_null) {
                continue;
            }
            if (level == "xhigh" || level == "max") && !map.contains_key(level) {
                continue;
            }
        } else if level == "xhigh" || level == "max" {
            continue;
        }
        levels.push(level.to_string());
    }
    levels
}

fn probe_pi_live(request: &SessionProbeRequest) -> Option<SessionProbeResult> {
    let mut process = LiveProcess::spawn(request, &[])?;
    let _state = process.request_record(json!({ "type": "get_state" }));
    let data = process.request_record(json!({ "type": "get_available_models" }))?;
    let models_json = data.get("models").and_then(Value::as_array)?.clone();
    let mut models = Vec::new();
    for model in models_json {
        let Some(provider) = model.get("provider").and_then(Value::as_str) else {
            continue;
        };
        let Some(id) = model.get("id").and_then(Value::as_str) else {
            continue;
        };
        if provider.trim().is_empty() || id.trim().is_empty() {
            continue;
        }
        let slug = format!("{provider}/{id}");
        if models.iter().any(|existing: &IntegrationModel| existing.id == slug) {
            continue;
        }
        let name = model
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(&slug)
            .to_string();
        models.push(IntegrationModel {
            id: slug,
            name,
            efforts: pi_thinking_levels(&model),
        });
    }
    let authenticated = Some(!models.is_empty());
    Some(SessionProbeResult {
        models,
        authenticated,
        auth_label: None,
        detail: None,
    })
}

fn live_session_probe(request: &SessionProbeRequest) -> Option<SessionProbeResult> {
    match request.protocol {
        SessionProbeProtocol::Acp => probe_acp_live(request),
        SessionProbeProtocol::CodexAppServer => probe_codex_live(request),
        SessionProbeProtocol::PiRpc => probe_pi_live(request),
    }
}

// ---------------------------------------------------------------------------
// Provider adapters translated from t3code's provider-* packages
// ---------------------------------------------------------------------------

fn first_output_line(output: &ProbeOutput) -> Option<String> {
    output
        .stdout
        .lines()
        .chain(output.stderr.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

fn probe_version_with(probe: &dyn Probe, binary: &Path) -> Option<String> {
    let output = probe.run_output(binary, &["--version"])?;
    if !output.success {
        return None;
    }
    first_output_line(&output)
}

fn resolve_names(probe: &dyn Probe, names: &[&'static str]) -> (Option<PathBuf>, String) {
    for name in names {
        if let Some(path) = probe.resolve(name) {
            return (Some(path), (*name).to_string());
        }
    }
    (None, names.first().copied().unwrap_or("").to_string())
}

fn home_paths(probe: &dyn Probe, relatives: &[&str]) -> Vec<PathBuf> {
    let Some(home) = probe.home() else {
        return Vec::new();
    };
    relatives.iter().map(|rel| home.join(rel)).collect()
}

fn first_existing_config(probe: &dyn Probe, candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|path| probe.exists(path))
        .cloned()
        .or_else(|| candidates.first().cloned())
}

fn env_nonempty(name: &str) -> bool {
    std::env::var(name).ok().is_some_and(|value| !value.trim().is_empty())
}

fn model(id: &str, name: &str, efforts: &[&str]) -> IntegrationModel {
    IntegrationModel {
        id: id.to_string(),
        name: name.to_string(),
        efforts: efforts.iter().map(|effort| effort.to_string()).collect(),
    }
}

fn claude_static_models() -> Vec<IntegrationModel> {
    let full = ["low", "medium", "high", "xhigh", "max", "ultracode", "ultrathink"];
    let no_xhigh = ["low", "medium", "high", "xhigh", "max", "ultrathink"];
    let four_six = ["low", "medium", "high", "max", "ultrathink"];
    let four_five = ["low", "medium", "high", "max"];
    vec![
        model("claude-opus-5-5", "Claude Opus 5.5", &full),
        model("claude-sonnet-5-5", "Claude Sonnet 5.5", &full),
        model("claude-fable-5-2", "Claude Fable 5.2", &full),
        model("claude-fable-5-1", "Claude Fable 5.1", &full),
        model("claude-fable-5", "Claude Fable 5", &full),
        model("claude-opus-5", "Claude Opus 5", &full),
        model("claude-opus-4-8", "Claude Opus 4.8", &full),
        model("claude-opus-4-7", "Claude Opus 4.7", &no_xhigh),
        model("claude-opus-4-6", "Claude Opus 4.6", &four_six),
        model("claude-opus-4-5", "Claude Opus 4.5", &four_five),
        model("claude-sonnet-5", "Claude Sonnet 5", &no_xhigh),
        model("claude-sonnet-4-6", "Claude Sonnet 4.6", &four_six),
        model("claude-haiku-5-5", "Claude Haiku 5.5", &full),
        model("claude-haiku-4-5", "Claude Haiku 4.5", &[]),
    ]
}

fn codex_static_models() -> Vec<IntegrationModel> {
    let levels = ["low", "medium", "high"];
    vec![
        model("gpt-6.1-sol", "GPT-6.1 Sol", &levels),
        model("gpt-6-astra", "GPT-6 Astra", &levels),
        model("gpt-6-luna", "GPT-6 Luna", &levels),
        model("gpt-6-sol", "GPT-6 Sol", &levels),
        model("gpt-5.6-sol", "GPT-5.6 Sol", &levels),
        model("gpt-5.6-terra", "GPT-5.6 Terra", &levels),
        model("gpt-5.6-luna", "GPT-5.6 Luna", &levels),
        model("gpt-5.5", "GPT-5.5", &levels),
        model("gpt-5.4-mini", "GPT-5.4 Mini", &levels),
        model("gpt-5.3-codex-spark", "GPT-5.3 Codex Spark", &levels),
    ]
}

/// Claude Code / Anthropic adapter. Models and reasoning choices come from the
/// bundled t3code model manifest; auth is read from the CLI's env/config.
pub struct ClaudeAdapter;

impl IntegrationAdapter for ClaudeAdapter {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, command) = resolve_names(probe, &["claude"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(
            probe,
            &[".claude", ".config/claude", ".claude.json"],
        );
        let config_path = first_existing_config(probe, &config_candidates);
        let credential_candidates = home_paths(
            probe,
            &[
                ".claude/.credentials.json",
                ".claude/auth.json",
                ".claude.json",
            ],
        );
        let env_key = env_nonempty("ANTHROPIC_API_KEY")
            || env_nonempty("ANTHROPIC_AUTH_TOKEN")
            || env_nonempty("CLAUDE_CODE_OAUTH_TOKEN");
        let local_login = config_path.as_ref().is_some_and(|path| probe.exists(path))
            || credential_candidates.iter().any(|path| probe.exists(path));
        let auth = if env_key {
            "authenticated · API key".to_string()
        } else if local_login {
            "authenticated · local sign-in".to_string()
        } else {
            "sign-in not checked".to_string()
        };
        let models = if path.is_some() {
            claude_static_models()
        } else {
            Vec::new()
        };
        let health = if path.is_none() {
            IntegrationHealth::NotFound
        } else {
            IntegrationHealth::Connected
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`claude` was not found on PATH. Install Claude Code and run `claude auth login`."
                    .to_string()
            }
            IntegrationHealth::Connected => format!(
                "`claude` is installed and reports {} model(s). Sign-in is verified when a session starts.",
                models.len()
            ),
            _ => format!("`{command}` is installed."),
        };
        IntegrationSnapshot {
            id: "claude".to_string(),
            name: "Claude Code".to_string(),
            icon: "harness-claude".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

/// Codex adapter. Live models and reasoning levels come from `codex app-server`
/// `model/list`, the same request t3code's Codex provider uses; the manifest
/// fallback keeps the list usable when the app-server handshake is slow.
pub struct CodexAdapter;

impl IntegrationAdapter for CodexAdapter {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, _command) = resolve_names(probe, &["codex"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(probe, &[".codex", ".config/codex"]);
        let config_path = first_existing_config(probe, &config_candidates);
        let mut live = path.as_ref().and_then(|binary| {
            probe.session_probe(&SessionProbeRequest {
                protocol: SessionProbeProtocol::CodexAppServer,
                command: binary.clone(),
                args: vec![
                    "app-server".to_string(),
                    "-c".to_string(),
                    "thread_unload_delay_secs=0".to_string(),
                ],
                env: BTreeMap::new(),
                cwd: None,
            })
        });
        if live.as_ref().is_none_or(|result| result.models.is_empty()) {
            if let Some(binary) = path.as_ref() {
                if let Some(output) = probe.run(binary, &["models"]) {
                    let parsed = parse_model_lines(&output);
                    if !parsed.is_empty() {
                        let slot = live.get_or_insert_with(SessionProbeResult::default);
                        slot.models = parsed;
                    }
                }
            }
        }
        let live_models = live.as_ref().map(|result| result.models.clone()).unwrap_or_default();
        let models = if path.is_none() {
            Vec::new()
        } else if !live_models.is_empty() {
            live_models
        } else {
            codex_static_models()
        };
        let env_key = env_nonempty("OPENAI_API_KEY") || env_nonempty("CODEX_API_KEY");
        let local_auth = home_paths(probe, &[".codex/auth.json", ".codex/credentials.json"])
            .iter()
            .any(|path| probe.exists(path));
        let live_authenticated = live.as_ref().and_then(|result| result.authenticated);
        let live_label = live.as_ref().and_then(|result| result.auth_label.clone());
        let (auth, health) = if path.is_none() {
            ("not installed".to_string(), IntegrationHealth::NotFound)
        } else if let Some(label) = live_label {
            (label, IntegrationHealth::Connected)
        } else if env_key {
            ("authenticated · OpenAI API key".to_string(), IntegrationHealth::Connected)
        } else if local_auth {
            ("authenticated · local sign-in".to_string(), IntegrationHealth::Connected)
        } else if live_authenticated == Some(false) {
            ("not authenticated".to_string(), IntegrationHealth::NotAuthenticated)
        } else {
            ("sign-in not checked".to_string(), IntegrationHealth::Connected)
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`codex` was not found on PATH. Install Codex CLI and run `codex login`."
                    .to_string()
            }
            IntegrationHealth::NotAuthenticated => {
                "`codex` is installed but not signed in. Run `codex login` to connect.".to_string()
            }
            _ => format!(
                "`codex` is connected and reports {} model(s).",
                models.len()
            ),
        };
        IntegrationSnapshot {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            icon: "harness-codex".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

/// Cursor adapter. t3code's Cursor provider uses the Node `@cursor/sdk`; in
/// this Rust build the official `cursor-agent` CLI streams the same
/// stream-json output shape. Models are read from `cursor-agent models` when
/// the CLI exposes them, with Cursor's real `auto` default as fallback.
pub struct CursorAdapter;

impl IntegrationAdapter for CursorAdapter {
    fn id(&self) -> &'static str {
        "cursor"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, command) = resolve_names(probe, &["cursor-agent", "cursor"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(probe, &[".cursor", ".config/cursor"]);
        let config_path = first_existing_config(probe, &config_candidates);
        let mut models = path
            .as_ref()
            .and_then(|binary| probe.run_output(binary, &["models"]))
            .filter(|output| output.success)
            .map(|output| parse_model_lines(&output.stdout))
            .unwrap_or_default();
        if models.is_empty() && path.is_some() {
            if let Some(binary) = path.as_ref() {
                if let Some(live) = probe.session_probe(&SessionProbeRequest {
                    protocol: SessionProbeProtocol::Acp,
                    command: binary.clone(),
                    args: vec!["acp".to_string()],
                    env: BTreeMap::new(),
                    cwd: None,
                }) {
                    if !live.models.is_empty() {
                        models = live.models;
                    }
                }
            }
        }
        if models.is_empty() && path.is_some() {
            models.push(model("auto", "Auto", &["low", "medium", "high", "max"]));
        }
        let env_key = env_nonempty("CURSOR_API_KEY");
        let local_auth = config_candidates.iter().any(|path| probe.exists(path));
        let auth = if env_key {
            "authenticated · Cursor API key".to_string()
        } else if local_auth {
            "authenticated · local sign-in".to_string()
        } else if path.is_some() {
            "sign-in not checked".to_string()
        } else {
            "not installed".to_string()
        };
        let health = if path.is_none() {
            IntegrationHealth::NotFound
        } else if models.is_empty() {
            IntegrationHealth::Installed
        } else {
            IntegrationHealth::Connected
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`cursor-agent` was not found on PATH. Install Cursor CLI and run `cursor-agent login`."
                    .to_string()
            }
            _ => format!(
                "`{command}` is installed and reports {} model(s).",
                models.len()
            ),
        };
        IntegrationSnapshot {
            id: "cursor".to_string(),
            name: "Cursor".to_string(),
            icon: "harness-cursor".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

struct GrokCliModels {
    authenticated: Option<bool>,
    models: Vec<IntegrationModel>,
}

fn parse_grok_models_output(output: &str) -> GrokCliModels {
    let lowered = output.to_ascii_lowercase();
    let authenticated = if lowered.contains("you are logged in") || lowered.contains("logged in as")
    {
        Some(true)
    } else if lowered.contains("not authenticated")
        || lowered.contains("not logged in")
        || lowered.contains("logged out")
    {
        Some(false)
    } else {
        None
    };
    let mut models: Vec<IntegrationModel> = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let Some(slug) = parts.next() else { continue };
        if slug.is_empty() || slug.starts_with('(') {
            continue;
        }
        if models.iter().any(|existing| existing.id == slug) {
            continue;
        }
        let name = slug
            .split(['-', '_'])
            .map(|part| {
                if part.eq_ignore_ascii_case("grok") {
                    "Grok".to_string()
                } else {
                    let mut chars = part.chars();
                    match chars.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                        None => String::new(),
                    }
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        models.push(IntegrationModel {
            id: slug.to_string(),
            name,
            efforts: Vec::new(),
        });
    }
    GrokCliModels {
        authenticated,
        models,
    }
}

/// Grok adapter: `grok models` reports login state and model slugs; ACP
/// `session/new` enriches each model with its reasoning efforts.
pub struct GrokAdapter;

impl IntegrationAdapter for GrokAdapter {
    fn id(&self) -> &'static str {
        "grok"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, _command) = resolve_names(probe, &["grok"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(probe, &[".grok", ".config/grok"]);
        let config_path = first_existing_config(probe, &config_candidates);
        let cli = path
            .as_ref()
            .and_then(|binary| probe.run_output(binary, &["models"]))
            .filter(|output| output.success)
            .map(|output| {
                parse_grok_models_output(&format!("{}\n{}", output.stdout, output.stderr))
            })
            .unwrap_or(GrokCliModels {
                authenticated: None,
                models: Vec::new(),
            });
        let live = path.as_ref().and_then(|binary| {
            probe.session_probe(&SessionProbeRequest {
                protocol: SessionProbeProtocol::Acp,
                command: binary.clone(),
                args: vec!["agent".to_string(), "stdio".to_string()],
                env: BTreeMap::new(),
                cwd: None,
            })
        });
        let mut models = if let Some(live) = live.as_ref().filter(|live| !live.models.is_empty()) {
            live.models.clone()
        } else {
            cli.models.clone()
        };
        if models.is_empty() && path.is_some() {
            models.push(model("grok-build", "Grok Build", &[]));
        }
        let api_key = env_nonempty("XAI_API_KEY");
        let local_auth = config_candidates.iter().any(|path| probe.exists(path));
        let (auth, health) = if path.is_none() {
            ("not installed".to_string(), IntegrationHealth::NotFound)
        } else if api_key {
            ("authenticated · xAI API key".to_string(), IntegrationHealth::Connected)
        } else if cli.authenticated == Some(false) {
            ("not authenticated".to_string(), IntegrationHealth::NotAuthenticated)
        } else if cli.authenticated == Some(true) {
            ("authenticated · Grok account".to_string(), IntegrationHealth::Connected)
        } else if local_auth {
            ("authenticated · local sign-in".to_string(), IntegrationHealth::Connected)
        } else {
            ("sign-in not checked".to_string(), IntegrationHealth::Connected)
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`grok` was not found on PATH. Install Grok CLI and run `grok login`."
                    .to_string()
            }
            IntegrationHealth::NotAuthenticated => {
                "`grok` is installed but not signed in. Run `grok login` to connect.".to_string()
            }
            _ => format!(
                "`grok` is connected and reports {} model(s).",
                models.len()
            ),
        };
        IntegrationSnapshot {
            id: "grok".to_string(),
            name: "Grok".to_string(),
            icon: "harness-grok".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

fn kiro_efforts_for_model(model_id: &str) -> Vec<String> {
    let levels: &[&str] = match model_id {
        "claude-fable-5.1" | "claude-opus-5.5" | "claude-opus-5" | "claude-opus-4.8"
        | "claude-opus-4.7" | "claude-sonnet-5.5" | "claude-sonnet-5" => {
            &["low", "medium", "high", "xhigh", "max"]
        }
        "claude-opus-4.6" | "claude-sonnet-4.6" => &["low", "medium", "high", "max"],
        "gpt-5.6-sol" | "gpt-5.6-terra" | "gpt-5.6-luna" => {
            &["none", "low", "medium", "high", "xhigh", "max"]
        }
        "kimi-k3" => &["low", "high", "max"],
        _ => &[],
    };
    levels.iter().map(|level| level.to_string()).collect()
}

fn parse_kiro_models(output: &str) -> Option<Vec<IntegrationModel>> {
    let value: Value = serde_json::from_str(output.trim()).ok()?;
    let items = value.get("models").and_then(Value::as_array)?;
    if items.is_empty() {
        return None;
    }
    let default_id = value
        .get("default_model")
        .and_then(Value::as_str)
        .unwrap_or("auto");
    let default_entry = items.iter().find(|entry| {
        entry
            .get("model_id")
            .and_then(Value::as_str)
            .is_some_and(|id| id == default_id)
    });
    let default_name = default_entry
        .and_then(|entry| entry.get("model_name"))
        .and_then(Value::as_str)
        .unwrap_or("Kiro default")
        .to_string();
    let mut models = vec![IntegrationModel {
        id: "default".to_string(),
        name: default_name,
        efforts: Vec::new(),
    }];
    for entry in items {
        let Some(id) = entry.get("model_id").and_then(Value::as_str) else {
            continue;
        };
        if id == default_id {
            continue;
        }
        let name = entry
            .get("model_name")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(id);
        if models.iter().any(|existing| existing.id == id) {
            continue;
        }
        models.push(IntegrationModel {
            id: id.to_string(),
            name: name.to_string(),
            efforts: kiro_efforts_for_model(id),
        });
    }
    Some(models)
}

/// Kiro adapter: `kiro-cli whoami` for sign-in, `chat --list-models` for the
/// account models, and the ACP effort table from t3code's Kiro provider.
pub struct KiroAdapter;

impl IntegrationAdapter for KiroAdapter {
    fn id(&self) -> &'static str {
        "kiro"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, command) = resolve_names(probe, &["kiro-cli", "kiro"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(probe, &[".kiro", ".config/kiro"]);
        let config_path = first_existing_config(probe, &config_candidates);
        let whoami = path
            .as_ref()
            .and_then(|binary| probe.run_output(binary, &["whoami", "--format", "json"]));
        let api_key = env_nonempty("KIRO_API_KEY");
        let mut authenticated = if api_key { Some(true) } else { None };
        let mut auth_label = if api_key {
            "authenticated · Kiro API key".to_string()
        } else {
            "sign-in not checked".to_string()
        };
        if let Some(output) = whoami.as_ref() {
            if !output.success
                && (output.stdout.contains("\"account\":null")
                    || output.stdout.contains("\"account\": null"))
            {
                authenticated = Some(false);
            } else if output.success {
                let first = output.stdout.trim_start().lines().next().unwrap_or("").trim();
                if let Ok(value) = serde_json::from_str::<Value>(first) {
                    let account = value.get("account").unwrap_or(&value);
                    if account.is_null() {
                        authenticated = Some(false);
                    } else {
                        authenticated = Some(true);
                        let account_type = account
                            .get("accountType")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let email = account
                            .get("email")
                            .and_then(Value::as_str)
                            .filter(|email| !email.is_empty());
                        if account_type == "ApiKey" {
                            auth_label = "authenticated · Kiro API key".to_string();
                        } else if let Some(email) = email {
                            auth_label = format!("authenticated · Kiro account ({email})");
                        } else {
                            auth_label = "authenticated · Kiro account".to_string();
                        }
                    }
                }
            }
        }
        let models = if path.is_none() {
            Vec::new()
        } else if authenticated == Some(false) {
            Vec::new()
        } else {
            path.as_ref()
                .and_then(|binary| {
                    probe.run_output(
                        binary,
                        &["chat", "--list-models", "--format", "json"],
                    )
                })
                .filter(|output| output.success)
                .and_then(|output| parse_kiro_models(&output.stdout))
                .unwrap_or_else(|| {
                    vec![IntegrationModel {
                        id: "default".to_string(),
                        name: "Kiro default".to_string(),
                        efforts: Vec::new(),
                    }]
                })
        };
        let health = if path.is_none() {
            IntegrationHealth::NotFound
        } else if authenticated == Some(false) {
            IntegrationHealth::NotAuthenticated
        } else if !models.is_empty() {
            IntegrationHealth::Connected
        } else {
            IntegrationHealth::Installed
        };
        if authenticated == Some(false) {
            auth_label = "not authenticated".to_string();
        }
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`kiro-cli` was not found on PATH. Install Kiro CLI and run `kiro-cli login`."
                    .to_string()
            }
            IntegrationHealth::NotAuthenticated => {
                "`kiro-cli` is installed but not signed in. Run `kiro-cli login` to connect."
                    .to_string()
            }
            _ => format!(
                "`{command}` is connected and reports {} model(s).",
                models.len()
            ),
        };
        IntegrationSnapshot {
            id: "kiro".to_string(),
            name: "Kiro".to_string(),
            icon: "harness-kiro".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth: auth_label,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

/// fx adapter: `fx status --json` for sign-in/default model, `fx models --json`
/// for the rest; every fx model carries the fixed effort choices.
pub struct FxAdapter;

impl IntegrationAdapter for FxAdapter {
    fn id(&self) -> &'static str {
        "fx"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, command) = resolve_names(probe, &["fx"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(probe, &[".fx", ".config/fx"]);
        let config_path = first_existing_config(probe, &config_candidates);
        let status = path
            .as_ref()
            .and_then(|binary| probe.run(binary, &["status", "--json"]))
            .and_then(|stdout| serde_json::from_str::<Value>(stdout.trim()).ok());
        let auth_method = status
            .as_ref()
            .and_then(|value| value.get("auth"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|auth| !auth.is_empty());
        let default_model = status
            .as_ref()
            .and_then(|value| value.get("model"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|model| !model.is_empty());
        let listed = path
            .as_ref()
            .and_then(|binary| probe.run(binary, &["models", "--json"]))
            .and_then(|stdout| serde_json::from_str::<Value>(stdout.trim()).ok())
            .and_then(|value| value.get("ids").and_then(Value::as_array).cloned())
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| id.as_str().map(str::trim))
                    .filter(|id| !id.is_empty() && *id != "default")
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let effort_levels = ["auto", "low", "medium", "high", "xhigh", "max"];
        let mut models = Vec::new();
        if path.is_some() {
            let default_name = default_model
                .map(|model_id| format!("Default ({model_id})"))
                .unwrap_or_else(|| "Default".to_string());
            models.push(model("default", &default_name, &effort_levels));
            for id in listed {
                if models.iter().any(|existing| existing.id == id) {
                    continue;
                }
                models.push(model(&id, &id, &effort_levels));
            }
        }
        let (auth, health) = if path.is_none() {
            ("not installed".to_string(), IntegrationHealth::NotFound)
        } else {
            match auth_method {
                Some("missing") => ("not authenticated".to_string(), IntegrationHealth::NotAuthenticated),
                Some(method) => (format!("authenticated · {method}"), IntegrationHealth::Connected),
                None => ("sign-in not checked".to_string(), IntegrationHealth::Connected),
            }
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`fx` was not found on PATH. Install fx and run `fx login`.".to_string()
            }
            IntegrationHealth::NotAuthenticated => {
                "`fx` is installed but not signed in. Run `fx login` to connect.".to_string()
            }
            _ => format!(
                "`{command}` is connected and reports {} model(s).",
                models.len()
            ),
        };
        IntegrationSnapshot {
            id: "fx".to_string(),
            name: "fx".to_string(),
            icon: "harness-fx".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

/// OpenCode adapter: the live ACP session (`opencode acp`) advertises its
/// connected providers' models and variants, matching t3code's provider
/// catalog without reimplementing OpenCode's server API.
pub struct OpenCodeAdapter;

impl IntegrationAdapter for OpenCodeAdapter {
    fn id(&self) -> &'static str {
        "opencode"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, command) = resolve_names(probe, &["opencode"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(
            probe,
            &[".config/opencode", ".local/share/opencode", ".opencode"],
        );
        let config_path = first_existing_config(probe, &config_candidates);
        let mut models = path
            .as_ref()
            .and_then(|binary| probe.session_probe(&SessionProbeRequest {
                protocol: SessionProbeProtocol::Acp,
                command: binary.clone(),
                args: vec!["acp".to_string()],
                env: BTreeMap::new(),
                cwd: None,
            }))
            .map(|result| result.models)
            .unwrap_or_default();
        if models.is_empty() {
            if let Some(binary) = path.as_ref() {
                if let Some(output) = probe.run(binary, &["models"]) {
                    models = parse_model_lines(&output);
                }
            }
        }
        let local_auth = config_candidates.iter().any(|path| probe.exists(path));
        let auth = if path.is_none() {
            "not installed".to_string()
        } else if env_nonempty("OPENCODE_API_KEY") || env_nonempty("OPENCODE_SERVER_PASSWORD") {
            "authenticated · OpenCode credentials".to_string()
        } else if local_auth {
            "authenticated · local sign-in".to_string()
        } else {
            "sign-in not checked".to_string()
        };
        let health = if path.is_none() {
            IntegrationHealth::NotFound
        } else if models.is_empty() {
            IntegrationHealth::Installed
        } else {
            IntegrationHealth::Connected
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`opencode` was not found on PATH. Install OpenCode and run `opencode auth login`."
                    .to_string()
            }
            IntegrationHealth::Installed => {
                "`opencode` is installed; open an ACP session to list its models.".to_string()
            }
            _ => format!(
                "`{command}` is connected and reports {} model(s).",
                models.len()
            ),
        };
        IntegrationSnapshot {
            id: "opencode".to_string(),
            name: "OpenCode".to_string(),
            icon: "harness-opencode".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

/// Pi adapter: live `pi --mode rpc` discovery of the available
/// provider/model pairs and their supported thinking levels.
pub struct PiAdapter;

impl IntegrationAdapter for PiAdapter {
    fn id(&self) -> &'static str {
        "pi"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, command) = resolve_names(probe, &["pi"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(probe, &[".pi", ".config/pi", ".pi/agent"]);
        let config_path = first_existing_config(probe, &config_candidates);
        let live = path.as_ref().and_then(|binary| {
            probe.session_probe(&SessionProbeRequest {
                protocol: SessionProbeProtocol::PiRpc,
                command: binary.clone(),
                args: vec!["--mode".to_string(), "rpc".to_string()],
                env: BTreeMap::new(),
                cwd: None,
            })
        });
        let mut models = live
            .as_ref()
            .map(|result| result.models.clone())
            .unwrap_or_default();
        if models.is_empty() && path.is_some() {
            models.push(IntegrationModel {
                id: "default".to_string(),
                name: "Pi default".to_string(),
                efforts: Vec::new(),
            });
        }
        let live_auth = live.as_ref().and_then(|result| result.authenticated);
        let local_auth = config_candidates.iter().any(|path| probe.exists(path));
        let (auth, health) = if path.is_none() {
            ("not installed".to_string(), IntegrationHealth::NotFound)
        } else if live_auth == Some(false) {
            ("not authenticated".to_string(), IntegrationHealth::NotAuthenticated)
        } else if live_auth == Some(true) {
            ("authenticated · Pi account".to_string(), IntegrationHealth::Connected)
        } else if local_auth {
            ("authenticated · local sign-in".to_string(), IntegrationHealth::Connected)
        } else {
            ("sign-in not checked".to_string(), IntegrationHealth::Connected)
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "`pi` was not found on PATH. Install Pi and configure a model in `~/.pi/agent`."
                    .to_string()
            }
            IntegrationHealth::NotAuthenticated => {
                "`pi` is installed but has no usable models. Run `pi` in a terminal and use /login, or configure an API key."
                    .to_string()
            }
            _ => format!(
                "`{command}` is connected and reports {} model(s).",
                models.len()
            ),
        };
        IntegrationSnapshot {
            id: "pi".to_string(),
            name: "Pi".to_string(),
            icon: "harness-pi".to_string(),
            installed: path.is_some(),
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth,
            models,
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail,
        }
    }
}

/// ACP Registry adapter: any ACP agent configured as the harness command.
/// t3code downloads the official registry and installs agents; this Rust
/// build runs a locally configured agent over the shared ACP adapter.
pub struct AcpRegistryAdapter;

impl IntegrationAdapter for AcpRegistryAdapter {
    fn id(&self) -> &'static str {
        "acp-registry"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let configured = std::env::var("GOBLE_ACP_REGISTRY_COMMAND")
            .or_else(|_| std::env::var("ACP_REGISTRY_COMMAND"))
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let (path, _command) = if let Some(configured) = configured {
            let path = probe.resolve(&configured).or_else(|| {
                let candidate = PathBuf::from(&configured);
                probe.exists(&candidate).then_some(candidate)
            });
            (path, configured)
        } else {
            resolve_names(probe, &["acp-registry"])
        };
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let args: Vec<String> = std::env::var("GOBLE_ACP_REGISTRY_ARGS")
            .or_else(|_| std::env::var("ACP_REGISTRY_ARGS"))
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let live = path.as_ref().and_then(|binary| {
            probe.session_probe(&SessionProbeRequest {
                protocol: SessionProbeProtocol::Acp,
                command: binary.clone(),
                args: args.clone(),
                env: BTreeMap::new(),
                cwd: None,
            })
        });
        let models = live.map(|result| result.models).unwrap_or_default();
        let health = if path.is_none() {
            IntegrationHealth::NotFound
        } else if models.is_empty() {
            IntegrationHealth::Installed
        } else {
            IntegrationHealth::Connected
        };
        let detail = match health {
            IntegrationHealth::NotFound => {
                "Set `[harness.acp-registry] command` to an ACP agent executable (or GOBLE_ACP_REGISTRY_COMMAND), then sign in with that agent."
                    .to_string()
            }
            IntegrationHealth::Installed => {
                "The configured ACP agent is installed; open a session to list its models."
                    .to_string()
            }
            _ => format!(
                "The configured ACP agent is connected and reports {} model(s).",
                models.len()
            ),
        };
        let installed = path.is_some();
        IntegrationSnapshot {
            id: "acp-registry".to_string(),
            name: "ACP Registry".to_string(),
            icon: "plug".to_string(),
            installed,
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health,
            auth: if installed {
                "CLI manages its own sign-in".to_string()
            } else {
                "not installed".to_string()
            },
            models,
            config_path: None,
            detail,
        }
    }
}

/// Muse Code adapter. Muse's MSP transport is provided by the Node
/// `@muse-code/sdk` package; the Rust daemon cannot spawn it yet, so discovery
/// reports the CLI honestly and the turn resolver surfaces that limitation
/// instead of falling back to an API model.
pub struct MuseAdapter;

impl IntegrationAdapter for MuseAdapter {
    fn id(&self) -> &'static str {
        "muse"
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let (path, command) = resolve_names(probe, &["muse"]);
        let version = path.as_ref().and_then(|binary| probe_version_with(probe, binary));
        let config_candidates = home_paths(probe, &[".muse", ".config/muse"]);
        let config_path = first_existing_config(probe, &config_candidates);
        let installed = path.is_some();
        IntegrationSnapshot {
            id: "muse".to_string(),
            name: "Muse Code".to_string(),
            icon: "plug".to_string(),
            installed,
            version,
            path: path.map(|path| path.to_string_lossy().to_string()),
            health: if installed {
                IntegrationHealth::Installed
            } else {
                IntegrationHealth::NotFound
            },
            auth: if installed {
                "requires @muse-code/sdk sign-in".to_string()
            } else {
                "not installed".to_string()
            },
            models: Vec::new(),
            config_path: config_path.map(|path| path.to_string_lossy().to_string()),
            detail: if installed {
                format!(
                    "`{command}` is installed, but Muse's MSP host requires the @muse-code/sdk runtime, which is unavailable in this build."
                )
            } else {
                "`muse` was not found on PATH. Install Muse Code and sign in with `muse login`."
                    .to_string()
            },
        }
    }
}

/// The default adapter set. Custom providers are already carried by the
/// configured model catalog; this registry is the CLI/integration seam.
pub struct IntegrationRegistry {
    adapters: Vec<Box<dyn IntegrationAdapter>>,
}

impl IntegrationRegistry {
    pub fn with_defaults() -> Self {
        let mut registry = Self {
            adapters: Vec::new(),
        };
        registry.register(Box::new(AntigravityAdapter));
        registry.register(Box::new(ClaudeAdapter));
        registry.register(Box::new(CodexAdapter));
        registry.register(Box::new(CursorAdapter));
        registry.register(Box::new(GrokAdapter));
        registry.register(Box::new(KiroAdapter));
        registry.register(Box::new(OpenCodeAdapter));
        registry.register(Box::new(PiAdapter));
        registry.register(Box::new(FxAdapter));
        registry.register(Box::new(AcpRegistryAdapter));
        registry.register(Box::new(MuseAdapter));
        const REAL_ADAPTER_IDS: &[&str] = &[
            "goble",
            "antigravity",
            "claude",
            "codex",
            "cursor",
            "grok",
            "kiro",
            "opencode",
            "pi",
            "fx",
            "muse",
            "acp-registry",
        ];
        for spec in crate::harness::HARNESSES {
            if REAL_ADAPTER_IDS.contains(&spec.id) || spec.commands.is_empty() {
                continue;
            }
            registry.register(Box::new(CliAdapter::from_spec(spec)));
        }
        registry
    }

    pub fn register(&mut self, adapter: Box<dyn IntegrationAdapter>) {
        self.adapters.push(adapter);
    }

    pub fn snapshot_all(&self) -> Vec<IntegrationSnapshot> {
        let probe = SystemProbe;
        self.adapters
            .iter()
            .map(|adapter| adapter.snapshot(&probe))
            .collect()
    }
}

/// The app's one integration-detection cache.
///
/// Detection runs every installed CLI's `--version` and `models`, so a machine
/// with a handful of agents pays seconds for it. The settings open path must not
/// pay that: the first read starts one background pass and returns the last
/// complete snapshot (empty until the pass lands); every later frame reads the
/// cache. [`refresh_snapshot_all_cached`] starts a new pass for the explicit
/// Refresh action, keeping the old rows visible while it runs.
#[derive(Default)]
struct IntegrationCache {
    snapshot: Option<Arc<Vec<IntegrationSnapshot>>>,
    detecting: bool,
    generation: u64,
    cancel: Option<Arc<AtomicBool>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

static INTEGRATION_CACHE: OnceLock<Mutex<IntegrationCache>> = OnceLock::new();

fn integration_cache() -> &'static Mutex<IntegrationCache> {
    INTEGRATION_CACHE.get_or_init(|| Mutex::new(IntegrationCache::default()))
}

fn lock_cache() -> std::sync::MutexGuard<'static, IntegrationCache> {
    integration_cache()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// Drops when the detection thread exits, by return or panic, clearing the
/// `detecting` flag and cancellation slot for its generation so a panic or
/// timeout cannot leave future refreshes stuck.
struct DetectionThreadGuard {
    generation: u64,
}

impl Drop for DetectionThreadGuard {
    fn drop(&mut self) {
        let mut cache = lock_cache();
        if cache.generation == self.generation {
            cache.detecting = false;
            cache.cancel = None;
        }
    }
}

/// Start one background detection pass, if none is running. Joining a previous
/// worker happens outside the cache lock so the worker can clear its own state.
fn start_detection() {
    let (generation, cancel, old_worker) = {
        let mut cache = lock_cache();
        if cache.detecting {
            return;
        }
        let mut old_worker = None;
        let old_cancel = cache.cancel.take();
        if let Some(handle) = cache.worker.take() {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                if let Some(flag) = old_cancel.as_ref() {
                    flag.store(true, Ordering::SeqCst);
                }
                old_worker = Some(handle);
            }
        }
        cache.generation = cache.generation.wrapping_add(1);
        if cache.generation == 0 {
            cache.generation = 1;
        }
        let generation = cache.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        cache.detecting = true;
        cache.cancel = Some(Arc::clone(&cancel));
        (generation, cancel, old_worker)
    };
    if let Some(handle) = old_worker {
        let _ = handle.join();
    }
    let cancel_thread = Arc::clone(&cancel);
    let spawned = std::thread::Builder::new()
        .name("goble-integrations".to_string())
        .spawn(move || {
            let _guard = DetectionThreadGuard { generation };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                with_probe_cancel(Arc::clone(&cancel_thread), || {
                    IntegrationRegistry::with_defaults().snapshot_all()
                })
            }));
            if let Ok(snapshots) = result {
                if !cancel_thread.load(Ordering::SeqCst) {
                    let mut cache = lock_cache();
                    if cache.generation == generation {
                        cache.snapshot = Some(Arc::new(snapshots));
                    }
                }
            }
        });
    match spawned {
        Ok(handle) => {
            let mut cache = lock_cache();
            if cache.generation == generation {
                cache.worker = Some(handle);
            } else {
                drop(cache);
                let _ = handle.join();
            }
        }
        Err(_) => {
            let mut cache = lock_cache();
            if cache.generation == generation {
                cache.detecting = false;
                cache.cancel = None;
            }
        }
    }
}

/// The last complete integration snapshot, starting detection on the first
/// call. This never blocks on `--version`/`models`: the first frame gets `None`
/// and the completed pass lands in the cache for the app's per-frame sync.
pub fn snapshot_all_cached() -> Option<Arc<Vec<IntegrationSnapshot>>> {
    let should_start = {
        let cache = lock_cache();
        !cache.detecting && cache.snapshot.is_none()
    };
    if should_start {
        start_detection();
    }
    lock_cache().snapshot.clone()
}

/// Install a complete integration snapshot as the cache value. Used by the
/// headless previews and deterministic UI tests so they can render installed,
/// missing and signed-out provider rows without probing the host machine.
pub fn install_snapshot_cache(snapshots: Vec<IntegrationSnapshot>) {
    let old_worker = {
        let mut cache = lock_cache();
        if let Some(flag) = cache.cancel.take() {
            flag.store(true, Ordering::SeqCst);
        }
        cache.generation = cache.generation.wrapping_add(1);
        if cache.generation == 0 {
            cache.generation = 1;
        }
        cache.snapshot = Some(Arc::new(snapshots));
        cache.detecting = false;
        cache.cancel = None;
        cache.worker.take()
    };
    if let Some(handle) = old_worker {
        let _ = handle.join();
    }
}

/// Whether a detection pass is running, so the frame clock can keep drawing
/// until its rows are ready.
pub fn snapshot_all_pending() -> bool {
    lock_cache().detecting
}

/// Begin a fresh detection pass for the explicit Refresh action. The previous
/// snapshot stays readable until the new one lands, so the page never blanks
/// while it waits.
pub fn refresh_snapshot_all_cached() {
    start_detection();
}

/// Cancel and join an in-flight detection pass. Called at app shutdown so the
/// probe thread and any CLI child it spawned do not outlive the process.
pub fn shutdown_detection() {
    let worker = {
        let mut cache = lock_cache();
        if let Some(flag) = cache.cancel.take() {
            flag.store(true, Ordering::SeqCst);
        }
        cache.worker.take()
    };
    if let Some(handle) = worker {
        let _ = handle.join();
    }
    let mut cache = lock_cache();
    cache.detecting = false;
    cache.cancel = None;
}

/// A generic CLI integration with no runtime model catalog. It still reports
/// installed/version/path so Settings can show every integration honestly.
pub struct CliAdapter {
    id: &'static str,
    name: &'static str,
    command: &'static str,
}

impl CliAdapter {
    pub fn new(id: &'static str, name: &'static str, command: &'static str) -> Self {
        Self { id, name, command }
    }

    pub fn from_spec(spec: &'static crate::harness::HarnessSpec) -> Self {
        Self {
            id: spec.id,
            name: spec.name,
            command: spec.commands.first().copied().unwrap_or(spec.id),
        }
    }
}

impl IntegrationAdapter for CliAdapter {
    fn id(&self) -> &'static str {
        self.id
    }

    fn snapshot(&self, probe: &dyn Probe) -> IntegrationSnapshot {
        let path = probe.resolve(self.command);
        let version = path
            .as_ref()
            .and_then(|binary| probe.run(binary, &["--version"]))
            .map(|output| output.lines().next().unwrap_or("").trim().to_string())
            .filter(|line| !line.is_empty());
        // 463: read the CLI's runtime model list when it exposes one; otherwise
        // report no models instead of inventing any.
        let models = path
            .as_ref()
            .and_then(|binary| probe.run(binary, &["models"]))
            .map(|output| parse_model_lines(&output))
            .unwrap_or_default();
        IntegrationSnapshot {
            id: self.id.to_string(),
            name: self.name.to_string(),
            icon: format!("harness-{}", self.id),
            installed: path.is_some(),
            version,
            path: path.clone().map(|path| path.to_string_lossy().to_string()),
            health: if path.is_none() {
                IntegrationHealth::NotFound
            } else if models.is_empty() {
                IntegrationHealth::Installed
            } else {
                IntegrationHealth::Connected
            },
            auth: if path.is_some() {
                "CLI manages its own sign-in".to_string()
            } else {
                "not installed".to_string()
            },
            models,
            config_path: None,
            detail: if path.is_some() {
                format!("`{}` is on PATH.", self.command)
            } else {
                format!("`{}` was not found on PATH.", self.command)
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[derive(Default)]
    struct FixtureProbe {
        commands: HashMap<String, PathBuf>,
        outputs: RefCell<HashMap<(String, String), String>>,
        raw_outputs: RefCell<HashMap<(String, String), ProbeOutput>>,
        existing: Vec<PathBuf>,
        home: Option<PathBuf>,
        session: Option<SessionProbeResult>,
    }

    impl Probe for FixtureProbe {
        fn resolve(&self, command: &str) -> Option<PathBuf> {
            self.commands.get(command).cloned()
        }

        fn run(&self, program: &Path, args: &[&str]) -> Option<String> {
            let key = (program.to_string_lossy().to_string(), args.join(" "));
            self.outputs.borrow().get(&key).cloned()
        }

        fn run_output(&self, program: &Path, args: &[&str]) -> Option<ProbeOutput> {
            let key = (program.to_string_lossy().to_string(), args.join(" "));
            if let Some(output) = self.raw_outputs.borrow().get(&key) {
                return Some(output.clone());
            }
            self.run(program, args).map(|stdout| ProbeOutput {
                success: true,
                code: Some(0),
                stdout,
                stderr: String::new(),
            })
        }

        fn exists(&self, path: &Path) -> bool {
            self.existing.iter().any(|candidate| candidate == path)
        }

        fn home(&self) -> Option<PathBuf> {
            self.home.clone()
        }

        fn session_probe(&self, _request: &SessionProbeRequest) -> Option<SessionProbeResult> {
            self.session.clone()
        }
    }

    fn installed_probe(models: &str) -> FixtureProbe {
        let binary = PathBuf::from("/opt/antigravity/bin/agy");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("agy".to_string(), binary.clone());
        probe.outputs.borrow_mut().insert(
            (
                binary.to_string_lossy().to_string(),
                "--version".to_string(),
            ),
            "agy_acp_server_20250115_1\n".to_string(),
        );
        probe.outputs.borrow_mut().insert(
            (binary.to_string_lossy().to_string(), "models".to_string()),
            models.to_string(),
        );
        probe
    }

    #[test]
    fn no_agy_is_an_honest_not_found_snapshot() {
        let probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        let snapshot = AntigravityAdapter.snapshot(&probe);
        assert_eq!(snapshot.health, IntegrationHealth::NotFound);
        assert!(!snapshot.installed);
        assert!(snapshot.models.is_empty());
        assert!(snapshot.detail.contains("not found on PATH"));
    }

    #[test]
    fn installed_without_sign_in_still_reports_its_models() {
        let probe = installed_probe(
            "Available models:\n  gemini-2.5-pro\tGemini 2.5 Pro\n  claude-sonnet-4\n",
        );
        let snapshot = AntigravityAdapter.snapshot(&probe);
        assert!(snapshot.installed);
        assert_eq!(snapshot.models.len(), 2);
        assert_eq!(snapshot.models[1].name, "claude-sonnet-4");
        assert_eq!(snapshot.health, IntegrationHealth::Connected);
    }

    #[test]
    fn model_names_with_reasoning_parentheticals_group_into_variants() {
        let models = parse_model_lines(
            "Available models:\n  gemini-4-hydrogen\tGemini 4 Hydrogen (Medium)\n  gemini-4-hydrogen\tGemini 4 Hydrogen (High)\n  claude-sonnet-4-5\tClaude Sonnet 4.5\n",
        );
        assert_eq!(models.len(), 2, "variants fold into one model: {models:?}");
        assert_eq!(models[0].id, "gemini-4-hydrogen");
        assert_eq!(models[0].name, "Gemini 4 Hydrogen");
        assert_eq!(models[0].efforts, vec!["medium", "high"]);
        assert_eq!(models[1].id, "claude-sonnet-4-5");
        assert_eq!(models[1].name, "Claude Sonnet 4.5");
        assert!(models[1].efforts.is_empty());
    }

    #[test]
    fn legacy_reasoning_suffixed_ids_map_to_a_base_model_and_variant() {
        let models = parse_model_lines(
            "gemini-3.8-flash-high\tGemini 3.8 Flash (High)\n\
             gemini-3.8-flash-low\tGemini 3.8 Flash (Low)\n\
             gemini-3.8-flash-medium\tGemini 3.8 Flash (Medium)\n",
        );
        assert_eq!(models.len(), 1, "{models:?}");
        assert_eq!(models[0].id, "gemini-3.8-flash");
        assert_eq!(models[0].name, "Gemini 3.8 Flash");
        assert_eq!(models[0].efforts, vec!["high", "low", "medium"]);
        assert!(
            models.iter().all(|model| !model.name.contains('(')),
            "the stale parenthetical never survives discovery"
        );
    }

    #[test]
    fn json_model_catalog_with_efforts_parses() {
        let models = parse_model_lines(
            r#"{"configOptions":[{"configId":"model","category":"model","type":"select","options":[{"value":"gemini-4-hydrogen","name":"Gemini 4 Hydrogen (Medium)"},{"value":"claude-sonnet-4-5","name":"Claude Sonnet 4.5"}]},{"configId":"thought_level","category":"thought_level","type":"select","options":[{"value":"medium","name":"Medium"},{"value":"high","name":"High"}]}]}"#,
        );
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-4-hydrogen");
        assert_eq!(models[0].name, "Gemini 4 Hydrogen");
        assert_eq!(models[0].efforts, vec!["medium", "high"]);
        assert_eq!(models[1].name, "Claude Sonnet 4.5");
    }

    #[test]
    fn a_config_directory_marks_sign_in_not_checked() {
        let mut probe = installed_probe("  gemini-2.5-pro\n");
        probe
            .existing
            .push(PathBuf::from("/home/test/.config/antigravity"));
        let snapshot = AntigravityAdapter.snapshot(&probe);
        assert_eq!(snapshot.auth, "sign-in not checked");
        assert_eq!(snapshot.health, IntegrationHealth::Connected);
        assert_eq!(
            snapshot.version.as_deref(),
            Some("agy_acp_server_20250115_1")
        );
    }

    fn output(probe: &FixtureProbe, binary: &str, args: &str, text: &str) {
        probe
            .outputs
            .borrow_mut()
            .insert((binary.to_string(), args.to_string()), text.to_string());
    }

    #[test]
    fn claude_adapter_reports_its_manifest_models_variants_and_missing_cli() {
        let missing = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        let snapshot = ClaudeAdapter.snapshot(&missing);
        assert_eq!(snapshot.health, IntegrationHealth::NotFound);
        assert!(snapshot.models.is_empty());

        let binary = PathBuf::from("/usr/local/bin/claude");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("claude".to_string(), binary.clone());
        output(&probe, binary.to_str().unwrap(), "--version", "2.1.321 (Claude Code)\n");
        let snapshot = ClaudeAdapter.snapshot(&probe);
        assert!(snapshot.installed);
        assert_eq!(snapshot.version.as_deref(), Some("2.1.321 (Claude Code)"));
        let opus = snapshot
            .models
            .iter()
            .find(|model| model.id == "claude-opus-5-5")
            .expect("Claude Opus 5.5 model");
        assert_eq!(opus.name, "Claude Opus 5.5");
        assert!(opus.efforts.contains(&"high".to_string()));
        assert!(opus.efforts.contains(&"xhigh".to_string()));
        assert!(opus.efforts.contains(&"max".to_string()));
        let haiku = snapshot
            .models
            .iter()
            .find(|model| model.id == "claude-haiku-4-5")
            .expect("Claude Haiku 4.5 model");
        assert!(haiku.efforts.is_empty());
    }

    #[test]
    fn codex_adapter_uses_live_app_server_models_auth_and_variants() {
        let binary = PathBuf::from("/usr/local/bin/codex");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("codex".to_string(), binary.clone());
        output(&probe, binary.to_str().unwrap(), "--version", "codex-cli 0.160.0\n");
        probe.session = Some(SessionProbeResult {
            models: vec![IntegrationModel {
                id: "gpt-6-astra".to_string(),
                name: "GPT-6 Astra".to_string(),
                efforts: vec!["low".to_string(), "medium".to_string(), "high".to_string()],
            }],
            authenticated: Some(true),
            auth_label: Some("authenticated · ChatGPT Plus".to_string()),
            detail: None,
        });
        let snapshot = CodexAdapter.snapshot(&probe);
        assert!(snapshot.installed);
        assert_eq!(snapshot.health, IntegrationHealth::Connected);
        assert_eq!(snapshot.auth, "authenticated · ChatGPT Plus");
        assert_eq!(snapshot.models.len(), 1);
        assert_eq!(snapshot.models[0].id, "gpt-6-astra");
        assert_eq!(snapshot.models[0].efforts, vec!["low", "medium", "high"]);

        probe.session = Some(SessionProbeResult {
            models: Vec::new(),
            authenticated: Some(false),
            auth_label: None,
            detail: None,
        });
        let signed_out = CodexAdapter.snapshot(&probe);
        assert_eq!(signed_out.health, IntegrationHealth::NotAuthenticated);
        assert_eq!(signed_out.auth, "not authenticated");
    }

    #[test]
    fn cursor_grok_kiro_fx_adapters_parse_their_cli_discovery_outputs() {
        // Cursor CLI models list.
        let cursor = PathBuf::from("/usr/local/bin/cursor-agent");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("cursor-agent".to_string(), cursor.clone());
        output(&probe, cursor.to_str().unwrap(), "--version", "2026.05.09\n");
        output(
            &probe,
            cursor.to_str().unwrap(),
            "models",
            "auto\tAuto\ncomposer-2\tComposer 2\n",
        );
        let snapshot = CursorAdapter.snapshot(&probe);
        assert!(snapshot.installed);
        assert_eq!(snapshot.models.len(), 2);
        assert_eq!(snapshot.models[1].id, "composer-2");

        // Grok: `models` reports login and slugs; live ACP enriches variants.
        let grok = PathBuf::from("/usr/local/bin/grok");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("grok".to_string(), grok.clone());
        output(&probe, grok.to_str().unwrap(), "--version", "grok 1.0.13\n");
        output(
            &probe,
            grok.to_str().unwrap(),
            "models",
            "You are logged in.\n- grok-4.5 (default)\n- grok-code-fast\n",
        );
        probe.session = Some(SessionProbeResult {
            models: vec![IntegrationModel {
                id: "grok-4.5".to_string(),
                name: "Grok 4.5".to_string(),
                efforts: vec!["low".to_string(), "high".to_string()],
            }],
            ..Default::default()
        });
        let snapshot = GrokAdapter.snapshot(&probe);
        assert_eq!(snapshot.health, IntegrationHealth::Connected);
        assert_eq!(snapshot.auth, "authenticated · Grok account");
        assert_eq!(snapshot.models.len(), 1);
        assert_eq!(snapshot.models[0].efforts, vec!["low", "high"]);

        // Kiro: whoami auth + --list-models JSON + effort table.
        let kiro = PathBuf::from("/usr/local/bin/kiro-cli");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("kiro-cli".to_string(), kiro.clone());
        output(&probe, kiro.to_str().unwrap(), "--version", "kiro 2.32.0\n");
        output(
            &probe,
            kiro.to_str().unwrap(),
            "whoami --format json",
            "{\"accountType\":\"ApiKey\",\"email\":\"dev@example.com\"}\n",
        );
        output(
            &probe,
            kiro.to_str().unwrap(),
            "chat --list-models --format json",
            "{\"models\":[{\"model_id\":\"auto\",\"model_name\":\"Auto\"},{\"model_id\":\"claude-sonnet-4.6\",\"model_name\":\"Claude Sonnet 4.6\"}],\"default_model\":\"auto\"}",
        );
        let snapshot = KiroAdapter.snapshot(&probe);
        assert_eq!(snapshot.health, IntegrationHealth::Connected);
        assert_eq!(snapshot.auth, "authenticated · Kiro API key");
        assert_eq!(snapshot.models[0].id, "default");
        assert_eq!(snapshot.models[0].name, "Auto");
        assert_eq!(
            snapshot.models[1].efforts,
            vec!["low", "medium", "high", "max"]
        );

        // fx: status JSON auth/default model + models JSON.
        let fx = PathBuf::from("/usr/local/bin/fx");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("fx".to_string(), fx.clone());
        output(&probe, fx.to_str().unwrap(), "--version", "fx 0.0.14\n");
        output(
            &probe,
            fx.to_str().unwrap(),
            "status --json",
            "{\"auth\":\"github\",\"model\":\"claude-sonnet-4.6\"}\n",
        );
        output(
            &probe,
            fx.to_str().unwrap(),
            "models --json",
            "{\"ids\":[\"claude-sonnet-4.6\",\"gpt-5.6\"]}\n",
        );
        let snapshot = FxAdapter.snapshot(&probe);
        assert_eq!(snapshot.health, IntegrationHealth::Connected);
        assert_eq!(snapshot.auth, "authenticated · github");
        assert_eq!(snapshot.models[0].id, "default");
        assert_eq!(snapshot.models[0].name, "Default (claude-sonnet-4.6)");
        assert!(snapshot.models[0].efforts.contains(&"xhigh".to_string()));
        assert_eq!(snapshot.models.len(), 3);
    }

    #[test]
    fn opencode_pi_and_muse_adapters_report_live_models_or_blocked_state() {
        let opencode = PathBuf::from("/usr/local/bin/opencode");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("opencode".to_string(), opencode.clone());
        output(&probe, opencode.to_str().unwrap(), "--version", "2.0.18\n");
        probe.session = Some(SessionProbeResult {
            models: vec![IntegrationModel {
                id: "openai/gpt-5".to_string(),
                name: "GPT-5".to_string(),
                efforts: vec!["low".to_string(), "medium".to_string(), "high".to_string()],
            }],
            ..Default::default()
        });
        let snapshot = OpenCodeAdapter.snapshot(&probe);
        assert_eq!(snapshot.health, IntegrationHealth::Connected);
        assert_eq!(snapshot.models[0].id, "openai/gpt-5");
        assert_eq!(snapshot.models[0].efforts, vec!["low", "medium", "high"]);

        let pi = PathBuf::from("/usr/local/bin/pi");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("pi".to_string(), pi.clone());
        output(&probe, pi.to_str().unwrap(), "--version", "0.84.1\n");
        probe.session = Some(SessionProbeResult {
            models: vec![IntegrationModel {
                id: "anthropic/claude-opus-5-5".to_string(),
                name: "Claude Opus 5.5".to_string(),
                efforts: vec!["low".to_string(), "medium".to_string(), "high".to_string()],
            }],
            authenticated: Some(true),
            auth_label: None,
            detail: None,
        });
        let snapshot = PiAdapter.snapshot(&probe);
        assert_eq!(snapshot.auth, "authenticated · Pi account");
        assert_eq!(snapshot.models[0].id, "anthropic/claude-opus-5-5");

        let muse = PathBuf::from("/usr/local/bin/muse");
        let mut probe = FixtureProbe {
            home: Some(PathBuf::from("/home/test")),
            ..Default::default()
        };
        probe.commands.insert("muse".to_string(), muse.clone());
        output(&probe, muse.to_str().unwrap(), "--version", "muse 1.4.6\n");
        let snapshot = MuseAdapter.snapshot(&probe);
        assert!(snapshot.installed);
        assert!(snapshot.models.is_empty());
        assert!(snapshot.detail.contains("@muse-code/sdk"));
    }

    #[test]
    fn the_registry_contains_every_t3_cli_adapter() {
        let registry = IntegrationRegistry::with_defaults();
        let ids: Vec<&str> = registry
            .adapters
            .iter()
            .map(|adapter| adapter.id())
            .collect();
        assert!(ids.contains(&"antigravity"));
        for expected in [
            "claude",
            "codex",
            "gemini",
            "copilot",
            "kiro",
            "opencode",
            "omp",
            "pi",
            "hermes",
            "minimax",
            "minimax-code",
        ] {
            assert!(ids.contains(&expected), "missing {expected}: {ids:?}");
        }
        assert!(ids.len() >= 20, "the registry carries the full T3 CLI set");
    }

    fn wait_for_pid(path: &Path) -> u32 {
        for _ in 0..300 {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Ok(pid) = text.trim().parse::<u32>() {
                    return pid;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("probe child did not write its pid");
    }

    fn wait_gone(pid: u32) -> bool {
        for _ in 0..300 {
            if !Path::new(&format!("/proc/{pid}")).exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[cfg(unix)]
    #[test]
    fn a_timed_out_probe_kills_its_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("probe.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let started = Instant::now();
        let result = run_probe_command(
            Path::new("sh"),
            &["-c", &script],
            Duration::from_millis(250),
        );
        assert!(result.is_none(), "the hung probe times out");
        assert!(started.elapsed() < Duration::from_secs(3));
        let child = wait_for_pid(&pid_file);
        assert!(wait_gone(child), "probe descendant {child} survived");
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_a_probe_kills_its_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("probe.pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        let handle = std::thread::spawn(move || {
            with_probe_cancel(thread_cancel, || {
                run_probe_command(
                    Path::new("sh"),
                    &["-c", &script],
                    Duration::from_secs(30),
                )
            })
        });
        let child = wait_for_pid(&pid_file);
        cancel.store(true, Ordering::SeqCst);
        assert!(
            handle.join().expect("probe thread").is_none(),
            "the cancelled probe answers nothing"
        );
        assert!(wait_gone(child), "cancelled probe descendant {child} survived");
    }
}

/// 499: the persisted/re-detected state machine every integration follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegrationAuthState {
    NotInstalled,
    Installed,
    NeedsAuth,
    Authenticating,
    Connected,
    Error,
}

impl IntegrationAuthState {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotInstalled => "not installed",
            Self::Installed => "installed",
            Self::NeedsAuth => "needs auth",
            Self::Authenticating => "authenticating",
            Self::Connected => "connected",
            Self::Error => "error",
        }
    }
}

/// A tiny deterministic state machine used by Settings' auth action and the
/// selector's NeedsAuth gate. It never reports Connected unless the adapter
/// actually reports models after a successful check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthStateMachine {
    pub state: IntegrationAuthState,
    pub error: Option<String>,
}

impl AuthStateMachine {
    pub fn from_snapshot(snapshot: &IntegrationSnapshot) -> Self {
        let state = match snapshot.health {
            IntegrationHealth::NotFound => IntegrationAuthState::NotInstalled,
            IntegrationHealth::Disabled => IntegrationAuthState::NotInstalled,
            IntegrationHealth::NotAuthenticated => IntegrationAuthState::NeedsAuth,
            IntegrationHealth::Installed => IntegrationAuthState::Installed,
            IntegrationHealth::Connected => IntegrationAuthState::Connected,
        };
        Self { state, error: None }
    }

    pub fn begin_auth(&mut self) -> bool {
        if self.state == IntegrationAuthState::NotInstalled {
            return false;
        }
        self.state = IntegrationAuthState::Authenticating;
        self.error = None;
        true
    }

    pub fn succeed(&mut self, has_models: bool) {
        self.state = if has_models {
            IntegrationAuthState::Connected
        } else {
            IntegrationAuthState::Installed
        };
        self.error = None;
    }

    pub fn fail(&mut self, error: impl Into<String>) {
        self.state = IntegrationAuthState::Error;
        self.error = Some(error.into());
    }

    pub fn cancel(&mut self, fallback: IntegrationAuthState) {
        if self.state == IntegrationAuthState::Authenticating {
            self.state = fallback;
        }
    }
}

#[cfg(test)]
mod auth_state_tests {
    use super::*;

    fn snapshot(health: IntegrationHealth) -> IntegrationSnapshot {
        IntegrationSnapshot {
            id: "x".to_string(),
            name: "X".to_string(),
            icon: "plug".to_string(),
            installed: health != IntegrationHealth::NotFound,
            version: None,
            path: None,
            health,
            auth: String::new(),
            models: Vec::new(),
            config_path: None,
            detail: String::new(),
        }
    }

    #[test]
    fn auth_moves_only_through_the_documented_states() {
        let mut machine = AuthStateMachine::from_snapshot(&snapshot(IntegrationHealth::Installed));
        assert_eq!(machine.state, IntegrationAuthState::Installed);
        assert!(machine.begin_auth());
        assert_eq!(machine.state, IntegrationAuthState::Authenticating);
        machine.succeed(true);
        assert_eq!(machine.state, IntegrationAuthState::Connected);

        let mut missing = AuthStateMachine::from_snapshot(&snapshot(IntegrationHealth::NotFound));
        assert!(!missing.begin_auth(), "a missing CLI cannot authenticate");
        assert_eq!(missing.state, IntegrationAuthState::NotInstalled);
    }

    #[test]
    fn auth_failure_and_cancel_are_explicit() {
        let mut machine = AuthStateMachine::from_snapshot(&snapshot(IntegrationHealth::Installed));
        machine.begin_auth();
        machine.fail("browser closed");
        assert_eq!(machine.state, IntegrationAuthState::Error);
        assert_eq!(machine.error.as_deref(), Some("browser closed"));
        machine.cancel(IntegrationAuthState::Installed);
        assert_eq!(machine.state, IntegrationAuthState::Error);
    }

    #[test]
    fn success_without_models_never_claims_connected() {
        let mut machine = AuthStateMachine::from_snapshot(&snapshot(IntegrationHealth::Installed));
        machine.begin_auth();
        machine.succeed(false);
        assert_eq!(machine.state, IntegrationAuthState::Installed);
    }
}
