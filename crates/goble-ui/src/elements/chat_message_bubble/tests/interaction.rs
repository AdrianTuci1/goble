use std::cell::RefCell;
use std::rc::Rc;

use super::super::ChatMessageBubble;
use super::*;
use crate::elements::chat_content::ChatMessage;
use crate::elements::chat_content::{ChatAction, ChatFragment, ChatRole};
use crate::elements::SizeConstraint;
use crate::elements::{AppContext, LayoutContext, PaintContext};
use crate::event::DispatchedEvent;
use crate::geometry::vec2f;
use crate::render::{RenderCommand, Renderer};
use crate::theme::ColorToken;

#[test]
fn action_click_fires_callback() {
    let app = AppContext::default();
    let action = ChatAction::Custom("test".to_string());
    let triggered = Rc::new(RefCell::new(None));
    let triggered_clone = triggered.clone();
    let mut bubble = ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::action("Run", action.clone())],
    )
    .with_on_action(move |a| *triggered_clone.borrow_mut() = Some(a));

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
    assert_eq!(triggered.borrow().as_ref(), Some(&action));
}

/// R3: a Markdown link inside a paragraph is one live action target that
/// carries its URL — clicking the link text fires exactly one `OpenUrl` for
/// it, and clicking the prose around it fires nothing.
#[test]
fn link_fragment_becomes_interactive_action() {
    let app = AppContext::default();
    let message = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "see [Goble](https://goble.dev) for details",
    );
    let fired = Rc::new(RefCell::new(Vec::<ChatAction>::new()));
    let recorder = fired.clone();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments)
        .with_on_action(move |action| recorder.borrow_mut().push(action));

    bubble.layout(
        SizeConstraint::loose(vec2f(600.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx
        .renderer
        .take()
        .map(|r| r.commands().to_vec())
        .unwrap_or_default();

    // Click inside the drawn link run, not on the prose before or after it.
    let link = run_origin(&commands, "Goble");
    click_at(&mut bubble, &app, link + vec2f(2.0, 4.0));
    assert_eq!(
        *fired.borrow(),
        vec![ChatAction::OpenUrl("https://goble.dev".to_string())],
        "a link inside a paragraph must be one live action target carrying its URL"
    );

    // The prose run keeps the space that separates it from the link.
    let prose = run_origin(&commands, "see ");
    click_at(&mut bubble, &app, prose + vec2f(2.0, 4.0));
    assert_eq!(
        fired.borrow().len(),
        1,
        "only the link, not the paragraph around it, is a target"
    );
}

/// Paint a bubble with the pointer at `cursor` and return (own commands,
/// last-painted hover-chip layer commands).
fn paint_bubble_with_cursor(
    bubble: &mut ChatMessageBubble,
    app: &AppContext,
    width: f32,
    cursor: Option<Vector2F>,
) -> (Vec<RenderCommand>, Vec<RenderCommand>) {
    bubble.layout(
        SizeConstraint::loose(vec2f(width, 400.0)),
        &mut LayoutContext::default(),
        app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    if let Some(cursor) = cursor {
        paint_ctx.cursor_inside = true;
        paint_ctx.cursor_position = cursor;
    }
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, app);
    let mut renderer = paint_ctx.renderer.take().expect("renderer");
    let own = renderer.commands().to_vec();
    renderer.clear();
    paint_ctx.renderer = Some(renderer);
    let mut layer_ctx = PaintContext::default();
    layer_ctx.cursor_inside = cursor.is_some();
    layer_ctx.cursor_position = cursor.unwrap_or_default();
    crate::elements::HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, app);
    let layer = layer_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    (own, layer)
}

/// A file written as inline code is a mention tag: real file-type icon +
/// basename only, plain at rest (no chip background), chip on hover/focus with
/// no visible path tooltip, and a click opens the file at the mentioned line.
#[test]
fn a_file_mention_renders_as_icon_basename_tag_and_opens_file_at_line() {
    use crate::elements::FILE_ATTACHMENT_TAG_RADIUS;
    use crate::theme::{ColorToken, Theme};

    for base in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: base,
            ..AppContext::default()
        };
        let message = ChatMessage::from_markdown(
            ChatRole::Assistant,
            "See `crates/goble-ui/src/lib.rs:42` for the seam",
        );
        let fired = Rc::new(RefCell::new(Vec::<ChatAction>::new()));
        let recorder = fired.clone();
        let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments)
            .with_on_action(move |action| recorder.borrow_mut().push(action));

        let (rest, _) = paint_bubble_with_cursor(&mut bubble, &app, 600.0, None);
        let rest_size = bubble.size().expect("bubble measured");
        let texts: Vec<String> = rest
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| text == "lib.rs"),
            "{}: the mention shows only its basename: {texts:?}",
            app.theme.name
        );
        assert!(
            texts
                .iter()
                .all(|text| !text.contains('/') && !text.contains("crates") && !text.contains(":42")),
            "{}: no path or line suffix leaks into prose: {texts:?}",
            app.theme.name
        );
        let icon_rect = rest
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawImage {
                    source,
                    rect,
                    ..
                } if source == "file-type:file-rust" => Some(*rect),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{}: real rust icon paints", app.theme.name));
        assert!(
            !rest.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { corner_radius, .. }
                    if *corner_radius > 0.0
                        && (*corner_radius - FILE_ATTACHMENT_TAG_RADIUS).abs() < 0.01
            )),
            "{}: the mention is plain at rest with no chip background",
            app.theme.name
        );

        // The mention flows as inline prose: its icon and basename share the
        // line's baseline/optical centre, and the spaces before and after it are
        // the same normal word spaces as the surrounding sentence.
        let text_run = |commands: &[RenderCommand], exact: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    font_size,
                    line_height,
                    font_weight,
                    font_family,
                    font_italic,
                    ..
                } if text == exact => Some((
                    *origin,
                    *font_size,
                    *line_height,
                    *font_weight,
                    *font_family,
                    *font_italic,
                )),
                _ => None,
            })
        };
        let (see_origin, prose_size, prose_lh, prose_weight, prose_family, prose_italic) =
            text_run(&rest, "See ")
                .unwrap_or_else(|| panic!("{}: leading prose draws", app.theme.name));
        let (label_origin, label_size, label_lh, label_weight, label_family, label_italic) =
            text_run(&rest, "lib.rs")
                .unwrap_or_else(|| panic!("{}: mention basename draws", app.theme.name));
        let (after_origin, ..) = text_run(&rest, " for the seam")
            .unwrap_or_else(|| panic!("{}: trailing prose draws", app.theme.name));
        assert!(
            (label_origin.y - see_origin.y).abs() < 0.01
                && (label_size - prose_size).abs() < 0.01
                && (label_lh - prose_lh).abs() < 0.01,
            "{}: basename shares the prose line top, size and line height",
            app.theme.name
        );
        let optical = crate::elements::chat_typography::text_optical_centre(label_size);
        assert!(
            (icon_rect.center().y - (see_origin.y + optical)).abs() < 0.01,
            "{}: mention icon is centred on the prose text's optical centre",
            app.theme.name
        );
        let render_scale = app.render_scale();
        let normal_space = crate::platform::text_atlas::advance_width(
            " ",
            label_size * render_scale,
            label_weight,
            label_family,
            label_italic,
        ) / render_scale;
        // The normal word-space before the mention is the pen distance from the
        // end of "See" to the start of the word that follows the space in the
        // same prose run, measured at the scale the run is rasterized at.
        let see_word_end = see_origin.x
            + crate::platform::text_atlas::advance_width(
                "See",
                prose_size * render_scale,
                prose_weight,
                prose_family,
                prose_italic,
            ) / render_scale;
        let normal_prefix_end = see_origin.x
            + crate::platform::text_atlas::advance_width(
                "See ",
                prose_size * render_scale,
                prose_weight,
                prose_family,
                prose_italic,
            ) / render_scale;
        let normal_gap_before = normal_prefix_end - see_word_end;
        let gap_before = icon_rect.min_x() - see_word_end;
        let label_end = label_origin.x
            + crate::platform::text_atlas::advance_width(
                "lib.rs",
                label_size * render_scale,
                label_weight,
                label_family,
                label_italic,
            ) / render_scale;
        let gap_after = after_origin.x + normal_space - label_end;
        assert!(
            (gap_before - normal_gap_before).abs() < 0.05
                && (gap_after - normal_space).abs() < 0.05,
            "{}: mention keeps the normal word spaces before/after ({gap_before}/{normal_gap_before} before, {gap_after}/{normal_space} after)",
            app.theme.name
        );
        assert!(
            (after_origin.x - label_end).abs() < 0.05,
            "{}: following prose starts at the basename's glyph end, no outer padding",
            app.theme.name
        );

        // Hovering paints the compact chip inside the exact same layout box.
        let icon_center = icon_rect.center();
        let cursor = vec2f(icon_center.x, icon_center.y);
        let (hovered, layer) =
            paint_bubble_with_cursor(&mut bubble, &app, 600.0, Some(cursor));
        assert_eq!(
            bubble.size(),
            Some(rest_size),
            "{}: hover does not change the layout",
            app.theme.name
        );
        let chip = hovered
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::Hover)
                    && (*corner_radius - FILE_ATTACHMENT_TAG_RADIUS).abs() < 0.01
                    && rect.contains(icon_center) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{}: hover paints the rounded chip fill", app.theme.name));
        assert!(
            chip.height() < label_size * label_lh,
            "{}: the chip hugs icon+name rather than the whole line box: {chip:?}",
            app.theme.name
        );
        assert!(
            hovered.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { color, .. }
                    if *color == app.theme.color(ColorToken::Border)
            )),
            "{}: hover paints the chip border",
            app.theme.name
        );
        // The hover chip moved no geometry: icon and label keep their positions.
        let hover_icon = hovered
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawImage { source, rect, .. }
                    if source == "file-type:file-rust" =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("icon on hover");
        assert_eq!(hover_icon, icon_rect, "{}: icon does not move", app.theme.name);
        let rest_label = run_origin(&rest, "lib.rs");
        let hover_label = run_origin(&hovered, "lib.rs");
        assert_eq!(rest_label, hover_label, "{}: label does not move", app.theme.name);
        let hover_label_end = hover_label.x
            + crate::platform::text_atlas::advance_width(
                "lib.rs",
                label_size * render_scale,
                label_weight,
                label_family,
                label_italic,
            ) / render_scale;
        assert!(
            ((hover_icon.min_x() - chip.min_x()) - (chip.max_x() - hover_label_end)).abs() < 0.05,
            "{}: hover chip keeps a symmetric inset around icon+name: {chip:?}",
            app.theme.name
        );
        assert!(
            (chip.center().y - hover_icon.center().y).abs() < 0.01,
            "{}: hover chip is vertically centred on the icon+name",
            app.theme.name
        );

        // Hovering paints only the compact chip: no tooltip/path text is
        // queued on the chip layer or drawn in the hovered frame.
        let layer_texts: Vec<&str> = layer
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            layer_texts.is_empty(),
            "{}: hovering a mention queues no path tooltip: {layer_texts:?}",
            app.theme.name
        );
        let hovered_texts: Vec<&str> = hovered
            .iter()
            .chain(layer.iter())
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            hovered_texts
                .iter()
                .all(|text| !text.contains("crates/goble-ui") && !text.contains(":42")),
            "{}: hover reveals no path or line suffix: {hovered_texts:?}",
            app.theme.name
        );
        // Clicking the mention opens the file at the mentioned line.
        let run = run_origin(&rest, "lib.rs");
        click_at(&mut bubble, &app, run + vec2f(6.0, 4.0));
        assert_eq!(
            *fired.borrow(),
            vec![ChatAction::OpenFile(
                "crates/goble-ui/src/lib.rs:42".to_string()
            )],
            "{}: a mention opens the path and line it names",
            app.theme.name
        );
    }

    // The mention keeps its full path/line as the accessibility label even
    // though hover/focus never paints it as a visible tooltip.
    let app = AppContext::default();
    let span = crate::elements::chat_content::InlineSpan::code("crates/goble-ui/src/lib.rs:42");
    let rendered = super::super::tool_call::to_text_span(
        &span,
        &app,
        &None,
        app.theme.color(ColorToken::ContentBg),
    );
    assert_eq!(
        rendered.accessibility_label(),
        Some("crates/goble-ui/src/lib.rs:42"),
        "the mention's accessibility label carries the full path and line"
    );

    // Keyboard focus paints the same chip and a focus ring on the mention.
    let app = AppContext::default();
    let mut inline = crate::elements::InlineText::new(vec![
        crate::elements::TextSpan::plain("See ")
            .with_color(app.theme.color(ColorToken::Text)),
        crate::elements::TextSpan::plain("lib.rs")
            .with_color(app.theme.color(ColorToken::Text))
            .with_file_icon("file-rust")
            .with_file_path("crates/goble-ui/src/lib.rs:42")
            .with_focused(true),
    ]);
    inline.layout(
        SizeConstraint::loose(vec2f(600.0, 200.0)),
        &mut LayoutContext::default(),
        &app,
    );
    assert_eq!(
        inline.mention_accessibility_labels(),
        vec!["crates/goble-ui/src/lib.rs:42"],
        "focus keeps the full path/line as an accessibility label"
    );
    let mut ctx = PaintContext::new(Renderer::new());
    inline.paint(vec2f(0.0, 0.0), &mut ctx, &app);
    let focused = ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    assert!(
        focused.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::Hover)
        )),
        "focus paints the chip fill"
    );
    assert!(
        app.hover_chips.borrow().is_empty(),
        "focus queues no path tooltip"
    );
    assert!(
        focused.iter().all(|command| !matches!(
            command,
            RenderCommand::DrawText { text, .. }
                if text.contains("crates/goble-ui") || text.contains(":42")
        )),
        "focus draws no path text: {focused:?}"
    );
    assert!(
        focused.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { color, .. }
                if *color == app.theme.color(ColorToken::Focus)
        )),
        "focus paints the focus ring"
    );
}

/// Several mentions in one reply each draw their own icon + basename, while a
/// bare filename, flags, URLs and fenced code blocks stay ordinary code/prose.
#[test]
fn several_file_mentions_render_while_plain_code_urls_and_blocks_stay_plain() {
    let app = AppContext::default();
    let message = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "Edited `crates/goble-ui/src/lib.rs`, `docs/design/notes.md`, and `src/theme.rs`; \
         keep `main.rs`, `--force`, `https://x.ai/docs` plain, still `crates` code.\n\n         ```rust\nlet _ = \"crates/goble-ui/src/lib.rs:42\";\n```",
    );
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments);
    let commands = paint_bubble_at(&mut bubble, &app, 720.0);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for basename in ["lib.rs", "notes.md", "theme.rs"] {
        assert!(
            texts.iter().any(|text| text == basename),
            "mention tag shows {basename}: {texts:?}"
        );
    }
    for path in [
        "crates/goble-ui/src/lib.rs",
        "docs/design/notes.md",
        "src/theme.rs",
    ] {
        assert!(
            !texts.iter().any(|text| text == path),
            "mention path {path} is not visible prose: {texts:?}"
        );
    }
    let icons: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawImage { source, .. }
                if source.starts_with("file-type:") =>
            {
                Some(source.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        icons,
        vec![
            "file-type:file-rust",
            "file-type:file-markdown",
            "file-type:file-rust"
        ],
        "only the three real file mentions draw file-type icons"
    );
    // The non-file inline code still uses the code chip tint (mono ink), and
    // the code block body still paints normally.
    let chip = crate::elements::code_chip_background(&app, app.theme.color(ColorToken::ContentBg));
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. } if *color == chip
        )),
        "ordinary inline code keeps its code chip"
    );
    assert!(
        texts.iter().any(|text| text.contains("main.rs")),
        "bare filename stays plain code: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("https://x.ai/docs")),
        "URL stays a link: {texts:?}"
    );
}

/// The table's copy control sits under the grid, and a click hands the app the
/// rows as CSV.
#[test]
fn a_table_copy_control_copies_csv() {
    let app = AppContext::default();
    let message = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::table(
            vec!["File".to_string(), "Notes".to_string()],
            vec![vec!["a.rs".to_string(), "one, \"two\"".to_string()]],
        )],
    );
    let fired = Rc::new(RefCell::new(Vec::<ChatAction>::new()));
    let recorder = fired.clone();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, message.fragments)
        .with_on_action(move |action| recorder.borrow_mut().push(action));

    let commands = paint_bubble_at(&mut bubble, &app, 600.0);
    let (origin, size) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                origin, name, size, ..
            } if name == "copy" => Some((*origin, *size)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the table draws a copy control, got {commands:?}"));

    click_at(&mut bubble, &app, origin + vec2f(size / 2.0, size / 2.0));
    assert_eq!(
        *fired.borrow(),
        vec![ChatAction::CopyText(
            "File,Notes\na.rs,\"one, \"\"two\"\"\"".to_string()
        )],
        "the control copies the table's rows as CSV"
    );
}
