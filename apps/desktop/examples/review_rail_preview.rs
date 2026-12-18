//! IN: the Review tab's Files Changed rail, rendered from the real app tree.
//!
//! The sheet mounts the real `RootView` over a temporary repository and opens
//! the real side-panel Review tab. It exercises the shipped rail edge with
//! real pointer events: the default 40% share, the new 160 pt compact floor, a
//! drag to a narrow and a wide width, the hover cursor band, a tab switch that
//! keeps the dragged width, and a double-click reset back to the default. The
//! compact shots use a long basename so the elision is visible. Every image is
//! one frame of that live tree, in dark and light.
//!
//! Usage: cargo run -p goble-app --example review_rail_preview
//! Output: docs/design/previews/review-rail-{default,min,dragged-narrow,
//!         dragged-wide,hover,persisted,reset}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{PaneKind, SideTabKind, UiState};
use goble_app::ui::{Pane, Space};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, RectF, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::{ColorToken, Theme};

const WIDTH: f32 = 1000.0;
const HEIGHT: f32 = 900.0;
const SCALE: f32 = 2.0;
const SIDEBAR_WIDTH: f32 = 250.0;
const OUT_DIR: &str = "docs/design/previews";

fn window() -> Vector2F {
    vec2f(WIDTH, HEIGHT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Default,
    Min,
    DraggedNarrow,
    DraggedWide,
    Hover,
    Persisted,
    Reset,
}

impl State {
    fn all() -> [Self; 7] {
        [
            Self::Default,
            Self::Min,
            Self::DraggedNarrow,
            Self::DraggedWide,
            Self::Hover,
            Self::Persisted,
            Self::Reset,
        ]
    }

    fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Min => "min",
            Self::DraggedNarrow => "dragged-narrow",
            Self::DraggedWide => "dragged-wide",
            Self::Hover => "hover",
            Self::Persisted => "persisted",
            Self::Reset => "reset",
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

/// A real repository with staged and working-tree changes for the rail.
fn write_workspace() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::create_dir_all(root.join("src"))?;
    std::fs::create_dir_all(root.join("docs"))?;
    std::fs::write(
        root.join("src").join("panels.rs"),
        "pub struct Panels {\n    pub left: f32,\n    pub right: f32,\n}\n\nimpl Panels {\n    pub fn new() -> Self {\n        Self { left: 0.0, right: 0.0 }\n    }\n}\n",
    )?;
    std::fs::write(
        root.join("src").join("theme.rs"),
        "pub const RADIUS: f32 = 8.0;\npub const SPACING: f32 = 12.0;\n",
    )?;
    std::fs::write(root.join("README.md"), "# Review rail preview\n")?;
    git(root, &["init", "-q"])?;
    git(root, &["config", "user.email", "preview@example.com"])?;
    git(root, &["config", "user.name", "Preview"])?;
    git(root, &["add", "."])?;
    git(root, &["commit", "-q", "-m", "initial"])?;
    git(root, &["checkout", "-q", "-b", "review-rail"])?;
    std::fs::write(
        root.join("src").join("panels.rs"),
        "pub struct Panels {\n    pub left: f32,\n    pub right: f32,\n    pub gap: f32,\n    pub rail: f32,\n}\n\nimpl Panels {\n    pub fn new() -> Self {\n        Self { left: 0.0, right: 0.0, gap: 1.0, rail: 224.0 }\n    }\n\n    pub fn width(&self) -> f32 {\n        self.left + self.right + self.gap\n    }\n}\n",
    )?;
    std::fs::write(
        root.join("src").join("theme.rs"),
        "pub const RADIUS: f32 = 12.0;\npub const SPACING: f32 = 8.0;\npub const TOPBAR: f32 = 44.0;\n",
    )?;
    std::fs::write(
        root.join("docs").join("side-panels.md"),
        "# Side panels\n\nThe Review rail edge is a real drag handle.\n",
    )?;
    // A basename long enough that the 160 pt compact rail has to elide it.
    std::fs::write(
        root.join("src")
            .join("a_very_long_module_name_that_elides.rs"),
        "pub const COMPACT: bool = true;\n",
    )?;
    Ok(dir)
}

struct Preview {
    root: Box<dyn Element>,
    state: Rc<RefCell<UiState>>,
    _store: tempfile::TempDir,
    _workspace: tempfile::TempDir,
}

fn build_preview(app: &AppContext) -> anyhow::Result<Preview> {
    let store_dir = tempfile::tempdir()?;
    let workspace = write_workspace()?;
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
        s.sidebar_width = SIDEBAR_WIDTH;
        s.side_panel_maximized = true;
        s.right_sidebar_open = true;
        s.spaces = vec![Space::unnamed(Pane::Leaf {
            id: 7,
            kind: PaneKind::Diff {
                cwd: root_path.clone(),
            },
        })];
        s.active_space = 0;
        s.active_pane_id = 7;
        s.pane_sessions.entry(7).or_default();
        s.side_review = Some((7, root_path));
        s.side_tabs = vec![SideTabKind::Review];
        s.active_side_tab = 0;
        s.ensure_pane_controls();
        s.select_diff_file(7, Some("src/panels.rs".to_string()));
        s.pane_controls(7)
            .diff_expanded
            .borrow_mut()
            .insert("src/theme.rs".to_string(), false);
    }
    Ok(Preview {
        root: Box::new(view),
        state,
        _store: store_dir,
        _workspace: workspace,
    })
}

fn render(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    pointer: Option<Vector2F>,
) -> Vec<RenderCommand> {
    let _ = root.layout(
        SizeConstraint::loose(window()),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    if let Some(pointer) = pointer {
        ctx.cursor_inside = true;
        ctx.cursor_position = pointer;
    }
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn text_origin(commands: &[RenderCommand], text: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            origin,
            text: drawn,
            ..
        } if drawn == text => Some(*origin),
        _ => None,
    })
}

/// The rail's 1 px left rule, found from the section heading the real rail
/// draws.
fn rail_rule(commands: &[RenderCommand], app: &AppContext) -> Option<RectF> {
    let heading = text_origin(commands, "Staged changes")?;
    let border = app.theme.color(ColorToken::Border);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.5
                    && rect.height() >= 100.0
                    && rect.min_x() < heading.x
                    && heading.x - rect.min_x() < 40.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .max_by(|a, b| {
            a.min_x()
                .partial_cmp(&b.min_x())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// A small crosshair at the hovered rule, so the cursor-band shot names the
/// handle the real app turns into `col-resize` even though a headless raster
/// has no OS cursor.
fn crosshair(commands: &mut Vec<RenderCommand>, rule: RectF, app: &AppContext) {
    let accent = app.theme.color(ColorToken::Text);
    let x = rule.min_x() + 0.5;
    let y = rule.min_y() + rule.height() * 0.5;
    commands.push(RenderCommand::FillRect {
        rect: rectf(x - 7.0, y, 14.0, 1.0),
        color: accent,
        corner_radius: 0.0,
    });
    commands.push(RenderCommand::FillRect {
        rect: rectf(x, y - 7.0, 1.0, 14.0),
        color: accent,
        corner_radius: 0.0,
    });
}

fn save(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    commands: &[RenderCommand],
    path: &Path,
) -> anyhow::Result<()> {
    raster::rasterize_to_png(assets, app, commands, window(), SCALE, None, path)
}

fn dispatch(root: &mut Box<dyn Element>, app: &AppContext, event: DispatchedEvent) {
    let _ = root.dispatch_event(&event, &mut EventContext::default(), app);
}

/// Drag the rail's rule by `delta_x` with real pointer events, then render the
/// next frame so the shot is the shipped drag path, not a stored width.
fn drag_rule(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    delta_x: f32,
) -> (Vec<RenderCommand>, RectF) {
    let commands = render(root, app, None);
    let rule = rail_rule(&commands, app).expect("the Review rail paints");
    let start = vec2f(rule.min_x() + 0.5, rule.min_y() + rule.height() * 0.5);
    dispatch(
        root,
        app,
        DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
    );
    let end = vec2f(start.x + delta_x, start.y);
    dispatch(root, app, DispatchedEvent::MouseMove { position: end });
    dispatch(
        root,
        app,
        DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
    );
    let commands = render(root, app, None);
    let rule = rail_rule(&commands, app).expect("the dragged rail paints");
    (commands, rule)
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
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
        let Preview {
            mut root,
            state,
            _store,
            _workspace,
        } = build_preview(&app)?;
        // The diff read lands on a worker; the rail heading appears once the
        // real detail is in the snapshot.
        let mut commands = render(&mut root, &app, None);
        for _ in 0..200 {
            if rail_rule(&commands, &app).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            commands = render(&mut root, &app, None);
        }
        for state_kind in State::all() {
            // Every shot starts from the unsized default on the one Review
            // tab, then follows the real interaction the state names.
            {
                let mut s = state.borrow_mut();
                s.side_tabs = vec![SideTabKind::Review];
                s.active_side_tab = 0;
                *s.review_rail_width.borrow_mut() = 0.0;
            }
            commands = render(&mut root, &app, None);
            let default_rule = rail_rule(&commands, &app).expect("the default rail paints");
            let mut rule = default_rule;

            match state_kind {
                State::Default | State::Hover => {}
                State::Min => {
                    (commands, rule) = drag_rule(&mut root, &app, 10_000.0);
                }
                State::DraggedNarrow => {
                    (commands, rule) = drag_rule(&mut root, &app, 200.0);
                }
                State::DraggedWide => {
                    (commands, rule) = drag_rule(&mut root, &app, -160.0);
                }
                State::Persisted => {
                    let (_, before) = drag_rule(&mut root, &app, 120.0);
                    {
                        let mut s = state.borrow_mut();
                        s.side_tabs = vec![SideTabKind::Review, SideTabKind::Overview];
                        s.active_side_tab = 1;
                    }
                    let _ = render(&mut root, &app, None);
                    {
                        let mut s = state.borrow_mut();
                        s.active_side_tab = 0;
                    }
                    commands = render(&mut root, &app, None);
                    rule = rail_rule(&commands, &app).expect("the Review rail returns");
                    assert!(
                        (rule.min_x() - before.min_x()).abs() < 0.5,
                        "the dragged width survives the tab switch: {:?} vs {:?}",
                        before,
                        rule
                    );
                }
                State::Reset => {
                    let (_, wide) = drag_rule(&mut root, &app, -160.0);
                    let mid = vec2f(wide.min_x() + 0.5, wide.min_y() + wide.height() / 2.0);
                    dispatch(
                        &mut root,
                        &app,
                        DispatchedEvent::MouseDoubleClick {
                            position: mid,
                            button: 0,
                        },
                    );
                    commands = render(&mut root, &app, None);
                    rule = rail_rule(&commands, &app).expect("the reset rail paints");
                    assert!(
                        (rule.min_x() - default_rule.min_x()).abs() < 1.0,
                        "double-click resets the rail to the default: {:?} vs {:?}",
                        default_rule,
                        rule
                    );
                }
            }

            if state_kind == State::Hover {
                let pointer = vec2f(rule.min_x() + 0.5, rule.min_y() + rule.height() * 0.5);
                commands = render(&mut root, &app, Some(pointer));
                debug_assert_eq!(
                    app.window_control.cursor(),
                    goble_ui::platform::window::CursorKind::EwResize,
                    "the rail rule is the col-resize band"
                );
                crosshair(&mut commands, rule, &app);
            }

            let out = out_dir.join(format!(
                "review-rail-{}-{theme_name}.png",
                state_kind.name()
            ));
            save(&assets, &app, &commands, &out)?;
            println!(
                "review rail · {} · {theme_name} · rule x {:.1} (default {:.1})",
                state_kind.name(),
                rule.min_x(),
                default_rule.min_x()
            );
        }
    }
    Ok(())
}
