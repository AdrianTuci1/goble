//! Preview evidence for the shared popover hover rules.
//!
//! Usage: cargo run -p goble-ui --example popover_hover_preview
//! Output: docs/design/previews/popover-hover-<scenario>-<dark|light>.png
//!
//! Scenarios:
//! * `no-default`: an open menu showing its current-value check but no hovered
//!   or highlighted row.
//! * `submenu-flush`: the Split flyout open against the parent casing with a
//!   zero-point shared edge (no gutter between the two panels).
//!
//! The menus are real `PopupMenu` elements drawn by the production rasterizer.

#[path = "composer_preview/raster.rs"]
mod raster;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, Container, EdgeInsets, Element, Empty, Fill, PopupMenu, PopupMenuItem,
    PopupMenuPosition, Stack, Text,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::theme::{ColorToken, Theme};

const SCALE: f32 = 2.0;

fn background(app: &AppContext, size: Vector2F) -> Box<dyn Element> {
    Container::new(Empty::new().with_size(size).finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .finish()
}

fn caption(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_theme_color(ColorToken::Muted, app)
        .with_font_size(12.5)
        .finish()
}

fn trigger(app: &AppContext) -> Box<dyn Element> {
    Container::new(
        Text::new("More")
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

fn split_children() -> Vec<PopupMenuItem> {
    vec![
        PopupMenuItem::new("Split right").with_shortcut("⌘ Space"),
        PopupMenuItem::new("Split down").with_shortcut("⌘ ⇧ D"),
        PopupMenuItem::new("Replace with new"),
    ]
}

fn more_items() -> Vec<PopupMenuItem> {
    vec![
        PopupMenuItem::new("Rename")
            .with_icon("pencil")
            .with_shortcut("⌘ R"),
        PopupMenuItem::new("Pin").with_icon("pin").selected(),
        PopupMenuItem::new("Archive")
            .with_icon("archive-arrow-down")
            .with_shortcut("⌘ ⇧ A"),
        PopupMenuItem::new("Split")
            .with_icon("square-split-horizontal")
            .with_children(split_children())
            .with_separator_before(),
        PopupMenuItem::new("Copy")
            .with_icon("files")
            .with_children(vec![
                PopupMenuItem::new("Conversation name"),
                PopupMenuItem::new("Conversation id"),
                PopupMenuItem::new("Project name"),
            ]),
        PopupMenuItem::new("Close pane").with_separator_before(),
    ]
}

fn scene(
    app: &AppContext,
    size: Vector2F,
    caption_text: &str,
    menu: Box<dyn Element>,
    at: Vector2F,
) -> Box<dyn Element> {
    Stack::new()
        .with_children(vec![background(app, size)])
        .with_overlay(menu, at)
        .with_overlay(caption(app, caption_text), vec2f(22.0, 22.0))
        .finish()
}

fn open_menu(app: &AppContext, submenu: bool) -> Box<dyn Element> {
    let mut menu = PopupMenu::new(trigger(app), more_items())
        .with_open(Rc::new(RefCell::new(true)))
        .with_position(PopupMenuPosition::Below)
        .with_max_height(600.0)
        .with_window_width(760.0);
    if submenu {
        menu = menu.with_submenu_state(
            Rc::new(RefCell::new(Some(3))),
            // No row inside the flyout is highlighted either: this preview is
            // about the shared edge, not keyboard navigation.
            Rc::new(RefCell::new(usize::MAX)),
            Rc::new(Cell::new(true)),
        );
    }
    menu.finish()
}

fn render(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    mut root: Box<dyn Element>,
    size: Vector2F,
    path: &Path,
) -> anyhow::Result<()> {
    app.set_window_size(size);
    raster::render_element_to_png(assets, app, &mut root, size.x, size.y, SCALE, None, path)
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let size = vec2f(760.0, 620.0);

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let no_default = scene(
            &app,
            size,
            "open menu  |  no hovered / highlighted row",
            open_menu(&app, false),
            vec2f(30.0, 46.0),
        );
        let path = out_dir.join(format!("popover-hover-no-default-{label}.png"));
        render(&assets, &app, no_default, size, &path)?;
        println!("wrote {}", path.display());

        let flush = scene(
            &app,
            size,
            "Split flyout  |  zero gap, shared casing edge",
            open_menu(&app, true),
            vec2f(30.0, 46.0),
        );
        let path = out_dir.join(format!("popover-hover-submenu-flush-{label}.png"));
        render(&assets, &app, flush, size, &path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
