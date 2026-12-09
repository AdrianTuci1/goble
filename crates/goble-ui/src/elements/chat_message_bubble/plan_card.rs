//! The plan card: the plan an agent turn produced, drawn as its own surface.
//!
//! It is deliberately not a tool row and not part of the folded "Worked for …"
//! run: the plan is the turn's artifact, so it stays visible while the run is
//! live and after it completes. The card states the plan's title, its overall
//! progress and every step's status; clicking it opens/focuses the same plan in
//! the side panel's Artifacts section.
//!
//! The checklist is the same model the harness's `update_plan` tool writes: the
//! newest call carries the whole list, so a rewritten plan updates this card in
//! place, a step moves from pending to active to done as the tool reports it,
//! and the settled card survives the completed turn.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::chat_content::{ChatPlan, PlanStep, PlanStepStatus};
use crate::elements::chat_typography;
use crate::elements::{
    Border, ConstrainedBox, Container, CrossAxisAlignment, Divider, EdgeInsets, Element, Empty,
    Expanded, Flex, HoverRow, Icon, MainAxisSize, Padding, Text,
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
const PROGRESS_SIZE: f32 = 12.0;
const PROGRESS_LINE: f32 = 18.0;
const STEP_SIZE: f32 = 13.0;
const STEP_LINE: f32 = 20.0;
const STEP_STATUS_SIZE: f32 = 11.0;
/// The gap between the title block, the description and the checklist.
const TEXT_GAP: f32 = 6.0;
const CHECKLIST_GAP: f32 = 8.0;
/// The status mark's column: a 14 pt glyph or an 11 pt pending ring, centred on
/// the step's first line.
const MARK_COLUMN: f32 = 14.0;

/// Build the plan card for one message. `on_open` receives the plan's
/// artifact path; the app focuses the plan's entry in the Artifacts section.
pub fn build_plan_card(
    app: &crate::elements::AppContext,
    plan: &ChatPlan,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let path = plan.artifact_path();
    // Title, progress and description are one text column: all start on the
    // same left edge, just past the 16px artifact glyph and its 8px gap.
    let mut header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(ICON_GAP)
        .with_child(
            Icon::new("file")
                .with_size(ICON_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            Expanded::new(
                Text::new(plan.title.clone())
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(TITLE_SIZE)
                    .with_line_height(TITLE_LINE / TITLE_SIZE)
                    .with_weight(FontWeight::Bold)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish(),
        )
        .with_child(
            Text::new(plan.progress())
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(PROGRESS_SIZE)
                .with_line_height(PROGRESS_LINE / PROGRESS_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();

    let mut text_column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(TEXT_GAP)
        .with_child(header);
    let summary = plan.description.clone();
    if !summary.trim().is_empty() {
        text_column = text_column.with_child(
            Padding::new(
                Text::new(summary)
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(BODY_SIZE)
                    .with_line_height(BODY_LINE)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
                EdgeInsets::new(ICON_SIZE + ICON_GAP, 0.0, 0.0, 0.0),
            )
            .finish(),
        );
    }

    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(CHECKLIST_GAP)
        .with_child(text_column.finish());
    if !plan.steps.is_empty() {
        column = column.with_child(Divider::horizontal().with_thickness(1.0).finish());
        let mut rows = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
        for (index, step) in plan.steps.iter().enumerate() {
            if index > 0 {
                rows = rows.with_child(Divider::horizontal().with_thickness(1.0).finish());
            }
            rows = rows.with_child(build_step_row(step, app));
        }
        column = column.with_child(rows.finish());
    }

    let card = Container::new(column.finish())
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

/// One checklist row: the status mark, the step text and the status word the
/// plan tool reported. The mark is the same three-state vocabulary the live
/// work checklist uses, so a plan that starts at `pending` visibly gains a
/// running step and settles into checks as the harness reports progress.
fn build_step_row(step: &PlanStep, app: &crate::elements::AppContext) -> Box<dyn Element> {
    let mark: Box<dyn Element> = match step.status {
        PlanStepStatus::Done => Icon::new("check")
            .with_size(14.0)
            .with_theme_color(ColorToken::Success, app)
            .finish(),
        PlanStepStatus::InProgress => Icon::new("status-running")
            .with_size(14.0)
            .with_theme_color(ColorToken::Accent, app)
            .finish(),
        PlanStepStatus::Pending => ConstrainedBox::new(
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
    };
    let ink = match step.status {
        PlanStepStatus::InProgress => ColorToken::Text,
        PlanStepStatus::Done | PlanStepStatus::Pending => ColorToken::Muted,
    };
    let weight = if step.status.is_in_progress() {
        FontWeight::Medium
    } else {
        FontWeight::Regular
    };
    Padding::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(
                ConstrainedBox::new(mark)
                    .with_width(MARK_COLUMN)
                    .with_height(STEP_LINE)
                    .finish(),
            )
            .with_child(
                Expanded::new(
                    Text::new(step.content.clone())
                        .with_font_family(chat_typography::chat_font(app))
                        .with_font_size(STEP_SIZE)
                        .with_line_height(STEP_LINE / STEP_SIZE)
                        .with_weight(weight)
                        .with_theme_color(ink, app)
                        .finish(),
                )
                .finish(),
            )
            .with_child(
                Text::new(step.status.label())
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(STEP_STATUS_SIZE)
                    .with_line_height(STEP_LINE / STEP_STATUS_SIZE)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish(),
        EdgeInsets::new(0.0, 3.0, 0.0, 3.0),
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
            description: "Record the plan as an artifact, render it, then add the tests."
                .to_string(),
            steps: vec![
                PlanStep::done("Parse the plan call"),
                PlanStep::in_progress("Render the card"),
                PlanStep::pending("Add the live update"),
            ],
        }
    }

    fn texts<'a>(commands: &'a [RenderCommand]) -> Vec<&'a str> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_card_draws_the_title_every_step_its_status_and_the_progress() {
        let app = crate::elements::AppContext::default();
        let commands = card_commands(&app, &plan(), 560.0);
        let text = texts(&commands);
        for expected in [
            "Ship the plan card",
            "Record the plan as an artifact, render it, then add the tests.",
            "1/3 · In progress",
            "Parse the plan call",
            "Render the card",
            "Add the live update",
            "Done",
            "In progress",
            "Pending",
        ] {
            assert!(
                text.iter().any(|line| *line == expected),
                "the plan card draws {expected:?}: {text:?}"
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
        let app = crate::elements::AppContext::default();
        let commands = card_commands(&app, &plan, 560.0);
        let text = texts(&commands);
        assert!(text.iter().any(|line| *line == "3/3 · Done"));
        assert_eq!(
            text.iter().filter(|line| **line == "Done").count(),
            3,
            "every step states Done: {text:?}"
        );
    }

    #[test]
    fn a_pending_plan_starts_without_a_fake_active_step() {
        let plan = ChatPlan {
            key: "p2".to_string(),
            title: "Plan".to_string(),
            description: String::new(),
            steps: vec![PlanStep::pending("First"), PlanStep::pending("Second")],
        };
        let app = crate::elements::AppContext::default();
        let commands = card_commands(&app, &plan, 560.0);
        let text = texts(&commands);
        assert!(text.iter().any(|line| *line == "0/2 · Pending"));
        assert_eq!(
            text.iter().filter(|line| **line == "Pending").count(),
            2,
            "a plan the harness has not started yet stays pending: {text:?}"
        );
    }
}
