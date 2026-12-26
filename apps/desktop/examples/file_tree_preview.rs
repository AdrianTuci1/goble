//! Full-window dark+light previews for the Files tree's root row.
//!
//! The shots are the real `RootView`, not mocks: the File side tab over a
//! working directory whose last segment is `tmp`. They show the sticky root row
//! (`tmp`, never the absolute path) with the same 28pt row style as the entries
//! under it, the whole tree collapsed from the root row / collapse-all control,
//! and the root row still pinned while the list is scrolled to its end.
//!
//! Usage: cargo run -p goble-app --example file_tree_preview
//! Output: docs/design/previews/files-tree-{root,collapse-all,sticky-root}-
//!         {dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;

#[derive(Clone, Copy)]
enum Scene {
    /// The root row expanded, with nested folders and files under it.
    Root,
    /// Every folder collapsed: the root row is the whole tree's disclosure.
    CollapseAll,
    /// A long list scrolled to its end, with the root row still pinned on top.
    StickyRoot,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::CollapseAll => "collapse-all",
            Self::StickyRoot => "sticky-root",
        }
    }
}

/// The preview's working directory: its last segment is `tmp`, the name the
/// root row must draw instead of `/tmp/goble-work/file-tree-preview/tmp`.
fn workspace() -> anyhow::Result<PathBuf> {
    let base = PathBuf::from("/tmp/goble-work/file-tree-preview");
    if base.exists() {
        std::fs::remove_dir_all(&base)?;
    }
    let root = base.join("tmp");
    std::fs::create_dir_all(root.join("src").join("ui"))?;
    std::fs::create_dir_all(root.join("docs"))?;
    std::fs::create_dir_all(root.join("assets"))?;
    std::fs::write(
        root.join("src").join("main.rs"),
        "mod ui;\n\nfn main() {\n    println!(\"files tree\");\n}\n",
    )?;
    std::fs::write(
        root.join("src").join("ui").join("widgets.rs"),
        "pub fn widget() -> &'static str {\n    \"tree\"\n}\n",
    )?;
    std::fs::write(
        root.join("src").join("ui").join("chrome.rs"),
        "pub fn chrome() {}\n",
    )?;
    std::fs::write(root.join("docs").join("notes.md"), "# Notes\n\nA tree.\n")?;
    std::fs::write(root.join("README.md"), "# Files tree\n")?;
    // After `docs` and `src` alphabetically, so the top of the root preview
    // shows the nested folders first and the sticky preview scrolls through
    // these at the end.
    for index in 0..44 {
        std::fs::create_dir(root.join(format!("zzz_folder_{index:02}")))?;
    }
    Ok(root)
}

fn seed(state: &mut UiState, scene: Scene, workspace: &Path) {
    let root_path = workspace.to_string_lossy().to_string();
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.side_panel_maximized = false;
    state.right_sidebar_open = true;
    state.set_active_pane_path(root_path.clone());
    state.side_panel_anim = None;
    state.ensure_pane_controls();
    state.conversations =
        vec![
            ConversationEntry::new("file-tree", "Files tree", "FM 1323–1327.", "now")
                .with_folder("Goble"),
        ];
    state.selected_id = Some("file-tree".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Give the Files tree a root row.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The root row is `tmp`, styled like every other row and pinned while the list scrolls.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();

    state.side_split_ratio = 0.46;
    let path = workspace.join("src").join("ui").join("widgets.rs");
    state.open_file_tab(path.to_string_lossy().to_string());
    state.side_file_tree_open = true;
    *state.side_file_tree_width.borrow_mut() = 252.0;
    state.active_side_tab = state
        .side_tabs
        .iter()
        .position(|tab| *tab == SideTabKind::FileTab)
        .unwrap_or(0);
    state.explorer_expanded = match scene {
        Scene::Root => HashSet::from([
            workspace.join("src").to_string_lossy().to_string(),
            workspace
                .join("src")
                .join("ui")
                .to_string_lossy()
                .to_string(),
        ]),
        Scene::CollapseAll | Scene::StickyRoot => HashSet::new(),
    };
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
        for scene in [Scene::Root, Scene::CollapseAll, Scene::StickyRoot] {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(goble_ui::geometry::vec2f(WIDTH, HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            let state = view.state_rc();
            seed(&mut state.borrow_mut(), scene, &workspace);
            let mut root: Box<dyn Element> = Box::new(view);
            // A measuring frame so the side panel and the tree list know their
            // viewport, then the real shot.
            let _ =
                raster::render_commands(&mut root, goble_ui::geometry::vec2f(WIDTH, HEIGHT), &app);
            if matches!(scene, Scene::StickyRoot) {
                let scroll = state.borrow().explorer_scroll.clone();
                let max = scroll.borrow().max_offset();
                scroll.borrow_mut().scroll_by(max);
            }
            let path = out.join(format!("files-tree-{}-{label}.png", scene.name()));
            raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
