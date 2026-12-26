//! Headless raster previews and measurements of the shell's one content sheet.
//!
//! The live native window cannot be captured in this environment, so this
//! example builds the real app tree (the same `RootView` the window draws) and
//! rasterizes it through the shared preview rasterizer. It is a visual
//! verification tool for the sheet-layout contract, not a product surface:
//!
//! - the window ground, the sidebar and the topbar are one continuous grey
//!   `Surface`; the content sheet is flush to the sidebar on the LEFT and to
//!   the topbar on TOP;
//! - the only margins are the equal 6 pt `WORKSPACE_MARGIN` on the RIGHT and
//!   BOTTOM, and the sheet's radius is 12;
//! - the content pane is flush with the sheet's leading and top edges (no
//!   sheet or pane padding there);
//! - split-down draws individually rounded panes with the leftover sheet
//!   background as the gap (no drawn band), the close X at the gap's trailing
//!   end, and the pane flush to the side panel with only the 1 pt divider;
//! - the side panel opens/closes by animating its width inside the fixed
//!   sheet; a mid-transition frame is captured;
//! - clicking the gap's X closes content-down and the gap disappears.
//!
//! Scenes: sheet closed, sheet open, side-panel animation midpoint,
//! split-down + side panel open, and the same split after clicking the X.
//! Every scene is rendered in the dark and light themes.
//!
//! Usage: cargo run -p goble-app --example sheet_layout_preview
//! Output: /tmp/goble-work/out/sheet-layout-<scene>-<theme>.png, with the
//! measured sheet margins, radius and pane geometry printed to stdout.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use goble_app::root_view::RootView;
use goble_app::state::{PaneSession, SidePanelAnimation, UiState};
use goble_app::ui::chrome::CHROME_HEIGHT;
use goble_app::ui::shell::{WORKSPACE_MARGIN, WORKSPACE_RADIUS};
use goble_app::ui::{Pane, PaneKind, Space, SplitDir, SIDEBAR_WIDTH};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, RectF, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{ChatFragment, ChatMessage, ChatRole};

const OUT_DIR: &str = "/tmp/goble-work/out";
/// One device pixel per logical point.
const SCALE: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Closed,
    Open,
    AnimMid,
    SplitDownSideOpen,
    SplitDownClosed,
    CollapsedClosed,
    CollapsedOpen,
    SidebarAnimMid,
}

impl Scene {
    fn all() -> [Self; 8] {
        [
            Self::Closed,
            Self::Open,
            Self::AnimMid,
            Self::SplitDownSideOpen,
            Self::SplitDownClosed,
            Self::CollapsedClosed,
            Self::CollapsedOpen,
            Self::SidebarAnimMid,
        ]
    }

    fn file(self) -> &'static str {
        match self {
            Self::Closed => "sheet-layout-closed",
            Self::Open => "sheet-layout-open",
            Self::AnimMid => "sheet-layout-anim-mid",
            Self::SplitDownSideOpen => "sheet-layout-split-down-side-open",
            Self::SplitDownClosed => "sheet-layout-split-down-closed",
            Self::CollapsedClosed => "sheet-layout-sidebar-collapsed-closed",
            Self::CollapsedOpen => "sheet-layout-sidebar-collapsed-open",
            Self::SidebarAnimMid => "sheet-layout-sidebar-anim-mid",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Closed => {
                "content sheet closed: flush left/top, equal 6 pt right/bottom margins, radius 12"
            }
            Self::Open => "side panel open: one sheet, content|panel with the 1 pt divider",
            Self::AnimMid => "side panel mid-open: width animates inside the fixed sheet",
            Self::SplitDownSideOpen => {
                "split-down + side panel: individually rounded panes, leftover gap with the X"
            }
            Self::SplitDownClosed => "after the gap X: content-down closed, the gap is gone",
            Self::CollapsedClosed => {
                "sidebar retracted: the sheet gains the 6 pt left inset and a visible left radius"
            }
            Self::CollapsedOpen => {
                "sidebar retracted + side panel open: 6 pt inset on left/right/bottom"
            }
            Self::SidebarAnimMid => {
                "sidebar collapse midpoint: the column narrows and the sheet inset grows together"
            }
        }
    }

    fn size(self) -> Vector2F {
        vec2f(1400.0, 900.0)
    }
}

fn chat_session() -> PaneSession {
    PaneSession {
        conversation_id: String::new(),
        draft: String::new(),
        path: String::new(),
        daemon_session_id: String::new(),
    }
}

fn chat_leaf(id: u64) -> Box<Pane> {
    Box::new(Pane::Leaf {
        id,
        kind: PaneKind::Chat,
    })
}

fn install_vertical_split(state: &mut UiState, ratio: f32) {
    state.spaces = vec![Space::new(
        "Sheet layout preview",
        Pane::Split {
            id: 9,
            dir: SplitDir::Vertical,
            ratio,
            first: chat_leaf(7),
            second: chat_leaf(8),
        },
    )];
    state.active_space = 0;
    state.active_pane_id = 7;
    for id in [7u64, 8] {
        state.pane_sessions.insert(id, chat_session());
    }
}

/// The real app tree over a fresh in-memory store, in the scene's layout and
/// the normal (non-first-run) chrome.
fn build_scene(
    app: &AppContext,
    scene: Scene,
) -> anyhow::Result<(Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir)> {
    let dir = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(dir.path())?,
    ));
    let view = RootView::new(app, &desktop, None);
    let state = view.state_rc();
    let root: Box<dyn Element> = Box::new(view);
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.crons_open = false;
        s.right_sidebar_open = matches!(scene, Scene::Open | Scene::CollapsedOpen);
        s.sidebar_visible = !matches!(
            scene,
            Scene::CollapsedClosed | Scene::CollapsedOpen | Scene::SidebarAnimMid
        );
        s.chat_messages = vec![
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text(
                    "Does the sheet really start at the sidebar and the topbar?",
                )],
            ),
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(
                    "Yes: the one rounded sheet is flush on the left and top, and its only \
                     margins are the equal 6 pt strip on the right and bottom.",
                )],
            ),
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text("And the split-down panes?")],
            ),
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(
                    "Each pane is its own rounded panel; the leftover background between \
                     them is the gap, with the close X at its trailing end.",
                )],
            ),
        ].into();
        let pane_id = s.active_pane_id;
        s.pane_sessions.entry(pane_id).or_insert_with(chat_session);
        match scene {
            Scene::Closed | Scene::CollapsedClosed => {}
            Scene::SidebarAnimMid => {
                s.sidebar_anim = Some(SidePanelAnimation {
                    started: Instant::now() - Duration::from_millis(50),
                    from: 1.0,
                    to: 0.0,
                });
            }
            Scene::Open | Scene::CollapsedOpen => {
                s.right_sidebar_open = true;
            }
            Scene::AnimMid => {
                s.right_sidebar_open = true;
                s.side_panel_anim = Some(SidePanelAnimation {
                    started: Instant::now() - Duration::from_millis(50),
                    from: 0.0,
                    to: 1.0,
                });
            }
            Scene::SplitDownSideOpen | Scene::SplitDownClosed => {
                s.right_sidebar_open = true;
                install_vertical_split(&mut s, 0.5);
            }
        }
    }
    Ok((root, state, dir))
}

fn paint_frame(
    app: &AppContext,
    root: &mut Box<dyn Element>,
    size: Vector2F,
) -> Vec<RenderCommand> {
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

/// The one rounded content sheet: the content-material fill carrying the 12 pt
/// radius.
fn content_sheet(commands: &[RenderCommand], app: &AppContext) -> RectF {
    let content = app.theme.color(ColorToken::ContentBg);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == content && (*corner_radius - WORKSPACE_RADIUS).abs() < 0.01 => {
                Some(*rect)
            }
            _ => None,
        })
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the rounded content sheet")
}

fn pane_bounds(state: &Rc<RefCell<UiState>>) -> Vec<(u64, RectF)> {
    let s = state.borrow();
    let bounds = s.pane_bounds.borrow().clone();
    let mut entries: Vec<(u64, RectF)> = bounds.into_iter().collect();
    entries.sort_by_key(|(id, _)| *id);
    entries
}

fn print_sheet(scene: Scene, commands: &[RenderCommand], app: &AppContext, size: Vector2F) {
    let sheet = content_sheet(commands, app);
    let right = size.x - sheet.max_x();
    let bottom = size.y - sheet.max_y();
    println!(
        "   sheet {:.1},{:.1} {:.1}x{:.1} radius {} | left {:.1} top {:.1} right {:.1} bottom {:.1}",
        sheet.min_x(),
        sheet.min_y(),
        sheet.width(),
        sheet.height(),
        WORKSPACE_RADIUS,
        sheet.min_x() - SIDEBAR_WIDTH,
        sheet.min_y() - CHROME_HEIGHT,
        right,
        bottom
    );
    if scene == Scene::SidebarAnimMid {
        let left = sheet.min_x();
        assert!(
            left > WORKSPACE_MARGIN && left < SIDEBAR_WIDTH,
            "mid collapse sheet x {left} between 6 and the sidebar width"
        );
    } else {
        let collapsed = matches!(scene, Scene::CollapsedClosed | Scene::CollapsedOpen);
        let left = if collapsed {
            sheet.min_x()
        } else {
            sheet.min_x() - SIDEBAR_WIDTH
        };
        let expected_left = if collapsed { WORKSPACE_MARGIN } else { 0.0 };
        assert!(
            (left - expected_left).abs() < 1.0,
            "{scene:?}: left inset {left}, expected {expected_left} (sheet x {})",
            sheet.min_x()
        );
    }
    assert!(
        (sheet.min_y() - CHROME_HEIGHT).abs() < 1.0,
        "{scene:?}: flush under the topbar: {:?}",
        sheet.min_y()
    );
    assert!(
        (right - WORKSPACE_MARGIN).abs() <= 1.0 && (bottom - WORKSPACE_MARGIN).abs() <= 1.0,
        "{scene:?}: right/bottom margins are 6 px: {right} / {bottom}"
    );
}

fn print_panes(
    scene: Scene,
    state: &Rc<RefCell<UiState>>,
    commands: &[RenderCommand],
    app: &AppContext,
    size: Vector2F,
) {
    let sheet = content_sheet(commands, app);
    let mut frames: Vec<(u64, RectF)> = pane_bounds(state);
    frames.sort_by(|a, b| {
        a.1.min_y()
            .total_cmp(&b.1.min_y())
            .then(a.1.min_x().total_cmp(&b.1.min_x()))
    });
    for (index, (id, frame)) in frames.iter().enumerate() {
        println!(
            "   pane {id}: {:.1},{:.1} {:.1}x{:.1} | sheet left {:.1} top {:.1} right {:.1} bottom {:.1}",
            frame.min_x(),
            frame.min_y(),
            frame.width(),
            frame.height(),
            frame.min_x() - sheet.min_x(),
            frame.min_y() - sheet.min_y(),
            sheet.max_x() - frame.max_x(),
            sheet.max_y() - frame.max_y()
        );
        // Every pane is flush with the sheet's leading edge; the first pane is
        // flush under the topbar and the last pane flush with the bottom, while
        // the panes between them only leave the split gap.
        assert!(
            (frame.min_x() - sheet.min_x()).abs() < 0.5,
            "{scene:?}: pane {id} has no leading sheet padding: {frame:?} vs {sheet:?}"
        );
        if index == 0 {
            assert!(
                (frame.min_y() - sheet.min_y()).abs() < 0.5,
                "{scene:?}: pane {id} has no top sheet padding: {frame:?} vs {sheet:?}"
            );
        }
    }
    if let Some((id, frame)) = frames.last() {
        assert!(
            (frame.max_y() - sheet.max_y()).abs() < 0.5,
            "{scene:?}: pane {id} is flush with the sheet bottom: {frame:?} vs {sheet:?}"
        );
    }
    if frames.len() == 2 {
        let (top, bottom) = (frames[0].1, frames[1].1);
        let gap = bottom.min_y() - top.max_y();
        let x = commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "x-close"
                && origin.y >= top.max_y() - 0.5
                && origin.y + *size <= bottom.min_y() + 0.5 =>
            {
                Some(*origin)
            }
            _ => None,
        });
        println!(
            "   split-down: gap {:.1} px between the rounded panes; close x {:?}",
            gap, x
        );
        assert!(gap > 1.0, "{scene:?}: the panes leave the leftover gap");
        assert!(x.is_some(), "{scene:?}: the gap carries the close X");
    }
    // The vertical pane/side-panel divider: exactly one thin rule inside the
    // sheet, with no gap between the pane and the panel.
    let border = app.theme.color(ColorToken::Border);
    let dividers: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.5
                    && rect.height() > sheet.height() * 0.8
                    && rect.min_x() > sheet.min_x() + 1.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    println!("   vertical divider(s): {dividers:?}");
    let _ = size;
}

fn main() -> anyhow::Result<()> {
    std::fs::create_dir_all(OUT_DIR)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (theme, suffix) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        let mut app = AppContext::default();
        app.theme = theme;
        for scene in Scene::all() {
            render_scene(&app, &assets, scene, suffix)?;
        }
    }
    Ok(())
}

fn render_scene(
    app: &AppContext,
    assets: &raster::PreviewAssets,
    scene: Scene,
    theme: &str,
) -> anyhow::Result<()> {
    let (mut root, state, _dir) = build_scene(app, scene)?;
    let size = scene.size();
    // One frame lays the app out (the snapshot needs it), the next is the
    // frame measured and painted.
    let _ = paint_frame(app, &mut root, size);
    let mut commands = paint_frame(app, &mut root, size);

    if scene == Scene::SplitDownClosed {
        // Click the gap's X exactly as the user would, then draw the settled
        // frame: content-down closes and the gap disappears.
        let mut frames: Vec<RectF> = pane_bounds(&state)
            .into_iter()
            .map(|(_, rect)| rect)
            .collect();
        frames.sort_by(|a, b| a.min_y().total_cmp(&b.min_y()));
        let x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "x-close"
                    && origin.y >= frames[0].max_y() - 0.5
                    && origin.y + *size <= frames[1].min_y() + 0.5 =>
                {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .expect("the gap's close X");
        let mut ctx = EventContext::default();
        for event in [
            DispatchedEvent::MouseDown {
                position: x,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: x,
                button: 0,
            },
        ] {
            let _ = root.dispatch_event(&event, &mut ctx, app);
        }
        let _ = paint_frame(app, &mut root, size);
        commands = paint_frame(app, &mut root, size);
    }

    println!("\n== {:?} ({theme}) — {}", scene, scene.label());
    print_sheet(scene, &commands, app, size);
    print_panes(scene, &state, &commands, app, size);

    let out = Path::new(OUT_DIR).join(format!("{}-{theme}.png", scene.file()));
    raster::render_element_to_png(assets, app, &mut root, size.x, size.y, SCALE, None, &out)?;
    println!("   -> {}", out.display());
    Ok(())
}
