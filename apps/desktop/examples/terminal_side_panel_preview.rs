//! Dark+light previews for the terminal side panel: one terminal, no
//! Artifacts, completed task history and the task output view.
//!
//! The scenes mount the real `RootView` over a real store, seed the same
//! `UiState` the product uses (a live terminal session plus finished/running
//! task records) and rasterize one frame at the panel's production split.
//!
//! Usage: cargo run -p goble-app --example terminal_side_panel_preview
//! Output: docs/design/previews/terminal-side-{tasks,task-output,empty}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use goble_app::root_view::RootView;
use goble_app::state::{Artifact, ArtifactSource, BackgroundTaskRecord, SideTabKind, UiState};
use goble_app::terminal::TerminalSession;
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, LayoutContext, PaintContext, SizeConstraint, ToolCall,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;
const SCALE: f32 = 2.0;
const OUT_DIR: &str = "docs/design/previews";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Tasks,
    TaskOutput,
    Empty,
}

impl Scene {
    fn all() -> [Self; 3] {
        [Self::Tasks, Self::TaskOutput, Self::Empty]
    }

    fn name(self) -> &'static str {
        match self {
            Self::Tasks => "terminal-side-tasks",
            Self::TaskOutput => "terminal-side-task-output",
            Self::Empty => "terminal-side-empty",
        }
    }
}

fn window() -> Vector2F {
    vec2f(WIDTH, HEIGHT)
}

fn terminal_screen() -> &'static str {
    "user@goble ~/goble % cargo test -p goble-app --lib side_panel\r\n\
     running 27 tests\r\n\
     test ui::build::tests::side_panel::opening_terminal_repeatedly ... ok\r\n\
     test ui::build::tests::side_panel::terminal_rail_shows_completed ... ok\r\n\
     test result: ok. 27 passed; 0 failed; 0 ignored\r\n\
     user@goble ~/goble % "
}

fn build_scene(
    app: &AppContext,
    scene: Scene,
) -> anyhow::Result<(
    Box<dyn Element>,
    std::rc::Rc<std::cell::RefCell<UiState>>,
    tempfile::TempDir,
    tempfile::TempDir,
)> {
    let store_dir = tempfile::tempdir()?;
    let workspace = tempfile::tempdir()?;
    let root_path = workspace.path().to_string_lossy().to_string();
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store_dir.path())?,
    ));
    let view = RootView::new(app, &desktop, None);
    let state = view.state_rc();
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
        s.right_sidebar_open = true;
        s.side_panel_anim = None;
        s.set_active_pane_path(root_path.clone());
        s.ensure_pane_controls();
        let pane = s.active_pane_id;
        // The one terminal session the panel attaches to.
        s.pane_sessions.entry(pane).or_default().path = root_path;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, TerminalSession::preview_screen(terminal_screen()));
        s.side_tabs = match scene {
            Scene::TaskOutput => vec![SideTabKind::Terminal, SideTabKind::TaskOutput],
            _ => vec![SideTabKind::Terminal],
        };
        s.active_side_tab = s.side_tabs.len() - 1;
        s.side_rail_open = true;
        s.side_task_output = (scene == Scene::TaskOutput).then(|| "task-done".to_string());

        if scene != Scene::Empty {
            let runtime = s.pane_runtime.entry(pane).or_default();
            runtime.in_flight_tools.insert(
                "task-running".to_string(),
                ToolCall {
                    id: "task-running".to_string(),
                    name: "Shell".to_string(),
                    arguments: r#"{"command":"cargo test --lib"}"#.to_string(),
                    status: ToolCallStatus::Running,
                    result: None,
                    diff: None,
                },
            );
            runtime.in_flight_since.insert(
                "task-running".to_string(),
                std::time::Instant::now() - Duration::from_secs(12),
            );
            runtime.task_history.push(BackgroundTaskRecord {
                id: "task-done".to_string(),
                description: "Run cargo build".to_string(),
                status: ToolCallStatus::Finished,
                output: "    Finished dev profile [unoptimized] target(s) in 3.20s\n\
                         warning: `goble-app` (lib) generated 12 warnings"
                    .to_string(),
                elapsed: Some(Duration::from_millis(3200)),
            });
        }

        // A real artifact exists in this conversation; the terminal panel must
        // not draw it. Overview owns it, not the terminal rail.
        let conversation = "terminal-preview".to_string();
        s.pane_sessions.entry(pane).or_default().conversation_id = conversation.clone();
        s.selected_id = Some(conversation.clone());
        s.conversation_artifacts.insert(
            conversation.clone(),
            vec![Artifact {
                path: "/tmp/terminal-side-design.md".to_string(),
                display_path: "docs/terminal-side-design.md".to_string(),
                conversation_id: conversation,
                title: "Terminal side panel design".to_string(),
                preview: String::new(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
                source: ArtifactSource::Workspace,
                plan: None,
                message_id: None,
            }],
        );
        s.ensure_side_terminal();
    }
    Ok((Box::new(view), state, store_dir, workspace))
}

fn render_frame(app: &AppContext, root: &mut Box<dyn Element>) -> Vec<RenderCommand> {
    let size = window();
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(OUT_DIR);
    std::fs::create_dir_all(&out_dir)?;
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
            let (mut root, _state, _store_dir, _workspace) = build_scene(&app, scene)?;
            let commands = render_frame(&app, &mut root);
            let out = out_dir.join(format!("{}-{theme_name}.png", scene.name()));
            raster::rasterize_to_png(&assets, &app, &commands, window(), SCALE, None, &out)?;
            println!("wrote {}", out.display());
        }
    }
    Ok(())
}
