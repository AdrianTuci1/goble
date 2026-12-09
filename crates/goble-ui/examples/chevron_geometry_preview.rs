//! Headless previews of the disclosure chevron in a normal control and a
//! compact composer chip. Both are the real components the app builds:
//! `Select` draws the 16 pt control chevron and `ContextPill` the 12 pt chip
//! chevron. The tight SVG geometry centres each glyph in its own size, with no
//! per-usage paint offset.
//!
//! Usage: cargo run -p goble-ui --example chevron_geometry_preview
//! Output: docs/design/previews/chevron-geometry-normal-compact-{dark,light}.png

#[path = "composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, ContextPill, CrossAxisAlignment, EdgeInsets, Element, Flex, MainAxisSize, Padding,
    PopupMenuItem, Select, SelectOption, Text,
};
use goble_ui::theme::{ColorToken, Theme};

fn label(text: &str, app: &AppContext) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(16.0 / 12.0)
        .with_theme_color(ColorToken::Muted, app)
        .finish()
}

fn canvas(app: &AppContext) -> Box<dyn Element> {
    let normal = Select::new(vec![
        SelectOption::new("Normal chip", "normal"),
        SelectOption::new("Another option", "other"),
    ])
    .with_selected_index(0)
    .finish();

    let compact = ContextPill::new("folder", "Compact chip")
        .with_menu(
            vec![PopupMenuItem::new("file-tool-rows-preview")],
            Rc::new(RefCell::new(false)),
            |_| {},
        )
        .finish(app);

    let rows = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(18.0)
        .with_child(label("normal control chip (16 pt chevron)", app))
        .with_child(normal)
        .with_child(label("compact composer chip (12 pt chevron)", app))
        .with_child(compact)
        .finish();
    Padding::new(rows, EdgeInsets::uniform(28.0)).finish()
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from("docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut scene = canvas(&app);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut scene,
            520.0,
            230.0,
            3.0,
            None,
            &out.join(format!("chevron-geometry-normal-compact-{name}.png")),
        )?;
    }
    Ok(())
}
