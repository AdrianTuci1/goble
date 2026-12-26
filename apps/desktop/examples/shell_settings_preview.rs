//! Headless previews of the topbar-less shell and the floating Settings sheet.
//!
//! Usage: cargo run -p goble-app --example shell_settings_preview
//! Output: /tmp/goble-work/out/shell-*.png, settings-*.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::chrome;
use goble_app::ui::SettingsCategory;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::chat_content::{
    Question, QuestionsCard, TerminalCommandCard, WorkStep, WorkThread,
};
use goble_ui::elements::{AppContext, Element, EventContext};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, RectF};
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;
use goble_ui::ConversationEntry;
use goble_ui::{vec2f, ChatFragment, ChatMessage, ChatRole};

fn seed(state: &mut UiState, desktop: &DesktopState) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.right_sidebar_open = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.add_workspace("/tmp/goble-work/alpha", Some(desktop));
    state.add_workspace("/tmp/goble-work/beta", Some(desktop));
    let pane = state.active_pane_id;
    state.pane_sessions.entry(pane).or_default();
    let messages = vec![
        ChatMessage::new(ChatRole::User, vec![ChatFragment::text("Make the shell DSH-like.")]),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "## Shell\n\nThe global bar is gone. The panel owns the top edge.\n\n- Sidebar first\n- Panel title\n- Settings overlay\n",
        ),
    ];
    state.conversations = vec![
        ConversationEntry::new(
            "spot-1",
            "Logic Pro MCP Control and Deep House",
            "Let's wire the transport controls.",
            "2d",
        )
        .with_folder("Music"),
        ConversationEntry::new(
            "spot-2",
            "Grammar Check For GitHub Description",
            "Here is a tighter description.",
            "2d",
        )
        .with_folder("Writing"),
        ConversationEntry::new(
            "spot-3",
            "Automate the release notes",
            "The scheduled task is ready.",
            "5d",
        )
        .with_folder("Automations"),
        ConversationEntry::new("spot-4", "Old archived thread", "Archived work.", "3w")
            .with_archived(true),
    ];
    state.chat_messages = messages.clone().into();
    // The pane's own transcript is what the chat leaf draws: keep the mock
    // messages on its runtime so the shell preview shows a real conversation
    // rather than the empty state (no store chat is created here).
    state.pane_runtime.entry(pane).or_default().messages = messages.into();
    // Warm the cache exactly as app startup does, then measure the cached open
    // the sidebar/inbox/palette action performs. This is the preview's own
    // instrumentation for 1031.
    state.refresh_settings_all(desktop);
    let open_started = std::time::Instant::now();
    state.open_settings_tab(Some(desktop));
    println!(
        "[settings-profile] preview open={:?}",
        open_started.elapsed()
    );
}

/// IZ3: seed real project workspaces and conversations for the artifact-scope
/// previews. Two projects each own one `.goble` document; the "home" fallback
/// carries unrelated documents that must never appear. The scene selects one
/// project, so the pairs prove the list switches with the active project.
fn seed_artifact_scope(
    state: &mut UiState,
    desktop: &DesktopState,
    root: &Path,
    scene: &str,
) -> anyhow::Result<()> {
    let home = root.join("artifact-scope-home");
    std::fs::create_dir_all(home.join(".goble"))?;
    for index in 1..=22 {
        std::fs::write(
            home.join(".goble").join(format!("private-{index:02}.md")),
            format!("# Private home document {index:02}\n"),
        )?;
    }
    let make_project = |name: &str, title: &str, body: &str| -> anyhow::Result<(String, PathBuf)> {
        let workspace = root.join(name);
        std::fs::create_dir_all(workspace.join(".goble"))?;
        let document = workspace.join(".goble").join("report.md");
        std::fs::write(&document, format!("# {title}\n\n{body}\n"))?;
        let chat = desktop.create_chat(title, None, None)?;
        desktop.set_chat_working_dir(&chat, workspace.to_str().expect("workspace"))?;
        let now = chrono::Utc::now().to_rfc3339();
        let store = desktop.store_clone();
        store.insert_chat_message(
            &format!("{name}-user"),
            &chat,
            "user",
            "write the project document",
            None,
            &now,
        )?;
        let calls = serde_json::json!([{
            "id": format!("{name}-write"),
            "name": "write_file",
            "arguments": { "path": document.to_string_lossy() },
            "status": "finished"
        }])
        .to_string();
        store.insert_chat_message(
            &format!("{name}-assistant"),
            &chat,
            "assistant",
            "Wrote the project document.",
            Some(&calls),
            &now,
        )?;
        Ok((chat, workspace))
    };
    let (alpha, alpha_workspace) =
        make_project("artifact-scope-alpha", "Alpha project report", "Only Alpha owns this document.")?;
    let (beta, beta_workspace) =
        make_project("artifact-scope-beta", "Beta project notes", "Only Beta owns this document.")?;
    let plan_workspace = root.join("artifact-scope-plan");
    std::fs::create_dir_all(plan_workspace.join(".goble"))?;
    let plan_document = plan_workspace.join(".goble").join("plan-delivery.md");
    std::fs::write(
        &plan_document,
        "# Release delivery plan\n\nDetailed delivery steps for the desktop release, written as a real Markdown plan document.\n\n## Steps\n\n1. Verify the build\n2. Ship the previews\n",
    )?;
    let plan_chat = desktop.create_chat("Plan workspace", None, None)?;
    desktop.set_chat_working_dir(&plan_chat, plan_workspace.to_str().expect("workspace"))?;
    {
        let store = desktop.store_clone();
        let now = chrono::Utc::now().to_rfc3339();
        store.insert_chat_message(
            "artifact-scope-planning-user",
            &plan_chat,
            "user",
            "write the detailed plan document",
            None,
            &now,
        )?;
        let calls = serde_json::json!([
            {
                "id": "artifact-scope-plan-1",
                "name": "update_plan",
                "arguments": {
                    "explanation": "Ship the scoped artifacts",
                    "plan": [
                        { "step": "Record ownership", "status": "completed" },
                        { "step": "Write the plan document", "status": "completed" },
                        { "step": "Verify the switch", "status": "in_progress" }
                    ]
                },
                "status": "finished"
            },
            {
                "id": "artifact-scope-plan-write",
                "name": "write_file",
                "arguments": { "path": plan_document.to_string_lossy() },
                "status": "finished"
            }
        ])
        .to_string();
        store.insert_chat_message(
            "artifact-scope-planning-assistant",
            &plan_chat,
            "assistant",
            "The detailed plan document is written.",
            Some(&calls),
            &now,
        )?;
    }

    state.composer_path = home.to_string_lossy().into_owned();
    state.conversations.push(
        ConversationEntry::new(
            alpha.clone(),
            "Alpha project report",
            "Scoped to the Alpha workspace.",
            "now",
        )
        .with_folder("Project Alpha"),
    );
    state.conversations.push(
        ConversationEntry::new(
            beta.clone(),
            "Beta project notes",
            "Scoped to the Beta workspace.",
            "now",
        )
        .with_folder("Project Beta"),
    );
    state.conversations.push(
        ConversationEntry::new(
            plan_chat.clone(),
            "Plan workspace",
            "A written plan document; the checklist call stays in chat.",
            "now",
        )
        .with_folder("Project Alpha"),
    );
    let bind = |state: &mut UiState, chat: &str, workspace: &Path| {
        state.selected_id = Some(chat.to_string());
        let pane = state.active_pane_id;
        let session = state.pane_sessions.entry(pane).or_default();
        session.conversation_id = chat.to_string();
        session.path = workspace.to_string_lossy().into_owned();
        state.refresh_messages(desktop);
    };
    // Both conversations are refreshed, so the shot proves the active one's
    // list excludes the sibling project's record (and the home's documents).
    bind(state, &alpha, &alpha_workspace);
    bind(state, &beta, &beta_workspace);
    match scene {
        "artifacts-scope-beta" => bind(state, &beta, &beta_workspace),
        "artifacts-scope-plan" => bind(state, &plan_chat, &plan_workspace),
        _ => bind(state, &alpha, &alpha_workspace),
    }
    // The end-of-turn card is the evidence in the "one artifact" shot, so that
    // scene keeps the side panel closed and the transcript at full width.
    if scene == "artifacts-scope-turn" {
        state.right_sidebar_open = false;
        return Ok(());
    }
    state.right_sidebar_open = true;
    state.side_tabs = vec![goble_app::state::SideTabKind::Overview];
    state.active_side_tab = 0;
    Ok(())
}

/// HK/HL: the live Overview fixture. Every conditional section gets real
/// content, with names long enough to prove the one-line ellipsis; the empty
/// variant leaves Workflows and Background Tasks out entirely.
fn seed_overview_showcase(state: &mut UiState, include_workflows: bool, include_tasks: bool) {
    state.right_sidebar_open = true;
    state.side_tabs = vec![goble_app::state::SideTabKind::Overview];
    state.active_side_tab = 0;
    state.global_search_focused = false;
    state.ensure_pane_controls();
    state.workflows = if include_workflows {
        vec![goble_app::ui::WorkflowEntry {
            id: "wf-overview-1".to_string(),
            name: "Nightly reliability digest and deployment gate".to_string(),
            description: "Reviewed incidents and release evidence.".to_string(),
            steps: Vec::new(),
            trigger: "manual".to_string(),
            enabled: true,
            created_at: "today".to_string(),
        }]
    } else {
        Vec::new()
    };
    let active = state.active_pane_id;
    {
        let runtime = state.pane_runtime.entry(active).or_default();
        runtime.sub_agents.insert(
            "overview-child-1".to_string(),
            goble_app::state::SubAgentRecord {
                parent_call_id: "call-overview".to_string(),
                row: goble_ui::SubAgentRow {
                    child_id: "overview-child-1".to_string(),
                    subagent_type: "reviewer".to_string(),
                    description:
                        "Audit the desktop Overview card geometry, rules and one-line labels"
                            .to_string(),
                    status: goble_ui::SubAgentRowStatus::Running,
                    activity: "reading chrome.rs".to_string(),
                    elapsed: std::time::Duration::from_secs(4),
                    turns: 1,
                    tool_calls: 2,
                    tokens: 300,
                    outcome: None,
                    background: true,
                },
            },
        );
        runtime.in_flight_tools.clear();
        if include_tasks {
            for (index, command) in [
                "Render the Overview with every live section, with very long artifact names and the one-line ellipsis",
                "Check the side panel artefacts, side questions and background tasks simultaneously with the desktop build",
            ]
            .into_iter()
            .enumerate()
            {
                let id = format!("overview-showcase-task-{index}");
                runtime.in_flight_tools.insert(
                    id.clone(),
                    goble_ui::ToolCall {
                        id,
                        name: "Shell".to_string(),
                        arguments: format!("{{\"command\":\"{command}\",\"run_in_background\":true}}"),
                        status: goble_core::harness::ToolCallStatus::Running,
                        result: None,
                        diff: None,
                        auto_approved_sensitive: false,
                    },
                );
            }
        }
    }
    {
        let side = state
            .pane_runtime
            .entry(goble_app::state::SIDE_AGENT_PANE_ID)
            .or_default();
        side.messages.clear();
        for question in [
            "How do I reconcile the desktop workspace state after a failed remote deployment while keeping the local draft intact?",
            "Which side questions and background tasks belong in the Overview when the panel is narrow?",
        ] {
            side.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::User,
                vec![goble_ui::ChatFragment::text(question)],
            ));
            side.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::Assistant,
                vec![goble_ui::ChatFragment::text("Here is the answer.")],
            ));
        }
    }
    state.selected_id = Some("overview-showcase-artifacts".to_string());
    state
        .pane_sessions
        .entry(active)
        .or_default()
        .conversation_id = "overview-showcase-artifacts".to_string();
    state.conversation_artifacts.insert(
        "overview-showcase-artifacts".to_string(),
        vec![
            goble_app::state::Artifact {
                path: "/tmp/overview/q4-reliability.md".to_string(),
                display_path: ".goble/q4-reliability.md".to_string(),
                workspace: String::new(),
                conversation_id: "overview-showcase-artifacts".to_string(),
                title: "Q4 reliability review: incident timelines, mitigation notes and the deployment gate checklist for the desktop redesign".to_string(),
                preview: "The long document name must stay on one line.".to_string(),
                created_at: "2026-12-01T10:00:00Z".to_string(),
                updated_at: "2026-12-01T10:30:00Z".to_string(),
                source: goble_app::state::ArtifactSource::Workspace,
                message_id: None,
            },
            goble_app::state::Artifact {
                path: "/tmp/overview/failover.md".to_string(),
                display_path: ".goble/failover.md".to_string(),
                workspace: String::new(),
                conversation_id: "overview-showcase-artifacts".to_string(),
                title: "Cross-region failover rehearsal — validation matrix for primary and secondary promotion, rollback boundaries and operator notes".to_string(),
                preview: "A second long document name.".to_string(),
                created_at: "2026-12-01T10:00:00Z".to_string(),
                updated_at: "2026-12-01T10:30:00Z".to_string(),
                source: goble_app::state::ArtifactSource::Workspace,
                message_id: None,
            },
        ],
    );
}

/// The row a model-popover preview hovers to open its nested flyout.
/// `composer-model-teamwork` hovers the footer's Agent teamwork row so its
/// side popover (with the On/Off switch) opens above Add model; the model-row
/// scenes hover a reasoning model for its Thinking effort flyout. Non-reasoning
/// rows return None (they must show no submenu).
fn composer_model_hover_row(name: &str) -> Option<&'static str> {
    match name {
        "composer-model-teamwork" | "composer-model-teamwork-off" => Some("Agent teamwork"),
        "composer-model-nested"
        | "composer-model-zorder"
        | "composer-model-anthropic"
        | "composer-model-side-panel"
        | "composer-model-side-panel-narrow" => Some("Claude Sonnet 4"),
        "composer-model-deepseek" => Some("DeepSeek Reasoner"),
        "composer-model-non-reasoning" => Some("Gemini 2.5 Pro"),
        _ => None,
    }
}

/// One provider scene for the ported harness previews: models/variants,
/// successful harness turn, and auth/install error, rendered dark + light.
fn harness_preview_setup(state: &mut UiState, id: &str, scene: &str) {
    use goble_desktop_service::ModelGroup;
    use goble_harness_types::HarnessModel;
    let (label, models, selected_model, selected_variant, reply, error): (
        &str,
        Vec<(&str, &str, Vec<&str>)>,
        &str,
        &str,
        &str,
        &str,
    ) = match id {
        "antigravity" => (
            "Antigravity",
            vec![
                ("gemini-4-hydrogen", "Gemini 4 Hydrogen", vec!["medium", "high"]),
                ("claude-sonnet-4-5", "Claude Sonnet 4.5", vec![]),
            ],
            "gemini-4-hydrogen",
            "high",
            "Antigravity harness ran **gemini-4-hydrogen** at **high** reasoning variant.\n\nThis reply came from the Antigravity harness, not an API fallback model.",
            "Antigravity CLI `agy` was not found. Install Antigravity and run `agy login` before sending a turn.",
        ),
        "claude" => (
            "Claude Code",
            vec![
                ("claude-opus-5-5", "Claude Opus 5.5", vec!["low", "medium", "high", "xhigh", "max"]),
                ("claude-sonnet-5-5", "Claude Sonnet 5.5", vec!["low", "medium", "high", "max"]),
            ],
            "claude-opus-5-5",
            "high",
            "Claude harness ran **claude-opus-5-5** at **high** effort.\n\nThis reply came from the Claude Code CLI harness, not an API fallback model.",
            "Claude CLI `claude` was not found. Install Claude Code and run `claude auth login` before sending a turn.",
        ),
        "codex" => (
            "Codex",
            vec![
                ("gpt-6-astra", "GPT-6 Astra", vec!["low", "medium", "high", "xhigh"]),
                ("gpt-5.5", "GPT-5.5", vec!["low", "medium", "high"]),
            ],
            "gpt-6-astra",
            "high",
            "Codex app-server ran **gpt-6-astra** at **high** reasoning effort through `thread/start` and `turn/start`.",
            "Codex CLI `codex` was not found. Install Codex CLI and run `codex login` before sending a turn.",
        ),
        "cursor" => (
            "Cursor",
            vec![
                ("composer-2", "Composer 2", vec!["low", "medium", "high", "max"]),
                ("auto", "Auto", vec!["low", "medium", "high", "max"]),
            ],
            "composer-2",
            "high",
            "Cursor harness ran **composer-2** at **high** reasoning variant through the Cursor CLI.",
            "Cursor CLI `cursor-agent` was not found. Install Cursor CLI and run `cursor-agent login` before sending a turn.",
        ),
        "grok" => (
            "Grok",
            vec![
                ("grok-4.5", "Grok 4.5", vec!["low", "medium", "high", "xhigh", "max"]),
                ("grok-code-fast", "Grok Code Fast", vec!["low", "medium", "high"]),
            ],
            "grok-4.5",
            "high",
            "Grok harness ran **grok-4.5** at **high** reasoning variant over ACP (`grok agent stdio`).",
            "Grok CLI `grok` was not found. Install Grok CLI and run `grok login` before sending a turn.",
        ),
        "kiro" => (
            "Kiro",
            vec![
                ("default", "Kiro default", vec![]),
                ("claude-sonnet-4.6", "Claude Sonnet 4.6", vec!["low", "medium", "high", "max"]),
            ],
            "claude-sonnet-4.6",
            "high",
            "Kiro harness ran **claude-sonnet-4.6** at **high** effort over ACP (`kiro-cli acp`).",
            "Kiro CLI `kiro-cli` was not found. Install Kiro CLI and run `kiro-cli login` before sending a turn.",
        ),
        "fx" => (
            "fx",
            vec![
                ("default", "Default (claude-sonnet-4.6)", vec!["auto", "low", "medium", "high", "xhigh", "max"]),
                ("gpt-5.6", "gpt-5.6", vec!["auto", "low", "medium", "high", "xhigh", "max"]),
            ],
            "default",
            "high",
            "fx harness ran **default** at **high** effort over ACP (`fx acp`).",
            "fx CLI `fx` was not found. Install fx and run `fx login` before sending a turn.",
        ),
        "opencode" => (
            "OpenCode",
            vec![
                ("openai/gpt-5", "GPT-5", vec!["low", "medium", "high"]),
                ("anthropic/claude-opus-5-5", "Claude Opus 5.5", vec!["low", "medium", "high", "max"]),
            ],
            "openai/gpt-5",
            "high",
            "OpenCode harness ran **openai/gpt-5** at **high** variant over ACP (`opencode acp`).",
            "OpenCode CLI `opencode` was not found. Install OpenCode and run `opencode auth login` before sending a turn.",
        ),
        "pi" => (
            "Pi",
            vec![
                ("anthropic/claude-opus-5-5", "Claude Opus 5.5", vec!["low", "medium", "high", "xhigh", "max"]),
                ("openai/gpt-5", "GPT-5", vec!["low", "medium", "high"]),
            ],
            "anthropic/claude-opus-5-5",
            "high",
            "Pi harness ran **anthropic/claude-opus-5-5** at **high** thinking level over RPC (`pi --mode rpc`).",
            "Pi CLI `pi` was not found. Install Pi and sign in with `pi` before sending a turn.",
        ),
        "acp-registry" => (
            "ACP Registry",
            vec![
                ("mock-model", "Mock Model", vec!["low", "medium", "high"]),
                ("mock-fast", "Mock Fast", vec!["low", "high"]),
            ],
            "mock-model",
            "high",
            "ACP Registry agent ran **mock-model** at **high** variant over the shared ACP adapter.",
            "ACP agent CLI `acp` was not found. Set `[harness.acp-registry] command` to an ACP agent executable before sending a turn.",
        ),
        _ => (
            "Muse Code",
            Vec::new(),
            "",
            "",
            "",
            "Muse Code requires the @muse-code/sdk MSP host, which is not available in this build. Use another harness model, or run Muse from its own CLI.",
        ),
    };
    let pane = state.active_pane_id;
    state.integrations.clear();
    let models: Vec<HarnessModel> = models
        .into_iter()
        .map(|(id, name, efforts)| {
            HarnessModel::new(id, name)
                .with_thinking(efforts.into_iter().map(str::to_string).collect())
                .with_harness_backed(true)
                .with_teamwork(false)
        })
        .collect();
    state.model_groups = vec![ModelGroup {
        harness: id.to_string(),
        label: label.to_string(),
        models,
    }];
    if !selected_model.is_empty() {
        state.selected_model = selected_model.to_string();
    }
    {
        let controls = state.pane_controls_mut(pane);
        if !selected_model.is_empty() {
            controls.model = selected_model.to_string();
        }
        controls.thinking = selected_variant.to_string();
        if scene == "models" {
            let mut tray = controls.model_tray_state.borrow_mut();
            tray.seeded = true;
            tray.pane = goble_ui::elements::ModelTrayPane::Root;
            tray.row = 0;
            tray.teamwork = false;
            *controls.model_menu_open.borrow_mut() = true;
            *controls.model_tray_open.borrow_mut() = true;
        }
    }
    let runtime = state.pane_runtime.entry(pane).or_default();
    if scene == "models" {
        state.composer_focused = true;
        return;
    }
    if scene == "turn" {
        let messages = vec![
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text(format!("Run the check with {label}."))],
            ),
            ChatMessage::from_markdown(ChatRole::Assistant, reply),
        ];
        runtime.messages = messages.clone().into();
        runtime.turn_error = None;
        state.chat_messages = messages.into();
    } else {
        let messages = vec![ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(format!("Run the check with {label}."))],
        )];
        runtime.messages = messages.clone().into();
        runtime.turn_error = Some(error.to_string());
        state.chat_messages = messages.into();
    }
}

/// Find the topbar side-tab chip carrying the label that starts with `prefix`.
/// The chip paints its label inside a clip rect that starts at the label and
/// ends one `TAB_PADDING_X` inside the chip's trailing edge, so the chip's pill
/// bounds can be reconstructed from that clip without duplicating the chip's
/// layout math in the preview.
fn topbar_tab_chip_rect(commands: &[RenderCommand], prefix: &str) -> Option<RectF> {
    let (label_index, _) =
        commands
            .iter()
            .enumerate()
            .find_map(|(index, command)| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if text.starts_with(prefix)
                    && origin.y < 44.0
                    && (*font_size - chrome::TAB_FONT_SIZE).abs() < 0.01 =>
                {
                    Some((index, *origin))
                }
                _ => None,
            })?;
    let clip = commands[..label_index]
        .iter()
        .rev()
        .find_map(|command| match command {
            RenderCommand::ClipRect(rect) => Some(*rect),
            _ => None,
        })?;
    let leading = chrome::TAB_PADDING_X + chrome::TAB_ICON_SIZE + chrome::TAB_GAP;
    let chip_left = clip.min_x() - leading;
    let chip_right = clip.max_x() + chrome::TAB_PADDING_X;
    let centre_y = clip.min_y() + clip.height() / 2.0;
    let chip_top = centre_y - chrome::TAB_CHIP_HEIGHT / 2.0;
    Some(rectf(
        chip_left,
        chip_top,
        chip_right - chip_left,
        chrome::TAB_CHIP_HEIGHT,
    ))
}

fn main() -> anyhow::Result<()> {
    // A private output root keeps another lane's concurrent preview run from
    // overwriting this one's PNGs in the shared /tmp/goble-work/out.
    let dir = PathBuf::from(
        std::env::var_os("GOBLE_PREVIEW_OUT").unwrap_or_else(|| "/tmp/goble-work/out".into()),
    );
    std::fs::create_dir_all(&dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let repo = tempfile::tempdir()?;
    // The settings file links read a real settings editor. The other scenes
    // render the settings sheet from its cached defaults, but a link preview
    // needs DesktopState to resolve the same `config.toml` the page names.
    let preview_config = repo.path().join("config.toml");
    std::fs::write(
        &preview_config,
        "[app]\nfriendly_name = \"Ada\"\ntelemetry = false\n\n[theme]\ndark = true\n",
    )?;
    // A deterministic git working tree for the split Review previews: one
    // committed file changed on disk, so the panel shows real git output.
    let review_repo = tempfile::tempdir()?;
    let repo_path = review_repo.path().to_path_buf();
    std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&repo_path)
        .status()?;
    std::process::Command::new("git")
        .args(["config", "user.email", "preview@goble.local"])
        .current_dir(&repo_path)
        .status()?;
    std::process::Command::new("git")
        .args(["config", "user.name", "Goble Preview"])
        .current_dir(&repo_path)
        .status()?;
    std::fs::create_dir_all(repo_path.join("src"))?;
    std::fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn build() -> usize {\n    1\n}\n\npub fn layout() {\n    // old\n}\n",
    )?;
    std::process::Command::new("git")
        .args(["add", "."])
        .current_dir(&repo_path)
        .status()?;
    std::process::Command::new("git")
        .args(["commit", "-qm", "seed"])
        .current_dir(&repo_path)
        .status()?;
    std::fs::write(
        repo_path.join("src/lib.rs"),
        "pub fn build() -> usize {\n    let panes = 2;\n    panes + 1\n}\n\npub fn layout() {\n    // new\n    render();\n}\n",
    )?;
    std::fs::write(repo_path.join("README.md"), "# Preview repo\n")?;
    // A second, smaller workspace for the file-tab tree and the recent-file
    // spotlight: six real files, so the spotlight has a "Show 2 more…" row and
    // the tree has both a nested directory and root files.
    let file_workspace = tempfile::tempdir()?;
    let file_root = file_workspace.path();
    std::fs::create_dir_all(file_root.join("src"))?;
    std::fs::create_dir_all(file_root.join("docs"))?;
    for (relative, body) in [
        ("src/main.rs", "fn main() {\n    println!(\"hello\");\n}\n"),
        ("src/app.rs", "pub struct App {\n    pub panes: usize,\n}\n"),
        ("src/layout.rs", "pub fn layout() {}\n"),
        (
            "README.md",
            "# File workspace\n\nA real preview directory.\n",
        ),
        (
            "Cargo.toml",
            "[package]\nname = \"preview\"\nversion = \"0.1.0\"\n",
        ),
        ("docs/design.md", "# Design notes\n"),
    ] {
        std::fs::write(file_root.join(relative), body)?;
    }
    // A filtered run is how the settings pass is regenerated without paying
    // for every unrelated scene: `GOBLE_PREVIEW_FILTER=settings cargo run …`.
    let filter = std::env::var("GOBLE_PREVIEW_FILTER")
        .ok()
        .filter(|filter| !filter.trim().is_empty());
    let mut harness_scenes: Vec<(&'static str, goble_ui::geometry::Vector2F, bool, SettingsCategory)> = Vec::new();
    for id in [
        "antigravity",
        "claude",
        "codex",
        "cursor",
        "grok",
        "kiro",
        "fx",
        "opencode",
        "pi",
        "acp-registry",
        "muse",
    ] {
        if id == "muse" {
            harness_scenes.push((
                Box::leak(format!("harness-{id}-error").into_boxed_str()),
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ));
            continue;
        }
        for scene in ["models", "turn", "error"] {
            harness_scenes.push((
                Box::leak(format!("harness-{id}-{scene}").into_boxed_str()),
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ));
        }
    }
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for (name, size, settings, page) in [
            (
                "shell-wide",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "shell-narrow",
                vec2f(760.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "panel-more",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "panel-more-split",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "panel-more-copy",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-popover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-menu-populated",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-menu-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-menu-empty-section",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-side-panel-rich",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-side-panel-expanded",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-side-panel-collapsed",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-side-panel-empty-workflows",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-parity",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-headers",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-panel",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-panel-resize",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-multi",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-overflow",
                vec2f(1200.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-active",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-rest",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-icons",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-add",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-long",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-long-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-long-right-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-narrow",
                vec2f(900.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-narrow-hover",
                vec2f(900.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-closeup-selected-long",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-closeup-hover-long",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-closeup-normal",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-closeup-short",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-closeup-add-normal",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-closeup-add-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-closeup-add-active",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-pill",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-edit",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-entry",
                vec2f(900.0, 700.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-typed",
                vec2f(900.0, 700.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-arrow-end",
                vec2f(900.0, 700.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-arrow-home",
                vec2f(900.0, 700.0),
                false,
                SettingsCategory::General,
            ),
            (
                "conversation-title-narrow",
                vec2f(760.0, 600.0),
                false,
                SettingsCategory::General,
            ),
            (
                "spotlight",
                vec2f(1182.0, 667.0),
                false,
                SettingsCategory::General,
            ),
            (
                "spotlight-scope",
                vec2f(1182.0, 667.0),
                false,
                SettingsCategory::General,
            ),
            (
                "spotlight-options",
                vec2f(1182.0, 667.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-files",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-file-tree",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-file-tree-collapsed",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "file-spotlight",
                vec2f(1182.0, 667.0),
                false,
                SettingsCategory::General,
            ),
            (
                "file-spotlight-expanded",
                vec2f(1182.0, 667.0),
                false,
                SettingsCategory::General,
            ),
            (
                "sidebar-no-files",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-question",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-question-empty",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-question-typing",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-question-floating-typing",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-origin",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-insert-chip",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-add-tab",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "files-explorer",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-task-output",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-agent",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-terminal",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-live",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-cards",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-cards-see-all",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "sidebar-collapsed",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "tool-inline",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tabs-reordered",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-panel-max",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-first",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-narrow",
                vec2f(820.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-open",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-chip",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-nested",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-deepseek",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-anthropic",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-non-reasoning",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-teamwork",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-teamwork-off",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-harness",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-harness-high",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-side-panel",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-side-panel-narrow",
                vec2f(900.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "antigravity-turn",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "antigravity-error",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-compact-normal",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-compact-narrow",
                vec2f(760.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-many",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-add-overlay",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-model-zorder",
                vec2f(1200.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-permissions-open",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "sidebar-no-conversations",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "sidebar-conversations",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "sidebar-conversations-menu",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-project-menu",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "composer-project-typed",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "chat-rail-empty",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "chat-rail-one",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "chat-rail-many",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "chat-scroll-rail-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "chat-no-model",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "chat-cards",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "question-answers",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "question-answered-real",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "table-basic",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "chat-tables",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-popover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-wide",
                vec2f(1920.0, 1080.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-narrow",
                vec2f(760.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-empty",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "customizations-empty",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "customizations-narrow",
                vec2f(760.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-split-rest",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-split-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-split-menu",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "settings-select-open",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::General,
            ),
            (
                "settings-wide",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::General,
            ),
            (
                "settings-execution",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::General,
            ),
            (
                "settings-application",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Agent,
            ),
            (
                "settings-notifications",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Updates,
            ),
            // HF: Environment directly above Models, About last, and the two
            // selected rows in dark+light (the outer theme loop provides both).
            (
                "settings-order-environment",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Secrets,
            ),
            (
                "settings-order-models",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Providers,
            ),
            // TODO 1067-1070: the Interface Layout cards in both selected
            // states (dark+light come from the outer theme loop).
            (
                "settings-interface-se",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::General,
            ),
            (
                "settings-interface-kw",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::General,
            ),
            (
                "settings-wide-appearance",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Appearance,
            ),
            (
                "settings-wide-appearance-palette",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Appearance,
            ),
            (
                "settings-wide-shortcuts",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Shortcuts,
            ),
            (
                "settings-browser",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Connectors,
            ),
            (
                "settings-browser-rules",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Connectors,
            ),
            // IE (1762-1764): a file link opened from Settings lands in the
            // side panel's file tab. The three scenes are no panel, an open
            // panel (with another tab already up), and an existing split that
            // must stay exactly as it is.
            (
                "settings-file-no-panel",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::General,
            ),
            (
                "settings-file-panel-open",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Advanced,
            ),
            (
                "settings-file-split",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::General,
            ),
            // A long page for the scroll evidence. Environment is the longest
            // page the rail still lists; Updates/Advanced are no longer rows.
            (
                "settings-long",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Secrets,
            ),
            (
                "settings-shortcuts-record",
                vec2f(1600.0, 1000.0),
                true,
                SettingsCategory::Shortcuts,
            ),
            (
                "search-groups",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "overview-sections-hidden",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "customize-sections",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "artifacts-overview",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "artifacts-scope-alpha",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "artifacts-scope-beta",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "artifacts-scope-turn",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "artifacts-scope-plan",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "file-code",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "file-binary",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "artifacts-open",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "artifacts-rail",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "new-conversation-hover",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "topbar-nav-back",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-automations",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "automations-empty",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-file-tab",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-browser",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "side-tab-new",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "settings-narrow",
                vec2f(700.0, 900.0),
                true,
                SettingsCategory::General,
            ),
            (
                "split-review",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "split-review-many",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "split-review-collapsed",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "split-review-narrow",
                vec2f(1200.0, 900.0),
                false,
                SettingsCategory::General,
            ),
            (
                "split-file-viewer",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "stacked-split",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "split-right",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "split-right-closed",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "more-split",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "floating-file",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "floating-file-left",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "floating-file-right",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
            (
                "floating-file-small",
                vec2f(1600.0, 1000.0),
                false,
                SettingsCategory::General,
            ),
        ]
        .into_iter()
        .chain(harness_scenes.iter().copied())
        {
            if let Some(only) = std::env::var_os("GOBLE_PREVIEW_SCENES") {
                let only = only.to_string_lossy();
                if !only.split(',').any(|scene| scene == name) {
                    continue;
                }
            }
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(repo.path())?,
            ));
            if name.starts_with("settings-file-") {
                desktop.set_config_path(preview_config.clone());
            }
            let view = RootView::new(&app, &desktop, None);
            let state = view.state_rc();
            {
                let mut s = state.borrow_mut();
                seed(&mut s, &desktop);
                s.settings_overlay_open = settings;
                s.settings.page = page;
                s.settings_overlay_wide = size.x >= 900.0;
                if let Some(rest) = name.strip_prefix("harness-") {
                    if let Some((id, scene)) = rest.rsplit_once('-') {
                        harness_preview_setup(&mut s, id, scene);
                    }
                }
                if name == "settings-interface-kw" {
                    s.settings.interface_layout =
                        goble_app::ui::settings::state::InterfaceLayout::KnowledgeWork;
                }
                if name.starts_with("split-") {
                    // Q/O: Review is a tab in panel 2; the main pane keeps its
                    // chat (or a file viewer), and the panel shows exactly one
                    // file rail plus the diff.
                    s.right_sidebar_open = true;
                    s.side_split_ratio = if name.ends_with("narrow") { 0.58 } else { 0.52 };
                    s.side_tabs = vec![goble_app::state::SideTabKind::Review];
                    s.active_side_tab = 0;
                    let pane = s.active_pane_id;
                    if name.contains("many") || name.contains("collapsed") {
                        for index in 0..12 {
                            let path = repo_path.join(format!("src/generated_{index}.rs"));
                            std::fs::write(
                                &path,
                                format!("pub fn generated_{index}() -> usize {{ {index} }}\n"),
                            )?;
                            let _ = std::process::Command::new("git")
                                .arg("-C")
                                .arg(&repo_path)
                                .args(["add", "src"])
                                .status();
                        }
                    }
                    let root = repo_path.to_string_lossy().to_string();
                    s.pane_sessions.entry(pane).or_default().path = root.clone();
                    s.side_review = Some((pane, root));
                    s.select_diff_file(pane, None);
                    if name.contains("collapsed") {
                        *s.pane_controls_mut(pane).diff_sidebar.borrow_mut() = false;
                    }
                    if !name.ends_with("narrow") {
                        // The reference's wrapped inline diff.
                        s.toggle_diff_wrap(pane);
                    }
                    if name == "split-file-viewer" {
                        let file = repo_path.join("src/lib.rs");
                        let file = file.to_string_lossy().to_string();
                        let _ = s.spaces[0].set_leaf_kind(
                            pane,
                            goble_app::state::PaneKind::File { path: file.clone() },
                        );
                        s.attach_pane_file(pane, file);
                    }
                }
                if name == "stacked-split" {
                    let space_index = s.active_space;
                    let pane = s.active_pane_id;
                    let mut next = s.next_pane_id;
                    if let Some(space) = s.spaces.get_mut(space_index) {
                        if let Some(second) = space.split_with_kind(
                            pane,
                            goble_app::ui::SplitDir::Vertical,
                            &mut next,
                            goble_app::state::PaneKind::Chat,
                        ) {
                            s.next_pane_id = next;
                            s.conversations.push(ConversationEntry::new(
                                "stacked-2",
                                "Lower pane",
                                "Work in the stacked secondary pane.",
                                "now",
                            ));
                            s.pane_sessions.entry(second).or_default().conversation_id =
                                "stacked-2".to_string();
                            s.pane_runtime.entry(second).or_default().messages = vec![
                                ChatMessage::new(
                                    ChatRole::User,
                                    vec![ChatFragment::text("Show the lower pane.")],
                                ),
                                ChatMessage::from_markdown(
                                    ChatRole::Assistant,
                                    "The stacked pane is an agent conversation, not a terminal.\n",
                                ),
                            ].into();
                        }
                    }
                }
                if name == "split-right" || name == "split-right-closed" || name == "more-split" {
                    // The state More → Split right leaves: the side panel is
                    // replaced by a second agent chat pane, both flush on the
                    // 1 px seam. The main terminal pane is gone.
                    let space_index = s.active_space;
                    let pane = s.active_pane_id;
                    let mut next = s.next_pane_id;
                    let second = s.spaces.get_mut(space_index).and_then(|space| {
                        space.split_with_kind(
                            pane,
                            goble_app::ui::SplitDir::Horizontal,
                            &mut next,
                            goble_app::state::PaneKind::Chat,
                        )
                    });
                    if let Some(second) = second {
                        s.next_pane_id = next;
                        s.right_sidebar_open = false;
                        s.side_panel_maximized = false;
                        s.side_panel_anim = None;
                        s.conversations.push(ConversationEntry::new(
                            "split-right-2",
                            "Parallel investigation",
                            "Compare the two pane layouts.",
                            "now",
                        ));
                        s.pane_sessions.entry(second).or_default().conversation_id =
                            "split-right-2".to_string();
                        s.pane_runtime.entry(second).or_default().messages = vec![
                            ChatMessage::new(
                                ChatRole::User,
                                vec![ChatFragment::text(
                                    "Keep this topic in the secondary pane.",
                                )],
                            ),
                            ChatMessage::from_markdown(
                                ChatRole::Assistant,
                                "Working beside the first pane.\n\n- The panes meet on one 1 px seam\n- Each pane owns its topbar X\n",
                            ),
                        ].into();
                        if name == "split-right" || name == "more-split" {
                            s.focus_pane(second);
                            s.selected_id = Some("split-right-2".to_string());
                        } else {
                            s.close_pane(second, None);
                            s.focus_pane(pane);
                            s.selected_id = Some("spot-1".to_string());
                        }
                    }
                }
                if name == "floating-file-right" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Overview];
                    s.active_side_tab = 0;
                }
                if name.starts_with("floating-file") {
                    let file = repo_path.join("src/lib.rs");
                    let file = file.to_string_lossy().to_string();
                    if s.open_file_in_floating(file, None) {
                        let id = s.active_pane_id;
                        let rect = if name == "floating-file-small" {
                            goble_app::ui::PaneRect::new(0.18, 0.22, 0.34, 0.38)
                        } else if name == "floating-file-left" {
                            goble_app::ui::PaneRect::new(0.01, 0.14, 0.34, 0.58)
                        } else if name == "floating-file-right" {
                            goble_app::ui::PaneRect::new(0.63, 0.14, 0.34, 0.58)
                        } else {
                            goble_app::ui::PaneRect::new(0.16, 0.18, 0.46, 0.50)
                        };
                        let space_index = s.active_space;
                        if let Some(space) = s.spaces.get_mut(space_index) {
                            space.set_floating_rect(id, rect);
                        }
                    }
                }
                if name == "side-panel" {
                    // Empty panel: the Start surface, no chip, with "+".
                    s.right_sidebar_open = true;
                    s.side_tabs = Vec::new();
                    s.active_side_tab = 0;
                }
                if name == "side-panel-resize" {
                    // Mid-drag: a wider side panel and the hairline boundary
                    // between the two flat panels.
                    s.right_sidebar_open = true;
                    s.side_split_ratio = 0.62;
                    s.side_split_dragging = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::Terminal,
                    ];
                    s.active_side_tab = 1;
                    let pane = s.active_pane_id;
                    s.terminal.borrow_mut().sessions.insert(
                        pane,
                        goble_app::terminal::TerminalSession::preview_screen(
                            "user@goble ~ % cargo test -p goble-app --lib\r\n   Compiling goble-app\r\nuser@goble ~ % ",
                        ),
                    );
                }
                if name == "side-tabs-multi" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::Terminal,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Files,
                    ];
                    s.active_side_tab = 1;
                    let pane = s.active_pane_id;
                    s.terminal.borrow_mut().sessions.insert(
                        pane,
                        goble_app::terminal::TerminalSession::preview_screen(
                            "user@goble ~ % git status\r\nOn branch feat/desktop-redesign\r\nnothing to commit\r\nuser@goble ~ % ",
                        ),
                    );
                }
                if name == "side-tabs-active" {
                    // The panel after a real switch: four chips, the third
                    // selected, so the active chip state is in the shot.
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Terminal,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Files,
                        goble_app::state::SideTabKind::Review,
                    ];
                    s.active_side_tab = 2;
                }
                if name == "side-tabs-overflow" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Terminal,
                        goble_app::state::SideTabKind::Files,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Terminal,
                        goble_app::state::SideTabKind::Files,
                        goble_app::state::SideTabKind::Agent,
                    ];
                    s.active_side_tab = 2;
                    let pane = s.active_pane_id;
                    s.terminal.borrow_mut().sessions.insert(
                        pane,
                        goble_app::terminal::TerminalSession::preview_screen(
                            "user@goble ~ % git status\r\nOn branch feat/desktop-redesign\r\nnothing to commit\r\nuser@goble ~ % ",
                        ),
                    );
                }
                if name.starts_with("conversation-title") {
                    s.selected_id = Some("spot-1".to_string());
                    // The new editor scenes need a title wider than the box so
                    // the entry/scroll evidence is visible in the crop.
                    if name != "conversation-title-pill"
                        && name != "conversation-title-hover"
                        && name != "conversation-title-edit"
                    {
                        if let Some(entry) = s
                            .conversations
                            .iter_mut()
                            .find(|entry| entry.id == "spot-1")
                        {
                            entry.name = "Logic Pro MCP Control and Deep House Production Session with Arrangement Notes".to_string();
                        }
                    }
                    if name != "conversation-title-pill" && name != "conversation-title-hover" {
                        s.begin_inline_rename("spot-1");
                    }
                }
                if name.starts_with("spotlight") {
                    // The reference has exactly two conversations in the
                    // spotlight fixture; the shared seed carries a third plus
                    // an archived row, so trim the preview data to match the
                    // shot while leaving every other scene untouched.
                    s.conversations
                        .retain(|entry| entry.id == "spot-1" || entry.id == "spot-2");
                    s.spotlight.open = true;
                    // The reference menus were opened from the scope pill /
                    // options button, which leaves the query line unfocused;
                    // the caret is not in the shot.
                    s.spotlight.focused =
                        !(name == "spotlight-scope" || name == "spotlight-options");
                    if name == "spotlight-scope" {
                        *s.spotlight.scope_menu_open.borrow_mut() = true;
                    }
                    if name == "spotlight-options" {
                        *s.spotlight.options_menu_open.borrow_mut() = true;
                    }
                }
                if matches!(
                    name,
                    "side-tabs-long"
                        | "side-tabs-long-hover"
                        | "side-tabs-long-right-hover"
                        | "side-tabs-narrow"
                        | "side-tabs-narrow-hover"
                        | "side-tabs-closeup-selected-long"
                        | "side-tabs-closeup-hover-long"
                        | "side-tabs-closeup-normal"
                ) {
                    s.right_sidebar_open = true;
                    s.browser_meta.borrow_mut().title =
                        "Quarterly reliability review and failover rehearsal notes for the desktop redesign"
                            .to_string();
                    *s.browser_url.borrow_mut() =
                        "https://example.com/quarterly-reliability-review".to_string();
                    s.side_file_tab = Some(
                        "/Users/ada/projects/goble/src/very_long_component_file_name_for_side_panel_tab.tsx"
                            .to_string(),
                    );
                    if name.starts_with("side-tabs-narrow") {
                        // The minimum-width side panel: a long title's chip is
                        // capped and clipped, and the strip scrolls its many
                        // tabs behind the pinned +.
                        s.side_split_ratio = 0.38;
                        s.side_tabs = vec![
                            goble_app::state::SideTabKind::Terminal,
                            goble_app::state::SideTabKind::Agent,
                            goble_app::state::SideTabKind::Files,
                            goble_app::state::SideTabKind::Browser,
                            goble_app::state::SideTabKind::FileTab,
                            goble_app::state::SideTabKind::Review,
                        ];
                        s.active_side_tab = 3;
                    } else {
                        s.side_tabs = vec![
                            goble_app::state::SideTabKind::Browser,
                            goble_app::state::SideTabKind::Agent,
                            goble_app::state::SideTabKind::FileTab,
                        ];
                        s.active_side_tab = 0;
                    }
                }
                if name == "side-tabs-closeup-short" {
                    s.right_sidebar_open = true;
                    s.browser_meta.borrow_mut().title = "Plan".to_string();
                    *s.browser_url.borrow_mut() = "https://example.com/plan".to_string();
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Browser,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Files,
                    ];
                    s.active_side_tab = 0;
                }
                if name.starts_with("side-tabs-closeup-add-") {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Terminal,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Files,
                    ];
                    s.active_side_tab = 0;
                    if name == "side-tabs-closeup-add-active" {
                        s.side_tabs.push(goble_app::state::SideTabKind::NewTab);
                        s.active_side_tab = s.side_tabs.len() - 1;
                    }
                }
                if name == "side-tabs-reordered" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Files,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Terminal,
                    ];
                    s.active_side_tab = 0;
                }
                if matches!(
                    name,
                    "side-tabs-rest" | "side-tabs-hover" | "side-tabs-icons" | "side-tabs-add"
                ) {
                    s.right_sidebar_open = true;
                    s.side_tabs = if name == "side-tabs-icons" {
                        // One chip per real kind, so every leading glyph is in
                        // the shot: Side Question, Files, Terminal, Task output,
                        // Review and Browser.
                        s.side_split_ratio = 0.55;
                        vec![
                            goble_app::state::SideTabKind::Terminal,
                            goble_app::state::SideTabKind::Agent,
                            goble_app::state::SideTabKind::Files,
                            goble_app::state::SideTabKind::TaskOutput,
                            goble_app::state::SideTabKind::Review,
                            goble_app::state::SideTabKind::Browser,
                        ]
                    } else {
                        vec![
                            goble_app::state::SideTabKind::Terminal,
                            goble_app::state::SideTabKind::Agent,
                            goble_app::state::SideTabKind::Files,
                        ]
                    };
                    // The rest frame selects Side Question, so its resting
                    // pill is measurable against the same chip's hover pill.
                    s.active_side_tab = usize::from(name == "side-tabs-rest");
                    if name == "side-tabs-add" {
                        *s.side_tab_add_menu_open.borrow_mut() = true;
                    }
                }
                if name == "side-files" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Files];
                    s.active_side_tab = 0;
                    s.side_file = Some(repo_path.join("src/lib.rs").to_string_lossy().to_string());
                }
                if name == "side-file-tree" || name == "side-file-tree-collapsed" {
                    // 848: a file opened from the Review rail/diff lands in the
                    // dedicated file tab with the workspace tree beside it.
                    s.right_sidebar_open = true;
                    s.side_split_ratio = 0.54;
                    s.set_active_pane_path(file_root.to_string_lossy().to_string());
                    s.open_file_tab(file_root.join("src/main.rs").to_string_lossy().to_string());
                    *s.side_file_tree_width.borrow_mut() = 232.0;
                    s.side_file_tree_open = name == "side-file-tree";
                }
                if name == "file-spotlight" || name == "file-spotlight-expanded" {
                    // 849–851: the launcher opens the real recent-file list,
                    // not a tree. The workspace has six files, so the folded
                    // list draws four rows and the muted "Show 2 more…".
                    s.set_active_pane_path(file_root.to_string_lossy().to_string());
                    s.open_file_spotlight();
                    s.file_spotlight_expanded = name.ends_with("expanded");
                    s.file_spotlight_selected = 0;
                }
                if name == "sidebar-no-files" {
                    s.right_sidebar_open = false;
                    s.sidebar_visible = true;
                }
                if name == "side-agent"
                    || name == "side-question"
                    || name == "side-question-empty"
                    || name == "side-origin"
                    || name == "side-insert-chip"
                {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Terminal,
                    ];
                    s.active_side_tab = 1;
                    s.ensure_pane_controls();
                    // The Side Question composer owns the keyboard while its
                    // tab is open; keep that focused frame in the previews.
                    s.side_composer_focused = true;
                    s.composer_focused = false;
                    if name != "side-question-empty" {
                        s.pane_sessions
                            .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                            .or_default()
                            .draft = "Why did the wrap fix drop spaces?".to_string();
                        s.pane_runtime
                            .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                            .or_default()
                            .messages = vec![
                            ChatMessage::new(
                                ChatRole::User,
                                vec![ChatFragment::text("What changed in the diff panel?")],
                            ),
                            ChatMessage::from_markdown(
                                ChatRole::Assistant,
                                "The wrapped runs now come from source prefixes, so the \
                                     highlighted rows concatenate back to the source exactly.",
                            ),
                        ].into();
                        if name == "side-origin" || name == "side-insert-chip" {
                            let pane = s.active_pane_id;
                            s.pane_sessions.entry(pane).or_default().conversation_id =
                                "preview-main".to_string();
                            s.side_question_origin = Some(goble_app::state::SideQuestionOrigin {
                                conversation_id: "preview-main".to_string(),
                                message_id: "preview-main-turn".to_string(),
                                text: "poti sterge podul. Deci ai cum sa il stergi?".to_string(),
                            });
                            s.pane_runtime.entry(goble_app::state::SIDE_AGENT_PANE_ID).or_default().messages =
                                vec![
                                    ChatMessage::new(
                                        ChatRole::User,
                                        vec![ChatFragment::text(
                                            "cat dureaza ppo si generarea videoclipului?",
                                        )],
                                    )
                                    .with_identity("preview-side-q", 11),
                                    ChatMessage::from_markdown(
                                        ChatRole::Assistant,
                                        "PPO durează câteva minute; randarea videoclipului depinde de rezoluție.",
                                    )
                                    .with_identity("preview-side-a", 12),
                                ].into();
                        }
                        if name == "side-insert-chip" {
                            s.side_inserts.insert(
                                "preview-main".to_string(),
                                goble_app::state::SideInsert {
                                    conversation_id: "preview-main".to_string(),
                                    title: "Durata PPO Și Generare Video".to_string(),
                                    detail: "Analyzed train_v4_pipelin…".to_string(),
                                    prompt: "cat dureaza ppo si generarea videoclipului?"
                                        .to_string(),
                                },
                            );
                        }
                    }
                }
                if name == "side-question-typing" {
                    // LJ: the Side Question composer with the representative
                    // string from the dropped-key regression: the previously
                    // missing `e`, shifted symbols, punctuation, spaces and
                    // Unicode all land in the focused draft.
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Terminal,
                    ];
                    s.active_side_tab = 1;
                    s.ensure_pane_controls();
                    let draft = "e abcdefghijklmnopqrstuvwxyz ABC! @#$%^&*() ~ éñç 中文 ✓ ´e";
                    s.pane_sessions
                        .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                        .or_default()
                        .draft = draft.to_string();
                    *s.pane_controls_mut(goble_app::state::SIDE_AGENT_PANE_ID)
                        .caret
                        .borrow_mut() = draft.chars().count();
                    s.side_composer_focused = true;
                    s.composer_focused = false;
                    s.pane_runtime
                        .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                        .or_default()
                        .messages = vec![
                        ChatMessage::new(
                            ChatRole::User,
                            vec![ChatFragment::text("What changed in the diff panel?")],
                        ),
                        ChatMessage::from_markdown(
                            ChatRole::Assistant,
                            "The wrapped runs now come from source prefixes, so the \
                             highlighted rows concatenate back to the source exactly.",
                        ),
                    ].into();
                }
                if name == "side-question-floating-typing" {
                    // LJ: the fullscreen panel's floating side composer over a
                    // real file, focused with the same representative text and
                    // its shared caret at the end (not reset to zero).
                    s.right_sidebar_open = true;
                    s.side_panel_maximized = true;
                    s.set_active_pane_path(file_root.to_string_lossy().to_string());
                    s.side_tabs = vec![goble_app::state::SideTabKind::Files];
                    s.active_side_tab = 0;
                    s.side_file = Some(file_root.join("src/main.rs").to_string_lossy().to_string());
                    s.ensure_pane_controls();
                    let draft = "e abc ABC! @#$%^&*() ~ éñç 中文 ✓ ´e";
                    s.pane_sessions
                        .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                        .or_default()
                        .draft = draft.to_string();
                    *s.pane_controls_mut(goble_app::state::SIDE_AGENT_PANE_ID)
                        .caret
                        .borrow_mut() = draft.chars().count();
                    s.side_composer_focused = true;
                    s.composer_focused = false;
                }
                if name == "side-terminal" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::Terminal,
                    ];
                    s.active_side_tab = 1;
                    let pane = s.active_pane_id;
                    s.terminal.borrow_mut().sessions.insert(
                        pane,
                        goble_app::terminal::TerminalSession::preview_screen(
                            "user@goble ~ % git status\r\nOn branch feat/desktop-redesign\r\nnothing to commit\r\nuser@goble ~ % ",
                        ),
                    );
                }
                if name == "composer-narrow" {
                    s.right_sidebar_open = true;
                    s.side_split_ratio = 0.48;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Overview];
                    s.active_side_tab = 0;
                }
                if name.starts_with("composer-model-") {
                    use goble_desktop_service::ModelGroup;
                    use goble_harness_types::HarnessModel;
                    let anthropic_levels = goble_core::llm::reasoning_levels(
                        "anthropic",
                        "claude-sonnet-4-20250514",
                    );
                    let openai_levels = goble_core::llm::reasoning_levels("openai", "gpt-5");
                    let deepseek_levels = goble_core::llm::reasoning_levels(
                        "deepseek",
                        "deepseek-reasoner",
                    );
                    let mut groups = vec![
                        ModelGroup {
                            harness: "anthropic".to_string(),
                            label: "Anthropic".to_string(),
                            models: vec![
                                HarnessModel::new("claude-opus-4", "Claude Opus 4")
                                    .with_thinking(anthropic_levels.clone()),
                                HarnessModel::new("claude-sonnet-4", "Claude Sonnet 4")
                                    .with_thinking(anthropic_levels.clone()),
                            ],
                        },
                        ModelGroup {
                            harness: "openai".to_string(),
                            label: "OpenAI".to_string(),
                            models: vec![HarnessModel::new("gpt-5", "GPT-5")
                                .with_thinking(openai_levels)],
                        },
                        ModelGroup {
                            harness: "google".to_string(),
                            label: "Google".to_string(),
                            models: vec![
                                HarnessModel::new("gemini-2.5-pro", "Gemini 2.5 Pro")
                                    .with_teamwork(false),
                            ],
                        },
                        ModelGroup {
                            harness: "deepseek".to_string(),
                            label: "DeepSeek".to_string(),
                            models: vec![
                                HarnessModel::new("deepseek-reasoner", "DeepSeek Reasoner")
                                    .with_thinking(deepseek_levels),
                                HarnessModel::new("deepseek-chat", "DeepSeek Chat")
                                    .with_teamwork(false),
                            ],
                        },
                        ModelGroup {
                            harness: "acme".to_string(),
                            label: "Acme (custom)".to_string(),
                            models: vec![HarnessModel::new("acme-1", "Acme-1")
                                .with_teamwork(false)],
                        },
                        ModelGroup {
                            harness: "antigravity".to_string(),
                            label: "Antigravity".to_string(),
                            models: vec![
                                HarnessModel::new("gemini-4-hydrogen", "Gemini 4 Hydrogen")
                                    .with_thinking(vec![
                                        "medium".to_string(),
                                        "high".to_string(),
                                    ])
                                    .with_harness_backed(true)
                                    .with_teamwork(false),
                                HarnessModel::new("claude-sonnet-4-5", "Claude Sonnet 4.5")
                                    .with_harness_backed(true)
                                    .with_teamwork(false),
                            ],
                        },
                    ];
                    if name == "composer-model-many" {
                        groups.push(ModelGroup {
                            harness: "openrouter".to_string(),
                            label: "OpenRouter".to_string(),
                            models: (1..=28)
                                .map(|index| {
                                    HarnessModel::new(
                                        format!("openrouter-model-{index:02}"),
                                        format!("OpenRouter Model {index:02}"),
                                    )
                                    .with_teamwork(false)
                                })
                                .collect(),
                        });
                    }
                    if name.starts_with("composer-model-harness") {
                        // Keep the Antigravity group visible in the open picker:
                        // this scene's point is its inline variant rows and the
                        // current selection label, not a long mixed catalogue
                        // that scrolls the group out of the clamped popover.
                        groups.retain(|group| group.harness == "antigravity");
                    }
                    s.model_groups = groups;
                    // These composer scenes inject their own model catalog
                    // (including the harness-backed Antigravity group), so a
                    // background CLI probe cannot replace it mid-scene.
                    s.integrations.clear();
                    s.llm_credential_source = Some("environment".to_string());
                    let pane = s.active_pane_id;
                    let harness_scene = name.starts_with("composer-model-harness");
                    let selected_model = if harness_scene {
                        "gemini-4-hydrogen"
                    } else {
                        "claude-sonnet-4"
                    };
                    s.selected_model = selected_model.to_string();
                    let teammate_on = name == "composer-model-teamwork";
                    s.agent_teamwork = teammate_on;
                    let level = if name == "composer-model-harness-high" {
                        "high".to_string()
                    } else if harness_scene {
                        "medium".to_string()
                    } else {
                        "high".to_string()
                    };
                    let side_scene = name.starts_with("composer-model-side-panel");
                    if side_scene {
                        // The side panel's own Agent tab (Side Question) draws
                        // the same production composer/tray: open the picker
                        // on the side-pane controls and hover a reasoning row
                        // to verify the nested Thinking effort flyout there.
                        s.right_sidebar_open = true;
                        s.side_split_ratio = if name.ends_with("narrow") { 0.48 } else { 0.36 };
                        s.side_tabs = vec![
                            goble_app::state::SideTabKind::Overview,
                            goble_app::state::SideTabKind::Agent,
                            goble_app::state::SideTabKind::Terminal,
                        ];
                        s.active_side_tab = 1;
                        s.ensure_pane_controls();
                        s.side_composer_focused = true;
                        s.composer_focused = false;
                        s.pane_sessions
                            .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                            .or_default()
                            .draft = "Check the side panel picker.".to_string();
                    }
                    let target_pane = if side_scene {
                        goble_app::state::SIDE_AGENT_PANE_ID
                    } else {
                        pane
                    };
                    if side_scene {
                        let background = s.pane_controls_mut(pane);
                        background.model = selected_model.to_string();
                        background.thinking = level.clone();
                    }
                    let controls = s.pane_controls_mut(target_pane);
                    controls.model = selected_model.to_string();
                    controls.thinking = level;
                    {
                        let mut tray = controls.model_tray_state.borrow_mut();
                        tray.seeded = true;
                        tray.pane = goble_ui::elements::ModelTrayPane::Root;
                        tray.row = if name == "composer-model-harness-high" {
                            1
                        } else if harness_scene {
                            0
                        } else {
                            1
                        };
                        tray.teamwork = teammate_on;
                    }
                    let click_open = name != "composer-model-chip";
                    *controls.model_menu_open.borrow_mut() = click_open;
                    *controls.model_tray_open.borrow_mut() = click_open;
                }
                if name == "composer-model-zorder" {
                    // Overlap the model chain with the sidebar, a wide side
                    // panel and the queued-messages card: the popover and its
                    // nested submenu must still draw above all of them.
                    s.right_sidebar_open = true;
                    s.side_split_ratio = 0.30;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Overview];
                    s.active_side_tab = 0;
                    let pane = s.active_pane_id;
                    s.pane_runtime.entry(pane).or_default().queued_prompts = vec![
                        "Follow up after this turn".to_string(),
                        "Check the nested Thinking effort menu".to_string(),
                    ];
                }
                if name == "composer-permissions-open" {
                    let pane = s.active_pane_id;
                    *s.pane_controls_mut(pane).approval_menu_open.borrow_mut() = true;
                }
                if name == "settings-shortcuts-record" {
                    s.settings.shortcuts_recording = Some("Command palette".to_string());
                    s.settings.shortcuts_recorded = vec!["⌘".to_string(), "K".to_string()];
                }
                if name == "automations-empty"
                    || name == "automations-split-hover"
                    || name == "automations-split-menu"
                {
                    s.automations_open = true;
                    s.right_sidebar_open = false;
                    s.crons.clear();
                }
                if name == "customizations-empty" || name == "customizations-narrow" {
                    // The real state path: open the page and close the other
                    // full surfaces, so the shot is the click's steady state.
                    s.open_customizations();
                }
                if name == "topbar-nav-back" {
                    s.nav_back.push("previous-conversation".to_string());
                    s.nav_forward.clear();
                }
                if name == "file-code" {
                    let src = repo_path.join("src");
                    std::fs::create_dir_all(&src)?;
                    let file = src.join("main.rs");
                    std::fs::write(
                        &file,
                        "fn main() {\n    println!(\"hello from the real code viewer\");\n}\n",
                    )?;
                    let file = file.to_string_lossy().to_string();
                    s.right_sidebar_open = true;
                    s.open_artifact(file.clone());
                    s.side_file_formatted = false;
                }
                if name == "file-binary" {
                    let file = repo_path.join("data.bin");
                    std::fs::write(&file, [0u8, 159, 146, 150, 0, 255, 1, 2, 3])?;
                    let file = file.to_string_lossy().to_string();
                    s.right_sidebar_open = true;
                    s.open_artifact(file);
                    s.side_file_formatted = false;
                }
                if name == "artifacts-open" {
                    let docs = repo_path.join(".goble");
                    std::fs::create_dir_all(&docs)?;
                    // A normal workspace Markdown file that must NOT be listed.
                    std::fs::write(repo_path.join("notes.md"), "# Project notes\n")?;
                    let file = docs.join("report.md");
                    std::fs::write(
                        &file,
                        "# PPO training report\n\n## Results\n\n- Reward rose 32%\n- KL stayed under target\n\n```bash\ncargo test -p goble-core\n```\n\n| run | reward |\n| --- | --- |\n| 1 | 0.42 |\n| 2 | 0.55 |\n",
                    )?;
                    let file = file.to_string_lossy().to_string();
                    s.right_sidebar_open = true;
                    if let Some(conversation) = s.selected_id.clone() {
                        s.conversation_artifacts.insert(
                            conversation.clone(),
                            vec![goble_app::state::Artifact {
                                path: file.clone(),
                                display_path: ".goble/report.md".to_string(),
                                workspace: String::new(),
                                conversation_id: conversation,
                                title: "PPO training report".to_string(),
                                preview: "Reward rose 32% and KL stayed under target.".to_string(),
                                created_at: "2026-12-01T10:00:00Z".to_string(),
                                updated_at: "2026-12-01T10:30:00Z".to_string(),
                                source: goble_app::state::ArtifactSource::Workspace,
                                message_id: None,
                            }],
                        );
                    }
                    s.open_artifact(file);
                }
                goble_app::ui::chrome::set_overview_customize_menu_open(
                    name == "customize-sections",
                );
                if name == "customize-sections" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Overview];
                    s.active_side_tab = 0;
                    s.overview_hidden_sections.insert("Artifacts".to_string());
                    s.overview_hidden_sections.insert("Links".to_string());
                }
                if name.starts_with("artifacts-scope-") {
                    seed_artifact_scope(&mut s, &desktop, repo.path(), name)?;
                }
                if name == "artifacts-overview"
                    || name == "artifacts-rail"
                    || name == "overview-sections-hidden"
                {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![if name == "artifacts-rail" {
                        goble_app::state::SideTabKind::TaskOutput
                    } else {
                        goble_app::state::SideTabKind::Overview
                    }];
                    s.active_side_tab = 0;
                    if let Some(conversation) = s.selected_id.clone() {
                        let goble_dir = repo_path.join(".goble");
                        std::fs::create_dir_all(&goble_dir)?;
                        // A normal workspace document that must NOT appear.
                        std::fs::write(repo_path.join("notes.md"), "# Project notes\n")?;
                        let titles = [
                            "PPO training report",
                            "CARLA evaluation notes",
                            "Deployment checklist",
                            "Reward ablation",
                            "Dataset audit",
                        ];
                        let records = titles
                            .iter()
                            .enumerate()
                            .map(|(index, title)| {
                                let path = goble_dir.join(format!("{index}.md"));
                                std::fs::write(&path, format!("# {title}\n")).expect("seed doc");
                                goble_app::state::Artifact {
                                    path: path.to_string_lossy().to_string(),
                                    display_path: format!(".goble/{index}.md"),
                                    workspace: String::new(),
                                    conversation_id: conversation.clone(),
                                    title: (*title).to_string(),
                                    preview: format!("Preview for {title}."),
                                    created_at: "2026-12-01T10:00:00Z".to_string(),
                                    updated_at: format!("2026-12-01T10:3{index}:00Z"),
                                    source: goble_app::state::ArtifactSource::Workspace,
                                    message_id: None,
                                }
                            })
                            .collect();
                        s.conversation_artifacts.insert(conversation, records);
                    }
                    if name == "search-groups" {
                        s.right_sidebar_open = true;
                        s.side_tabs = vec![goble_app::state::SideTabKind::Overview];
                        s.active_side_tab = 0;
                        s.global_search_query = "report".to_string();
                        s.global_search_searched = true;
                        s.global_search_rows = vec![
                            goble_app::ui::SearchRow {
                                path: "/workspace/.goble/report.md".to_string(),
                                name: "report.md".to_string(),
                                line: None,
                                text: "report.md".to_string(),
                            },
                            goble_app::ui::SearchRow {
                                path: "/workspace/.goble/audit.md".to_string(),
                                name: "audit.md".to_string(),
                                line: None,
                                text: "audit.md".to_string(),
                            },
                        ];
                    }
                    if name == "overview-sections-hidden" {
                        s.overview_hidden_sections.insert("Artifacts".to_string());
                    }
                }
                if name == "side-automations"
                    || name == "automations-wide"
                    || name == "automations-narrow"
                    || name == "automations-split-rest"
                {
                    s.automations_open = true;
                    s.right_sidebar_open = false;
                    s.crons = vec![
                        goble_app::ui::CronEntry {
                            id: "nightly-audit".into(),
                            name: "Nightly audit".into(),
                            schedule: "Every day at 02:00".into(),
                            last_run: "2h ago".into(),
                            enabled: true,
                        },
                        goble_app::ui::CronEntry {
                            id: "pr-digest".into(),
                            name: "PR digest".into(),
                            schedule: "Every Friday at 16:00".into(),
                            last_run: "6d ago".into(),
                            enabled: false,
                        },
                    ];
                }
                if name == "side-file-tab" {
                    let file = repo_path.join("src/lib.rs").to_string_lossy().to_string();
                    s.open_file_tab(file);
                }
                if name == "side-browser" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Browser];
                    s.active_side_tab = 0;
                    *s.browser_url.borrow_mut() = "https://www.google.com/".to_string();
                }
                if name == "side-tab-new" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::NewTab,
                    ];
                    s.active_side_tab = 1;
                }
                if name == "settings-browser-rules" {
                    // The Edit sheet, pre-filled with saved rules so the
                    // screenshot shows the real editor rather than an empty
                    // panel.
                    s.settings.form = Some(goble_app::ui::settings::SettingsForm::BrowserRules(
                        Box::new(goble_app::ui::settings::state::BrowserRulesForm {
                            allowed: "https://docs.example.com\nhttps://goble.dev".to_string(),
                            denied: "https://docs.example.com/private".to_string(),
                        }),
                    ));
                    s.settings.region = goble_app::ui::settings::SettingsRegion::Sheet;
                }
                if name == "settings-select-open" {
                    let (open, _) = s.settings.select_menu("app.approval_mode");
                    *open.borrow_mut() = true;
                }
                if name == "settings-wide-appearance-palette" {
                    // The in-field swatch's palette popover, opened on the
                    // accent channel so the square and the anchored grid are
                    // both in the shot.
                    *s.settings.color_palette_menu.borrow_mut() = Some(0);
                    *s.settings.color_preview.borrow_mut() =
                        Some((0, goble_ui::color::ColorU::new(42, 156, 218, 255)));
                }
                if name == "settings-file-panel-open" {
                    // A panel is already up with another surface; the Settings
                    // file link must add/select its file tab, not replace it.
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Agent];
                    s.active_side_tab = 0;
                }
                if name == "settings-file-split" {
                    // An existing split-right: the Settings file link must not
                    // replace, close or re-ratio it.
                    let space_index = s.active_space;
                    let pane = s.active_pane_id;
                    let mut next = s.next_pane_id;
                    if let Some(space) = s.spaces.get_mut(space_index) {
                        if let Some(second) = space.split_with_kind(
                            pane,
                            goble_app::ui::SplitDir::Horizontal,
                            &mut next,
                            goble_app::state::PaneKind::Chat,
                        ) {
                            s.next_pane_id = next;
                            s.focus_pane(second);
                            s.conversations.push(ConversationEntry::new(
                                "settings-file-split-2",
                                "Split kept",
                                "The Settings file link keeps this split.",
                                "now",
                            ));
                            s.pane_sessions.entry(second).or_default().conversation_id =
                                "settings-file-split-2".to_string();
                            s.pane_runtime.entry(second).or_default().messages = vec![
                                ChatMessage::from_markdown(
                                    ChatRole::Assistant,
                                    "The split stays exactly as it was.\n",
                                ),
                            ].into();
                        }
                    }
                }
                if name == "overview-popover" {
                    s.right_sidebar_open = true;
                    *s.chrome_overview_open.borrow_mut() = true;
                }
                if name == "overview-menu-populated"
                    || name == "overview-menu-hover"
                    || name == "overview-menu-empty-section"
                {
                    s.right_sidebar_open = true;
                    *s.chrome_overview_open.borrow_mut() = true;
                    let all = name != "overview-menu-empty-section";
                    seed_overview_showcase(&mut s, all, all);
                }
                if name == "overview-side-panel-rich"
                    || name == "overview-side-panel-expanded"
                    || name == "overview-side-panel-collapsed"
                {
                    seed_overview_showcase(&mut s, true, true);
                }
                if name == "overview-side-panel-collapsed" {
                    // HQ: all five headers folded, so the frame proves each one
                    // still draws its title, chevron and count while the body
                    // is gone.
                    for key in [
                        "chrome.overview.workflows",
                        "chrome.overview.subagents",
                        "chrome.overview.artifacts",
                        "chrome.overview.side-questions",
                        "chrome.overview.background-tasks",
                    ] {
                        s.collapsed_sections.insert(key.to_string());
                    }
                }
                if name == "overview-side-panel-empty-workflows" {
                    // HQ: Workflows gets no seed and must be omitted entirely;
                    // the other four sections stay populated.
                    seed_overview_showcase(&mut s, false, true);
                }
                if name == "overview-parity" || name == "overview-headers" {
                    // HM/HN: the same five sections in BOTH surfaces at once,
                    // so the frame shows the popover and the side panel side by
                    // side on one type/spacing rhythm and the same header order
                    // (text, chevron, count chip).
                    seed_overview_showcase(&mut s, true, true);
                    *s.chrome_overview_open.borrow_mut() = true;
                }
                if name == "overview-live" || name.starts_with("overview-cards") {
                    // 642/1423: six real side questions and fifty real running
                    // tasks. The live shot keeps the search focused; the card
                    // comparison shots leave it unfocused and show the section
                    // cards beside the sidebar's conversation cards.
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Overview];
                    s.active_side_tab = 0;
                    s.global_search_focused = name == "overview-live";
                    if name == "overview-cards-see-all" {
                        s.open_overview_section_page("side-questions");
                    }
                    s.ensure_pane_controls();
                    {
                        let runtime = s
                            .pane_runtime
                            .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                            .or_default();
                        runtime.messages.clear();
                        for question in [
                            "Estimate Timp Credite Modal",
                            "Durata Procesului Curent",
                            "Romanian Traffic Signs in Training",
                            "Estimated Training Time For 12 Epochs",
                            "Which policy checkpoint is current?",
                            "How long until the deploy finishes?",
                        ] {
                            runtime.messages.push(goble_ui::ChatMessage::new(
                                goble_ui::ChatRole::User,
                                vec![goble_ui::ChatFragment::text(question)],
                            ));
                            runtime.messages.push(goble_ui::ChatMessage::new(
                                goble_ui::ChatRole::Assistant,
                                vec![goble_ui::ChatFragment::text("Here is the answer.")],
                            ));
                        }
                    }
                    let active = s.active_pane_id;
                    let runtime = s.pane_runtime.entry(active).or_default();
                    for (index, command) in [
                        "Run compileall and full pytest suite",
                        "Render 2m30s UE5.8 showcase on Modal",
                        "Evaluate policy_rl_ppo.pt closed-loop on Modal",
                        "Upload the release assets to the bucket",
                        "Watch Release v1.1.0 workflow run",
                        "Rebuild the native preview bundle",
                        "Probe the antigravity harness catalog",
                        "Scan the workspace for stale screenshots",
                    ]
                    .into_iter()
                    .cycle()
                    .take(50)
                    .enumerate()
                    {
                        let id = format!("overview-live-task-{index:02}");
                        runtime.in_flight_tools.insert(
                            id.clone(),
                            goble_ui::ToolCall {
                                id,
                                name: "Shell".to_string(),
                                arguments: format!("{{\"command\":\"{command} {index:02}\",\"run_in_background\":true}}"),
                                status: goble_core::harness::ToolCallStatus::Running,
                                result: None,
                                diff: None,
                                auto_approved_sensitive: false,
                            },
                        );
                    }
                }
                if name == "overview" {
                    s.right_sidebar_open = true;
                    s.global_search_focused = true;
                    let active = s.active_pane_id;
                    let runtime = s.pane_runtime.entry(active).or_default();
                    for (index, command) in [
                        "wait for GHCR build to finish",
                        "watch Release v1.1.0 run",
                        "watch CI run",
                        "watch Release workflow run 44804857294",
                        "watch background job 5",
                        "watch background job 6",
                        "watch background job 7",
                        "watch background job 8",
                        "watch background job 9",
                        "watch background job 10",
                        "watch background job 11",
                        "watch background job 12",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let id = format!("preview-task-{index:02}");
                        runtime.in_flight_tools.insert(
                            id.clone(),
                            goble_ui::ToolCall {
                                id,
                                name: "Shell".to_string(),
                                arguments: format!("{{\"command\":\"{command}\",\"run_in_background\":true}}"),
                                status: goble_core::harness::ToolCallStatus::Running,
                                result: None,
                                diff: None,
                                auto_approved_sensitive: false,
                            },
                        );
                    }
                }
                if name == "tool-inline" {
                    let mut message = ChatMessage::new(
                        ChatRole::Assistant,
                        vec![ChatFragment::text("Let me inspect the change.")],
                    );
                    message.tool_calls.push(goble_ui::ToolCall {
                        id: "preview-tool-inline".into(),
                        name: "Read".into(),
                        arguments: r#"{"path":"src/lib.rs"}"#.into(),
                        status: goble_core::harness::ToolCallStatus::Finished,
                        result: Some("pub fn build() {}".into()),
                        diff: None,
                        auto_approved_sensitive: false,
                    });
                    let active = s.active_pane_id;
                    s.pane_runtime
                        .entry(active)
                        .or_default()
                        .messages
                        .push(message);
                }
                if name.starts_with("chat-rail-") || name == "chat-scroll-rail-hover" {
                    let active = s.active_pane_id;
                    let runtime = s.pane_runtime.entry(active).or_default();
                    runtime.messages.clear();
                    runtime.pending_ask = None;
                    runtime.pending_command = None;
                    let turns = match name {
                        "chat-rail-empty" => 0,
                        "chat-rail-one" => 1,
                        _ => 7,
                    };
                    for index in 0..turns {
                        runtime.messages.push(goble_ui::ChatMessage::new(
                            goble_ui::ChatRole::User,
                            vec![goble_ui::ChatFragment::text(format!(
                                "Turn {}: audit the release pipeline",
                                index + 1
                            ))],
                        ));
                        runtime.messages.push(goble_ui::ChatMessage::new(
                            goble_ui::ChatRole::Assistant,
                            vec![goble_ui::ChatFragment::text(
                                "I checked the pipeline and found the stale cache.",
                            )],
                        ));
                    }
                }
                if name == "chat-cards" {
                    let messages = vec![
                        ChatMessage::new(
                            ChatRole::User,
                            vec![ChatFragment::text(
                                "Ask the two decisions, run the suite and report the steps.",
                            )],
                        ),
                        ChatMessage::new(
                            ChatRole::Assistant,
                            vec![
                                ChatFragment::questions(QuestionsCard::new(
                                    "shell-questions",
                                    vec![
                                        Question::new(
                                            "Unde vrei să rulăm simulatorul CARLA live pentru closed-loop?",
                                            "(Recommended) Direct pe Modal GPU (L4 / L40S) cu container headless carlasim/carla:0.9.15 Vulkan co-locat cu policy_best.pt",
                                        )
                                        .with_options(vec![
                                            "Direct pe Modal GPU (L4 / L40S)".to_string(),
                                            "Local, cu Vulkan headless".to_string(),
                                            "Amânăm evaluarea live".to_string(),
                                        ]),
                                        Question::new(
                                            "Ce strategie de closed-loop vrei să implementăm pornind de la Perception V2?",
                                            "(Recommended) Pipeline complet: CarlaLiveBackend + Eval live (baseline video) -> DAgger -> PPO RL cu penalizare KL",
                                        )
                                        .with_options(vec![
                                            "Pipeline complet (baseline video -> DAgger -> PPO RL)".to_string(),
                                            "Doar DAgger, fără RL".to_string(),
                                            "Doar baseline video".to_string(),
                                        ]),
                                    ],
                                )),
                                ChatFragment::terminal_command(TerminalCommandCard::new(
                                    "shell-command",
                                    "cargo test -p goble-ui --lib",
                                    "running 988 tests\ntest result: ok. 988 passed; 0 failed\n\n   Finished `test` profile in 1m 04s",
                                )),
                                ChatFragment::work_thread(WorkThread::new(
                                    "shell-work",
                                    "10m",
                                    vec![
                                        WorkStep::done("Implement the questions card"),
                                        WorkStep::done("Implement the command card"),
                                        WorkStep::active("Run local unit test suite"),
                                        WorkStep::pending("Push repo & deliver the report"),
                                    ],
                                )),
                            ],
                        ),
                    ];
                    s.chat_messages = messages.clone().into();
                    let pane = s.active_pane_id;
                    s.pane_runtime.entry(pane).or_default().messages = messages.into();
                    s.pane_runtime.entry(pane).or_default().pending_command =
                        Some(goble_ui::CommandProposalUi::new(
                            "shell-approval",
                            vec![
                                "cargo test -p goble-ui --lib -- --nocapture --test-threads=1 the_command_block_and_actions_keep_the_card_inner_padding".to_string(),
                                "cargo test -p goble-ui --lib -- --test-threads=1".to_string(),
                            ],
                            "/tmp/goble-work",
                        ));
                    s.card_fold
                        .borrow_mut()
                        .insert("shell-command".to_string(), true);
                    s.card_fold
                        .borrow_mut()
                        .insert("shell-work".to_string(), true);
                }
                if name == "antigravity-turn" || name == "antigravity-error" {
                    use goble_desktop_service::ModelGroup;
                    use goble_harness_types::HarnessModel;
                    let pane = s.active_pane_id;
                    s.integrations.clear();
                    s.model_groups = vec![ModelGroup {
                        harness: "antigravity".to_string(),
                        label: "Antigravity".to_string(),
                        models: vec![HarnessModel::new("gemini-4-hydrogen", "Gemini 4 Hydrogen")
                            .with_thinking(vec!["medium".to_string(), "high".to_string()])
                            .with_harness_backed(true)
                            .with_teamwork(false)],
                    }];
                    s.selected_model = "gemini-4-hydrogen".to_string();
                    {
                        let controls = s.pane_controls_mut(pane);
                        controls.model = "gemini-4-hydrogen".to_string();
                        controls.thinking = "high".to_string();
                    }
                    let runtime = s.pane_runtime.entry(pane).or_default();
                    if name == "antigravity-turn" {
                        let messages = vec![
                            ChatMessage::new(
                                ChatRole::User,
                                vec![ChatFragment::text("Run the release check with Antigravity.")],
                            ),
                            ChatMessage::from_markdown(
                                ChatRole::Assistant,
                                "Antigravity harness ran **gemini-4-hydrogen** at **high** reasoning variant.\n\nAll release checks passed. This reply came from the Antigravity harness, not an API fallback model.",
                            ),
                        ];
                        runtime.messages = messages.clone().into();
                        runtime.turn_error = None;
                        s.chat_messages = messages.into();
                    } else {
                        let messages = vec![ChatMessage::new(
                            ChatRole::User,
                            vec![ChatFragment::text("Run the release check with Antigravity.")],
                        )];
                        runtime.messages = messages.clone().into();
                        runtime.turn_error = Some(
                            "Antigravity CLI `agy` was not found. Install Antigravity and run `agy login` before sending a turn.".to_string(),
                        );
                        s.chat_messages = messages.into();
                    }
                }
                if name == "question-answered-real" {
                    // The real chain: rows in the store, parsed through the
                    // pane's MessageParseCache, drawn by the app's transcript.
                    // The answer is the ask_user call's result, exactly as the
                    // harness writes it after the user replies.
                    let chat = desktop.create_chat("Staging deploy", None, None)?;
                    let store = desktop.store_clone();
                    store.insert_chat_message(
                        "qa-user",
                        &chat,
                        "user",
                        "Which environment should the release use?",
                        None,
                        "2026-01-01T00:00:00Z",
                    )?;
                    store.insert_chat_message(
                        "qa-ask",
                        &chat,
                        "assistant",
                        "",
                        Some(
                            r#"[{"id":"ask_1","name":"ask_user","arguments":{"question":"Which environment should the release use?","quick_replies":["staging","production"]},"status":"finished","result":"Answer to question 'Which environment should the release use?': staging"}]"#,
                        ),
                        "2026-01-01T00:00:01Z",
                    )?;
                    store.insert_chat_message(
                        "qa-result",
                        &chat,
                        "tool",
                        "ask_1\nAnswer to question 'Which environment should the release use?': staging",
                        None,
                        "2026-01-01T00:00:02Z",
                    )?;
                    store.insert_chat_message(
                        "qa-reply",
                        &chat,
                        "assistant",
                        "Staging it is. I will deploy from the staging pipeline.",
                        None,
                        "2026-01-01T00:00:03Z",
                    )?;
                    let pane = s.active_pane_id;
                    s.selected_id = Some(chat.clone());
                    s.pane_sessions.entry(pane).or_default().conversation_id = chat.clone();
                    s.refresh_conversations(&desktop);
                    s.refresh_messages(&desktop);
                }
                if name == "question-answers" {
                    let messages = vec![
                        ChatMessage::new(
                            ChatRole::User,
                            vec![ChatFragment::text(
                                "Which runtime and databases did we pick?",
                            )],
                        ),
                        ChatMessage::new(
                            ChatRole::Assistant,
                            vec![ChatFragment::questions(QuestionsCard::new(
                                "question-answers",
                                vec![
                                    Question::new(
                                        "Unde vrei să rulăm simulatorul CARLA live?",
                                        "Alege mediul de evaluare.",
                                    )
                                    .with_options(vec![
                                        "Modal GPU".into(),
                                        "Local".into(),
                                        "Amânăm".into(),
                                    ])
                                    .with_answer("Modal GPU"),
                                    Question::new(
                                        "Ce baze de date folosim?",
                                        "Alege una sau mai multe.",
                                    )
                                    .with_options(vec![
                                        "Postgres".into(),
                                        "SQLite".into(),
                                        "Redis".into(),
                                    ])
                                    .with_answer("Postgres, SQLite"),
                                    Question::new("Orice altă cerință?", "Scrie un răspuns liber.")
                                        .with_answer("keep it small"),
                                ],
                            ))],
                        ),
                    ];
                    s.chat_messages = messages.clone().into();
                    let pane = s.active_pane_id;
                    s.pane_runtime.entry(pane).or_default().messages = messages.into();
                }
                if name == "table-basic" {
                    let messages = vec![ChatMessage::from_markdown(
                        ChatRole::Assistant,
                        "| Name | Value | Status |\n| --- | --- | --- |\n| alpha | 1 | ready |\n| beta | 2 | running |\n",
                    )];
                    s.chat_messages = messages.clone().into();
                    let pane = s.active_pane_id;
                    s.pane_runtime.entry(pane).or_default().messages = messages.into();
                }
                if name == "chat-tables" {
                    let messages = vec![ChatMessage::from_markdown(
                        ChatRole::Assistant,
                        "## Closed-loop results\n\n| Deployment target environment | Runtime container image | Model artifact checkpoint | Evaluation job name |\n| --- | --- | --- | --- |\n| modal-l4-l40s-eu-west | carlasim/carla:0.9.15-vulkan-headless | policy_best_checkpoint_0042.pt | closed-loop-baseline-video-eval |\n| modal-a100-us-east | carlasim/carla:0.9.15-vulkan-server | policy_next_checkpoint_0043.pt | dagger-plus-ppo-final-eval |\n",
                    )];
                    s.chat_messages = messages.clone().into();
                    let pane = s.active_pane_id;
                    s.pane_runtime.entry(pane).or_default().messages = messages.into();
                }
                if name == "chat-no-model" {
                    s.show_llm_key_banner = true;
                    s.settings_llm_api_key = "preview-key".to_string();
                    s.settings_llm_provider.clear();
                }
                if name == "automations-popover" {
                    s.automations_open = true;
                    s.crons = vec![
                        goble_app::ui::CronEntry::new(
                            "preview-nightly",
                            "Nightly dependency audit",
                            "Every day at 02:00",
                            "2h ago",
                        )
                        .with_enabled(true),
                        goble_app::ui::CronEntry::new(
                            "preview-release",
                            "Release checklist",
                            "Every Friday at 16:00",
                            "3d ago",
                        ),
                    ];
                }
                if name == "automations-empty"
                    || name == "automations-split-hover"
                    || name == "automations-split-menu"
                {
                    s.automations_open = true;
                    s.crons.clear();
                }
                if name == "automations-split-menu" {
                    *s.automations_new_menu_open.borrow_mut() = true;
                }
                if name == "sidebar-no-conversations" {
                    s.conversations.clear();
                }
                if name == "sidebar-conversations"
                    || name == "sidebar-conversations-menu"
                    || name == "composer-project-menu"
                {
                    s.conversations = vec![ConversationEntry::new(
                        "loose-preview",
                        "Deploy Staging Pipeline",
                        "A conversation outside any project",
                        "10:42",
                    )
                    .with_folder("Conversations")];
                }
                if name == "sidebar-conversations-menu" {
                    *s.conversations_add_menu_open.borrow_mut() = true;
                }
                if name == "composer-project-menu" || name == "composer-project-typed" {
                    s.set_active_pane_path(String::new());
                    let active = s.active_pane_id;
                    let runtime = s.pane_runtime.entry(active).or_default();
                    runtime.messages.clear();
                    runtime.pending_ask = None;
                    runtime.pending_command = None;
                    if name == "composer-project-menu" {
                        s.composer_draft.clear();
                        // Bind a real project so the open tray has a selected
                        // project NAME to show (the scene's point: it reads in
                        // normal ink), and open the composer's real project
                        // menu flag rather than the legacy project_menu_open.
                        s.set_active_pane_path("/tmp/goble-work/alpha".to_string());
                        let menu_pane = s.active_pane_id;
                        *s.pane_controls_mut(menu_pane).dir_menu_open.borrow_mut() = true;
                    } else {
                        s.composer_draft = "Hello".to_string();
                        s.pane_sessions.entry(active).or_default().draft = "Hello".to_string();
                    }
                }
                if name == "sidebar-collapsed" {
                    s.sidebar_visible = false;
                    s.right_sidebar_open = true;
                    s.side_split_ratio = 0.42;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Terminal];
                    s.active_side_tab = 0;
                }
                if name == "side-panel-max" {
                    s.right_sidebar_open = true;
                    s.side_panel_maximized = true;
                    s.side_tabs = vec![
                        goble_app::state::SideTabKind::Overview,
                        goble_app::state::SideTabKind::Agent,
                        goble_app::state::SideTabKind::Terminal,
                        goble_app::state::SideTabKind::Files,
                    ];
                    s.active_side_tab = 0;
                }
                if name == "side-add-tab" {
                    s.right_sidebar_open = true;
                    *s.side_tab_add_menu_open.borrow_mut() = true;
                }
                if name == "files-explorer" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::Files];
                    s.active_side_tab = 0;
                    s.side_file = Some(repo_path.join("src/lib.rs").to_string_lossy().to_string());
                    let space_index = s.active_space;
                    let pane = s.active_pane_id;
                    let mut next = s.next_pane_id;
                    if let Some(space) = s.spaces.get_mut(space_index) {
                        if let Some(id) = space.split_with_kind(
                            pane,
                            goble_app::ui::SplitDir::Horizontal,
                            &mut next,
                            goble_app::state::PaneKind::Explorer,
                        ) {
                            s.next_pane_id = next;
                            s.focus_pane(id);
                            s.pane_sessions.entry(id).or_default().path =
                                repo_path.to_string_lossy().to_string();
                        }
                    }
                }
                if name == "side-task-output" {
                    s.right_sidebar_open = true;
                    s.side_tabs = vec![goble_app::state::SideTabKind::TaskOutput];
                    s.active_side_tab = 0;
                }
                if name == "side-terminal" || name == "side-task-output" {
                    let active = s.active_pane_id;
                    let runtime = s.pane_runtime.entry(active).or_default();
                    for (index, command) in [
                        "job finished build",
                        "job failed tests",
                        "job running deploy",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let id = format!("rail-task-{index:02}");
                        runtime.in_flight_tools.insert(
                            id.clone(),
                            goble_ui::ToolCall {
                                id,
                                name: "Shell".to_string(),
                                arguments: format!("{{\"command\":\"{command}\",\"run_in_background\":true}}"),
                                status: goble_core::harness::ToolCallStatus::Running,
                                result: None,
                                diff: None,
                                auto_approved_sensitive: false,
                            },
                        );
                    }
                }
            }
            if name.starts_with("settings-file-") {
                // Drive the real Settings dispatch, exactly as the page's "Open
                // file" row does, then close the sheet so the resulting side
                // panel (and the untouched split) are visible in the shot.
                let settings_actions = goble_app::actions::settings_actions::make_settings_actions(
                    Rc::clone(&state),
                    Some(Arc::clone(&desktop)),
                    Rc::new(RefCell::new(goble_app::media::MediaState::mock())),
                );
                (settings_actions.dispatch.borrow_mut())(
                    goble_app::ui::settings::SettingsAction::OpenFile(
                        goble_core::config::ConfigFile::Config,
                    ),
                );
                state.borrow_mut().settings_overlay_open = false;
            }
            let mut root: Box<dyn Element> = Box::new(view);
            let path = dir.join(format!("{name}-{label}.png"));
            // Two frames: the snapshot's window size settles on the first.
            let _ = raster::render_element_to_png(
                &assets, &app, &mut root, size.x, size.y, 1.0, None, &path,
            );
            if name.starts_with("conversation-title-") {
                let mut ctx = EventContext;
                match name {
                    "conversation-title-typed" => {
                        // Select-all is on: this deletes the whole title, then
                        // types a fresh one at offset 0.
                        let _ = root.dispatch_event(
                            &DispatchedEvent::KeyDown {
                                key: "Backspace".to_string(),
                                modifiers: Default::default(),
                            },
                            &mut ctx,
                            &app,
                        );
                        for ch in ["S", "e", "s", "s", "i", "o", "n"] {
                            let _ = root.dispatch_event(
                                &DispatchedEvent::KeyDown {
                                    key: ch.to_string(),
                                    modifiers: Default::default(),
                                },
                                &mut ctx,
                                &app,
                            );
                        }
                    }
                    "conversation-title-arrow-end" => {
                        let _ = root.dispatch_event(
                            &DispatchedEvent::KeyDown {
                                key: "ArrowRight".to_string(),
                                modifiers: Default::default(),
                            },
                            &mut ctx,
                            &app,
                        );
                    }
                    "conversation-title-arrow-home" => {
                        let _ = root.dispatch_event(
                            &DispatchedEvent::KeyDown {
                                key: "ArrowRight".to_string(),
                                modifiers: Default::default(),
                            },
                            &mut ctx,
                            &app,
                        );
                        let _ = root.dispatch_event(
                            &DispatchedEvent::KeyDown {
                                key: "Home".to_string(),
                                modifiers: Default::default(),
                            },
                            &mut ctx,
                            &app,
                        );
                    }
                    _ => {}
                }
            }
            if let Some(row_label) = composer_model_hover_row(name) {
                // Hover the target row (a reasoning model for its nested
                // Thinking effort flyout, or the footer Agent teamwork row for
                // its side popover) so the flyout opens anchored right of the
                // row. Each call is one frame: the hover opens the submenu on
                // the first pass and the next layout/paint places and paints it
                // beside its parent.
                let commands = raster::render_commands(&mut root, size, &app);
                let mut rows: Vec<_> = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawText { text, origin, .. } if text == row_label => {
                            Some(*origin)
                        }
                        _ => None,
                    })
                    .collect();
                rows.sort_by(|a, b| a.y.total_cmp(&b.y));
                if let Some(origin) = rows.first().copied() {
                    let pointer = origin + vec2f(24.0, 5.0);
                    for _ in 0..3 {
                        let _ = raster::render_element_to_png_at(
                            &assets,
                            &app,
                            &mut root,
                            size.x,
                            size.y,
                            2.0,
                            pointer,
                            None,
                            &path,
                        );
                    }
                }
            }
            if name == "composer-model-add-overlay" {
                // Open the model popover, then click its footer's Add model row:
                // the Add model overlay opens directly (same overlay as
                // Settings/Add model) with no anchor block in the way.
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Add model" => {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let point = origin + vec2f(20.0, 8.0);
                    let mut ctx = EventContext;
                    let _ = root.dispatch_event(
                        &DispatchedEvent::MouseDown {
                            position: point,
                            button: 0,
                        },
                        &mut ctx,
                        &app,
                    );
                    let _ = root.dispatch_event(
                        &DispatchedEvent::MouseUp {
                            position: point,
                            button: 0,
                        },
                        &mut ctx,
                        &app,
                    );
                }
            }
            if name == "chat-scroll-rail-hover" {
                let _ = raster::render_element_to_png_at(
                    &assets,
                    &app,
                    &mut root,
                    size.x,
                    size.y,
                    1.0,
                    vec2f(300.0, 477.0),
                    None,
                    &path,
                );
            }
            if name == "settings-wide" || name == "settings-long" {
                let _ = raster::render_element_to_png_at(
                    &assets,
                    &app,
                    &mut root,
                    size.x,
                    size.y,
                    1.0,
                    vec2f(60.0, 300.0),
                    None,
                    &path,
                );
            }
            if name == "new-conversation-hover" {
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == "New conversation" && origin.x < 220.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        1.0,
                        origin + vec2f(24.0, 8.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "automations-split-hover" {
                // The control is the split's own casing; the pointer on the
                // label lights only the New half, which is what the shot is for.
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "New" => Some(*origin),
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        2.0,
                        origin + vec2f(4.0, 10.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "side-tabs-hover" {
                // Paint once with the pointer on the Side Question chip, so the
                // hover close X is in the shot.
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == "Side Question" && origin.y < 44.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        1.0,
                        origin + vec2f(20.0, 6.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "overview-menu-hover" {
                // HK: rest the pointer on the popover's Workflows title. The
                // shot shows the muted title turning to normal ink, with no
                // band and with the other section titles still muted.
                let commands = raster::render_commands(&mut root, size, &app);
                let title = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawText { text, origin, .. } if text == "Workflows" => {
                            Some(*origin)
                        }
                        _ => None,
                    })
                    .last();
                if let Some(origin) = title {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        2.0,
                        origin + vec2f(10.0, 6.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "overview" {
                // Z: capture the Browser row's dark hover band, as in the
                // reference launcher.
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Browser" => {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        1.0,
                        origin + vec2f(20.0, 4.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "overview-cards" {
                // 1423: the pointer rests on the first side-question card, so
                // the shot shows the same 32 pt/radius-12 hover card the
                // sidebar's conversations draw.
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == "Estimate Timp Credite Modal" =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        1.0,
                        origin + vec2f(20.0, 5.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "overview-live" {
                // Scroll the list under the pinned header, then paint with the
                // pointer on the side-questions "See all" control.
                let mut ctx = EventContext;
                let _ = root.dispatch_event(
                    &DispatchedEvent::MouseMove {
                        position: vec2f(size.x - 160.0, 520.0),
                    },
                    &mut ctx,
                    &app,
                );
                let _ = root.dispatch_event(
                    &DispatchedEvent::Scroll {
                        delta: vec2f(0.0, -160.0),
                        precise: false,
                        position: None,
                    },
                    &mut ctx,
                    &app,
                );
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "See all" => {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        1.0,
                        origin + vec2f(18.0, 5.0),
                        None,
                        &path,
                    );
                }
            }
            if name.starts_with("floating-file") {
                let _ = raster::render_element_to_png_at(
                    &assets,
                    &app,
                    &mut root,
                    size.x,
                    size.y,
                    1.0,
                    vec2f(1082.0, 678.0),
                    None,
                    &path,
                );
            }
            if name == "conversation-title-hover" {
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text.starts_with("Logic Pro") && origin.y < 44.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        1.0,
                        origin + vec2f(16.0, 8.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "side-tabs-add" {
                // The add menu is anchored on its trigger; settle one frame.
                let _ = raster::render_element_to_png(
                    &assets, &app, &mut root, size.x, size.y, 1.0, None, &path,
                );
            }
            if name == "conversation-title-hover" {
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text.starts_with("Logic Pro") && origin.y < 44.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    let _ = raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        1.0,
                        origin + vec2f(16.0, 8.0),
                        None,
                        &path,
                    );
                }
            }
            if name == "spotlight-scope" || name == "spotlight-options" {
                // The anchored menus lay out on the first frame and settle on
                // the next.
                let _ = raster::render_element_to_png(
                    &assets, &app, &mut root, size.x, size.y, 1.0, None, &path,
                );
            }
            if name == "settings-wide-appearance-palette" {
                // The palette is anchored to the swatch painted on the first
                // frame; draw the settled frame before the final capture.
                let _ = raster::render_element_to_png(
                    &assets, &app, &mut root, size.x, size.y, 1.0, None, &path,
                );
            }
            if matches!(
                name,
                "side-tabs-closeup-selected-long"
                    | "side-tabs-closeup-hover-long"
                    | "side-tabs-closeup-normal"
                    | "side-tabs-closeup-short"
            ) {
                // Tight, high-scale close-ups of one tab pill so the radial
                // close-X dissolve can be judged directly: selected long title
                // (fade under X), hovered long title, normal resting pill and a
                // short title, in both themes.
                let commands = raster::render_commands(&mut root, size, &app);
                let prefix = match name {
                    "side-tabs-closeup-selected-long" => "Quarterly",
                    "side-tabs-closeup-hover-long" => "very_long_component",
                    "side-tabs-closeup-normal" => "Side Question",
                    _ => "Plan",
                };
                let chip = topbar_tab_chip_rect(&commands, prefix)
                    .unwrap_or_else(|| panic!("{name}: topbar chip for {prefix:?}"));
                let hovered = matches!(
                    name,
                    "side-tabs-closeup-selected-long" | "side-tabs-closeup-hover-long"
                );
                let cursor = hovered.then(|| {
                    vec2f(
                        chip.max_x() - chrome::TAB_PADDING_X - chrome::TAB_CLOSE_SIZE / 2.0,
                        chip.min_y() + chrome::TAB_CHIP_HEIGHT / 2.0,
                    )
                });
                let margin = 6.0;
                let crop = rectf(
                    (chip.min_x() - margin).max(0.0),
                    (chip.min_y() - margin).max(0.0),
                    chip.width() + margin * 2.0,
                    chip.height() + margin * 2.0,
                );
                raster::render_element_region_to_png(
                    &assets, &app, &mut root, size.x, size.y, 6.0, cursor, crop, None, &path,
                )?;
            }
            if name.starts_with("side-tabs-closeup-add-") {
                let commands = raster::render_commands(&mut root, size, &app);
                let (center, icon_size) = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::DrawIcon {
                            name: icon,
                            origin,
                            size: icon_size,
                            ..
                        } if icon == "plus"
                            && origin.y < chrome::CHROME_HEIGHT =>
                        {
                            Some((*origin + vec2f(*icon_size / 2.0, *icon_size / 2.0), *icon_size))
                        }
                        _ => None,
                    })
                    .expect("the add-tab icon");
                let _ = icon_size;
                let margin = 6.0;
                let crop = rectf(
                    center.x - 14.0 - margin,
                    center.y - 14.0 - margin,
                    28.0 + margin * 2.0,
                    28.0 + margin * 2.0,
                );
                let cursor = (name == "side-tabs-closeup-add-hover").then_some(center);
                raster::render_element_region_to_png(
                    &assets, &app, &mut root, size.x, size.y, 8.0, cursor, crop, None, &path,
                )?;
            }
            if matches!(
                name,
                "side-tabs-long-hover"
                    | "side-tabs-long-right-hover"
                    | "side-tabs-narrow-hover"
            ) {
                // Hover the requested long chip so the shot carries its radial
                // close patch and X; the left and right scenes hover the first
                // and last long chips respectively.
                let prefix = if name == "side-tabs-long-hover" {
                    "Quarterly"
                } else if name == "side-tabs-long-right-hover" {
                    "very_long_component"
                } else {
                    "Quarterly"
                };
                let commands = raster::render_commands(&mut root, size, &app);
                if let Some(origin) = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text.starts_with(prefix) && origin.y < 44.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                }) {
                    raster::render_element_to_png_at(
                        &assets,
                        &app,
                        &mut root,
                        size.x,
                        size.y,
                        2.0,
                        origin + vec2f(8.0, 7.0),
                        None,
                        &path,
                    )?;
                }
            }
            if name.starts_with("panel-more") {
                let closed = raster::render_commands(&mut root, size, &app);
                let trigger = closed.iter().position(|command| {
                    matches!(
                        command,
                        RenderCommand::DrawIcon { name, .. } if name == "ellipsis"
                    )
                });
                if let Some(trigger) = trigger.and_then(|index| match &closed[index] {
                    RenderCommand::DrawIcon { origin, size, .. } => {
                        Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                    }
                    _ => None,
                }) {
                    let mut ctx = EventContext::default();
                    for event in [
                        DispatchedEvent::MouseDown {
                            position: trigger,
                            button: 0,
                        },
                        DispatchedEvent::MouseUp {
                            position: trigger,
                            button: 0,
                        },
                    ] {
                        let _ = root.dispatch_event(&event, &mut ctx, &app);
                    }
                }
                // A failed synthetic click still opens the product menu; the
                // point is the frame, not the pointer.
                if !*state.borrow().chrome_more_open.borrow() {
                    *state.borrow().chrome_more_open.borrow_mut() = true;
                }
                // The flyout variants put the keyboard on Split (row 3) or
                // Copy (row 4) in the open menu, then open its flyout with
                // Right — the same keys the app handles.
                if name != "panel-more" {
                    // No row is highlighted on open now: the first Down seeds
                    // row zero, then each further Down walks one row, so Split
                    // (row 3) needs four and Copy (row 4) five.
                    let _ = raster::render_commands(&mut root, size, &app);
                    let mut ctx = EventContext::default();
                    let steps = if name == "panel-more-copy" { 5 } else { 4 };
                    for _ in 0..steps {
                        let _ = root.dispatch_event(
                            &DispatchedEvent::KeyDown {
                                key: "ArrowDown".to_string(),
                                modifiers: Default::default(),
                            },
                            &mut ctx,
                            &app,
                        );
                    }
                    let _ = root.dispatch_event(
                        &DispatchedEvent::KeyDown {
                            key: "ArrowRight".to_string(),
                            modifiers: Default::default(),
                        },
                        &mut ctx,
                        &app,
                    );
                }
                // A flyout's left/right placement is decided from the menu's
                // last-painted origin (layout has no window origin), so the
                // first frame with the flyout measures it and the next one
                // places it. Render that settling frame before the final one.
                if name != "panel-more" {
                    let _ = raster::render_commands(&mut root, size, &app);
                }
                // The chrome menus paint themselves in the window's last
                // layer, so the command list is already in the right order:
                // the open panel is after every pane and overlay.
                let commands = raster::render_commands(&mut root, size, &app);
                raster::rasterize_to_png(&assets, &app, &commands, size, 2.0, None, &path)?;
            } else if name != "side-tabs-hover"
                && name != "side-tabs-long-hover"
                && name != "side-tabs-long-right-hover"
                && name != "side-tabs-narrow-hover"
                && !name.starts_with("side-tabs-closeup-")
                && name != "conversation-title-hover"
                && name != "new-conversation-hover"
                && name != "automations-split-hover"
                && name != "overview-menu-hover"
                && composer_model_hover_row(name).is_none()
            {
                // The hover shot already carries its pointer; a final
                // pointer-free pass would overwrite the revealed X.
                raster::render_element_to_png(
                    &assets, &app, &mut root, size.x, size.y, 2.0, None, &path,
                )?;
            }
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
