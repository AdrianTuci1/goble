//! Close-up previews of the Review side panel's syntax highlighting.
//!
//! The surface is the real [`RootView`] with the side panel's Review tab open,
//! so the scene covers exactly the path the product draws: the review read,
//! the file cards and their prepared hunks, and the highlighter that lands
//! beside the frame. Each scene is a real git working tree with one changed
//! file, a multi-hunk diff, and function declarations and calls beside a
//! keyword, a type, a string, a number and a comment.
//!
//! The renderer settles the asynchronous highlighter first (the same worker
//! frames the window's idle heartbeat gives it), then writes one close-up.
//!
//! Usage: cargo run -p goble-app --example review_syntax_preview
//! Output: docs/design/previews/syntax-review-{typescript,rust}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{PaneKind, SideTabKind};
use goble_app::ui::{Pane, Space};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::color::ColorU;
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;

const FUNCTION: ColorU = ColorU::new(0x7a, 0xa2, 0xf7, 0xff);

/// The two source files, each a base revision and the changed revision the
/// review draws. The second hunk sits far enough down the file that git emits
/// two separate hunks.
fn source(language: Language, changed: bool) -> &'static str {
    match (language, changed) {
        (Language::TypeScript, false) => {
            "export function buildPanes(state: State): Pane[] {\n\
             \x20 const panes = collectPanes(state);\n\
             \x20 return layoutPanes(panes);\n\
             }\n\
             \n\
             // spacer 1\n\
             // spacer 2\n\
             // spacer 3\n\
             // spacer 4\n\
             // spacer 5\n\
             // spacer 6\n\
             export function drawReviewer(panes: Pane[]) {\n\
             \x20 render(panes);\n\
             }\n"
        }
        (Language::TypeScript, true) => {
            "export function buildPanes(state: State): Pane[] {\n\
             \x20 const panes = collectPanes(state);\n\
             \x20 const label = \"review\";\n\
             \x20 return layoutPanes(panes, label, 2);\n\
             }\n\
             \n\
             // spacer 1\n\
             // spacer 2\n\
             // spacer 3\n\
             // spacer 4\n\
             // spacer 5\n\
             // spacer 6\n\
             export function drawReviewer(panes: Pane[]) {\n\
             \x20 render(panes, \"final\", 1);\n\
             }\n"
        }
        (Language::Rust, false) => {
            "pub fn build_panes(state: &State) -> Vec<Pane> {\n\
             \x20   let panes = collect_panes(state);\n\
             \x20   layout_panes(&panes);\n\
             }\n\
             \n\
             // spacer 1\n\
             // spacer 2\n\
             // spacer 3\n\
             // spacer 4\n\
             // spacer 5\n\
             // spacer 6\n\
             pub fn draw_reviewer(panes: &[Pane]) {\n\
             \x20   render(panes);\n\
             }\n"
        }
        (Language::Rust, true) => {
            "pub fn build_panes(state: &State) -> Vec<Pane> {\n\
             \x20   let panes = collect_panes(state);\n\
             \x20   let label: &str = \"review\";\n\
             \x20   layout_panes(&panes, label, 2);\n\
             }\n\
             \n\
             // spacer 1\n\
             // spacer 2\n\
             // spacer 3\n\
             // spacer 4\n\
             // spacer 5\n\
             // spacer 6\n\
             pub fn draw_reviewer(panes: &[Pane]) {\n\
             \x20   render(panes, \"final\", 1);\n\
             }\n"
        }
    }
}

#[derive(Clone, Copy)]
enum Language {
    TypeScript,
    Rust,
}

impl Language {
    fn path(self) -> &'static str {
        match self {
            Self::TypeScript => "src/panes.ts",
            Self::Rust => "src/render.rs",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::Rust => "rust",
        }
    }

    fn function_name(self) -> &'static str {
        match self {
            Self::TypeScript => "buildPanes",
            Self::Rust => "build_panes",
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

/// A repository whose one changed file is the scene's language.
fn repository(language: Language) -> anyhow::Result<tempfile::TempDir> {
    let repo = tempfile::tempdir()?;
    let dir = repo.path();
    git(dir, &["init", "-q"])?;
    git(dir, &["config", "user.email", "preview@goble.local"])?;
    git(dir, &["config", "user.name", "Goble Preview"])?;
    std::fs::create_dir_all(dir.join("src"))?;
    std::fs::write(dir.join(language.path()), source(language, false))?;
    git(dir, &["add", "."])?;
    git(dir, &["commit", "-qm", "seed"])?;
    std::fs::write(dir.join(language.path()), source(language, true))?;
    Ok(repo)
}

/// Lay out and paint until the worker's function colour is on screen. The
/// review highlights beside the frame, so a preview has to give it the frames
/// the idle window would.
fn settled(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    canvas: Vector2F,
    function: &str,
) -> Vec<RenderCommand> {
    let start = std::time::Instant::now();
    loop {
        let commands = raster::render_commands(root, canvas, app);
        let coloured = commands.iter().any(|command| {
            matches!(command, RenderCommand::DrawText { text, color, .. }
                if text == function && *color == FUNCTION)
        });
        if coloured {
            return commands;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the review highlighter never coloured {function}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn scene(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    language: Language,
    out: &Path,
) -> anyhow::Result<()> {
    let repo = repository(language)?;
    let root_path = repo.path().to_string_lossy().to_string();
    let thread_store = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(thread_store.path())?,
    ));
    let view = RootView::new(app, &desktop, None);
    {
        let state = view.state_rc();
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.sidebar_visible = false;
        s.spaces = vec![Space::unnamed(Pane::Leaf {
            id: 7,
            kind: PaneKind::Chat,
        })];
        s.active_space = 0;
        s.active_pane_id = 7;
        s.side_tabs = vec![SideTabKind::Review];
        s.active_side_tab = 0;
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.pane_sessions.entry(7).or_default().path = root_path.clone();
        s.side_review = Some((7, root_path));
        s.select_diff_file(7, Some(language.path().to_string()));
    }

    let canvas = vec2f(980.0, 720.0);
    let mut root: Box<dyn Element> = Box::new(view);
    let commands = settled(&mut root, app, canvas, language.function_name());
    raster::rasterize_to_png(assets, app, &commands, canvas, 2.0, None, out)?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for language in [Language::TypeScript, Language::Rust] {
            let out = dir.join(format!("syntax-review-{}-{label}.png", language.name()));
            scene(&assets, &app, language, &out)?;
            println!("wrote {}", out.display());
        }
    }
    Ok(())
}
