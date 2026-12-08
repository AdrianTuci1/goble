//! Full-window dark+light previews for the FH side-panel polish round.
//!
//! The shots are the real `RootView`, not mocks. They show the sidebar's
//! trailing 1 px rule (and its resize edge) beside the File panel, the file
//! tab's type glyph, the `Bg` file page with basename-only tree rows, and the
//! overflowing tab strip whose `+` stops exactly 30 pt before the window
//! controls.
//!
//! Usage: cargo run -p goble-app --example side_panel_polish_preview
//! Output: docs/design/previews/side-polish-{file,tabs-full,tabs-narrow,search-path-right-clip,breadcrumb-left-clip}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_app::ui::SearchRow;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry};

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;

#[derive(Clone, Copy)]
enum Scene {
    File,
    TabsFull,
    TabsNarrow,
    SearchPath,
    BreadcrumbLeft,
}

impl Scene {
    fn all() -> [Self; 5] {
        [
            Self::File,
            Self::TabsFull,
            Self::TabsNarrow,
            Self::SearchPath,
            Self::BreadcrumbLeft,
        ]
    }

    fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::TabsFull => "tabs-full",
            Self::TabsNarrow => "tabs-narrow",
            Self::SearchPath => "search-path-right-clip",
            Self::BreadcrumbLeft => "breadcrumb-left-clip",
        }
    }
}

const DEEP_FILE: &str = "extremely_long_breadcrumb_file_name.rs";

fn deep_file(workspace: &Path) -> std::path::PathBuf {
    workspace
        .join("projects")
        .join("goble")
        .join("apps")
        .join("desktop")
        .join("src")
        .join("ui")
        .join("components")
        .join("reviewer")
        .join(DEEP_FILE)
}

fn write_workspace() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::create_dir_all(root.join("src").join("ui"))?;
    std::fs::create_dir_all(root.join("docs"))?;
    let mut source = String::from(
        "//! Side-panel polish fixture.\n//!\n//! The File tab draws this with the real syntax colours.\n\n",
    );
    for i in 0..42 {
        source.push_str(&format!(
            "pub fn polish_step_{i:02}(value: usize) -> usize {{\n    let scaled = value * {i};\n    scaled + {i}\n}}\n\n"
        ));
    }
    std::fs::write(root.join("src").join("side_panel.rs"), source)?;
    std::fs::write(root.join("src").join("ui").join("chrome.rs"), "fn chrome() {}\n")?;
    let deep = root
        .join("projects")
        .join("goble")
        .join("apps")
        .join("desktop")
        .join("src")
        .join("ui")
        .join("components")
        .join("reviewer");
    std::fs::create_dir_all(&deep)?;
    std::fs::write(deep.join(DEEP_FILE), "//! A path long enough to clip.\nfn breadcrumb() {}\n")?;
    std::fs::write(root.join("README.md"), "# Side-panel polish\n")?;
    std::fs::write(root.join("docs").join("notes.md"), "# Notes\n")?;
    Ok(dir)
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
    state.conversations = vec![ConversationEntry::new(
        "side-polish",
        "Side-panel polish",
        "FH 1287–1292.",
        "now",
    )
    .with_folder("Goble")];
    state.selected_id = Some("side-polish".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Polish the side-panel chrome.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The File tab, the add control and the review commit now match their references.",
        ),
    ];
    state.chat_messages = messages.clone();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages;

    match scene {
        Scene::File => {
            state.side_split_ratio = 0.5;
            let path = workspace.join("src").join("side_panel.rs");
            state.open_file_tab(path.to_string_lossy().to_string());
            state.side_file_tree_open = true;
            *state.side_file_tree_width.borrow_mut() = 252.0;
            state.active_side_tab = state
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
        }
        Scene::TabsFull => {
            state.side_split_ratio = 0.33;
            state.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
                SideTabKind::Review,
                SideTabKind::Browser,
                SideTabKind::TaskOutput,
            ];
            state.side_file = None;
            state.side_file_tab = None;
            state.active_side_tab = 2;
        }
        // 1679: a narrow strip whose long file tab is capped and ellipsized;
        // the other chips keep their own widths and the `+` stays clear of the
        // trailing window controls.
        Scene::TabsNarrow => {
            state.side_split_ratio = 0.30;
            state.open_file_tab(deep_file(workspace).to_string_lossy().to_string());
            state.side_tabs.push(SideTabKind::Terminal);
            state.side_tabs.push(SideTabKind::Files);
            state.side_tabs.push(SideTabKind::Agent);
            state.side_file_tree_open = false;
        }
        // 1680: a search result's long path in the side panel is one line,
        // clipped on the right.
        Scene::SearchPath => {
            state.side_split_ratio = 0.34;
            state.side_tabs = vec![SideTabKind::Overview];
            state.active_side_tab = 0;
            state.global_search_query = "report".to_string();
            state.global_search_focused = false;
            state.global_search_searched = true;
            state.global_search_rows = vec![
                SearchRow {
                    path: "/Users/adrian/Projects/goble/apps/desktop/src/ui/reviewer/report_generation.rs"
                        .to_string(),
                    name: "report_generation.rs".to_string(),
                    line: None,
                    text: "report_generation.rs".to_string(),
                },
                SearchRow {
                    path: "/Users/adrian/Projects/goble/apps/desktop/src/ui/reviewer/report_generation.rs"
                        .to_string(),
                    name: "report_generation.rs".to_string(),
                    line: Some(42),
                    text: "fn build_report_summary() -> ReportSummary {".to_string(),
                },
            ];
        }
        // 1680: the File tab's long breadcrumb is one line, clipped from the
        // left with the file name still at the right edge.
        Scene::BreadcrumbLeft => {
            state.side_split_ratio = 0.32;
            state.open_file_tab(deep_file(workspace).to_string_lossy().to_string());
            state.side_file_tree_open = false;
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
    let workspace = write_workspace()?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in Scene::all() {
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
            seed(&mut view.state_rc().borrow_mut(), scene, workspace.path());
            let mut root: Box<dyn Element> = Box::new(view);
            let path = out.join(format!("side-polish-{}-{label}.png", scene.name()));
            // Two frames settle the measured window and the file read; the
            // third is the shot.
            raster::render_element_to_png(
                &assets,
                &app,
                &mut root,
                WIDTH,
                HEIGHT,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
