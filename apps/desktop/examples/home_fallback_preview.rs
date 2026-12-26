//! 1346–1349 previews: no project resolves to the OS user's home workspace,
//! and a chosen project overrides it again.
//!
//! The shots are the real `RootView`, not mocks. The example points `HOME` at a
//! small fixture home so the dark and light runs name the same directory:
//!
//! * `home-workspace-files` — the sidebar's Files tree rooted at the home
//!   folder (the root row reads `~`), with the composer context resolving home.
//! * `home-workspace-breadcrumbs` — a file under home in the side panel: the
//!   breadcrumb root is `~` and the tree's sticky root row is `~`.
//! * `home-workspace-terminal` — the side-panel terminal with no project: its
//!   prompt cwd reads `~`, the directory its shell is spawned in. The main
//!   terminal pane was removed; the terminal lives only in the side panel.
//! * `home-workspace-project` — the same surfaces after choosing a project:
//!   root, breadcrumbs and cwd name the project, overriding home.
//!
//! Usage: cargo run -p goble-app --example home_fallback_preview
//! Output: docs/design/previews/home-workspace-{files,breadcrumbs,terminal,
//!         project}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{PaneKind, SideTabKind, UiState};
use goble_app::terminal::TerminalSession;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;

#[derive(Clone, Copy)]
enum Scene {
    /// The Files tree on the home workspace, no project.
    Files,
    /// File breadcrumbs rooted at `~`, no project.
    Breadcrumbs,
    /// A terminal pane whose cwd is the home workspace, no project.
    Terminal,
    /// A chosen project overrides the home fallback everywhere.
    Project,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::Files => "home-workspace-files",
            Self::Breadcrumbs => "home-workspace-breadcrumbs",
            Self::Terminal => "home-workspace-terminal",
            Self::Project => "home-workspace-project",
        }
    }

    fn is_project(self) -> bool {
        matches!(self, Self::Project)
    }
}

/// The fixture home and project. `HOME` is pointed at the home before any state
/// is built, so the fallback resolves exactly what the shots show.
fn fixture() -> anyhow::Result<(PathBuf, PathBuf)> {
    let base = PathBuf::from("/tmp/goble-work/home-fallback-preview");
    if base.exists() {
        std::fs::remove_dir_all(&base)?;
    }
    let home = base.join("home");
    std::fs::create_dir_all(home.join("Projects").join("hello").join("src"))?;
    std::fs::create_dir_all(home.join("Documents"))?;
    std::fs::create_dir_all(home.join("Downloads"))?;
    std::fs::write(
        home.join("Projects")
            .join("hello")
            .join("src")
            .join("main.rs"),
        "fn main() {\n    println!(\"hello from home\");\n}\n",
    )?;
    std::fs::write(
        home.join("Projects").join("hello").join("README.md"),
        "# Hello\n\nA project under home.\n",
    )?;
    std::fs::write(home.join("README.md"), "# Home\n")?;
    std::fs::write(home.join("Documents").join("notes.md"), "# Notes\n")?;

    let project = base.join("goble-app");
    std::fs::create_dir_all(project.join("src").join("ui"))?;
    std::fs::create_dir_all(project.join("docs"))?;
    std::fs::write(
        project.join("src").join("ui").join("panel.rs"),
        "pub fn panel() -> &'static str {\n    \"project\"\n}\n",
    )?;
    std::fs::write(project.join("src").join("main.rs"), "fn main() {}\n")?;
    std::fs::write(project.join("README.md"), "# Goble app\n")?;
    std::fs::write(project.join("docs").join("design.md"), "# Design\n")?;
    Ok((home, project))
}

fn seed(state: &mut UiState, scene: Scene, home: &Path, project: &Path) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.side_panel_maximized = false;
    state.side_panel_anim = None;

    // 1346: a brand-new conversation has no project. Its empty pane directory
    // is exactly what the fallback fills, so the preview goes through the real
    // ensure path instead of hard-coding home.
    let pane = state.active_pane_id;
    state.pane_sessions.entry(pane).or_default().path.clear();
    state.composer_path.clear();
    state.ensure_pane_sessions(None);
    state.sync_active_view();
    state.ensure_pane_controls();

    let workspace = if scene.is_project() {
        project.to_path_buf()
    } else {
        home.to_path_buf()
    };
    if scene.is_project() {
        state.set_active_pane_path(workspace.to_string_lossy().to_string());
    }

    state.conversations = vec![ConversationEntry::new(
        "home-workspace",
        if scene.is_project() {
            "Project workspace"
        } else {
            "No project"
        },
        "1346–1349.",
        "now",
    )
    .with_folder(if scene.is_project() { "goble-app" } else { "~" })];
    state.selected_id = Some("home-workspace".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(if scene.is_project() {
                "Choose the project folder."
            } else {
                "Start a conversation with no project."
            })],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            if scene.is_project() {
                "The chosen project overrides the home workspace."
            } else {
                "No project resolves to the home workspace."
            },
        ),
    ];
    state.chat_messages = messages.clone().into();
    state.pane_runtime.entry(pane).or_default().messages = messages.into();

    match scene {
        Scene::Files => {
            state.right_sidebar_open = false;
            state.sidebar_visible = false;
            // The Files tree lives in a workspace pane now (the left sidebar
            // is conversations-only), so the shot is the real Explorer pane.
            let active_space = state.active_space;
            if let Some(space) = state.spaces.get_mut(active_space) {
                let _ = space.set_leaf_kind(pane, PaneKind::Explorer);
            }
            state.explorer_expanded = HashSet::from([
                home.to_string_lossy().to_string(),
                home.join("Projects").to_string_lossy().to_string(),
                home.join("Projects")
                    .join("hello")
                    .to_string_lossy()
                    .to_string(),
                home.join("Projects")
                    .join("hello")
                    .join("src")
                    .to_string_lossy()
                    .to_string(),
                home.join("Documents").to_string_lossy().to_string(),
            ]);
            state.side_file = None;
            state.side_file_tab = None;
        }
        Scene::Breadcrumbs | Scene::Project => {
            state.right_sidebar_open = true;
            state.side_split_ratio = 0.52;
            let path = if scene.is_project() {
                project.join("src").join("ui").join("panel.rs")
            } else {
                home.join("Projects")
                    .join("hello")
                    .join("src")
                    .join("main.rs")
            };
            state.open_file_tab(path.to_string_lossy().to_string());
            state.side_file_tree_open = true;
            *state.side_file_tree_width.borrow_mut() = 248.0;
            state.active_side_tab = state
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
            let root = if scene.is_project() {
                project.to_path_buf()
            } else {
                home.to_path_buf()
            };
            state.explorer_expanded = HashSet::from([
                root.to_string_lossy().to_string(),
                root.join("src").to_string_lossy().to_string(),
                root.join("Projects").to_string_lossy().to_string(),
                root.join("Projects")
                    .join("hello")
                    .to_string_lossy()
                    .to_string(),
                root.join("Projects")
                    .join("hello")
                    .join("src")
                    .to_string_lossy()
                    .to_string(),
            ]);
        }
        Scene::Terminal => {
            state.sidebar_visible = false;
            state.right_sidebar_open = true;
            state.side_split_ratio = 0.52;
            let home_text = home.to_string_lossy().to_string();
            state.set_active_pane_path(home_text.clone());
            let screen = format!(
                "user@goble ~ % ls\r\n\
                 Documents  Downloads  Projects  README.md\r\n\
                 user@goble ~ % pwd\r\n\
                 {home_text}\r\n\
                 user@goble ~ % "
            );
            state
                .terminal
                .borrow_mut()
                .sessions
                .insert(pane, TerminalSession::preview_screen(&screen));
            state.side_terminal_pane = Some(pane);
            state.side_tabs = vec![SideTabKind::Terminal];
            state.active_side_tab = 0;
            state.side_rail_open = true;
            state.pane_terminal_scroll.remove(&pane);
            state.composer_focused = false;
        }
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
    let (home, project) = fixture()?;
    // The fallback reads the current OS user's home; pin it to the fixture so
    // both theme runs and every surface name the same directory.
    std::env::set_var("HOME", &home);
    let home_text = home.to_string_lossy().to_string();

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in [
            Scene::Files,
            Scene::Breadcrumbs,
            Scene::Terminal,
            Scene::Project,
        ] {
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
            seed(&mut view.state_rc().borrow_mut(), scene, &home, &project);
            let mut root: Box<dyn Element> = Box::new(view);
            // A measuring frame so the side panel and the tree know their
            // viewport, then the real shot.
            let _ =
                raster::render_commands(&mut root, goble_ui::geometry::vec2f(WIDTH, HEIGHT), &app);
            let path = out.join(format!("{}-{label}.png", scene.name()));
            raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, 2.0, None, &path,
            )?;
            println!("wrote {} (home {home_text})", path.display());
        }
    }
    Ok(())
}
