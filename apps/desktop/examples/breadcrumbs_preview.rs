//! 1317–1319 previews: aligned side-panel chips, File-tab breadcrumbs with the
//! sibling popover open, and the single non-muted File-topbar toggle.
//!
//! The shots are the real `RootView`, not mocks: the chip strip is the live
//! `build_tab_strip`, the path row is the live breadcrumb builder, and the
//! popover is opened by clicking the real `src` segment through the event path.
//!
//! Usage: cargo run -p goble-app --example breadcrumbs_preview
//! Output: docs/design/previews/{side-tabs-aligned,file-breadcrumbs-popover,file-topbar-buttons}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_app::ui::file_breadcrumbs;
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
    /// Rest chips, a selected chip, a hovered chip and the `+`, all one height.
    Tabs,
    /// The File tab's path crumbs with the `src` sibling popover open.
    Paths,
    /// The same File tab without a popover: one non-muted sidebar toggle.
    Topbar,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::Tabs => "side-tabs-aligned",
            Self::Paths => "file-breadcrumbs-popover",
            Self::Topbar => "file-topbar-buttons",
        }
    }
}

fn write_workspace() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::create_dir_all(root.join("src").join("ui"))?;
    std::fs::create_dir_all(root.join("docs"))?;
    let mut source = String::from("//! Breadcrumb preview fixture.\n\n");
    for i in 0..36 {
        source.push_str(&format!(
            "pub fn crumb_step_{i:02}(value: usize) -> usize {{\n    value + {i}\n}}\n\n"
        ));
    }
    std::fs::write(root.join("src").join("breadcrumbs.rs"), source)?;
    std::fs::write(root.join("src").join("main.rs"), "fn main() {}\n")?;
    std::fs::write(
        root.join("src").join("ui").join("chrome.rs"),
        "fn chrome() {}\n",
    )?;
    std::fs::write(root.join("README.md"), "# Breadcrumbs\n")?;
    std::fs::write(root.join("docs").join("notes.md"), "# Notes\n")?;
    Ok(dir)
}

fn seed(state: &mut UiState, scene: Scene, workspace: &Path) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.side_panel_maximized = false;
    state.right_sidebar_open = true;
    state.set_active_pane_path(workspace.to_string_lossy().to_string());
    state.side_panel_anim = None;
    state.ensure_pane_controls();
    state.conversations =
        vec![
            ConversationEntry::new("breadcrumbs", "Breadcrumb polish", "1317–1319.", "now")
                .with_folder("Goble"),
        ];
    state.selected_id = Some("breadcrumbs".to_string());
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Align the chips and give the file path breadcrumbs.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The strip is one height, the path segments open their siblings, and the File topbar keeps one non-muted toggle.",
        ),
    ];
    state.chat_messages = messages.clone().into();
    let pane = state.active_pane_id;
    state.pane_runtime.entry(pane).or_default().messages = messages.into();

    match scene {
        Scene::Tabs => {
            state.side_split_ratio = 0.38;
            state.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
                SideTabKind::Review,
            ];
            state.side_file = None;
            state.side_file_tab = None;
            state.active_side_tab = 2;
        }
        Scene::Paths | Scene::Topbar => {
            state.side_split_ratio = 0.58;
            let path = workspace.join("src").join("breadcrumbs.rs");
            state.open_file_tab(path.to_string_lossy().to_string());
            state.side_file_tree_open = scene.name() == "file-topbar-buttons";
            *state.side_file_tree_width.borrow_mut() = 210.0;
            state.active_side_tab = state
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
        }
    }
    state.ensure_pane_controls();
}

fn text_origin(commands: &[RenderCommand], text: &str) -> Option<goble_ui::geometry::Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text: drawn,
            origin,
            ..
        } if drawn == text => Some(*origin),
        _ => None,
    })
}

fn click(root: &mut Box<dyn Element>, app: &AppContext, at: goble_ui::geometry::Vector2F) {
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
    let workspace = write_workspace()?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in [Scene::Tabs, Scene::Paths, Scene::Topbar] {
            file_breadcrumbs::close_menus();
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
            seed(&mut view.state_rc().borrow_mut(), scene, workspace.path());
            let mut root: Box<dyn Element> = Box::new(view);
            // First frame settles the measured window and the file read.
            let commands = raster::render_commands(&mut root, vec2f(WIDTH, HEIGHT), &app);
            let cursor = match scene {
                Scene::Tabs => text_origin(&commands, "Review")
                    .map(|origin| vec2f(origin.x + 12.0, origin.y + 7.0)),
                Scene::Paths => {
                    if let Some(origin) = text_origin(&commands, "src") {
                        let at = vec2f(origin.x + 8.0, origin.y + 6.0);
                        click(&mut root, &app, at);
                    }
                    Some(vec2f(WIDTH - 40.0, HEIGHT - 40.0))
                }
                Scene::Topbar => Some(vec2f(WIDTH - 120.0, HEIGHT - 60.0)),
            };
            let path = out.join(format!("{}-{label}.png", scene.name()));
            let _ = raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, 2.0, None, &path,
            )?;
            if let Some(cursor) = cursor {
                let _ = raster::render_element_to_png_at(
                    &assets, &app, &mut root, WIDTH, HEIGHT, 2.0, cursor, None, &path,
                )?;
            }
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
