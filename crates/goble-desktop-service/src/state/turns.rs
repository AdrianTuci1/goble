use std::sync::Arc;

use goble_core::harness::PermissionMode;

use super::DesktopState;

/// Convert goble-core's command decision into the wire decision the daemon
/// protocol carries.
fn command_decision_to_wire(
    decision: goble_core::harness::CommandDecision,
) -> goble_harness_types::CommandDecision {
    match decision {
        goble_core::harness::CommandDecision::Approve(text) => {
            goble_harness_types::CommandDecision::Approve(text)
        }
        goble_core::harness::CommandDecision::Edit(text) => {
            goble_harness_types::CommandDecision::Edit(text)
        }
        goble_core::harness::CommandDecision::Reject(reason) => {
            goble_harness_types::CommandDecision::Reject(reason)
        }
    }
}

/// Build the harness turn for a chat run, carrying the selected medium and the
/// project it is scoped to instead of the `local`/`default` defaults.
pub(super) fn build_chat_turn(
    harness_id: goble_harness_types::HarnessId,
    session_id: goble_harness_types::SessionId,
    prompt: &str,
    medium_id: &str,
    project_id: &str,
    permission_mode: PermissionMode,
) -> goble_harness_types::HarnessTurn {
    let mut turn = goble_harness_types::HarnessTurn::new(harness_id, session_id, prompt);
    turn.medium_id = goble_harness_types::MediumId::new(medium_id);
    turn.project_id = goble_harness_types::ProjectId::new(project_id);
    turn.permission_mode = permission_mode.label().to_string();
    turn
}

/// Merge `[harness.<id>]` overrides with a provider's default launch config.
fn harness_launch_overrides(
    state: &DesktopState,
    id: &str,
    default_command: &str,
    default_args: Vec<String>,
    mut env: std::collections::BTreeMap<String, String>,
) -> (String, Vec<String>, std::collections::BTreeMap<String, String>) {
    let config = state.config();
    let entry = config.harness.get(id);
    let mut command = entry
        .and_then(|value| value.command.clone())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default_command.to_string());
    if entry
        .and_then(|value| value.command.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .is_none()
    {
        let upper = id.replace('-', "_").to_ascii_uppercase();
        for name in [
            format!("GOBLE_{upper}_BIN"),
            format!("{}_BIN", upper),
        ] {
            if let Ok(value) = std::env::var(&name) {
                let value = value.trim();
                if !value.is_empty() {
                    command = value.to_string();
                    break;
                }
            }
        }
    }
    let args = match entry {
        Some(entry) if !entry.args.is_empty() => entry.args.clone(),
        _ => default_args,
    };
    if let Some(entry) = entry {
        for (key, value) in &entry.env {
            env.insert(key.clone(), value.clone());
        }
    }
    (command, args, env)
}

/// The Antigravity harness adapter configuration from `[harness.antigravity]`
/// and the ambient environment. Credentials are forwarded by the adapter.
fn antigravity_harness_config(state: &DesktopState) -> goble_harness_antigravity::AntigravityHarnessConfig {
    let (command, args, env) = harness_launch_overrides(
        state,
        "antigravity",
        "agy",
        vec!["acp".to_string()],
        std::collections::BTreeMap::new(),
    );
    goble_harness_antigravity::AntigravityHarnessConfig {
        command,
        args,
        env,
        auth_method: "oauth-personal".to_string(),
    }
}

fn harness_env_value(
    env: &std::collections::BTreeMap<String, String>,
    name: &str,
) -> bool {
    env.get(name).is_some_and(|value| !value.trim().is_empty())
        || std::env::var(name)
            .ok()
            .is_some_and(|value| !value.trim().is_empty())
}

fn acp_provider_config(
    state: &DesktopState,
    id: &'static str,
    display: &str,
    default_command: &str,
    default_args: &[&str],
    env: std::collections::BTreeMap<String, String>,
) -> goble_harness_acp::AcpHarnessConfig {
    let (command, args, env) = harness_launch_overrides(
        state,
        id,
        default_command,
        default_args.iter().map(|arg| arg.to_string()).collect(),
        env,
    );
    goble_harness_acp::AcpHarnessConfig::new(id, display, command, args).with_env(env)
}

impl DesktopState {
    /// Resolve the harness id a turn runs on, registering the real adapter for
    /// that provider on first use (or returning an already-registered BYOH
    /// harness).
    fn resolve_turn_harness(
        &self,
        harness_id: &str,
    ) -> anyhow::Result<goble_harness_types::HarnessId> {
        let normalized = match harness_id.trim() {
            "acpRegistry" | "acp_registry" => "acp-registry",
            other => other,
        };
        let hid = goble_harness_types::HarnessId::new(normalized);
        if self.daemon.list_harnesses().iter().any(|known| known == &hid) {
            return Ok(hid);
        }
        let spec = goble_core::harness::harness_by_id(normalized);
        let display = spec.map(|spec| spec.name).unwrap_or(normalized);
        if self
            .config()
            .harness
            .get(normalized)
            .is_some_and(|entry| !entry.enabled)
        {
            anyhow::bail!(
                "{display} is disabled in the harness configuration. Enable it in Settings → Agent CLIs before sending a turn."
            );
        }
        let store = self.store_clone();
        match normalized {
            "antigravity" => {
                let harness =
                    goble_harness_antigravity::AntigravityHarness::new(antigravity_harness_config(self))?
                        .with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "claude" => {
                let (command, args, env) = harness_launch_overrides(
                    self,
                    "claude",
                    "claude",
                    vec![
                        "--print".to_string(),
                        "--output-format".to_string(),
                        "stream-json".to_string(),
                        "--verbose".to_string(),
                        "--include-partial-messages".to_string(),
                        "--input-format".to_string(),
                        "stream-json".to_string(),
                    ],
                    std::collections::BTreeMap::new(),
                );
                let mut config = goble_harness_claude::ClaudeHarnessConfig::claude()
                    .with_command(command)
                    .with_env(env);
                config.args = args;
                let harness = goble_harness_claude::ClaudeHarness::new(config)?.with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "cursor" => {
                let (command, args, env) = harness_launch_overrides(
                    self,
                    "cursor",
                    "cursor-agent",
                    vec![
                        "--print".to_string(),
                        "--output-format".to_string(),
                        "stream-json".to_string(),
                    ],
                    std::collections::BTreeMap::new(),
                );
                let mut config = goble_harness_claude::ClaudeHarnessConfig::cursor()
                    .with_command(command)
                    .with_env(env);
                config.args = args;
                let harness = goble_harness_claude::ClaudeHarness::new(config)?.with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "codex" => {
                let (command, args, env) = harness_launch_overrides(
                    self,
                    "codex",
                    "codex",
                    vec![
                        "app-server".to_string(),
                        "-c".to_string(),
                        "thread_unload_delay_secs=0".to_string(),
                    ],
                    std::collections::BTreeMap::new(),
                );
                let harness = goble_harness_codex::CodexHarness::new(
                    goble_harness_codex::CodexHarnessConfig {
                        command,
                        args,
                        env,
                        ..goble_harness_codex::CodexHarnessConfig::default()
                    },
                )?
                .with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "pi" => {
                let (command, args, env) = harness_launch_overrides(
                    self,
                    "pi",
                    "pi",
                    vec!["--mode".to_string(), "rpc".to_string()],
                    std::collections::BTreeMap::new(),
                );
                let harness = goble_harness_pi::PiHarness::new(goble_harness_pi::PiHarnessConfig {
                    command,
                    args,
                    env,
                    ..goble_harness_pi::PiHarnessConfig::default()
                })?
                .with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "grok" => {
                let mut env = std::collections::BTreeMap::new();
                env.insert(
                    "GROK_OAUTH2_REFERRER".to_string(),
                    "t3code".to_string(),
                );
                let mut config = acp_provider_config(
                    self,
                    "grok",
                    "Grok",
                    "grok",
                    &["agent", "stdio"],
                    env,
                );
                config.auth_method = Some(
                    if harness_env_value(&config.env, "XAI_API_KEY") {
                        "xai.api_key"
                    } else {
                        "cached_token"
                    }
                    .to_string(),
                );
                config.default_model_slugs =
                    vec!["default".to_string(), "grok-build".to_string()];
                config.strict_model_validation = true;
                config.strict_variant_validation = false;
                config.variant_via_set_model_meta = true;
                config.initialize_meta = Some(serde_json::json!({ "clientType": "extension" }));
                config = config.with_error_wording(
                    "Grok CLI",
                    "Install Grok CLI and run `grok login` before sending a turn.",
                    " (run `grok login`)",
                );
                let harness = goble_harness_acp::AcpHarness::new(config)?.with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "kiro" => {
                let mut config = acp_provider_config(
                    self,
                    "kiro",
                    "Kiro",
                    "kiro-cli",
                    &["acp", "--agent-engine=v3", "--auth-method=cli"],
                    std::collections::BTreeMap::new(),
                );
                config.default_model_slugs =
                    vec!["default".to_string(), "auto".to_string()];
                config.allow_unlisted_model = true;
                config.strict_variant_validation = false;
                config.permission_autopilot = true;
                config = config.with_error_wording(
                    "Kiro CLI",
                    "Install Kiro CLI and run `kiro-cli login` before sending a turn.",
                    " (run `kiro-cli login`)",
                );
                let harness = goble_harness_acp::AcpHarness::new(config)?.with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "fx" => {
                let mut config = acp_provider_config(
                    self,
                    "fx",
                    "fx",
                    "fx",
                    &["acp"],
                    std::collections::BTreeMap::new(),
                );
                config.default_model_slugs = vec!["default".to_string()];
                config.allow_unlisted_model = true;
                config.strict_variant_validation = false;
                config = config.with_error_wording(
                    "fx CLI",
                    "Install fx and run `fx login` before sending a turn.",
                    " (run `fx login`)",
                );
                let harness = goble_harness_acp::AcpHarness::new(config)?.with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "opencode" => {
                let mut env = std::collections::BTreeMap::new();
                env.insert(
                    "OPENCODE_CONFIG_CONTENT".to_string(),
                    "{}".to_string(),
                );
                let mut config = acp_provider_config(
                    self,
                    "opencode",
                    "OpenCode",
                    "opencode",
                    &["acp"],
                    env,
                );
                config.default_model_slugs = vec!["default".to_string()];
                config.allow_unlisted_model = true;
                config.strict_variant_validation = false;
                config.prompt_busy_retry = true;
                config = config.with_error_wording(
                    "OpenCode CLI",
                    "Install OpenCode and run `opencode auth login` before sending a turn.",
                    " (run `opencode auth login`)",
                );
                let harness = goble_harness_acp::AcpHarness::new(config)?.with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "acp-registry" => {
                let env_command = std::env::var("GOBLE_ACP_REGISTRY_COMMAND")
                    .or_else(|_| std::env::var("ACP_REGISTRY_COMMAND"))
                    .ok()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty());
                let env_args: Vec<String> = std::env::var("GOBLE_ACP_REGISTRY_ARGS")
                    .or_else(|_| std::env::var("ACP_REGISTRY_ARGS"))
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                let default_command = env_command.as_deref().unwrap_or("acp");
                let default_args: Vec<String> = if env_args.is_empty() {
                    Vec::new()
                } else {
                    env_args
                };
                let (command, args, env) = harness_launch_overrides(
                    self,
                    "acp-registry",
                    default_command,
                    default_args,
                    std::collections::BTreeMap::new(),
                );
                let mut config =
                    goble_harness_acp::AcpHarnessConfig::new("acp-registry", "ACP Registry", command, args)
                        .with_env(env);
                config.default_model_slugs = vec!["default".to_string()];
                config.allow_unlisted_model = true;
                config.strict_variant_validation = false;
                config.prompt_busy_retry = true;
                config = config.with_error_wording(
                    "ACP agent CLI",
                    "Set `[harness.acp-registry] command` to an ACP agent executable before sending a turn.",
                    " (sign in with the configured ACP agent)",
                );
                let harness = goble_harness_acp::AcpHarness::new(config)?.with_store(store);
                self.daemon_state.register(Arc::new(harness));
                Ok(hid)
            }
            "muse" => {
                let _ = store;
                anyhow::bail!(
                    "Muse Code requires the @muse-code/sdk MSP host, which is not available in this build. Use another harness model, or run Muse from its own CLI."
                )
            }
            id => {
                if let Some(spec) = goble_core::harness::harness_by_id(id) {
                    anyhow::bail!(
                        "{} (`{id}`) is installed as a catalog CLI but has no native harness adapter in this build. Configure `[harness.acp-registry]` for an ACP agent, or choose a supported harness model.",
                        spec.name
                    )
                }
                anyhow::bail!("harness {id} is not registered")
            }
        }
    }

    /// Run one conversational turn for a chat through the daemon and return a
    /// handle that completes when the turn has finished.
    ///
    /// Resolves the provider/model from the configured LLM setting (falling
    /// back to a deterministic `MockProvider` when a `mock` provider or no key
    /// is configured). For `None`/`"internal"` it wraps a real
    /// [`goble_core::harness::Harness`] behind the internal-harness seam,
    /// registers it in the daemon's harness registry, and drives the daemon —
    /// which owns the execution ledger, cancellation and event streaming. For
    /// any other `harness_id` it resolves an already-registered BYOH harness
    /// (registered via [`Self::register_harness`]) and runs the turn on it
    /// unchanged. The harness persists the user/assistant/tool messages into
    /// the store itself, and the daemon translator emits `chat:updated` after
    /// each event so the native UI re-reads the transcript.
    pub fn run_chat_turn(
        self: &Arc<Self>,
        chat_id: &str,
        prompt: &str,
        provider: &str,
        model: &str,
        medium_id: &str,
        project_id: &str,
        session_id: &str,
        workspace_dir: Option<&str>,
        harness_id: Option<&str>,
    ) -> anyhow::Result<tokio::task::JoinHandle<()>> {
        self.run_chat_turn_with_pane_session(
            chat_id,
            prompt,
            provider,
            model,
            medium_id,
            project_id,
            session_id,
            workspace_dir,
            harness_id,
            None,
        )
    }

    /// [`Self::run_chat_turn`] with the pane's own shell attached.
    ///
    /// When the app passes a `pane_session` — an agent + terminal pane's own
    /// session — the agent's shell tool runs there, in the user's own shell with
    /// the user's environment and credentials, instead of in the sandbox. That
    /// is a deliberate change of security posture (`agent-terminal-bridge.md`
    /// §5); a pane with no terminal passes `None` and keeps
    /// [`goble_core::harness::SandboxedCommandRunner`], so the sandbox path
    /// stays reachable.
    #[allow(clippy::too_many_arguments)]
    pub fn run_chat_turn_with_pane_session(
        self: &Arc<Self>,
        chat_id: &str,
        prompt: &str,
        provider: &str,
        model: &str,
        medium_id: &str,
        project_id: &str,
        session_id: &str,
        workspace_dir: Option<&str>,
        harness_id: Option<&str>,
        pane_session: Option<Arc<dyn goble_core::harness::PaneSession>>,
    ) -> anyhow::Result<tokio::task::JoinHandle<()>> {
        // Compatibility path for callers that have no turn payload (older
        // tests and direct service users): read the recorded setting, never a
        // hardcoded mode. The app sends the selected mode explicitly through
        // [`Self::run_chat_turn_with_permission`].
        let mode = self
            .get_approval_mode()
            .map(|value| PermissionMode::from_label(&value))
            .unwrap_or_default();
        self.run_chat_turn_with_permission(
            chat_id,
            prompt,
            provider,
            model,
            medium_id,
            project_id,
            session_id,
            workspace_dir,
            harness_id,
            mode,
            pane_session,
        )
    }

    /// [`Self::run_chat_turn`] with the turn's selected approval mode and the
    /// pane's own shell attached. The mode travels with the harness turn, so
    /// the daemon and the mission enforce the same policy the composer shows.
    #[allow(clippy::too_many_arguments)]
    pub fn run_chat_turn_with_permission(
        self: &Arc<Self>,
        chat_id: &str,
        prompt: &str,
        provider: &str,
        model: &str,
        medium_id: &str,
        project_id: &str,
        session_id: &str,
        workspace_dir: Option<&str>,
        harness_id: Option<&str>,
        permission_mode: PermissionMode,
        pane_session: Option<Arc<dyn goble_core::harness::PaneSession>>,
    ) -> anyhow::Result<tokio::task::JoinHandle<()>> {
        let persisted_variant = self.get_chat_thinking_level(chat_id);
        self.run_chat_turn_with_selection(
            chat_id,
            prompt,
            provider,
            model,
            medium_id,
            project_id,
            session_id,
            workspace_dir,
            harness_id,
            permission_mode,
            pane_session,
            persisted_variant.as_deref(),
        )
    }

    /// [`Self::run_chat_turn_with_permission`] carrying the selected reasoning
    /// variant explicitly, so a harness-backed model receives the exact variant
    /// the composer picked (even before any conversation setting landed).
    #[allow(clippy::too_many_arguments)]
    pub fn run_chat_turn_with_selection(
        self: &Arc<Self>,
        chat_id: &str,
        prompt: &str,
        provider: &str,
        model: &str,
        medium_id: &str,
        project_id: &str,
        session_id: &str,
        workspace_dir: Option<&str>,
        harness_id: Option<&str>,
        permission_mode: PermissionMode,
        pane_session: Option<Arc<dyn goble_core::harness::PaneSession>>,
        reasoning_variant: Option<&str>,
    ) -> anyhow::Result<tokio::task::JoinHandle<()>> {
        log::info!(
            "harness permission mode received from app: {} (chat {chat_id}, session {session_id})",
            permission_mode.label()
        );
        self.add_log(format!(
            "permission: turn on {chat_id} uses {}",
            permission_mode.label()
        ));
        let web_search = self.get_web_search_setting();
        // The Plugins → Subagent limits surface persists these in [app]; the
        // harness enforces them on every spawn in this turn's tree.
        let subagent_limits = self.config().subagent_limits();
        // Resolve the harness the turn runs on. `None`/`internal` builds and
        // registers the native goble harness (historical behavior); any other id
        // names an already-registered BYOH harness (or the built-in Antigravity
        // adapter) the daemon drives unchanged.
        let requested_harness = harness_id.unwrap_or("internal");
        let cached_harness_model = goble_core::integration::snapshot_all_cached()
            .and_then(|snapshots| {
                snapshots.iter().find_map(|integration| {
                    integration
                        .models
                        .iter()
                        .any(|entry| {
                            entry.id == model
                                || model
                                    .strip_prefix(&format!("{}-", entry.id))
                                    .is_some_and(|suffix| {
                                        matches!(
                                            suffix.to_ascii_lowercase().as_str(),
                                            "low" | "medium" | "high" | "xhigh" | "max" | "minimal" | "off" | "none"
                                        )
                                    })
                        })
                        .then(|| integration.id.clone())
                })
            });
        let effective_harness = if matches!(requested_harness, "" | "internal" | "goble") {
            cached_harness_model.as_deref().unwrap_or(requested_harness)
        } else {
            requested_harness
        };
        let external = !matches!(effective_harness, "" | "internal" | "goble");
        let resolved_id: goble_harness_types::HarnessId = if external {
            self.resolve_turn_harness(effective_harness)?
        } else {
            let (llm, model_name) = self.resolve_llm_provider(provider, model);
            let store = self.store.lock().clone();
            let hid = goble_harness_types::HarnessId::new(format!("internal-{chat_id}"));
            let sandbox = Arc::new(
                goble_core::harness::SandboxedCommandRunner::default_tools()
                    .with_shell_limits(self.config().shell_limits())
                    .with_sandbox(goble_core::harness::harness_sandbox_for(permission_mode)),
            );
            let runner = Arc::new(
                goble_core::harness::RoutedCommandRunner::new(sandbox)
                    .with_shell_limits(self.config().shell_limits())
                    .with_pane_session(pane_session),
            );
            let mut internal = goble_harness_internal::InternalHarness::new(store)
                .with_llm(llm)
                .with_provider(provider)
                .with_model(&model_name)
                // The composer's thinking level, held per conversation: the
                // harness plans the turn in explicit steps unless the user
                // turned it off in the model tray.
                .with_reasoning(self.get_chat_reasoning(chat_id))
                // What this harness advertises to a composer: its commands,
                // its skills and the models the configuration declares, so
                // the picker reads the harness instead of a table in the UI.
                .with_catalog(self.composer_catalog(provider))
                .with_permission_mode(permission_mode)
                .with_web_search(web_search)
                .with_subagent_limits(subagent_limits)
                .with_parallel_tool_calls(self.config().parallel_tool_calls())
                .with_cua_config(self.config().cua.clone(), chat_id.to_string())
                .with_context_window(self.model_context_window(&model_name))
                .with_runner(runner)
                .with_mcp_manager(self.mcp_manager.clone())
                .with_id(hid.clone());
            // A chat with a pane directory works there. One without — a
            // conversation opened with no workspace — gets its own directory
            // under the app home's worktrees, so the turn's files never land
            // in the directory the app was launched from.
            let workspace = match workspace_dir {
                Some(dir) => Some(std::path::PathBuf::from(dir)),
                None => self.agent_workspace("chats", chat_id),
            };
            if let Some(dir) = workspace {
                internal = internal.with_workspace_dir(dir);
            }
            self.daemon_state.register(Arc::new(internal));
            hid
        };
        self.ensure_translator();

        let sid = goble_harness_types::SessionId::new(session_id);
        let mut turn = build_chat_turn(
            resolved_id,
            sid.clone(),
            prompt,
            medium_id,
            project_id,
            permission_mode,
        );
        if external {
            let workspace = match workspace_dir {
                Some(dir) => Some(dir.to_string()),
                None => self
                    .agent_workspace("chats", chat_id)
                    .map(|dir| dir.to_string_lossy().to_string()),
            };
            turn.model = Some(model.to_string()).filter(|value| !value.trim().is_empty());
            turn.thinking = reasoning_variant
                .map(str::trim)
                .filter(|value| !value.is_empty() && *value != "on")
                .map(str::to_string);
            turn.workspace_dir = workspace;
        }
        self.daemon.run(turn)?;

        let mut rx = self.daemon.subscribe();
        let handle = tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                if let goble_daemon_protocol::DaemonEvent::TraceFinished { session_id, .. } = &ev {
                    if session_id == &sid {
                        break;
                    }
                }
            }
        });
        Ok(handle)
    }

    /// Resume a chat turn that suspended waiting on a user answer. The daemon
    /// finds the still-live session for the chat, invokes the same harness's
    /// resume path (which resolves the pending ask in the store and re-runs the
    /// mission), and streams the same events as [`run_chat_turn`] so the UI
    /// keeps rendering inline. Provider/model are accepted for call-site
    /// compatibility; the resumed harness already carries its resolved LLM.
    pub fn resume_chat_turn(
        self: &Arc<Self>,
        chat_id: &str,
        response: &str,
        credential: Option<(String, String)>,
        _provider: &str,
        _model: &str,
    ) -> anyhow::Result<tokio::task::JoinHandle<()>> {
        self.ensure_translator();
        let sid = goble_harness_types::SessionId::new(chat_id);
        self.daemon.resume(&sid, response, credential)?;

        let mut rx = self.daemon.subscribe();
        let handle = tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                if let goble_daemon_protocol::DaemonEvent::TraceFinished { session_id, .. } = &ev {
                    if session_id == &sid {
                        break;
                    }
                }
            }
        });
        Ok(handle)
    }

    /// Answer a chat turn that suspended on a command proposal.
    ///
    /// The daemon finds the still-live session for the chat and runs the
    /// harness's command-resume path (approve/edit runs the chosen text; reject
    /// fails the call), streaming the same events as [`Self::run_chat_turn`] so
    /// the UI keeps rendering inline. The returned handle resolves when the
    /// resumed turn settles (its `TraceFinished`), so awaiting it cannot leave
    /// the session busy on a suspended command.
    pub fn resume_command_chat_turn(
        self: &Arc<Self>,
        chat_id: &str,
        decision: goble_core::harness::CommandDecision,
    ) -> anyhow::Result<tokio::task::JoinHandle<()>> {
        self.ensure_translator();
        let sid = goble_harness_types::SessionId::new(chat_id);
        // Subscribe before issuing the resume: a broadcast receiver only sees
        // events sent after it is created, so this ordering guarantees the
        // resumed turn's `TraceFinished` cannot slip past the listener. Issuing
        // the resume first would leave a fast turn free to settle before
        // `subscribe()`, and the handle would then wait forever.
        let mut rx = self.daemon.subscribe();
        self.daemon
            .resume_command(&sid, command_decision_to_wire(decision))?;

        let handle = tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                if let goble_daemon_protocol::DaemonEvent::TraceFinished { session_id, .. } = &ev {
                    if session_id == &sid {
                        break;
                    }
                }
            }
        });
        Ok(handle)
    }

    /// Request cancellation of a running chat turn started by [`run_chat_turn`].
    ///
    /// The daemon sets the session's cancel flag so the running turn
    /// yields/terminates, and returns whether a turn was actually in flight for
    /// this chat (i.e. the daemon still had a live session to cancel).
    pub fn cancel_chat_turn(&self, chat_id: &str) -> bool {
        self.daemon
            .cancel(&goble_harness_types::SessionId::new(chat_id))
            .is_ok()
    }
}
