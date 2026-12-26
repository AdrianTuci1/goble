//! Dark+light previews for JM: DSH background-task classification and the
//! plan/artifact split.
//!
//! * `background-foreground-only-{dark,light}.png` — a long-running foreground
//!   command is in flight, but Background Tasks stays empty (`No background
//!   tasks`): a foreground shell command is not a background task.
//! * `background-true-task-{dark,light}.png` — the same foreground command plus
//!   a detached shell started with `run_in_background: true`; the rail lists
//!   only the true background task.
//! * `plan-tool-no-artifact-{dark,light}.png` — an `update_plan` checklist call
//!   renders in the chat tool flow, while the side panel's Artifacts page stays
//!   empty (`No artifacts`): no synthetic `plan:<id>` artifact.
//! * `plan-doc-artifact-{dark,light}.png` — a written `.goble/plan-delivery.md`
//!   document (alongside the same checklist call) appears as the turn's chat
//!   artifact card and as the conversation's one artifact row.
//!
//! Usage: cargo run -p goble-app --example background_plan_preview
//! Output: docs/design/previews/background-*.png and plan-*.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_app::terminal::TerminalSession;
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ToolCall};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;
const SCALE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    ForegroundOnly,
    TrueBackground,
    PlanToolNoArtifact,
    PlanDocumentArtifact,
}

impl Scene {
    fn all() -> [Self; 4] {
        [
            Self::ForegroundOnly,
            Self::TrueBackground,
            Self::PlanToolNoArtifact,
            Self::PlanDocumentArtifact,
        ]
    }

    fn name(self) -> &'static str {
        match self {
            Self::ForegroundOnly => "background-foreground-only",
            Self::TrueBackground => "background-true-task",
            Self::PlanToolNoArtifact => "plan-tool-no-artifact",
            Self::PlanDocumentArtifact => "plan-doc-artifact",
        }
    }

    fn is_plan(self) -> bool {
        matches!(self, Self::PlanToolNoArtifact | Self::PlanDocumentArtifact)
    }
}

fn window() -> goble_ui::geometry::Vector2F {
    vec2f(WIDTH, HEIGHT)
}

fn shell_call(id: &str, command: &str, background: bool, status: ToolCallStatus) -> ToolCall {
    let arguments = if background {
        format!(r#"{{"command":"{command}","run_in_background":true}}"#)
    } else {
        format!(r#"{{"command":"{command}"}}"#)
    };
    ToolCall {
        id: id.to_string(),
        name: if background { "bash" } else { "Shell" }.to_string(),
        arguments,
        status,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    }
}

fn build_scene(
    app: &AppContext,
    scene: Scene,
) -> anyhow::Result<(
    Box<dyn Element>,
    std::rc::Rc<std::cell::RefCell<UiState>>,
    Vec<tempfile::TempDir>,
)> {
    let store_dir = tempfile::tempdir()?;
    let workspace = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store_dir.path())?,
    ));
    let view = RootView::new(app, &desktop, None);
    let state = view.state_rc();
    let workspace_path = workspace.path().to_string_lossy().into_owned();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.crons_open = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        s.side_split_ratio = 0.5;
        s.side_panel_maximized = false;
        s.side_panel_anim = None;
        s.right_sidebar_open = true;
        s.set_active_pane_path(workspace_path.clone());
        s.ensure_pane_controls();
        let pane = s.active_pane_id;
        s.pane_sessions.entry(pane).or_default().path = workspace_path.clone();

        if scene.is_plan() {
            let conversation = format!("preview-{}", scene.name());
            let chat = desktop.create_chat("Release plan", None, None)?;
            desktop.set_chat_working_dir(&chat, workspace.path().to_str().expect("workspace"))?;
            let now = chrono::Utc::now().to_rfc3339();
            let store = desktop.store_clone();
            store.insert_chat_message(
                "preview-user",
                &chat,
                "user",
                "Plan the release and write the detailed plan document.",
                None,
                &now,
            )?;
            let mut calls = vec![serde_json::json!({
                "id": "plan-1",
                "name": "update_plan",
                "arguments": {
                    "explanation": "Ship the release plan",
                    "plan": [
                        { "step": "Audit the release checklist", "status": "completed" },
                        { "step": "Write the detailed plan document", "status": "in_progress" },
                        { "step": "Verify the previews", "status": "pending" }
                    ]
                },
                "status": "finished"
            })];
            if scene == Scene::PlanDocumentArtifact {
                let plan_file = workspace.path().join(".goble").join("plan-delivery.md");
                std::fs::create_dir_all(plan_file.parent().expect("goble dir"))?;
                std::fs::write(
                    &plan_file,
                    "# Release delivery plan\n\nDetailed delivery steps for the desktop release, written as a real Markdown plan document.\n\n## Steps\n\n1. Verify the build\n2. Ship the previews\n",
                )?;
                calls.push(serde_json::json!({
                    "id": "write-plan",
                    "name": "write_file",
                    "arguments": { "path": plan_file.to_string_lossy() },
                    "status": "finished"
                }));
            }
            let calls = serde_json::to_string(&calls)?;
            store.insert_chat_message(
                "preview-assistant",
                &chat,
                "assistant",
                "The plan is recorded.",
                Some(&calls),
                &now,
            )?;
            s.selected_id = Some(chat.clone());
            let session = s.pane_sessions.entry(pane).or_default();
            session.conversation_id = chat.clone();
            session.path = workspace_path.clone();
            s.refresh_messages(&desktop);
            let _ = conversation;
            s.open_overview_section_page("artifacts");
            s.side_panel_anim = None;
        } else {
            let conversation = "preview-background".to_string();
            s.selected_id = Some(conversation.clone());
            s.pane_sessions.entry(pane).or_default().conversation_id = conversation;
            s.side_tabs = vec![SideTabKind::Terminal];
            s.active_side_tab = 0;
            s.side_rail_open = true;
            s.side_task_output = None;
            s.terminal
                .borrow_mut()
                .sessions
                .insert(pane, TerminalSession::preview_screen("user@goble ~ % "));
            let foreground = shell_call(
                "fg-command",
                "cargo test --lib",
                false,
                ToolCallStatus::Running,
            );
            let mut calls = vec![foreground.clone()];
            {
                let runtime = s.pane_runtime.entry(pane).or_default();
                runtime.messages = vec![
                    ChatMessage::new(
                        ChatRole::User,
                        vec![ChatFragment::text(
                            "Run the tests and start the dev server in the background.",
                        )],
                    ),
                    ChatMessage::new(ChatRole::Assistant, Vec::new())
                        .with_tool_calls(calls.clone()),
                ].into();
                runtime
                    .in_flight_tools
                    .insert(foreground.id.clone(), foreground.clone());
                runtime.in_flight_since.insert(
                    foreground.id.clone(),
                    Instant::now() - Duration::from_secs(45),
                );
            }
            if scene == Scene::TrueBackground {
                let background = shell_call(
                    "bg-task",
                    "npm run dev",
                    true,
                    ToolCallStatus::Running,
                );
                calls.push(background.clone());
                let runtime = s.pane_runtime.entry(pane).or_default();
                runtime.messages[1].tool_calls = calls;
                runtime
                    .in_flight_tools
                    .insert(background.id.clone(), background.clone());
                runtime.in_flight_since.insert(
                    background.id.clone(),
                    Instant::now() - Duration::from_secs(12),
                );
            }
            s.ensure_side_terminal();
        }
    }
    Ok((Box::new(view), state, vec![store_dir, workspace]))
}

fn main() -> anyhow::Result<()> {
    let mut out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            if let Some(value) = args.next() {
                out = PathBuf::from(value);
            }
        }
    }
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        app.set_window_size(window());
        for scene in Scene::all() {
            let (mut root, _state, _keep) = build_scene(&app, scene)?;
            let path = out.join(format!("{}-{theme_name}.png", scene.name()));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut root,
                WIDTH,
                HEIGHT,
                SCALE,
                None,
                &path,
            )?;
        }
    }
    Ok(())
}
