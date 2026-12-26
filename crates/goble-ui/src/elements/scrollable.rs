use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use crate::elements::{
    AppContext, Axis, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
    Vector2FExt,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::theme::ColorToken;

/// How close to the end of the content counts as "at the end" when deciding
/// whether a following region keeps following.
const END_EPSILON: f32 = 0.5;

/// How fast a following region glides (points per second) before the glide's
/// duration is clamped. A jump of a few hundred points — a streamed answer —
/// takes its own time; a jump of the whole transcript is not allowed to take
/// longer than [`FOLLOW_EASE_MAX`].
const FOLLOW_EASE_SPEED: f32 = 3000.0;
/// The shortest and longest a follow glide runs. The floor keeps a small delta
/// visible as motion rather than as a step; the ceiling keeps a jump of
/// thousands of points from reading as a scroll.
const FOLLOW_EASE_MIN: f32 = 0.07;
const FOLLOW_EASE_MAX: f32 = 0.2;
/// How long a glide may sit with no frame before it counts as over. The frame
/// clock asks after a glide every frame, and a region that stopped being laid
/// out — its pane switched to another view — must not hold the clock at the
/// active rate forever.
const GLIDE_STALL: f32 = 1.0;

/// The time constant a smooth region's offset chases a wheel's target with.
/// A trackpad already sends small, dense deltas, so it needs only enough lag
/// to absorb a dropped frame; a wheel notch arrives as one 20-point step and
/// needs the longer constant to read as motion instead of a jump.
const SMOOTH_TAU_PRECISE: f32 = 0.03;
const SMOOTH_TAU_LINE: f32 = 0.06;
/// How close to the target counts as arrived, in points. A fraction of a
/// pixel: the glide snaps there so it can end instead of chasing forever.
const SMOOTH_SETTLE: f32 = 0.25;
/// The longest step a smooth glides takes from one frame's clock, so a frame
/// that arrives late does not carry a visible jump.
const SMOOTH_MAX_STEP: f32 = 0.05;

/// A user scroll in flight: the offset the wheel is headed for and the time
/// constant the painted offset chases it with. Wheel notches arrive in steps;
/// easing the offset between them is what reads as a smooth scroll.
#[derive(Clone, Copy, Debug)]
struct ScrollEase {
    target: f32,
    tau: f32,
}

/// A follow glide in flight: the painted offset travelling from `from` to `to`
/// over `duration` seconds, eased out so it settles rather than stops.
#[derive(Clone, Copy, Debug)]
struct FollowEase {
    from: f32,
    to: f32,
    elapsed: f32,
    duration: f32,
}

/// Scroll offset plus the layout metrics needed to clamp it.
///
/// The tree is rebuilt every frame, so the offset cannot live on the element:
/// the caller owns one of these per scroll region, hands it to [`Scrollable`]
/// and keeps it across frames. Without one the region does not scroll (and is
/// not clipped), which is what the plain layout wrapper call sites rely on.
///
/// While a following region is pinned, content that arrives moves `offset` to
/// the new end at once — that is what the callers and the tests that hold a
/// scrollback position read — and the offset the region *paints* at chases it
/// with an ease ([`ScrollState::painted_offset`]), so a large arrival glides
/// into place instead of teleporting the transcript.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollState {
    offset: f32,
    content: f32,
    viewport: f32,
    /// Whether this region tails its content at all. Only
    /// [`ScrollState::following`] turns it on, so a plain scroller (the sidebar,
    /// the settings pane) never moves on its own.
    follow: bool,
    /// Whether the region is currently at the end of its content.
    pinned: bool,
    /// The offset the last paint used: `offset` chased by the follow ease.
    /// Equal to `offset` whenever no glide is in flight.
    painted: f32,
    /// The glide in flight, while a pinned region travels to newly arrived
    /// content.
    ease: Option<FollowEase>,
    /// Whether wheel movement eases towards its target instead of landing in
    /// the step the event carried. Opt-in: a transcript tail and a plain list
    /// keep the wheel's own immediacy, and a review pane asks for it so its
    /// wheel steps read as one motion.
    smooth: bool,
    /// The user's scroll in flight, while the offset chases the wheel's
    /// target. Never set on a following region, whose own glide owns the
    /// paint.
    scroll_ease: Option<ScrollEase>,
    /// Whether the region has been laid out at least once. A region that opens
    /// on content it has never measured (a pane mounting a long transcript)
    /// starts at the end instead of gliding there from the top.
    laid_out: bool,
    /// When this region was last laid out. The glide is driven by the frames
    /// that lay the region out, and the frame interval is only known here.
    last_layout: Option<Instant>,
    /// The viewport the region last painted through, in window coordinates.
    /// A long element inside it (a diff) reads this to skip the rows that are
    /// clipped away instead of drawing a command for each one.
    painted_viewport: Option<RectF>,
    /// The content height at the moment a page was prepended. The next layout
    /// adds the growth to a scrolled-away offset, which is what keeps the row
    /// the reader was on still under the pointer (no jump when older messages
    /// arrive above).
    pending_prepend: Option<f32>,
    /// A jump target applied after the next layout measures the content, so a
    /// caller can open a file at a line before the viewport has a scroll range.
    pending_offset: Option<f32>,
}

impl ScrollState {
    /// A state that opens at the end of its content and follows the content as
    /// it grows — a transcript tailing a stream. Scrolling away from the end
    /// suspends following; scrolling back to the end resumes it.
    pub fn following() -> Self {
        Self {
            follow: true,
            pinned: true,
            ..Self::default()
        }
    }

    /// A state whose wheel movement eases into place instead of landing in
    /// the event's own step. A long, dense document — the diff review — reads
    /// as one motion this way; a transcript keeps [`ScrollState::following`]
    /// and its own glide.
    pub fn smooth() -> Self {
        Self {
            smooth: true,
            ..Self::default()
        }
    }

    /// Whether this region's wheel eases towards its target. A following
    /// region never does: its own glide owns the paint.
    pub fn is_smooth(&self) -> bool {
        self.smooth && !self.follow
    }

    /// Current offset in points along the scroll axis.
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// The viewport this region last painted through, in window coordinates.
    /// `None` before its first paint, when a child has no window to clip to.
    pub fn painted_viewport(&self) -> Option<RectF> {
        self.painted_viewport
    }

    /// The offset to paint at this frame: the pin target chased by the follow
    /// ease, so content that arrives while following is glided to instead of
    /// teleported to. Equal to [`ScrollState::offset`] whenever no glide is in
    /// flight, and never past it: the glide reaches the end and stops there.
    pub fn painted_offset(&self) -> f32 {
        self.painted
    }

    /// Whether a glide — a following region's or the wheel's own eased
    /// movement — is still in flight. The frame clock reads this to keep
    /// running at the active rate while the content is moving
    /// (`Element::wants_animation`); at the idle rate a glide would advance in
    /// 250ms steps and read as jank.
    pub fn is_animating(&self) -> bool {
        let Some(duration) = self
            .ease
            .map(|ease| ease.duration)
            .or_else(|| self.scroll_ease.map(|_| 0.5))
        else {
            return false;
        };
        // A glide is driven by the frames that lay its region out, so one that
        // has had no frame for longer than it could possibly take is over: a
        // state nobody advances cannot hold the frame clock open.
        let since_last_frame = self
            .last_layout
            .map(|last| (Instant::now() - last).as_secs_f32())
            .unwrap_or(f32::INFINITY);
        since_last_frame <= duration + GLIDE_STALL
    }

    /// Advance a glide by `dt` seconds. Frames drive this — the platform runs
    /// at 16ms while anything is animating — so both kinds of glide are
    /// time-based and settle however fast the frames come.
    pub fn advance(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        if let Some(ease) = self.ease.as_mut() {
            ease.elapsed += dt;
            let progress = (ease.elapsed / ease.duration).clamp(0.0, 1.0);
            // Ease-out cubic: quick off the mark and settling at the end,
            // monotone over [0, 1], so the glide never passes the end it is
            // aimed at.
            let travelled = 1.0 - (1.0 - progress).powi(3);
            self.painted = ease.from + (ease.to - ease.from) * travelled;
            if progress >= 1.0 {
                self.painted = ease.to;
                self.ease = None;
            }
            return;
        }
        // A wheel's target is chased exponentially: continuous notches extend
        // the target, and the offset keeps closing the gap without ever
        // restarting a curve. It is frame-rate independent, which is what
        // makes it read the same on a 60Hz and a 120Hz display.
        let Some(ease) = self.scroll_ease else {
            return;
        };
        let dt = dt.min(SMOOTH_MAX_STEP);
        let travelled = 1.0 - (-dt / ease.tau).exp();
        let next = self.painted + (ease.target - self.painted) * travelled;
        if (ease.target - next).abs() <= SMOOTH_SETTLE {
            self.painted = ease.target;
            self.scroll_ease = None;
        } else {
            self.painted = next;
        }
        self.offset = self.painted;
    }

    /// Advance the glide to the frame's own clock, using the time since this
    /// region was last laid out.
    pub(crate) fn tick_at(&mut self, now: Instant) {
        let dt = self
            .last_layout
            .map(|last| (now - last).as_secs_f32())
            .unwrap_or(0.0);
        self.last_layout = Some(now);
        self.advance(dt);
    }

    /// Aim the glide at `target`, keeping the one already in flight when it is
    /// already going there. Re-aiming every frame would restart the curve and
    /// leave the end of a long jump creeping towards its target instead of
    /// arriving.
    fn aim_follow(&mut self, target: f32) {
        if self.ease.as_ref().is_some_and(|ease| ease.to == target) {
            return;
        }
        let distance = (target - self.painted).abs();
        let duration = (distance / FOLLOW_EASE_SPEED).clamp(FOLLOW_EASE_MIN, FOLLOW_EASE_MAX);
        self.ease = Some(FollowEase {
            from: self.painted,
            to: target,
            elapsed: 0.0,
            duration,
        });
    }

    /// How far the content can scroll before it runs out of viewport.
    pub fn max_offset(&self) -> f32 {
        (self.content - self.viewport).max(0.0)
    }

    /// How much room the region had at its last layout, along the scroll axis.
    ///
    /// A caller that draws only what fits — a file view standing the rest of a
    /// long body in as spacers — reads the room it has here, since the layout
    /// that measures it happens after the tree is built. Zero until the region
    /// has been laid out once.
    pub fn viewport(&self) -> f32 {
        self.viewport
    }

    /// Whether the region is currently pinned to the end of its content (a
    /// transcript in follow-the-stream mode).
    pub fn is_pinned(&self) -> bool {
        self.pinned
    }

    /// Scroll by `delta` points (positive scrolls the content up/left), clamped
    /// to the content extent. On a following region, leaving the end suspends
    /// following and reaching the end resumes it.
    pub fn scroll_by(&mut self, delta: f32) {
        let max = self.max_offset();
        self.offset = (self.offset + delta).clamp(0.0, max);
        // A wheel is the user's own hand: it lands where it lands, with no
        // glide in the way.
        self.painted = self.offset;
        self.ease = None;
        self.scroll_ease = None;
        self.pending_offset = None;
        if self.follow {
            self.pinned = self.offset >= max - END_EPSILON;
        }
    }

    /// Scroll by `delta` towards a target the offset eases into, for a smooth
    /// region. Consecutive notches extend one target instead of restarting the
    /// ease, so a fast wheel or a dense trackpad stream reads as a single
    /// movement. A region that is not smooth, or is following its content,
    /// lands immediately through [`ScrollState::scroll_by`].
    pub fn scroll_by_smooth(&mut self, delta: f32, precise: bool) {
        if !self.is_smooth() {
            self.scroll_by(delta);
            return;
        }
        self.pending_offset = None;
        let max = self.max_offset();
        let target = match self.scroll_ease {
            Some(ease) => ease.target,
            None => self.offset,
        };
        let target = (target + delta).clamp(0.0, max);
        if (target - self.painted).abs() <= SMOOTH_SETTLE {
            // The wheel has nowhere to go: land there and run no frames for it.
            self.offset = target;
            self.painted = target;
            self.scroll_ease = None;
            return;
        }
        self.scroll_ease = Some(ScrollEase {
            target,
            tau: if precise {
                SMOOTH_TAU_PRECISE
            } else {
                SMOOTH_TAU_LINE
            },
        });
        // The wheel is activity: the region may not have been laid out for
        // longer than a glide could survive, and [`Self::is_animating`] would
        // then say there is nothing to run, leaving this glide with no frames
        // until the idle heartbeat. The next layout measures its step from
        // here.
        self.last_layout = Some(Instant::now());
    }

    /// Record that older content is about to be prepended. The next layout
    /// shifts a reader's offset by the height that arrived above, so the rows
    /// already on screen stay exactly where the reader left them. A tail
    /// follower stays pinned to the new end instead of being moved.
    pub fn begin_prepend(&mut self) {
        self.pending_prepend = Some(self.content);
    }

    /// The reading position as a conversation's memory stores it: the offset
    /// and whether the reader was following the tail. A following region is
    /// restored to the tail; a reader who had scrolled away keeps their offset.
    pub fn position(&self) -> (f32, bool) {
        (self.offset, self.pinned)
    }

    /// Restore a remembered position before the next layout. The next layout
    /// clamps it to the content it measures, so a conversation that shrank
    /// never leaves the viewport past its end.
    pub fn restore_position(&mut self, offset: f32, pinned: bool) {
        self.follow = true;
        self.pinned = pinned;
        self.offset = offset.max(0.0);
        self.painted = self.offset;
        self.ease = None;
        self.scroll_ease = None;
        self.pending_offset = None;
        self.laid_out = false;
    }

    /// Whether a prepend is waiting for the next layout to measure it. Test
    /// observability for the anchor contract; not read by the app.
    pub fn prepend_pending(&self) -> bool {
        self.pending_prepend.is_some()
    }

    /// Jump to `offset` as soon as the content is measured, clamped to the
    /// real scroll range at that layout. A caller that opens a file at a
    /// mentioned line sets this before the file view has laid out its body, so
    /// the first measured layout still lands on the line instead of clamping to
    /// the not-yet-known maximum of zero.
    pub fn scroll_to(&mut self, offset: f32) {
        let offset = if offset.is_finite() {
            offset.max(0.0)
        } else {
            0.0
        };
        self.offset = offset;
        self.painted = offset;
        self.ease = None;
        self.scroll_ease = None;
        self.pinned = false;
        self.pending_offset = Some(offset);
    }

    /// Return to the top/left of the content (a following region stops
    /// following, since the user asked for the start).
    pub fn reset(&mut self) {
        self.offset = 0.0;
        self.painted = 0.0;
        self.ease = None;
        self.scroll_ease = None;
        self.pinned = false;
        self.pending_offset = None;
    }

    /// Record what the last layout measured and re-clamp the offset. A pinned
    /// region moves to the new end, so content that grows while the user is at
    /// the bottom is followed instead of pushing the bottom off screen; the
    /// offset it *paints* at glides there over a short glide, except on the
    /// region's first layout, which opens at the end it was pinned to.
    fn set_metrics(&mut self, content: f32, viewport: f32) {
        self.content = content;
        self.viewport = viewport;
        let max = self.max_offset();
        // Older rows arrived above a reader who is not following the tail:
        // add only the height they introduced, so the anchor row stays put.
        // A pinned reader is handled by the follow branch below.
        if let Some(before) = self.pending_prepend.take() {
            if !self.pinned {
                let grew = (content - before).max(0.0);
                if grew > 0.0 {
                    self.offset = (self.offset + grew).clamp(0.0, max);
                    self.painted = self.offset;
                    self.ease = None;
                    self.scroll_ease = None;
                }
            }
        }
        if let Some(target) = self.pending_offset.take() {
            self.offset = target.clamp(0.0, max);
            self.painted = self.offset;
            self.ease = None;
            self.scroll_ease = None;
            self.laid_out = true;
            return;
        }
        if self.pinned {
            // Following owns the paint while it is pinned; a wheel ease would
            // fight its glide, and a scroll away from the end already clears
            // the pin.
            self.scroll_ease = None;
            if self.laid_out && (max - self.painted).abs() > END_EPSILON {
                self.aim_follow(max);
            } else {
                self.painted = max;
                self.ease = None;
            }
            self.offset = max;
        } else {
            self.painted = self.painted.clamp(0.0, max);
            if let Some(ease) = self.scroll_ease.as_mut() {
                // The content shrank under a glide: aim no further than its
                // new end, and let the next frame travel there.
                ease.target = ease.target.clamp(0.0, max);
                self.offset = self.painted;
            } else {
                self.offset = self.offset.clamp(0.0, max);
                self.painted = self.offset;
                self.ease = None;
            }
        }
        self.laid_out = true;
    }
}

/// A scrollable region.
///
/// The child is laid out with unbounded space along the scroll axis and the
/// viewport itself fills the available space on that axis. With a
/// [`ScrollState`] attached the child is painted shifted by the offset and
/// clipped to the viewport, and wheel deltas over the viewport move it.
pub struct Scrollable {
    child: Box<dyn Element>,
    axis: Axis,
    state: Option<Rc<RefCell<ScrollState>>>,
    /// Whether content shorter than the viewport is flushed to the end of it
    /// instead of being drawn from the start. A shell's newest section and a
    /// transcript's newest message hug the input above them (warp-new), so a
    /// short conversation reads as content ending at the input rather than as
    /// content floating at the top of the pane.
    bottom_anchor: bool,
    /// Whether the viewport shrinks to the content along the scroll axis
    /// instead of filling the constraint (see
    /// [`Scrollable::with_fit_content`]).
    fit_content: bool,
    /// Whether the viewport draws its own scrollbar track and thumb when the
    /// content overflows. Off by default: the transcript's own rail is the
    /// scrollbar for the long regions, and a nested body keeps the quiet,
    /// chrome-free look. A horizontally scrolling table turns it on so the one
    /// place it scrolls is visible.
    scrollbar: bool,
    /// Called after the wheel moved this region, with the new offset and the
    /// maximum offset. A transcript uses it to notice the reader reaching the
    /// top edge; the app debounces what the callback asks for.
    on_scroll: Option<Rc<RefCell<dyn FnMut(f32, f32)>>>,
    /// Whether content that runs past an edge fades into the background there.
    /// The left fade appears only once the region is scrolled off the start;
    /// the right fade only while content remains past the end.
    edge_fades: bool,
    /// The child's size from the last layout, which is what the flush above is
    /// measured against.
    content: Vector2F,
    /// Whether the pointer was over the viewport at the last paint. Wheel
    /// events carry no position, and the element instance survives from the
    /// paint to the event that follows it.
    pointer_over: bool,
    /// The pointer's last position, from the moves this region was told about.
    /// The last *paint* only knows where the pointer was when it painted, which
    /// can be a move behind: a wheel that arrives after the pointer moved into
    /// the region but before the next frame would otherwise be dropped.
    cursor: Option<Vector2F>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Scrollable {
    pub fn new(child: Box<dyn Element>, axis: Axis) -> Self {
        Self {
            child,
            axis,
            state: None,
            bottom_anchor: false,
            fit_content: false,
            scrollbar: false,
            edge_fades: false,
            on_scroll: None,
            content: Vector2F::zero(),
            pointer_over: false,
            cursor: None,
            size: None,
            origin: None,
        }
    }

    /// Attach the caller-owned scroll state, turning this into a real scrolling
    /// viewport (offset + clip + wheel).
    pub fn with_state(mut self, state: Rc<RefCell<ScrollState>>) -> Self {
        self.state = Some(state);
        self
    }

    /// Flush content shorter than the viewport to the end of it. Only a region
    /// with a state has a viewport to flush against; without one this is inert.
    pub fn with_bottom_anchor(mut self, anchored: bool) -> Self {
        self.bottom_anchor = anchored;
        self
    }

    /// Observe wheel movement with the region's new offset and maximum. The
    /// callback is fired after the offset is clamped, so it can never ask for a
    /// page before the reader has actually reached the top.
    pub fn with_on_scroll(mut self, callback: Rc<RefCell<dyn FnMut(f32, f32)>>) -> Self {
        self.on_scroll = Some(callback);
        self
    }

    /// Shrink the viewport along the scroll axis to the content instead of
    /// filling the constraint. A region that shows a surface which grows with
    /// what it holds — the composer's approval body — keeps its own height up to
    /// the cap the constraint gives and scrolls past it, rather than spending
    /// the whole cap on a two-line command. Off by default: a transcript or a
    /// list fills the space it is given.
    pub fn with_fit_content(mut self, fit: bool) -> Self {
        self.fit_content = fit;
        self
    }

    /// Draw the viewport's own scrollbar track and thumb while the content
    /// overflows along the scroll axis.
    pub fn with_scrollbar(mut self, show: bool) -> Self {
        self.scrollbar = show;
        self
    }

    /// Fade content out at the edges that still hold more of it: the left edge
    /// once the region is scrolled off its start, the right edge while content
    /// remains past its end.
    pub fn with_edge_fades(mut self, show: bool) -> Self {
        self.edge_fades = show;
        self
    }

    pub fn axis(&self) -> Axis {
        self.axis
    }

    fn viewport(&self) -> Vector2F {
        self.size.unwrap_or_else(Vector2F::zero)
    }

    /// The viewport's bounds at the last paint. Hit-testing outside the paint
    /// pass (a wheel) reads the same rect the paint clipped to.
    fn viewport_rect(&self) -> RectF {
        let origin = self
            .origin
            .map(|point| point.xy())
            .unwrap_or_else(Vector2F::zero);
        let viewport = self.viewport();
        rectf(origin.x, origin.y, viewport.x, viewport.y)
    }

    /// Whether the pointer is over this region: the position of the last move
    /// it saw, or the last paint's own reading when it has seen none.
    fn pointer_over(&self) -> bool {
        match self.cursor {
            Some(cursor) => crate::elements::interactive::contains(self.viewport_rect(), cursor),
            None => self.pointer_over,
        }
    }
}

impl Element for Scrollable {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let child_size = match self.axis {
            Axis::Vertical => self.child.layout(
                SizeConstraint::new(vec2f(0.0, 0.0), vec2f(constraint.max.x, f32::INFINITY)),
                ctx,
                app,
            ),
            Axis::Horizontal => self.child.layout(
                SizeConstraint::new(vec2f(0.0, 0.0), vec2f(f32::INFINITY, constraint.max.y)),
                ctx,
                app,
            ),
        };
        let viewport = match self.axis {
            Axis::Vertical => {
                if constraint.max.y.is_finite() {
                    let height = if self.fit_content {
                        child_size.y.min(constraint.max.y)
                    } else {
                        constraint.max.y
                    };
                    vec2f(
                        child_size.x.min(constraint.max.x).max(constraint.min.x),
                        height.max(constraint.min.y),
                    )
                } else {
                    child_size
                }
            }
            Axis::Horizontal => {
                if constraint.max.x.is_finite() {
                    vec2f(
                        constraint.max.x,
                        child_size.y.min(constraint.max.y).max(constraint.min.y),
                    )
                } else {
                    child_size
                }
            }
        };
        if let Some(state) = self.state.as_ref() {
            let mut state = state.borrow_mut();
            state.set_metrics(child_size.along(self.axis), viewport.along(self.axis));
            // The glide a pinned region just started (or is in the middle of) is
            // frame-driven: the frame that measures the content is the one that
            // advances it, by the time that actually elapsed.
            state.tick_at(Instant::now());
        }
        self.content = child_size;
        self.size = Some(viewport);
        viewport
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if self.state.is_none() {
            // Plain layout wrapper: no viewport to clip to or scroll.
            self.child.paint(origin, ctx, app);
            return;
        }
        let viewport = self.viewport();
        let viewport_rect = rectf(origin.x, origin.y, viewport.x, viewport.y);
        self.pointer_over = ctx.hovered(viewport_rect);
        let offset = self
            .state
            .as_ref()
            .map(|state| {
                let mut state = state.borrow_mut();
                state.painted_viewport = Some(viewport_rect);
                state.painted_offset()
            })
            .unwrap_or(0.0);
        // Content shorter than the viewport is flushed to its end: no offset
        // can express that (the scroll range is zero), so the child is painted
        // pushed down instead. Hit-testing follows the paint.
        let slack = if self.bottom_anchor {
            (viewport.along(self.axis) - self.content.along(self.axis)).max(0.0)
        } else {
            0.0
        };
        let child_origin = match self.axis {
            Axis::Vertical => vec2f(origin.x, origin.y - offset + slack),
            Axis::Horizontal => vec2f(origin.x - offset + slack, origin.y),
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.clip_rect(viewport_rect);
        }
        self.child.paint(child_origin, ctx, app);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }
        let (max_offset, content) = self
            .state
            .as_ref()
            .map(|state| {
                let state = state.borrow();
                (state.max_offset(), state.content)
            })
            .unwrap_or((0.0, 0.0));
        if max_offset <= 0.0 || viewport.along(self.axis) <= 0.0 {
            return;
        }
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let fade_width = 24.0f32.min(viewport.along(self.axis) / 2.0);
        if self.edge_fades {
            let fade_color = app.theme.color(ColorToken::Bg);
            if offset > 0.5 {
                let left = match self.axis {
                    Axis::Horizontal => rectf(origin.x, origin.y, fade_width, viewport.y),
                    Axis::Vertical => rectf(origin.x, origin.y, viewport.x, fade_width),
                };
                renderer.fill_rect_fade_left(left, fade_color, 0.0);
            }
            if offset < max_offset - END_EPSILON {
                let right = match self.axis {
                    Axis::Horizontal => rectf(
                        origin.x + viewport.x - fade_width,
                        origin.y,
                        fade_width,
                        viewport.y,
                    ),
                    Axis::Vertical => rectf(
                        origin.x,
                        origin.y + viewport.y - fade_width,
                        viewport.x,
                        fade_width,
                    ),
                };
                renderer.fill_rect_fade_right(right, fade_color, 0.0);
            }
        }
        if self.scrollbar {
            let track_color = app.theme.color(ColorToken::Border);
            let thumb_color = app.theme.color(ColorToken::Muted);
            let length = viewport.along(self.axis);
            let thickness = 3.0;
            let fraction = (length / content.max(1.0)).clamp(0.0, 1.0);
            let thumb_length = (length * fraction).max(24.0).min(length);
            let travel = (length - thumb_length).max(0.0);
            let start = (offset / max_offset).clamp(0.0, 1.0) * travel;
            match self.axis {
                Axis::Horizontal => {
                    let track_y = origin.y + viewport.y - thickness - 1.0;
                    renderer.fill_rounded_rect(
                        rectf(
                            origin.x + 2.0,
                            track_y,
                            (viewport.x - 4.0).max(0.0),
                            thickness,
                        ),
                        track_color,
                        1.5,
                    );
                    renderer.fill_rounded_rect(
                        rectf(origin.x + 2.0 + start, track_y, thumb_length, thickness),
                        thumb_color,
                        1.5,
                    );
                }
                Axis::Vertical => {
                    let track_x = origin.x + viewport.x - thickness - 1.0;
                    renderer.fill_rounded_rect(
                        rectf(
                            track_x,
                            origin.y + 2.0,
                            thickness,
                            (viewport.y - 4.0).max(0.0),
                        ),
                        track_color,
                        1.5,
                    );
                    renderer.fill_rounded_rect(
                        rectf(track_x, origin.y + 2.0 + start, thickness, thumb_length),
                        thumb_color,
                        1.5,
                    );
                }
            }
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
        if let DispatchedEvent::MouseMove { position } = event {
            // Wheel events carry no position, so the region hit-tests against
            // the last position it was told about rather than against where the
            // pointer was when the last paint ran.
            self.cursor = Some(*position);
        }
        if let DispatchedEvent::Scroll { delta, precise, .. } = event {
            let Some(state) = self.state.as_ref() else {
                return false;
            };
            if !self.pointer_over() {
                return false;
            }
            // A wheel with no travel along this region's axis belongs to a
            // nested region: a file stacked in the review list scrolls
            // sideways inside its own box while the list above it keeps the
            // vertical travel.
            if delta.along(self.axis) == 0.0 {
                return self.child.dispatch_event(event, ctx, app);
            }
            // A nested region under the pointer claims the wheel first. A
            // command body inside the transcript scrolls its own output without
            // moving the page, even though both regions contain the pointer.
            if self.child.dispatch_event(event, ctx, app) {
                return true;
            }
            // The wheel reports how far the *content* should move, and positive
            // is right/down (winit's own contract, and AppKit's
            // `scrollingDeltaY` underneath it): a positive delta pulls the
            // content down, which walks the viewport back towards the start, so
            // the offset falls. Negating here is what makes a two-finger swipe
            // up scroll the transcript down on macOS, and the same sign gives
            // macOS' natural scrolling and a wheel the same direction.
            let delta = match self.axis {
                Axis::Vertical => delta.y,
                Axis::Horizontal => delta.x,
            };
            let mut state = state.borrow_mut();
            let before = state.painted_offset();
            if state.is_smooth() {
                state.scroll_by_smooth(-delta, *precise);
            } else {
                state.scroll_by(-delta);
            }
            // A wheel at the end of the content is consumed but changes
            // nothing; saying so is what keeps the platform from painting a
            // frame that would look the same. A smooth glide earns frames
            // after the event too, so it asks for the next one even when this
            // frame's offset has not caught up yet.
            let moved = state.painted_offset() != before || state.is_animating();
            let (offset, max) = (state.offset(), state.max_offset());
            drop(state);
            if moved {
                app.note_scroll_move();
            }
            if moved {
                if let Some(callback) = &self.on_scroll {
                    (callback.borrow_mut())(offset, max);
                }
            }
            return true;
        }
        // Hit-testing already sees the offset: the child was painted at
        // `origin - offset`, and element bounds come from the paint pass.
        self.child.dispatch_event(event, ctx, app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{Empty, Flex, MainAxisSize, Text};
    use crate::geometry::vec2f;

    #[test]
    fn vertical_scrollable_fills_viewport_height() {
        let app = AppContext::default();
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 200.0)).finish(),
            Axis::Vertical,
        );
        let size = scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 300.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            size,
            vec2f(100.0, 300.0),
            "viewport should fill the scroll axis"
        );
    }

    #[test]
    fn scrollable_child_can_exceed_viewport() {
        let app = AppContext::default();
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 800.0)).finish(),
            Axis::Vertical,
        );
        let size = scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 300.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            size,
            vec2f(100.0, 300.0),
            "viewport stays bounded even when content is taller"
        );
    }

    #[test]
    fn attached_state_records_the_scrollable_range() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 800.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 300.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(state.borrow().max_offset(), 500.0, "800 of content in 300");

        state.borrow_mut().scroll_by(1000.0);
        assert_eq!(state.borrow().offset(), 500.0, "clamped to the content");
        state.borrow_mut().scroll_by(-1000.0);
        assert_eq!(state.borrow().offset(), 0.0, "clamped at the top");
    }

    /// A line jump set before the first layout is held until the content is
    /// measured, then lands on that line (clamped to the real range).
    #[test]
    fn scroll_to_before_layout_lands_on_the_target_line() {
        let app = AppContext::default();
        let state = Rc::new(std::cell::RefCell::new(ScrollState::default()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 800.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        state.borrow_mut().scroll_to(340.0);
        assert_eq!(state.borrow().offset(), 340.0);
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 300.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            state.borrow().offset(),
            340.0,
            "the first measured layout keeps the target inside the real 500pt range"
        );

        // A target past the measured range clamps to the end, not the start.
        let state = Rc::new(std::cell::RefCell::new(ScrollState::default()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 400.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        state.borrow_mut().scroll_to(900.0);
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(state.borrow().offset(), 300.0);
    }

    #[test]
    fn a_shrinking_viewport_re_clamps_the_offset() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 400.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        state.borrow_mut().scroll_by(1000.0);
        assert_eq!(state.borrow().offset(), 300.0);
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            state.borrow().offset(),
            0.0,
            "content now fits, so the offset resets"
        );
    }

    /// Lay out a fresh 100pt-tall region holding `content_height` of content,
    /// as the per-frame rebuild does, and record the metrics on `state`.
    fn layout_region(app: &AppContext, state: &Rc<RefCell<ScrollState>>, content_height: f32) {
        let mut scrollable = Scrollable::new(
            Empty::new()
                .with_size(vec2f(100.0, content_height))
                .finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            app,
        );
    }

    /// Short content in a bottom-anchored region is painted against the end of
    /// the viewport rather than against its start, and hit-testing follows it.
    #[test]
    fn a_bottom_anchored_region_flushes_short_content_to_the_end() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        let mut scrollable = Scrollable::new(
            Text::new("only a line").with_font_size(12.0).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state))
        .with_bottom_anchor(true);
        let size = scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size.y, 100.0, "the viewport fills the space it was given");

        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
        scrollable.paint(vec2f(0.0, 40.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|r| r.commands().to_vec())
            .unwrap_or_default();
        let line = commands
            .iter()
            .find_map(|command| match command {
                crate::render::RenderCommand::DrawText { text, origin, .. }
                    if text == "only a line" =>
                {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("the content is drawn");
        assert!(
            line > 100.0,
            "the content sits at the end of the 40..140 viewport, not its start: {line}"
        );
    }

    #[test]
    fn a_following_region_opens_at_the_end_of_its_content() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        layout_region(&app, &state, 400.0);
        assert_eq!(state.borrow().offset(), 300.0, "400 of content in 100");
        assert!(state.borrow().is_pinned());
        assert_eq!(
            state.borrow().painted_offset(),
            300.0,
            "a region that opens on content it has never measured starts at the end, without gliding there from the top"
        );
        assert!(!state.borrow().is_animating());
    }

    /// The frame rate's own step: the platform runs at 16ms while a scroll is
    /// animating.
    const FRAME: f32 = 0.016;

    /// Content that arrives while the region is following is glided to: the
    /// painted offset travels to the new end over a fraction of a second,
    /// monotonically, and stops exactly at the end.
    #[test]
    fn a_follow_glide_reaches_the_end_without_overshooting() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        layout_region(&app, &state, 400.0);

        // A long result lands in one `chat:updated`: 2600 points of it.
        layout_region(&app, &state, 3000.0);
        let end = state.borrow().max_offset();
        assert_eq!(end, 2900.0, "3000 of content in a 100 tall viewport");
        assert_eq!(
            state.borrow().offset(),
            2900.0,
            "the pin target is the new end at once"
        );
        assert!(
            state.borrow().is_animating(),
            "the paint has not teleported to the new end"
        );
        assert!(state.borrow().painted_offset() < end);

        let mut previous = state.borrow().painted_offset();
        let mut frames = 0;
        while state.borrow().is_animating() {
            state.borrow_mut().advance(FRAME);
            let painted = state.borrow().painted_offset();
            assert!(
                painted >= previous,
                "the glide only ever moves towards the end: {previous} then {painted}"
            );
            assert!(
                painted <= end,
                "the glide must not overshoot the end: {painted} past {end}"
            );
            previous = painted;
            frames += 1;
            assert!(
                frames < 32,
                "the glide settles within a fraction of a second, still at {painted} after {}ms",
                frames * 16
            );
        }
        assert_eq!(previous, end, "and it arrives exactly at the end");
    }

    /// A glide in flight yields to the user: the wheel lands where it is put,
    /// with no glide between the hand and the view.
    #[test]
    fn a_wheel_cancels_a_follow_glide() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        layout_region(&app, &state, 400.0);
        layout_region(&app, &state, 3000.0);
        assert!(state.borrow().is_animating());

        state.borrow_mut().scroll_by(-200.0);
        assert!(!state.borrow().is_animating(), "the glide is dropped");
        assert_eq!(state.borrow().offset(), 2700.0);
        assert_eq!(
            state.borrow().painted_offset(),
            2700.0,
            "the view follows the hand exactly"
        );

        layout_region(&app, &state, 3000.0);
        assert!(
            !state.borrow().is_animating(),
            "a held scrollback position does not glide"
        );
    }

    #[test]
    fn new_content_keeps_a_following_region_at_the_end() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        layout_region(&app, &state, 400.0);
        layout_region(&app, &state, 900.0);
        assert_eq!(
            state.borrow().offset(),
            800.0,
            "content that arrives while pinned is followed"
        );
    }

    #[test]
    fn scrolling_up_holds_the_position_against_new_content() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        layout_region(&app, &state, 400.0);
        state.borrow_mut().scroll_by(-200.0);
        assert_eq!(state.borrow().offset(), 100.0);
        assert!(!state.borrow().is_pinned(), "the user left the end");

        layout_region(&app, &state, 900.0);
        assert_eq!(
            state.borrow().offset(),
            100.0,
            "a scrollback position the user chose is held"
        );
    }

    #[test]
    fn scrolling_back_to_the_end_resumes_following() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        layout_region(&app, &state, 400.0);
        state.borrow_mut().scroll_by(-200.0);
        state.borrow_mut().scroll_by(10_000.0);
        assert!(state.borrow().is_pinned(), "back at the end re-pins");

        layout_region(&app, &state, 900.0);
        assert_eq!(state.borrow().offset(), 800.0, "following resumed");
    }

    #[test]
    fn a_plain_state_never_follows_growing_content() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        layout_region(&app, &state, 400.0);
        assert_eq!(
            state.borrow().offset(),
            0.0,
            "a plain region opens at the top"
        );
        state.borrow_mut().scroll_by(10_000.0);
        assert!(!state.borrow().is_pinned(), "a plain region never pins");
        layout_region(&app, &state, 900.0);
        assert_eq!(
            state.borrow().offset(),
            300.0,
            "growth does not move a plain region"
        );
    }

    #[test]
    fn wheel_over_the_viewport_scrolls_and_is_consumed() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 400.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(10.0, 10.0);
        scrollable.paint(vec2f(0.0, 0.0), &mut ctx, &app);

        // The delta is how far the *content* moves and positive is down
        // (winit's contract): pulling the content down walks back to the start,
        // so a positive delta leaves the region at the top, and a negative one
        // — the swipe that moves the content up — carries the offset down the
        // transcript.
        let mut wheel = |dy: f32| {
            let mut event_ctx = EventContext::default();
            scrollable.dispatch_event(
                &DispatchedEvent::scroll(vec2f(0.0, dy)),
                &mut event_ctx,
                &app,
            )
        };
        assert!(wheel(30.0), "wheel inside the viewport scrolls the region");
        assert_eq!(
            state.borrow().offset(),
            0.0,
            "a delta that pulls the content down keeps the region at its start"
        );
        assert!(wheel(-30.0));
        assert_eq!(
            state.borrow().offset(),
            30.0,
            "and one that moves the content up carries the offset down the transcript"
        );
    }

    /// A wheel that arrives after the pointer moved into the region but before
    /// the next frame must scroll it: the last paint saw the pointer elsewhere,
    /// and the move is what says where it is now.
    #[test]
    fn a_wheel_after_the_pointer_moved_in_scrolls_the_region() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::following()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 400.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        // The frame that painted ran with the pointer outside the transcript.
        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(500.0, 500.0);
        scrollable.paint(vec2f(0.0, 0.0), &mut ctx, &app);

        let mut event_ctx = EventContext::default();
        scrollable.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(10.0, 10.0),
            },
            &mut event_ctx,
            &app,
        );
        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, 30.0)),
            &mut event_ctx,
            &app,
        );
        assert!(
            consumed,
            "the pointer is over the transcript now, so the wheel scrolls it"
        );
        assert_eq!(
            state.borrow().offset(),
            270.0,
            "the wheel walked the transcript 30 points back from its end"
        );
        assert!(!state.borrow().is_pinned(), "and the user left the end");
    }

    /// A wheel that has nowhere to go is still the region's, but it moves
    /// nothing: it earns no frame, which is what keeps a flick into the end of
    /// a transcript from repainting a screen that would look the same.
    #[test]
    fn a_wheel_at_the_end_moves_nothing_and_earns_no_frame() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 400.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(10.0, 10.0);
        scrollable.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        state.borrow_mut().scroll_by(10_000.0);
        assert_eq!(state.borrow().offset(), 300.0, "at the end");

        let mut event_ctx = EventContext::default();
        let moves = app.scroll_moves();
        // A negative delta moves the content up, further down the transcript —
        // of which there is none.
        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -30.0)),
            &mut event_ctx,
            &app,
        );
        assert!(consumed, "the region still takes the wheel");
        assert_eq!(state.borrow().offset(), 300.0, "and nothing moved");
        assert_eq!(app.scroll_moves(), moves, "no frame is owed");

        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, 30.0)),
            &mut event_ctx,
            &app,
        );
        assert!(consumed);
        assert_eq!(state.borrow().offset(), 270.0);
        assert_eq!(app.scroll_moves(), moves + 1, "a real move earns a frame");
    }

    #[test]
    fn wheel_outside_the_viewport_is_ignored() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 400.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(&state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(500.0, 500.0);
        scrollable.paint(vec2f(0.0, 0.0), &mut ctx, &app);

        let mut event_ctx = EventContext::default();
        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -30.0)),
            &mut event_ctx,
            &app,
        );
        assert!(!consumed, "the pointer is not over this region");
        assert_eq!(state.borrow().offset(), 0.0);
    }

    /// Lay out a smooth region over 400 points of content in a 100 point
    /// viewport and paint it with the pointer inside, as a review pane does.
    fn smooth_region(app: &AppContext, state: &Rc<RefCell<ScrollState>>) -> Scrollable {
        let mut scrollable = Scrollable::new(
            Empty::new().with_size(vec2f(100.0, 400.0)).finish(),
            Axis::Vertical,
        )
        .with_state(Rc::clone(state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, 100.0)),
            &mut LayoutContext,
            app,
        );
        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(10.0, 10.0);
        scrollable.paint(vec2f(0.0, 0.0), &mut ctx, app);
        scrollable
    }

    /// A smooth region's wheel does not land in the event's own step: it aims
    /// the offset at the target, asks for the frames it runs on, and travels
    /// there over them without overshooting.
    #[test]
    fn a_smooth_wheel_glides_to_its_target_over_frames() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::smooth()));
        let mut scrollable = smooth_region(&app, &state);
        let moves = app.scroll_moves();

        let mut event_ctx = EventContext;
        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -40.0)),
            &mut event_ctx,
            &app,
        );
        assert!(consumed, "the wheel is the region's");
        assert_eq!(
            app.scroll_moves(),
            moves + 1,
            "the glide asks for the frame it runs on"
        );
        assert_eq!(
            state.borrow().offset(),
            0.0,
            "the offset eases towards the wheel, it does not land in the event"
        );
        assert!(state.borrow().is_animating());

        let mut previous = state.borrow().offset();
        let mut frames = 0;
        while state.borrow().is_animating() {
            state.borrow_mut().advance(FRAME);
            assert_eq!(
                state.borrow().offset(),
                state.borrow().painted_offset(),
                "the region paints where it says it is while it eases"
            );
            let offset = state.borrow().offset();
            assert!(
                offset >= previous,
                "the glide only moves towards the wheel: {previous} then {offset}"
            );
            assert!(offset <= 40.0, "and never past it: {offset}");
            previous = offset;
            frames += 1;
            assert!(frames < 64, "the glide settles, still at {offset}");
        }
        assert_eq!(previous, 40.0, "and arrives exactly at the wheel's target");
    }

    /// The first wheel after an idle spell still earns its frames: the glide
    /// starts on the event, not on the next heartbeat, even though the last
    /// layout is older than any glide would survive.
    #[test]
    fn a_smooth_wheel_after_idle_still_starts_its_frames() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::smooth()));
        let mut scrollable = smooth_region(&app, &state);
        state.borrow_mut().last_layout = Some(Instant::now() - std::time::Duration::from_secs(30));
        let moves = app.scroll_moves();

        let mut event_ctx = EventContext;
        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -40.0)),
            &mut event_ctx,
            &app,
        );
        assert!(consumed);
        assert!(
            state.borrow().is_animating(),
            "the wheel itself makes the glide current"
        );
        assert_eq!(
            app.scroll_moves(),
            moves + 1,
            "and the frame that carries it is requested"
        );
    }

    /// Two notches in quick succession extend one target: the second does not
    /// restart the first from where the eased offset happens to be.
    #[test]
    fn smooth_wheel_notches_extend_one_target() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::smooth()));
        let mut scrollable = smooth_region(&app, &state);
        let mut event_ctx = EventContext;
        for _ in 0..2 {
            let _ = scrollable.dispatch_event(
                &DispatchedEvent::scroll(vec2f(0.0, -20.0)),
                &mut event_ctx,
                &app,
            );
        }
        let mut frames = 0;
        while state.borrow().is_animating() {
            state.borrow_mut().advance(FRAME);
            frames += 1;
            assert!(frames < 64, "the glide settles");
        }
        assert_eq!(
            state.borrow().offset(),
            40.0,
            "both notches are travelled, not just the last one"
        );
    }

    /// The per-frame layout measures the region again; that must not snap a
    /// glide back to where it started or drop the target it is headed for.
    #[test]
    fn a_smooth_glide_survives_the_next_layout() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::smooth()));
        let mut scrollable = smooth_region(&app, &state);
        let mut event_ctx = EventContext;
        let _ = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -80.0)),
            &mut event_ctx,
            &app,
        );
        state.borrow_mut().advance(FRAME);
        let moved = state.borrow().offset();
        assert!(moved > 0.0);

        // The next frame rebuilds the same region over the same content. That
        // layout advances the glide by the time since the last frame, but it
        // must not snap it back to where it started or drop its target.
        let _ = smooth_region(&app, &state);
        assert!(
            state.borrow().offset() >= moved,
            "layout moves the glide forward from {moved}, not back to zero"
        );
        assert!(state.borrow().is_animating(), "the glide is still running");

        let mut frames = 0;
        while state.borrow().is_animating() {
            state.borrow_mut().advance(FRAME);
            frames += 1;
            assert!(frames < 64, "the glide settles");
        }
        assert_eq!(state.borrow().offset(), 80.0);
    }

    /// A smooth region whose wheel is already at the end earns no frame: the
    /// target does not move, so there is nothing to animate.
    #[test]
    fn a_smooth_wheel_at_the_end_earns_no_frame() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::smooth()));
        let mut scrollable = smooth_region(&app, &state);
        state.borrow_mut().scroll_by(10_000.0);
        assert_eq!(state.borrow().offset(), 300.0, "at the end");
        let moves = app.scroll_moves();

        let mut event_ctx = EventContext;
        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -30.0)),
            &mut event_ctx,
            &app,
        );
        assert!(consumed);
        assert_eq!(state.borrow().offset(), 300.0);
        assert_eq!(app.scroll_moves(), moves, "no frame is owed");
        assert!(!state.borrow().is_animating());
    }

    /// Programmatic scrolling keeps its exact, immediate contract: a caller
    /// that restores a saved position (or a test) is not made to wait on
    /// frames.
    #[test]
    fn a_programmatic_scroll_lands_immediately_in_a_smooth_region() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::smooth()));
        let _ = smooth_region(&app, &state);
        state.borrow_mut().scroll_by(120.0);
        assert_eq!(state.borrow().offset(), 120.0);
        assert_eq!(state.borrow().painted_offset(), 120.0);
        assert!(!state.borrow().is_animating());
    }

    /// Lay out a fresh vertical region whose child is a `MainAxisSize::Max`
    /// column, as the side panel's Overview body is. The scroll axis is
    /// unbounded while measuring the child, so the column must report the
    /// height it holds — not the (infinite) constraint it was measured in.
    fn max_column_region(
        app: &AppContext,
        state: &Rc<RefCell<ScrollState>>,
        content_height: f32,
        viewport_height: f32,
    ) -> Scrollable {
        let column = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_child(
                Empty::new()
                    .with_size(vec2f(100.0, content_height))
                    .finish(),
            )
            .finish();
        let mut scrollable = Scrollable::new(column, Axis::Vertical).with_state(Rc::clone(state));
        scrollable.layout(
            SizeConstraint::loose(vec2f(300.0, viewport_height)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(10.0, 10.0);
        scrollable.paint(vec2f(0.0, 0.0), &mut ctx, app);
        scrollable
    }

    /// The side panel's Overview body is a `Max` column inside its scroll
    /// viewport. The region must measure its content: an infinite content
    /// height would let the wheel run past the last row into blank space.
    #[test]
    fn a_max_column_measures_its_content_inside_a_scroll_region() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let _ = max_column_region(&app, &state, 400.0, 100.0);
        {
            let state = state.borrow();
            assert!(
                state.max_offset().is_finite(),
                "the content height is finite: max_offset={}",
                state.max_offset()
            );
            assert_eq!(
                state.max_offset(),
                300.0,
                "400 of content in a 100 tall viewport"
            );
        }
        assert_eq!(state.borrow().viewport(), 100.0);
    }

    /// When the panel content fits, the wheel is consumed but nothing moves:
    /// there is no blank space to reveal below the last row.
    #[test]
    fn a_fitting_max_column_does_not_scroll() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let mut scrollable = max_column_region(&app, &state, 60.0, 100.0);
        assert_eq!(state.borrow().max_offset(), 0.0);
        let moves = app.scroll_moves();

        let mut event_ctx = EventContext;
        let consumed = scrollable.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -240.0)),
            &mut event_ctx,
            &app,
        );
        assert!(consumed, "the wheel is still the panel's");
        assert_eq!(state.borrow().offset(), 0.0, "it does not move");
        assert_eq!(
            app.scroll_moves(),
            moves,
            "a wheel that cannot move owes no frame"
        );
    }

    /// Switching to shorter content or growing the viewport re-clamps the
    /// offset to the new content end instead of leaving blank space below it.
    #[test]
    fn shorter_content_re_clamps_the_offset_after_a_switch_or_resize() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ScrollState::default()));
        let _ = max_column_region(&app, &state, 400.0, 100.0);
        state.borrow_mut().scroll_by(10_000.0);
        assert_eq!(state.borrow().offset(), 300.0, "scrolled to the end");

        // The same viewport now shows a shorter tab's content.
        let _ = max_column_region(&app, &state, 150.0, 100.0);
        assert_eq!(
            state.borrow().offset(),
            50.0,
            "150 of content in a 100 tall viewport"
        );

        // And content that fits drops the offset back to the top.
        let _ = max_column_region(&app, &state, 50.0, 100.0);
        assert_eq!(state.borrow().offset(), 0.0, "nothing left to reveal");

        // A viewport resize re-clamps symmetrically.
        let _ = max_column_region(&app, &state, 400.0, 100.0);
        state.borrow_mut().scroll_by(10_000.0);
        assert_eq!(state.borrow().offset(), 300.0);
        let _ = max_column_region(&app, &state, 400.0, 500.0);
        assert_eq!(state.borrow().offset(), 0.0, "the taller viewport fits it");
    }
}
