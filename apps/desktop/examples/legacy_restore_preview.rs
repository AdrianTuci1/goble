//! Dark+light preview of TODO 2390-2392's legacy layout migration: a workspace
//! saved when the main-work-area terminal pane still existed (`"Terminal"` in
//! the persisted pane JSON) restores as the home/agent conversation view with
//! the rest of the workspace kept intact, and no terminal panel is resurrected.
//!
//! Usage: cargo run -p goble-app --example legacy_restore_preview
//! Output: docs/design/previews/legacy-terminal-restored-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};

use goble_app::root_view::RootView;
use goble_app::state::home_workspace_path;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;
const SCALE: f32 = 2.0;

fn legacy_layout(legacy_chat: &str, kept_chat: &str, home: &str) -> String {
    serde_json::json!({
        "spaces": [
            {
                "name": "Kept workspace",
                "named": true,
                "root": { "Leaf": { "id": 2, "kind": "Chat" } },
                "medium": "local",
                "color": null,
                "layout": "bsp",
                "floating": []
            },
            {
                "name": "",
                "named": false,
                "root": { "Leaf": { "id": 1, "kind": "Terminal" } },
                "medium": "local",
                "color": null,
                "layout": "bsp",
                "floating": []
            }
        ],
        "active_space": 1,
        "active_pane_id": 1,
        "pane_sessions": {
            "1": {
                "conversation_id": legacy_chat,
                "draft": "",
                "path": home,
                "daemon_session_id": ""
            },
            "2": {
                "conversation_id": kept_chat,
                "draft": "",
                "path": home,
                "daemon_session_id": ""
            }
        },
        "pane_ssh": {},
        "side_split_ratio": 0.5
    })
    .to_string()
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let home = home_workspace_path();

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        // Each theme mounts a fresh store with the legacy layout already saved
        // in it, so the preview is literally what `RootView` restores on launch.
        let store_dir = tempfile::tempdir()?;
        let desktop = DesktopState::new(
            Store::open_in_memory()?,
            ThreadStore::new(store_dir.path())?,
        );
        let legacy_chat = desktop.create_chat("Legacy terminal conversation", None, None)?;
        desktop.add_chat_message(&legacy_chat, "user", "Keep this thread alive.")?;
        desktop.add_chat_message(
            &legacy_chat,
            "assistant",
            "The removed terminal pane restored as this agent view, with the workspace intact.",
        )?;
        let kept_chat = desktop.create_chat("Kept workspace conversation", None, None)?;
        desktop.add_chat_message(&kept_chat, "assistant", "This workspace was untouched.")?;
        desktop.set_ui_panes(&legacy_layout(&legacy_chat, &kept_chat, &home))?;

        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        app.set_window_size(vec2f(WIDTH, HEIGHT));
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.sidebar_visible = true;
            s.sidebar_width = 250.0;
            s.right_sidebar_open = false;
            s.side_panel_maximized = false;
            s.side_panel_anim = None;
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let path = out.join(format!("legacy-terminal-restored-{label}.png"));
        let _ = raster::render_element_to_png(
            &assets, &app, &mut root, WIDTH, HEIGHT, SCALE, None, &path,
        )?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
