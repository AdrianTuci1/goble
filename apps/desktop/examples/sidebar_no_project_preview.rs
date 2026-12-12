//! Headless dark+light evidence for the no-project conversation grouping.
//!
//! Every frame is the REAL app tree (`RootView` + the production sidebar), not
//! a preview-only sidebar. The two conversations are created in the real
//! `DesktopState` store: the loose one records the home fallback workspace (a
//! "No Project" conversation), the other records a project directory. The
//! sidebar list is rebuilt from that durable `working_dir`, so this is the
//! same grouping the app reads after a restart.
//!
//! The first pair shows the no-project row under the plain **Conversations**
//! heading (flush, no project group and no "General" section). The second pair
//! writes a project directory onto that conversation, refreshes, and shows the
//! row moved under **Acme Storefront** with the Conversations heading gone.
//!
//! Usage: cargo run -p goble-app --example sidebar_no_project_preview
//! Output (docs/design/previews):
//!   sidebar-noproject-conversations-{dark,light}.png
//!   sidebar-noproject-conversations-full-{dark,light}.png
//!   sidebar-noproject-moved-{dark,light}.png
//!   sidebar-noproject-moved-full-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{home_workspace_path, UiState, NEW_CONVERSATION_TITLE};
use goble_app::ui::SIDEBAR_WIDTH;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;

const WINDOW_W: f32 = 1200.0;
const WINDOW_H: f32 = 760.0;
const SCALE: f32 = 2.0;
const PROJECT_DIR: &str = "/Users/adrian.tucicovencogmail.com/Projects/Acme Storefront";

/// Create the two real conversations the sidebar lists. The loose one is the
/// conversation the Conversations "+" starts with "No Project": its persisted
/// workspace is the home fallback, exactly what the product writes.
fn seed_conversations(desktop: &DesktopState) -> (String, String) {
    let loose = desktop
        .create_chat(NEW_CONVERSATION_TITLE, None, None)
        .expect("create the no-project conversation");
    desktop
        .set_chat_title(&loose, "Sidebar grouping")
        .expect("name the no-project conversation");
    desktop
        .set_chat_workspace_routing(&loose, Some("local"))
        .expect("route it locally");
    desktop
        .set_chat_working_dir(&loose, &home_workspace_path())
        .expect("persist the no-project workspace");
    desktop
        .add_chat_message(&loose, "user", "Group this conversation with no project.")
        .expect("the prompt");
    desktop
        .add_chat_message(
            &loose,
            "assistant",
            "It belongs under Conversations, flush with the loose rows.",
        )
        .expect("the reply");

    let project = desktop
        .create_chat("Checkout totals", None, None)
        .expect("create the project conversation");
    desktop
        .set_chat_workspace_routing(&project, Some("local"))
        .expect("route it locally");
    desktop
        .set_chat_working_dir(&project, PROJECT_DIR)
        .expect("persist the project directory");
    desktop
        .add_chat_message(&project, "user", "Fix the exact-cent rounding.")
        .expect("the prompt");
    desktop
        .add_chat_message(
            &project,
            "assistant",
            "The receipt now sums exact cents per line.",
        )
        .expect("the reply");
    (loose, project)
}

/// The production sidebar state: no first-run overlays, the real 300pt column,
/// the project workspace added, and the list rebuilt from the durable chats.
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
    let (loose, _project) = seed_conversations(&desktop);

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };

        // First pair: no project — the row is under Conversations. The pair
        // is reset per theme because the moved shot changes the persisted
        // directory.
        desktop.set_chat_working_dir(&loose, &home_workspace_path())?;
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            seed_sidebar(&mut state.borrow_mut(), &desktop, &loose);
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let full = out.join(format!("sidebar-noproject-conversations-full-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &full,
        )?;
        let crop = out.join(format!("sidebar-noproject-conversations-{label}.png"));
        crop_sidebar(&full, &crop)?;
        println!("wrote {} and {}", crop.display(), full.display());

        // Second pair: choosing the project writes its directory onto the
        // conversation; the refreshed sidebar moves it under the project.
        desktop.set_chat_working_dir(&loose, PROJECT_DIR)?;
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            seed_sidebar(&mut state.borrow_mut(), &desktop, &loose);
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let full = out.join(format!("sidebar-noproject-moved-full-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &full,
        )?;
        let crop = out.join(format!("sidebar-noproject-moved-{label}.png"));
        crop_sidebar(&full, &crop)?;
        println!("wrote {} and {}", crop.display(), full.display());
    }
    Ok(())
}
