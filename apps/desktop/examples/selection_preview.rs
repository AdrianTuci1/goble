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

/// The transcript the preview drags across: a user turn and two assistant
/// replies, so the selection band, the copied body and the highlight all have
/// to cross message boundaries rather than stay inside one paragraph.
fn selection_messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![goble_ui::ChatFragment::text(
                "USER START: drag from this sentence down across the assistant replies.",
            )],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The press anchors the selection on the character under the pointer. Moving \
             extends the band through this paragraph, across the message boundary, and \
             into the reply below without dropping the first glyphs.",
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "ASSISTANT END: release here and every row in between stays highlighted; the \
             same release copies that text through the app's real clipboard path.",
        ),
    ]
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

        // --- Drag selection across multiple messages: press, drag, release,
        // copy, keep the highlight. The caption reserves its row from the first
        // paint, so the transcript records the same geometry the committed
        // image uses; a caption added after the drag would shift the highlight
        // off the text it belongs to.
        let copied = Rc::new(RefCell::new(Vec::<String>::new()));
        let sink = copied.clone();
        let on_copy: Rc<RefCell<dyn FnMut(String) + 'static>> =
            Rc::new(RefCell::new(move |text: String| {
                sink.borrow_mut().push(text);
            }));
        let messages = selection_messages();
        let placeholder = "Copied on release: (drag across the USER and ASSISTANT rows)";
        let selection = Rc::new(RefCell::new(TranscriptSelection::default()));
        let build_scene = |caption: String| -> Box<dyn Element> {
            let chat = ChatView::new()
                .without_composer()
                .with_messages(messages.clone())
                .with_transcript_selection(selection.clone())
                .with_on_copy_terminal(Some(on_copy.clone()))
                .finish();
            with_caption(chat, caption, &app)
        };

        // Probe frame: find the first and last markers in the real layout and
        // drive the production drag.
        let mut probe = build_scene(placeholder.to_string());
        let commands = raster::render_commands(&mut probe, vec2f(WIDTH, HEIGHT), &app);
        let runs: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } => Some((*origin, text.clone())),
                _ => None,
            })
            .collect();
        let first = runs
            .iter()
            .find(|(_, text)| text.starts_with("USER START:"))
            .expect("the user row paints its first run");
        let last = runs
            .iter()
            .find(|(_, text)| text.starts_with("ASSISTANT END:"))
            .expect("the last assistant row paints its marker");
        let start = first.0 + vec2f(2.0, 6.0);
        // End past the last marker's ink but still on its row: a point past the
        // run belongs to that row, so the whole reply is selected.
        let end = last.0 + vec2f(520.0, 6.0);
        let drag = [
            DispatchedEvent::MouseDown {
                position: start,
                button: 0,
            },
            DispatchedEvent::MouseMove { position: end },
            DispatchedEvent::MouseUp {
                position: end,
                button: 0,
            },
        ];
        let mut ctx = goble_ui::EventContext;
        for event in &drag {
            probe.dispatch_event(event, &mut ctx, &app);
        }
        let captured = copied
            .borrow()
            .first()
            .cloned()
            .expect("the release copies the dragged text");
        assert!(
            captured.contains("USER START:")
                && captured.contains("ASSISTANT END:"),
            "the preview drag selects across both messages: {captured:?}"
        );

        // Committed frame: the same layout, with the caption naming the copy.
        // Replaying the drag records the selection against this frame's rows.
        let one_line = captured.split_whitespace().collect::<Vec<_>>().join(" ");
        let caption = if one_line.chars().count() > 110 {
            format!(
                "Copied on release: {}…",
                one_line.chars().take(110).collect::<String>()
            )
        } else {
            format!("Copied on release: {one_line}")
        };
        let mut scene = build_scene(caption);
        let _ = raster::render_commands(&mut scene, vec2f(WIDTH, HEIGHT), &app);
        for event in &drag {
            scene.dispatch_event(event, &mut ctx, &app);
        }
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
