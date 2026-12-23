//! The agent harness: one turn's dispatch, and every surface a tool reaches.
//!
//! One module per surface: the command runners the tools execute through
//! ([`runner`]), the values a turn exchanges ([`types`]), the built-in tool
//! definitions and system prompt ([`definitions`]), how an invocation presents
//! in the transcript ([`presentation`]) and the routing from a tool call to its
//! handler ([`dispatch`]). The handlers themselves are one module per tool
//! family: [`agents`], [`workflows`], [`credentials`], [`guide`], [`entities`],
//! [`files`], [`commands`], [`mcp`] and [`web`]. What the surfaces
//! share — [`Harness`] itself, its builder, its turn loop and its sub-agent
//! accessors — lives here.

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use crate::llm::{CompletionResponse, LlmProvider};
use crate::mcp_manager::McpManager;
use crate::protocol::DesktopMessage;
use crate::store::Store;
use crate::subagent::{SubAgentId, SubAgentRecord, SubagentLimits};
use crate::subagent_run::{
    SubAgentHost, SubAgentRegistry, DEFAULT_FOREGROUND_CHILD_WAIT, PARENT_CANCEL_REASON,
};
use crate::worker::WorkerId;
use anyhow::Result;
use futures::{Stream, StreamExt};

mod agents;
mod audit;
pub mod catalog;
mod commands;
mod credentials;
pub mod cua;
mod definitions;
pub mod detect;
mod dispatch;
mod entities;
mod files;
mod guide;
mod mcp;
mod permissions;
mod presentation;
pub mod remote;
mod runner;
mod text_diff;
mod types;
mod web;
mod workflows;

#[cfg(test)]
mod tests;

pub use catalog::{detect_harness, harness_by_id, harness_for, HarnessSpec, HARNESSES};
pub use detect::{
    launch_command, path_dirs, probe_version, resolve_command, resolve_command_in, resolve_harness,
    status, status_with_version, HarnessStatus, VERSION_PROBE_TIMEOUT,
};
pub use permissions::{
    command_is_sensitive_or_external, parse_review_reply, review_command, CommandPolicy,
    PermissionMode, ReviewDecision, REVIEW_POLICY,
};
pub use presentation::{
    edit_change_counts, edit_diffstat, is_hidden_tool, one_line, skill_name, string_argument,
    subagent_subject, tool_display_name, tool_kind_for, tool_row, web_search_sources, ToolKind,
    ToolRow,
};
pub use remote::{
    is_remote_harness, remote_harness_by_id, RemoteHarnessSpec, DSH_IMAGE, DSH_SPEC, HARNESS_ENV,
    NATIVE_SESSION_ENV, REMOTE_HARNESSES,
};
pub(crate) use runner::run_until_cancelled;
pub use runner::{
    harness_sandbox, harness_sandbox_for, harness_sandbox_profile, CommandRunner,
    MockCommandRunner, PaneSession, RoutedCommandRunner, SandboxedCommandRunner,
};
pub use text_diff::{unified_diff, unified_diff_with_context, DIFF_CONTEXT};
pub use types::{
    ChatToolCall, CommandDecision, HarnessEvent, ShellLimits, ThinkingMode, ToolCallStatus,
    ToolOutcome, ToolSchema, WebSearchConfig, WebSearchMode, DEFAULT_PARALLEL_TOOL_CALLS,
    DEFAULT_SHELL_OUTPUT_CAP_BYTES, DEFAULT_SHELL_TIMEOUT_MS, MAX_PARALLEL_TOOL_CALLS,
    MAX_RECORDED_DIFF, MAX_SHELL_OUTPUT_CAP_BYTES, MAX_SHELL_TIMEOUT_MS, MAX_TOOL_OUTPUT_BYTES,
    MIN_PARALLEL_TOOL_CALLS, MIN_SHELL_OUTPUT_CAP_BYTES, MIN_SHELL_TIMEOUT_MS,
};

pub(crate) use commands::{command_candidates, run_approved_command, COMMAND_TOOL};
pub use commands::{
    command_is_read_only, command_line, command_workdir, display_command_line,
    read_only_exit_is_success,
};
pub use cua::{
    computer_use_methods, computer_use_tool_definition, CuaToolRuntime, COMPUTER_USE_TOOL,
};
pub use definitions::RICH_TEXT_GUIDE;
pub(crate) use definitions::{
    harness_system_prompt, harness_tool_definitions, SPAWN_SUBAGENT_TOOL,
};
pub(crate) use dispatch::{arc_to_sender_ref, execute_tool_call, ToolTurnContext};

/// The live permission preset, shared by the harness and the app's control.
///
/// A harness is built once per chat and then serves every turn; the user can
/// switch presets between turns, so the cell is read at turn start instead of
/// copied into the mission when the harness is built.
#[derive(Clone, Debug)]
struct PermissionModeCell(Arc<RwLock<PermissionMode>>);

impl PermissionModeCell {
    fn new(mode: PermissionMode) -> Self {
        Self(Arc::new(RwLock::new(mode)))
    }

    fn load(&self) -> PermissionMode {
        *self.0.read().unwrap_or_else(|poison| poison.into_inner())
    }

    fn store(&self, mode: PermissionMode) {
        *self.0.write().unwrap_or_else(|poison| poison.into_inner()) = mode;
    }
}

pub struct Harness {
    store: Store,
    runner: Arc<dyn CommandRunner>,
    llm: Arc<dyn LlmProvider>,
    deploy_sender: Option<Arc<dyn Fn(&WorkerId, DesktopMessage) -> Result<()> + Send + Sync>>,
    mcp_manager: McpManager,
    cancel: Arc<AtomicBool>,
    workspace_dir: PathBuf,
    /// Root for the working directories agent runs get of their own — a
    /// sub-agent's, a workflow's. `~/.goble/worktrees` by default, mirroring
    /// grok-build. It sits outside every project, so a child's files never land
    /// in the checkout the app was launched from.
    worktrees_dir: PathBuf,
    docs_dir: PathBuf,
    /// Nearent-first roots for skills the agent may load: the user's
    /// `~/.goble/skills`, then the bundled `~/.goble/bundled/skills`.
    skills_dirs: Vec<PathBuf>,
    reasoning_enabled: bool,
    auto_approve: bool,
    permission_mode_cell: PermissionModeCell,
    web_search: WebSearchConfig,
    /// The model's context window, when the configuration states one. A turn
    /// that would fill it compacts its history first; `None` leaves the
    /// transcript alone.
    context_window: Option<u64>,
    /// The sub-agent children this harness has spawned (S3). Shared with every
    /// turn and every child, so the records outlive the turn that spawned them.
    subagents: SubAgentRegistry,
    /// The recursion-depth and parallelism bounds the spawn tree enforces.
    subagent_limits: SubagentLimits,
    /// How many parallel-safe tool calls one model step may run at once.
    max_parallel_tool_calls: u32,
    /// Computer-use runtime when `[cua] enabled = true`.
    cua: Option<Arc<CuaToolRuntime>>,
}

impl Harness {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            runner: Arc::new(MockCommandRunner),
            llm: Arc::new(crate::llm::MockProvider::new(
                "mock",
                CompletionResponse::new("I can help with that.", Vec::new()),
            )),
            deploy_sender: None,
            mcp_manager: McpManager::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            workspace_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            worktrees_dir: crate::app_home::GobleHome::locate()
                .map(|h| h.worktrees_dir())
                .unwrap_or_else(|_| std::env::temp_dir().join("goble-worktrees")),
            docs_dir: crate::app_home::GobleHome::locate()
                .map(|h| h.docs_user_guide_dir())
                .unwrap_or_else(|_| PathBuf::from(".goble/docs/user-guide")),
            skills_dirs: crate::app_home::GobleHome::locate()
                .map(|h| h.skill_roots())
                .unwrap_or_else(|_| {
                    vec![
                        PathBuf::from(".goble/skills"),
                        PathBuf::from(".goble/bundled/skills"),
                    ]
                }),
            reasoning_enabled: false,
            auto_approve: false,
            permission_mode_cell: PermissionModeCell::new(PermissionMode::default()),
            web_search: WebSearchConfig::default(),
            context_window: None,
            subagents: SubAgentRegistry::default(),
            subagent_limits: SubagentLimits::default(),
            max_parallel_tool_calls: DEFAULT_PARALLEL_TOOL_CALLS,
            cua: None,
        }
    }

    /// Apply the configured sub-agent recursion-depth and parallelism limits.
    /// The app reads them from `[app] max_subagent_depth` and
    /// `[app] subagent_parallelism` when it builds a turn.
    pub fn with_subagent_limits(mut self, limits: SubagentLimits) -> Self {
        self.subagent_limits = limits;
        self
    }

    /// Apply the Plugins → Agent Loop limit: how many parallel-safe tool calls
    /// one model step may run at once.
    pub fn with_parallel_tool_calls(mut self, max_parallel: u32) -> Self {
        self.max_parallel_tool_calls = max_parallel.max(MIN_PARALLEL_TOOL_CALLS);
        self
    }

    /// Set the roots the agent reads skills from. The caller passes the user
    /// catalog before the bundled catalog so a user override wins.
    pub fn with_skills_dirs(mut self, dirs: Vec<PathBuf>) -> Self {
        self.skills_dirs = dirs;
        self
    }

    /// Load one skill for the agent by name. The user catalog is consulted
    /// before the bundled catalog, matching discovery.
    pub fn load_skill(&self, name: &str) -> anyhow::Result<String> {
        crate::bundled_skills::read_skill(name, &self.skills_dirs)
    }

    /// The roots the agent may load skills from, nearest first.
    pub fn skill_roots(&self) -> &[PathBuf] {
        &self.skills_dirs
    }

    pub fn with_reasoning(mut self, enabled: bool) -> Self {
        self.reasoning_enabled = enabled;
        self
    }

    /// When set, a command tool runs without suspending on the approval gate.
    /// A question is not an approval: `ask_user` always suspends the turn and
    /// reaches the user, whatever this is set to.
    ///
    /// This is the legacy two-state switch. It selects the matching preset so
    /// one policy is in force: on means Full access, off means Workspace Write.
    pub fn with_auto_approve(mut self, auto_approve: bool) -> Self {
        let mode = if auto_approve {
            PermissionMode::AlwaysApprove
        } else {
            PermissionMode::Manual
        };
        self.permission_mode_cell = PermissionModeCell::new(mode);
        self.auto_approve = auto_approve;
        self
    }

    /// Select the permission preset the turn runs under. This is the policy
    /// the app sends with the turn: the mission consults it before every tool
    /// body, and the command runner gets the matching sandbox.
    pub fn with_permission_mode(mut self, mode: PermissionMode) -> Self {
        self.permission_mode_cell = PermissionModeCell::new(mode);
        self.auto_approve = matches!(mode, PermissionMode::AlwaysApprove);
        self
    }

    /// Select the permission preset for subsequent turns. Shared harnesses
    /// (one per chat) get the app's recorded choice this way, so a resumed
    /// turn and a fresh turn run under the same policy.
    pub fn set_permission_mode(&self, mode: PermissionMode) {
        self.permission_mode_cell.store(mode);
    }

    /// The preset in force for the next turn.
    pub fn permission_mode(&self) -> PermissionMode {
        self.permission_mode_cell.load()
    }

    pub fn with_runner(mut self, runner: Arc<dyn CommandRunner>) -> Self {
        self.runner = runner;
        self
    }

    pub fn with_llm(mut self, llm: Arc<dyn LlmProvider>) -> Self {
        self.llm = llm;
        self
    }

    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = cancel;
        self
    }

    pub fn with_workspace_dir(mut self, workspace_dir: impl Into<std::path::PathBuf>) -> Self {
        self.workspace_dir = workspace_dir.into();
        self
    }

    /// Point the agent-run working directories at `dir` instead of the app
    /// home's `worktrees/`. A test pins a temp dir this way; the app keeps the
    /// default so nothing an agent writes lands in the checkout it runs from.
    pub fn with_worktrees_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.worktrees_dir = dir.into();
        self
    }

    /// The configured workspace directory.
    pub fn workspace_dir(&self) -> &std::path::Path {
        &self.workspace_dir
    }

    /// Directory holding the seeded user guide (`~/.goble/docs/user-guide`), used
    /// by the `user_guide` tool. Defaults to the workspace home's docs dir.
    pub fn with_docs_dir(mut self, docs_dir: impl Into<std::path::PathBuf>) -> Self {
        self.docs_dir = docs_dir.into();
        self
    }

    pub fn with_deploy_sender<F>(mut self, sender: F) -> Self
    where
        F: Fn(&WorkerId, DesktopMessage) -> Result<()> + Send + Sync + 'static,
    {
        self.deploy_sender = Some(Arc::new(sender));
        self
    }

    pub fn with_mcp_manager(mut self, manager: McpManager) -> Self {
        self.mcp_manager = manager;
        self
    }

    /// Configure the web-search backend. When `api_key` + `base_url` are set the
    /// hosted backend is used; otherwise `web_search` falls back to DuckDuckGo.
    pub fn with_web_search(mut self, config: WebSearchConfig) -> Self {
        self.web_search = config;
        self
    }

    /// Configure computer use from the `[cua]` config section. When disabled
    /// the `computer_use` tool is not advertised or admitted.
    pub fn with_cua_config(
        mut self,
        config: crate::config::CuaConfig,
        session_id: impl Into<String>,
    ) -> Self {
        if config.enabled {
            let policy = goble_cua::CuaPolicy {
                enabled: true,
                allow_system_input: config.allow_system_input,
                consent: config.consent_mode(),
                session_id: session_id.into(),
                helper_path: config
                    .helper_path
                    .as_ref()
                    .filter(|value| !value.trim().is_empty())
                    .map(PathBuf::from),
                consent_store_path: config
                    .consent_store
                    .as_ref()
                    .filter(|value| !value.trim().is_empty())
                    .map(PathBuf::from),
            };
            let mut runtime = CuaToolRuntime::new(policy, false);
            if let Some(audit) = config
                .audit_log
                .as_ref()
                .filter(|value| !value.trim().is_empty())
            {
                runtime = runtime.with_audit_path(PathBuf::from(audit));
            }
            self.cua = Some(Arc::new(runtime));
        } else {
            self.cua = None;
        }
        self
    }

    /// Configure computer use from an explicit policy; used by integration
    /// tests with the in-process helper transport.
    pub fn with_cua_policy(mut self, policy: goble_cua::CuaPolicy, in_process: bool) -> Self {
        if policy.enabled {
            self.cua = Some(Arc::new(CuaToolRuntime::new(policy, in_process)));
        } else {
            self.cua = None;
        }
        self
    }

    /// The model's context window, from the resolved model configuration. A
    /// turn whose history would fill it summarises the earlier turns before
    /// the call; the transcript itself is left intact.
    pub fn with_context_window(mut self, window: Option<u64>) -> Self {
        self.context_window = window;
        self
    }

    /// Stop the turn. The bit is the one every child reads too, so a parent stop
    /// reaches the whole tree; marking the records here is what lets the
    /// overlay show them stopped without waiting for each task's next check.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.subagents.cancel_all(PARENT_CANCEL_REASON);
    }

    /// The children this harness has spawned, in spawn order, as their records
    /// stand right now. The transcript row (S5), the child view (S6) and the
    /// work overlay (S7) read this; so does a kill by id.
    pub fn subagent_records(&self) -> Vec<SubAgentRecord> {
        self.subagents.records()
    }

    /// One child's record, by its id. `None` when this harness never spawned it.
    pub fn subagent_record(&self, id: &SubAgentId) -> Option<SubAgentRecord> {
        self.subagents.snapshot(id)
    }

    /// Kill one child, leaving its siblings running (the overlay's per-child
    /// stop). The child's record goes `Cancelled` with `reason` at once and its
    /// loop stops at its next check. `false` when the id is unknown or the
    /// child already reached a terminal status.
    pub fn cancel_subagent(&self, id: &SubAgentId, reason: &str) -> bool {
        self.subagents.cancel(id, reason)
    }

    /// The handles a child run gets, from the harness's current config. Built
    /// per turn and threaded through tool execution, so a child never rebuilds
    /// a client, a runner or a store of its own, and so a child of a child
    /// registers in the same registry the harness exposes.
    pub(crate) fn subagent_host(&self) -> SubAgentHost {
        SubAgentHost {
            store: self.store.clone(),
            runner: Arc::clone(&self.runner),
            llm: Arc::clone(&self.llm),
            deploy_sender: self.deploy_sender.clone(),
            mcp_manager: self.mcp_manager.clone(),
            docs_dir: self.docs_dir.clone(),
            worktrees_dir: self.worktrees_dir.clone(),
            skills_dirs: self.skills_dirs.clone(),
            registry: self.subagents.clone(),
            parent_cancel: Arc::clone(&self.cancel),
            foreground_wait: DEFAULT_FOREGROUND_CHILD_WAIT,
            max_depth: self.subagent_limits.max_depth,
            max_parallel: self.subagent_limits.max_parallel,
            cua: self.cua.clone(),
        }
    }

    pub fn list_tools(&self) -> Vec<ToolSchema> {
        let mut tools = harness_tool_definitions();
        if self.cua.is_some() {
            tools.push(computer_use_tool_definition());
        }
        if let Ok(mcp_tools) = self.mcp_manager.refresh_from_store(&self.store) {
            tools.extend(mcp_tools);
        }
        tools.push(crate::mcp_manager::McpManager::generic_mcp_call_tool());
        tools
            .into_iter()
            .map(|t| ToolSchema {
                name: t.name,
                description: t.description,
                parameters: t.parameters,
            })
            .collect()
    }

    /// Run one conversational turn. Emits streaming events, including the
    /// sub-agent lifecycle the registry emits for children this turn runs.
    pub fn run_turn(
        &self,
        chat_id: &str,
        prompt: &str,
        provider: &str,
        model: &str,
    ) -> Pin<Box<dyn Stream<Item = HarnessEvent> + Send>> {
        let permission_mode = self.permission_mode_cell.load();
        log::info!(
            "harness permission mode received: {} (chat {chat_id}, auto_approve={})",
            permission_mode.label(),
            self.auto_approve
        );
        let events = crate::subagent_run::with_subagent_lifecycle(
            &self.subagents,
            crate::reasoning::run_mission_turn(
                self.store.clone(),
                Arc::clone(&self.runner),
                Arc::clone(&self.llm),
                self.deploy_sender.clone(),
                self.mcp_manager.clone(),
                self.cancel.clone(),
                self.workspace_dir.clone(),
                self.docs_dir.clone(),
                chat_id.to_string(),
                prompt.to_string(),
                provider.to_string(),
                model.to_string(),
                self.reasoning_enabled,
                self.auto_approve,
                permission_mode,
                self.web_search.clone(),
                self.context_window,
                self.max_parallel_tool_calls,
                self.subagent_host(),
            ),
        );
        self.recorded_usage(events)
    }

    /// Persist every token count a turn reports on the conversation's own row
    /// before the event is passed on, so the totals outlive the app run. The
    /// turn's stream is the one place every count crosses — the conversation's
    /// own model calls and the ones its sub-agents report under its chat id
    /// alike — so one wrapper covers the whole turn's spend.
    fn recorded_usage(
        &self,
        events: Pin<Box<dyn Stream<Item = HarnessEvent> + Send>>,
    ) -> Pin<Box<dyn Stream<Item = HarnessEvent> + Send>> {
        let store = self.store.clone();
        Box::pin(events.map(move |event| {
            if let HarnessEvent::TokenUsage {
                chat_id,
                input,
                cached,
                output,
            } = &event
            {
                if let Err(e) = store.add_chat_usage(chat_id, *input, *cached, *output) {
                    return HarnessEvent::Error(e.to_string());
                }
            }
            event
        }))
    }

    /// Resume a turn that was suspended waiting for a user answer.
    pub fn resume_turn(
        &self,
        chat_id: &str,
        response: &str,
        credential: Option<(String, String)>,
        provider: &str,
        model: &str,
    ) -> Pin<Box<dyn Stream<Item = HarnessEvent> + Send>> {
        let permission_mode = self.permission_mode_cell.load();
        log::info!(
            "harness resume permission mode received: {} (chat {chat_id})",
            permission_mode.label()
        );
        let events = crate::subagent_run::with_subagent_lifecycle(
            &self.subagents,
            crate::reasoning::resume_mission_turn(
                self.store.clone(),
                Arc::clone(&self.runner),
                Arc::clone(&self.llm),
                self.deploy_sender.clone(),
                self.mcp_manager.clone(),
                self.cancel.clone(),
                self.workspace_dir.clone(),
                self.docs_dir.clone(),
                chat_id.to_string(),
                response.to_string(),
                credential,
                provider.to_string(),
                model.to_string(),
                self.auto_approve,
                permission_mode,
                self.web_search.clone(),
                self.context_window,
                self.max_parallel_tool_calls,
                self.subagent_host(),
            ),
        );
        self.recorded_usage(events)
    }

    /// Resume a turn that suspended on a proposed command, executing the user's
    /// decision (A6): approve runs the chosen text, edit runs the edited text,
    /// and reject fails the tool call instead of running anything. The mission
    /// then continues with the command's outcome in its history, so the turn
    /// answers instead of ending on the approval.
    pub fn resume_command(
        &self,
        chat_id: &str,
        decision: CommandDecision,
        provider: &str,
        model: &str,
    ) -> Pin<Box<dyn Stream<Item = HarnessEvent> + Send>> {
        let permission_mode = self.permission_mode_cell.load();
        log::info!(
            "harness command resume permission mode received: {} (chat {chat_id})",
            permission_mode.label()
        );
        let events = crate::subagent_run::with_subagent_lifecycle(
            &self.subagents,
            crate::reasoning::resume_command_turn(
                self.store.clone(),
                Arc::clone(&self.runner),
                Arc::clone(&self.llm),
                self.deploy_sender.clone(),
                self.mcp_manager.clone(),
                self.cancel.clone(),
                self.workspace_dir.clone(),
                self.docs_dir.clone(),
                chat_id.to_string(),
                decision,
                provider.to_string(),
                model.to_string(),
                self.reasoning_enabled,
                self.auto_approve,
                permission_mode,
                self.web_search.clone(),
                self.context_window,
                self.max_parallel_tool_calls,
                self.subagent_host(),
            ),
        );
        self.recorded_usage(events)
    }
}
