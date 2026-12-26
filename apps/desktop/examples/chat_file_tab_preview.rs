//! 1611 previews: a file opened from the chat transcript becomes its own File
//! tab, never the generic Files surface.
//!
//! Each shot mounts the real `RootView` over a real temp workspace with a real
//! conversation in the main pane. The side panel starts on the generic Files
//! tab, then the transcript's own opener (`open_file_from_chat`) runs:
//!
//! * `chat-file-tab` — the first file replaces Files with a chip named for it.
//! * `chat-file-tab-second` — a second file from chat updates that file tab.
//!
//! The tab strip is the product strip, so the evidence is the real chip, typed
//! icon, path row and context menu surface — not a mock.
//!
//! Usage: cargo run -p goble-app --example chat_file_tab_preview
//! Output: docs/design/previews/chat-file-tab-{second}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;
const SCALE: f32 = 2.0;

#[derive(Clone, Copy)]
enum Scene {
    FirstFile,
    SecondFile,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::FirstFile => "chat-file-tab",
            Self::SecondFile => "chat-file-tab-second",
        }
    }
}

/// A small repository-shaped workspace holding the two files the transcript
/// opens.
fn workspace() -> anyhow::Result<PathBuf> {
    let base = PathBuf::from("/tmp/goble-work/chat-file-tab-preview");
    if base.exists() {
        std::fs::remove_dir_all(&base)?;
    }
    let root = base.join("goble");
    std::fs::create_dir_all(root.join("src"))?;
    std::fs::write(
        root.join("src").join("lib.rs"),
        "//! Goble chat file tabs.\n\npub fn open(path: &str) -> bool {\n    !path.is_empty()\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn opens_a_path() {\n        assert!(super::open(\"src/lib.rs\"));\n    }\n}\n",
    )?;
    std::fs::write(
        root.join("src").join("main.rs"),
        "mod lib;\n\nfn main() {\n    println!(\"chat file tabs\");\n}\n",
    )?;
    std::fs::write(root.join("README.md"), "# Chat file tabs\n")?;
    Ok(root)
}

fn seed(state: &mut UiState, scene: Scene, workspace: &Path) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.side_panel_maximized = false;
    state.side_panel_anim = None;
    state.right_sidebar_open = true;
    state.side_split_ratio = 0.52;
    state.set_active_pane_path(workspace.to_string_lossy().to_string());
    state.ensure_pane_controls();

    state.conversations =
        vec![
            ConversationEntry::new("chat-file-tabs", "Chat file tabs", "1611.", "now")
                .with_folder("goble"),
        ];
    state.selected_id = Some("chat-file-tabs".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Open the file you changed, then the entry point.",
            )],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "I changed `src/lib.rs`. Open it from the file row above; the panel should show its own tab, not the generic Files tab. Opening `src/main.rs` next updates that same file tab.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();

    // The navigation the transcript replaces: the side panel is sitting on the
    // general Files tab before the chat row opens its own file.
    state.side_tabs = vec![SideTabKind::Files];
    state.active_side_tab = 0;
    state.side_file = Some(workspace.join("src/main.rs").to_string_lossy().to_string());
    state.side_file_tree_open = true;
    *state.side_file_tree_width.borrow_mut() = 248.0;

    // The transcript's real opener: first from chat replaces Files, the second
    // from chat updates the file tab.
    let first = workspace.join("src/lib.rs");
    state.open_file_from_chat(first.to_string_lossy().to_string());
    if matches!(scene, Scene::SecondFile) {
        let second = workspace.join("src/main.rs");
        state.open_file_from_chat(second.to_string_lossy().to_string());
    }
    state.ensure_pane_controls();
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;
    let workspace = workspace()?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in [Scene::FirstFile, Scene::SecondFile] {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(WIDTH, HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            let state = view.state_rc();
            seed(&mut state.borrow_mut(), scene, &workspace);
            let mut root: Box<dyn Element> = Box::new(view);
            let path = out.join(format!("{}-{label}.png", scene.name()));
            raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, SCALE, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    drop(store_dir);
    Ok(())
}
