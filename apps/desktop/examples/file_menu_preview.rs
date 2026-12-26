//! Full-window dark+light previews for the Files context menu and the File
//! tab's Markdown preview toggle.
//!
//! The shots are the real `RootView`, not mocks: a File side tab over a real
//! workspace, the shared `PopupMenu` hung from a real tree row, and the
//! formatted/source bodies the tab's toggle switches between. They show:
//!
//! * the folder menu (`Copy folder path`, platform reveal) on a tree row;
//! * the file menu (`Copy file path` + Open in side panel/reveal/editor) on a row;
//! * the same menu's Open row taking a file into the Files side tab;
//! * a Markdown document in source mode (code, gutter, find control);
//! * the same document in formatted mode (headings, list, code, table, link);
//! * a non-Markdown file, whose topbar has no preview toggle at all.
//!
//! Usage: cargo run -p goble-app --example file_menu_preview
//! Output: docs/design/previews/file-menu-{file,folder}-{dark,light}.png,
//!         file-menu-side-tab-{dark,light}.png,
//!         file-markdown-{code,preview}-{dark,light}.png and
//!         file-non-markdown-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, EventContext};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;

#[derive(Clone, Copy)]
enum Scene {
    /// The context menu on a folder row, with the folder labels.
    FolderMenu,
    /// The context menu on a file row, with the open/reveal actions.
    FileMenu,
    /// The Files tab after the menu's Open row took a file into the panel.
    SideTabFromMenu,
    /// A Markdown document in its source editor.
    MarkdownCode,
    /// The same document rendered as formatted Markdown.
    MarkdownPreview,
    /// A Rust file: no Markdown mode toggle in its topbar.
    NonMarkdown,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::FolderMenu => "file-menu-folder",
            Self::FileMenu => "file-menu-file",
            Self::SideTabFromMenu => "file-menu-side-tab",
            Self::MarkdownCode => "file-markdown-code",
            Self::MarkdownPreview => "file-markdown-preview",
            Self::NonMarkdown => "file-non-markdown",
        }
    }

    fn is_markdown(self) -> bool {
        matches!(self, Self::MarkdownCode | Self::MarkdownPreview)
    }
}

const GUIDE: &str = "# Field guide\n\n\
A short **guide** for the tree and the tab.\n\n\
## Checklist\n\n- alpha\n- beta\n- gamma\n\n\
```rust\nfn main() {\n    println!(\"rendered\");\n}\n```\n\n\
| Name | Value |\n| --- | --- |\n| rows | 3 |\n| mode | preview |\n\n\
> One quoted line.\n\n\
[Goble](https://goble.dev)\n";

/// The preview's real workspace: a Markdown guide, a Rust file and a text
/// note, so the same tree can open either kind of File tab.
fn workspace() -> anyhow::Result<PathBuf> {
    let base = PathBuf::from("/tmp/goble-work/filemenu-preview");
    if base.exists() {
        std::fs::remove_dir_all(&base)?;
    }
    let root = base.join("workspace");
    std::fs::create_dir_all(root.join("docs"))?;
    std::fs::create_dir_all(root.join("src"))?;
    std::fs::write(root.join("docs").join("guide.md"), GUIDE)?;
    std::fs::write(root.join("docs").join("notes.txt"), "plain text\n")?;
    std::fs::write(
        root.join("src").join("main.rs"),
        "mod docs;\n\nfn main() {\n    println!(\"file menu preview\");\n}\n",
    )?;
    std::fs::write(root.join("main.rs"), "fn main() {}\n")?;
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
    state.set_active_pane_path(root_path);
    state.side_panel_anim = None;
    state.ensure_pane_controls();
    state.conversations =
        vec![
            ConversationEntry::new("file-menu", "Files context menu", "FS 1359–1361.", "now")
                .with_folder("Goble"),
        ];
    state.selected_id = Some("file-menu".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Right-click a file and preview its Markdown.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The tree and the File tab share `Copy path` and the platform reveal; a `.md` tab toggles formatted preview with the code.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();
    state.side_split_ratio = 0.48;

    let path = if scene.is_markdown() {
        workspace.join("docs").join("guide.md")
    } else if matches!(scene, Scene::SideTabFromMenu) {
        workspace.join("docs").join("notes.txt")
    } else {
        workspace.join("main.rs")
    };
    if matches!(scene, Scene::SideTabFromMenu) {
        state.open_file_side(path.to_string_lossy().to_string());
    } else {
        state.open_file_tab(path.to_string_lossy().to_string());
    }
    let active_kind = if matches!(scene, Scene::SideTabFromMenu) {
        SideTabKind::Files
    } else {
        SideTabKind::FileTab
    };
    state.active_side_tab = state
        .side_tabs
        .iter()
        .position(|tab| *tab == active_kind)
        .unwrap_or(0);
    // The tree is the surface the context-menu shots are about; the Markdown
    // shots give the document the full tab width so the typography is legible.
    state.side_file_tree_open = matches!(
        scene,
        Scene::FolderMenu | Scene::FileMenu | Scene::SideTabFromMenu
    );
    *state.side_file_tree_width.borrow_mut() = 248.0;
    state.explorer_expanded = match scene {
        Scene::FolderMenu => HashSet::from([
            workspace.to_string_lossy().to_string(),
            workspace.join("docs").to_string_lossy().to_string(),
        ]),
        Scene::FileMenu => HashSet::from([workspace.to_string_lossy().to_string()]),
        Scene::SideTabFromMenu => HashSet::from([workspace.to_string_lossy().to_string()]),
        _ => HashSet::new(),
    };
    if matches!(scene, Scene::MarkdownPreview) {
        // The same control the topbar uses, so the state map is written exactly
        // as a press would write it.
        state.toggle_side_file_markdown();
    }
    state.ensure_pane_controls();
}

/// The origin of a 14 pt tree-row label.
fn tree_row(commands: &[RenderCommand], label: &str) -> Option<goble_ui::Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text,
            origin,
            font_size,
            ..
        } if text == label && *font_size == 14.0 && origin.y > 90.0 => Some(*origin),
        _ => None,
    })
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
        for scene in [
            Scene::FolderMenu,
            Scene::FileMenu,
            Scene::SideTabFromMenu,
            Scene::MarkdownCode,
            Scene::MarkdownPreview,
            Scene::NonMarkdown,
        ] {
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
            // A measuring frame so the tree rows have their real origins before
            // the menu is hung from one of them.
            let commands = raster::render_commands(&mut root, vec2f(WIDTH, HEIGHT), &app);
            if matches!(
                scene,
                Scene::FolderMenu | Scene::FileMenu | Scene::SideTabFromMenu
            ) {
                let (name, path) = match scene {
                    Scene::FolderMenu => ("docs", workspace.join("docs")),
                    Scene::FileMenu => ("main.rs", workspace.join("main.rs")),
                    Scene::SideTabFromMenu => ("main.rs", workspace.join("main.rs")),
                    _ => unreachable!(),
                };
                let at = tree_row(&commands, name)
                    .map(|origin| origin + vec2f(10.0, 8.0))
                    .expect("the Files tree draws the row the menu opens on");
                state.borrow_mut().open_file_menu(
                    path.to_string_lossy().to_string(),
                    path.to_string_lossy().to_string(),
                    at,
                );
            }
            // The Open row is the interaction this shot exists for: press the
            // real menu row the action layer draws, so the final frame is the
            // side tab the menu produced, not a hand-seeded approximation.
            if matches!(scene, Scene::SideTabFromMenu) {
                let commands = raster::render_commands(&mut root, vec2f(WIDTH, HEIGHT), &app);
                let row = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::DrawText { text, origin, .. }
                            if text == "Open in side panel" =>
                        {
                            Some(*origin)
                        }
                        _ => None,
                    })
                    .expect("the file menu draws its Open in side panel row");
                let mut ctx = EventContext::default();
                for event in [
                    DispatchedEvent::MouseDown {
                        position: row + vec2f(12.0, 6.0),
                        button: 0,
                    },
                    DispatchedEvent::MouseUp {
                        position: row + vec2f(12.0, 6.0),
                        button: 0,
                    },
                ] {
                    root.dispatch_event(&event, &mut ctx, &app);
                }
            }
            let path = out.join(format!("{}-{label}.png", scene.name()));
            raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
