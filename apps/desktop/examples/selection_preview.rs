//! Headless previews of transcript text selection and bold run spacing.
//!
//! The selection scene drives the production `ChatView` gesture: a press and
//! drag over a recorded paragraph, a release that copies through the real
//! callback, then a repaint with the live highlight still on the text. The
//! caption under the transcript names the text the callback captured.
//!
//! The bold scene draws a sentence with mid-sentence bold and bold before
//! punctuation, so the plain/bold boundaries can be inspected at 2x.
//!
//! Usage: cargo run -p goble-app --example selection_preview
//! Output: docs/design/previews/chat-selection-{dark,light}.png and
//!         docs/design/previews/chat-bold-spacing-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, CrossAxisAlignment, EdgeInsets, Element, Expanded, Flex, MainAxisSize, Padding,
    Text, TranscriptSelection,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{ChatMessage, ChatRole, ChatView, ColorU};

const WIDTH: f32 = 820.0;
const HEIGHT: f32 = 520.0;

fn selection_message() -> ChatMessage {
    ChatMessage::from_markdown(
        ChatRole::Assistant,
        "Drag across this paragraph with the pointer and release. The highlight stays \
         after the button comes up, and the release puts the selected words on the \
         clipboard through the app's real copy path.",
    )
}

fn bold_message() -> ChatMessage {
    ChatMessage::from_markdown(
        ChatRole::Assistant,
        "A **bold** word mid-sentence. Then **bold**, tight against its comma, and \
         **bold.** The plain run keeps its normal word spacing on both sides of every \
         strong boundary, and the bold run's advance ends exactly where its glyphs do.",
    )
}

/// Put the transcript above a caption naming what the release copied. The
/// caption is preview chrome, not app UI; it makes the clipboard result visible
/// in the committed image.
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
        .with_child(
            Padding::new(caption, EdgeInsets::new(0.0, 8.0, 0.0, 12.0)).finish(),
        )
        .finish()
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, base, accent) in [
        ("dark", Theme::dark(), ColorU::hex(0x6c8cff)),
        ("light", Theme::light(), ColorU::hex(0x3a62d8)),
    ] {
        let theme = base.with_overrides(None, None, Some(accent), None, None);
        let app = AppContext {
            theme,
            ..AppContext::default()
        };

        // --- Drag selection: press, drag, release, copy, keep the highlight.
        let copied = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = copied.clone();
        let on_copy: Rc<RefCell<dyn FnMut(String) + 'static>> =
            Rc::new(RefCell::new(move |text: String| {
                sink.borrow_mut().push(text);
            }));
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let mut chat = ChatView::new()
            .without_composer()
            .with_messages(vec![selection_message()])
            .with_transcript_selection(selection.clone())
            .with_on_copy_terminal(Some(on_copy))
            .finish();

        // First paint records the visual rows the pointer will read.
        let commands = raster::render_commands(&mut chat, vec2f(WIDTH, HEIGHT), &app);
        let runs: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } => Some((*origin, text.clone())),
                _ => None,
            })
            .collect();
        let first = runs
            .iter()
            .find(|(_, text)| text.starts_with("Drag"))
            .expect("the selection paragraph paints its first run");
        let last = runs
            .iter()
            .filter(|(origin, _)| origin.y >= first.0.y - 1.0)
            .max_by(|a, b| a.0.y.total_cmp(&b.0.y))
            .expect("the paragraph paints its last line");
        let start = first.0 + vec2f(2.0, 6.0);
        // End past the last line's ink: a point past the run still belongs to
        // that row, so the whole paragraph is selected without needing its
        // measured width.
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
            chat.dispatch_event(&event, &mut ctx, &app);
        }
        let captured = copied
            .borrow()
            .first()
            .cloned()
            .expect("the release copies the dragged text");
        assert!(
            !captured.trim().is_empty(),
            "the preview drag must leave a non-empty selection"
        );

        let caption = if captured.chars().count() > 96 {
            format!("Copied on release: {}…", captured.chars().take(96).collect::<String>())
        } else {
            format!("Copied on release: {captured}")
        };
        let mut scene = with_caption(chat, caption, &app);
        let commands = raster::render_commands(&mut scene, vec2f(WIDTH, HEIGHT), &app);
        let path = out_dir.join(format!("chat-selection-{label}.png"));
        raster::rasterize_to_png(&assets, &app, &commands, vec2f(WIDTH, HEIGHT), 2.0, None, &path)?;
        println!("wrote {} (copied {:?})", path.display(), captured);

        // --- Bold spacing: mid-sentence and before punctuation.
        let msg = bold_message();
        let mut bold = ChatView::new()
            .without_composer()
            .with_messages(vec![msg])
            .finish();
        let path = out_dir.join(format!("chat-bold-spacing-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut bold, WIDTH, 240.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
