//! Headless dark+light evidence for the remote conversation cloud and the
//! restored project/folder label colour.
//!
//! Every frame is the REAL app tree: `RootView`'s shell, topbar, sidebar and
//! the production `SidebarSessionRow`/conversation card, seeded through the
//! same `UiState`/`MediaState` the window uses. There is no preview-only
//! sidebar, row or mock layout. The remote environment is selected for the
//! cloud shots; the local environment is selected for the no-cloud shots. Both
//! share one real stored project and the same seeded conversation list.
//!
//! Usage: cargo run -p goble-app --example sidebar_remote_cloud_preview
//! Output (docs/design/previews):
//!   sidebar-remote-cloud-{dark,light}.png        (sidebar at the production 300pt)
//!   sidebar-remote-cloud-full-{dark,light}.png   (the same real window)
//!   sidebar-local-cloud-none-{dark,light}.png
//!   sidebar-local-cloud-none-full-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::SIDEBAR_WIDTH;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::ConversationEntry;

/// A production-sized window; the sidebar keeps its real 300pt column.
const WINDOW_W: f32 = 1200.0;
const WINDOW_H: f32 = 760.0;
const SCALE: f32 = 2.0;

const PROJECT_DIR: &str = "/Users/adrian.tucicovencogmail.com/Projects/goble";

fn seed(state: &mut UiState, desktop: &DesktopState) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.sidebar_visible = true;
    // 1561: production width, not the old synthetic 300pt crop of a scene.
    state.sidebar_width = SIDEBAR_WIDTH;
    state.right_sidebar_open = false;
    state.crons_open = false;
    state.conversations_expanded = true;
    *state.sidebar_flat_list.borrow_mut() = false;
    state.add_workspace(PROJECT_DIR, Some(desktop));
    // One project carries one remote and one local conversation. The selected
    // medium decides which environment's rows this frame lists, exactly as the
    // product does; the other entry still exists in state (and is rendered by
    // the other shot), so both previews exercise the same real builder.
    state.conversations = vec![
        ConversationEntry::new(
            "preview-remote-short",
            "Redesign panouri și composer-ul",
            "The sidebar row with the single cloud.",
            "4min",
        )
        .with_folder("goble")
        .with_directory(PROJECT_DIR)
        .with_workspace_routing("remote")
        .with_harness("goble"),
        ConversationEntry::new(
            "preview-remote-long",
            "Open-source project for a self-hosted virtual private server with a very long name",
            "The title clips before its single cloud.",
            "22h",
        )
        .with_folder("goble")
        .with_directory(PROJECT_DIR)
        .with_workspace_routing("remote")
        .with_harness("goble"),
        ConversationEntry::new(
            "preview-local",
            "Automate Instagram posting",
            "The local row draws no cloud.",
            "17h",
        )
        .with_folder("goble")
        .with_directory(PROJECT_DIR)
        .with_workspace_routing("local")
        .with_harness("goble"),
    ];
    // Read rows show their elapsed time (the product draws the unread status
    // dot instead), so the timer and its right-aligned slot are part of the
    // evidence.
    for id in [
        "preview-remote-short",
        "preview-remote-long",
        "preview-local",
    ] {
        state.read_conversations.insert(id.to_string());
    }
    state.selected_id = Some("preview-remote-short".to_string());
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

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (medium, prefix) in [
            ("remote", "sidebar-remote-cloud"),
            ("local", "sidebar-local-cloud-none"),
        ] {
            let view = RootView::new(&app, &desktop, None);
            view.media_state_rc().borrow_mut().select_medium(medium);
            {
                let state = view.state_rc();
                let mut state = state.borrow_mut();
                seed(&mut state, &desktop);
                if medium == "local" {
                    state.selected_id = Some("preview-local".to_string());
                }
            }
            let mut root: Box<dyn Element> = Box::new(view);
            let name = format!("{prefix}-{label}.png");
            let full = out.join(format!("{prefix}-full-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut root, WINDOW_W, WINDOW_H, SCALE, None, &full,
            )?;
            // The sidebar shot is the real window's own 300pt column, cropped
            // from the frame just rendered at production scale.
            let full_pixels = image::open(&full)?.to_rgba8();
            let crop_w = (SIDEBAR_WIDTH * SCALE).round() as u32;
            let crop_h = (WINDOW_H * SCALE).round() as u32;
            let sidebar = image::imageops::crop_imm(&full_pixels, 0, 0, crop_w, crop_h).to_image();
            let path = out.join(&name);
            sidebar.save(&path)?;
            println!("wrote {} and {}", path.display(), full.display());
        }
    }
    Ok(())
}
