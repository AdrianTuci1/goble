//! The shared status mark: the one real icon vocabulary the chat summary, its
//! running-work popover, the side panel's subagent strip and the Overview's
//! agent/task rows draw for the same state.
//!
//! The set is deliberately small and borrowed from the app's own artwork:
//!
//! - `seen` / `completed` — the muted grey eye inside a circle (never a green
//!   check or a filled dot);
//! - a running terminal task — the terminal frame with its live cursor; a
//!   finished one — the terminal frame with the finished check, a distinct
//!   glyph;
//! - a timer — the stopwatch glyph;
//! - a subagent — the robot bust; a paused child — the pause glyph;
//! - a failed run — the circled X;
//! - actively thinking — the shared [`RunningIndicator`](crate::elements::RunningIndicator)
//!   spinner ring, and the only mark that animates.
//!
//! Keeping the mark here means the four surfaces cannot drift: the same enum
//! maps to the same glyph in the transcript footer, the popover, the strip and
//! the menu.

use crate::color::ColorU;
use crate::elements::running_indicator::paint_spinner;
use crate::elements::{AppContext, Element, LayoutContext, PaintContext, Point, SizeConstraint};
use crate::geometry::{vec2f, Vector2F};
use crate::theme::ColorToken;

use super::SubAgentRowStatus;

/// The states the shared mark can paint. Every surface maps its own record to
/// this enum and draws the resulting element; no surface keeps a private glyph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusMarkKind {
    /// Actively thinking. The shared spinner ring, and the only animated mark.
    #[default]
    Thinking,
    /// A terminal command still running.
    TerminalRunning,
    /// A terminal command that has finished.
    TerminalFinished,
    /// A countdown or schedule.
    Timer,
    /// A live subagent.
    SubAgent,
    /// A paused child or suspended piece of work.
    Paused,
    /// Seen / completed work.
    Seen,
    /// A failed run.
    Failed,
}

impl StatusMarkKind {
    /// The canonical atlas glyph for a static mark. `Thinking` has no glyph:
    /// it paints the shared spinner element instead.
    pub fn icon(self) -> Option<&'static str> {
        match self {
            Self::Thinking => None,
            Self::TerminalRunning => Some("status-terminal-running"),
            Self::TerminalFinished => Some("status-terminal-finished"),
            Self::Timer => Some("timer"),
            Self::SubAgent => Some("robot"),
            Self::Paused => Some("pause"),
            Self::Seen => Some("status-eye"),
            Self::Failed => Some("circle-x"),
        }
    }

    /// The mark a live subagent record draws: a robot while it runs, the grey
    /// eye once it is seen/completed, the pause glyph when it is cancelled,
    /// and the circled X when it failed. A running child is never a spinner —
    /// only an actively-thinking turn is.
    pub fn for_subagent(status: SubAgentRowStatus) -> Self {
        match status {
            SubAgentRowStatus::Running => Self::SubAgent,
            SubAgentRowStatus::Completed => Self::Seen,
            SubAgentRowStatus::Cancelled => Self::Paused,
            SubAgentRowStatus::Failed => Self::Failed,
        }
    }

    /// The mark a terminal task record draws from its lifecycle.
    pub fn for_terminal(is_running: bool, failed: bool) -> Self {
        if failed {
            Self::Failed
        } else if is_running {
            Self::TerminalRunning
        } else {
            Self::TerminalFinished
        }
    }

    fn color(self, app: &AppContext) -> ColorU {
        match self {
            // The shared spinner keeps the accent the RunningIndicator uses in
            // the turn footer and the sidebar.
            Self::Thinking => app.theme.color(ColorToken::Accent),
            Self::Failed => app.theme.color(ColorToken::Error),
            // The grey eye, the terminal frames, the stopwatch, the robot and
            // the pause glyph are all quiet ink: state is the glyph, not a
            // colour band.
            _ => app.theme.color(ColorToken::Muted),
        }
    }
}

/// One status mark, laid out in a square slot. The mark is an element (not a
/// text glyph) so its box, baseline and colour are the same on every surface.
pub struct StatusMark {
    kind: StatusMarkKind,
    phase: f32,
    size: f32,
    /// A host-chosen ink (the scheduled-task row tints its stopwatch with the
    /// enabled/paused state). `None` keeps the mark's own quiet ink.
    color: Option<ColorToken>,
    layout_size: Option<Vector2F>,
    origin: Option<Point>,
}

impl StatusMark {
    /// The slot every mark occupies. Sixteen points is the Overview roster's
    /// own leading column and the popover row's mark box.
    pub const SIZE: f32 = 16.0;

    pub fn new(kind: StatusMarkKind) -> Self {
        Self {
            kind,
            phase: 0.0,
            size: Self::SIZE,
            color: None,
            layout_size: None,
            origin: None,
        }
    }

    /// The shared spinner phase. Only [`StatusMarkKind::Thinking`] paints an
    /// animation; a static mark ignores it.
    pub fn with_phase(mut self, phase: f32) -> Self {
        self.phase = phase;
        self
    }

    /// Override the square slot (the side-panel strip uses a smaller one).
    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Override the mark's ink for a host whose row carries its state in the
    /// mark's colour (a scheduled task's enabled/paused stopwatch).
    pub fn with_color_token(mut self, token: ColorToken) -> Self {
        self.color = Some(token);
        self
    }

    /// The mark for a subagent record.
    pub fn for_subagent(status: SubAgentRowStatus) -> Self {
        Self::new(StatusMarkKind::for_subagent(status))
    }

    pub fn kind(&self) -> StatusMarkKind {
        self.kind
    }

    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for StatusMark {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.size, self.size);
        self.layout_size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let color = self
            .color
            .map(|token| app.theme.color(token))
            .unwrap_or_else(|| self.kind.color(app));
        match self.kind.icon() {
            Some(icon) => renderer.draw_icon(origin, icon, self.size, color),
            None => paint_spinner(
                renderer,
                origin,
                vec2f(self.size, self.size),
                self.phase,
                color,
            ),
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.layout_size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2f;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    fn paint(kind: StatusMarkKind) -> (Vec<RenderCommand>, AppContext) {
        let app = AppContext::default();
        let mut mark = StatusMark::new(kind).with_phase(0.0).finish();
        let commands = render_element(&mut mark, vec2f(32.0, 32.0), &app);
        (commands, app)
    }

    fn icon(commands: &[RenderCommand]) -> Option<(&str, ColorU)> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon { name, color, .. } => Some((name.as_str(), *color)),
            _ => None,
        })
    }

    #[test]
    fn the_eye_is_the_seen_mark_not_a_dot_or_check() {
        let (commands, app) = paint(StatusMarkKind::Seen);
        let (name, color) = icon(&commands).expect("the seen mark draws its eye");
        assert_eq!(name, "status-eye");
        assert_eq!(
            color,
            app.theme.color(ColorToken::Muted),
            "seen is muted grey, not success green"
        );
        assert!(
            !commands.iter().any(
                |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == "check")
            ),
            "the seen mark is not a check"
        );
    }

    #[test]
    fn the_two_terminal_states_use_distinct_glyphs() {
        let (running, _) = paint(StatusMarkKind::TerminalRunning);
        let (finished, _) = paint(StatusMarkKind::TerminalFinished);
        let running = icon(&running).expect("running terminal draws a glyph").0;
        let finished = icon(&finished).expect("finished terminal draws a glyph").0;
        assert_eq!(running, "status-terminal-running");
        assert_eq!(finished, "status-terminal-finished");
        assert_ne!(running, finished, "the states are distinct glyphs");
    }

    #[test]
    fn timers_subagents_and_paused_use_the_real_icons() {
        for (kind, expected) in [
            (StatusMarkKind::Timer, "timer"),
            (StatusMarkKind::SubAgent, "robot"),
            (StatusMarkKind::Paused, "pause"),
            (StatusMarkKind::Failed, "circle-x"),
        ] {
            let (commands, _) = paint(kind);
            assert_eq!(
                icon(&commands).map(|(name, _)| name),
                Some(expected),
                "{kind:?} draws {expected:?}"
            );
        }
    }

    #[test]
    fn only_thinking_paints_the_shared_spinner_ring() {
        let (commands, app) = paint(StatusMarkKind::Thinking);
        assert!(
            icon(&commands).is_none(),
            "thinking has no static glyph: {commands:?}"
        );
        let track = commands
            .iter()
            .filter(
                |command| matches!(command, RenderCommand::FillRect { color, .. } if color.a == 64),
            )
            .count();
        let arc = commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::FillRect { color, .. } if color.a == 255))
            .count();
        assert!(
            track > 0 && arc > 0,
            "the same ring the footer draws: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if color.a == 255 && *color == app.theme.color(ColorToken::Accent)
            )),
            "the thinking arc keeps the RunningIndicator's accent"
        );
    }

    #[test]
    fn a_subagent_maps_to_robot_then_eye_pause_and_failure() {
        assert_eq!(
            StatusMarkKind::for_subagent(SubAgentRowStatus::Running),
            StatusMarkKind::SubAgent
        );
        assert_eq!(
            StatusMarkKind::for_subagent(SubAgentRowStatus::Completed),
            StatusMarkKind::Seen
        );
        assert_eq!(
            StatusMarkKind::for_subagent(SubAgentRowStatus::Cancelled),
            StatusMarkKind::Paused
        );
        assert_eq!(
            StatusMarkKind::for_subagent(SubAgentRowStatus::Failed),
            StatusMarkKind::Failed
        );
    }
}
