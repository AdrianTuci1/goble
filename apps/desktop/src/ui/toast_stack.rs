//! The bottom-right announcement/toast stack.
//!
//! Finished/failed turns (written into the global Inbox) and session-menu
//! notices share one surface: a bottom-right card anchored to the window's
//! bottom-right margin (over the composer when one is on screen, since toasts
//! are transient). One card sits fully visible; up to three additional live
//! cards form a compact centred stack peeking above it, each one
//! progressively smaller on the same centre axis as the front card. Hovering or focusing the
//! stack expands every card into a vertical list of full-size cards (oldest at
//! the top, newest at the bottom); leaving collapses it back. Each card is
//! natural-language text plus a close X only, tinted subtly by success/error.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use goble_ui::elements::{
    AppContext, Border, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element,
    EventContext, Expanded, Fill, Flex, HoverRow, Icon, LayoutContext, MainAxisSize, Padding,
    PaintContext, Point, SizeConstraint, Text, TopbarButton,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, PointF, RectF, Size2F, Vector2F};
use goble_ui::theme::ColorToken;

use super::snapshot::UiSnapshot;
use super::UiActions;
use crate::state::{InboxItem, InboxKind};

/// The card's preferred width, slightly narrower than the earlier 380pt card.
/// Narrow windows clamp it to leave the margins.
pub const TOAST_WIDTH: f32 = 340.0;
/// The room the stack keeps from the window's edges.
pub const TOAST_MARGIN_X: f32 = 16.0;
pub const TOAST_MARGIN_Y: f32 = 20.0;
/// The card casing's corner radius.
pub const TOAST_RADIUS: f32 = 12.0;
/// The vertical gap between cards in the expanded list.
pub const TOAST_GAP: f32 = 8.0;
/// How far each collapsed card behind the front one peeks upward. The shells
/// shrink symmetrically on the front card's centre axis and only step upward,
/// keeping the stack compact with equal left/right insets.
pub const STACK_DY: f32 = 8.0;
/// Maximum number of cards drawn in the collapsed stack: the front card plus
/// three receding shells. Older live cards beyond this cap are not drawn until
/// the stack expands into its full-size hover list.
pub const MAX_STACK_CARDS: usize = 4;
/// How much narrower/shorter each successive collapsed shell is: 94% / 88% /
/// 82% of the front card's width and height for the three shells behind it.
pub const STACK_SCALE_STEP: f32 = 0.06;

/// The scale factor for the collapsed shell `depth` places behind the front.
fn stack_scale(depth: usize) -> f32 {
    (1.0 - STACK_SCALE_STEP * depth as f32).clamp(0.0, 1.0)
}

/// The close X control's hit box and glyph size.
const CLOSE_SIZE: f32 = 22.0;
const CLOSE_GLYPH: f32 = 12.0;

/// The subtle tone a card's casing carries. Both tones stay close to the
/// neutral raised surface; the error/success colour only tints the fill/border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastTone {
    Success,
    Error,
}

impl ToastTone {
    fn token(self) -> ColorToken {
        match self {
            Self::Success => ColorToken::Success,
            Self::Error => ColorToken::Error,
        }
    }
}

/// Which live notification a card came from, and what its close action names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastCardKind {
    Announcement { item_id: String },
    Notice { seq: u64 },
}

/// One card as the frame snapshot hands it to the overlay.
#[derive(Clone, Debug)]
pub struct ToastCardModel {
    pub kind: ToastCardKind,
    pub message: String,
    pub tone: ToastTone,
    pub shown_at: Instant,
}

/// The natural-language sentence a finished/failed turn announces. The title
/// and detail are the event's own words; the generic "The turn completed."
/// detail adds nothing to a finished-turn sentence and is dropped.
pub fn announcement_message(item: &InboxItem) -> String {
    let title = item.title.trim();
    let detail = item.detail.trim();
    if detail.is_empty()
        || (matches!(item.kind, InboxKind::Done | InboxKind::Task)
            && detail.eq_ignore_ascii_case("The turn completed."))
    {
        title.to_string()
    } else if title.is_empty() {
        detail.to_string()
    } else {
        format!("{title} — {detail}")
    }
}

/// The subtle tone an inbox report's card uses.
pub fn announcement_tone(kind: InboxKind) -> ToastTone {
    match kind {
        InboxKind::Error | InboxKind::Agent => ToastTone::Error,
        _ => ToastTone::Success,
    }
}

/// The card casing's fill and border for a tone: the raised surface with a
/// small wash of the status colour, so success/error read subtly and neutrally.
fn card_colors(
    app: &AppContext,
    tone: ToastTone,
) -> (goble_ui::color::ColorU, goble_ui::color::ColorU) {
    let surface = app.theme.color(ColorToken::SurfaceRaised);
    let status = app.theme.color(tone.token());
    (surface.mix(&status, 0.04), surface.mix(&status, 0.26))
}

/// Build the bottom-right stack when at least one card is live.
pub fn build_toast_stack(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Option<Box<dyn Element>> {
    if state.toast_cards.is_empty() {
        return None;
    }
    let mut cards = Vec::with_capacity(state.toast_cards.len());
    for model in &state.toast_cards {
        let on_dismiss: Rc<RefCell<dyn FnMut()>> = match &model.kind {
            ToastCardKind::Announcement { item_id } => {
                let callback = actions.on_announcement_dismiss.clone();
                let id = item_id.clone();
                Rc::new(RefCell::new(move || {
                    (callback.borrow_mut())(id.clone());
                }))
            }
            ToastCardKind::Notice { .. } => {
                let callback = actions.on_toast_dismiss.clone();
                Rc::new(RefCell::new(move || {
                    (callback.borrow_mut())();
                }))
            }
        };
        let on_activate: Option<Rc<RefCell<dyn FnMut()>>> = match &model.kind {
            ToastCardKind::Announcement { item_id } => {
                let callback = actions.on_announcement_jump.clone();
                let id = item_id.clone();
                Some(Rc::new(RefCell::new(move || {
                    (callback.borrow_mut())(id.clone());
                })))
            }
            ToastCardKind::Notice { .. } => None,
        };
        cards.push(ToastCardElement {
            kind: model.kind.clone(),
            element: build_card(app, model, on_dismiss, on_activate),
        });
    }
    // The stack anchors to the window's bottom-right margin on every page,
    // so it sits low to the bottom edge (overlapping the composer when one is
    // on screen, which is acceptable for transient notices).
    Some(ToastStack::new(cards, state.toast_stack_focused.clone()).finish())
}

/// One natural-language card: wrapped body text and an X close button. No
/// icons, titles, metadata or extra actions.
fn build_card(
    app: &AppContext,
    model: &ToastCardModel,
    on_dismiss: Rc<RefCell<dyn FnMut()>>,
    on_activate: Option<Rc<RefCell<dyn FnMut()>>>,
) -> Box<dyn Element> {
    let close = TopbarButton::new(
        Icon::new("close")
            .with_size(CLOSE_GLYPH)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(CLOSE_SIZE)
    .with_corner_radius(6.0)
    .with_on_click(move || (on_dismiss.borrow_mut())())
    .finish();
    let body_text = Text::new(model.message.clone())
        .with_font_size(13.0)
        .with_line_height(1.35)
        .with_theme_color(ColorToken::Text, app)
        .finish();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(8.0)
        .with_child(Expanded::new(body_text).finish())
        .with_child(close)
        .finish();
    let padding = EdgeInsets::new(14.0, 15.0, 10.0, 15.0);
    let body: Box<dyn Element> = match on_activate {
        Some(activate) => HoverRow::new(row)
            .without_hover_band()
            .with_corner_radius(TOAST_RADIUS)
            .with_padding(padding)
            .with_on_click(move || (activate.borrow_mut())())
            .finish(),
        None => Padding::new(row, padding).finish(),
    };
    let (fill, border) = card_colors(app, model.tone);
    Container::new(ConstrainedBox::new(body).with_width(TOAST_WIDTH).finish())
        .with_background(Fill::Solid(fill))
        .with_border(Border::all(1.0).with_border_fill(border))
        .with_corner_radius(TOAST_RADIUS)
        .finish()
}

struct ToastCardElement {
    #[allow(dead_code)]
    kind: ToastCardKind,
    element: Box<dyn Element>,
}

/// The overlay element. Cards are kept oldest -> newest so the last one is the
/// front card at the bottom-right and the expanded list ends with the newest at
/// the bottom (it does not jump when the stack expands).
struct ToastStack {
    cards: Vec<ToastCardElement>,
    focused: Rc<RefCell<bool>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    expanded: bool,
    card_sizes: Vec<Vector2F>,
    expanded_rects: Vec<RectF>,
    front_rect: Option<RectF>,
    shells: Vec<RectF>,
    collapsed_hit: Option<RectF>,
    expanded_hit: Option<RectF>,
}

impl ToastStack {
    fn new(cards: Vec<ToastCardElement>, focused: Rc<RefCell<bool>>) -> Self {
        Self {
            cards,
            focused,
            size: None,
            origin: None,
            expanded: false,
            card_sizes: Vec::new(),
            expanded_rects: Vec::new(),
            front_rect: None,
            shells: Vec::new(),
            collapsed_hit: None,
            expanded_hit: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn pointer_inside(&self, position: Vector2F) -> bool {
        let hit = if self.expanded {
            self.expanded_hit
        } else {
            self.collapsed_hit
        };
        hit.is_some_and(|rect| point_in_rect(rect, position))
    }

    fn card_rect_at(&self, position: Vector2F) -> Option<usize> {
        if self.expanded {
            (0..self.expanded_rects.len())
                .rev()
                .find(|index| point_in_rect(self.expanded_rects[*index], position))
        } else {
            self.front_rect
                .filter(|rect| point_in_rect(*rect, position))
                .map(|_| self.cards.len().saturating_sub(1))
        }
    }
}

fn point_in_rect(rect: RectF, point: Vector2F) -> bool {
    point.x >= rect.min_x()
        && point.x <= rect.max_x()
        && point.y >= rect.min_y()
        && point.y <= rect.max_y()
}

fn union_rects(rects: &[RectF]) -> Option<RectF> {
    let first = *rects.first()?;
    let mut min_x = first.min_x();
    let mut min_y = first.min_y();
    let mut max_x = first.max_x();
    let mut max_y = first.max_y();
    for rect in &rects[1..] {
        min_x = min_x.min(rect.min_x());
        min_y = min_y.min(rect.min_y());
        max_x = max_x.max(rect.max_x());
        max_y = max_y.max(rect.max_y());
    }
    Some(RectF::new(
        PointF::new(min_x, min_y),
        Size2F::new((max_x - min_x).max(0.0), (max_y - min_y).max(0.0)),
    ))
}

impl Element for ToastStack {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        if self.cards.is_empty() {
            self.size = Some(Vector2F::zero());
            return Vector2F::zero();
        }
        let finite = constraint.max.x.is_finite() && constraint.max.y.is_finite();
        let (win_w, win_h) = if finite {
            (constraint.max.x, constraint.max.y)
        } else {
            (f32::INFINITY, f32::INFINITY)
        };
        let available_w = if win_w.is_finite() {
            (win_w - TOAST_MARGIN_X * 2.0).max(1.0)
        } else {
            TOAST_WIDTH
        };
        let card_width = TOAST_WIDTH.min(available_w);

        // Measure every card at the same clamped width; long text wraps inside
        // its own height rather than widening the stack.
        self.card_sizes.clear();
        for card in &mut self.cards {
            let card_constraint =
                SizeConstraint::new(vec2f(card_width, 0.0), vec2f(card_width, f32::INFINITY));
            let size = card.element.layout(card_constraint, ctx, app);
            self.card_sizes.push(vec2f(card_width, size.y));
        }

        let count = self.cards.len();
        let right = if win_w.is_finite() {
            win_w - TOAST_MARGIN_X
        } else {
            card_width + TOAST_MARGIN_X
        };
        let bottom = if win_h.is_finite() {
            win_h - TOAST_MARGIN_Y
        } else {
            self.card_sizes[count - 1].y + TOAST_MARGIN_Y
        };
        let front_x = (right - card_width).max(TOAST_MARGIN_X);
        let front_size = self.card_sizes[count - 1];
        let front_y = (bottom - front_size.y).max(0.0);
        let front_rect = RectF::new(
            PointF::new(front_x, front_y),
            Size2F::new(card_width, front_size.y),
        );
        self.front_rect = Some(front_rect);

        // Collapsed stack: at most four cards (front + three receding shells).
        // Each shell is progressively narrower and shorter than the one in
        // front of it, shares the front card's centre axis (equal left/right
        // insets), and peeks upward by a small step, so the stack stays compact
        // and recedes symmetrically above the front card.
        let depth_count = count
            .saturating_sub(1)
            .min(MAX_STACK_CARDS.saturating_sub(1));
        self.shells.clear();
        for depth in (1..=depth_count).rev() {
            let step = depth as f32;
            let scale = stack_scale(depth);
            let shell_w = card_width * scale;
            let shell_h = front_size.y * scale;
            let rect = RectF::new(
                PointF::new(
                    front_rect.min_x() + (card_width - shell_w) / 2.0,
                    front_rect.min_y() - STACK_DY * step,
                ),
                Size2F::new(shell_w, shell_h),
            );
            self.shells.push(rect);
        }
        let mut collapsed_rects = self.shells.clone();
        collapsed_rects.push(front_rect);
        self.collapsed_hit = union_rects(&collapsed_rects);

        // Expanded list: oldest at the top, newest at the bottom, newest card
        // keeping the same bottom-right rect it had in the collapsed stack.
        let gap = TOAST_GAP;
        let total_h = self.card_sizes.iter().map(|size| size.y).sum::<f32>()
            + gap * count.saturating_sub(1) as f32;
        let start_y = (bottom - total_h).max(TOAST_MARGIN_Y);
        let mut y = start_y;
        self.expanded_rects.clear();
        for size in &self.card_sizes {
            self.expanded_rects.push(RectF::new(
                PointF::new(right - card_width, y),
                Size2F::new(card_width, size.y),
            ));
            y += size.y + gap;
        }
        self.expanded_hit = union_rects(&self.expanded_rects);

        let pointer = app.pointer_position();
        let pointer_over = pointer.is_some_and(|position| self.pointer_inside(position));
        if pointer.is_some() && !pointer_over {
            // The pointer left the stack: leaving collapses it back even if a
            // card had been focused by a click.
            *self.focused.borrow_mut() = false;
        }
        self.expanded = pointer_over || *self.focused.borrow();
        let footprint_h = if self.expanded {
            total_h
        } else {
            front_size.y + STACK_DY * depth_count as f32
        };
        let size = vec2f(card_width, footprint_h);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        let count = self.cards.len();
        if count == 0 {
            return;
        }
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if self.expanded {
            for (index, card) in self.cards.iter_mut().enumerate() {
                let Some(rect) = self.expanded_rects.get(index) else {
                    continue;
                };
                card.element.paint(
                    vec2f(rect.min_x() + origin.x, rect.min_y() + origin.y),
                    ctx,
                    app,
                );
            }
            return;
        }
        // Paint the collapsed stack back to front, then the front card's
        // real content over it. Only the front card exposes its message, and
        // its children are the only ones hit-tested while collapsed.
        if let Some(renderer) = ctx.renderer.as_mut() {
            let base = app.theme.color(ColorToken::SurfaceRaised);
            let toward = app.theme.color(ColorToken::Bg);
            let border = app.theme.color(ColorToken::Border);
            let depth_total = self.shells.len() as f32;
            for (index, rect) in self.shells.iter().enumerate() {
                // `shells` was built backmost first.
                let depth = depth_total - index as f32;
                let fill = base.mix(&toward, (0.08 * depth).min(0.32));
                let shifted = RectF::new(
                    PointF::new(rect.min_x() + origin.x, rect.min_y() + origin.y),
                    Size2F::new(rect.width(), rect.height()),
                );
                renderer.fill_rounded_rect(shifted, fill, TOAST_RADIUS);
                renderer.stroke_rect(shifted, border, 1.0, TOAST_RADIUS);
            }
        }
        if let Some(front) = self.front_rect {
            if let Some(card) = self.cards.last_mut() {
                card.element.paint(
                    vec2f(front.min_x() + origin.x, front.min_y() + origin.y),
                    ctx,
                    app,
                );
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
        match event {
            DispatchedEvent::MouseMove { position } => {
                // Keep the app-level pointer in step for scripted dispatches too;
                // the platform already publishes it on real cursor moves.
                app.set_pointer_position(*position);
                if !self.pointer_inside(*position) {
                    *self.focused.borrow_mut() = false;
                }
                false
            }
            DispatchedEvent::MouseDown { position, button }
                if *button == goble_ui::event::BUTTON_PRIMARY =>
            {
                if !self.pointer_inside(*position) {
                    *self.focused.borrow_mut() = false;
                    return false;
                }
                *self.focused.borrow_mut() = true;
                if let Some(index) = self.card_rect_at(*position) {
                    if self.cards[index].element.dispatch_event(event, ctx, app) {
                        return true;
                    }
                }
                true
            }
            DispatchedEvent::MouseUp { position, button }
                if *button == goble_ui::event::BUTTON_PRIMARY =>
            {
                if let Some(index) = self.card_rect_at(*position) {
                    if self.cards[index].element.dispatch_event(event, ctx, app) {
                        return true;
                    }
                    return true;
                }
                false
            }
            DispatchedEvent::KeyDown { key, .. } if key == "Escape" => {
                if *self.focused.borrow() {
                    *self.focused.borrow_mut() = false;
                    return true;
                }
                false
            }
            DispatchedEvent::Focus { gained: false } => {
                *self.focused.borrow_mut() = false;
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use goble_ui::elements::{
        AppContext, Element, EventContext, LayoutContext, PaintContext, SizeConstraint,
    };
    use goble_ui::event::{DispatchedEvent, BUTTON_PRIMARY};
    use goble_ui::geometry::{vec2f, RectF, Vector2F};
    use goble_ui::render::RenderCommand;
    use goble_ui::theme::{ColorToken, Theme};

    use super::*;
    use crate::root_view::RootView;
    use crate::state::UiState;

    fn window() -> Vector2F {
        vec2f(1024.0, 768.0)
    }

    /// The stack now anchors to the plain bottom-right window margin on every
    /// page (it may overlap the composer on chat).
    fn bottom_margin() -> f32 {
        TOAST_MARGIN_Y
    }

    fn root() -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
        root_with_theme(Theme::dark())
    }

    fn root_with_theme(
        theme: Theme,
    ) -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.right_sidebar_open = false;
        }
        (Box::new(view), state, dir)
    }

    fn frame(root: &mut Box<dyn Element>, app: &AppContext, size: Vector2F) -> Vec<RenderCommand> {
        let _ = root.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            app,
        );
        let mut paint = PaintContext::default();
        root.paint(vec2f(0.0, 0.0), &mut paint, app);
        paint
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    fn card_fill(app: &AppContext, tone: ToastTone) -> goble_ui::color::ColorU {
        let surface = app.theme.color(ColorToken::SurfaceRaised);
        surface.mix(&app.theme.color(tone.token()), 0.04)
    }

    fn card_fills(
        commands: &[RenderCommand],
        app: &AppContext,
        tone: ToastTone,
        width: f32,
    ) -> Vec<RectF> {
        let color = card_fill(app, tone);
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color: fill,
                    corner_radius,
                } if *fill == color
                    && (*corner_radius - TOAST_RADIUS).abs() < 0.01
                    && (rect.width() - width).abs() < 0.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect()
    }

    fn text_origin(commands: &[RenderCommand], needle: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("text {needle:?} is drawn"))
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn icons(commands: &[RenderCommand]) -> Vec<(String, Vector2F, f32)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } => Some((name.clone(), *origin, *size)),
                _ => None,
            })
            .collect()
    }

    fn rect_of_text<'a>(
        commands: &'a [RenderCommand],
        app: &AppContext,
        tone: ToastTone,
        width: f32,
        needle: &str,
    ) -> RectF {
        let origin = text_origin(commands, needle);
        card_fills(commands, app, tone, width)
            .into_iter()
            .find(|rect| point_in_rect(*rect, origin))
            .unwrap_or_else(|| panic!("the card holding {needle:?} is drawn"))
    }

    fn click_at(
        root: &mut Box<dyn Element>,
        app: &AppContext,
        size: Vector2F,
        at: Vector2F,
    ) -> bool {
        let _ = root.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            app,
        );
        let mut paint = PaintContext::default();
        root.paint(vec2f(0.0, 0.0), &mut paint, app);
        let mut ctx = EventContext::default();
        let down = root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: at,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            app,
        );
        let up = root.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: at,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            app,
        );
        down || up
    }

    #[test]
    fn a_single_toast_is_bottom_right_with_only_close_and_wrapped_text() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        {
            let mut s = state.borrow_mut();
            s.raise_inbox(1, "c1", InboxKind::Done, "Turn finished", "2 files changed");
        }
        let commands = frame(&mut root, &app, window());
        assert!(
            texts(&commands)
                .iter()
                .any(|text| text == "Turn finished — 2 files changed"),
            "a card is one natural-language sentence"
        );
        let card = rect_of_text(
            &commands,
            &app,
            ToastTone::Success,
            TOAST_WIDTH,
            "Turn finished — 2 files changed",
        );
        let card_icons: Vec<_> = icons(&commands)
            .into_iter()
            .filter(|(_, origin, size)| {
                point_in_rect(card, *origin + vec2f(*size / 2.0, *size / 2.0))
            })
            .collect();
        assert_eq!(
            card_icons
                .iter()
                .map(|(name, _, _)| name.as_str())
                .collect::<Vec<_>>(),
            vec!["close"],
            "the only control/icon in the card is the close X"
        );
        assert!((card.width() - TOAST_WIDTH).abs() < 0.5);
        assert!(
            card.height() >= 50.0,
            "the vertical padding makes cards a bit taller: {card:?}"
        );
        assert!((window().x - card.max_x() - TOAST_MARGIN_X).abs() < 0.5);
        assert!(
            (window().y - card.max_y() - bottom_margin()).abs() < 0.5,
            "the stack sits low to the bottom edge"
        );
        assert!(
            card.min_y() > window().y / 2.0,
            "bottom-right, not top-center"
        );
        assert!(
            TOAST_WIDTH < 380.0,
            "cards are slightly narrower than the earlier 380pt width"
        );
    }

    #[test]
    fn narrow_windows_clamp_the_card_inside_the_margins_and_wrap_long_text() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        let message_detail = "The provider returned a very long failure explanation that must wrap across several lines without spilling past the narrow window edges.";
        {
            let mut s = state.borrow_mut();
            s.raise_inbox(1, "c1", InboxKind::Error, "Turn failed", message_detail);
        }
        let narrow = vec2f(320.0, 520.0);
        let commands = frame(&mut root, &app, narrow);
        let message = format!("Turn failed — {message_detail}");
        let drawn = texts(&commands);
        assert!(drawn.iter().any(|text| text == &message));
        let card = rect_of_text(
            &commands,
            &app,
            ToastTone::Error,
            narrow.x - TOAST_MARGIN_X * 2.0,
            &message,
        );
        assert!((card.min_x() - TOAST_MARGIN_X).abs() < 0.5, "{card:?}");
        assert!(
            (card.max_x() - (narrow.x - TOAST_MARGIN_X)).abs() < 0.5,
            "{card:?}"
        );
        assert!(
            (card.max_y() - (narrow.y - bottom_margin())).abs() < 0.5,
            "{card:?}"
        );
        assert!(card.min_y() >= TOAST_MARGIN_Y);
        assert!(
            card.max_y() <= narrow.y - TOAST_MARGIN_Y + 0.5,
            "the card keeps the bottom window margin (over the composer on chat)"
        );
        assert!(
            card.height() > 56.0,
            "the long message wraps instead of widening/overflowing: {card:?}"
        );
        let (max_width, wrap_origin) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    max_width,
                    origin,
                    ..
                } if text == &message => Some((*max_width, *origin)),
                _ => None,
            })
            .expect("the long message is drawn");
        assert!(max_width <= card.width());
        assert!(point_in_rect(card, wrap_origin));
    }

    fn shell_rect(commands: &[RenderCommand], app: &AppContext, depth: f32) -> Option<RectF> {
        let base = app.theme.color(ColorToken::SurfaceRaised);
        let toward = app.theme.color(ColorToken::Bg);
        let color = base.mix(&toward, (0.08 * depth).min(0.32));
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color: fill,
                corner_radius,
            } if *fill == color && (*corner_radius - TOAST_RADIUS).abs() < 0.01 => Some(*rect),
            _ => None,
        })
    }

    #[test]
    fn a_collapsed_stack_of_three_shrinks_progressively_above_the_front_card() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        let first = "First turn finished — one file changed";
        let second = "Second turn failed — the model refused";
        let third = "Third task finished — audit clean";
        {
            let mut s = state.borrow_mut();
            s.raise_inbox(
                1,
                "c1",
                InboxKind::Done,
                "First turn finished",
                "one file changed",
            );
            s.raise_inbox(
                1,
                "c2",
                InboxKind::Error,
                "Second turn failed",
                "the model refused",
            );
            s.raise_inbox(
                1,
                "c3",
                InboxKind::Task,
                "Third task finished",
                "audit clean",
            );
        }
        let commands = frame(&mut root, &app, window());
        let drawn = texts(&commands);
        assert!(drawn.iter().any(|text| text == third), "{drawn:?}");
        assert!(!drawn.iter().any(|text| text == first), "{drawn:?}");
        assert!(!drawn.iter().any(|text| text == second), "{drawn:?}");
        assert_eq!(
            icons(&commands)
                .iter()
                .filter(|(name, _, _)| name == "close")
                .count(),
            1,
            "only the front card exposes its close X"
        );
        let front = rect_of_text(&commands, &app, ToastTone::Success, TOAST_WIDTH, third);
        assert!((window().x - front.max_x() - TOAST_MARGIN_X).abs() < 0.5);
        assert!((window().y - front.max_y() - bottom_margin()).abs() < 0.5);

        // The two shells behind it use the depth-mixed neutral fill, share the
        // front card's centre axis (equal left/right gap), and shrink
        // progressively in both width and height while stepping upward. No
        // text/controls are painted on them.
        let mid = shell_rect(&commands, &app, 1.0).expect("depth-1 shell drawn");
        let back = shell_rect(&commands, &app, 2.0).expect("depth-2 shell drawn");
        for (depth, shell) in [(1.0_f32, mid), (2.0, back)] {
            let scale = stack_scale(depth as usize);
            let left_gap = shell.min_x() - front.min_x();
            let right_gap = front.max_x() - shell.max_x();
            assert!(
                (left_gap - right_gap).abs() < 0.5,
                "shells shrink symmetrically on the front card's centre axis: {shell:?} {front:?}"
            );
            assert!(
                (shell.width() - front.width() * scale).abs() < 0.5,
                "depth {depth} is {scale} wide: {shell:?} {front:?}"
            );
            assert!(
                (shell.height() - front.height() * scale).abs() < 0.5,
                "depth {depth} is {scale} tall: {shell:?} {front:?}"
            );
            assert!(
                shell.min_x() > front.min_x() && shell.max_x() < front.max_x(),
                "a narrower shell is inset from both sides: {shell:?} {front:?}"
            );
            assert!(shell.min_y() < front.min_y(), "{shell:?} {front:?}");
            assert!(
                (front.min_y() - shell.min_y() - STACK_DY * depth).abs() < 0.5,
                "shells peek upward by the compact stack step"
            );
        }
        assert!(back.width() < mid.width());
        assert!(back.height() < mid.height());
        assert!(mid.min_x() < back.min_x());
        assert!(back.min_y() < mid.min_y());
        assert!(
            (front.min_y() - back.min_y() - 2.0 * STACK_DY).abs() < 0.5,
            "the collapsed stack keeps a compact two-step footprint"
        );
    }

    #[test]
    fn collapsed_stack_caps_at_four_cards_while_hover_list_keeps_full_size_cards() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        let messages = [
            ("c1", "First turn finished", "one file changed"),
            ("c2", "Second turn failed", "the model refused"),
            ("c3", "Third task finished", "audit clean"),
            ("c4", "Fourth turn finished", "two files changed"),
            ("c5", "Fifth task finished", "release ready"),
        ];
        {
            let mut s = state.borrow_mut();
            for (index, &(id, title, detail)) in messages.iter().enumerate() {
                let kind = if index == 1 {
                    InboxKind::Error
                } else if index == 2 || index == 4 {
                    InboxKind::Task
                } else {
                    InboxKind::Done
                };
                s.raise_inbox(1, id, kind, title, detail);
            }
        }
        let resting = frame(&mut root, &app, window());
        let newest = "Fifth task finished — release ready";
        let oldest = "First turn finished — one file changed";
        let second = "Second turn failed — the model refused";
        let drawn = texts(&resting);
        assert!(drawn.iter().any(|text| text == newest), "{drawn:?}");
        assert!(!drawn.iter().any(|text| text == oldest), "{drawn:?}");
        assert!(!drawn.iter().any(|text| text == second), "{drawn:?}");
        assert!(
            shell_rect(&resting, &app, 4.0).is_none(),
            "a fifth collapsed card must not be drawn"
        );
        let front = rect_of_text(&resting, &app, ToastTone::Success, TOAST_WIDTH, newest);
        for depth in [1.0_f32, 2.0, 3.0] {
            let shell = shell_rect(&resting, &app, depth)
                .unwrap_or_else(|| panic!("depth-{depth} shell is drawn"));
            assert!(
                (shell.width() - front.width() * stack_scale(depth as usize)).abs() < 0.5,
                "depth {depth} scale: {shell:?} {front:?}"
            );
            let left_gap = shell.min_x() - front.min_x();
            let right_gap = front.max_x() - shell.max_x();
            assert!(
                (left_gap - right_gap).abs() < 0.5,
                "depth {depth} shares the front centre axis: {shell:?} {front:?}"
            );
        }
        let top = shell_rect(&resting, &app, 3.0).expect("depth-3 shell drawn");
        assert!(
            (front.min_y() - top.min_y() - 3.0 * STACK_DY).abs() < 0.5,
            "the capped stack footprint is front plus three steps"
        );

        // Hovering still expands every live card into full-size rows.
        app.set_pointer_position(vec2f(
            (front.min_x() + front.max_x()) / 2.0,
            (front.min_y() + front.max_y()) / 2.0,
        ));
        let expanded = frame(&mut root, &app, window());
        let expanded_texts = texts(&expanded);
        for (_, title, detail) in messages {
            let message = format!("{title} — {detail}");
            assert!(
                expanded_texts.iter().any(|text| text == &message),
                "hover list shows {message:?}: {expanded_texts:?}"
            );
        }
        assert_eq!(
            icons(&expanded)
                .iter()
                .filter(|(name, _, _)| name == "close")
                .count(),
            5,
            "every expanded card exposes its own close X"
        );
        let first_rect = rect_of_text(&expanded, &app, ToastTone::Success, TOAST_WIDTH, oldest);
        let last_rect = rect_of_text(&expanded, &app, ToastTone::Success, TOAST_WIDTH, newest);
        assert!((first_rect.width() - TOAST_WIDTH).abs() < 0.5);
        assert!((last_rect.width() - TOAST_WIDTH).abs() < 0.5);
        assert!(first_rect.max_y() < last_rect.min_y());
        app.clear_pointer_position();
    }

    #[test]
    fn narrow_collapsed_stack_clamps_its_shells_inside_the_window() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        {
            let mut s = state.borrow_mut();
            s.raise_inbox(1, "c1", InboxKind::Done, "One", "first");
            s.raise_inbox(1, "c2", InboxKind::Done, "Two", "second");
            s.raise_inbox(1, "c3", InboxKind::Done, "Three", "third");
        }
        let narrow = vec2f(320.0, 520.0);
        let commands = frame(&mut root, &app, narrow);
        let front = rect_of_text(&commands, &app, ToastTone::Success, 288.0, "Three — third");
        assert!((front.min_x() - TOAST_MARGIN_X).abs() < 0.5);
        for depth in [1.0_f32, 2.0] {
            let shell = shell_rect(&commands, &app, depth).expect("narrow shell drawn");
            assert!(shell.min_x() >= TOAST_MARGIN_X, "{shell:?}");
            assert!(
                shell.max_x() <= narrow.x - TOAST_MARGIN_X + 0.5,
                "{shell:?}"
            );
            let left_gap = shell.min_x() - front.min_x();
            let right_gap = front.max_x() - shell.max_x();
            assert!(
                (left_gap - right_gap).abs() < 0.5,
                "the narrow stack stays centred on the front card: {shell:?} {front:?}"
            );
            assert!(
                (shell.width() - front.width() * stack_scale(depth as usize)).abs() < 0.5,
                "the narrow stack keeps progressive width: {shell:?} {front:?}"
            );
            assert!(
                (shell.height() - front.height() * stack_scale(depth as usize)).abs() < 0.5,
                "the narrow stack keeps progressive height: {shell:?} {front:?}"
            );
        }
    }

    #[test]
    fn hovering_expands_all_cards_into_a_list_and_leaving_collapses() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        let first = "First turn finished — one file changed";
        let second = "Second turn failed — the model refused";
        let third = "Third task finished — audit clean";
        {
            let mut s = state.borrow_mut();
            s.raise_inbox(
                1,
                "c1",
                InboxKind::Done,
                "First turn finished",
                "one file changed",
            );
            s.raise_inbox(
                1,
                "c2",
                InboxKind::Error,
                "Second turn failed",
                "the model refused",
            );
            s.raise_inbox(
                1,
                "c3",
                InboxKind::Task,
                "Third task finished",
                "audit clean",
            );
        }
        // Find the collapsed front card, then put the pointer on it.
        let resting = frame(&mut root, &app, window());
        let front = rect_of_text(&resting, &app, ToastTone::Success, TOAST_WIDTH, third);
        app.set_pointer_position(vec2f(
            (front.min_x() + front.max_x()) / 2.0,
            (front.min_y() + front.max_y()) / 2.0,
        ));
        let commands = frame(&mut root, &app, window());
        let drawn = texts(&commands);
        for message in [first, second, third] {
            assert!(
                drawn.iter().any(|text| text == message),
                "expanded list draws {message:?}: {drawn:?}"
            );
        }
        let first_rect = rect_of_text(&commands, &app, ToastTone::Success, TOAST_WIDTH, first);
        let error_rect = rect_of_text(&commands, &app, ToastTone::Error, TOAST_WIDTH, second);
        let third_rect = rect_of_text(&commands, &app, ToastTone::Success, TOAST_WIDTH, third);
        // Oldest at top, newest at bottom; each card full width and separated.
        assert!(first_rect.max_y() < error_rect.min_y());
        assert!(error_rect.max_y() < third_rect.min_y());
        assert!((error_rect.min_y() - first_rect.max_y() - TOAST_GAP).abs() < 0.5);
        assert!((third_rect.min_y() - error_rect.max_y() - TOAST_GAP).abs() < 0.5);
        assert!((third_rect.max_y() - (window().y - bottom_margin())).abs() < 0.5);
        assert!((third_rect.max_x() - (window().x - TOAST_MARGIN_X)).abs() < 0.5);
        for rect in [first_rect, error_rect, third_rect] {
            assert!((rect.width() - TOAST_WIDTH).abs() < 0.5);
        }
        assert_eq!(
            icons(&commands)
                .iter()
                .filter(|(name, _, _)| name == "close")
                .count(),
            3,
            "every expanded card exposes its own X"
        );

        // Leaving collapses back to the compact centred stack: only the newest message.
        app.set_pointer_position(vec2f(20.0, 20.0));
        let collapsed = frame(&mut root, &app, window());
        let collapsed_texts = texts(&collapsed);
        assert!(collapsed_texts.iter().any(|text| text == third));
        assert!(!collapsed_texts.iter().any(|text| text == first));
        assert!(!collapsed_texts.iter().any(|text| text == second));

        // Focus keeps it expanded without a pointer on it, then blur collapses.
        app.clear_pointer_position();
        *state.borrow().toast_stack_focused.borrow_mut() = true;
        let focused = frame(&mut root, &app, window());
        let focused_texts = texts(&focused);
        for message in [first, second, third] {
            assert!(focused_texts.iter().any(|text| text == message));
        }
        *state.borrow().toast_stack_focused.borrow_mut() = false;
        let blurred = frame(&mut root, &app, window());
        assert!(!texts(&blurred).iter().any(|text| text == first));
    }

    #[test]
    fn success_and_error_cards_are_subtle_text_only_and_closable_individually() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        let success_message = "Turn finished — tests passed";
        let failure_message = "Turn failed — the model refused the request";
        let first_id;
        let second_id;
        {
            let mut s = state.borrow_mut();
            first_id = s.raise_inbox(1, "c1", InboxKind::Done, "Turn finished", "tests passed");
            second_id = s.raise_inbox(
                1,
                "c2",
                InboxKind::Error,
                "Turn failed",
                "the model refused the request",
            );
        }
        // Find the collapsed front card, then hover so both cards are visible.
        let resting = frame(&mut root, &app, window());
        let front = rect_of_text(
            &resting,
            &app,
            ToastTone::Error,
            TOAST_WIDTH,
            failure_message,
        );
        app.set_pointer_position(vec2f(
            (front.min_x() + front.max_x()) / 2.0,
            (front.min_y() + front.max_y()) / 2.0,
        ));
        let commands = frame(&mut root, &app, window());
        let error_rect = rect_of_text(
            &commands,
            &app,
            ToastTone::Error,
            TOAST_WIDTH,
            failure_message,
        );
        let success_rect = rect_of_text(
            &commands,
            &app,
            ToastTone::Success,
            TOAST_WIDTH,
            success_message,
        );

        // Both tones stay close to the neutral raised surface; the border is a
        // muted status wash, not a saturated outline.
        let surface = app.theme.color(ColorToken::SurfaceRaised);
        let success = app.theme.color(ColorToken::Success);
        let error = app.theme.color(ColorToken::Error);
        for (tone_color, expected_border) in [
            (&success, surface.mix(&success, 0.26)),
            (&error, surface.mix(&error, 0.26)),
        ] {
            assert!(commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { color, .. } if *color == expected_border
            )));
            let _ = tone_color;
        }
        // Text is the ordinary foreground token and no status glyphs/titles
        // exist — only close X icons.
        let text_color = app.theme.color(ColorToken::Text);
        let message_runs = commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
            .filter(|command| match command {
                RenderCommand::DrawText { text, color, .. } => {
                    (text == success_message || text == failure_message) && *color == text_color
                }
                _ => false,
            })
            .count();
        assert_eq!(message_runs, 2);
        let toast_icons: Vec<_> = icons(&commands)
            .into_iter()
            .filter(|(_, origin, size)| {
                let center = *origin + vec2f(*size / 2.0, *size / 2.0);
                point_in_rect(success_rect, center) || point_in_rect(error_rect, center)
            })
            .collect();
        assert_eq!(
            toast_icons
                .iter()
                .filter(|(name, _, _)| name == "close")
                .count(),
            2
        );
        assert!(toast_icons.iter().all(|(name, _, _)| name == "close"));

        // Click the older (success) card's X: only that card leaves the stack.
        let close = toast_icons
            .iter()
            .find(|(name, origin, size)| {
                name == "close"
                    && point_in_rect(success_rect, *origin + vec2f(*size / 2.0, *size / 2.0))
            })
            .expect("the success card's close X is drawn");
        let close_at = close.1 + vec2f(close.2 / 2.0, close.2 / 2.0);
        assert!(click_at(&mut root, &app, window(), close_at));
        {
            let s = state.borrow();
            assert_eq!(s.announcements.len(), 1, "only the clicked card closed");
            assert_eq!(s.announcements[0].item_id, second_id);
            assert_eq!(s.inbox.len(), 2, "both reports stay in the inbox");
        }
        let after = frame(&mut root, &app, window());
        let drawn_after = texts(&after);
        assert!(!drawn_after.iter().any(|text| text == success_message));
        assert!(drawn_after.iter().any(|text| text == failure_message));
        let _ = (first_id, error_rect);
    }

    #[test]
    fn stacked_cards_expire_one_at_a_time_oldest_first_and_shrink_the_stack() {
        use crate::state::ANNOUNCEMENT_STAGGER;
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        let first = "First turn finished — one file changed";
        let second = "Second turn failed — the model refused";
        let third = "Third task finished — audit clean";
        let first_id;
        let second_id;
        let third_id;
        {
            let mut s = state.borrow_mut();
            first_id = s.raise_inbox(
                1,
                "c1",
                InboxKind::Done,
                "First turn finished",
                "one file changed",
            );
            second_id = s.raise_inbox(
                1,
                "c2",
                InboxKind::Error,
                "Second turn failed",
                "the model refused",
            );
            third_id = s.raise_inbox(
                1,
                "c3",
                InboxKind::Task,
                "Third task finished",
                "audit clean",
            );
        }
        {
            let s = state.borrow();
            let oldest = &s.announcements[2];
            let middle = &s.announcements[1];
            let newest = &s.announcements[0];
            assert_eq!(oldest.item_id, first_id);
            assert_eq!(middle.item_id, second_id);
            assert_eq!(newest.item_id, third_id);
            assert!(
                middle.until.duration_since(oldest.until) >= ANNOUNCEMENT_STAGGER,
                "stacked deadlines are staggered"
            );
            assert!(
                newest.until.duration_since(middle.until) >= ANNOUNCEMENT_STAGGER,
                "newest deadline lands after the middle card"
            );
        }
        let resting = frame(&mut root, &app, window());
        let drawn = texts(&resting);
        assert!(drawn.iter().any(|text| text == third));
        assert!(!drawn.iter().any(|text| text == first));
        assert!(!drawn.iter().any(|text| text == second));

        // Let only the oldest card's deadline pass: the stack shrinks by one
        // card, the front stays anchored bottom-right, and the card just
        // exposed behind it keeps its own readable time.
        {
            let mut s = state.borrow_mut();
            let oldest = s.announcements.last_mut().expect("oldest card");
            oldest.until = std::time::Instant::now() - std::time::Duration::from_millis(1);
        }
        let after_first = frame(&mut root, &app, window());
        {
            let s = state.borrow();
            assert_eq!(s.announcements.len(), 2);
            assert_eq!(
                s.announcements
                    .iter()
                    .map(|entry| entry.item_id.as_str())
                    .collect::<Vec<_>>(),
                vec![third_id.as_str(), second_id.as_str()],
                "oldest leaves first"
            );
            let remaining = s.announcements.last().expect("next oldest").until;
            assert!(
                remaining.duration_since(std::time::Instant::now())
                    >= ANNOUNCEMENT_STAGGER - std::time::Duration::from_millis(50),
                "the remaining stack stays readable after the oldest leaves"
            );
        }
        let after_first_texts = texts(&after_first);
        assert!(after_first_texts.iter().any(|text| text == third));
        assert!(!after_first_texts.iter().any(|text| text == second));
        let front_after_first =
            rect_of_text(&after_first, &app, ToastTone::Success, TOAST_WIDTH, third);
        assert!((window().y - front_after_first.max_y() - bottom_margin()).abs() < 0.5);
        assert_eq!(
            icons(&after_first)
                .iter()
                .filter(|(n, _, _)| n == "close")
                .count(),
            1
        );

        // Another frame right away removes nothing else.
        let steady = frame(&mut root, &app, window());
        assert_eq!(state.borrow().announcements.len(), 2);
        assert!(texts(&steady).iter().any(|text| text == third));

        // Then the next-oldest card's deadline passes; one card remains.
        {
            let mut s = state.borrow_mut();
            let oldest = s.announcements.last_mut().expect("next oldest");
            oldest.until = std::time::Instant::now() - std::time::Duration::from_millis(1);
        }
        let after_second = frame(&mut root, &app, window());
        {
            let s = state.borrow();
            assert_eq!(s.announcements.len(), 1);
            assert_eq!(s.announcements[0].item_id, third_id);
        }
        let after_second_texts = texts(&after_second);
        assert!(after_second_texts.iter().any(|text| text == third));
        assert!(!after_second_texts.iter().any(|text| text == second));
        let front_after_second =
            rect_of_text(&after_second, &app, ToastTone::Success, TOAST_WIDTH, third);
        assert!(
            (window().y - front_after_second.max_y() - bottom_margin()).abs() < 0.5,
            "no stale gap"
        );

        // The last card goes on its own deadline too.
        {
            let mut s = state.borrow_mut();
            let oldest = s.announcements.last_mut().expect("last card");
            oldest.until = std::time::Instant::now() - std::time::Duration::from_millis(1);
        }
        let empty = frame(&mut root, &app, window());
        assert!(state.borrow().announcements.is_empty());
        assert!(!texts(&empty).iter().any(|text| text == third));
    }

    #[test]
    fn a_session_notice_shares_the_bottom_right_stack() {
        let app = AppContext::default();
        let (mut root, state, _dir) = root();
        {
            let mut s = state.borrow_mut();
            s.raise_inbox(1, "c1", InboxKind::Done, "Turn finished", "2 files changed");
            s.show_toast(crate::state::ToastKind::ConversationIdCopyFailed);
        }
        let commands = frame(&mut root, &app, window());
        let drawn = texts(&commands);
        assert!(drawn
            .iter()
            .any(|text| text == "Couldn’t copy the conversation ID."));
        assert!(!drawn
            .iter()
            .any(|text| text == "Turn finished — 2 files changed"));
        let notice = rect_of_text(
            &commands,
            &app,
            ToastTone::Error,
            TOAST_WIDTH,
            "Couldn’t copy the conversation ID.",
        );
        assert!((window().x - notice.max_x() - TOAST_MARGIN_X).abs() < 0.5);
        assert!((window().y - notice.max_y() - bottom_margin()).abs() < 0.5);
        assert!(icons(&commands)
            .into_iter()
            .filter(|(_, origin, size)| {
                point_in_rect(notice, *origin + vec2f(*size / 2.0, *size / 2.0))
            })
            .all(|(name, _, _)| name == "close"));
    }
}
