//! Dark+light previews for the terminal side panel: one terminal, no
//! Artifacts, completed task history and the task detail (exact command,
//! captured output, muted Empty log for a timer, and a long log scrolled under
//! its pinned header).
//!
//! The scenes mount the real `RootView` over a real store, seed the same
//! `UiState` the product uses (a live terminal session plus finished/running
//! task records) and rasterize one frame at the panel's production split.
//!
//! Usage: cargo run -p goble-app --example terminal_side_panel_preview
//! Output: docs/design/previews/terminal-side-{tasks,empty}-{dark,light}.png
//!         and docs/design/previews/task-detail-{output,empty,long}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use goble_app::root_view::RootView;
use goble_app::state::{Artifact, ArtifactSource, BackgroundTaskRecord, SideTabKind, UiState};
use goble_app::ui::{PaneKind, SplitDir};
use goble_app::terminal::TerminalSession;
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, SizeConstraint, ToolCall,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::platform::text_atlas::{advance_width, FontWeight};
use goble_ui::theme::FontFamily;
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
    TaskDetailOutput,
    TaskDetailEmpty,
    TaskDetailLong,
    Empty,
    CloseOneHover,
    CloseOneAfter,
    CloseTwoHover,
    CloseTwoAfter,
}

impl Scene {
    fn all() -> [Self; 9] {
        [
            Self::Tasks,
            Self::TaskDetailOutput,
            Self::TaskDetailEmpty,
            Self::TaskDetailLong,
            Self::Empty,
            Self::CloseOneHover,
            Self::CloseOneAfter,
            Self::CloseTwoHover,
            Self::CloseTwoAfter,
        ]
    }

    fn name(self) -> &'static str {
        match self {
            Self::Tasks => "terminal-side-tasks",
            Self::TaskDetailOutput => "task-detail-output",
            Self::TaskDetailEmpty => "task-detail-empty",
            Self::TaskDetailLong => "task-detail-long",
            Self::Empty => "terminal-side-empty",
            Self::CloseOneHover => "terminal-tab-close-one-hover",
            Self::CloseOneAfter => "terminal-tab-close-one-after",
            Self::CloseTwoHover => "terminal-tab-close-two-hover",
            Self::CloseTwoAfter => "terminal-tab-close-two-after",
        }
    }

    /// Every scene mounts the live terminal session.
    fn opens_terminal(self) -> bool {
        let _ = self;
        true
    }

    fn opens_detail(self) -> bool {
        matches!(
            self,
            Self::TaskDetailOutput | Self::TaskDetailEmpty | Self::TaskDetailLong
        )
    }

    fn closes_terminal(self) -> bool {
        matches!(
            self,
            Self::CloseOneHover | Self::CloseOneAfter | Self::CloseTwoHover | Self::CloseTwoAfter
        )
    }

    fn hovers_close(self) -> bool {
        matches!(self, Self::CloseOneHover | Self::CloseTwoHover)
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
        // The one terminal session the panel attaches to, live in the side
        // panel whose topbar carries the Terminal chip.
        s.pane_sessions.entry(pane).or_default().path = root_path;
        let mut close_second = None;
        if scene.closes_terminal() {
            s.terminal.borrow_mut().sessions.clear();
            s.side_tabs = vec![SideTabKind::Agent, SideTabKind::Terminal];
            s.active_side_tab = 1;
            if matches!(scene, Scene::CloseTwoHover | Scene::CloseTwoAfter) {
                let chat = s.active_pane_id;
                let mut next = s.next_pane_id;
                let first = s.spaces[0]
                    .split_with_kind(chat, SplitDir::Vertical, &mut next, PaneKind::Terminal)
                    .expect("first terminal leaf");
                let second = s.spaces[0]
                    .split_with_kind(chat, SplitDir::Vertical, &mut next, PaneKind::Terminal)
                    .expect("second terminal leaf");
                s.next_pane_id = next;
                for id in [first, second] {
                    s.pane_sessions.entry(id).or_default();
                }
                s.terminal.borrow_mut().sessions.insert(
                    first,
                    TerminalSession::preview_screen("first terminal"),
                );
                s.terminal.borrow_mut().sessions.insert(
                    second,
                    TerminalSession::preview_screen("second terminal"),
                );
                s.active_pane_id = second;
                s.side_terminal_pane = Some(second);
                close_second = Some(second);
            } else {
                s.terminal
                    .borrow_mut()
                    .sessions
                    .insert(pane, TerminalSession::preview_screen(terminal_screen()));
            }
        } else if scene.opens_terminal() {
            s.terminal
                .borrow_mut()
                .sessions
                .insert(pane, TerminalSession::preview_screen(terminal_screen()));
        }
        if !scene.closes_terminal() {
            s.side_tabs = if scene.opens_detail() {
                vec![SideTabKind::Terminal, SideTabKind::TaskOutput]
            } else {
                vec![SideTabKind::Terminal]
            };
            s.active_side_tab = s.side_tabs.len() - 1;
        }
        let _ = close_second;
        s.side_rail_open = true;
        s.side_task_output = match scene {
            Scene::TaskDetailOutput => Some("task-done".to_string()),
            Scene::TaskDetailEmpty => Some("task-timer".to_string()),
            Scene::TaskDetailLong => Some("task-long".to_string()),
            _ => None,
        };

        if scene != Scene::Empty {
            let runtime = s.pane_runtime.entry(pane).or_default();
            runtime.in_flight_tools.insert(
                "task-running".to_string(),
                ToolCall {
                    id: "task-running".to_string(),
                    name: "Shell".to_string(),
                    arguments: r#"{"command":"cargo test --lib","run_in_background":true}"#
                        .to_string(),
                    status: ToolCallStatus::Running,
                    result: None,
                    diff: None,
                    auto_approved_sensitive: false,
                },
            );
            runtime.in_flight_since.insert(
                "task-running".to_string(),
                std::time::Instant::now() - Duration::from_secs(12),
            );
            runtime.task_history.push(BackgroundTaskRecord {
                id: "task-done".to_string(),
                description: "Run cargo build".to_string(),
                command: "cargo build".to_string(),
                status: ToolCallStatus::Finished,
                output: "    Finished dev profile [unoptimized] target(s) in 3.20s\n\
                         warning: `goble-app` (lib) generated 12 warnings"
                    .to_string(),
                elapsed: Some(Duration::from_millis(3200)),
            });
            if scene == Scene::TaskDetailEmpty {
                // A timer that has not produced any output: the detail must
                // state a muted `Empty log`, never an empty terminal.
                runtime.task_history.insert(
                    0,
                    BackgroundTaskRecord {
                        id: "task-timer".to_string(),
                        description: "Wait 30 seconds".to_string(),
                        command: String::new(),
                        status: ToolCallStatus::Running,
                        output: String::new(),
                        elapsed: Some(Duration::from_secs(30)),
                    },
                );
            }
            if scene == Scene::TaskDetailLong {
                let long = (0..80)
                    .map(|index| {
                        format!("test ui::build::tests::side_panel::case_{index:03} ... ok")
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                runtime.task_history.insert(
                    0,
                    BackgroundTaskRecord {
                        id: "task-long".to_string(),
                        description: "Run cargo test --lib".to_string(),
                        command: "cargo test -p goble-app --lib side_panel".to_string(),
                        status: ToolCallStatus::Finished,
                        output: format!(
                            "running 80 tests\n{long}\ntest result: ok. 80 passed; 0 failed"
                        ),
                        elapsed: Some(Duration::from_millis(12300)),
                    },
                );
            }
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
                workspace: String::new(),
                conversation_id: conversation,
                title: "Terminal side panel design".to_string(),
                preview: String::new(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                updated_at: "2026-01-01T00:00:00Z".to_string(),
                source: ArtifactSource::Workspace,
                message_id: None,
            }],
        );
        if scene.opens_terminal() {
            s.ensure_side_terminal();
        }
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

fn render_frame_at(app: &AppContext, root: &mut Box<dyn Element>, at: Vector2F) -> Vec<RenderCommand> {
    let size = window();
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    ctx.cursor_position = at;
    ctx.cursor_inside = true;
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    let mut ctx = EventContext;
    for event in [
        DispatchedEvent::MouseDown { position: at, button: 0 },
        DispatchedEvent::MouseUp { position: at, button: 0 },
    ] {
        root.dispatch_event(&event, &mut ctx, app);
    }
}

/// Hover the side-panel Terminal chip, return the hover frame and the close
/// X's centre.
fn hover_terminal_close(
    app: &AppContext,
    root: &mut Box<dyn Element>,
) -> Option<(Vec<RenderCommand>, Vector2F)> {
    let commands = render_frame(app, root);
    let origin = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. }
            if text == "Terminal" && origin.y < goble_app::ui::chrome::CHROME_HEIGHT =>
        {
            Some(*origin)
        }
        _ => None,
    })?;
    let width = advance_width("Terminal", 12.5, FontWeight::Medium, FontFamily::System, false);
    let hover = render_frame_at(app, root, origin + vec2f(width / 2.0, 7.0));
    let close = hover.iter().find_map(|command| match command {
        RenderCommand::DrawIcon { name, origin, size, .. }
            if name == "x-close" && origin.y < goble_app::ui::chrome::CHROME_HEIGHT =>
        {
            Some(*origin + vec2f(*size / 2.0, *size / 2.0))
        }
        _ => None,
    })?;
    Some((hover, close))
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
            goble_app::ui::chrome::preview_reset_task_detail_scroll();
            let mut commands = render_frame(&app, &mut root);
            if scene == Scene::TaskDetailLong {
                // A measuring frame sets the scroll range; then the long log
                // is painted like a wheel scrolled it under the pinned header.
                goble_app::ui::chrome::preview_scroll_task_detail_to(0.4);
                commands = render_frame(&app, &mut root);
            }
            if scene.closes_terminal() {
                if let Some((hover, close)) = hover_terminal_close(&app, &mut root) {
                    if scene.hovers_close() {
                        commands = hover;
                    } else {
                        click(&mut root, &app, close);
                        commands = render_frame(&app, &mut root);
                    }
                }
            }
            let out = out_dir.join(format!("{}-{theme_name}.png", scene.name()));
            raster::rasterize_to_png(&assets, &app, &commands, window(), SCALE, None, &out)?;
            println!("wrote {}", out.display());
        }
    }
    Ok(())
}
