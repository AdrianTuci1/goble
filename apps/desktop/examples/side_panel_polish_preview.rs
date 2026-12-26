//! Full-window dark+light previews for the FH side-panel polish round.
//!
//! The shots are the real `RootView`, not mocks. They show the sidebar's
//! trailing 1 px rule (and its resize edge) beside the File panel, the file
//! tab's type glyph, the `Bg` file page with basename-only tree rows, and the
//! overflowing tab strip whose `+` stops exactly 30 pt before the window
//! controls.
//!
//! The three breadcrumb scenes open files that live INSIDE the workspace root
//! (a named `goble/` folder under the fixture tempdir), so the path row is the
//! workspace-relative segments `build_file_breadcrumbs` really draws at runtime
//! — not the absolute-path form. The wide and popover scenes show that segmented
//! row and one folder segment's sibling menu; the narrow scene shows the same
//! builder's `BreadcrumbTitle` left-clipped fallback, which keeps the file name
//! on the right.
//!
//! Usage: cargo run -p goble-app --example side_panel_polish_preview
//! Output: docs/design/previews/side-polish-{file,tabs-full,tabs-narrow,
//! search-path-right-clip,search-path-narrow-340,search-path-narrow-420,
//! search-results-many-top,search-results-many-scrolled,breadcrumb-wide,
//! breadcrumb-popover,breadcrumb-left-clip}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_app::ui::SearchRow;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, EventContext};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::RenderCommand;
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
    SearchPathNarrow340,
    SearchPathNarrow420,
    SearchManyTop,
    SearchManyScrolled,
    ScrollEmpty,
    ScrollClamped,
    BreadcrumbWide,
    BreadcrumbPopover,
    BreadcrumbLeft,
}

impl Scene {
    fn all() -> [Self; 13] {
        [
            Self::File,
            Self::TabsFull,
            Self::TabsNarrow,
            Self::SearchPath,
            Self::SearchPathNarrow340,
            Self::SearchPathNarrow420,
            Self::SearchManyTop,
            Self::SearchManyScrolled,
            Self::ScrollEmpty,
            Self::ScrollClamped,
            Self::BreadcrumbWide,
            Self::BreadcrumbPopover,
            Self::BreadcrumbLeft,
        ]
    }

    fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::TabsFull => "tabs-full",
            Self::TabsNarrow => "tabs-narrow",
            Self::SearchPath => "search-path-right-clip",
            Self::SearchPathNarrow340 => "search-path-narrow-340",
            Self::SearchPathNarrow420 => "search-path-narrow-420",
            Self::SearchManyTop => "search-results-many-top",
            Self::SearchManyScrolled => "search-results-many-scrolled",
            Self::ScrollEmpty => "scroll-empty",
            Self::ScrollClamped => "scroll-clamped",
            Self::BreadcrumbWide => "breadcrumb-wide",
            Self::BreadcrumbPopover => "breadcrumb-popover",
            Self::BreadcrumbLeft => "breadcrumb-left-clip",
        }
    }

    /// What the real File-tab builder draws in this scene. Printed with each
    /// shot so the evidence names its production path instead of implying a
    /// synthetic breadcrumb component.
    fn builder(self) -> Option<&'static str> {
        match self {
            Self::BreadcrumbWide | Self::BreadcrumbPopover => Some(
                "RootView + open_file_tab -> build_file_breadcrumbs (segmented workspace-relative row)",
            ),
            Self::BreadcrumbLeft => Some(
                "RootView + open_file_tab -> build_file_breadcrumbs (BreadcrumbTitle left-clipped fallback)",
            ),
            Self::SearchPath
            | Self::SearchPathNarrow340
            | Self::SearchPathNarrow420
            | Self::SearchManyTop
            | Self::SearchManyScrolled => Some(
                "RootView -> build_overview_content (real Overview search results; one-line row, path_text right-clipped)",
            ),
            Self::ScrollEmpty | Self::ScrollClamped => Some(
                "RootView -> build_overview_content (real Overview list; wheel dispatched after the measuring frame)",
            ),
            _ => None,
        }
    }

    /// The many-result scenes are a shorter window so the result list really
    /// overflows and the wheel has something to reveal; every other scene is
    /// the full 1380x920 product window.
    fn size(self) -> Vector2F {
        match self {
            Self::SearchManyTop | Self::SearchManyScrolled | Self::ScrollClamped => {
                vec2f(WIDTH, 580.0)
            }
            _ => vec2f(WIDTH, HEIGHT),
        }
    }

    fn scrolls(self) -> bool {
        matches!(
            self,
            Self::SearchManyScrolled | Self::ScrollEmpty | Self::ScrollClamped
        )
    }

    /// The wheel delta the scroll scenes send after the measuring frame. The
    /// empty scene proves a fitting panel is a no-op; the clamped scene sends
    /// far more travel than the content holds, so the shot is the real end of
    /// the list rather than a number picked to land there.
    fn wheel_delta(self) -> f32 {
        match self {
            Self::ScrollClamped => -100_000.0,
            _ => -260.0,
        }
    }
}

const DEEP_FILE: &str = "extremely_long_breadcrumb_file_name.rs";
const BREADCRUMB_FILE: &str = "breadcrumb_target.rs";
const WIDE_FILE: &str = "file_breadcrumbs.rs";

fn deep_file(workspace: &Path, name: &str) -> std::path::PathBuf {
    workspace
        .join("projects")
        .join("goble")
        .join("apps")
        .join("desktop")
        .join("src")
        .join("ui")
        .join("components")
        .join("reviewer")
        .join(name)
}

/// A shallow enough path for the segmented row to fit a wide File panel.
fn wide_file(workspace: &Path) -> std::path::PathBuf {
    workspace
        .join("apps")
        .join("desktop")
        .join("src")
        .join("ui")
        .join(WIDE_FILE)
}

fn write_workspace() -> anyhow::Result<(tempfile::TempDir, PathBuf)> {
    let dir = tempfile::tempdir()?;
    // The workspace root gets a stable name: `crumbs_for` starts the row at
    // the workspace's own basename, so the shot reads `goble / apps / ...`
    // instead of a random temp-directory name.
    let root = dir.path().join("goble");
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
    std::fs::write(
        root.join("src").join("ui").join("chrome.rs"),
        "fn chrome() {}\n",
    )?;
    // The wide/popover breadcrumb fixture also lives inside the workspace.
    // Its siblings under `apps/desktop` are what the `src` segment's popover
    // lists through `entries_of`.
    let wide_dir = root.join("apps").join("desktop").join("src").join("ui");
    std::fs::create_dir_all(&wide_dir)?;
    std::fs::write(
        wide_dir.join(WIDE_FILE),
        "//! The File topbar path builder.\nfn breadcrumbs() {}\n",
    )?;
    std::fs::write(
        root.join("apps")
            .join("desktop")
            .join("src")
            .join("main.rs"),
        "fn main() {}\n",
    )?;
    std::fs::write(
        root.join("apps").join("desktop").join("build.rs"),
        "fn main() {}\n",
    )?;
    std::fs::write(
        root.join("apps").join("desktop").join("Cargo.toml"),
        "[package]\nname = \"goble-desktop\"\n",
    )?;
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
    std::fs::write(
        deep.join(DEEP_FILE),
        "//! A path long enough to clip.\nfn breadcrumb() {}\n",
    )?;
    std::fs::write(
        deep.join(BREADCRUMB_FILE),
        "//! A deep breadcrumb with a readable file name.\nfn target() {}\n",
    )?;
    std::fs::write(root.join("README.md"), "# Side-panel polish\n")?;
    std::fs::write(root.join("docs").join("notes.md"), "# Notes\n")?;
    Ok((dir, root))
}

/// The two long-path result rows the wide/narrow previews share. Both names
/// match the `report` query so both are real rows in the Overview search list.
fn long_search_rows() -> Vec<SearchRow> {
    [
        (
            "report_generation.rs",
            "/Users/adrian/Projects/goble/apps/desktop/src/ui/reviewer/report_generation.rs",
        ),
        (
            "quarterly_report.md",
            "/Users/adrian/Projects/goble/workspaces/team-notes/2026/q2/quarterly_report.md",
        ),
    ]
    .into_iter()
    .map(|(name, path)| SearchRow {
        path: path.to_string(),
        name: name.to_string(),
        line: None,
        text: name.to_string(),
    })
    .collect()
}

fn many_search_rows() -> Vec<SearchRow> {
    (0..30)
        .map(|index| {
            let name = format!("report_{index:02}.rs");
            SearchRow {
                path: format!(
                    "/Users/adrian/Projects/goble/workspaces/team-notes/2026/q2/src/{name}"
                ),
                name: name.clone(),
                line: None,
                text: name,
            }
        })
        .collect()
}

/// Put the real Overview launcher into a Documents result scene. `ratio` is
/// the split share that produces the requested side-panel width; the panel
/// width is printed with each shot.
fn seed_search(state: &mut UiState, ratio: f32, rows: Vec<SearchRow>) {
    state.side_split_ratio = ratio;
    state.side_tabs = vec![SideTabKind::Overview];
    state.active_side_tab = 0;
    state.global_search_query = "report".to_string();
    state.global_search_focused = false;
    state.global_search_searched = true;
    state.global_search_rows = rows;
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
            ConversationEntry::new("side-polish", "Side-panel polish", "FH 1287–1292.", "now")
                .with_folder("Goble"),
        ];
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
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();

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
            state.open_file_tab(
                deep_file(workspace, DEEP_FILE)
                    .to_string_lossy()
                    .to_string(),
            );
            state.side_tabs.push(SideTabKind::Terminal);
            state.side_tabs.push(SideTabKind::Files);
            state.side_tabs.push(SideTabKind::Agent);
            state.side_file_tree_open = false;
        }
        // 1689-1692: the same real Overview search result row at a wide panel.
        // The row is one line: the name stays visible and the long workspace
        // path right-clips before the panel edge.
        Scene::SearchPath => seed_search(state, 0.55, long_search_rows()),
        // The owner's narrow 340-420 pt panel widths. At 1380x920 a 0.32 split
        // share is ~343 pt and 0.39 is ~418 pt (the sheet is 1072 pt wide).
        Scene::SearchPathNarrow340 => seed_search(state, 0.32, long_search_rows()),
        Scene::SearchPathNarrow420 => seed_search(state, 0.39, long_search_rows()),
        // A query with many long-path results: the top shot and the same list
        // after the wheel has scrolled it (the later rows come into view).
        Scene::SearchManyTop => seed_search(state, 0.32, many_search_rows()),
        Scene::SearchManyScrolled => seed_search(state, 0.32, many_search_rows()),
        // ID 1754: the side panel's empty/home surface with every row fitting.
        // The preview frame is taken after a real wheel over the panel, so the
        // unchanged top position is the no-op itself, not just the first frame.
        Scene::ScrollEmpty => {
            state.side_split_ratio = 0.5;
            state.side_tabs = vec![SideTabKind::Overview];
            state.active_side_tab = 0;
            state.global_search_query.clear();
            state.global_search_rows.clear();
        }
        // ID 1754/1759: many results with far more wheel travel than the list
        // holds. The panel clamps at content height - viewport, so the shot is
        // the real end of the content with no blank page below it.
        Scene::ScrollClamped => seed_search(state, 0.32, many_search_rows()),
        // 1684-1686: the same real File-tab breadcrumb builder, wide enough
        // for the workspace-relative folder segments to stay visible. The
        // popover scene clicks the real `src` segment so its sibling menu is
        // the production `PopupMenu` for that crumb.
        Scene::BreadcrumbWide | Scene::BreadcrumbPopover => {
            state.side_split_ratio = 0.74;
            state.open_file_tab(wide_file(workspace).to_string_lossy().to_string());
            state.side_file_tree_open = false;
        }
        // 1680/1684-1686: the File tab's long breadcrumb is one line, clipped
        // from the left with the file name still at the right edge. The file
        // is inside the workspace root, so the fallback path is the
        // workspace-relative label run from the real builder.
        Scene::BreadcrumbLeft => {
            state.side_split_ratio = 0.5;
            state.open_file_tab(
                deep_file(workspace, BREADCRUMB_FILE)
                    .to_string_lossy()
                    .to_string(),
            );
            state.side_file_tree_open = false;
        }
    }
    state.ensure_pane_controls();
}

/// The origin of a topbar label, so a preview click lands on the real segment
/// instead of a guessed coordinate.
fn topbar_label_origin(commands: &[RenderCommand], label: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. } if text == label && origin.y < 80.0 => {
            Some(*origin)
        }
        _ => None,
    })
}

fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, app);
    }
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;
    let (_workspace_dir, workspace) = write_workspace()?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in Scene::all() {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            let size = scene.size();
            app.set_window_size(size);
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            let state = view.state_rc();
            seed(&mut state.borrow_mut(), scene, &workspace);
            let mut root: Box<dyn Element> = Box::new(view);
            let path = out.join(format!("side-polish-{}-{label}.png", scene.name()));

            // The popover scene opens the real `src` segment through the event
            // path, exactly like a click in the app; every other scene is the
            // plain first frame.
            let cursor = if matches!(scene, Scene::BreadcrumbPopover) {
                let first = raster::render_commands(&mut root, size, &app);
                let at = topbar_label_origin(&first, "src")
                    .map(|origin| vec2f(origin.x + 8.0, origin.y + 6.0))
                    .unwrap_or_else(|| vec2f(WIDTH - 80.0, 70.0));
                click(&mut root, &app, at);
                Some(at)
            } else {
                None
            };

            // The many-result shot scrolls the real Overview list after its
            // first layout, exactly like a wheel over the panel. The second
            // frame is the scrolled result list.
            if scene.scrolls() {
                let _ = raster::render_commands(&mut root, size, &app);
                let mut ctx = EventContext::default();
                let over_panel = vec2f(WIDTH - 120.0, 260.0);
                let _ = root.dispatch_event(
                    &DispatchedEvent::MouseMove {
                        position: over_panel,
                    },
                    &mut ctx,
                    &app,
                );
                let _ = root.dispatch_event(
                    &DispatchedEvent::Scroll {
                        delta: vec2f(0.0, scene.wheel_delta()),
                        precise: false,
                        position: None,
                    },
                    &mut ctx,
                    &app,
                );
                let (offset, max) = {
                    let state = state.borrow();
                    let scroll = state.overview_scroll.borrow();
                    (scroll.offset(), scroll.max_offset())
                };
                assert!(
                    max.is_finite(),
                    "{}: the scroll range must be finite ({max})",
                    scene.name()
                );
                match scene {
                    Scene::ScrollEmpty => assert_eq!(
                        (offset, max),
                        (0.0, 0.0),
                        "{}: a fitting panel must not scroll",
                        scene.name()
                    ),
                    Scene::ScrollClamped => assert_eq!(
                        offset,
                        max,
                        "{}: the over-scrolled panel must clamp at the content end",
                        scene.name()
                    ),
                    _ => {}
                }
                println!(
                    "{}: wheel -> offset {offset} / max {max} (clamped: {})",
                    scene.name(),
                    offset == max
                );
            }

            if let Some(cursor) = cursor {
                raster::render_element_to_png_at(
                    &assets, &app, &mut root, size.x, size.y, 2.0, cursor, None, &path,
                )?;
            } else {
                raster::render_element_to_png(
                    &assets, &app, &mut root, size.x, size.y, 2.0, None, &path,
                )?;
            }
            match scene.builder() {
                Some(builder) => println!("wrote {} [{builder}]", path.display()),
                None => println!("wrote {}", path.display()),
            }
        }
    }
    Ok(())
}
