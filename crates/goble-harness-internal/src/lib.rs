//! BYOH seam adaptor: wraps a configured [`goble_core::harness::Harness`]
//! as a [`goble_harness_runtime::HarnessRuntime`].
//!
//! This is the piece that lets a framework-agnostic host drive the internal
//! agent (goble-core) through the same object-safe harness contract it uses for
//! external/CLI harnesses. It owns the translation between the core
//! [`HarnessEvent`] stream and the wire-shaped [`HarnessServerEvent`] frames the
//! protocol layer speaks, carrying the `Reasoning*` variants through and
//! dropping only `ThinkingModeChanged` (which the wire shape does not carry).
//!
//! [`InternalHarness`] holds a fully-configured `goble_core::Harness` (store +
//! resolved [`LlmProvider`] + model + web-search/runner/reasoning) and surfaces
//! it as [`HarnessRuntime`]. The adaptor never depends on `app/`, so it can be
//! wired in by either daemon composition root.

use std::pin::Pin;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use futures::StreamExt;
use goble_core::harness::{
    CommandDecision as CoreCommandDecision, CommandRunner, Harness, HarnessEvent, PermissionMode,
    WebSearchConfig,
};
use goble_core::llm::LlmProvider;
use goble_core::store::Store;
use goble_core::subagent::SubagentLimits;
use goble_harness_protocol::HarnessServerEvent;
use goble_harness_runtime::{HarnessRun, HarnessRuntime};
use goble_harness_types::{
    CommandDecision, HarnessCapabilities, HarnessCatalog, HarnessId, HarnessTurn, SessionId,
};

/// The seam adaptor: an internal [`Harness`] behind the [`HarnessRuntime`] trait.
pub struct InternalHarness {
    id: HarnessId,
    provider: String,
    model: String,
    harness: Harness,
    /// What this harness advertises to a composer: the app's commands and the
    /// models the configuration declares. The composition root sets it from the
    /// same data the turns run on, so the picker and the turn never disagree.
    catalog: HarnessCatalog,
}

impl InternalHarness {
    /// Build an adaptor around a fresh [`Harness`] backed by `store`.
    ///
    /// Defaults to a mock provider/model so a run streams without any external
    /// LLM configuration; override with [`Self::with_llm`] /
    /// [`Self::with_provider`] / [`Self::with_model`].
    pub fn new(store: Store) -> Self {
        Self {
            id: HarnessId::default(),
            provider: "mock".to_string(),
            model: "mock".to_string(),
            harness: Harness::new(store),
            catalog: HarnessCatalog::empty(),
        }
    }

    /// Wrap a fully-configured [`Harness`] (store + resolved llm + model +
    /// web-search/runner/reasoning) constructed by a composition root.
    pub fn from_harness(
        id: HarnessId,
        provider: impl Into<String>,
        model: impl Into<String>,
        harness: Harness,
    ) -> Self {
        Self {
            id,
            provider: provider.into(),
            model: model.into(),
            harness,
            catalog: HarnessCatalog::empty(),
        }
    }

    /// Advertise `catalog` to a composer: the commands this harness answers and
    /// the models it runs, with their thinking levels.
    pub fn with_catalog(mut self, catalog: HarnessCatalog) -> Self {
        self.catalog = catalog;
        self
    }

    pub fn cancel(&self) {
        self.harness.cancel();
    }

    /// The provider label carried on each completion request. The actual
    /// completion goes through the resolved [`LlmProvider`] on the inner
    /// [`Harness`]; this string is only the request's `provider` metadata.
    pub fn with_provider(mut self, provider: impl Into<String>) -> Self {
        self.provider = provider.into();
        self
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    pub fn with_id(mut self, id: HarnessId) -> Self {
        self.id = id;
        self
    }

    pub fn with_llm(mut self, llm: Arc<dyn LlmProvider>) -> Self {
        self.harness = self.harness.with_llm(llm);
        self
    }

    pub fn with_runner(mut self, runner: Arc<dyn CommandRunner>) -> Self {
        self.harness = self.harness.with_runner(runner);
        self
    }

    /// Share the MCP manager (and its live stdio children) with the inner
    /// harness, so consecutive turns reuse one set of clients and app/worker
    /// shutdown or connector removal can stop them in one place.
    pub fn with_mcp_manager(mut self, manager: goble_core::mcp_manager::McpManager) -> Self {
        self.harness = self.harness.with_mcp_manager(manager);
        self
    }

    pub fn with_reasoning(mut self, enabled: bool) -> Self {
        self.harness = self.harness.with_reasoning(enabled);
        self
    }

    /// Apply the configured sub-agent recursion-depth and parallelism limits.
    pub fn with_subagent_limits(mut self, limits: SubagentLimits) -> Self {
        self.harness = self.harness.with_subagent_limits(limits);
        self
    }

    /// Apply the Plugins → Agent Loop parallel tool-call cap.
    pub fn with_parallel_tool_calls(mut self, max_parallel: u32) -> Self {
        self.harness = self.harness.with_parallel_tool_calls(max_parallel);
        self
    }

    pub fn with_auto_approve(mut self, auto_approve: bool) -> Self {
        self.harness = self.harness.with_auto_approve(auto_approve);
        self
    }

    /// Select the approval mode the inner harness runs. The composition root
    /// sets the app's recorded mode; a turn may carry a newer selection and
    /// [`HarnessRuntime::run`] applies it before the mission starts.
    pub fn with_permission_mode(mut self, mode: PermissionMode) -> Self {
        self.harness = self.harness.with_permission_mode(mode);
        self
    }

    /// Change the mode used by the next resume without rebuilding the
    /// adaptor. The app switches presets between turns; a resumed command
    /// uses the mode in force when it continues.
    pub fn set_permission_mode(&self, mode: PermissionMode) {
        self.harness.set_permission_mode(mode);
    }

    pub fn with_web_search(mut self, config: WebSearchConfig) -> Self {
        self.harness = self.harness.with_web_search(config);
        self
    }

    /// Apply the configured `[cua]` computer-use section to the inner harness.
    pub fn with_cua_config(
        mut self,
        config: goble_core::config::CuaConfig,
        session_id: impl Into<String>,
    ) -> Self {
        self.harness = self.harness.with_cua_config(config, session_id);
        self
    }

    /// The model's context window, forwarded to the inner harness: a turn that
    /// would fill it compacts its history first.
    pub fn with_context_window(mut self, window: Option<u64>) -> Self {
        self.harness = self.harness.with_context_window(window);
        self
    }

    /// Set the agent's workspace directory, forwarded to the inner
    /// [`goble_core::harness::Harness`].
    pub fn with_workspace_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.harness = self.harness.with_workspace_dir(dir);
        self
    }

    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.harness = self.harness.with_cancel(cancel);
        self
    }

    /// Resume a turn that suspended on a user answer.
    ///
    /// The daemon's `Resume` request carries the response; provider/model are
    /// the adaptor's configured values. The mapped event stream is wrapped as a
    /// [`HarnessRun`].
    pub fn resume(
        &self,
        session_id: &SessionId,
        response: &str,
        credential: Option<(String, String)>,
    ) -> Option<HarnessRun> {
        Some(HarnessRun {
            events: map_stream(
                self.harness.resume_turn(
                    &session_id.0,
                    response,
                    credential,
                    &self.provider,
                    &self.model,
                ),
                session_id,
            ),
        })
    }

    /// Resume a turn that suspended on a command proposal, running the user's
    /// decision through the inner harness's command-review path.
    ///
    /// Approve/Edit run the chosen text; Reject fails the tool call. The mission
    /// then continues with the command's outcome, so the model answers. The
    /// mapped event stream is wrapped as a [`HarnessRun`], exactly as
    /// [`Self::resume`].
    pub fn resume_command(
        &self,
        session_id: &SessionId,
        decision: CommandDecision,
    ) -> Option<HarnessRun> {
        Some(HarnessRun {
            events: map_stream(
                self.harness.resume_command(
                    &session_id.0,
                    to_core_decision(decision),
                    &self.provider,
                    &self.model,
                ),
                session_id,
            ),
        })
    }
}

impl HarnessRuntime for InternalHarness {
    fn id(&self) -> HarnessId {
        self.id.clone()
    }

    fn capabilities(&self) -> HarnessCapabilities {
        HarnessCapabilities::internal()
    }

    fn catalog(&self) -> HarnessCatalog {
        self.catalog.clone()
    }

    fn run(&self, turn: HarnessTurn, _cancel: Arc<AtomicBool>) -> HarnessRun {
        // Cancellation flows through the inner Harness's own flag (set via
        // `with_cancel` / [`InternalHarness::cancel`]); the `cancel` arg keeps
        // the object-safe contract's signature stable.
        //
        // The turn carries the mode the user selected. Applying it here (not
        // only when the harness is built) is what makes the sent mode the one
        // the mission enforces, even when a harness object is reused across a
        // mode switch.
        let mode = PermissionMode::from_label(&turn.permission_mode);
        log::info!(
            "internal harness turn received permission mode: {} (session {})",
            mode.label(),
            turn.session_id.0
        );
        self.harness.set_permission_mode(mode);
        let session_id = turn.session_id.clone();
        let events = map_stream(
            self.harness
                .run_turn(&session_id.0, &turn.goal, &self.provider, &self.model),
            &session_id,
        );
        HarnessRun { events }
    }

    fn cancel(&self) {
        self.cancel();
    }

    fn resume(
        &self,
        session_id: &SessionId,
        response: &str,
        credential: Option<(String, String)>,
    ) -> Option<HarnessRun> {
        self.resume(session_id, response, credential)
    }

    fn resume_command(
        &self,
        session_id: &SessionId,
        decision: CommandDecision,
    ) -> Option<HarnessRun> {
        self.resume_command(session_id, decision)
    }
}

/// Map a core [`HarnessEvent`] stream into the wire [`HarnessServerEvent`] shape,
/// carrying the `Reasoning*` variants through and dropping only
/// `ThinkingModeChanged`, which the wire does not carry.
fn map_stream(
    events: Pin<Box<dyn futures::Stream<Item = HarnessEvent> + Send>>,
    session_id: &SessionId,
) -> Pin<Box<dyn futures::Stream<Item = HarnessServerEvent> + Send>> {
    let session_id = session_id.clone();
    Box::pin(events.flat_map(move |event| {
        let session_id = session_id.clone();
        futures::stream::iter(map_event(&session_id, event))
    }))
}

/// Map a core [`HarnessEvent`] into zero or more wire [`HarnessServerEvent`]s.
/// Every event maps to a single frame (or none, for `ThinkingModeChanged`).
fn map_event(session_id: &SessionId, event: HarnessEvent) -> Vec<HarnessServerEvent> {
    match event {
        HarnessEvent::AssistantDelta(delta) => vec![HarnessServerEvent::AssistantDelta {
            session_id: session_id.clone(),
            delta,
        }],
        HarnessEvent::ToolCallStarted {
            id,
            name,
            arguments,
            auto_approved_sensitive,
        } => vec![HarnessServerEvent::ToolCallStarted {
            session_id: session_id.clone(),
            id,
            name,
            arguments,
            auto_approved_sensitive,
        }],
        HarnessEvent::ToolCallFinished { id, result } => {
            vec![HarnessServerEvent::ToolCallFinished {
                session_id: session_id.clone(),
                id,
                result,
            }]
        }
        HarnessEvent::ToolCallError { id, message } => vec![HarnessServerEvent::ToolCallError {
            session_id: session_id.clone(),
            id,
            message,
        }],
        HarnessEvent::AskUser {
            question,
            quick_replies,
        } => vec![HarnessServerEvent::AskUser {
            session_id: session_id.clone(),
            question,
            quick_replies,
        }],
        // A command proposal is the harness-side suspension before a command
        // runs; carry it to the wire so the host can answer it with a decision.
        HarnessEvent::CommandProposed {
            id,
            candidates,
            cwd,
        } => vec![HarnessServerEvent::CommandProposed {
            session_id: session_id.clone(),
            id,
            candidates,
            cwd,
        }],
        // The sub-agent lifecycle (S4) is emitted by the registry on child
        // tasks and merged into the turn's stream; carry each transition to
        // the wire with its fields intact.
        HarnessEvent::SubAgentSpawned {
            chat_id,
            subagent_id,
            subagent_type,
            description,
            parent_call_id,
            run_in_background,
        } => vec![HarnessServerEvent::SubAgentSpawned {
            session_id: session_id.clone(),
            chat_id,
            subagent_id,
            subagent_type,
            description,
            parent_call_id,
            run_in_background,
        }],
        HarnessEvent::SubAgentProgress {
            chat_id,
            subagent_id,
            status,
            activity,
            turns,
            tool_calls,
            tokens,
            duration_ms,
        } => vec![HarnessServerEvent::SubAgentProgress {
            session_id: session_id.clone(),
            chat_id,
            subagent_id,
            status,
            activity,
            turns,
            tool_calls,
            tokens,
            duration_ms,
        }],
        HarnessEvent::SubAgentFinished {
            chat_id,
            subagent_id,
            status,
            output,
            error,
            duration_ms,
            turns,
            tool_calls,
            tokens,
        } => vec![HarnessServerEvent::SubAgentFinished {
            session_id: session_id.clone(),
            chat_id,
            subagent_id,
            status,
            output,
            error,
            duration_ms,
            turns,
            tool_calls,
            tokens,
        }],
        HarnessEvent::MissionUpdated { mission_id, status } => {
            vec![HarnessServerEvent::MissionUpdated {
                session_id: session_id.clone(),
                mission_id,
                status,
            }]
        }
        HarnessEvent::TokenUsage {
            chat_id,
            input,
            cached,
            output,
        } => vec![HarnessServerEvent::TokenUsage {
            session_id: session_id.clone(),
            chat_id,
            input,
            cached,
            output,
        }],
        HarnessEvent::ContextCompaction {
            chat_id,
            phase,
            percentage,
            before,
            after,
        } => vec![HarnessServerEvent::ContextCompaction {
            session_id: session_id.clone(),
            chat_id,
            phase,
            percentage,
            before,
            after,
        }],
        HarnessEvent::Done => vec![HarnessServerEvent::Done {
            session_id: session_id.clone(),
        }],
        HarnessEvent::Error(message) => vec![HarnessServerEvent::Error {
            session_id: session_id.clone(),
            message,
        }],
        HarnessEvent::ReasoningStarted { step, mode } => {
            vec![HarnessServerEvent::ReasoningStarted {
                session_id: session_id.clone(),
                step,
                mode,
            }]
        }
        HarnessEvent::ReasoningDelta(delta) => vec![HarnessServerEvent::ReasoningDelta {
            session_id: session_id.clone(),
            delta,
        }],
        HarnessEvent::ReasoningDone {
            step,
            mode,
            content,
            decision,
        } => vec![HarnessServerEvent::ReasoningDone {
            session_id: session_id.clone(),
            step,
            mode,
            content,
            decision,
        }],
        HarnessEvent::ThinkingModeChanged(_) => Vec::new(),
    }
}

/// Convert the wire command decision into goble-core's own decision type.
fn to_core_decision(decision: CommandDecision) -> CoreCommandDecision {
    match decision {
        CommandDecision::Approve(text) => CoreCommandDecision::Approve(text),
        CommandDecision::Edit(text) => CoreCommandDecision::Edit(text),
        CommandDecision::Reject(reason) => CoreCommandDecision::Reject(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use goble_core::llm::{
        CompletionRequest, CompletionResponse, CompletionStreamEvent, LlmProvider, LlmToolCall,
        MockProvider,
    };

    fn test_harness(reply: &str) -> InternalHarness {
        let provider = MockProvider::new(
            "mock",
            CompletionResponse::new(reply.to_string(), Vec::new()),
        );
        InternalHarness::new(Store::open_in_memory().unwrap())
            .with_provider("mock")
            .with_model("mock")
            .with_llm(Arc::new(provider))
    }

    #[tokio::test]
    async fn run_streams_mapped_assistant_delta_and_done() {
        let harness = test_harness("hello harness");
        let turn = HarnessTurn::new(
            HarnessId::new("internal"),
            SessionId::new("s1"),
            "say hello",
        );
        let mut run = harness.run(turn, Arc::new(AtomicBool::new(false)));

        let mut seen = Vec::new();
        while let Some(ev) = run.events.next().await {
            seen.push(ev);
        }

        assert!(seen.iter().any(|e| matches!(
            e,
            HarnessServerEvent::AssistantDelta { delta, .. } if delta == "hello harness"
        )));
        assert!(seen
            .iter()
            .any(|e| matches!(e, HarnessServerEvent::Done { .. })));
    }

    #[test]
    fn reasoning_events_are_carried_to_the_wire() {
        let session_id = SessionId::new("s1");

        let started = map_event(
            &session_id,
            HarnessEvent::ReasoningStarted {
                step: 2,
                mode: "contemplating".to_string(),
            },
        );
        assert!(matches!(
            started.as_slice(),
            [HarnessServerEvent::ReasoningStarted { step: 2, mode, .. }] if mode == "contemplating"
        ));

        let delta = map_event(
            &session_id,
            HarnessEvent::ReasoningDelta("weighing".to_string()),
        );
        assert!(matches!(
            delta.as_slice(),
            [HarnessServerEvent::ReasoningDelta { delta, .. }] if delta == "weighing"
        ));

        let done = map_event(
            &session_id,
            HarnessEvent::ReasoningDone {
                step: 2,
                mode: "contemplating".to_string(),
                content: "weighing options".to_string(),
                decision: "\"execute\"".to_string(),
            },
        );
        assert!(matches!(
            done.as_slice(),
            [HarnessServerEvent::ReasoningDone { step: 2, content, .. }] if content == "weighing options"
        ));

        // `ThinkingModeChanged` is the only harness event the wire still drops.
        assert!(map_event(
            &session_id,
            HarnessEvent::ThinkingModeChanged("direct".to_string())
        )
        .is_empty());
    }

    /// A harness whose first execution step plans one `run_command` call.
    fn command_harness() -> InternalHarness {
        /// Plan one command, then answer normally, so a resumed turn settles
        /// instead of planning the same command forever.
        struct CommandThenAnswer {
            first: std::sync::Mutex<Option<CompletionResponse>>,
            answer: CompletionResponse,
        }

        #[async_trait::async_trait]
        impl LlmProvider for CommandThenAnswer {
            fn name(&self) -> &str {
                "mock"
            }

            async fn complete(
                &self,
                _request: CompletionRequest,
            ) -> anyhow::Result<CompletionResponse> {
                Ok(self.answer.clone())
            }

            async fn complete_stream(
                &self,
                _request: CompletionRequest,
            ) -> anyhow::Result<
                std::pin::Pin<Box<dyn futures::Stream<Item = CompletionStreamEvent> + Send>>,
            > {
                let response = self
                    .first
                    .lock()
                    .unwrap()
                    .take()
                    .unwrap_or_else(|| self.answer.clone());
                let events = vec![
                    CompletionStreamEvent::AssistantDelta(response.content.clone()),
                    CompletionStreamEvent::ToolCalls(response.tool_calls.clone()),
                    CompletionStreamEvent::Done,
                ];
                Ok(Box::pin(futures::stream::iter(events)))
            }
        }

        let provider = CommandThenAnswer {
            first: std::sync::Mutex::new(Some(CompletionResponse::new(
                String::new(),
                vec![LlmToolCall {
                    id: "call-1".to_string(),
                    name: "run_command".to_string(),
                    arguments: serde_json::json!({"command": "echo", "args": ["hi"]}),
                }],
            ))),
            answer: CompletionResponse::new("the command finished", Vec::new()),
        };
        InternalHarness::new(Store::open_in_memory().unwrap())
            .with_provider("mock")
            .with_model("mock")
            .with_llm(Arc::new(provider))
    }

    async fn drain(run: HarnessRun) -> Vec<HarnessServerEvent> {
        let mut run = run;
        let mut seen = Vec::new();
        while let Some(ev) = run.events.next().await {
            seen.push(ev);
        }
        seen
    }

    #[test]
    fn command_proposal_is_carried_to_the_wire() {
        // The approval suspension leaves the adaptor as its own frame instead
        // of being dropped, so the host can answer it.
        let session_id = SessionId::new("s1");
        let events = map_event(
            &session_id,
            HarnessEvent::CommandProposed {
                id: "call-1".to_string(),
                candidates: vec!["git status".to_string()],
                cwd: "/workspace".to_string(),
            },
        );
        assert!(matches!(
            events.as_slice(),
            [HarnessServerEvent::CommandProposed { id, candidates, cwd, .. }]
                if id == "call-1"
                    && candidates == &["git status".to_string()]
                    && cwd == "/workspace"
        ));
    }

    #[test]
    fn sub_agent_spawned_is_carried_to_the_wire() {
        let session_id = SessionId::new("s1");
        let events = map_event(
            &session_id,
            HarnessEvent::SubAgentSpawned {
                chat_id: "chat-1".to_string(),
                subagent_id: "child-1".to_string(),
                subagent_type: "reviewer".to_string(),
                description: "review the diff".to_string(),
                parent_call_id: "call-1".to_string(),
                run_in_background: true,
            },
        );
        assert!(matches!(
            events.as_slice(),
            [HarnessServerEvent::SubAgentSpawned {
                session_id: sid,
                chat_id,
                subagent_id,
                subagent_type,
                description,
                parent_call_id,
                run_in_background: true,
            }] if sid == &session_id
                && chat_id == "chat-1"
                && subagent_id == "child-1"
                && subagent_type == "reviewer"
                && description == "review the diff"
                && parent_call_id == "call-1"
        ));
    }

    #[test]
    fn sub_agent_progress_is_carried_to_the_wire() {
        let session_id = SessionId::new("s1");
        let events = map_event(
            &session_id,
            HarnessEvent::SubAgentProgress {
                chat_id: "chat-1".to_string(),
                subagent_id: "child-1".to_string(),
                status: "running".to_string(),
                activity: "running read_file".to_string(),
                turns: 2,
                tool_calls: 1,
                tokens: 120,
                duration_ms: 340,
            },
        );
        assert!(matches!(
            events.as_slice(),
            [HarnessServerEvent::SubAgentProgress {
                chat_id,
                subagent_id,
                status,
                activity,
                turns: 2,
                tool_calls: 1,
                tokens: 120,
                duration_ms: 340,
                ..
            }] if chat_id == "chat-1"
                && subagent_id == "child-1"
                && status == "running"
                && activity == "running read_file"
        ));
    }

    #[test]
    fn sub_agent_finished_is_carried_to_the_wire() {
        let session_id = SessionId::new("s1");
        let completed = map_event(
            &session_id,
            HarnessEvent::SubAgentFinished {
                chat_id: "chat-1".to_string(),
                subagent_id: "child-1".to_string(),
                status: "completed".to_string(),
                output: Some("all good".to_string()),
                error: None,
                duration_ms: 900,
                turns: 3,
                tool_calls: 2,
                tokens: 480,
            },
        );
        assert!(matches!(
            completed.as_slice(),
            [HarnessServerEvent::SubAgentFinished {
                session_id: _,
                chat_id,
                subagent_id,
                status,
                output: Some(output),
                error: None,
                duration_ms: 900,
                turns: 3,
                tool_calls: 2,
                tokens: 480,
            }] if chat_id == "chat-1"
                && subagent_id == "child-1"
                && status == "completed"
                && output == "all good"
        ));

        let failed = map_event(
            &session_id,
            HarnessEvent::SubAgentFinished {
                chat_id: "chat-1".to_string(),
                subagent_id: "child-2".to_string(),
                status: "failed".to_string(),
                output: None,
                error: Some("budget exhausted".to_string()),
                duration_ms: 50,
                turns: 0,
                tool_calls: 0,
                tokens: 0,
            },
        );
        assert!(matches!(
            failed.as_slice(),
            [HarnessServerEvent::SubAgentFinished {
                status,
                output: None,
                error: Some(error),
                ..
            }] if status == "failed" && error == "budget exhausted"
        ));
    }

    #[tokio::test]
    async fn an_approved_command_runs_and_the_turn_finishes() {
        let harness = command_harness();
        let session_id = SessionId::new("s1");
        let mut turn = HarnessTurn::new(
            HarnessId::new("internal"),
            session_id.clone(),
            "run echo hi",
        );
        turn.permission_mode = "auto-review".to_string();
        let seen = drain(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;
        assert!(seen.iter().any(
            |e| matches!(e, HarnessServerEvent::CommandProposed { id, .. } if id == "call-1")
        ));
        assert!(
            !seen
                .iter()
                .any(|e| matches!(e, HarnessServerEvent::ToolCallFinished { .. })),
            "nothing runs while the command is suspended"
        );

        let run = harness
            .resume_command(&session_id, CommandDecision::Approve("echo hi".to_string()))
            .expect("the internal harness supports command approval");
        let resumed = drain(run).await;
        assert!(resumed.iter().any(
            |e| matches!(e, HarnessServerEvent::ToolCallFinished { id, result, .. }
                if id == "call-1" && result.contains("echo"))
        ));
        assert!(resumed
            .iter()
            .any(|e| matches!(e, HarnessServerEvent::Done { .. })));
    }

    #[tokio::test]
    async fn a_rejected_command_fails_the_call_and_finishes() {
        let harness = command_harness();
        let session_id = SessionId::new("s1");
        let mut turn = HarnessTurn::new(
            HarnessId::new("internal"),
            session_id.clone(),
            "run echo hi",
        );
        turn.permission_mode = "auto-review".to_string();
        let _ = drain(harness.run(turn, Arc::new(AtomicBool::new(false)))).await;

        let run = harness
            .resume_command(
                &session_id,
                CommandDecision::Reject("too risky".to_string()),
            )
            .expect("the internal harness supports command approval");
        let resumed = drain(run).await;
        assert!(resumed.iter().any(
            |e| matches!(e, HarnessServerEvent::ToolCallError { id, message, .. }
                if id == "call-1" && message.contains("rejected by user: too risky"))
        ));
        assert!(
            !resumed
                .iter()
                .any(|e| matches!(e, HarnessServerEvent::ToolCallFinished { .. })),
            "a rejected command never runs"
        );
        assert!(resumed
            .iter()
            .any(|e| matches!(e, HarnessServerEvent::Done { .. })));
    }

    #[test]
    fn capabilities_is_internal() {
        let harness = test_harness("hi");
        assert_eq!(harness.capabilities(), HarnessCapabilities::internal());
    }

    #[test]
    fn id_defaults_to_internal() {
        let harness = test_harness("hi");
        assert_eq!(harness.id(), HarnessId::new("internal"));
    }

    #[test]
    fn with_workspace_dir_forwards_to_inner_harness() {
        let dir = std::path::PathBuf::from("/tmp/goble-ws");
        let harness = test_harness("hi").with_workspace_dir(dir.clone());
        assert_eq!(harness.harness.workspace_dir(), dir.as_path());
    }
}
