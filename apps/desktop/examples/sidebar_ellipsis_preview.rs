//! Dark+light evidence for the conversation sidebar card's vertical ellipsis
//! and its ellipsis popover: the hover strip places the vertical three-dot
//! menu trigger in the pin's old right-hand slot (Archive stays to its left),
//! Pin/Unpin lives in the popover, and Delete conversation uses the normal
//! text/icon ink (never Error red) with the usual row hover band.
//!
//! Every frame is the REAL app tree (`RootView` + the production sidebar), not
//! a preview-only mock: a real `DesktopState` store seeds two answered
//! conversations and the production `UiState` supplies the hovered row.
//!
//! Usage: cargo run -p goble-app --example sidebar_ellipsis_preview
//! Output (docs/design/previews):
//!   sidebar-conversation-ellipsis-{dark,light}.png
//!   sidebar-conversation-ellipsis-menu-{dark,light}.png
//!   sidebar-command-hold-{dark,light}.png
//!   sidebar-command-hold-hover-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::SIDEBAR_WIDTH;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::Theme;

const WINDOW_W: f32 = 1200.0;
const WINDOW_H: f32 = 760.0;
const SCALE: f32 = 2.0;
const PROJECT_DIR: &str = "/Users/adrian.tucicovencogmail.com/Projects/goble";
/// The app topbar's height; sidebar rows begin below it.
const TOPBAR_HEIGHT: f32 = 44.0;

fn window() -> Vector2F {
    vec2f(WINDOW_W, WINDOW_H)
}

/// Seed the real sidebar: one persisted project and two answered
/// conversations so the first row can be hovered and its tray opened.
fn seed_sidebar(state: &mut UiState, desktop: &DesktopState, selected: &str) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.sidebar_visible = true;
    state.sidebar_width = SIDEBAR_WIDTH;
    state.right_sidebar_open = false;
    state.crons_open = false;
    state.conversations_expanded = true;
    *state.sidebar_flat_list.borrow_mut() = false;
    state.add_workspace(PROJECT_DIR, Some(desktop));
    state.selected_id = Some(selected.to_string());
    state.refresh_conversations(desktop);
}

fn crop_sidebar(full: &Path, out: &Path) -> anyhow::Result<()> {
    let pixels = image::open(full)?.to_rgba8();
    let crop_w = (SIDEBAR_WIDTH * SCALE).round() as u32;
    let crop_h = (WINDOW_H * SCALE).round() as u32;
    let sidebar = image::imageops::crop_imm(&pixels, 0, 0, crop_w, crop_h).to_image();
    sidebar.save(out)?;
    Ok(())
}

struct Scene {
    root: Box<dyn Element>,
    commands: Vec<RenderCommand>,
}

impl Scene {
    fn frame(&mut self, app: &AppContext, cursor: Option<Vector2F>) -> Vec<RenderCommand> {
        let _ = self.root.layout(
            SizeConstraint::loose(window()),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(point) = cursor {
            ctx.cursor_position = point;
            ctx.cursor_inside = true;
        }
        self.root.paint(vec2f(0.0, 0.0), &mut ctx, app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        self.commands = commands.clone();
        commands
    }

    fn click(&mut self, app: &AppContext, at: Vector2F) {
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            let mut ctx = EventContext::default();
            self.root.dispatch_event(&event, &mut ctx, app);
        }
    }

    /// The centre of the first drawn vertical ellipsis in the sidebar.
    fn ellipsis(&self) -> Vector2F {
        self.commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "ellipsis-vertical"
                    && origin.x < SIDEBAR_WIDTH
                    && origin.x > 100.0
                    && origin.y > TOPBAR_HEIGHT =>
                {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .expect("the hovered conversation card draws its vertical ellipsis")
    }
}

/// Save one full-window frame and the production-width sidebar crop.
fn save_pair(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    commands: &[RenderCommand],
    temp_full: &Path,
    out: &Path,
) -> anyhow::Result<()> {
    raster::rasterize_to_png(assets, app, commands, window(), SCALE, None, temp_full)?;
    crop_sidebar(temp_full, out)?;
    println!("wrote {}", out.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let repo = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(repo.path())?,
    ));
    let first = desktop.create_chat("Redesign the sidebar", None, None)?;
    desktop.add_chat_message(&first, "user", "salut")?;
    desktop.add_chat_message(&first, "assistant", "Bine ai venit!")?;
    desktop.set_chat_working_dir(&first, PROJECT_DIR)?;
    let second = desktop.create_chat("Automate Instagram posting", None, None)?;
    desktop.add_chat_message(&second, "assistant", "done")?;
    desktop.set_chat_working_dir(&second, PROJECT_DIR)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        seed_sidebar(&mut state.borrow_mut(), &desktop, &first);
        *state.borrow_mut().sidebar_hover_row.borrow_mut() = Some(format!("session:{first}"));
        let mut scene = Scene {
            root: Box::new(view),
            commands: Vec::new(),
        };

        // 1. Conversation card hovered: Archive + vertical ellipsis in the
        //    pin's old right-hand slot.
        let commands = scene.frame(&app, None);
        let full = Path::new("/tmp/goble-work/out")
            .join(format!("sidebar-conversation-ellipsis-full-{label}.png"));
        save_pair(
            &assets,
            &app,
            &commands,
            &full,
            &out.join(format!("sidebar-conversation-ellipsis-{label}.png")),
        )?;

        // 2. Open the ellipsis popover; park the pointer on Delete conversation
        //    so the normal row hover band is visible with the normal ink.
        let at = scene.ellipsis();
        scene.click(&app, at);
        let _ = scene.frame(&app, None);
        let delete_origin = scene
            .commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if text == "Delete conversation"
                    && origin.x < SIDEBAR_WIDTH
                    && origin.y > TOPBAR_HEIGHT =>
                {
                    Some((*origin, *font_size))
                }
                _ => None,
            })
            .expect("the ellipsis popover draws Delete conversation");
        let pointer = vec2f(
            delete_origin.0.x + 20.0,
            delete_origin.0.y + delete_origin.1 * 0.5,
        );
        let commands = scene.frame(&app, Some(pointer));
        let full = Path::new("/tmp/goble-work/out").join(format!(
            "sidebar-conversation-ellipsis-menu-full-{label}.png"
        ));
        save_pair(
            &assets,
            &app,
            &commands,
            &full,
            &out.join(format!("sidebar-conversation-ellipsis-menu-{label}.png")),
        )?;

        // 3. Command held: the New conversation row shows the Command+N chip
        //    and the conversation cards replace their time with Command+digit
        //    chips in visible order (top conversation = 1).
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        seed_sidebar(&mut state.borrow_mut(), &desktop, &first);
        state.borrow_mut().command_held = true;
        let mut scene = Scene {
            root: Box::new(view),
            commands: Vec::new(),
        };
        let commands = scene.frame(&app, None);
        let full = Path::new("/tmp/goble-work/out")
            .join(format!("sidebar-command-hold-full-{label}.png"));
        save_pair(
            &assets,
            &app,
            &commands,
            &full,
            &out.join(format!("sidebar-command-hold-{label}.png")),
        )?;

        // 4. Command held with the pointer over the first card: the archive
        //    and ellipsis actions are not drawn, so the chip has the slot to
        //    itself with no overlap or hover swap.
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        seed_sidebar(&mut state.borrow_mut(), &desktop, &first);
        state.borrow_mut().command_held = true;
        *state.borrow_mut().sidebar_hover_row.borrow_mut() = Some(format!("session:{first}"));
        let mut scene = Scene {
            root: Box::new(view),
            commands: Vec::new(),
        };
        let commands = scene.frame(&app, None);
        let full = Path::new("/tmp/goble-work/out")
            .join(format!("sidebar-command-hold-hover-full-{label}.png"));
        save_pair(
            &assets,
            &app,
            &commands,
            &full,
            &out.join(format!("sidebar-command-hold-hover-{label}.png")),
        )?;
    }
    Ok(())
}
