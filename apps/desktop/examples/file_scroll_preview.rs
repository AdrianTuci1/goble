//! Headless previews for the side-panel file tab's flush viewer and its
//! scrolling.
//!
//! Usage: cargo run -p goble-app --example file_scroll_preview
//! Output: docs/design/previews/side-file-tab-{flush,scroll-middle,scroll-end,
//!         markdown}-{dark,light}.png and the 1298/1299/1300 Find-bar +
//!         compact Commit previews: find-bar-{open,no-results,toggles,next,
//!         closed}-{dark,light}.png, review-commit-compact-{dark,light}.png.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, EdgeInsets, Element, Fill, Flex, MainAxisSize, Text,
};
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{vec2f, Vector2F};

fn window() -> Vector2F {
    vec2f(1600.0, 1000.0)
}

fn workspace() -> anyhow::Result<PathBuf> {
    let root = PathBuf::from("/tmp/goble-work/file-scroll-preview");
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    std::fs::create_dir_all(root.join("src"))?;
    std::fs::create_dir_all(root.join("docs"))?;
    std::fs::create_dir_all(root.join("assets"))?;
    for i in 0..26 {
        std::fs::write(
            root.join("src").join(format!("module_{i:02}.rs")),
            format!("// module {i}\npub fn value_{i}() -> usize {{ {i} }}\n"),
        )?;
    }
    let long: String = (0..400)
        .map(|i| {
            format!(
                "pub fn step_{i:03}(input: usize) -> usize {{\n    let scaled = input * {i};\n    scaled + {i}\n}}\n\n"
            )
        })
        .collect();
    std::fs::write(root.join("src").join("long.rs"), long)?;
    let markdown = (0..90)
        .map(|i| {
            format!(
                "## Section {i}\n\nThis is paragraph {i} of the real Markdown document. It has \
                 enough text to wrap across the file viewer's lane, so the measured inset is \
                 the text's own and not a one-line accident.\n\n- first item {i}\n- second item {i}\n\n"
            )
        })
        .collect::<String>();
    std::fs::write(
        root.join("docs").join("guide.md"),
        format!("# Goble guide\n\n{markdown}"),
    )?;
    // 1299/1300: a short file with three targets for the Find-bar previews.
    std::fs::write(
        root.join("src").join("find_me.rs"),
        "pub fn search_target(value: usize) -> usize {\n    let first = value + 1;\n    let second = value + 2;\n    first + second\n}\n\npub fn other() -> usize {\n    0\n}\n",
    )?;
    // A real PNG the image viewer opens: a deterministic gradient, so the
    // preview's fit is measurable rather than a placeholder mark.
    let mut shot = image::RgbaImage::new(640, 360);
    for (x, y, pixel) in shot.enumerate_pixels_mut() {
        let r = (30 + x * 180 / 639) as u8;
        let g = (70 + y * 120 / 359) as u8;
        let b = (180 - x * 80 / 639) as u8;
        *pixel = image::Rgba([r, g, b, 255]);
    }
    shot.save(root.join("assets").join("preview.png"))?;
    Ok(root)
}

/// Open `path` in the side-panel file tab over the real workspace tree and
/// return the shared state beside the tree that draws it.
fn state_for(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    root: &Path,
    path: PathBuf,
) -> (Box<dyn Element>, Rc<RefCell<UiState>>) {
    let view = RootView::new(app, desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        s.side_split_ratio = 0.55;
        s.set_active_pane_path(root.to_string_lossy().to_string());
        s.open_file_tab(path.to_string_lossy().to_string());
        s.side_file_tree_open = true;
        *s.side_file_tree_width.borrow_mut() = 252.0;
        // The first draw measures the viewer; the scroll previews then move
        // the same handle before the final render.
        s.ensure_pane_controls();
    }
    (Box::new(view), state)
}

fn scroll_to(state: &Rc<RefCell<UiState>>, fraction: f32) {
    let scroll = state
        .borrow()
        .file_scroll
        .get(&goble_app::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the file viewer has a scroll state");
    let max = scroll.borrow().max_offset();
    scroll.borrow_mut().scroll_by(max * fraction);
}

fn render(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    element: &mut Box<dyn Element>,
    out: &Path,
) -> anyhow::Result<()> {
    raster::render_element_to_png(assets, app, element, window().x, window().y, 2.0, None, out)?;
    println!("wrote {}", out.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let root = workspace()?;
    let store_dir = tempfile::tempdir()?;
    let desktop = DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store_dir.path())?,
    );

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let code = root.join("src").join("long.rs");
        let (mut element, state) = state_for(&app, &desktop, &root, code);
        // A measuring frame, then the top-of-file flush shot.
        let _ = raster::render_commands(&mut element, window(), &app);
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("side-file-tab-flush-{label}.png")),
        )?;

        // The viewport is measured now; move the real scroll handle to the
        // middle and then to the end, drawing the rebuilt tree each time.
        let _ = raster::render_commands(&mut element, window(), &app);
        scroll_to(&state, 0.5);
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("side-file-tab-scroll-middle-{label}.png")),
        )?;
        let _ = raster::render_commands(&mut element, window(), &app);
        scroll_to(&state, 1.0);
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("side-file-tab-scroll-end-{label}.png")),
        )?;

        let image_path = root.join("assets").join("preview.png");
        let (mut element, _state) = state_for(&app, &desktop, &root, image_path);
        let _ = raster::render_commands(&mut element, window(), &app);
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("side-file-tab-image-{label}.png")),
        )?;

        let markdown = root.join("docs").join("guide.md");
        let (mut element, state) = state_for(&app, &desktop, &root, markdown);
        {
            let mut s = state.borrow_mut();
            s.side_file_formatted = true;
            s.active_side_tab = s
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
        }
        let _ = raster::render_commands(&mut element, window(), &app);
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("side-file-tab-markdown-{label}.png")),
        )?;

        // 1299/1300: the Find bar over the file code. The tree folds away so
        // the band and the code are the whole panel, as in the reference.
        let find_path = root.join("src").join("find_me.rs");
        let (mut element, state) = state_for(&app, &desktop, &root, find_path);
        {
            let mut s = state.borrow_mut();
            s.side_file_tree_open = false;
            s.open_file_find();
            s.set_file_find_query("value".to_string());
        }
        let _ = raster::render_commands(&mut element, window(), &app);
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("find-bar-open-{label}.png")),
        )?;
        state
            .borrow_mut()
            .set_file_find_query("missing_symbol".to_string());
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("find-bar-no-results-{label}.png")),
        )?;
        {
            let mut s = state.borrow_mut();
            s.set_file_find_query("value".to_string());
            s.toggle_file_find_case();
            s.toggle_file_find_whole_word();
            s.toggle_file_find_regex();
        }
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("find-bar-toggles-{label}.png")),
        )?;
        state.borrow_mut().next_file_find();
        state.borrow_mut().next_file_find();
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("find-bar-next-{label}.png")),
        )?;
        state.borrow_mut().close_file_find();
        render(
            &assets,
            &app,
            &mut element,
            &out_dir.join(format!("find-bar-closed-{label}.png")),
        )?;

        // 1298 + FL 1316: the compact Review Commit beside the Automations New
        // control, at their real shared box. Commit's outer ends are 100%
        // capsule semicircles in every state, so the live, disabled and busy
        // shapes are all on the sheet; New keeps its compact 6/7 register.
        let new = goble_app::ui::crons::build_new_preview_control(&app);
        let commit = goble_app::ui::diff_panel::build_commit_preview_control(&app, false, None);
        let disabled = goble_app::ui::diff_panel::build_commit_preview_control(
            &app,
            true,
            Some("Working tree clean"),
        );
        let busy = goble_app::ui::diff_panel::build_commit_preview_control(
            &app,
            true,
            Some("Committing…"),
        );
        let group = |name: &str, control: Box<dyn Element>| -> Box<dyn Element> {
            Flex::column()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Start)
                .with_spacing(8.0)
                .with_child(
                    Text::new(name.to_string())
                        .with_font_size(11.0)
                        .with_theme_color(ColorToken::Muted, &app)
                        .finish(),
                )
                .with_child(control)
                .finish()
        };
        let mut sheet = Container::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Start)
                .with_spacing(28.0)
                .with_child(group("Automations New · 6/7", new))
                .with_child(group("Commit · live capsule", commit))
                .with_child(group("Commit · disabled", disabled))
                .with_child(group("Commit · busy", busy))
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .with_padding(EdgeInsets::uniform(20.0))
        .finish();
        raster::render_element_to_png(
            &assets,
            &app,
            &mut sheet,
            1080.0,
            170.0,
            2.0,
            None,
            &out_dir.join(format!("review-commit-compact-{label}.png")),
        )?;
        println!("wrote {}", out_dir.join(format!("review-commit-compact-{label}.png")).display());
    }
    Ok(())
}
