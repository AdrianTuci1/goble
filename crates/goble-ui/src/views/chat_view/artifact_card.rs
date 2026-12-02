//! The artifact card that closes a turn which created a `.goble` document.
//!
//! It sits directly above the changed-files card: a 1 px-border rounded card
//! with the document's mark on the first row and its bold title beside it, then
//! the opening prose (Markdown stripped) clamped to three lines. The whole card
//! is the open target, through the same action the Artifacts list uses, and it
//! raises a hover band under the pointer.

use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::chat_content::ChatArtifact;
use crate::elements::chat_typography;
use crate::elements::conversation_list_item::clamp_to_lines;
use crate::elements::{
    AppContext, Border, Container, CrossAxisAlignment, EdgeInsets, Element, Flex, HoverRow, Icon,
    LayoutContext, PaintContext, Point, SizeConstraint, Text,
};
use crate::geometry::Vector2F;
use crate::platform::text_atlas::{measure_text_family, FontWeight};
use crate::theme::{ColorToken, FontFamily};

const CARD_RADIUS: f32 = 12.0;
const HAIRLINE: f32 = 1.0;
const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 12.0;
const TITLE_SIZE: f32 = 14.0;
const TITLE_LINE: f32 = 20.0;
const PREVIEW_SIZE: f32 = 13.0;
const PREVIEW_LINE: f32 = 20.0;
const ICON_SIZE: f32 = 16.0;
const ICON_GAP: f32 = 8.0;
const ROW_GAP: f32 = 5.0;

/// One run of text clamped to a line budget with an ellipsis. `Text` only
/// clamps its box height; the card needs the words cut at the width it is
/// actually laid out in, which is known at layout time, not when the tree is
/// built.
struct ClampedText {
    text: String,
    rendered: String,
    font_size: f32,
    line_height: f32,
    max_lines: usize,
    weight: FontWeight,
    family: FontFamily,
    color: ColorU,
    wrap_width: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ClampedText {
    fn new(
        text: impl Into<String>,
        font_size: f32,
        line_height: f32,
        max_lines: usize,
        weight: FontWeight,
        family: FontFamily,
        color: ColorU,
    ) -> Self {
        let text = text.into();
        Self {
            rendered: text.clone(),
            text,
            font_size,
            line_height,
            max_lines,
            weight,
            family,
            color,
            wrap_width: f32::INFINITY,
            size: None,
            origin: None,
        }
    }
}

impl Element for ClampedText {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = constraint.max.x.max(0.0);
        self.wrap_width = width;
        self.rendered = clamp_to_lines(
            &self.text,
            self.font_size,
            self.line_height,
            width,
            self.max_lines,
        );
        let mut size = measure_text_family(
            &self.rendered,
            self.font_size,
            self.line_height,
            width,
            self.weight,
            self.family,
            false,
        );
        size.x = size.x.max(constraint.min.x).min(constraint.max.x);
        size.y = size.y.max(constraint.min.y).min(constraint.max.y);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        renderer.draw_text_with_font(
            origin,
            self.rendered.clone(),
            self.font_size,
            self.color,
            self.wrap_width,
            self.line_height,
            self.weight,
            self.family,
            false,
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// Build one artifact card. Title and preview clamp themselves inside the card
/// at layout time, so the card is correct at every lane width.
pub(super) fn build_artifact_card(
    app: &AppContext,
    artifact: &ChatArtifact,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let title_row = Flex::row()
        .with_main_axis_size(crate::elements::MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(ICON_GAP)
        .with_child(
            Icon::new("file")
                .with_size(ICON_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            ClampedText::new(
                artifact.title.clone(),
                TITLE_SIZE,
                TITLE_LINE / TITLE_SIZE,
                1,
                FontWeight::SemiBold,
                chat_typography::chat_font(app),
                app.theme.color(ColorToken::Text),
            )
            .finish(),
        )
        .finish();

    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(ROW_GAP)
        .with_child(title_row);
    if !artifact.preview.trim().is_empty() {
        column = column.with_child(
            ClampedText::new(
                artifact.preview.clone(),
                PREVIEW_SIZE,
                PREVIEW_LINE / PREVIEW_SIZE,
                3,
                FontWeight::Regular,
                chat_typography::chat_font(app),
                app.theme.color(ColorToken::Muted),
            )
            .finish(),
        );
    }

    let content = Container::new(
        Container::new(column.finish())
            .with_padding(EdgeInsets::new(PAD_X, PAD_Y, PAD_X, PAD_Y))
            .finish(),
    )
    .with_border(Border::all(HAIRLINE).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(CARD_RADIUS)
    .finish();

    let path = artifact.path.clone();
    HoverRow::new(content)
        .with_corner_radius(CARD_RADIUS)
        .with_hover_token(ColorToken::Hover)
        .with_on_click(move || (on_open.borrow_mut())(path.clone()))
        .finish()
}

/// Lay the card out and paint it at `hover`, returning only the commands: the
/// tests in this module read the border and the hover band from them.
#[cfg(test)]
fn card_commands(
    app: &AppContext,
    artifact: &ChatArtifact,
    width: f32,
    hover: Option<Vector2F>,
) -> Vec<crate::render::RenderCommand> {
    let mut card = build_artifact_card(app, artifact, Rc::new(RefCell::new(|_| {})));
    let constraint = SizeConstraint::loose(crate::geometry::vec2f(width, 400.0));
    let mut layout_ctx = LayoutContext::default();
    let _ = card.layout(constraint, &mut layout_ctx, app);
    let renderer = crate::render::Renderer::new();
    let mut ctx = PaintContext::new(renderer);
    if let Some(point) = hover {
        ctx.cursor_inside = true;
        ctx.cursor_position = point;
    }
    card.paint(crate::geometry::vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2f;
    use crate::render::RenderCommand;

    fn artifact() -> ChatArtifact {
        ChatArtifact::new(
            "/workspace/.goble/release-notes.md",
            "Release notes",
            "The release adds inline chip alignment and a per-turn artifact card. \
             It names every file the turn changed and links the full note.",
        )
    }

    #[test]
    fn the_card_draws_the_document_mark_the_bold_title_and_the_muted_opening() {
        let app = AppContext::default();
        let commands = card_commands(&app, &artifact(), 520.0, None);
        let text: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            text.iter().any(|line| *line == "Release notes"),
            "the title is drawn: {text:?}"
        );
        assert!(
            text.iter().any(|line| line.contains("inline chip alignment")),
            "the markdown-stripped opening is drawn: {text:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "file"
            )),
            "the card leads with the document mark"
        );
        let border = commands.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { width, corner_radius, .. }
                if (*width - HAIRLINE).abs() < 0.01 && *corner_radius > 0.0
        ));
        assert!(border, "the card carries the 1 px rounded border");
    }

    #[test]
    fn hovering_the_card_paints_a_band_and_the_whole_card_opens_the_document() {
        let app = AppContext::default();
        let rest = card_commands(&app, &artifact(), 520.0, None);
        let hovered = card_commands(&app, &artifact(), 520.0, Some(vec2f(60.0, 20.0)));
        let fill_count = |commands: &[RenderCommand]| {
            commands
                .iter()
                .filter(|command| matches!(command, RenderCommand::FillRect { .. }))
                .count()
        };
        assert!(
            fill_count(&hovered) > fill_count(&rest),
            "the pointer raises the card's hover band"
        );

        let opened = Rc::new(RefCell::new(Vec::<String>::new()));
        let recorder = opened.clone();
        let mut card = build_artifact_card(
            &app,
            &artifact(),
            Rc::new(RefCell::new(move |path: String| {
                recorder.borrow_mut().push(path)
            })),
        );
        let constraint = SizeConstraint::loose(vec2f(520.0, 400.0));
        let mut layout_ctx = LayoutContext::default();
        let _ = card.layout(constraint, &mut layout_ctx, &app);
        let renderer = crate::render::Renderer::new();
        let mut ctx = PaintContext::new(renderer);
        card.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let mut event_ctx = crate::elements::EventContext::default();
        for event in [
            crate::event::DispatchedEvent::MouseDown {
                position: vec2f(40.0, 20.0),
                button: 0,
            },
            crate::event::DispatchedEvent::MouseUp {
                position: vec2f(40.0, 20.0),
                button: 0,
            },
        ] {
            card.dispatch_event(&event, &mut event_ctx, &app);
        }
        assert_eq!(
            opened.borrow().as_slice(),
            ["/workspace/.goble/release-notes.md"],
            "the card's click opens the artifact it draws"
        );
    }

    #[test]
    fn the_preview_is_clamped_to_three_lines_with_an_ellipsis() {
        let app = AppContext::default();
        let long = ChatArtifact::new(
            "/workspace/.goble/long.md",
            "Long note",
            "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty",
        );
        let commands = card_commands(&app, &long, 260.0, None);
        let preview = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    font_size,
                    line_height,
                    ..
                } if (*font_size - PREVIEW_SIZE).abs() < 0.01 => Some((text.clone(), *line_height)),
                _ => None,
            })
            .expect("the preview draws");
        assert!(
            preview.0.ends_with('…'),
            "a preview past the line budget is ellipsized: {:?}",
            preview.0
        );
        let lines = crate::platform::text_atlas::wrapped_lines(
            &preview.0,
            PREVIEW_SIZE,
            preview.1,
            232.0,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        assert!(
            lines.len() <= 3,
            "the preview never exceeds three lines: {}",
            lines.len()
        );
    }
}
