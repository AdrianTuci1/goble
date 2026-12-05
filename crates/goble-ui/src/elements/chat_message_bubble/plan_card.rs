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
use crate::elements::{
    Border, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element, Empty, Expanded,
    Flex, HoverRow, Icon, MainAxisSize, Text,
};
use crate::elements::chat_typography;
use crate::geometry::vec2f;
use crate::platform::text_atlas::FontWeight;
use crate::theme::ColorToken;

const CARD_RADIUS: f32 = 12.0;
const CARD_PAD_X: f32 = 14.0;
const CARD_PAD_Y: f32 = 12.0;
const TITLE_SIZE: f32 = 14.0;
const TITLE_LINE: f32 = 20.0;
const STEP_SIZE: f32 = 13.0;
const STEP_LINE: f32 = 20.0;
const STATUS_SIZE: f32 = 11.0;
const ROW_GAP: f32 = 7.0;

/// Build the plan card for one message. `on_open` receives the plan's
/// artifact path; the app focuses the plan's entry in the Artifacts section.
pub(crate) fn build_plan_card(
    app: &crate::elements::AppContext,
    plan: &ChatPlan,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let path = plan.artifact_path();
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Icon::new("file")
                .with_size(16.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            Expanded::new(
                Text::new(plan.title.clone())
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(15.0)
                    .with_line_height(1.35)
                    .with_weight(FontWeight::Bold)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish(),
        )
        .finish();
    let header = HoverRow::new(header)
        .with_corner_radius(6.0)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_on_click({
            let path = path.clone();
            let on_open = on_open.clone();
            move || (on_open.borrow_mut())(path.clone())
        })
        .finish();
    let summary = plan.description.clone();
    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(6.0)
        .with_child(header);
    if !summary.trim().is_empty() {
        column = column.with_child(
            Text::new(summary)
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(14.0)
                .with_line_height(1.5)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        );
    }
    let card = Container::new(column.finish())
        .with_padding(EdgeInsets::new(
            CARD_PAD_X, CARD_PAD_Y, CARD_PAD_X, CARD_PAD_Y,
        ))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(CARD_RADIUS)
        .finish();
    // The whole card opens the plan, not just the header row.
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
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { .. }
            )),
            "the card is a bordered surface"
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
