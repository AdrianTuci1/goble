//! Previews for the shared floating-surface placement rules.
//!
//! Usage: cargo run -p goble-app --example popover_behavior_preview
//! Output: docs/design/previews/popover-behavior-<scenario>-<dark|light>.png
//!
//! Three scenarios, each rendered in dark and light:
//!
//! * `bottom-right`: a menu whose trigger sits at the window's bottom-right
//!   corner. It has to flip above the trigger and left of its leading edge, and
//!   the whole casing must stay inside the window.
//! * `resized-open`: the same open menu in a wide and a narrow window, side by
//!   side. The panel re-measures with the smaller window (its list windows
//!   shorter) instead of being cropped.
//! * `long-list`: a twenty-row menu with the keyboard highlight far down the
//!   list. The menu windows the list and scrolled the highlighted row into view.
//!
//! The previews are real `PopupMenu` elements drawn by the production
//! rasterizer: the casing, rows, type, colors and highlight are the app's own.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, Container, EdgeInsets, Element, Fill, PopupMenu, PopupMenuItem, PopupMenuPosition,
    Stack, Text,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::theme::{ColorToken, Theme};
use image::RgbaImage;

const SCALE: f32 = 2.0;

fn background(app: &AppContext, size: Vector2F) -> Box<dyn Element> {
    Container::new(goble_ui::elements::Empty::new().with_size(size).finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .finish()
}

fn title(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_theme_color(ColorToken::Muted, app)
        .with_font_size(12.5)
        .finish()
}

/// The production trigger look: a compact card control with its label.
fn trigger(app: &AppContext, label: &str) -> Box<dyn Element> {
    Container::new(
        Text::new(label.to_string())
            .with_theme_color(ColorToken::Text, app)
            .with_font_size(12.5)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_border(app.theme.color(ColorToken::Border).into())
    .with_corner_radius(6.0)
    .with_padding(EdgeInsets::new(12.0, 6.0, 12.0, 6.0))
    .finish()
}

fn menu_items(count: usize) -> Vec<PopupMenuItem> {
    let labels = [
        "Uncommitted",
        "Branch",
        "Agent edit",
        "Last commit",
        "Work in a New Worktree",
        "Commit all changes",
        "Stage everything",
        "Push to origin",
        "Open pull request",
    ];
    (0..count)
        .map(|index| {
            let mut item = PopupMenuItem::new(labels[index % labels.len()].to_string());
            if index % 4 == 2 {
                item = item.with_description("The menu row that follows this grouping");
            }
            if index % 5 == 3 {
                item = item.with_separator_before();
            }
            item
        })
        .collect()
}

fn scene(
    app: &AppContext,
    size: Vector2F,
    caption: &str,
    menu: Box<dyn Element>,
    at: Vector2F,
) -> Box<dyn Element> {
    Stack::new()
        .with_children(vec![background(app, size)])
        .with_overlay(menu, at)
        .with_overlay(title(app, caption), vec2f(22.0, 18.0))
        .finish()
}

fn open_menu(
    app: &AppContext,
    items: Vec<PopupMenuItem>,
    position: PopupMenuPosition,
    rows: Option<usize>,
    highlight: Option<usize>,
    label: &str,
) -> Box<dyn Element> {
    let mut menu = PopupMenu::new(trigger(app, label), items)
        .with_open(Rc::new(RefCell::new(true)))
        .with_position(position);
    if let Some(rows) = rows {
        menu = menu.with_max_visible_rows(rows);
    }
    if let Some(index) = highlight {
        menu = menu.with_highlight_index(Rc::new(RefCell::new(Some(index))));
    }
    menu.finish()
}

fn render(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    mut root: Box<dyn Element>,
    size: Vector2F,
    tmp: &Path,
) -> anyhow::Result<RgbaImage> {
    app.set_window_size(size);
    let commands = raster::render_commands(&mut root, size, app);
    raster::rasterize_to_png(assets, app, &commands, size, SCALE, None, tmp)?;
    Ok(image::open(tmp)?.to_rgba8())
}

fn side_by_side(
    left: &RgbaImage,
    right: &RgbaImage,
    gap: u32,
    background: image::Rgba<u8>,
) -> RgbaImage {
    let width = left.width() + gap + right.width();
    let height = left.height().max(right.height());
    let mut out = RgbaImage::from_pixel(width, height, background);
    image::imageops::overlay(&mut out, left, 0, 0);
    image::imageops::overlay(&mut out, right, (left.width() + gap) as i64, 0);
    out
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let work = tempfile::tempdir()?;

    let wide = vec2f(900.0, 620.0);
    let narrow = vec2f(560.0, 460.0);

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let bg = {
            let c = app.theme.color(ColorToken::Bg);
            image::Rgba([c.r, c.g, c.b, 255])
        };

        // 1. Bottom-right trigger: the menu flips above and left.
        let bottom = vec2f(760.0, 520.0);
        let bottom_at = vec2f(bottom.x - 190.0, bottom.y - 46.0);
        let root = scene(
            &app,
            bottom,
            "760x520  |  trigger at the bottom-right  |  menu flips above + left, whole casing inside",
            open_menu(
                &app,
                menu_items(6),
                PopupMenuPosition::Below,
                None,
                None,
                "Uncommitted",
            ),
            bottom_at,
        );
        let image = render(
            &assets,
            &app,
            root,
            bottom,
            &work.path().join(format!("bottom-{label}.png")),
        )?;
        let path = out_dir.join(format!("popover-behavior-bottom-right-{label}.png"));
        image.save(&path)?;
        println!("wrote {}", path.display());

        // 2. The same open menu in a wide and a narrow window.
        let wide_at = vec2f(wide.x - 190.0, wide.y - 46.0);
        let wide_scene = scene(
            &app,
            wide,
            "900x620  |  open menu",
            open_menu(
                &app,
                menu_items(9),
                PopupMenuPosition::Below,
                None,
                None,
                "Uncommitted",
            ),
            wide_at,
        );
        let wide_image = render(
            &assets,
            &app,
            wide_scene,
            wide,
            &work.path().join(format!("resize-wide-{label}.png")),
        )?;
        let narrow_at = vec2f(narrow.x - 170.0, narrow.y - 44.0);
        let narrow_scene = scene(
            &app,
            narrow,
            "560x460  |  same open menu after the window shrinks",
            open_menu(
                &app,
                menu_items(9),
                PopupMenuPosition::Below,
                None,
                None,
                "Uncommitted",
            ),
            narrow_at,
        );
        let narrow_image = render(
            &assets,
            &app,
            narrow_scene,
            narrow,
            &work.path().join(format!("resize-narrow-{label}.png")),
        )?;
        let resized = side_by_side(&wide_image, &narrow_image, 32, bg);
        let path = out_dir.join(format!("popover-behavior-resized-open-{label}.png"));
        resized.save(&path)?;
        println!("wrote {}", path.display());

        // 3. A long menu windowed around a keyboard highlight deep in the list.
        let long = vec2f(760.0, 560.0);
        let long_at = vec2f(long.x - 200.0, long.y - 48.0);
        let root = scene(
            &app,
            long,
            "760x560  |  20 rows, highlight on row 14  |  the list scrolls independently",
            open_menu(
                &app,
                menu_items(20),
                PopupMenuPosition::AboveEnd,
                Some(8),
                Some(14),
                "Choose a directory",
            ),
            long_at,
        );
        let image = render(
            &assets,
            &app,
            root,
            long,
            &work.path().join(format!("long-{label}.png")),
        )?;
        let path = out_dir.join(format!("popover-behavior-long-list-{label}.png"));
        image.save(&path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
