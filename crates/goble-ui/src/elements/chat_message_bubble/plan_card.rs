//! The plan card: the plan an agent turn produced, drawn as its own surface.
//!
//! The plan is the turn's artifact, so it stays visible while the run is live
//! and after it completes. The card carries no title or description of its own:
//! the tool-chain header above it owns the elapsed time and the `N/M steps`
//! progress, and the card is only the step rows. Its width follows the steps,
//! capped at a readable maximum, so a short plan reads as an inline card in the
//! transcript instead of a pane-wide block.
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
    Border, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element, Expanded,
    Flex, HoverRow, LayoutContext, MainAxisSize, PaintContext, Padding, Point, SizeConstraint,
    Text,
};
use crate::elements::{AppContext, EventContext};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::ColorToken;

/// The widest the card may grow. A plan is short by nature; past this the rows
/// stop reading as one inline artifact and start reading as a pane-wide block.
pub(super) const PLAN_MAX_WIDTH: f32 = 560.0;
const CARD_RADIUS: f32 = 10.0;
const CARD_PAD_X: f32 = 12.0;
const CARD_PAD_Y: f32 = 4.0;
/// The status mark's column and the gap to the step text. Every state uses the
/// same 16 pt box, so the marks and the text share one alignment.
const MARK_SIZE: f32 = 16.0;
const MARK_GAP: f32 = 10.0;
const STEP_SIZE: f32 = 14.0;
const STEP_LINE: f32 = 22.0;
const STEP_PAD_Y: f32 = 3.0;

/// The inline progress the chain header states beside the plan mark, e.g.
/// `3/4 steps`.
pub(super) fn plan_progress_label(plan: &ChatPlan) -> String {
    format!("{}/{} steps", plan.done_count(), plan.total())
}

/// The plan's overall status as the chain header's mark: a muted-circle check
/// when every step is done, the two-bar progress mark while any step is in
/// progress, and an empty circle before the plan starts.
pub(super) fn build_plan_status_mark(plan: &ChatPlan, app: &AppContext) -> Box<dyn Element> {
    PlanMark::new(plan.status(), app).finish()
}

/// The card's body: only the step rows, with no header, title or separators.
/// The card sizes to its longest step, capped at [`PLAN_MAX_WIDTH`].
pub(super) fn build_plan_rows(plan: &ChatPlan, app: &AppContext) -> Box<dyn Element> {
    let mut rows = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_main_axis_size(MainAxisSize::Min);
    for step in &plan.steps {
        rows = rows.with_child(build_step_row(step, app));
    }
    let card = Container::new(rows.finish())
        .with_padding(EdgeInsets::new(CARD_PAD_X, CARD_PAD_Y, CARD_PAD_X, CARD_PAD_Y))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(CARD_RADIUS)
        .finish();
    FittedCard::new(card, natural_width(plan, app)).finish()
}

/// Build the standalone plan card for a message. Kept for the component
/// catalog and previews; the transcript draws [`build_plan_rows`] inside the
/// tool chain so the chain header can own the progress.
///
/// `on_open` receives the plan's artifact path; the app focuses the plan's
/// entry in the Artifacts section.
pub fn build_plan_card(
    app: &AppContext,
    plan: &ChatPlan,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let path = plan.artifact_path();
    let rows = build_plan_rows(plan, app);
    HoverRow::new(rows)
        .with_corner_radius(CARD_RADIUS)
        .with_hover_token(ColorToken::SurfaceRaised)
        .with_on_click(move || (on_open.borrow_mut())(path.clone()))
        .finish()
}

/// The width the card wants for its longest step, before the max cap and the
/// pane's own available width are applied. Measuring the unwrapped text means
/// a short plan keeps a short card; a long one wraps at the cap instead.
fn natural_width(plan: &ChatPlan, app: &AppContext) -> f32 {
    let family = chat_typography::chat_font(app);
    let text_width = plan
        .steps
        .iter()
        .map(|step| {
            let weight = if step.status.is_in_progress() {
                FontWeight::Medium
            } else {
                FontWeight::Regular
            };
            crate::platform::text_atlas::advance_width(
                &step.content,
                STEP_SIZE,
                weight,
                family,
                false,
            )
        })
        .fold(0.0_f32, f32::max);
    text_width + MARK_SIZE + MARK_GAP + CARD_PAD_X * 2.0
}

/// One checklist row: the status mark and the step text. No status word, no
/// rule and no title row — the chain header carries the progress.
fn build_step_row(step: &PlanStep, app: &AppContext) -> Box<dyn Element> {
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
            .with_spacing(MARK_GAP)
            .with_child(
                ConstrainedBox::new(PlanMark::new(step.status, app).finish())
                    .with_width(MARK_SIZE)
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
            .finish(),
        EdgeInsets::new(0.0, STEP_PAD_Y, 0.0, STEP_PAD_Y),
    )
    .finish()
}

/// The three-state mark inside one 16 pt box:
///
/// * done — a 15 pt muted-grey circle with the muted check inside,
/// * active — a 15 pt circle carrying the two vertical progress bars,
/// * pending — the empty 15 pt circle.
///
/// All three are centred in the same box, so the text never shifts between
/// states.
struct PlanMark {
    status: PlanStepStatus,
    color: crate::color::ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PlanMark {
    fn new(status: PlanStepStatus, app: &AppContext) -> Self {
        let color = match status {
            // A finished step is settled, not a success badge: its ring and
            // check stay in the same muted grey as the pending ring.
            PlanStepStatus::Done => app.theme.color(ColorToken::Muted),
            PlanStepStatus::InProgress => app.theme.color(ColorToken::Accent),
            PlanStepStatus::Pending => app.theme.color(ColorToken::Muted),
        };
        Self {
            status,
            color,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for PlanMark {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(MARK_SIZE, MARK_SIZE);
        self.size = Some(size);
        size
    }

    fn paint(
        &mut self,
        origin: Vector2F,
        ctx: &mut PaintContext,
        _app: &AppContext,
    ) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let circle = rectf(origin.x + 0.5, origin.y + 0.5, 15.0, 15.0);
        match self.status {
            PlanStepStatus::Done => {
                renderer.stroke_rect(circle, self.color, 1.0, 7.5);
                renderer.draw_icon(origin + vec2f(4.0, 4.0), "check", 8.0, self.color);
            }
            PlanStepStatus::InProgress => {
                // The same 15 pt ring as the settled marks, with two 2x6 bars
                // in the centre: the checklist's progress mark, not a spinner.
                renderer.stroke_rect(circle, self.color, 1.0, 7.5);
                renderer.fill_rect(rectf(origin.x + 5.0, origin.y + 5.0, 2.0, 6.0), self.color);
                renderer.fill_rect(rectf(origin.x + 9.0, origin.y + 5.0, 2.0, 6.0), self.color);
            }
            PlanStepStatus::Pending => {
                renderer.stroke_rect(circle, self.color, 1.0, 7.5);
            }
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// A card that reports its child's fit width under the pane's available width
/// and the plan cap. The child is then laid out tightly at that width, so its
/// rows wrap inside the card rather than stretching to the chat lane.
struct FittedCard {
    child: Option<Box<dyn Element>>,
    natural_width: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl FittedCard {
    fn new(child: Box<dyn Element>, natural_width: f32) -> Self {
        Self {
            child: Some(child),
            natural_width,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for FittedCard {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let available = if constraint.max.x.is_finite() {
            constraint.max.x.max(0.0)
        } else {
            PLAN_MAX_WIDTH
        };
        let width = self.natural_width.min(PLAN_MAX_WIDTH).min(available);
        let child_size = if let Some(child) = self.child.as_mut() {
            child.layout(
                SizeConstraint::new(vec2f(width, 0.0), vec2f(width, constraint.max.y)),
                ctx,
                app,
            )
        } else {
            Vector2F::zero()
        };
        let size = vec2f(width, child_size.y);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        match self.child.as_mut() {
            Some(child) => child.dispatch_event(event, ctx, app),
            None => false,
        }
    }
}

/// Lay the card out and paint it, returning the commands. The tests read the
/// step text, the marks and the card's measured width from them.
#[cfg(test)]
fn card_commands(
    app: &AppContext,
    plan: &ChatPlan,
    width: f32,
) -> Vec<crate::render::RenderCommand> {
    let mut card = build_plan_rows(plan, app);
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
            description: "This description must never be drawn above the steps.".to_string(),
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
    fn the_card_draws_only_the_steps_and_their_marks() {
        let app = AppContext::default();
        let commands = card_commands(&app, &plan(), 760.0);
        let text = texts(&commands);
        for step in ["Parse the plan call", "Render the card", "Add the live update"] {
            assert!(
                text.iter().any(|line| *line == step),
                "the card draws {step:?}: {text:?}"
            );
        }
        for absent in [
            "Ship the plan card",
            "This description must never be drawn above the steps.",
            "Done",
            "In progress",
            "Pending",
            "3/3 · Done",
            "1/3 · In progress",
        ] {
            assert!(
                !text.iter().any(|line| *line == absent),
                "the card has no title, description or status word: {absent:?} in {text:?}"
            );
        }
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::StrokeRect { .. })),
            "the card still draws its own casing"
        );
    }

    #[test]
    fn the_card_has_no_header_and_no_rule_between_steps() {
        let app = AppContext::default();
        let commands = card_commands(&app, &plan(), 760.0);
        let strokes = commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::StrokeRect { .. }))
            .count();
        // The card border plus one 15 pt circle per step: done, active and
        // pending all share the same ring. A separator between the rows would
        // add two more strokes.
        assert_eq!(
            strokes, 4,
            "the only strokes are the casing and the three step rings: {commands:?}"
        );
        let bars = commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::FillRect { .. }))
            .count();
        assert_eq!(
            bars, 2,
            "the active step draws exactly two progress bars and nothing else fills"
        );
    }

    #[test]
    fn the_card_sizes_to_its_content_and_caps_at_the_plan_max() {
        let app = AppContext::default();
        let short = ChatPlan {
            key: "short".to_string(),
            title: "Plan".to_string(),
            description: String::new(),
            steps: vec![PlanStep::pending("Short")],
        };
        let short_width = rendered_width(&app, &short, 760.0);
        let long = ChatPlan {
            key: "long".to_string(),
            title: "Plan".to_string(),
            description: String::new(),
            steps: vec![PlanStep::pending(
                "A deliberately long plan step that cannot possibly fit on a single line inside the card",
            )],
        };
        let long_width = rendered_width(&app, &long, 760.0);
        let wide_commands = card_commands(&app, &long, 760.0);
        let border = wide_commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::StrokeRect { rect, .. } => Some(rect.width()),
                _ => None,
            })
            .expect("the card casing");
        assert!(
            short_width < 300.0,
            "a short plan keeps a short card: {short_width}"
        );
        assert!(
            long_width > short_width,
            "a longer step widens the card: {short_width} against {long_width}"
        );
        assert!(
            (border - PLAN_MAX_WIDTH).abs() < 0.5,
            "a long step caps at the plan max: border {border}"
        );
        assert!(
            border < 760.0,
            "the card never spans the chat lane: {border}"
        );
    }

    #[test]
    fn a_narrow_chat_shrinks_the_card_to_the_available_width() {
        let app = AppContext::default();
        let width = rendered_width(&app, &plan(), 340.0);
        assert!(
            width <= 340.0,
            "the card respects the available width: {width}"
        );
        assert!(
            width > 150.0,
            "the card still uses the readable width it has: {width}"
        );
    }

    #[test]
    fn the_three_states_share_one_mark_alignment_with_bars_for_active() {
        let app = AppContext::default();
        let commands = card_commands(&app, &plan(), 760.0);
        let muted = app.theme.color(ColorToken::Muted);
        let accent = app.theme.color(ColorToken::Accent);

        let icons: Vec<(&str, f32, crate::color::ColorU)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, size, color, ..
                } => Some((name.as_str(), *size, *color)),
                _ => None,
            })
            .collect();
        assert!(
            icons.iter().any(|(name, size, color)| *name == "check"
                && (*size - 8.0).abs() < f32::EPSILON
                && *color == muted),
            "done is a muted check inside its circle: {icons:?}"
        );
        assert!(
            !icons.iter().any(|(name, ..)| *name == "status-running"),
            "active is the checklist progress mark, not a spinner: {icons:?}"
        );

        // Done, active and pending all share the same 15 pt stroke box, so the
        // text never shifts between states.
        let circles: Vec<(crate::color::ColorU, f32, f32)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    color,
                    width,
                    corner_radius,
                } if (rect.width() - 15.0).abs() < 0.1 && (rect.height() - 15.0).abs() < 0.1 => {
                    Some((*color, *width, *corner_radius))
                }
                _ => None,
            })
            .collect();
        assert_eq!(circles.len(), 3, "one circle per step state");
        assert_eq!(
            circles.iter().filter(|(color, ..)| *color == muted).count(),
            2,
            "the done and pending rings are muted grey: {circles:?}"
        );
        assert_eq!(
            circles
                .iter()
                .filter(|(color, ..)| *color == accent)
                .count(),
            1,
            "only the active ring carries the accent: {circles:?}"
        );
        assert!(
            circles
                .iter()
                .all(|(_, width, radius)| (*width - 1.0).abs() < f32::EPSILON
                    && (*radius - 7.5).abs() < f32::EPSILON),
            "all three rings use the same 1 pt/7.5 pt circle: {circles:?}"
        );

        let bars: Vec<(crate::geometry::RectF, crate::color::ColorU)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } => Some((*rect, *color)),
                _ => None,
            })
            .collect();
        assert_eq!(bars.len(), 2, "the active mark is two vertical bars");
        assert!(
            bars.iter()
                .all(|(rect, color)| (rect.width() - 2.0).abs() < f32::EPSILON
                    && (rect.height() - 6.0).abs() < f32::EPSILON
                    && *color == accent),
            "the bars are the accent-coloured 2x6 marks: {bars:?}"
        );
    }

    fn rendered_width(app: &AppContext, plan: &ChatPlan, width: f32) -> f32 {
        let mut card = build_plan_rows(plan, app);
        let constraint = crate::elements::SizeConstraint::loose(vec2f(width, 600.0));
        let mut layout_ctx = crate::elements::LayoutContext::default();
        card.layout(constraint, &mut layout_ctx, app).x
    }

    #[test]
    fn a_plan_with_no_steps_is_not_a_plan() {
        assert!(ChatPlan::from_arguments("x", r#"{"plan":[]}"#).is_none());
    }
}
