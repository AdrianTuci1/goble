//! T3 Code's integration seam, in Rust: one adapter per agent integration,
//! exposing detection, auth/connect state, models and effort levels to the
//! composer selector and Settings.
//!
//! The registry is deliberately data-driven: `AntigravityAdapter` reads the
//! real `agy` CLI (`--version`, `models`, config/auth), while the generic CLI
//! adapters only report PATH/version state. Nothing here invents model rows.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

use crate::harness::{path_dirs, resolve_command_in};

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

/// Filesystem/process access, injectable so adapter tests use fixtures.
pub trait Probe {
    fn resolve(&self, command: &str) -> Option<PathBuf>;
    fn run(&self, program: &Path, args: &[&str]) -> Option<String>;
    fn exists(&self, path: &Path) -> bool;
    fn home(&self) -> Option<PathBuf>;
}

/// The real machine probe: PATH, `Command` and the filesystem.
pub struct SystemProbe;

impl Probe for SystemProbe {
    fn resolve(&self, command: &str) -> Option<PathBuf> {
        resolve_command_in(command, &path_dirs())
    }

    fn run(&self, program: &Path, args: &[&str]) -> Option<String> {
        let output = Command::new(program).args(args).output().ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn home(&self) -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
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
            if let Some(items) = object.get("models").and_then(|v| v.as_array()) {
                for item in items {
                    parse_model_json(item, models);
                }
                return;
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
            if let Some(efforts) = object
                .get("efforts")
                .or_else(|| object.get("thinking"))
                .or_else(|| object.get("variants"))
                .and_then(|v| v.as_array())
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
        for spec in crate::harness::HARNESSES {
            if spec.id == "goble" || spec.id == "antigravity" || spec.commands.is_empty() {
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
}

static INTEGRATION_CACHE: OnceLock<Mutex<IntegrationCache>> = OnceLock::new();

fn integration_cache() -> &'static Mutex<IntegrationCache> {
    INTEGRATION_CACHE.get_or_init(|| Mutex::new(IntegrationCache::default()))
}

/// Start one background detection pass. The caller has already marked the cache
/// `detecting`, so a frame that races the thread never starts a second pass.
fn spawn_detection() {
    std::thread::spawn(|| {
        let snapshots = IntegrationRegistry::with_defaults().snapshot_all();
        if let Ok(mut cache) = integration_cache().lock() {
            cache.snapshot = Some(Arc::new(snapshots));
            cache.detecting = false;
        }
    });
}

/// The last complete integration snapshot, starting detection on the first
/// call. This never blocks on `--version`/`models`: the first frame gets `None`
/// and the completed pass lands in the cache for the app's per-frame sync.
pub fn snapshot_all_cached() -> Option<Arc<Vec<IntegrationSnapshot>>> {
    let cache = integration_cache();
    let mut guard = cache.lock().unwrap_or_else(|poison| poison.into_inner());
    if !guard.detecting && guard.snapshot.is_none() {
        guard.detecting = true;
        spawn_detection();
    }
    guard.snapshot.clone()
}

/// Whether a detection pass is running, so the frame clock can keep drawing
/// until its rows are ready.
pub fn snapshot_all_pending() -> bool {
    integration_cache()
        .lock()
        .map(|cache| cache.detecting)
        .unwrap_or(false)
}

/// Begin a fresh detection pass for the explicit Refresh action. The previous
/// snapshot stays readable until the new one lands, so the page never blanks
/// while it waits.
pub fn refresh_snapshot_all_cached() {
    let cache = integration_cache();
    let mut guard = cache.lock().unwrap_or_else(|poison| poison.into_inner());
    if guard.detecting {
        return;
    }
    guard.detecting = true;
    spawn_detection();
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
        existing: Vec<PathBuf>,
        home: Option<PathBuf>,
    }

    impl Probe for FixtureProbe {
        fn resolve(&self, command: &str) -> Option<PathBuf> {
            self.commands.get(command).cloned()
        }

        fn run(&self, program: &Path, args: &[&str]) -> Option<String> {
            let key = (program.to_string_lossy().to_string(), args.join(" "));
            self.outputs.borrow().get(&key).cloned()
        }

        fn exists(&self, path: &Path) -> bool {
            self.existing.iter().any(|candidate| candidate == path)
        }

        fn home(&self) -> Option<PathBuf> {
            self.home.clone()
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
