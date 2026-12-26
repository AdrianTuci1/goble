//! Design sheets for every side-panel surface, rendered from the real app tree.
//!
//! Each scene mounts the real `RootView` over a real store, opens the side
//! panel on the surface it names, and rasterizes one frame at the panel's real
//! production width. The measured variant overlays the guides that the sheet
//! documents: the 44 pt general topbar, the 36 pt tab row, the tab-chip height,
//! gap and padding, the panel content insets, the file/rail dividers and the
//! 1 pt shared boundary. The guides are painted around the bounds the frame
//! actually drew (not a mock geometry); scene labels are printed in points.
//!
//! Usage: cargo run -p goble-app --example side_panels
//! Output: docs/design/side-panels/{overview,review,file,terminal,topbar}-{dark,light}.png
//!         and the matching `-measured` variants + `metrics.txt`.
//!
//! The app is not changed by this example: it only reads/render the product
//! tree, and the only library edits are `pub` re-exports of the geometry the
//! design sheet has to quote.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{
    Artifact, ArtifactSource, PaneKind, SideTabKind, UiState, SIDE_AGENT_PANE_ID,
};
use goble_app::terminal::TerminalSession;
use goble_app::ui::chrome::{
    CHROME_HEIGHT, CHROME_TOP_PADDING, CONTROL_BUTTON_SIZE, CONTROL_ICON_SIZE, CONTROL_SPACING,
    OVERVIEW_HEADER_BOTTOM, OVERVIEW_HEADER_PADDING, OVERVIEW_MAX_WIDTH, SIDE_SECTION_LEFT_OFFSET,
    SIDE_SECTION_PADDING, SIDE_TAB_TOPBAR_HEIGHT, SIDE_TAB_TOPBAR_PADDING, TAB_FONT_SIZE, TAB_GAP,
    TAB_ICON_SIZE, TAB_PADDING_X, TAB_PADDING_Y, TAB_STRIP_SPACING,
};
use goble_app::ui::diff_panel::{
    COMMIT_CASING_RADIUS, COMMIT_HEIGHT, COMMIT_RADIUS, DIFF_PAD_BOTTOM, DIFF_PAD_TOP,
    DIFF_ROW_HEIGHT, FILE_HEADER_HEIGHT, GUTTER_DIGITS, REVIEW_RAIL_FRACTION,
    REVIEW_RAIL_MAX_WIDTH, REVIEW_RAIL_MIN_WIDTH,
};
use goble_app::ui::file_view::{LINE_BOX, LINE_FONT_SIZE, LINE_HEIGHT};
use goble_app::ui::reviewer::FILE_ROW_INSET;
use goble_app::ui::terminal::{
    FONT_SIZE as TERMINAL_FONT_SIZE, LINE_HEIGHT as TERMINAL_LINE_HEIGHT,
};
use goble_app::ui::{Pane, Space};
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, LayoutContext, PaintContext, SizeConstraint, ToolCall,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, RectF, Vector2F};
use goble_ui::platform::text_atlas::{mono_advance, FontWeight};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::{ColorToken, FontFamily, Theme};
use goble_ui::{ChatFragment, ChatMessage, ChatRole};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;
const SCALE: f32 = 2.0;
const SIDEBAR_WIDTH: f32 = 250.0;
const SIDE_SPLIT_RATIO: f32 = 0.5;
const OUT_DIR: &str = "docs/design/side-panels";

fn window() -> Vector2F {
    vec2f(WIDTH, HEIGHT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Overview,
    Review,
    File,
    Terminal,
    Topbar,
    TabsFull,
}

impl Scene {
    fn all() -> [Self; 6] {
        [
            Self::Overview,
            Self::Review,
            Self::File,
            Self::Terminal,
            Self::Topbar,
            Self::TabsFull,
        ]
    }

    fn name(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Review => "review",
            Self::File => "file",
            Self::Terminal => "terminal",
            Self::Topbar => "topbar",
            Self::TabsFull => "tabs-full",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview (main menu)",
            Self::Review => "Review panel",
            Self::File => "File panel (one file open)",
            Self::Terminal => "Terminal panel",
            Self::Topbar => "General side-panel topbar",
            Self::TabsFull => "General topbar · full tab strip (+ exactly 30 pt)",
        }
    }

    fn body_starts_below_tab_row(self) -> bool {
        !matches!(self, Self::Overview)
    }
}

// ---------------------------------------------------------------------------
// Scene construction: the real RootView with the panel in the scene's state
// ---------------------------------------------------------------------------

struct BuiltScene {
    root: Box<dyn Element>,
    state: Rc<RefCell<UiState>>,
    _store_dir: tempfile::TempDir,
    _workspace: tempfile::TempDir,
}

fn git(dir: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_workspace(scene: Scene) -> anyhow::Result<tempfile::TempDir> {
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
    std::fs::write(root.join("src").join("side_panel.rs"), side_panel_source())?;
    std::fs::write(root.join("README.md"), "# Side panel preview\n")?;

    if scene == Scene::Review {
        git(root, &["init", "-q"]);
        git(root, &["config", "user.email", "preview@example.com"]);
        git(root, &["config", "user.name", "Preview"]);
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "initial"]);
        git(root, &["checkout", "-q", "-b", "side-panels"]);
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
            "# Side panels\n\nEvery panel is measured from the real builders and rendered at its production width.\n",
        )?;
    }
    Ok(dir)
}

fn side_panel_source() -> String {
    let mut text = String::from(
        "//! Side-panel file viewer fixture.\n//!\n//! The file tab draws this with the real syntax colours and a five-digit\n//! line-number gutter, so the sheet can measure where the code column starts.\n\n",
    );
    for i in 0..44 {
        text.push_str(&format!(
            "pub fn panel_step_{i:02}(value: usize) -> usize {{\n    let scaled = value * {i};\n    scaled + {i}\n}}\n\n"
        ));
    }
    text
}

fn build_scene(app: &AppContext, scene: Scene) -> anyhow::Result<BuiltScene> {
    let store_dir = tempfile::tempdir()?;
    let workspace = write_workspace(scene)?;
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
        s.side_split_ratio = SIDE_SPLIT_RATIO;
        s.side_panel_maximized = false;
        s.right_sidebar_open = true;
        s.set_active_pane_path(root_path.clone());
        s.side_panel_anim = None;
        s.ensure_pane_controls();
        match scene {
            Scene::Overview => {
                s.side_tabs = vec![SideTabKind::Overview];
                s.active_side_tab = 0;
                seed_overview(&mut s, &root_path);
            }
            Scene::Review => {
                let pane = 7;
                s.spaces = vec![Space::unnamed(Pane::Leaf {
                    id: pane,
                    kind: PaneKind::Diff {
                        cwd: root_path.clone(),
                    },
                })];
                s.active_space = 0;
                s.active_pane_id = pane;
                s.pane_sessions.entry(pane).or_default();
                s.side_review = Some((pane, root_path.clone()));
                s.side_tabs = vec![SideTabKind::Review];
                s.active_side_tab = 0;
                s.ensure_pane_controls();
                s.select_diff_file(pane, Some("src/panels.rs".to_string()));
                // One file folded and one open, so the file cards' two states
                // are both in the sheet.
                s.pane_controls(pane)
                    .diff_expanded
                    .borrow_mut()
                    .insert("src/theme.rs".to_string(), false);
            }
            Scene::File => {
                let path = workspace.path().join("src").join("side_panel.rs");
                s.open_file_tab(path.to_string_lossy().to_string());
                s.side_file_tree_open = true;
                *s.side_file_tree_width.borrow_mut() = 252.0;
                s.active_side_tab = s
                    .side_tabs
                    .iter()
                    .position(|tab| *tab == SideTabKind::FileTab)
                    .unwrap_or(0);
            }
            Scene::Terminal => {
                // The panel's Terminal tab reads the active pane's own session,
                // so the pane itself stays a chat: only the side panel paints
                // the shell in this sheet, and one right-click cannot open a
                // second menu in the main pane.
                let pane = s.active_pane_id;
                s.pane_sessions.entry(pane).or_default();
                s.terminal
                    .borrow_mut()
                    .sessions
                    .insert(pane, TerminalSession::preview_screen(terminal_screen()));
                s.pane_terminal_scroll.remove(&pane);
                s.composer_focused = false;
                s.side_rail_open = false;
                s.side_tabs = vec![SideTabKind::Terminal];
                s.active_side_tab = 0;
            }
            Scene::Topbar => {
                s.side_tabs = vec![
                    SideTabKind::Terminal,
                    SideTabKind::Agent,
                    SideTabKind::Files,
                    SideTabKind::Review,
                ];
                s.side_file = None;
                s.side_file_tab = None;
                s.active_side_tab = 2;
            }
            Scene::TabsFull => {
                // Six distinct kinds at a narrow split overflow the measured
                // strip, so the shot proves the `+` stops exactly 30 pt before
                // the window controls and the chips clip/scroll behind it.
                s.side_split_ratio = 0.33;
                s.side_tabs = vec![
                    SideTabKind::Terminal,
                    SideTabKind::Agent,
                    SideTabKind::Files,
                    SideTabKind::Review,
                    SideTabKind::Browser,
                    SideTabKind::TaskOutput,
                ];
                s.side_file = None;
                s.side_file_tab = None;
                s.active_side_tab = 2;
            }
        }
        s.ensure_pane_controls();
    }
    Ok(BuiltScene {
        root: Box::new(view),
        state,
        _store_dir: store_dir,
        _workspace: workspace,
    })
}

fn seed_overview(s: &mut UiState, root: &str) {
    // Real side questions: the Overview reads the side conversation's user rows.
    let questions = [
        "Why does the topbar keep a 4 pt quiet band?",
        "Show the review rail at its 40% share",
        "Which token names the panel boundary?",
    ];
    s.pane_runtime
        .entry(SIDE_AGENT_PANE_ID)
        .or_default()
        .messages = questions
        .iter()
        .map(|question| {
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text((*question).to_string())],
            )
        })
        .collect::<Vec<_>>()
        .into();

    // Real background tasks: the Background Tasks section lists the pane's own
    // DSH-detached shell runs (`run_in_background: true`), never a fixture.
    let pane = s.active_pane_id;
    let runtime = s.pane_runtime.entry(pane).or_default();
    for (id, name, args) in [
        (
            "call-panels",
            "bash",
            r#"{"command":"cargo run -p goble-app --example side_panels","run_in_background":true}"#,
        ),
        (
            "call-sheet",
            "bash",
            r#"{"command":"cargo test -p goble-app --lib side_panel","run_in_background":true}"#,
        ),
    ] {
        runtime.in_flight_tools.insert(
            id.to_string(),
            ToolCall {
                id: id.to_string(),
                name: name.to_string(),
                arguments: args.to_string(),
                status: ToolCallStatus::Running,
                result: None,
                diff: None,
                auto_approved_sensitive: false,
            },
        );
    }

    // One real artifact record, so the Artifacts section shows its count badge.
    let conversation = "side-panel-preview".to_string();
    s.pane_sessions.entry(pane).or_default().conversation_id = conversation.clone();
    s.selected_id = Some(conversation.clone());
    s.conversation_artifacts.insert(
        conversation.clone(),
        vec![Artifact {
            path: format!("{root}/docs/side-panels.md"),
            display_path: "docs/side-panels.md".to_string(),
            workspace: String::new(),
            conversation_id: conversation,
            title: "Side panel design sheet".to_string(),
            preview: "Rendered from the real builders, in dark and light.".to_string(),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
            source: ArtifactSource::Workspace,
            message_id: None,
        }],
    );
}

fn terminal_screen() -> &'static str {
    "user@goble ~/goble % cargo test -p goble-app --lib side_panel\r\n\
     running 24 tests\r\n\
     test ui::build::the_side_panel_content_follows_the_selected_tab ... ok\r\n\
     test ui::build::the_empty_side_panel_shows_the_start_surface_and_add_button ... ok\r\n\
     test ui::build::a_side_tab_chip_click_selects_that_tab ... ok\r\n\
     test ui::build::the_add_button_is_pinned_beside_the_scrolling_chips ... ok\r\n\
     test ui::build::a_side_file_tab_draws_its_viewer_flush_to_the_tab ... ok\r\n\
     test result: ok. 24 passed; 0 failed; 0 ignored\r\n\
     user@goble ~/goble % git status --short\r\n\
      M apps/desktop/src/ui/chrome.rs\r\n\
      M apps/desktop/src/ui/side_tabs.rs\r\n\
      M apps/desktop/src/ui/diff_panel.rs\r\n\
     user@goble ~/goble % cargo run -p goble-app --example side_panels\r\n\
     wrote docs/design/side-panels/terminal-dark.png\r\n\
     user@goble ~/goble % "
}

// ---------------------------------------------------------------------------
// One frame
// ---------------------------------------------------------------------------

fn render_frame(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    cursor: Option<Vector2F>,
) -> Vec<RenderCommand> {
    let size = window();
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    if let Some(cursor) = cursor {
        ctx.cursor_position = cursor;
        ctx.cursor_inside = true;
    }
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn dispatch(root: &mut Box<dyn Element>, app: &AppContext, events: &[DispatchedEvent]) {
    let mut ctx = goble_ui::elements::EventContext::default();
    for event in events {
        let _ = root.dispatch_event(event, &mut ctx, app);
    }
}

// ---------------------------------------------------------------------------
// Measurements read off the frame
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Metrics {
    boundary_x: f32,
    general_section_left: f32,
    panel_top: f32,
    panel_right: f32,
    panel_bottom: f32,
    selected_chip: Option<RectF>,
    search_field: Option<RectF>,
    inner_divider: Option<f32>,
    first_file_name_y: Option<f32>,
    first_diff_y: Option<f32>,
    gutter: Option<(f32, f32, f32)>, // x, first y, pitch
    first_body_text: Option<Vector2F>,
    copy_text: Option<Vector2F>,
    paste_text: Option<Vector2F>,
    plus: Option<RectF>,
    maximize: Option<RectF>,
    close: Option<RectF>,
    first_file_row_text_x: Option<f32>,
}

fn contains_color(app: &AppContext, color: goble_ui::ColorU, token: ColorToken) -> bool {
    color == app.theme.color(token)
}

fn translate_rect(rect: RectF, dx: f32, dy: f32) -> RectF {
    rectf(
        rect.min_x() + dx,
        rect.min_y() + dy,
        rect.width(),
        rect.height(),
    )
}

fn detect_metrics(commands: &[RenderCommand], app: &AppContext, scene: Scene) -> Metrics {
    let size = window();
    let border = app.theme.color(ColorToken::Border);
    let selected = app.theme.color(ColorToken::Selected);
    let surface_raised = app.theme.color(ColorToken::SurfaceRaised);

    let boundary_x = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.2
                    && rect.height() > size.y * 0.4
                    && rect.min_x() > size.x * 0.5 =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .min_by(|a, b| a.total_cmp(b))
        .unwrap_or(811.5);
    // The topbar's split handle paints a short 1 pt rule centred in its 9 pt
    // hit band; the general side-panel section starts 5 pt after that rule.
    // Read the frame's own rule instead of re-deriving the body split, so the
    // guide lands on the section edge the chips were really laid out from.
    let general_section_left = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.2
                    && (24.0..=28.0).contains(&rect.height())
                    && rect.min_y() < CHROME_HEIGHT
                    && rect.min_x() > boundary_x =>
            {
                Some(rect.min_x() + 5.0)
            }
            _ => None,
        })
        .unwrap_or(boundary_x + SIDE_SECTION_LEFT_OFFSET);
    let panel_right = size.x - goble_app::ui::shell::WORKSPACE_MARGIN;
    let panel_bottom = size.y - goble_app::ui::shell::WORKSPACE_MARGIN;
    let panel_top = CHROME_HEIGHT;

    let selected_chip = commands.iter().find_map(|command| match command {
        RenderCommand::FillRect { rect, color, .. }
            if *color == selected
                && rect.min_y() < CHROME_HEIGHT
                && (18.0..=32.0).contains(&rect.height())
                && rect.width() > 20.0
                && rect.min_x() > boundary_x =>
        {
            Some(*rect)
        }
        _ => None,
    });

    // The bound search field is the only large stroke in the panel's first
    // screenful; its own `SearchInput` casing draws it.
    let search_field = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::StrokeRect { rect, .. }
                if rect.min_y() > panel_top
                    && (30.0..=52.0).contains(&rect.height())
                    && rect.width() > (panel_right - boundary_x) * 0.5
                    && rect.min_x() >= boundary_x =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .min_by(|a, b| a.min_y().total_cmp(&b.min_y()));

    let inner_divider = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.2
                    && rect.height() > (panel_bottom - panel_top) * 0.3
                    && rect.min_x() > boundary_x + 80.0
                    && rect.max_x() < panel_right - 2.0 =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .max_by(|a, b| a.total_cmp(b));

    let text = |predicate: &dyn Fn(&str) -> bool, after_y: f32, before_y: f32| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if origin.x >= boundary_x
                    && origin.x <= panel_right
                    && origin.y >= after_y
                    && origin.y <= before_y
                    && predicate(text) =>
            {
                Some(*origin)
            }
            _ => None,
        })
    };

    let first_file_name_y =
        text(&|text| text == "panels.rs", panel_top, panel_bottom).map(|origin| origin.y);
    let first_file_row_text_x =
        text(&|text| text == "panels.rs", panel_top, panel_bottom).map(|origin| origin.x);
    let first_diff_y = text(
        &|text| text.contains("fn build_panels") || text.contains("pub struct Panels"),
        panel_top + SIDE_TAB_TOPBAR_HEIGHT,
        panel_bottom,
    )
    .map(|origin| origin.y);

    let mut gutters: Vec<Vector2F> = if scene == Scene::File {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.y > panel_top + SIDE_TAB_TOPBAR_HEIGHT
                        && origin.x >= boundary_x
                        && text.trim().chars().all(|ch| ch.is_ascii_digit())
                        && text.trim().chars().count() >= 1 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .collect()
    } else {
        Vec::new()
    };
    gutters.sort_by(|a, b| a.y.total_cmp(&b.y));
    let gutter = gutters.first().map(|first| {
        let pitch = gutters
            .iter()
            .find(|next| next.y > first.y + 4.0)
            .map(|next| next.y - first.y)
            .unwrap_or(LINE_BOX);
        (first.x, first.y, pitch)
    });

    let first_body_text = text(
        &|text| !text.trim().is_empty() && !text.starts_with(' '),
        panel_top + SIDE_TAB_TOPBAR_HEIGHT + 10.0,
        panel_bottom,
    );

    let copy_text = text(&|text| text == "Copy", panel_top, panel_bottom);
    let paste_text = text(&|text| text == "Paste", panel_top, panel_bottom);

    let icon_rect = |name: &str, size: f32| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                origin,
                name: drawn,
                size: drawn_size,
                ..
            } if drawn == name && origin.y < CHROME_HEIGHT && origin.x > boundary_x => {
                let inset = (size - *drawn_size) / 2.0;
                Some(rectf(origin.x - inset, origin.y - inset, size, size))
            }
            _ => None,
        })
    };
    let plus = icon_rect("plus", 28.0);
    let maximize = icon_rect("fullscreen-enter", CONTROL_BUTTON_SIZE)
        .or_else(|| icon_rect("fullscreen-exit", CONTROL_BUTTON_SIZE));
    let close = icon_rect("panel-right-filled", CONTROL_BUTTON_SIZE)
        .or_else(|| icon_rect("panel-right-outline", CONTROL_BUTTON_SIZE));

    let _ = (surface_raised, contains_color);
    Metrics {
        boundary_x,
        general_section_left,
        panel_top,
        panel_right,
        panel_bottom,
        selected_chip,
        search_field,
        inner_divider,
        first_file_name_y,
        first_diff_y,
        gutter,
        first_body_text,
        copy_text,
        paste_text,
        plus,
        maximize,
        close,
        first_file_row_text_x,
    }
}

// ---------------------------------------------------------------------------
// Command translation and guide painting
// ---------------------------------------------------------------------------

fn translate_commands(commands: &mut [RenderCommand], dx: f32, dy: f32) {
    let move_rect = |rect: RectF| translate_rect(rect, dx, dy);
    for command in commands {
        match command {
            RenderCommand::FillRect { rect, .. }
            | RenderCommand::FillRectFadeRight { rect, .. }
            | RenderCommand::FillRectFadeLeft { rect, .. }
            | RenderCommand::FillRectFadeTop { rect, .. }
            | RenderCommand::FillRectFadeBottom { rect, .. }
            | RenderCommand::FillRectRadial { rect, .. }
            | RenderCommand::StrokeRect { rect, .. }
            | RenderCommand::DrawImage { rect, .. } => *rect = move_rect(*rect),
            RenderCommand::DrawText { origin, .. } | RenderCommand::DrawIcon { origin, .. } => {
                origin.x += dx;
                origin.y += dy;
            }
            RenderCommand::ClipRect(rect) => *rect = move_rect(*rect),
            RenderCommand::PopClip => {}
        }
    }
}

fn guide_color(app: &AppContext) -> goble_ui::ColorU {
    app.theme
        .color(ColorToken::Focus)
        .mix(&app.theme.color(ColorToken::Bg), 0.42)
}
fn guide_ink(app: &AppContext) -> goble_ui::ColorU {
    app.theme
        .color(ColorToken::Text)
        .mix(&app.theme.color(ColorToken::Focus), 0.55)
}
fn guide_bg(app: &AppContext) -> goble_ui::ColorU {
    app.theme.color(ColorToken::Bg)
}
fn dim_ink(app: &AppContext) -> goble_ui::ColorU {
    app.theme.color(ColorToken::Muted)
}

fn hline(r: &mut Renderer, app: &AppContext, x: f32, y: f32, w: f32) {
    r.fill_rect(rectf(x, y, w.max(0.0), 0.8), guide_color(app));
}
fn vline(r: &mut Renderer, app: &AppContext, x: f32, y: f32, h: f32) {
    r.fill_rect(rectf(x, y, 0.8, h.max(0.0)), guide_color(app));
}
fn dashed_h(r: &mut Renderer, app: &AppContext, x: f32, y: f32, w: f32) {
    let mut at = x;
    while at < x + w {
        let seg = 3.0f32.min(x + w - at);
        r.fill_rect(rectf(at, y, seg, 0.7), guide_color(app));
        at += 6.0;
    }
}
fn dashed_v(r: &mut Renderer, app: &AppContext, x: f32, y: f32, h: f32) {
    let mut at = y;
    while at < y + h {
        let seg = 3.0f32.min(y + h - at);
        r.fill_rect(rectf(x, at, 0.7, seg), guide_color(app));
        at += 6.0;
    }
}

fn tag(r: &mut Renderer, app: &AppContext, x: f32, y: f32, text: &str) {
    let width = text.chars().count() as f32 * 4.45;
    r.fill_rect(rectf(x - 2.0, y - 1.0, width + 4.0, 10.5), guide_bg(app));
    r.draw_text_weighted(
        vec2f(x, y),
        text,
        8.5,
        guide_ink(app),
        f32::INFINITY,
        FontWeight::Medium,
    );
}

fn micro_tag(r: &mut Renderer, app: &AppContext, x: f32, y: f32, text: &str) {
    let width = text.chars().count() as f32 * 4.05;
    r.fill_rect(rectf(x - 2.0, y - 1.0, width + 4.0, 9.5), guide_bg(app));
    r.draw_text_with_font(
        vec2f(x, y),
        text,
        8.0,
        dim_ink(app),
        f32::INFINITY,
        1.2,
        FontWeight::Regular,
        FontFamily::Mono,
        false,
    );
}

fn corner_marks(r: &mut Renderer, app: &AppContext, b: RectF) {
    let c = guide_color(app);
    let len = 6.0;
    for (x, y, sx, sy) in [
        (b.min_x(), b.min_y(), 1.0, 1.0),
        (b.max_x(), b.min_y(), -1.0, 1.0),
        (b.min_x(), b.max_y(), 1.0, -1.0),
        (b.max_x(), b.max_y(), -1.0, -1.0),
    ] {
        r.fill_rect(rectf(x, y, len * sx, 0.8), c);
        r.fill_rect(rectf(x, y, 0.8, len * sy), c);
    }
}

fn outline(r: &mut Renderer, app: &AppContext, b: RectF) {
    hline(r, app, b.min_x(), b.min_y(), b.width());
    hline(r, app, b.min_x(), b.max_y(), b.width());
    vline(r, app, b.min_x(), b.min_y(), b.height());
    vline(r, app, b.max_x(), b.min_y(), b.height());
}

fn dim_line_h(r: &mut Renderer, app: &AppContext, x1: f32, x2: f32, y: f32, text: &str) {
    hline(r, app, x1, y, x2 - x1);
    vline(r, app, x1, y - 3.0, 6.0);
    vline(r, app, x2, y - 3.0, 6.0);
    let width = text.chars().count() as f32 * 4.45;
    tag(
        r,
        app,
        x1 + ((x2 - x1) - width).max(0.0) / 2.0,
        y - 11.0,
        text,
    );
}

fn dim_line_v(r: &mut Renderer, app: &AppContext, x: f32, y1: f32, y2: f32, text: &str) {
    vline(r, app, x, y1, y2 - y1);
    hline(r, app, x - 3.0, y1, 6.0);
    hline(r, app, x - 3.0, y2, 6.0);
    tag(r, app, x - 44.0, y1 + (y2 - y1) / 2.0, text);
}

fn paint_guides(
    app: &AppContext,
    scene: Scene,
    metrics: &Metrics,
    canvas: Vector2F,
    left: f32,
    top: f32,
) -> Vec<RenderCommand> {
    let mut r = Renderer::new();
    let panel = rectf(
        left,
        top,
        metrics.panel_right - metrics.boundary_x,
        metrics.panel_bottom - top,
    );
    corner_marks(&mut r, app, panel);
    dim_line_h(
        &mut r,
        app,
        panel.min_x(),
        panel.max_x(),
        panel.min_y() - 16.0,
        &format!("panel {:.1} pt · real width", panel.width()),
    );
    dim_line_v(
        &mut r,
        app,
        panel.min_x() - 14.0,
        panel.min_y(),
        panel.max_y(),
        &format!("H {:.0}", panel.height()),
    );

    // The shared boundary is the panel's leading edge; the 1 pt hairline is the
    // only separator between the main card and this panel.
    vline(&mut r, app, panel.min_x(), panel.min_y(), panel.height());
    dashed_v(
        &mut r,
        app,
        panel.min_x() + SIDE_SECTION_PADDING,
        panel.min_y(),
        panel.height(),
    );
    micro_tag(
        &mut r,
        app,
        panel.min_x() - 62.0,
        panel.max_y() - 20.0,
        "boundary 1 pt",
    );

    // GP: the general topbar's own symmetric inset. The side section starts
    // `SIDE_SECTION_LEFT_OFFSET` right of the boundary and ends at the window
    // edge (`panel.max_x() + WORKSPACE_MARGIN`), so these two dashed lines are
    // the real 10 pt margins the chips and window controls are laid out in.
    let window_right = panel.max_x() + goble_app::ui::shell::WORKSPACE_MARGIN;
    let general_left_x = metrics.general_section_left + SIDE_SECTION_PADDING;
    let general_right_x = window_right - SIDE_SECTION_PADDING;
    dashed_v(&mut r, app, general_left_x, panel.min_y(), CHROME_HEIGHT);
    dashed_v(&mut r, app, general_right_x, panel.min_y(), CHROME_HEIGHT);
    micro_tag(
        &mut r,
        app,
        general_left_x + 2.0,
        panel.min_y() + 8.0,
        "general pad 10",
    );
    micro_tag(
        &mut r,
        app,
        general_right_x - 66.0,
        panel.min_y() + 8.0,
        "pad 10",
    );

    // General topbar (44) and the tab row each content tab owns below it (36).
    dashed_h(
        &mut r,
        app,
        panel.min_x(),
        panel.min_y() + CHROME_HEIGHT,
        panel.width(),
    );
    tag(
        &mut r,
        app,
        panel.max_x() + 12.0,
        panel.min_y() + CHROME_HEIGHT - 4.0,
        &format!("topbar {CHROME_HEIGHT:.0}"),
    );
    micro_tag(
        &mut r,
        app,
        panel.min_x() + 4.0,
        panel.min_y() + CHROME_HEIGHT - 4.0,
        &format!("content band {:.0}", CHROME_HEIGHT - CHROME_TOP_PADDING),
    );
    if scene.body_starts_below_tab_row() {
        let y = panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT;
        dashed_h(&mut r, app, panel.min_x(), y, panel.width());
        tag(
            &mut r,
            app,
            panel.max_x() + 12.0,
            y - 4.0,
            &format!("tab row {SIDE_TAB_TOPBAR_HEIGHT:.0}"),
        );
        // GP: the Review/File/Terminal content topbars share the general
        // bar's 10 pt inset on both sides; draw them through the row so the
        // title and trailing controls visibly start/end on the guides.
        if matches!(scene, Scene::Review | Scene::File | Scene::Terminal) {
            let content_y = panel.min_y() + CHROME_HEIGHT;
            let content_left_x = panel.min_x() + SIDE_TAB_TOPBAR_PADDING;
            let content_right_x = panel.max_x() - SIDE_TAB_TOPBAR_PADDING;
            dashed_v(
                &mut r,
                app,
                content_left_x,
                content_y,
                SIDE_TAB_TOPBAR_HEIGHT,
            );
            dashed_v(
                &mut r,
                app,
                content_right_x,
                content_y,
                SIDE_TAB_TOPBAR_HEIGHT,
            );
            micro_tag(
                &mut r,
                app,
                content_left_x + 2.0,
                content_y - 5.0,
                "content pad 10 / 10",
            );
        }
    }

    // The selected chip is a real painted fill: its box gives the chip height
    // and the padding to the icon without re-deriving the widget.
    if let Some(chip) = metrics.selected_chip {
        outline(&mut r, app, chip);
        tag(
            &mut r,
            app,
            chip.max_x() + 8.0,
            chip.min_y() - 2.0,
            &format!("tab {:.0} · pad {TAB_PADDING_X:.0}", chip.height()),
        );
        micro_tag(
            &mut r,
            app,
            chip.min_x() + 2.0,
            chip.max_y() + 4.0,
            &format!("icon {TAB_ICON_SIZE:.0} · gap {TAB_GAP:.0} · {TAB_FONT_SIZE:.1} pt"),
        );
        let gap = rectf(chip.max_x(), chip.min_y(), TAB_STRIP_SPACING, chip.height());
        outline(&mut r, app, gap);
        micro_tag(
            &mut r,
            app,
            gap.max_x() + 4.0,
            gap.max_y() - 4.0,
            &format!("gap {TAB_STRIP_SPACING:.0}"),
        );
    }
    if let Some(plus) = metrics.plus {
        outline(&mut r, app, plus);
        micro_tag(
            &mut r,
            app,
            plus.max_x() + 5.0,
            plus.max_y(),
            "add 28 · r 7",
        );
    }
    if let Some(max) = metrics.maximize {
        outline(&mut r, app, max);
        micro_tag(
            &mut r,
            app,
            max.min_x() - 2.0,
            max.max_y() + 5.0,
            &format!("control {CONTROL_BUTTON_SIZE:.0} · icon {CONTROL_ICON_SIZE:.0} · gap {CONTROL_SPACING:.0}"),
        );
    }
    if let Some(close) = metrics.close {
        outline(&mut r, app, close);
    }

    match scene {
        Scene::Overview => {
            if let Some(field) = metrics.search_field {
                outline(&mut r, app, field);
                micro_tag(
                    &mut r,
                    app,
                    field.min_x() + 4.0,
                    field.min_y() - 4.0,
                    &format!(
                        "field {:.0} · inset {:.0}",
                        field.height(),
                        OVERVIEW_HEADER_PADDING
                    ),
                );
                let list_top = field.max_y() + OVERVIEW_HEADER_BOTTOM;
                dashed_h(&mut r, app, panel.min_x(), list_top, panel.width());
                tag(
                    &mut r,
                    app,
                    panel.max_x() + 12.0,
                    list_top - 4.0,
                    &format!("header→list {OVERVIEW_HEADER_BOTTOM:.0}"),
                );
            }
            tag(
                &mut r,
                app,
                panel.max_x() + 12.0,
                panel.min_y() + CHROME_HEIGHT + 30.0,
                &format!(
                    "content column {:.0} max · pad {OVERVIEW_HEADER_PADDING:.0}",
                    OVERVIEW_MAX_WIDTH
                ),
            );
            if let Some(first) = metrics.first_body_text {
                dashed_h(&mut r, app, panel.min_x(), first.y - 4.0, panel.width());
                micro_tag(
                    &mut r,
                    app,
                    panel.min_x() + OVERVIEW_HEADER_PADDING,
                    first.y - 14.0,
                    "action rows · pad 6 × 4 · gap 4",
                );
            }
        }
        Scene::Review => {
            if let Some(divider) = metrics.inner_divider {
                dashed_v(
                    &mut r,
                    app,
                    divider,
                    panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT,
                    panel.max_y() - (panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT),
                );
                let rail = panel.max_x() - divider;
                micro_tag(
                    &mut r,
                    app,
                    divider + 4.0,
                    panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT + 14.0,
                    &format!(
                        "files rail {rail:.0} · {:.0}% (clamp {REVIEW_RAIL_MIN_WIDTH:.0}-{REVIEW_RAIL_MAX_WIDTH:.0})",
                        REVIEW_RAIL_FRACTION * 100.0
                    ),
                );
            }
            if let (Some(y), Some(x)) = (metrics.first_file_name_y, metrics.first_file_row_text_x) {
                dashed_h(&mut r, app, panel.min_x(), y - 4.0, panel.width());
                micro_tag(
                    &mut r,
                    app,
                    x,
                    y - 12.0,
                    &format!("file row {FILE_HEADER_HEIGHT:.0} · inset {FILE_ROW_INSET:.0}"),
                );
            }
            if let Some(y) = metrics.first_diff_y {
                dashed_h(&mut r, app, panel.min_x(), y - 4.0, panel.width());
                micro_tag(
                    &mut r,
                    app,
                    panel.min_x() + 8.0,
                    y - 13.0,
                    &format!("diff pad {DIFF_PAD_TOP:.0}/{DIFF_PAD_BOTTOM:.0} · row {DIFF_ROW_HEIGHT:.1}"),
                );
            }
            tag(
                &mut r,
                app,
                panel.max_x() + 12.0,
                panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT + 40.0,
                &format!("commit {COMMIT_HEIGHT:.0} · r {COMMIT_RADIUS:.0} · casing {COMMIT_CASING_RADIUS:.0}"),
            );
        }
        Scene::File => {
            if let Some(divider) = metrics.inner_divider {
                let tree = panel.max_x() - divider;
                dashed_v(
                    &mut r,
                    app,
                    divider,
                    panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT,
                    panel.max_y() - (panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT),
                );
                micro_tag(
                    &mut r,
                    app,
                    divider + 4.0,
                    panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT + 14.0,
                    &format!("tree {tree:.0} · divider 1"),
                );
            }
            if let Some((x, y, pitch)) = metrics.gutter {
                dashed_v(
                    &mut r,
                    app,
                    x,
                    panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT,
                    panel.max_y() - (panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT),
                );
                micro_tag(
                    &mut r,
                    app,
                    x + 3.0,
                    y - 10.0,
                    &format!("gutter {GUTTER_DIGITS} digits · viewer flush 0 · line {pitch:.0}"),
                );
                micro_tag(
                    &mut r,
                    app,
                    panel.min_x() + 4.0,
                    panel.max_y() - 18.0,
                    &format!(
                        "mono {LINE_FONT_SIZE:.0} pt · line-height {LINE_HEIGHT:.2} · box {LINE_BOX:.0}"
                    ),
                );
            }
        }
        Scene::Terminal => {
            let body_y = panel.min_y() + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT;
            dashed_h(&mut r, app, panel.min_x(), body_y, panel.width());
            micro_tag(
                &mut r,
                app,
                panel.min_x() + 4.0,
                body_y + 10.0,
                &format!(
                    "grid flush 0 · mono {TERMINAL_FONT_SIZE:.0} pt · row {:.1} · cell {:.2}",
                    TERMINAL_FONT_SIZE * TERMINAL_LINE_HEIGHT,
                    mono_advance(TERMINAL_FONT_SIZE, FontWeight::Regular)
                ),
            );
            if let Some(copy) = metrics.copy_text {
                let paste = metrics.paste_text.unwrap_or(copy);
                let menu = rectf(
                    copy.x - 8.0,
                    copy.y - 8.0,
                    (paste.x - copy.x).max(140.0) + 16.0,
                    (paste.y - copy.y).max(20.0) + 18.0,
                );
                outline(&mut r, app, menu);
                micro_tag(
                    &mut r,
                    app,
                    menu.min_x(),
                    menu.min_y() - 5.0,
                    "Copy/Paste menu",
                );
            }
            if let Some(first) = metrics.first_body_text {
                vline(&mut r, app, first.x, body_y, panel.max_y() - body_y);
            }
        }
        Scene::Topbar | Scene::TabsFull => {
            tag(
                &mut r,
                app,
                panel.max_x() + 12.0,
                panel.min_y() + 52.0,
                &format!(
                    "side pad {SIDE_SECTION_PADDING:.0} / {SIDE_SECTION_PADDING:.0} · strip gap {TAB_STRIP_SPACING:.0}"
                ),
            );
            micro_tag(
                &mut r,
                app,
                panel.min_x() + 4.0,
                panel.min_y() + 7.0,
                &format!("chip pad {TAB_PADDING_X:.0} × {TAB_PADDING_Y:.0}"),
            );
        }
    }

    tag(
        &mut r,
        app,
        panel.min_x() - 150.0,
        canvas.y - 30.0,
        "Guides: measured frame bounds · labels in pt",
    );
    r.commands().to_vec()
}

// ---------------------------------------------------------------------------
// Scene render
// ---------------------------------------------------------------------------

struct Shot {
    commands: Vec<RenderCommand>,
    metrics: Metrics,
}

fn render_scene(app: &AppContext, scene: Scene) -> anyhow::Result<Shot> {
    let BuiltScene {
        mut root,
        state,
        _store_dir,
        _workspace,
    } = build_scene(app, scene)?;
    // The tree is built before a frame has measured itself: the first pass
    // records the window size, pane bounds and scroll viewports the second pass
    // draws with. This is the same two-pass order the real window runs.
    let _ = render_frame(&mut root, app, None);
    let _ = render_frame(&mut root, app, None);
    let mut commands = render_frame(&mut root, app, None);
    let mut metrics = detect_metrics(&commands, app, scene);

    match scene {
        Scene::Terminal => {
            let body_top = metrics.panel_top + CHROME_HEIGHT + SIDE_TAB_TOPBAR_HEIGHT;
            let start = metrics
                .first_body_text
                .map(|origin| vec2f(origin.x + 2.0, origin.y + 5.0))
                .unwrap_or_else(|| vec2f(metrics.boundary_x + 28.0, body_top + 80.0));
            let end = vec2f((start.x + 230.0).min(metrics.panel_right - 30.0), start.y);
            dispatch(
                &mut root,
                app,
                &[
                    DispatchedEvent::MouseDown {
                        position: start,
                        button: 0,
                    },
                    DispatchedEvent::MouseMove { position: end },
                    DispatchedEvent::MouseUp {
                        position: end,
                        button: 0,
                    },
                    DispatchedEvent::MouseDown {
                        position: end,
                        button: 1,
                    },
                ],
            );
            commands = render_frame(&mut root, app, None);
            metrics = detect_metrics(&commands, app, scene);
        }
        Scene::Topbar | Scene::TabsFull => {
            // Hover the last chip so its close affordance is in the shot; the
            // pointer position is the chip text the real element drew.
            let cursor = commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Review" && origin.y < CHROME_HEIGHT =>
                {
                    Some(*origin + vec2f(8.0, 7.0))
                }
                _ => None,
            });
            commands = render_frame(&mut root, app, cursor);
            metrics = detect_metrics(&commands, app, scene);
        }
        _ => {}
    }
    let _ = state;
    Ok(Shot { commands, metrics })
}

fn save_shot(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    scene: Scene,
    shot: &Shot,
    out: &Path,
    measured: bool,
) -> anyhow::Result<()> {
    let left = if measured { 170.0 } else { 80.0 };
    let top = if measured { 44.0 } else { 16.0 };
    let right = if measured { 210.0 } else { 16.0 };
    let bottom = if measured { 82.0 } else { 16.0 };
    let dx = left - shot.metrics.boundary_x;
    let dy = top;
    let canvas = vec2f(
        left + (shot.metrics.panel_right - shot.metrics.boundary_x) + right,
        top + HEIGHT + bottom,
    );
    let mut commands = shot.commands.clone();
    translate_commands(&mut commands, dx, dy);
    if measured {
        let mut shifted = shot.metrics.clone();
        shifted.boundary_x += dx;
        shifted.general_section_left += dx;
        shifted.panel_right += dx;
        shifted.panel_bottom += dy;
        shifted.panel_top += dy;
        shifted.selected_chip = shifted.selected_chip.map(|r| translate_rect(r, dx, dy));
        shifted.search_field = shifted.search_field.map(|r| translate_rect(r, dx, dy));
        shifted.inner_divider = shifted.inner_divider.map(|x| x + dx);
        shifted.first_file_name_y = shifted.first_file_name_y.map(|y| y + dy);
        shifted.first_diff_y = shifted.first_diff_y.map(|y| y + dy);
        shifted.gutter = shifted.gutter.map(|(x, y, pitch)| (x + dx, y + dy, pitch));
        shifted.first_body_text = shifted.first_body_text.map(|p| p + vec2f(dx, dy));
        shifted.copy_text = shifted.copy_text.map(|p| p + vec2f(dx, dy));
        shifted.paste_text = shifted.paste_text.map(|p| p + vec2f(dx, dy));
        shifted.plus = shifted.plus.map(|r| translate_rect(r, dx, dy));
        shifted.maximize = shifted.maximize.map(|r| translate_rect(r, dx, dy));
        shifted.close = shifted.close.map(|r| translate_rect(r, dx, dy));
        shifted.first_file_row_text_x = shifted.first_file_row_text_x.map(|x| x + dx);
        let guides = paint_guides(app, scene, &shifted, canvas, left, top);
        commands.extend(guides);
    }
    raster::rasterize_to_png(assets, app, &commands, canvas, SCALE, None, out)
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
    let mut metrics_report = String::from(
        "scene\ttheme\tpanel_width\tpanel_height\tboundary_x\tgeneral_topbar\ttab_row\tchip_height\tsearch_w\tsearch_h\tinner_divider\tsecondary_column\tgutter_pitch\n",
    );

    for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        app.set_window_size(window());
        for scene in Scene::all() {
            let shot = render_scene(&app, scene)?;
            let m = &shot.metrics;
            let search = m
                .search_field
                .map(|rect| (format!("{:.1}", rect.width()), format!("{:.1}", rect.height())))
                .unwrap_or_else(|| ("-".to_string(), "-".to_string()));
            let secondary = m
                .inner_divider
                .map(|divider| match scene {
                    Scene::Review => format!("rail {:.1}", m.panel_right - divider),
                    Scene::File => format!("tree {:.1}", m.panel_right - divider),
                    _ => format!("divider {divider:.1}"),
                })
                .unwrap_or_else(|| "-".to_string());
            metrics_report.push_str(&format!(
                "{}\t{}\t{:.1}\t{:.1}\t{:.1}\t{:.0}\t{:.0}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                scene.name(),
                theme_name,
                m.panel_right - m.boundary_x,
                m.panel_bottom,
                m.boundary_x,
                CHROME_HEIGHT,
                if scene.body_starts_below_tab_row() {
                    SIDE_TAB_TOPBAR_HEIGHT
                } else {
                    0.0
                },
                m.selected_chip
                    .map(|rect| format!("{:.1}", rect.height()))
                    .unwrap_or_else(|| "n/a".to_string()),
                search.0,
                search.1,
                m.inner_divider
                    .map(|divider| format!("{:.1}", divider - m.boundary_x))
                    .unwrap_or_else(|| "-".to_string()),
                secondary,
                m.gutter
                    .map(|(_, _, pitch)| format!("{pitch:.1}"))
                    .unwrap_or_else(|| "-".to_string()),
            ));
            save_shot(
                &assets,
                &app,
                scene,
                &shot,
                &out_dir.join(format!("{}-{theme_name}.png", scene.name())),
                false,
            )?;
            save_shot(
                &assets,
                &app,
                scene,
                &shot,
                &out_dir.join(format!("{}-measured-{theme_name}.png", scene.name())),
                true,
            )?;
            println!(
                "{} · {} · {:.1} pt panel",
                scene.title(),
                theme_name,
                m.panel_right - m.boundary_x
            );
        }
    }
    std::fs::write(out_dir.join("metrics.txt"), metrics_report)?;
    println!("wrote {}", out_dir.join("metrics.txt").display());
    Ok(())
}
