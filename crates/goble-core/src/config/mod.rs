//! `~/.goble/config.toml`.
//!
//! The layout is grok's (`~/.grok/config.toml`): one `[model.<slug>]` table per
//! model, the default selection under `[models] default`, and MCP servers under
//! `[mcp_servers.<name>]`. Every section and field is optional, so a file that
//! sets a single key parses, and a file written for grok reads here.
//!
//! `[theme]` is goble's own section: grok has no equivalent, and goble keeps the
//! setting rather than dropping it.
//!
//! A file in the pre-grok shape (`version` + `[llm]` + `[theme]`) still loads.
//! [`GobleConfig::load_toml`] folds `[llm]` into `[model.*]` / `[models]` and
//! clears it, so the next [`GobleConfig::to_toml`] writes the new layout — the
//! migration a save performs, with no separate migration step to run.
//!
//! `[remote_agents.<name>]` is goble's own section: it declares the sandbox
//! providers a harness can be shipped to. `goble-remote` turns a table into an
//! adapter (E2B, Modal, Daytona, Box/Boat, Docker, SSH), and the desktop service
//! composes the adapter with the project's workspace identity to deploy a
//! worker.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub mod document;
pub mod editor;
pub mod hub;
pub mod import;
mod migrate;
pub mod schema;
pub mod setup;
#[cfg(test)]
mod tests;
pub mod watch;

pub use document::{
    host_views, sha256_hex, ApiKeySource, AppView, ConfigDocument, ConfigError, ConfigFile,
    ConfigOp, ConfigProblem, ConfigRevision, ConfigSections, ConfigValue, ConfigView, CuaView,
    EnvValueView, EnvVarView, FieldError, GroupView, HarnessView, HostView, McpView, ModelView,
    RemoteAgentView, RemoteView, SecretState, ThemeView, TypedDocument,
};
pub use editor::{seed_default_document, write_atomic_private, ConfigEditor, EditOutcome};
pub use import::{import_store_prefs_once, ImportOutcome};
pub use schema::{
    apply_op, apply_ops, default_value, field_spec, is_default, redacted_view, validate, view_for,
    ConfigFieldSpec, FieldKind, SettingsPage, APPROVAL_MODES, FIELDS,
};
pub use watch::{poll_for_changes, ConfigChange, ConfigWatcher, CONFIG_WATCH_DEBOUNCE};

pub use hub::HubConfig;
pub use migrate::{LegacyModelConfig, LlmConfig, ProviderConfig};
pub use setup::{SetupAgent, SetupHub, SetupStatus, SetupTarget, CREDENTIAL_ENV_KEYS};

/// The commented block `config.toml` opens with, documenting the file's own
/// shape. It is written by [`GobleConfig::to_toml`] — the one writer for the
/// file, seeding and saving alike — so a save cannot drop it the way a rewrite
/// of the body alone did.
pub const CONFIG_HEADER: &str = "\
# goble configuration, in grok's own layout: one [model.<slug>] table per model,
# the model new sessions start on under [models] default, and MCP servers under
# [mcp_servers.<name>]. Every section and every key is optional, so a file that
# sets one thing parses, and a file written for grok reads here.
#
# A model. The slug is its name in this file, `model` is the id sent to the API
# (the slug itself when it is left out), `base_url` picks the endpoint, and
# `api_key` is the credential, written inline. `hidden = true` keeps an entry
# out of the picker while it stays usable by naming it.
#
#   [model.deepseek]
#   model = \"deepseek-flash\"
#   name = \"Deepseek-V4-Flash\"
#   base_url = \"https://api.deepseek.com\"
#   api_key = \"sk-...\"
#   max_completion_tokens = 16384
#   context_window = 256000
#   thinking = [\"low\", \"medium\", \"high\"]   # optional reasoning levels
#
# Which model the app starts on, by the slug of a table above:
#
#   [models]
#   default = \"deepseek\"
#
# An MCP server is an HTTP endpoint (`url`) or a stdio command (`command`, with
# `args`); `enabled` is true unless it says otherwise.
#
#   [mcp_servers.penpot]
#   url = \"http://localhost:4400/mcp\"
#
# [cua] configures computer use (the goble-cua helper and its safety policy).
#   enabled = true             expose the computer_use tool to agents
#   allow_system_input = false system/XTEST pointer+keyboard input stays off unless true
#   consent = \"ask\"            \"ask\" (require saved per-app grant), \"always\" (auto-grant), \"deny\"
#
#   [cua]
#   enabled = true
#   allow_system_input = false
#   consent = \"ask\"
#
# [theme] is goble's own section and grok has no equivalent: `dark` picks the
# built-in base, `preset` names a palette (goble-night, goble-day, tokyonight,
# rosepine-moon, oscura-midnight), and `accent`, `primary`, `secondary`, `bg`
# and `surface` override one colour each on top of whichever base is in force.
#
# Remote runs a harness somewhere other than this machine. It is configured
# here, by hand: Settings -> Agent & Approval reports what these sections say,
# what is missing, and where this file is. Nothing on that page writes them.
#
# [remote] names how this machine reaches a worker:
#   mode = \"platform\"  ships a worker to one of the [remote_agents.*] tables
#   mode = \"gateway\"   points at a goble-gateway server; workers connect out
#                      to it, so no inbound port is needed here
#
#   [remote]
#   mode = \"gateway\"
#   gateway_url = \"https://gateway.example.com\"
#   worker_token = \"the token goble-gateway was started with\"
#
# or, to ship a worker to a platform below:
#
#   [remote]
#   mode = \"platform\"
#
# A remote agent declares a sandbox provider the harness can be shipped to.
# The table's name is the agent's. `provider` is one of modal, e2b, daytona,
# box, cloud_run, docker or ssh; `enabled` is true unless it says otherwise.
# Modal reads `token_id` and `token_secret`; e2b, daytona and box read
# `api_key`; cloud_run reads the GCP project from `environment`, the location
# from `region`, and authenticates with `api_key` or the machine's own gcloud
# session; docker and ssh need no credentials. `api_url`, `image`, `region`
# and `environment` are optional. `goble-cli setup remote` writes the published
# worker image (`ghcr.io/adriantuci1/goble-worker`) when a container provider is
# given no `--image`. `goble-remote` provisions the platform through its
# provider API and passes the worker the gateway URL and token.
#
#   [remote_agents.builder]
#   provider = \"modal\"
#   token_id = \"...\"
#   token_secret = \"...\"
#   image = \"ghcr.io/adriantuci1/goble-worker:latest\"
#
#   [remote_agents.reviewer]
#   provider = \"e2b\"
#   api_key = \"...\"
#   region = \"us-east-1\"
#
#   [remote_agents.local]
#   provider = \"docker\"
#
# [app] is goble's own section: the settings the Settings tab owns — the
# friendly name, scrolling, editor behaviour and approval mode. A key that is
# absent means its default, so Settings writes a key only when you change it,
# and resetting a row removes the key. Per-agent-CLI overrides live under
# [harness.<id>], where the id is a catalog entry (claude, codex, grok, …):
# `enabled`, a `command` override, `args` and `env`.
#
#   [app]
#   friendly_name = \"Ada\"
#   scroll_speed = 50
#   vim_mode = false
#
#   [harness.codex]
#   command = \"/opt/homebrew/bin/codex\"
#   args = [\"--full-auto\"]
#
# Sections this app does not model (grok's [cli], [ui], [privacy], the
# marketplace) are kept exactly as they were written — comments, ordering and
# unknown keys included: the app edits this file as a document, never by
# re-serializing what it parsed. Editing this file by hand is expected: the app
# reads it when it starts and when the file changes on disk, and writes back only
# the paths a setting changed.

";

/// The top-level sections this schema models. Everything else a file carries
/// (grok's `[cli]`, `[ui]`, `[marketplace]`, `[privacy]`, …) is kept verbatim in
/// [`GobleConfig::extra`] so a save does not drop another tool's settings.
const SECTIONS: [&str; 10] = [
    "app",
    "model",
    "models",
    "mcp_servers",
    "theme",
    "harness",
    "llm",
    "remote_agents",
    "remote",
    "cua",
];

/// `~/.goble/config.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GobleConfig {
    /// `[model.<slug>]` — the model catalog, keyed by slug.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub model: BTreeMap<String, ModelConfig>,
    /// `[models]` — which model new sessions start with.
    #[serde(skip_serializing_if = "ModelsConfig::is_unset")]
    pub models: ModelsConfig,
    /// `[mcp_servers.<name>]` — MCP servers declared in the config file.
    /// goble's live MCP registry is the store; this section is the file's copy.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub mcp_servers: BTreeMap<String, McpServerConfig>,
    /// `[app]` — the settings the desktop Settings UI owns: identity, scrolling,
    /// editor behaviour, approvals. goble's own section; grok's `[ui]` is a
    /// different section and stays untouched in [`GobleConfig::extra`].
    #[serde(skip_serializing_if = "AppConfig::is_unset")]
    pub app: AppConfig,
    /// `[harness.<id>]` — per-agent-CLI overrides: an enable flag, a command
    /// override, extra args and environment variables. goble's own section.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub harness: BTreeMap<String, HarnessConfig>,
    /// `[cua]` — computer-use policy: enablement, system input approval and
    /// per-application consent mode.
    #[serde(skip_serializing_if = "CuaConfig::is_unset")]
    pub cua: CuaConfig,
    /// `[theme]` — goble's own appearance settings.
    pub theme: ThemeConfig,
    /// The pre-grok `[llm]` section, read only. [`GobleConfig::absorb_legacy`]
    /// moves it into `[model.*]` / `[models]` and clears it, so an old file
    /// migrates on load and is rewritten in the new layout on the next save.
    #[serde(skip_serializing_if = "LlmConfig::is_empty")]
    pub llm: LlmConfig,
    /// `[remote_agents.<name>]` — the sandbox providers a harness can be
    /// shipped to, keyed by the name the user gave the agent.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub remote_agents: BTreeMap<String, RemoteAgentConfig>,
    /// `[remote]` — how this machine reaches a worker: a sandbox platform
    /// from `[remote_agents.*]`, or a gateway server workers connect to.
    #[serde(skip_serializing_if = "RemoteConfig::is_unset")]
    pub remote: RemoteConfig,
    /// Sections this schema does not model, kept as they were parsed so saving
    /// does not drop them.
    #[serde(flatten)]
    pub extra: BTreeMap<String, toml::Value>,
}

impl GobleConfig {
    /// The sub-agent runtime limits the `[app]` section configures.
    pub fn subagent_limits(&self) -> crate::subagent::SubagentLimits {
        self.app.subagent_limits()
    }

    /// The selected web-search route.
    pub fn web_search_mode(&self) -> crate::harness::WebSearchMode {
        self.app.web_search_mode()
    }

    /// The parallel tool-call cap.
    pub fn parallel_tool_calls(&self) -> u32 {
        self.app.parallel_tool_calls()
    }

    /// The shell executor bounds.
    pub fn shell_limits(&self) -> crate::harness::ShellLimits {
        self.app.shell_limits()
    }

    /// The computer-use policy section.
    pub fn cua_config(&self) -> &CuaConfig {
        &self.cua
    }
}

/// `[cua]` — computer-use policy. Defaults keep the tool disabled and system
/// input off; consent defaults to requiring a saved per-app grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CuaConfig {
    /// Expose the `computer_use` tool and allow helper calls.
    pub enabled: bool,
    /// Explicit opt-in for physical/system pointer and keyboard input
    /// (XTEST on Linux, CGEvent on macOS, SendInput on Windows).
    pub allow_system_input: bool,
    /// Per-application consent policy: `ask`, `always` or `deny`.
    pub consent: String,
    /// Optional explicit helper executable path (defaults to the packaged
    /// `goble-cua-helper` beside the app binary or `GOBLE_CUA_HELPER`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub helper_path: Option<String>,
    /// Optional consent-store JSON path (defaults to `~/.goble/cua-consent.json`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consent_store: Option<String>,
    /// Optional audit log JSONL path (defaults to `~/.goble/cua-audit.jsonl`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit_log: Option<String>,
}

impl Default for CuaConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_system_input: false,
            consent: "ask".to_string(),
            helper_path: None,
            consent_store: None,
            audit_log: None,
        }
    }
}

impl CuaConfig {
    /// Whether the section says nothing, so a save can leave it out.
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    /// The validated consent mode, defaulting to `ask`.
    pub fn consent_mode(&self) -> goble_cua::ConsentMode {
        goble_cua::ConsentMode::parse(&self.consent).unwrap_or_default()
    }
}

/// `[models]` — the default selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ModelsConfig {
    /// The `[model.<slug>]` key new sessions start with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

impl ModelsConfig {
    fn is_unset(&self) -> bool {
        self.default.is_none()
    }
}

/// `[app]` — the settings the desktop Settings UI owns.
///
/// Every field is optional on purpose: an absent key means the default, so
/// "reset to default" is an unset that removes the key, never a write of the
/// default value. The section is goble's own; grok's `[ui]` section is a
/// different tool's and is preserved verbatim in [`GobleConfig::extra`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppConfig {
    /// The name onboarding asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub friendly_name: Option<String>,
    /// What the user said they use Goble for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
    /// Whether anonymous usage data is shared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telemetry: Option<bool>,
    /// Whether the in-app turn-finished announcement is shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_app_notifications: Option<bool>,
    /// Whether agent notifications are enabled (Settings → Notifications).
    /// Absent means the product default, on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_notifications: Option<bool>,
    /// Whether agent sounds are played when action is needed or a turn ends
    /// (Settings → Notifications). Absent means the product default, off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_sounds: Option<bool>,
    /// Volume of agent sounds, 0..=100. Absent means the product default, 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_sound_volume: Option<i64>,
    /// Natural scrolling for the wheel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invert_scroll: Option<bool>,
    /// Wheel speed, 1..=100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_speed: Option<i64>,
    /// Interface text scale, 0.6..=2.0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f64>,
    /// Whether closing a file pane with unsaved edits saves it first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_save_on_close: Option<bool>,
    /// How a proposed command reaches the shell: always-approve, manual, plan
    /// or auto-review.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_mode: Option<String>,
    /// Whether `ask_user` questions are auto-approved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_approve: Option<bool>,
    /// Whether the rich input is in modal (vim) editing mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vim_mode: Option<bool>,
    /// Send a prompt immediately while a turn runs instead of queueing it.
    pub send_immediately: Option<bool>,
    /// Which key sends a message from the composer: `enter` (default) or
    /// `cmd-enter`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_message_shortcut: Option<String>,
    /// Whether the update checker runs its periodic check automatically.
    /// Absent means the product default, on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic_update_check: Option<bool>,
    /// The Settings → General interface layout: `knowledge-work` or
    /// `software-engineering`. Absent means the product default, Software
    /// Engineering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interface_layout: Option<String>,
    /// Whether ambient motion (spinners, the running-tool shimmer) is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduce_motion: Option<bool>,
    /// The interface font family: `Google Sans` (the bundled default), or one
    /// of the other bundled families (`Roboto`, `Hack`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Small holiday details through Jan 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seasonal_touches: Option<bool>,
    /// The widest the conversation column grows: `narrow`, `default`, `wide`
    /// or `fill`. Absent means the product default, `default`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation_width: Option<String>,
    /// Show the context-window/quota indicator beside the composer's send
    /// button.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_quota_indicator: Option<bool>,
    /// Optimize the interface and terminal output for screen readers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_reader_mode: Option<bool>,
    /// Maximum sub-agent recursion depth: levels below the main agent. Absent
    /// means the product default, 1. The Plugins → Subagent limits surface
    /// writes this key; the harness reads it when it builds a turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_subagent_depth: Option<i64>,
    /// How many sub-agents may run at once. Absent means the product default,
    /// 8. Written by the Plugins → Subagent limits surface and enforced by the
    /// sub-agent registry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subagent_parallelism: Option<i64>,
    /// The web-search route: `automatic`, `api` or `model`. Absent means the
    /// product default, automatic. Written by Plugins → Search and read when a
    /// turn's harness is built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_search_mode: Option<String>,
    /// How many parallel-safe tool calls one model step may run at once.
    /// Absent means 10. Written by Plugins → Agent Loop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parallel_tool_calls: Option<i64>,
    /// How long one shell command may run, in milliseconds. Absent means
    /// 60000. Written by Plugins → Shell and enforced by the command runner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell_command_timeout_ms: Option<i64>,
    /// How many bytes of each shell output stream are retained. Absent means
    /// 64000. Written by Plugins → Shell and enforced by the command runner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell_output_cap_bytes: Option<i64>,
}

impl AppConfig {
    /// Whether the section says nothing, so a save can leave it out.
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the section holds no key at all.
    pub fn is_empty(&self) -> bool {
        self.is_unset()
    }

    /// The effective recursion-depth limit: the stored key when present,
    /// clamped to the configurable range, otherwise the product default (1).
    pub fn subagent_max_depth(&self) -> u32 {
        self.max_subagent_depth
            .map(|value| value.clamp(0, i64::from(crate::subagent::MAX_SUBAGENT_DEPTH)) as u32)
            .unwrap_or(crate::subagent::DEFAULT_SUBAGENT_MAX_DEPTH)
    }

    /// The effective parallel sub-agent limit, clamped to the configurable
    /// range and never below one.
    pub fn subagent_parallelism(&self) -> u32 {
        self.subagent_parallelism
            .map(|value| {
                value.clamp(1, i64::from(crate::subagent::MAX_SUBAGENT_PARALLELISM)) as u32
            })
            .unwrap_or(crate::subagent::DEFAULT_SUBAGENT_PARALLELISM)
    }

    /// The runtime limits the harness applies to its spawn tree.
    pub fn subagent_limits(&self) -> crate::subagent::SubagentLimits {
        crate::subagent::SubagentLimits::new(self.subagent_max_depth(), self.subagent_parallelism())
    }

    /// The selected web-search route, with an absent key meaning automatic.
    pub fn web_search_mode(&self) -> crate::harness::WebSearchMode {
        self.web_search_mode
            .as_deref()
            .and_then(|value| value.parse().ok())
            .unwrap_or_default()
    }

    /// The parallel tool-call cap, clamped to its configurable range.
    pub fn parallel_tool_calls(&self) -> u32 {
        self.parallel_tool_calls
            .map(|value| {
                value.clamp(
                    i64::from(crate::harness::MIN_PARALLEL_TOOL_CALLS),
                    i64::from(crate::harness::MAX_PARALLEL_TOOL_CALLS),
                ) as u32
            })
            .unwrap_or(crate::harness::DEFAULT_PARALLEL_TOOL_CALLS)
    }

    /// The shell executor bounds the command runner applies.
    pub fn shell_limits(&self) -> crate::harness::ShellLimits {
        crate::harness::ShellLimits::clamped(
            self.shell_command_timeout_ms
                .map(|value| value.max(0) as u64)
                .unwrap_or(crate::harness::DEFAULT_SHELL_TIMEOUT_MS),
            self.shell_output_cap_bytes
                .map(|value| value.max(0) as usize)
                .unwrap_or(crate::harness::DEFAULT_SHELL_OUTPUT_CAP_BYTES),
        )
    }
}

/// One `[harness.<id>]` table: the per-agent-CLI overrides the Providers page
/// writes. The catalog still owns the name, the icon and the default command;
/// this table only overrides what a user changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HarnessConfig {
    /// Whether the harness is offered at all.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// A command (path or name) that overrides the catalog's first command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Extra arguments passed at launch.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Extra environment variables set at launch.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl Default for HarnessConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            command: None,
            args: Vec::new(),
            env: BTreeMap::new(),
        }
    }
}

/// One `[model.<slug>]` table: a model goble can talk to, with the endpoint and
/// the key that reach it. The field names and their optionality mirror grok's
/// `[model.<id>]`, so the same table is readable by both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ModelConfig {
    /// `model` — the id sent to the API. Empty means the slug is the id.
    pub model: String,
    /// `name` — the label shown in the picker.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The provider endpoint base URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// The literal API key, inline, as grok writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// The environment variable to read the key from instead of an inline
    /// `api_key`. An inline key wins when both are set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    /// Maximum tokens per response.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_completion_tokens: Option<u32>,
    /// Total context window in tokens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// Declared but not offered in the picker (grok's `hidden`), still usable by
    /// naming it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// The provider route this table belongs to (`openai`, `anthropic`, a
    /// catalog id such as `kimi`, or a user-declared provider id). One provider
    /// owns several `[model.<slug>]` tables and one endpoint/key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The wire protocol spoken by this endpoint, stored under its stable id
    /// (`openai-completions`, `openai-responses`, `anthropic-messages`,
    /// `google-generative-ai`). Absent means it follows the provider/base URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    /// The input modalities the model accepts, disclosed in the picker:
    /// `text`, `image`, ...
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_types: Option<Vec<String>>,
    /// The row's order inside its provider, so a picker keeps the user's order
    /// even though `[model.*]` is a sorted table map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<u32>,
    /// The real thinking/reasoning levels this model declares (for example
    /// `["low", "medium", "high"]`). Absent means the provider catalog decides
    /// from the model family; an empty list declares a non-reasoning model.
    #[serde(
        skip_serializing_if = "Option::is_none",
        alias = "reasoning_levels",
        alias = "thinking_levels",
        alias = "reasoning"
    )]
    pub thinking: Option<Vec<String>>,
}

impl ModelConfig {
    /// The id sent to the API: the `model` field, or the slug when it is empty.
    pub fn model_id(&self, slug: &str) -> String {
        if self.model.trim().is_empty() {
            slug.to_string()
        } else {
            self.model.clone()
        }
    }

    /// The inline key, when it is set and not blank.
    pub fn resolved_key(&self) -> Option<&str> {
        self.api_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
    }

    /// The model's declared reasoning levels, cleaned and de-duplicated. `None`
    /// when the table leaves the provider catalog to decide.
    pub fn thinking_levels(&self) -> Option<Vec<String>> {
        self.thinking.as_ref().map(|levels| {
            let mut out = Vec::new();
            for level in levels {
                let level = level.trim().to_ascii_lowercase();
                if !level.is_empty() && !out.contains(&level) {
                    out.push(level);
                }
            }
            out
        })
    }
}

/// The worker image this repository publishes for remote agents
/// (`deploy/worker/Dockerfile`, built by `.github/workflows/worker-image.yml`,
/// which derives the same `ghcr.io/<owner>/goble-worker` name from the
/// repository owner). `goble-cli setup remote` writes it when a container
/// provider is given no `--image`, so a table costs credentials and nothing
/// else. A fork publishing its own image passes `--image`.
pub const DEFAULT_WORKER_IMAGE: &str = "ghcr.io/adriantuci1/goble-worker:latest";

/// A sandbox provider a remote agent can run on. The serialized names are the
/// ones written in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteAgentProvider {
    #[default]
    Modal,
    E2b,
    Daytona,
    Box,
    /// Google Cloud Run jobs: `environment` is the GCP project, `region` the
    /// Cloud Run location.
    #[serde(rename = "cloud_run")]
    CloudRun,
    Docker,
    Ssh,
}

impl RemoteAgentProvider {
    /// Every provider this build knows, in the order the settings page offers
    /// them: the hosted sandboxes first, then the two that run on machines the
    /// user already owns.
    pub const ALL: [RemoteAgentProvider; 7] = [
        RemoteAgentProvider::Modal,
        RemoteAgentProvider::E2b,
        RemoteAgentProvider::Daytona,
        RemoteAgentProvider::Box,
        RemoteAgentProvider::CloudRun,
        RemoteAgentProvider::Docker,
        RemoteAgentProvider::Ssh,
    ];

    /// The provider's name as the settings page labels it.
    pub fn label(self) -> &'static str {
        match self {
            RemoteAgentProvider::Modal => "Modal",
            RemoteAgentProvider::E2b => "E2B",
            RemoteAgentProvider::Daytona => "Daytona",
            RemoteAgentProvider::Box => "Box",
            RemoteAgentProvider::CloudRun => "Cloud Run",
            RemoteAgentProvider::Docker => "Docker",
            RemoteAgentProvider::Ssh => "SSH",
        }
    }

    /// Whether the provider runs on Google Cloud and reads the project and
    /// location from `environment` and `region`.
    pub fn uses_google_cloud(self) -> bool {
        matches!(self, RemoteAgentProvider::CloudRun)
    }

    /// Whether the provider reads a single `api_key`.
    pub fn uses_api_key(self) -> bool {
        matches!(
            self,
            RemoteAgentProvider::E2b | RemoteAgentProvider::Daytona | RemoteAgentProvider::Box
        )
    }

    /// Whether the provider reads Modal's token id and secret pair.
    pub fn uses_modal_tokens(self) -> bool {
        matches!(self, RemoteAgentProvider::Modal)
    }

    /// The provider's name as the config file writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            RemoteAgentProvider::Modal => "modal",
            RemoteAgentProvider::E2b => "e2b",
            RemoteAgentProvider::Daytona => "daytona",
            RemoteAgentProvider::Box => "box",
            RemoteAgentProvider::CloudRun => "cloud_run",
            RemoteAgentProvider::Docker => "docker",
            RemoteAgentProvider::Ssh => "ssh",
        }
    }

    /// The image this provider runs a container from when the table does not
    /// name one: the published worker image, for every provider that pulls a
    /// container. SSH is the exception — its `image` is an install directory or
    /// a binary URL, so there is nothing to default it to.
    pub fn default_image(self) -> Option<&'static str> {
        match self {
            RemoteAgentProvider::Ssh => None,
            RemoteAgentProvider::Modal
            | RemoteAgentProvider::E2b
            | RemoteAgentProvider::Daytona
            | RemoteAgentProvider::Box
            | RemoteAgentProvider::CloudRun
            | RemoteAgentProvider::Docker => Some(DEFAULT_WORKER_IMAGE),
        }
    }

    /// The credential keys this provider needs, in the order a missing-credential
    /// line names them. Docker and SSH need none.
    fn credential_keys(self) -> &'static [&'static str] {
        match self {
            RemoteAgentProvider::Modal => &["MODAL_TOKEN_ID", "MODAL_TOKEN_SECRET"],
            RemoteAgentProvider::E2b => &["E2B_API_KEY"],
            RemoteAgentProvider::Daytona => &["DAYTONA_API_KEY"],
            RemoteAgentProvider::Box => &["BOX_API_KEY"],
            // Cloud Run reads the GCP project and location instead of a single
            // secret; the adapter authenticates through `api_key` or the
            // machine's own `gcloud` session.
            RemoteAgentProvider::CloudRun => &["GOOGLE_CLOUD_PROJECT", "GOOGLE_CLOUD_REGION"],
            RemoteAgentProvider::Docker | RemoteAgentProvider::Ssh => &[],
        }
    }
}

impl std::fmt::Display for RemoteAgentProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One `[remote_agents.<name>]` table: a sandbox provider the harness can be
/// shipped to. The table holds connection details; `goble-remote` turns it into
/// a sandbox adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAgentConfig {
    /// The sandbox provider. Required: a table without one is reported on load
    /// rather than guessed at, so there is no `#[serde(default)]` here.
    pub provider: RemoteAgentProvider,
    /// Whether the agent is offered at all.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// The provider's API key (E2B, Daytona, Box).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Modal's token id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_id: Option<String>,
    /// Modal's token secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_secret: Option<String>,
    /// A provider endpoint override. No provider requires one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_url: Option<String>,
    /// The sandbox image the harness is shipped in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The provider region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// The sandbox environment the harness runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
}

impl RemoteAgentConfig {
    /// The credential keys this table has not set, named as the environment
    /// variables a user would supply them as. Empty means the table is ready.
    pub fn missing_credentials(&self) -> Vec<&'static str> {
        let filled = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .is_some_and(|value| !value.is_empty())
        };
        self.provider
            .credential_keys()
            .iter()
            .copied()
            .filter(|key| match *key {
                "MODAL_TOKEN_ID" => !filled(&self.token_id),
                "MODAL_TOKEN_SECRET" => !filled(&self.token_secret),
                "GOOGLE_CLOUD_PROJECT" => !filled(&self.environment),
                "GOOGLE_CLOUD_REGION" => !filled(&self.region),
                _ => !filled(&self.api_key),
            })
            .collect()
    }

    /// What the Settings row says about this table: `ready`, `disabled`, or the
    /// credential keys it is missing.
    pub fn status_label(&self) -> String {
        if !self.enabled {
            return "disabled".to_string();
        }
        let missing = self.missing_credentials();
        if missing.is_empty() {
            "ready".to_string()
        } else {
            format!("missing {}", missing.join(", "))
        }
    }
}

/// How this machine reaches a worker for turns routed to Remote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RemoteMode {
    /// Ship a worker to a sandbox provider declared under
    /// `[remote_agents.<name>]`.
    #[default]
    Platform,
    /// Workers connect out to a `goble-gateway` server this app points at.
    Gateway,
}

impl RemoteMode {
    fn is_platform(&self) -> bool {
        matches!(self, RemoteMode::Platform)
    }
}

/// `[remote]` — how this machine reaches a worker.
///
/// `mode` picks between a sandbox platform and a gateway server. A gateway is
/// named by its public URL and the worker token it was started with; a platform
/// is declared by the `[remote_agents.<name>]` tables and needs nothing here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RemoteConfig {
    /// Whether remote control is enabled. Absent means the product default,
    /// enabled, so existing remote configurations keep working.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// `platform` (the default) or `gateway`.
    #[serde(skip_serializing_if = "RemoteMode::is_platform")]
    pub mode: RemoteMode,
    /// The gateway's public URL, when `mode = "gateway"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gateway_url: Option<String>,
    /// The token the gateway was started with, when `mode = "gateway"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_token: Option<String>,
}

impl RemoteConfig {
    /// Whether the section says nothing at all, so a save can leave it out.
    fn is_unset(&self) -> bool {
        self.enabled.is_none()
            && self.mode.is_platform()
            && self.gateway_url.is_none()
            && self.worker_token.is_none()
    }

    /// Whether remote control is enabled. Absent means the product default,
    /// enabled.
    pub fn enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }

    /// Whether the gateway is both chosen and named: a URL and a worker token.
    pub fn gateway_ready(&self) -> bool {
        self.enabled()
            && self.mode == RemoteMode::Gateway
            && non_empty(&self.gateway_url)
            && non_empty(&self.worker_token)
    }

    /// The gateway's URL when the mode names one.
    pub fn gateway_url(&self) -> Option<&str> {
        self.gateway_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
    }

    /// The worker token when the mode names one.
    pub fn worker_token(&self) -> Option<&str> {
        self.worker_token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
    }
}

fn non_empty(value: &Option<String>) -> bool {
    value
        .as_deref()
        .map(str::trim)
        .is_some_and(|value| !value.is_empty())
}

/// One `[mcp_servers.<name>]` table. Either an HTTP endpoint (`url`) or a stdio
/// command (`command` + `args`), as grok declares them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpServerConfig {
    /// Streamable-HTTP endpoint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// stdio server: the program to run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            url: None,
            command: None,
            args: Vec::new(),
            env: None,
            enabled: true,
        }
    }
}

/// `[theme]` — goble's own appearance settings.
///
/// Every key but `dark` is an override: absent means the base theme's own
/// colour, whether that is the built-in dark/light scheme or a preset's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    #[serde(default = "default_true")]
    pub dark: bool,
    /// System / Light / Dark. Absent derives the mode from `dark`, so an old
    /// file keeps its exact appearance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// `default` or `strong`, the Appearance page's contrast boost.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrast: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary: Option<String>,
    /// The page background override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    /// The pane surface override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    /// A predefined palette (`ThemePreset::key`). `None` is the Default base,
    /// styled by `dark`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            dark: true,
            mode: None,
            contrast: None,
            accent: None,
            primary: None,
            secondary: None,
            bg: None,
            surface: None,
            preset: None,
        }
    }
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

impl GobleConfig {
    /// Write the file: [`CONFIG_HEADER`] first, then the new layout. Any `extra`
    /// section is appended as it was read, so a section goble does not model
    /// survives the round-trip. This is the one writer for `config.toml`, so
    /// every path — the seeded file and every save — carries the header.
    pub fn to_toml(&self) -> anyhow::Result<String> {
        let body = toml::to_string(self).map_err(anyhow::Error::from)?;
        Ok(format!("{CONFIG_HEADER}{body}"))
    }

    /// Strict parse: a field whose value has the wrong type fails the whole
    /// file. [`GobleConfig::load_toml`] is the forgiving path a load uses.
    pub fn from_toml(s: &str) -> anyhow::Result<Self> {
        let mut config: Self = toml::from_str(s).map_err(anyhow::Error::from)?;
        // A top-level scalar (the old `version = 1`) cannot sit in `extra`: TOML
        // requires values before tables, and serializing it back would emit it
        // after them.
        config.extra.retain(|_, value| value.is_table());
        Ok(config)
    }

    /// Parse a config file for loading: keep every section that parses, migrate
    /// a legacy `[llm]` section, and report one message per section dropped.
    /// `Err` only when the text is not TOML at all — then nothing in it can be
    /// trusted and the caller keeps the config it already has.
    pub fn load_toml(s: &str) -> anyhow::Result<(Self, Vec<String>)> {
        let table: toml::Table = toml::from_str(s).map_err(anyhow::Error::from)?;
        let mut problems = Vec::new();
        let mut config = Self::default();

        macro_rules! section {
            ($key:literal, $field:expr) => {
                if let Some(value) = table.get($key) {
                    match value.clone().try_into() {
                        Ok(parsed) => $field = parsed,
                        Err(e) => problems.push(format!("[{0}] ignored: {e}", $key)),
                    }
                }
            };
        }

        section!("app", config.app);
        section!("cua", config.cua);
        section!("model", config.model);
        section!("models", config.models);
        section!("mcp_servers", config.mcp_servers);
        section!("theme", config.theme);
        section!("llm", config.llm);
        section!("remote", config.remote);

        // A per-harness override is read one table at a time, like a remote
        // agent: an id this build does not know costs that override, not the
        // rest of the file.
        if let Some(value) = table.get("harness") {
            match value.as_table() {
                Some(entries) => {
                    for (id, entry) in entries {
                        match entry.clone().try_into::<HarnessConfig>() {
                            Ok(parsed) => {
                                config.harness.insert(id.clone(), parsed);
                            }
                            Err(e) => problems.push(format!("[harness.{id}] ignored: {e}")),
                        }
                    }
                }
                None => problems.push("[harness] ignored: not a table".to_string()),
            }
        }

        // The remote agents are read one table at a time: a provider name this
        // build does not know costs that agent, not the others and not the
        // file, so a newer config still loads its models and theme.
        if let Some(value) = table.get("remote_agents") {
            match value.as_table() {
                Some(entries) => {
                    for (name, entry) in entries {
                        match entry.clone().try_into::<RemoteAgentConfig>() {
                            Ok(parsed) => {
                                config.remote_agents.insert(name.clone(), parsed);
                            }
                            Err(e) => problems.push(format!("[remote_agents.{name}] ignored: {e}")),
                        }
                    }
                }
                None => problems.push("[remote_agents] ignored: not a table".to_string()),
            }
        }

        for (key, value) in table {
            if SECTIONS.contains(&key.as_str()) || !value.is_table() {
                continue;
            }
            config.extra.insert(key, value);
        }

        config.absorb_legacy();
        Ok((config, problems))
    }

    /// The `[model.<slug>]` entry `name` refers to — by slug, or by the id its
    /// `model` field holds.
    pub fn model_for(&self, name: &str) -> Option<(&str, &ModelConfig)> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        if let Some((slug, entry)) = self.model.get_key_value(name) {
            return Some((slug.as_str(), entry));
        }
        self.model
            .iter()
            .find(|(_, entry)| entry.model == name)
            .map(|(slug, entry)| (slug.as_str(), entry))
    }

    /// Every model id the config declares, in the order the provider form
    /// wrote (`order`, then slug), skipping `hidden` entries.
    pub fn model_ids(&self) -> Vec<String> {
        let mut entries: Vec<(&String, &ModelConfig)> = self
            .model
            .iter()
            .filter(|(_, entry)| entry.hidden != Some(true))
            .collect();
        entries.sort_by(|(slug_a, a), (slug_b, b)| {
            a.order
                .unwrap_or(u32::MAX)
                .cmp(&b.order.unwrap_or(u32::MAX))
                .then_with(|| slug_a.cmp(slug_b))
        });
        entries
            .into_iter()
            .map(|(slug, entry)| entry.model_id(slug))
            .collect()
    }

    /// The id `[models] default` names: the `model` field of that slug's table,
    /// or the slug itself when it has no table.
    pub fn default_model_id(&self) -> Option<String> {
        let slug = self.models.default.as_deref()?.trim();
        if slug.is_empty() {
            return None;
        }
        Some(match self.model.get(slug) {
            Some(entry) => entry.model_id(slug),
            None => slug.to_string(),
        })
    }
}
