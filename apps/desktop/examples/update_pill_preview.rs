//! Headless dark+light previews of the general topbar with the "Update now"
//! pill, on a simulated `Available` update view.
//!
//! The pill only exists while the checker offers a release, so the preview
//! seeds `UiState::update_view` exactly as the live app receives it from
//! `UpdateService` — no fake element tree. The real `RootView` is built and
//! rasterized, so the shot is the product topbar, not a mock.
//!
//! Usage: cargo run -p goble-app --example update_pill_preview
//! Output: docs/design/previews/topbar-update-pill-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::update::{AvailableSummary, UpdatePhase, UpdateView};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

/// The simulated offered release. It is the same summary the checker publishes
/// when a check finishes, including the channel and byte size the page shows.
fn offered_update() -> UpdateView {
    UpdateView {
        current_version: "0.1.0".to_string(),
        channel: "stable".to_string(),
        installed_epoch: 1,
        last_check: Some("checked just now".to_string()),
        phase: UpdatePhase::Available,
        status: "Update available".to_string(),
        available: Some(AvailableSummary {
            version: "0.2.0".to_string(),
            epoch: 7,
            channel: "stable".to_string(),
            size: 12_900_000,
            rollback: false,
            current_yanked: false,
            file_name: "Goble-0.2.0-arm64.dmg".to_string(),
        }),
        ready_version: None,
        error: None,
        banner: None,
        failed_version: None,
    }
}

fn seed(state: &mut UiState, workspace: &Path) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.right_sidebar_open = false;
    let workspace = workspace.display().to_string();
    state.add_workspace(&workspace, None);
    state.conversations = vec![
        ConversationEntry::new(
            "preview-update",
            "Desktop polish",
            "Ship the update pill.",
            "2m",
        )
        .with_folder("Goble"),
        ConversationEntry::new(
            "preview-shell",
            "Topbar trailing group",
            "The pill sits before More.",
            "1h",
        )
        .with_folder("Goble"),
    ];
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Show the Update now pill in the topbar.",
            )],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The desktop build has an offered update, so the topbar's trailing \
             group carries one accent pill before More and Overview.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();
    state.update_view = offered_update();
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;
    let workspace = tempfile::tempdir()?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory()?,
            ThreadStore::new(store_dir.path())?,
        ));
        let view = RootView::new(&app, &desktop, None);
        seed(&mut view.state_rc().borrow_mut(), workspace.path());
        let mut root: Box<dyn Element> = Box::new(view);
        let path = out.join(format!("topbar-update-pill-{label}.png"));
        // Two frames: the first settles the snapshot's window size, the second
        // paints the final topbar.
        raster::render_element_to_png(&assets, &app, &mut root, 1200.0, 700.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
