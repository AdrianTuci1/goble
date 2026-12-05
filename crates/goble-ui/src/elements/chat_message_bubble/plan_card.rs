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
pub(super) fn build_plan_card(
    app: &crate::elements::AppContext,
    plan: &ChatPlan,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let header = build_header(app, plan, on_open);
    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(ROW_GAP)
        .with_child(header);
    if plan.steps.is_empty() {
        column = column.with_child(
            Text::new("No steps yet")
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(STEP_SIZE)
                .with_line_height(STEP_LINE / STEP_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    } else {
        for step in &plan.steps {
            column = column.with_child(build_step_row(app, step));
        }
    }
    Container::new(column.finish())
        .with_padding(EdgeInsets::new(
            CARD_PAD_X, CARD_PAD_Y, CARD_PAD_X, CARD_PAD_Y,
        ))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(CARD_RADIUS)
        .finish()
}

fn build_header(
    app: &crate::elements::AppContext,
    plan: &ChatPlan,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let path = plan.artifact_path();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Icon::new("flat-list")
                .with_size(15.0)
                .with_theme_color(ColorToken::Accent, app)
                .finish(),
        )
        .with_child(
            Expanded::new(
                Text::new(plan.title.clone())
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(TITLE_SIZE)
                    .with_line_height(TITLE_LINE / TITLE_SIZE)
                    .with_weight(FontWeight::SemiBold)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish(),
        )
        .with_child(
            Container::new(
                Text::new(plan.summary())
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(STATUS_SIZE)
                    .with_line_height(1.35)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_background(crate::elements::Fill::Solid(
                app.theme.color(ColorToken::SurfaceRaised),
            ))
            .with_corner_radius(8.0)
            .with_padding(EdgeInsets::new(2.0, 6.0, 2.0, 6.0))
            .finish(),
        )
        .with_child(
            Text::new("Open")
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(STATUS_SIZE)
                .with_line_height(1.35)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            Icon::new("chevron-right")
                .with_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    HoverRow::new(row)
        .with_corner_radius(8.0)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_on_click(move || (on_open.borrow_mut())(path.clone()))
        .finish()
}

fn build_step_row(app: &crate::elements::AppContext, step: &PlanStep) -> Box<dyn Element> {
    let (mark, color) = match step.status {
        PlanStepStatus::Done => (
            Icon::new("check")
                .with_size(14.0)
                .with_theme_color(ColorToken::Success, app)
                .finish(),
            ColorToken::Muted,
        ),
        PlanStepStatus::InProgress => (
            Icon::new("status-running")
                .with_size(14.0)
                .with_theme_color(ColorToken::Accent, app)
                .finish(),
            ColorToken::Text,
        ),
        PlanStepStatus::Pending => (
            ConstrainedBox::new(
                Container::new(Empty::new().finish())
                    .with_border(
                        Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)),
                    )
                    .with_corner_radius(6.0)
                    .finish(),
            )
            .with_width(11.0)
            .with_height(11.0)
            .finish(),
            ColorToken::Muted,
        ),
    };
    let weight = if step.status.is_in_progress() {
        FontWeight::Medium
    } else {
        FontWeight::Regular
    };
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(9.0)
        .with_child(
            // Keep the mark on the step's first text line, not on its box top.
            ConstrainedBox::new(mark)
                .with_height(STEP_LINE)
                .with_width(14.0)
                .finish(),
        )
        .with_child(
            Expanded::new(
                Text::new(step.content.clone())
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(STEP_SIZE)
                    .with_line_height(STEP_LINE / STEP_SIZE)
                    .with_weight(weight)
                    .with_theme_color(color, app)
                    .finish(),
            )
            .finish(),
        )
        .with_child(
            Text::new(step.status.label())
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(STATUS_SIZE)
                .with_line_height(STEP_LINE / STATUS_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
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
            steps: vec![
                PlanStep::done("Parse the plan call"),
                PlanStep::in_progress("Render the card"),
                PlanStep::pending("Add the live update"),
            ],
        }
    }

    #[test]
    fn the_card_draws_the_title_the_steps_and_their_statuses() {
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
            "Parse the plan call",
            "Render the card",
            "Add the live update",
            "Done",
            "In progress",
            "Pending",
            "1/3 · In progress",
            "Open",
        ] {
            assert!(
                text.iter().any(|line| *line == expected),
                "the plan card draws {expected:?}: {text:?}"
            );
        }
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { .. } | RenderCommand::FillRect { .. }
            )),
            "the card is a bordered surface, not a naked row"
        );
    }

    #[test]
    fn an_all_done_plan_reads_done() {
        let mut plan = plan();
        for step in &mut plan.steps {
            step.status = PlanStepStatus::Done;
        }
        assert_eq!(plan.status(), PlanStepStatus::Done);
        let app = crate::elements::AppContext::default();
        let text: Vec<String> = card_commands(&app, &plan, 560.0)
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(text.iter().any(|line| line == "3/3 · Done"));
    }
}
