//! Headless previews of the composer's `/` and `@` suggestion popovers.
//!
//! Each scene is the real `ChatView` with the real composer overlay: the menu
//! is queued on the frame's last-painted layer, exactly as the app paints it.
//! The example also measures both cards and prints their edges, so the preview
//! set carries the width evidence beside the images.
//!
//! Usage: cargo run -p goble-ui --example slash_popover_preview
//! Output: /tmp/goble-work/out/{slash,mention}-menu-*-{dark,light}.png

#[path = "composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{
    popover, AppContext, Element, HoverChipLayer, SlashMenuItem, Stack, COMPOSER_CARD_RADIUS,
};
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView};

fn slash_items(many: bool) -> Vec<SlashMenuItem> {
    let mut items = vec![
        SlashMenuItem::new("review", "Review the working tree").with_icon("file"),
        SlashMenuItem::new("terminal", "Open a terminal").with_icon("terminal"),
        SlashMenuItem::new("clear", "Clear the transcript").with_icon("trash-02"),
    ];
    if many {
        for index in 0..12 {
            items.push(
                SlashMenuItem::new(
                    format!("command-{index}"),
                    format!("Run the long preview command number {index}"),
                )
                .with_icon(if index % 2 == 0 { "terminal" } else { "file" }),
            );
        }
    }
    items
}

fn mention_items(many: bool) -> Vec<SlashMenuItem> {
    let mut items = vec![
        SlashMenuItem::new("src/ui/chat/composer.rs", "composer")
            .with_prefix('@')
            .with_icon("file"),
        SlashMenuItem::new("crates/goble-ui/src/elements/slash_menu.rs", "slash_menu")
            .with_prefix('@')
            .with_icon("file"),
        SlashMenuItem::new("docs/design/previews", "previews")
            .with_prefix('@')
            .with_icon("folder"),
    ];
    if many {
        for index in 0..12 {
            items.push(
                SlashMenuItem::new(
                    format!("crates/goble-ui/src/views/chat_view/deeply/nested/module-{index}.rs"),
                    format!("module-{index}"),
                )
                .with_prefix('@')
                .with_icon("file"),
            );
        }
    }
    items
}

fn scene(draft: &str, items: Vec<SlashMenuItem>, open: bool) -> Box<dyn Element> {
    let view = ChatView::new()
        .with_messages(vec![ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Pick a command or a path.")],
        )])
        .with_composer_value(draft)
        .with_composer_focused(true)
        .with_composer_slash_menu(
            items,
            Rc::new(RefCell::new(0)),
            Rc::new(RefCell::new(!open)),
        )
        .with_on_review_changes(|| {})
        .finish();
    Stack::new()
        .with_children(vec![view, HoverChipLayer::new().finish()])
        .finish()
}

fn card(
    commands: &[RenderCommand],
    app: &AppContext,
    color: ColorToken,
    radius: f32,
) -> Option<(f32, f32, f32)> {
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            color: command_color,
            corner_radius,
        } if *command_color == app.theme.color(color) && (*corner_radius - radius).abs() < 0.01 => {
            Some((rect.min_x(), rect.max_x(), rect.min_y()))
        }
        _ => None,
    })
}

/// Lay the scene out, paint it and report the composer and menu card edges.
fn report_widths(
    name: &str,
    label: &str,
    draft: &str,
    items: Vec<SlashMenuItem>,
    width: f32,
    height: f32,
    app: &AppContext,
) {
    // Measure the real composer rect with the list closed, open and closed
    // again: the overlay must not move it in either direction.
    let composer_card = |open: bool| {
        let mut probe = scene(draft, items.clone(), open);
        let commands = raster::render_commands(&mut probe, vec2f(width, height), app);
        let composer = card(&commands, app, ColorToken::Surface, COMPOSER_CARD_RADIUS)
            .unwrap_or_else(|| panic!("{name}-{label}: the composer card is drawn"));
        (composer, commands)
    };
    let (closed, _) = composer_card(false);
    let (open, commands) = composer_card(true);
    let (closed_again, _) = composer_card(false);
    let menu = card(&commands, app, ColorToken::SurfaceRaised, popover::RADIUS)
        .unwrap_or_else(|| panic!("{name}-{label}: the suggestion card is drawn"));
    let stable = closed == open && open == closed_again;
    println!(
        "{name}-{label}: pane {width}x{height} | composer closed/open/closed \
         y {:.1}/{:.1}/{:.1} x {:.1}..{:.1} (w {:.1}) | menu {:.1}..{:.1} (w {:.1}) | \
         position stable: {stable} | edges equal: {}",
        closed.2,
        open.2,
        closed_again.2,
        open.0,
        open.1,
        open.1 - open.0,
        menu.0,
        menu.1,
        menu.1 - menu.0,
        (open.0 - menu.0).abs() < 0.01 && (open.1 - menu.1).abs() < 0.01
    );
    assert!(
        stable,
        "{name}-{label}: opening/closing the list moved the composer \
         {closed:?} -> {open:?} -> {closed_again:?}"
    );
}

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from("/tmp/goble-work/out");
    std::fs::create_dir_all(&dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let cases: [(&str, &str, &str, bool, f32, f32); 8] = [
            ("slash-menu-few", "/", "slash", false, 920.0, 760.0),
            ("slash-menu-many", "/", "slash", true, 920.0, 760.0),
            ("mention-menu-few", "@", "mention", false, 920.0, 760.0),
            ("mention-menu-many", "@", "mention", true, 920.0, 760.0),
            ("slash-menu-narrow", "/", "slash", false, 400.0, 520.0),
            ("slash-menu-many-narrow", "/", "slash", true, 400.0, 650.0),
            ("mention-menu-narrow", "@", "mention", false, 400.0, 520.0),
            (
                "mention-menu-many-narrow",
                "@",
                "mention",
                true,
                400.0,
                650.0,
            ),
        ];
        for (name, draft, kind, many, width, height) in cases {
            let items = if kind == "slash" {
                slash_items(many)
            } else {
                mention_items(many)
            };
            report_widths(name, label, draft, items.clone(), width, height, &app);
            let mut element = scene(draft, items, true);
            let path = dir.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut element,
                width,
                height,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
