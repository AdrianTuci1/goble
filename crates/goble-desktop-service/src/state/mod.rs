//! State of the desktop service: the store, chats, workers, cluster identity,
//! credential vault, MCP servers and the embedded daemon it drives.
//!
//! One module per surface of the service: bootstrapping and the core accessors
//! ([`bootstrap`]), the daemon-event translator that feeds the UI ([`translator`]),
//! chat turns ([`turns`]), re-attaching a client to a conversation's session
//! ([`attach`]), chat storage ([`chats`]), agents, workflows and teams
//! ([`agents`]), worker pairing and routing ([`workers`]), cluster identity and
//! installs ([`cluster`]), the vault and access grants ([`vault`]), the
//! environment secret groups ([`environment`]), LLM settings
//! and provider resolution ([`llm`]), app-level settings ([`settings`]), MCP
//! servers ([`mcp`]) and the store-to-memory load ([`load`]). What the surfaces
//! share — the [`DesktopState`] record and the DTOs the app reads back — lives
//! here and in [`types`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use goble_core::agent::AgentId;
use goble_core::cluster_key::ClusterIdentity;
use goble_core::mcp_manager::McpManager;
use goble_core::store::Store;
use goble_core::vault::CredentialVault;
use goble_core::worker::WorkerId;
use goble_core::workflow::WorkflowId;
use goble_harness_types::{ProjectId, SessionId};
use goble_persistence::{Project, Session, Task};
use parking_lot::Mutex;

use crate::event_bus::EventBus;
use crate::thread_store::ThreadStore;
use crate::worker_manager::WorkerClient;

mod agents;
mod attach;
mod bootstrap;
mod catalog;
mod chats;
mod cluster;
mod environment;
mod llm;
mod load;
mod mcp;
mod remote;
mod remote_mirror;
mod sandboxes;
mod settings;
mod settings_file;
mod translator;
mod turns;
mod types;
mod vault;
mod workflow_scheduler;
mod worker_messages;
mod workflows;
mod workers;

#[cfg(test)]
mod tests;

pub use attach::{AttachedSession, SessionAttach};
pub use catalog::ModelGroup;
pub use remote::{
    acquire, deploy, sandbox_binding, sandbox_request, start_remote_reaper, AcquiredSandbox,
    RemoteDeploy, RemoteRelease, RemoteSandbox, SandboxResume, DEFAULT_REAPER_INTERVAL_SECS,
    GATEWAY_URL_ENV, NATIVE_SESSION_ENV, PROJECT_ID_ENV, REAPER_INTERVAL_ENV, REMOTE_DEPLOY_EVENT,
    REMOTE_RELEASE_EVENT, REPO_BRANCH_ENV, REPO_URL_ENV, WORKER_ID_ENV, WORKER_TOKEN_ENV,
    WORKSPACE_PATH_ENV,
};
pub use sandboxes::{binding_for_local_project, binding_for_project};
pub use settings_file::{
    HarnessDraft, HostDraft, McpDraft, McpTransportDraft, ModelDraft, ModelProbeDraft,
    SettingsChangedEvent,
};
pub use workflow_scheduler::start_workflow_scheduler;
pub use types::{
    AgentInfo, Chat, ChatMessage, ChatMessagePage, ClusterIdentityInfo, CommandProposedEvent,
    ExecutionInfo, Intent, IntentParams, LlmSetting, LogEntry, ReasoningEvent, ReasoningPhase,
    SubAgentFinishedEvent, SubAgentProgressEvent, SubAgentSpawnedEvent, TeamInfo, ThreadMessageSummary,
    ThreadReactionSummary, ThreadSummary, ContextUsageEvent, TokenUsageEvent, ToolCallEvent, VaultSecretInfo, WorkerConnection,
    WorkerInvite, WorkflowInfo, WorkflowRunInfo, WorkflowRunStep,
};

pub struct DesktopState {
    store: Arc<Mutex<Store>>,
    workers: Arc<Mutex<HashMap<WorkerId, WorkerConnection>>>,
    chats: Arc<Mutex<Vec<Chat>>>,
    messages: Arc<Mutex<HashMap<String, Vec<ChatMessage>>>>,
    agents: Arc<Mutex<HashMap<AgentId, AgentInfo>>>,
    workflows: Arc<Mutex<HashMap<WorkflowId, WorkflowInfo>>>,
    teams: Arc<Mutex<HashMap<String, TeamInfo>>>,
    /// Durable Project/Session/Task entities, seeded from the persistence layer
    /// on startup so the workspace's meta-information survives a restart.
    projects: Arc<Mutex<HashMap<ProjectId, Project>>>,
    sessions: Arc<Mutex<HashMap<SessionId, Session>>>,
    tasks: Arc<Mutex<HashMap<String, Task>>>,
    executions: Arc<Mutex<HashMap<String, ExecutionInfo>>>,
    vault: Arc<Mutex<CredentialVault>>,
    vault_passphrase: Mutex<Vec<u8>>,
    logs: Arc<Mutex<Vec<LogEntry>>>,
    clients: Arc<Mutex<HashMap<WorkerId, WorkerClient>>>,
    mcp_manager: McpManager,
    event_bus: Mutex<Arc<dyn EventBus>>,
    cluster_identity: Mutex<Option<ClusterIdentity>>,
    thread_store: Arc<ThreadStore>,
    config: parking_lot::Mutex<goble_core::config::GobleConfig>,
    /// The `config.toml` this state saves to. `None` on a state built with
    /// [`DesktopState::new`], which has no home of its own: `open_default` pins
    /// the located home, tests pin a temp file. Nothing resolves the user's real
    /// home on its own, so a state over a temp store cannot write into it.
    config_path: Mutex<Option<PathBuf>>,
    /// The persistence store the durable projects and the sandbox bindings live
    /// in. `None` on a state built with [`DesktopState::new`], which has no home:
    /// a deploy there has nowhere to resolve a project from or record the
    /// binding in, and says so.
    sandbox_store: Mutex<Option<Arc<goble_persistence::CheckpointStore>>>,
    /// The managed agent-run workspace root, `~/.goble/worktrees`. A run that
    /// has no project workspace of its own — a workflow's turns, a chat with no
    /// pane directory — works here, so its files never land in the directory the
    /// app was launched from. `None` on a state built without a home.
    worktrees_root: Mutex<Option<PathBuf>>,
    /// The `~/.goble/environment.toml` groups as last read, and why the last
    /// read failed. The file is the identity of a group; this is only the page's
    /// last view of it.
    environment: Mutex<environment::EnvironmentCache>,
    /// The one writer for the three settings files (`config.toml`,
    /// `environment.toml`, `hosts.toml`), built from `config_path`. It owns the
    /// per-file lock, the revision cache and the atomic `0600` write protocol.
    settings_editor: Mutex<Option<Arc<goble_core::config::ConfigEditor>>>,
    /// The external-edit watcher for the settings files, kept alive with the
    /// state: dropping the state stops its thread.
    settings_watch: Mutex<Option<settings_file::SettingsWatch>>,
    /// The daemon core (embedded): owns the harness registry and execution
    /// ledger. DesktopState is the composition root for the embedded daemon, so
    /// it seeds the registry and drives the daemon instead of constructing a
    /// `goble_core::harness::Harness` directly.
    daemon_state: Arc<goble_daemon::DaemonState>,
    /// GUI-side facade for the daemon: run/resume/cancel/introspection plus the
    /// event subscription the UI uses to render live state.
    daemon: Arc<dyn goble_daemon_client::DaemonClient>,
    /// Lazily spawned once, on the first harness turn: translates daemon wire
    /// events into the `chat:*` events the native UI listens for. Guarded by
    /// `translator_spawned` because `DesktopState::new` runs outside a tokio
    /// runtime (in the integration tests), so the task is only created when a
    /// runtime is current.
    translator_spawned: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Per-chat tool calls that are still running, keyed by chat id then call id.
    /// Updated from the daemon's tool lifecycle events; `chat:tool` carries the
    /// same record to the app, which overlays it on the persisted rows so a
    /// running call is visible before the turn ends.
    tool_in_flight: Arc<Mutex<HashMap<String, HashMap<String, ToolCallEvent>>>>,
    /// The skills discovered for the composer catalog, keyed by the roots they
    /// were read from. Scanning skill directories and parsing each `SKILL.md`
    /// happens once per home, not on every settings/model refresh.
    skill_catalog: Mutex<Option<catalog::CachedSkillCatalog>>,
}
