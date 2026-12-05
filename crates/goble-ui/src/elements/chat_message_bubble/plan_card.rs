//! The plan card: the plan an agent turn produced, drawn as its own surface.
//!
//! It is deliberately not a tool row and not part of the folded "Worked for …"
//! run: the plan is the turn's artifact, so it stays visible while the run is
//! live and after it completes. The card states the plan's title, its overall
//! progress and every step's status; clicking it opens/focuses the same plan in
//! the side panel's Artifacts section.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::chat_content::{ChatPlan, PlanStep, PlanStepStatus};
use crate::elements::chat_typography;
use crate::elements::{
    Border, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element, Empty, Expanded,
    Flex, HoverRow, Icon, MainAxisSize, Padding, Text,
};
use crate::geometry::vec2f;
use crate::platform::text_atlas::FontWeight;
use crate::theme::ColorToken;

const CARD_RADIUS: f32 = 12.0;
const CARD_PAD_X: f32 = 14.0;
const CARD_PAD_Y: f32 = 12.0;
/// The leading artifact glyph, and the gap between it and the text column.
const ICON_SIZE: f32 = 16.0;
const ICON_GAP: f32 = 8.0;
const TITLE_SIZE: f32 = 15.0;
/// The title's line box: the icon centres against this first line, and the
/// description starts on the title's own left edge below it.
const TITLE_LINE: f32 = 20.0;
const BODY_SIZE: f32 = 14.0;
const BODY_LINE: f32 = 1.5;
/// The gap between the title block and the description paragraph.
const TEXT_GAP: f32 = 6.0;

/// Build the plan card for one message. `on_open` receives the plan's
/// artifact path; the app focuses the plan's entry in the Artifacts section.
pub(crate) fn build_plan_card(
    app: &crate::elements::AppContext,
    plan: &ChatPlan,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let path = plan.artifact_path();
    // Title and description are one text column: both start on the same left
    // edge, just past the 16px artifact glyph and its 8px gap. The old compact
    // card hung the description off the card's own padding, under the icon.
    let mut text_column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(TEXT_GAP)
        .with_child(
            Text::new(plan.title.clone())
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(TITLE_SIZE)
                .with_line_height(TITLE_LINE / TITLE_SIZE)
                .with_weight(FontWeight::Bold)
                .with_theme_color(ColorToken::Text, app)
                .with_max_lines(1)
                .finish(),
        );
    let summary = plan.description.clone();
    if !summary.trim().is_empty() {
        text_column = text_column.with_child(
            Text::new(summary)
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(BODY_SIZE)
                .with_line_height(BODY_LINE)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        );
    }
    // The 16px glyph sits left of the whole column, centred on the title's
    // first line rather than on the card's full height.
    let icon_inset = ((TITLE_LINE - ICON_SIZE) / 2.0).max(0.0);
    let content = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(ICON_GAP)
        .with_child(
            Padding::new(
                Icon::new("file")
                    .with_size(ICON_SIZE)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
                EdgeInsets::new(0.0, icon_inset, 0.0, 0.0),
            )
            .finish(),
        )
        .with_child(Expanded::new(text_column.finish()).finish())
        .finish();
    let card = Container::new(content)
        .with_padding(EdgeInsets::new(
            CARD_PAD_X, CARD_PAD_Y, CARD_PAD_X, CARD_PAD_Y,
        ))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(CARD_RADIUS)
        .finish();
    // The whole card opens the plan, not just the title row.
    HoverRow::new(card)
        .with_corner_radius(CARD_RADIUS)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_on_click(move || (on_open.borrow_mut())(path.clone()))
        .finish()
}

/// Lay the card out and paint it, returning the commands: the card's own tests
/// read the title/steps/status words from them.
#[cfg(test)]
fn card_commands(
    app: &crate::elements::AppContext,
    plan: &ChatPlan,
    width: f32,
) -> Vec<crate::render::RenderCommand> {
    let mut card = build_plan_card(app, plan, Rc::new(RefCell::new(|_| {})));
    let constraint = crate::elements::SizeConstraint::loose(vec2f(width, 600.0));
    let mut layout_ctx = crate::elements::LayoutContext::default();
    let _ = card.layout(constraint, &mut layout_ctx, app);
    let renderer = crate::render::Renderer::new();
    let mut ctx = crate::elements::PaintContext::new(renderer);
    card.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::RenderCommand;

    fn plan() -> ChatPlan {
        ChatPlan {
            key: "p1".to_string(),
            title: "Ship the plan card".to_string(),
            description: "Record the plan as an artifact, render it, then add the tests."
                .to_string(),
            steps: vec![
                PlanStep::done("Parse the plan call"),
                PlanStep::in_progress("Render the card"),
                PlanStep::pending("Add the live update"),
            ],
        }
    }

    #[test]
    fn the_compact_card_draws_only_the_title_and_description() {
        let app = crate::elements::AppContext::default();
        let commands = card_commands(&app, &plan(), 560.0);
        let text: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for expected in [
            "Ship the plan card",
            "Record the plan as an artifact, render it, then add the tests.",
        ] {
            assert!(
                text.iter().any(|line| *line == expected),
                "the compact plan card draws {expected:?}: {text:?}"
            );
        }
        for absent in [
            "Parse the plan call",
            "Done",
            "In progress",
            "Pending",
            "1/3 · In progress",
            "Open",
        ] {
            assert!(
                !text.iter().any(|line| *line == absent),
                "the compact card keeps {absent:?} out of the body: {text:?}"
            );
        }
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::StrokeRect { .. })),
            "the card is a bordered surface"
        );
    }

    /// 1176: the description is left-aligned with the title text — both start
    /// on one text column, past the 16px artifact icon and its 8px gap.
    #[test]
    fn the_description_shares_the_titles_left_edge_past_the_icon() {
        use crate::render::RenderCommand;

        let app = crate::elements::AppContext::default();
        let plan = plan();
        let commands = card_commands(&app, &plan, 560.0);
        let title_x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == &plan.title => {
                    Some(origin.x)
                }
                _ => None,
            })
            .expect("the title is drawn");
        let body_x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == &plan.description => {
                    Some(origin.x)
                }
                _ => None,
            })
            .expect("the description is drawn");
        let icon_x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. } if name == "file" => Some(origin.x),
                _ => None,
            })
            .expect("the artifact icon is drawn");

        assert!(
            (title_x - body_x).abs() < 0.01,
            "the description starts under the title text: title {title_x}, body {body_x}"
        );
        assert!(
            title_x > icon_x,
            "the title column starts past the icon: icon {icon_x}, title {title_x}"
        );
        assert!(
            (title_x - icon_x - (ICON_SIZE + ICON_GAP)).abs() < 0.01,
            "the one text column starts one icon-plus-gap past the icon: \
             icon {icon_x}, title {title_x}"
        );
    }

    #[test]
    fn an_all_done_plan_reads_done() {
        let mut plan = plan();
        for step in &mut plan.steps {
            step.status = PlanStepStatus::Done;
        }
        assert_eq!(plan.status(), PlanStepStatus::Done);
        assert_eq!(plan.progress(), "3/3 · Done");
    }
}
