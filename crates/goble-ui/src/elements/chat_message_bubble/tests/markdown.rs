use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::super::{ChatMessageBubble, QUOTE_RAIL_WIDTH};
use super::*;
use crate::color::ColorU;
use crate::elements::chat_content::ChatMessage;
use crate::elements::chat_content::{ChatFragment, ChatRole};
use crate::elements::chat_typography;
use crate::elements::SizeConstraint;
use crate::elements::{AppContext, LayoutContext, PaintContext};
use crate::event::DispatchedEvent;
use crate::geometry::vec2f;
use crate::platform::text_atlas::FontWeight;
use crate::render::{RenderCommand, Renderer};
use crate::theme::{ColorToken, FontFamily};

#[test]
fn italic_is_not_bold_and_bold_italic_is_both() {
    assert_eq!(
        run_style("_x_"),
        (FontWeight::Regular, true),
        "_x_ must render italic and not bold"
    );
    assert_eq!(
        run_style("***x***"),
        (FontWeight::Bold, true),
        "***x*** must render bold and italic"
    );
    assert_eq!(
        run_style("**x**"),
        (FontWeight::Bold, false),
        "**x** must stay bold-only"
    );
}

#[test]
fn a_coloured_run_is_painted_in_its_colour() {
    assert_eq!(
        run_color("{color:#ef4444}x{/color}"),
        ColorU::hex(0xef4444),
        "the marker's colour must reach the painted glyphs"
    );
}

/// Inline code is a chip: mono glyphs in the live accent's readable ink on an
/// accent tint pulled heavily toward the content background, so a path reads
/// as a chip instead of as a plain link. Default and custom accents both work.
#[test]
fn inline_code_is_a_raised_chip() {
    use crate::theme::{FontFamily, Theme};

    for base in [Theme::dark(), Theme::light()] {
        for accent in [None, Some(ColorU::hex(0x8b5cf6))] {
            let mut theme = base.clone();
            theme.custom_accent = accent;
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let message = ChatMessage::from_markdown(
                ChatRole::Assistant,
                "Directories: `crates/`, `app/`, `docs/`",
            );
            let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
            let commands = paint_bubble(&mut bubble, &app);

            let chip =
                crate::elements::code_chip_background(&app, app.theme.color(ColorToken::ContentBg));
            let ink = crate::elements::inline_text::code_chip_ink(
                &app,
                app.theme.color(ColorToken::ContentBg),
            );
            assert!(
                ink.contrast_ratio(&chip) >= crate::elements::accent::MIN_ACCENT_CONTRAST,
                "{}: the chip ink is readable on its fill",
                app.theme.name
            );
            for word in ["crates/", "app/", "docs/"] {
                let run = text_runs(&commands)
                    .into_iter()
                    .find(|(text, ..)| text == word)
                    .unwrap_or_else(|| panic!("{word:?} is drawn, got {commands:?}"));
                assert_eq!(
                    run.1, ink,
                    "{}: {word:?} takes the readable live-accent ink",
                    app.theme.name
                );
                assert_eq!(run.2, FontFamily::Mono, "{word:?} stays code-shaped");
                assert_eq!(run.3, 14.0, "{word:?} sits at the message's size");
            }
            assert_ne!(
                chip,
                app.theme.color(ColorToken::Hover),
                "the chip is an accent tint, not the grey hover band"
            );
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { color, corner_radius, .. }
                        if *color == chip && *corner_radius > 0.0
                )),
                "{}: inline code draws an accent-tinted chip, got {commands:?}",
                app.theme.name
            );
        }
    }
}

#[test]
fn reasoning_row_is_recessed_and_collapsed_until_expanded() {
    use crate::color::ColorU;

    let app = AppContext::default();
    let expanded = Rc::new(RefCell::new(HashMap::new()));
    let key = "c1:0";

    let collapsed = reasoning_commands(&expanded, key);
    let texts: Vec<(String, ColorU, FontWeight)> = collapsed
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text,
                color,
                font_weight,
                ..
            } => Some((text.clone(), *color, *font_weight)),
            _ => None,
        })
        .collect();

    let header = texts
        .iter()
        .find(|(text, _, _)| text.contains("Thought"))
        .unwrap_or_else(|| panic!("the reasoning header must be drawn, got {texts:?}"));
    assert_eq!(
        header.1,
        app.theme.color(ColorToken::Muted),
        "the reasoning row must be recessed (muted), got {header:?}"
    );
    assert_eq!(
        header.2,
        FontWeight::Regular,
        "DSH's reasoning disclosure row is regular weight, got {header:?}"
    );
    assert_eq!(
        header.0, "Thought",
        "the finished label is exactly grok-build's"
    );
    assert!(
        !texts
            .iter()
            .any(|(text, _, _)| text == "◆ " || text == "◈ "),
        "a thinking row draws no tool mark, got {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|(text, _, _)| text.contains("weighing the options")),
        "the body must be hidden while collapsed, got {texts:?}"
    );

    // The app-owned flag is what opens the row.
    expanded.borrow_mut().insert(key.to_string(), true);
    // DSH's reasoning row: 13 / 24 title, 13 / 20 body, system family.
    let header_run = collapsed
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                font_size,
                line_height,
                font_family,
                ..
            } if text.contains("Thought") => Some((*font_size, *line_height, *font_family)),
            _ => None,
        })
        .expect("the reasoning title is drawn");
    assert_eq!(header_run.0, 13.0, "the reasoning title is 13 px");
    assert!(
        (header_run.1 - 24.0 / 13.0).abs() < 1e-5,
        "the reasoning title sits on a 24 px line, got {}",
        header_run.1
    );
    assert_eq!(
        header_run.2,
        crate::theme::FontFamily::System,
        "the reasoning row is prose, not mono"
    );
    let open_commands = reasoning_commands(&expanded, key);
    let open: Vec<String> = open_commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        open.iter()
            .any(|text| text.contains("weighing the options")),
        "an expanded row draws its body, got {open:?}"
    );
    assert!(
        open_commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, .. } if rect.width() == QUOTE_RAIL_WIDTH
        )),
        "an expanded row draws the rail beside its body, got {open_commands:?}"
    );
}

/// A harness notice — a context compaction, say — is a session event, not a
/// reply: it draws quiet, one size below the message, and reads as the
/// conversation's own footnote.
#[test]
fn a_notice_draws_quiet_at_note_size() {
    let app = AppContext::default();
    let mut bubble = ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::notice("Context 82% full. Compacting…")],
    );
    let commands = paint_bubble(&mut bubble, &app);
    let run = text_runs(&commands)
        .into_iter()
        .find(|(text, ..)| text.starts_with("Context 82%"))
        .unwrap_or_else(|| panic!("the notice is drawn, got {commands:?}"));
    assert_eq!(
        run.1,
        app.theme.color(ColorToken::Muted),
        "the notice is quiet"
    );
    assert_eq!(run.3, 13.0, "DSH's notice row is the 13 px process tier");
}

#[test]
fn a_streaming_reasoning_row_is_open_until_it_finishes() {
    let expanded = Rc::new(RefCell::new(HashMap::new()));
    let key = "c1:0";

    let live: Vec<String> = reasoning_commands_in(&expanded, key, false)
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        live.iter().any(|text| text == "Thinking…"),
        "the live row says it is still thinking, got {live:?}"
    );
    assert!(
        live.iter()
            .any(|text| text.contains("weighing the options")),
        "the live thinking body is drawn while it streams, got {live:?}"
    );
    assert!(
        expanded.borrow().is_empty(),
        "streaming needs no manual fold state"
    );

    let finished: Vec<String> = reasoning_commands_in(&expanded, key, true)
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        finished.iter().any(|text| text == "Thought"),
        "a finished step is grok-build's one-line Thought row, got {finished:?}"
    );
    assert!(
        !finished
            .iter()
            .any(|text| text.contains("weighing the options")),
        "the finished body folds away, got {finished:?}"
    );
}

#[test]
fn reasoning_header_click_toggles_the_row() {
    let app = AppContext::default();
    let expanded = Rc::new(RefCell::new(HashMap::new()));
    let key = "c1:0";
    let mut bubble = ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::reasoning(key, "contemplating", "body", true)],
    )
    .with_reasoning_expanded(expanded.clone());
    bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    bubble.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

    let mut event_ctx = crate::elements::EventContext::default();
    let down = DispatchedEvent::MouseDown {
        position: vec2f(20.0, 20.0),
        button: 0,
    };
    let up = DispatchedEvent::MouseUp {
        position: vec2f(20.0, 20.0),
        button: 0,
    };
    assert!(bubble.dispatch_event(&down, &mut event_ctx, &app));
    assert!(bubble.dispatch_event(&up, &mut event_ctx, &app));
    assert_eq!(
        expanded.borrow().get(key),
        Some(&true),
        "clicking the header must expand the row"
    );
}

#[test]
fn fenced_code_block_paints_in_the_mono_family() {
    use crate::theme::FontFamily;

    let app = AppContext::default();
    let message = ChatMessage::from_markdown(ChatRole::Assistant, "```rust\nlet x = 1;\n```");
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let runs: Vec<(String, FontFamily)> = paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text, font_family, ..
            } => Some((text, font_family)),
            _ => None,
        })
        .collect();

    assert!(
        runs.iter()
            .any(|(text, family)| text == "rust" && *family == FontFamily::Mono),
        "the fence's language label must be drawn in mono, got {runs:?}"
    );
    assert!(
        runs.iter().all(|(_, family)| *family == FontFamily::Mono),
        "every fenced run must be mono, got {runs:?}"
    );
    // The body is highlighted now, so it arrives as several coloured runs;
    // the label is the one run that is not part of it.
    let body: String = runs
        .iter()
        .filter(|(text, _)| text != "rust")
        .map(|(text, _)| text.as_str())
        .collect();
    assert_eq!(
        body, "let x = 1;",
        "the fenced body must be drawn verbatim, got {runs:?}"
    );
}

/// A chat fenced block goes through the same highlighter as the review: the
/// function's own name takes the theme Function Definition colour, while the
/// surrounding keywords and punctuation keep theirs.
#[test]
fn fenced_code_block_colours_function_names() {
    let app = AppContext::default();
    for (language, source, name) in [
        (
            "rust",
            "pub fn build_panes(state: &State) -> Vec<Pane> {\n    draw(state);\n}",
            "build_panes",
        ),
        (
            "ts",
            "export function buildPanes(state: State): Pane[] {\n  return draw(state);\n}",
            "buildPanes",
        ),
        (
            "python",
            "def build_panes(state):\n    return draw(state)",
            "build_panes",
        ),
    ] {
        let message = ChatMessage::from_markdown(
            ChatRole::Assistant,
            &format!("```{language}\n{source}\n```"),
        );
        let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
        let commands = paint_bubble_at(&mut bubble, &app, 620.0);
        let function = text_runs(&commands)
            .into_iter()
            .find(|(text, ..)| text == name)
            .unwrap_or_else(|| {
                panic!("the {language} fenced block names the function, got {commands:?}")
            });
        assert_eq!(
            function.1,
            ColorU::new(0x7a, 0xa2, 0xf7, 0xff),
            "the {language} chat code block's function name takes the Function Definition colour"
        );
    }
}

/// Every fenced block is one framed card: a header row with the language on
/// the left and the mention/copy controls on the right, a 1 px seam under that
/// row, then the highlighter's body. The header is part of the card's own
/// frame, not a floating chip above it.
#[test]
fn fenced_code_block_has_a_header_with_language_and_controls() {
    let app = AppContext::default();
    let message = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "```rust\npub fn build_panes() {}\n```\n\n```bash\ncargo test -p goble-ui\n```\n\n```\nplain text\n```",
    );
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    let commands = paint_bubble_at(&mut bubble, &app, 640.0);

    // Three headers, each naming its own fence. A bare fence reads "text"; a
    // declared fence keeps its own label. The label is the muted mono caption.
    let muted = app.theme.color(ColorToken::Muted);
    for label in ["rust", "bash", "text"] {
        let run = text_runs(&commands)
            .into_iter()
            .find(|(text, ..)| text == label)
            .unwrap_or_else(|| panic!("the {label} header is drawn, got {commands:?}"));
        assert_eq!(run.1, muted, "the language label is the muted ink");
        assert_eq!(run.2, FontFamily::Mono, "the label uses the code stack");
        assert_eq!(run.3, 11.0, "the label is DSH's 11 px caption");
    }

    // The two controls ride on the same header, once per block. Both are the
    // standard atlas glyphs, so hover and tooltip are the shared button's.
    let icons: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        icons.iter().filter(|name| **name == "at-sign").count(),
        3,
        "each block draws its mention/insert control, got {icons:?}"
    );
    assert_eq!(
        icons.iter().filter(|name| **name == "copy").count(),
        3,
        "each block draws its copy control, got {icons:?}"
    );

    // The card's own frame: a 1 px stroke at the card radius, unlike the tool
    // rows' hairline seam.
    let card_radius = chat_typography::card_radius(&app);
    assert!(
        commands.iter().any(|c| matches!(
            c,
            RenderCommand::StrokeRect { color, width, corner_radius, .. }
                if *color == app.theme.color(ColorToken::Border)
                    && (*width - 1.0).abs() < 1e-5
                    && (*corner_radius - card_radius).abs() < 0.01
        )),
        "the fence is a 1 px framed card at radius {card_radius}, got {commands:?}"
    );
    assert!(
        commands.iter().any(|c| matches!(
            c,
            RenderCommand::FillRect { color, corner_radius, .. }
                if *color == app.theme.color(ColorToken::SurfaceRaised)
                    && (*corner_radius - card_radius).abs() < 0.01
        )),
        "the card carries its own raised surface, got {commands:?}"
    );
    // A 1 px rule under every header, spanning the card.
    let separators: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::Border)
                    && (rect.size.height - 1.0).abs() < 1e-5
                    && rect.size.width > 500.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert_eq!(separators.len(), 3, "one 1 px seam under every header");

    // The label sits above the body it names, and the body is still highlighted.
    let label_y = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "rust" => Some(origin.y),
            _ => None,
        })
        .expect("the rust label");
    let body_colours: std::collections::HashSet<ColorU> = commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText { text, color, .. }
                if text != "rust" && text != "bash" && text != "text" =>
            {
                Some(*color)
            }
            _ => None,
        })
        .collect();
    assert!(
        body_colours.len() > 1,
        "the fenced bodies stay highlighted, got {body_colours:?}"
    );
    let body_y = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text.contains("build_panes") => {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the rust body draws its function");
    assert!(label_y < body_y, "the language label heads the body");

    // DSH's fenced body is 11 / 19; the header caption is 11 px too.
    let sizes: std::collections::HashSet<u32> = commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText { font_size, .. } => Some(font_size.round() as u32),
            _ => None,
        })
        .collect();
    assert_eq!(
        sizes,
        [11].into_iter().collect(),
        "the fence draws at 11 px"
    );
}

/// The header's two controls are live: copy sends the exact body to the
/// clipboard sink, and `@` asks the app to put the same fence in the composer.
#[test]
fn fenced_code_block_controls_copy_and_mention() {
    let app = AppContext::default();
    let code = "pub fn build_panes() -> Vec<Pane> {\n    layout()\n}";
    let message = ChatMessage::from_markdown(ChatRole::Assistant, &format!("```rust\n{code}\n```"));
    let fired = Rc::new(RefCell::new(Vec::<ChatAction>::new()));
    let recorder = fired.clone();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments)
        .with_on_action(move |action| recorder.borrow_mut().push(action));
    let commands = paint_bubble_at(&mut bubble, &app, 640.0);

    let control = |name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin,
                    name: drawn,
                    size,
                    ..
                } if drawn == name => Some((*origin, *size)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the header draws {name}, got {commands:?}"))
    };

    let (copy, copy_size) = control("copy");
    click_at(
        &mut bubble,
        &app,
        copy + vec2f(copy_size / 2.0, copy_size / 2.0),
    );
    assert_eq!(
        fired.borrow().as_slice(),
        &[ChatAction::CopyText(code.to_string())],
        "copy hands the app the exact code body"
    );

    let (mention, mention_size) = control("at-sign");
    click_at(
        &mut bubble,
        &app,
        mention + vec2f(mention_size / 2.0, mention_size / 2.0),
    );
    assert_eq!(
        fired.borrow().as_slice(),
        &[
            ChatAction::CopyText(code.to_string()),
            ChatAction::InsertCodeBlock {
                language: Some("rust".to_string()),
                code: code.to_string(),
            },
        ],
        "the @ control asks for the same fence to be inserted"
    );
}

/// The agent's coloured output is chat text: the escapes colour the glyphs and
/// the block draws no raised panel behind them.
#[test]
fn an_ansi_fence_paints_coloured_prose_without_a_panel() {
    use crate::theme::FontFamily;

    let app = AppContext::default();
    let message = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "```ansi\n\u{1b}[31mred\u{1b}[0m and \u{1b}[1;32mbold green\u{1b}[0m\n```",
    );
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx.renderer.take().unwrap().commands().to_vec();

    let runs = text_runs(&commands);
    let run = |needle: &str| {
        runs.iter()
            .find(|(text, ..)| text == needle)
            .unwrap_or_else(|| panic!("{needle:?} is drawn, got {runs:?}"))
    };
    let red = run("red");
    assert_eq!(
        red.1,
        ColorU::new(205, 0, 0, 255),
        "the named foreground colours the run"
    );
    assert_eq!(
        red.2,
        FontFamily::System,
        "coloured output is prose, not code"
    );
    let green = run("bold green");
    assert_eq!(green.1, ColorU::new(0, 205, 0, 255));
    assert_eq!(green.3, 14.0, "coloured output sits at the message's size");

    let panel = app.theme.color(ColorToken::SurfaceRaised);
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. } if *color == panel
        )),
        "coloured output draws no code panel, got {commands:?}"
    );
}

/// The model may spell the escape as text. The transcript reads it the same way
/// rather than showing a backslash sequence.
#[test]
fn a_textual_escape_in_an_ansi_fence_still_colours_the_run() {
    let app = AppContext::default();
    let message =
        ChatMessage::from_markdown(ChatRole::Assistant, "```\n\\033[35mviolet\\033[0m\n```");
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx.renderer.take().unwrap().commands().to_vec();

    let violet = text_runs(&commands)
        .into_iter()
        .find(|(text, ..)| text == "violet")
        .unwrap_or_else(|| panic!("the coloured run is drawn, got {commands:?}"));
    assert_eq!(violet.1, ColorU::new(205, 0, 205, 255));
}

/// The block a model actually wrote when asked for colour: a plain fence of
/// textual SGR escapes. It is painted as colour now, not shown as backslashes.
#[test]
fn the_colour_a_model_wrote_in_a_plain_fence_is_painted() {
    let app = AppContext::default();
    let message = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "```\n\\033[31mROȘU\\033[0m  \\033[32mVERDE\\033[0m  \\033[34mALBASTRU\\033[0m\n\
         \\033[33mGALBEN\\033[0m  \\033[35mMAGENTA\\033[0m  \\033[36mCYAN\\033[0m\n```",
    );
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx.renderer.take().unwrap().commands().to_vec();

    let runs = text_runs(&commands);
    let colors: Vec<ColorU> = ["ROȘU", "VERDE", "ALBASTRU", "GALBEN", "MAGENTA", "CYAN"]
        .iter()
        .map(|word| {
            runs.iter()
                .find(|(text, ..)| text == word)
                .map(|(_, color, ..)| *color)
                .unwrap_or_else(|| panic!("{word:?} is drawn, got {runs:?}"))
        })
        .collect();
    assert_eq!(
        colors,
        vec![
            ColorU::new(205, 0, 0, 255),
            ColorU::new(0, 205, 0, 255),
            ColorU::new(0, 0, 238, 255),
            ColorU::new(205, 205, 0, 255),
            ColorU::new(205, 0, 205, 255),
            ColorU::new(0, 205, 205, 255),
        ],
        "each named foreground reaches its word"
    );
    assert!(
        !runs.iter().any(|(text, ..)| text.contains("\\033")),
        "the escapes are never drawn as text, got {runs:?}"
    );
}

/// H5: a blockquote is an indent plus a rail, not a rounded box.
#[test]
fn block_quote_is_an_indent_and_a_rail() {
    let app = AppContext::default();
    let message = ChatMessage::from_markdown(ChatRole::Assistant, "> quoted line");
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx.renderer.take().unwrap().commands().to_vec();

    let box_bg = app.theme.color(ColorToken::SurfaceRaised);
    assert!(
        !commands.iter().any(|c| matches!(
            c,
            RenderCommand::FillRect { color, .. } if *color == box_bg
        )),
        "a quote must not paint a raised box, got {commands:?}"
    );
    let rail = commands
        .iter()
        .find_map(|c| match c {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if rect.width() == QUOTE_RAIL_WIDTH => Some((*color, *corner_radius)),
            _ => None,
        })
        .expect("the quote must paint a rail");
    assert_eq!(rail.1, 0.0, "the rail is square");
    assert_eq!(
        rail.0,
        app.theme.color(ColorToken::Muted),
        "the rail is muted"
    );

    let texts = text_runs(&commands);
    assert!(
        texts.iter().any(|(text, ..)| text.contains("quoted line")),
        "the quoted text must be drawn, got {texts:?}"
    );
}

/// A markdown list draws grok-build's muted bullet before every item, and an
/// ordered list keeps its source numbers. The marker is its own run so the
/// item body keeps the paragraph colour and a wrapped item hangs under its
/// first line.
#[test]
fn lists_draw_muted_bullets_and_ordered_numbers() {
    let app = AppContext::default();
    let message =
        ChatMessage::from_markdown(ChatRole::Assistant, "- one\n- two\n\n1. first\n2. second");
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx.renderer.take().unwrap().commands().to_vec();
    let texts = text_runs(&commands);

    let markers: Vec<(&str, ColorU)> = texts
        .iter()
        .filter_map(|(text, color, ..)| match text.as_str() {
            "• " | "1. " | "2. " => Some((text.as_str(), *color)),
            _ => None,
        })
        .collect();
    assert_eq!(
        markers,
        vec![
            ("• ", app.theme.color(ColorToken::Text)),
            ("• ", app.theme.color(ColorToken::Text)),
            ("1. ", app.theme.color(ColorToken::Muted)),
            ("2. ", app.theme.color(ColorToken::Muted)),
        ],
        "bullets and numbers are muted markers, got {texts:?}"
    );
    for item in ["one", "two", "first", "second"] {
        assert!(
            texts.iter().any(|(text, ..)| text == item),
            "the item body {item:?} is drawn, got {texts:?}"
        );
    }
}

/// The text runs one reasoning row draws for `text`, in the phase the test
/// needs; the header and the body are separate runs.
fn reasoning_runs_in(
    expanded: &Rc<RefCell<HashMap<String, bool>>>,
    key: &str,
    text: &str,
    done: bool,
) -> Vec<String> {
    let app = AppContext::default();
    let message = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::reasoning(key, "contemplating", text, done)],
    );
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments)
        .with_reasoning_expanded(expanded.clone());
    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 4000.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// A thought that is still streaming draws its newest lines only, so the block
/// keeps one height while the model writes — grok-build draws a running
/// thinking block truncated to its last lines the same way. A row the user
/// opened draws in full, and a finished one folds away.
#[test]
fn a_streaming_reasoning_row_draws_only_its_newest_lines() {
    let expanded = Rc::new(RefCell::new(HashMap::new()));
    let key = "c1:0";
    let lines: Vec<String> = (0..40)
        .map(|index| format!("step {index} of the argument"))
        .collect();
    let body = lines.join("\n");

    let runs = reasoning_runs_in(&expanded, key, &body, false);
    let drawn = runs
        .iter()
        .find(|run| run.contains("step"))
        .unwrap_or_else(|| panic!("the live body is drawn, got {runs:?}"));
    assert!(
        drawn.starts_with('…'),
        "the tail names what it left out: {drawn:?}"
    );
    assert!(
        drawn.contains("step 39 of the argument"),
        "the newest line is drawn: {drawn:?}"
    );
    assert!(
        !drawn.contains("step 0 of the argument"),
        "the oldest line is left out: {drawn:?}"
    );
    assert!(
        drawn.lines().count() <= 8,
        "a streaming thought keeps a few rows, got {}: {drawn:?}",
        drawn.lines().count()
    );

    // A thought written as long paragraphs is cut by its newest characters.
    let paragraphs = format!(
        "{}\n{}\n{}",
        "a".repeat(800),
        "b".repeat(800),
        "c".repeat(800)
    );
    let runs = reasoning_runs_in(&expanded, key, &paragraphs, false);
    let drawn = runs
        .iter()
        .find(|run| run.contains('c'))
        .unwrap_or_else(|| panic!("the newest paragraph is drawn, got {runs:?}"));
    assert!(
        drawn.chars().count() <= 620,
        "a long paragraph is cut to a bounded window, got {}",
        drawn.chars().count()
    );

    // A row the user opened draws the whole thought.
    expanded.borrow_mut().insert(key.to_string(), true);
    let runs = reasoning_runs_in(&expanded, key, &body, false);
    let drawn = runs
        .iter()
        .find(|run| run.contains("step"))
        .unwrap_or_else(|| panic!("the opened body is drawn, got {runs:?}"));
    assert!(
        drawn.contains("step 0 of the argument"),
        "an opened row draws in full: {drawn:?}"
    );

    // A finished row folds back to its one-line header.
    expanded.borrow_mut().clear();
    let runs = reasoning_runs_in(&expanded, key, &body, true);
    assert!(
        !runs.iter().any(|run| run.contains("step")),
        "a finished row folds away, got {runs:?}"
    );
}
