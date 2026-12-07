//! GN (TODO 1482-1485): the live Appearance accent's three chat/sidebar
//! treatments, rendered from the shipped widgets for the default accent
//! (`#2f71e3`) and a custom purple (`#8b5cf6`), dark and light.
//!
//! Three families of preview are written:
//!
//! * `accent-highlight-{default,custom}-{dark,light}.png` — a real drag
//!   selection over a paragraph that carries an inline chip, so the highlight
//!   band and the chip are visible in one accent family;
//! * `accent-chip-{default,custom}-{dark,light}.png` — the inline chip close-up
//!   with its low-chroma fill and readable ink;
//! * `accent-folder-{default,custom}-{dark,light}.png` — an active project row
//!   (the real `SidebarGroupRow`) over the sidebar surface, with an inactive
//!   row beneath for contrast.
//!
//! Every caption names the resolved accent, fill, band and ink hexes so the
//! image is evidence, not only a picture.
//!
//! Usage: cargo run -p goble-app --example accent_family_preview

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::conversation_list_item::SidebarGroupRow;
use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, EdgeInsets, Element, Expanded, Fill, Flex,
    MainAxisSize, Padding, Text, TranscriptSelection,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{ChatMessage, ChatRole, ChatView, ColorU};

const OUT_DIR: &str = "docs/design/previews";
const CUSTOM_ACCENT: u32 = 0x8b5cf6;

fn with_caption(chat: Box<dyn Element>, caption: String, app: &AppContext) -> Box<dyn Element> {
    let caption = Text::new(caption)
        .with_theme_color(ColorToken::Muted, app)
        .with_font_size(12.0)
        .with_line_height(1.4)
        .finish();
    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(chat).finish())
        .with_child(Padding::new(caption, EdgeInsets::new(0.0, 8.0, 0.0, 12.0)).finish())
        .finish()
}

fn highlight_message() -> ChatMessage {
    ChatMessage::from_markdown(
        ChatRole::Assistant,
        "Selected prose keeps its chip: `cargo test -p goble-ui` still sits in one \
         accent family. The band is the accent pulled toward the background, and the \
         chip's fill is that same accent pulled toward the message surface.",
    )
}

fn chip_messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::from_markdown(
            ChatRole::User,
            "Run `cargo test -p goble-ui` and open `src/main.rs:42`, please.",
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "Inline chips: `cargo test -p goble-ui`, `src/main.rs:42` and `ARTIFACT.md` \
             share the live accent's hue, while [the guide](https://example.com) stays a \
             link and punctuation (`,`, `;`, `!`) keeps its place.",
        ),
    ]
}

fn folder_scene(app: &AppContext, caption: String) -> Box<dyn Element> {
    let active: Box<dyn Element> = SidebarGroupRow::new("Acme Storefront", true)
        .with_active(true)
        .finish();
    let inactive: Box<dyn Element> = SidebarGroupRow::new("billing-service", true).finish();
    let caption = Text::new(caption)
        .with_theme_color(ColorToken::Muted, app)
        .with_font_size(12.0)
        .with_line_height(1.4)
        .finish();
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(active)
            .with_child(inactive)
            .with_child(Padding::new(caption, EdgeInsets::new(12.0, 8.0, 12.0, 4.0)).finish())
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
    .with_padding(EdgeInsets::new(10.0, 10.0, 10.0, 10.0))
    .finish()
}

/// Drag the transcript's first paragraph and return the chat element with the
/// selection still painted, like `selection_preview`.
fn select_paragraph(
    mut chat: Box<dyn Element>,
    width: f32,
    height: f32,
    app: &AppContext,
) -> Box<dyn Element> {
    let commands = raster::render_commands(&mut chat, vec2f(width, height), app);
    let runs: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } => Some((*origin, text.clone())),
            _ => None,
        })
        .collect();
    let first = runs
        .iter()
        .find(|(_, text)| text.starts_with("Selected"))
        .expect("the paragraph paints its first run");
    let last = runs
        .iter()
        .filter(|(origin, _)| origin.y >= first.0.y - 1.0)
        .max_by(|a, b| a.0.y.total_cmp(&b.0.y))
        .expect("the paragraph paints its last line");
    let start = first.0 + vec2f(2.0, 6.0);
    let end = last.0 + vec2f(700.0, 6.0);
    let mut ctx = goble_ui::EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        DispatchedEvent::MouseMove { position: end },
        DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
    ] {
        chat.dispatch_event(&event, &mut ctx, app);
    }
    chat
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(OUT_DIR);
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (theme_name, base) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for (variant, accent) in [
            ("default", None),
            ("custom", Some(ColorU::hex(CUSTOM_ACCENT))),
        ] {
            let mut theme = base.clone();
            theme.custom_accent = accent;
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let live = app.theme.live_accent().to_hex_string();
            let band = goble_ui::elements::accent::highlight_band(&app).to_hex_string();
            let fill = goble_ui::elements::code_chip_background(
                &app,
                app.theme.color(ColorToken::ContentBg),
            )
            .to_hex_string();
            let ink = goble_ui::elements::inline_text::code_chip_ink(
                &app,
                app.theme.color(ColorToken::ContentBg),
            )
            .to_hex_string();
            let folder_glyph = app.theme.color(ColorToken::Focus).to_hex_string();
            let folder_label = app.theme.color(ColorToken::Text).to_hex_string();

            // --- Chat highlight over a paragraph carrying an inline chip.
            let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
            let chat = ChatView::new()
                .without_composer()
                .with_messages(vec![highlight_message()])
                .with_transcript_selection(selection.clone())
                .finish();
            let chat = select_paragraph(chat, 820.0, 300.0, &app);
            assert!(
                selection.borrow().has_selection(),
                "the highlight preview drag must leave a live selection"
            );
            let caption = format!(
                "Chat highlight · accent {live} · band {band} · selected text stays readable"
            );
            let mut scene = with_caption(chat, caption, &app);
            let commands = raster::render_commands(&mut scene, vec2f(820.0, 300.0), &app);
            let path = out_dir.join(format!("accent-highlight-{variant}-{theme_name}.png"));
            raster::rasterize_to_png(
                &assets,
                &app,
                &commands,
                vec2f(820.0, 300.0),
                2.0,
                None,
                &path,
            )?;

            // --- Inline chip close-up.
            let chat = ChatView::new()
                .without_composer()
                .with_messages(chip_messages())
                .finish();
            let caption = format!("Chip · accent {live} · fill {fill} · ink {ink}");
            let mut scene = with_caption(chat, caption, &app);
            let path = out_dir.join(format!("accent-chip-{variant}-{theme_name}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut scene, 820.0, 260.0, 2.0, None, &path,
            )?;

            // --- Sidebar project folder (active and inactive for contrast).
            // The glyph keeps the previous Focus blue; the project NAME is the
            // normal Text label, independent of the live Appearance accent.
            let caption = format!(
                "Sidebar project · accent {live} · folder glyph {folder_glyph} · label {folder_label}"
            );
            let mut scene = folder_scene(&app, caption);
            let path = out_dir.join(format!("accent-folder-{variant}-{theme_name}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut scene, 360.0, 130.0, 3.0, None, &path,
            )?;
            println!(
                "accent family · {variant} · {theme_name}: accent {live}, band {band}, chip {fill}/{ink}, folder glyph {folder_glyph}, label {folder_label}"
            );
        }
    }
    Ok(())
}
