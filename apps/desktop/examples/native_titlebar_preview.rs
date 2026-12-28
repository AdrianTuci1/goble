//! Headless previews of the Linux/Windows custom title bar above the existing
//! general chrome row, rendered from the real `RootView` over a real store.
//!
//! Scenes: side panel open/closed, dark/light, normal (1320x760) and narrow
//! (820x640) widths. Each PNG is the top 170 logical points of the real frame
//! at 2x, so the title bar, the general chrome row beneath it and the top of
//! the body are visible.
//!
//! Usage: GOBLE_PREVIEW_OUT=docs/design/previews \
//!        cargo run -p goble-app --example native_titlebar_preview
//! Output: native-titlebar-{panel,nopanel}-{dark,light}-{normal,narrow}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::AppContext;
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const TOP_CROP_HEIGHT: f32 = 170.0;
const SCALE: f32 = 2.0;

fn seed(state: &mut UiState, workspace: &Path, panel_open: bool) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.right_sidebar_open = panel_open;
    state.side_panel_maximized = false;
    state.side_panel_anim = None;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.sidebar_anim = None;
    state.side_split_ratio = 0.5;
    let pane = state.active_pane_id;
    state.pane_sessions.entry(pane).or_default().path =
        workspace.to_string_lossy().into_owned();
    state.composer_path = workspace.to_string_lossy().into_owned();
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Review the Linux/Windows title bar layout.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The custom title bar sits above the general chrome row and carries the app name, three menus and the real window controls.\n\n- File, Edit and View on the left\n- Minimize, maximize/restore and close on the right\n- The existing chrome row underneath keeps its section boundaries\n",
        ),
    ];
    state.chat_messages = messages.clone().into();
    state.pane_runtime.entry(pane).or_default().messages = messages.into();
    state.conversations = vec![
        ConversationEntry::new(
            "native-titlebar-preview",
            "Native title bar review",
            "Check the custom title bar above the chrome row.",
            "now",
        )
        .with_folder("Desktop"),
        ConversationEntry::new(
            "native-titlebar-sidebar",
            "Sidebar and pane alignment",
            "The panel separator stays on the body boundary.",
            "2h",
        )
        .with_folder("Desktop"),
        ConversationEntry::new(
            "native-titlebar-menus",
            "File Edit View menus",
            "Wire the menus to the app commands.",
            "1d",
        )
        .with_folder("Native controls"),
    ];
    state.selected_id = Some("native-titlebar-preview".to_string());
    if panel_open {
        state.side_tabs = vec![SideTabKind::Terminal];
        state.active_side_tab = 0;
        state
            .terminal
            .borrow_mut()
            .sessions
            .insert(pane, goble_app::terminal::TerminalSession::preview_screen("$ "));
    }
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(
        std::env::var_os("GOBLE_PREVIEW_OUT").unwrap_or_else(|| "/tmp/goble-work/out".into()),
    );
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let workspace = tempfile::tempdir()?;
    std::fs::create_dir_all(workspace.path().join("src"))?;

    for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for (panel_slug, panel_open) in [("panel", true), ("nopanel", false)] {
            for (size_slug, size) in [
                ("normal", vec2f(1320.0, 760.0)),
                ("narrow", vec2f(820.0, 640.0)),
            ] {
                let app = AppContext {
                    theme: theme.clone(),
                    ..AppContext::default()
                };
                let desktop = Arc::new(DesktopState::new(
                    Store::open_in_memory()?,
                    ThreadStore::new(workspace.path())?,
                ));
                let view = RootView::new(&app, &desktop, None);
                let state = view.state_rc();
                seed(&mut state.borrow_mut(), workspace.path(), panel_open);
                let mut root: Box<dyn goble_ui::elements::Element> = Box::new(view);
                let crop = rectf(0.0, 0.0, size.x, TOP_CROP_HEIGHT.min(size.y));
                let out = out_dir.join(format!(
                    "native-titlebar-{panel_slug}-{theme_name}-{size_slug}.png"
                ));
                raster::render_element_region_to_png(
                    &assets,
                    &app,
                    &mut root,
                    size.x,
                    size.y,
                    SCALE,
                    None,
                    crop,
                    None,
                    &out,
                )?;
                let _: Vector2F = size;
            }
        }
    }
    Ok(())
}
