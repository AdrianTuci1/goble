//! Headless dark+light previews of the terminal's click, drag and right-click
//! behaviours.
//!
//! The scenes are the real `RootView` with a real terminal pane and a headless
//! session, so what is rasterized is the product surface:
//!
//! * `terminal-menu-click` — a plain click on the output leaves no caret,
//!   slot or selection cell, and the right-click menu has Copy and Paste both
//!   disabled (nothing selected, empty clipboard).
//! * `terminal-menu-selection` — a drag leaves a visible selection and copies
//!   it on release; the right-click menu's Copy and Paste rows are enabled.
//! * `terminal-menu-paste` — Cmd/Ctrl+V puts the clipboard in the shell's rich
//!   input line.
//!
//! Usage: cargo run -p goble-app --example terminal_menu_preview
//! Output: docs/design/previews/terminal-menu-<scene>-<dark|light>.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{PaneKind, UiState};
use goble_app::terminal::TerminalSession;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, EventContext, SizeConstraint};
use goble_ui::event::{DispatchedEvent, ModifiersState};
use goble_ui::geometry::{vec2f, RectF, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;

const WIDTH: f32 = 1080.0;
const HEIGHT: f32 = 680.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Click,
    Selection,
    Paste,
}

impl Scene {
    fn file(self) -> &'static str {
        match self {
            Self::Click => "terminal-menu-click",
            Self::Selection => "terminal-menu-selection",
            Self::Paste => "terminal-menu-paste",
        }
    }
}

/// A full viewport of shell history, so a drag anywhere over the grid lands on
/// text and the selection is visible in the shot.
fn screen() -> &'static str {
    "user@goble ~ % cargo test -p goble-app --lib\r\n\
     running 1085 tests\r\n\
     test ui::terminal::tests::a_click_without_a_drag_copies_nothing ... ok\r\n\
     test ui::terminal::tests::drag_copies_the_selection ... ok\r\n\
     test ui::terminal::tests::right_click_menu_has_copy_and_paste ... ok\r\n\
     test ui::terminal::tests::ctrl_c_copies_only_a_selection ... ok\r\n\
     test ui::terminal::tests::ctrl_v_pastes_the_clipboard ... ok\r\n\
     test result: ok. 1085 passed; 0 failed; 0 ignored\r\n\
     user@goble ~ % git status --short\r\n\
      M apps/desktop/src/ui/terminal/element.rs\r\n\
      M apps/desktop/src/ui/terminal/input.rs\r\n\
      M apps/desktop/src/terminal/copy.rs\r\n\
     user@goble ~ % echo ready\r\n\
     ready\r\n\
     user@goble ~ % "
}

fn build_scene(
    app: &AppContext,
    scene: Scene,
) -> anyhow::Result<(
    Box<dyn Element>,
    Rc<std::cell::RefCell<UiState>>,
    tempfile::TempDir,
)> {
    let dir = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(dir.path())?,
    ));
    let view = RootView::new(app, &desktop, None);
    let state = view.state_rc();
    let mut root: Box<dyn Element> = Box::new(view);
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.sidebar_visible = true;
        let pane = s.active_pane_id;
        let active_space = s.active_space;
        if let Some(space) = s.spaces.get_mut(active_space) {
            let _ = space.set_leaf_kind(pane, PaneKind::Terminal);
        }
        s.pane_sessions.entry(pane).or_default();
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, TerminalSession::preview_screen(screen()));
        s.pane_terminal_scroll.remove(&pane);
        s.composer_focused = false;
    }
    match scene {
        Scene::Click => goble_app::clipboard::copy_text(""),
        Scene::Selection => goble_app::clipboard::copy_text(""),
        Scene::Paste => {
            goble_app::clipboard::copy_text("cargo test -p goble-app --lib");
        }
    }
    // The first layout records the pane's bounds and the grid's cell geometry.
    let _ = paint(&mut root, app);
    Ok((root, state, dir))
}

fn paint(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<RenderCommand> {
    let size = vec2f(WIDTH, HEIGHT);
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut goble_ui::elements::LayoutContext::default(),
        app,
    );
    let mut ctx = goble_ui::elements::PaintContext::new(Renderer::new());
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn pane_rect(state: &Rc<std::cell::RefCell<UiState>>) -> RectF {
    let s = state.borrow();
    let pane = s.active_pane_id;
    let bounds = s.pane_bounds.borrow();
    bounds.get(&pane).copied().unwrap_or_else(|| {
        RectF::new(
            goble_ui::geometry::PointF::new(0.0, 0.0),
            goble_ui::geometry::Size2F::new(WIDTH, HEIGHT),
        )
    })
}

fn dispatch(root: &mut Box<dyn Element>, app: &AppContext, events: &[DispatchedEvent]) {
    let mut ctx = EventContext::default();
    for event in events {
        let _ = root.dispatch_event(event, &mut ctx, app);
    }
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        app.set_window_size(vec2f(WIDTH, HEIGHT));

        for scene in [Scene::Click, Scene::Selection, Scene::Paste] {
            let (mut root, state, _dir) = build_scene(&app, scene)?;
            let rect = pane_rect(&state);
            // A point on the grid body, clear of the pane header above and the
            // rich input below.
            let start = vec2f(
                rect.min_x() + rect.width() * 0.30,
                rect.min_y() + rect.height() * 0.52,
            );
            let end = vec2f(
                rect.min_x() + rect.width() * 0.62,
                rect.min_y() + rect.height() * 0.52,
            );

            match scene {
                Scene::Click => {
                    dispatch(
                        &mut root,
                        &app,
                        &[
                            DispatchedEvent::MouseDown {
                                position: start,
                                button: 0,
                            },
                            DispatchedEvent::MouseUp {
                                position: start,
                                button: 0,
                            },
                        ],
                    );
                    let pane = state.borrow().active_pane_id;
                    let ui = state.borrow().terminal.borrow().pane_ui(pane).cloned();
                    assert!(
                        ui.as_ref().is_some_and(
                            |ui| ui.selection.is_none() && ui.block_selection.is_none()
                        ),
                        "a plain click leaves no selection or caret"
                    );
                    dispatch(
                        &mut root,
                        &app,
                        &[DispatchedEvent::MouseDown {
                            position: start,
                            button: 1,
                        }],
                    );
                }
                Scene::Selection => {
                    dispatch(
                        &mut root,
                        &app,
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
                        ],
                    );
                    let pane = state.borrow().active_pane_id;
                    let registry = state.borrow().terminal.clone();
                    let text = registry.borrow().selection_text(pane);
                    assert!(
                        text.as_deref().is_some_and(|text| !text.trim().is_empty()),
                        "the preview drag selects visible text: {text:?}"
                    );
                    dispatch(
                        &mut root,
                        &app,
                        &[DispatchedEvent::MouseDown {
                            position: end,
                            button: 1,
                        }],
                    );
                }
                Scene::Paste => {
                    dispatch(
                        &mut root,
                        &app,
                        &[DispatchedEvent::KeyDown {
                            key: "v".to_string(),
                            modifiers: ModifiersState {
                                ctrl: true,
                                ..ModifiersState::default()
                            },
                        }],
                    );
                    let draft = state.borrow().composer_draft.clone();
                    assert!(
                        draft.contains("cargo test -p goble-app --lib"),
                        "Ctrl+V puts the clipboard in the shell's input: {draft:?}"
                    );
                }
            }

            let path = out_dir.join(format!("{}-{label}.png", scene.file()));
            raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
