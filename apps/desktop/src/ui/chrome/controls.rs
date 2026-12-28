use super::helpers::{overview_icon_card_with_leading, overview_section_see_all};
use super::*;

/// One row of the Overview popover that the keyboard can land on.
pub(super) struct OverviewAction {
    run: Rc<RefCell<dyn FnMut()>>,
    /// A section fold stays open; an action row closes the popover after it
    /// runs, the way choosing a menu item does.
    closes: bool,
    /// Where the row last painted, in window coordinates. Keyboard navigation
    /// reads it to scroll the highlighted row into the viewport; a row that has
    /// never painted leaves it `None` and is revealed on a later frame.
    bounds: Rc<Cell<Option<RectF>>>,
}

thread_local! {
    /// The action slots of the current Overview build, in flat order. Reset at
    /// the start of every build so an action keeps its slot across frames; the
    /// bounds cells below are then reused instead of reset by the rebuild.
    static OVERVIEW_ACTION_SEQ: Cell<usize> = const { Cell::new(0) };
    static OVERVIEW_BOUND_CELLS: RefCell<Vec<Rc<Cell<Option<RectF>>>>> =
        const { RefCell::new(Vec::new()) };
}

/// Reset the session-only Overview action/bounds cache (previews/tests).
#[cfg(test)]
pub(super) fn reset_menu_session_state() {
    OVERVIEW_ACTION_SEQ.with(|seq| seq.set(0));
    OVERVIEW_BOUND_CELLS.with(|cells| cells.borrow_mut().clear());
}

fn next_action_bounds() -> Rc<Cell<Option<RectF>>> {
    let slot = OVERVIEW_ACTION_SEQ.with(|seq| {
        let slot = seq.get();
        seq.set(slot + 1);
        slot
    });
    OVERVIEW_BOUND_CELLS.with(|cells| {
        let mut cells = cells.borrow_mut();
        while cells.len() <= slot {
            cells.push(Rc::new(Cell::new(None)));
        }
        Rc::clone(&cells[slot])
    })
}

impl OverviewAction {
    fn new(run: Rc<RefCell<dyn FnMut()>>, closes: bool) -> Self {
        Self {
            run,
            closes,
            bounds: next_action_bounds(),
        }
    }

    pub(super) fn bounds(&self) -> Rc<Cell<Option<RectF>>> {
        Rc::clone(&self.bounds)
    }
}

/// Record the absolute rectangle of `element` while it paints. Used around the
/// Overview's keyboard-navigable rows so the popover can reveal the row the
/// keyboard is on without knowing the section geometry in advance.
struct TrackBounds {
    child: Box<dyn Element>,
    bounds: Rc<Cell<Option<RectF>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TrackBounds {
    fn new(child: Box<dyn Element>, bounds: Rc<Cell<Option<RectF>>>) -> Self {
        Self {
            child,
            bounds,
            size: None,
            origin: None,
        }
    }
}

impl Element for TrackBounds {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        let size = self.size.unwrap_or_default();
        self.bounds
            .set(Some(rectf(origin.x, origin.y, size.x, size.y)));
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.child.paint(origin, ctx, app);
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
        self.child.dispatch_event(event, ctx, app)
    }
}

pub(super) fn track_bounds(
    element: Box<dyn Element>,
    bounds: Rc<Cell<Option<RectF>>>,
) -> Box<dyn Element> {
    TrackBounds::new(element, bounds).finish()
}

/// The Overview popover's anchored panel.
///
/// The panel is queued into `AppContext::hover_chips`, the window's last paint,
/// so it is drawn above the shell body rather than under the next sibling. The
/// element itself has the panel's laid-out size so `bounds()` is the panel's
/// rect, but `Stack` overlays do not grow the strip.
pub(super) struct OverviewPopover {
    open: Rc<RefCell<bool>>,
    anchor: Rc<RefCell<Option<RectF>>>,
    content: Rc<RefCell<Box<dyn Element>>>,
    actions: Vec<OverviewAction>,
    on_close: Rc<RefCell<dyn FnMut()>>,
    window: Option<Vector2F>,
    pointer_inside: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl OverviewPopover {
    pub(super) fn new(
        open: Rc<RefCell<bool>>,
        anchor: Rc<RefCell<Option<RectF>>>,
        content: Rc<RefCell<Box<dyn Element>>>,
        actions: Vec<OverviewAction>,
        on_close: Rc<RefCell<dyn FnMut()>>,
    ) -> Self {
        Self {
            open,
            anchor,
            content,
            actions,
            on_close,
            window: None,
            pointer_inside: false,
            size: None,
            origin: None,
        }
    }

    fn width(&self) -> f32 {
        match self.window {
            Some(window) => popover::width((window.x - popover::EDGE_MARGIN * 2.0).max(0.0)),
            None => popover::WIDTH,
        }
    }

    fn cap(&self) -> Option<f32> {
        let window = self.window?;
        let shared = popover::max_height(window.y);
        // The panel may also only take the room left on the side it opens
        // towards. With the topbar anchor that is the space below it; a tall
        // popover then scrolls instead of being pushed over its anchor or past
        // the window's bottom edge.
        let Some(anchor) = *self.anchor.borrow() else {
            return Some(shared);
        };
        let (_, room) = popover::roomier_side(
            anchor,
            rectf(0.0, 0.0, window.x, window.y),
            popover::PlacementSide::Below,
            popover::GAP,
            popover::EDGE_MARGIN,
        );
        Some(shared.min(room))
    }

    /// Scroll the keyboard row into the measured viewport. The row's bounds are
    /// from the last paint (the content is painted on the frame's last layer),
    /// which is exactly one frame behind the key that moved the highlight; that
    /// frame is enough to keep the row visible for every following key.
    fn reveal_highlighted(&self) {
        let Some(index) = OVERVIEW_HIGHLIGHT.with(Cell::get) else {
            return;
        };
        if OVERVIEW_REVEALED.with(Cell::get) == Some(index) {
            return;
        }
        let Some(rect) = self
            .actions
            .get(index)
            .and_then(|action| action.bounds.get())
        else {
            return;
        };
        let scroll = overview_scroll();
        let mut state = scroll.borrow_mut();
        let Some(viewport) = state.painted_viewport() else {
            return;
        };
        let offset = state.offset();
        let wanted = if rect.min_y() < viewport.min_y() {
            offset + rect.min_y() - viewport.min_y()
        } else if rect.max_y() > viewport.max_y() {
            offset + rect.max_y() - viewport.max_y()
        } else {
            offset
        };
        state.scroll_by(wanted - offset);
        OVERVIEW_REVEALED.with(|revealed| revealed.set(Some(index)));
    }

    /// Below the trigger and trailing-aligned with it, then clamped inside the
    /// window's edges. `None` for the window (an offline tree laid out loose)
    /// means there is no edge to clamp against.
    fn place(&self, size: Vector2F) -> Vector2F {
        let anchor = *self.anchor.borrow();
        let Some(window) = self.window else {
            return match anchor {
                Some(anchor) => vec2f(anchor.max_x() - size.x, anchor.max_y() + popover::GAP),
                None => vec2f(0.0, TOP_CHROME_HEIGHT + popover::GAP),
            };
        };
        let (x, y) = match anchor {
            Some(anchor) => (anchor.max_x() - size.x, anchor.max_y() + popover::GAP),
            None => (
                window.x - size.x - popover::EDGE_MARGIN,
                TOP_CHROME_HEIGHT + popover::GAP,
            ),
        };
        vec2f(
            x.min(window.x - size.x - popover::EDGE_MARGIN)
                .max(popover::EDGE_MARGIN),
            y.min(window.y - size.y - popover::EDGE_MARGIN)
                .max(popover::EDGE_MARGIN),
        )
    }

    fn close(&self) {
        (self.on_close.borrow_mut())();
        OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(None));
        OVERVIEW_REVEALED.with(|revealed| revealed.set(None));
        overview_scroll().borrow_mut().reset();
    }

    fn handle_key(&mut self, event: &DispatchedEvent) -> bool {
        if !*self.open.borrow() {
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        // A chorded key belongs to the workspace behind the popover; only the
        // popover's own navigation keys are taken.
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        match key.as_str() {
            "Escape" => {
                self.close();
                true
            }
            "ArrowDown" | "ArrowUp" => {
                let len = self.actions.len();
                if len == 0 {
                    return true;
                }
                let down = key == "ArrowDown";
                let next = match OVERVIEW_HIGHLIGHT.with(Cell::get) {
                    Some(current) => {
                        let current = current.min(len - 1) as isize;
                        let delta = if down { 1 } else { -1 };
                        (current + delta).rem_euclid(len as isize) as usize
                    }
                    // No row is highlighted on open: the first Down starts at
                    // the top, the first Up at the bottom.
                    None if down => 0,
                    None => len - 1,
                };
                OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(Some(next)));
                true
            }
            "Enter" => {
                let len = self.actions.len();
                if len == 0 {
                    return true;
                }
                // Opening the popover highlights nothing; Enter before the
                // pointer or a key highlights a row does nothing.
                let Some(index) = OVERVIEW_HIGHLIGHT.with(Cell::get) else {
                    return true;
                };
                let action = &self.actions[index.min(len - 1)];
                (action.run.borrow_mut())();
                if action.closes {
                    self.close();
                }
                true
            }
            _ => false,
        }
    }
}

impl Element for OverviewPopover {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.window = constraint.max.x.is_finite().then_some(constraint.max);
        if !*self.open.borrow() {
            self.pointer_inside = false;
            OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(None));
            OVERVIEW_REVEALED.with(|revealed| revealed.set(None));
            OVERVIEW_WAS_OPEN.with(|open| open.set(false));
            overview_scroll().borrow_mut().reset();
            self.size = None;
            return Vector2F::zero();
        }
        // Every open starts at the top with no keyboard row, not where the last
        // visit left the body.
        if !OVERVIEW_WAS_OPEN.with(Cell::get) {
            OVERVIEW_WAS_OPEN.with(|open| open.set(true));
            OVERVIEW_HIGHLIGHT.with(|highlight| highlight.set(None));
            OVERVIEW_REVEALED.with(|revealed| revealed.set(None));
            overview_scroll().borrow_mut().reset();
        }
        let width = self.width();
        let cap = self
            .cap()
            .filter(|cap| cap.is_finite())
            .unwrap_or(f32::INFINITY);
        let size = self.content.borrow_mut().layout(
            SizeConstraint::new(vec2f(width, 0.0), vec2f(width, cap)),
            ctx,
            app,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, _origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        if !*self.open.borrow() {
            self.size = None;
            return;
        }
        let Some(size) = self.size else {
            return;
        };
        let at = self.place(size);
        self.origin = Some(Point::from_vec2f(at, Default::default()));
        let panel = RectF::new(PointF::new(at.x, at.y), Size2F::new(size.x, size.y));
        self.pointer_inside = ctx.cursor_inside && contains(panel, ctx.cursor_position);
        // Reveal after the whole tree has laid the content out: this is the
        // last pass before the panel paints through the hover layer, so the
        // offset the keyboard asked for is the one that frame draws.
        self.reveal_highlighted();
        // The popover is one of the window's menus: it claims the shared open
        // state, so opening another menu closes it and an outside press or
        // Escape is handled by the root before the tree.
        if app.open_menus.id() != Some(OVERVIEW_MENU_ID) {
            app.open_menus.open(OVERVIEW_MENU_ID, self.on_close.clone());
        }
        app.open_menus.report(
            OVERVIEW_MENU_ID,
            self.on_close.clone(),
            vec![panel],
            MenuPointer::Paint,
        );
        if let Some(anchor) = *self.anchor.borrow() {
            app.open_menus.report_anchor(OVERVIEW_MENU_ID, anchor);
        }
        // The layer paints it last, after the whole shell; the owner keeps the
        // handle for layout and events.
        app.hover_chips
            .borrow_mut()
            .push_shared(at, Rc::clone(&self.content));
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
        if !*self.open.borrow() {
            return false;
        }
        if matches!(event, DispatchedEvent::KeyDown { .. }) {
            return self.handle_key(event);
        }
        // Wheel events carry no position: only the panel under the pointer
        // receives them, so a wheel over the workspace keeps going to the
        // workspace.
        if let DispatchedEvent::Scroll { .. } = event {
            if !self.pointer_inside {
                return false;
            }
            return self.content.borrow_mut().dispatch_event(event, ctx, app);
        }
        let Some(position) = event_position(event) else {
            return false;
        };
        let Some(panel) = self.bounds() else {
            return false;
        };
        if contains(panel, position) {
            let consumed = self.content.borrow_mut().dispatch_event(event, ctx, app);
            return consumed
                || matches!(
                    event,
                    DispatchedEvent::MouseDown { .. } | DispatchedEvent::MouseUp { .. }
                );
        }
        // The trigger owns its own press: it toggles the popover through the
        // button instead of being swallowed here.
        if self
            .anchor
            .borrow()
            .is_some_and(|anchor| contains(anchor, position))
        {
            return false;
        }
        if matches!(
            event,
            DispatchedEvent::MouseDown {
                button: BUTTON_PRIMARY,
                ..
            }
        ) {
            self.close();
        }
        false
    }
}

/// Paints its child in the window's last-painted layer.
///
/// The topbar is painted before the body, so a `PopupMenu` mounted in the
/// chrome would have its panel covered by the panes and the side panel (the
/// owner reported the More and `+` menus opening behind them in the real app;
/// the previews only looked right because they reordered the command list).
/// The trigger still lays out in the chrome, while the child paints through
/// `AppContext::hover_chips` — the same layer the Overview popover uses — so
/// the panel is above every pane, panel and overlay while it stays in the tree
/// for hit-testing and keyboard routing.
pub(crate) struct TopLayer {
    inner: Rc<RefCell<Box<dyn Element>>>,
    /// Paint on the frame's highest layer (after every ordinary hover chip
    /// and the window border) instead of the ordinary chip layer.
    highest: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TopLayer {
    pub(crate) fn new(inner: Box<dyn Element>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(inner)),
            highest: false,
            size: None,
            origin: None,
        }
    }

    /// A layer that paints after every ordinary surface and the window edge,
    /// for a full-window modal such as the enlarged photo preview.
    pub(crate) fn highest(inner: Box<dyn Element>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(inner)),
            highest: true,
            size: None,
            origin: None,
        }
    }
}

impl Element for TopLayer {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, _ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let mut chips = app.hover_chips.borrow_mut();
        if self.highest {
            chips.push_top_shared(origin, Rc::clone(&self.inner));
        } else {
            chips.push_shared(origin, Rc::clone(&self.inner));
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn wants_animation(&self) -> bool {
        self.inner.borrow().wants_animation()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
    }
}

/// The pointer position a mouse event carries, if any.
pub(super) fn event_position(event: &DispatchedEvent) -> Option<Vector2F> {
    match event {
        DispatchedEvent::MouseDown { position, .. }
        | DispatchedEvent::MouseUp { position, .. }
        | DispatchedEvent::MouseMove { position } => Some(*position),
        _ => None,
    }
}

pub(super) fn section_collapsed(state: &UiSnapshot, key: &str) -> bool {
    state
        .collapsed_sections
        .iter()
        .any(|section| section == key)
}

pub(super) fn overview_popover_header(
    app: &AppContext,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> Box<dyn Element> {
    let close = TopbarButton::new(
        Icon::new("x-close")
            .with_size(popover::CLOSE_ICON_SIZE)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(popover::CLOSE_BOX_SIZE)
    .with_corner_radius(popover::ROW_RADIUS)
    .with_on_click(move || (on_close.borrow_mut())())
    .finish();
    Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                // HK: the launcher's title is the sidebar's section/project
                // title, not the old small popover caption: 14 pt on the 20 pt
                // line, regular weight, in normal ink.
                Text::new("Overview")
                    .with_font_size(SIDEBAR_TITLE_SIZE)
                    .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .with_child(Spacer::new().finish())
            .with_child(close)
            .finish(),
    )
    .with_padding(EdgeInsets::new(2.0, 0.0, 2.0, 6.0))
    .finish()
}

/// HK: the hairline that introduces each Overview section. Every section
/// (Workflows, Subagents, Artifacts, Side Questions, Background Tasks) is
/// preceded by one; a section with no content is never built, so its rule is
/// never drawn.
pub(super) fn overview_section_rule() -> Box<dyn Element> {
    Padding::new(
        Divider::horizontal().finish(),
        EdgeInsets::new(0.0, 6.0, 0.0, 4.0),
    )
    .finish()
}

/// A label that is muted at rest and normal ink while its own text is under
/// the pointer. It paints no fill or chip: the rule is per title, and the
/// pointer changes the ink only.
pub(super) struct HoverInk {
    normal: Box<dyn Element>,
    ink: Box<dyn Element>,
    padding: EdgeInsets,
    on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    pressed: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl HoverInk {
    pub(super) fn new(normal: Box<dyn Element>, ink: Box<dyn Element>) -> Self {
        Self {
            normal,
            ink,
            padding: EdgeInsets::uniform(0.0),
            on_click: None,
            pressed: false,
            size: None,
            origin: None,
        }
    }

    pub(super) fn with_padding(mut self, padding: EdgeInsets) -> Self {
        self.padding = padding;
        self
    }

    pub(super) fn with_on_click(mut self, on_click: impl FnMut() + 'static) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(on_click)));
        self
    }

    pub(super) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for HoverInk {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let inner = SizeConstraint::new(
            Vector2F::zero(),
            vec2f(
                (constraint.max.x - self.padding.left - self.padding.right).max(0.0),
                (constraint.max.y - self.padding.top - self.padding.bottom).max(0.0),
            ),
        );
        let normal = self.normal.layout(inner, ctx, app);
        let ink = self.ink.layout(inner, ctx, app);
        let size = vec2f(
            normal.x.max(ink.x) + self.padding.left + self.padding.right,
            normal.y.max(ink.y) + self.padding.top + self.padding.bottom,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let hovered = self
            .bounds()
            .is_some_and(|bounds| ctx.cursor_inside && ctx.hovered(bounds));
        let at = vec2f(origin.x + self.padding.left, origin.y + self.padding.top);
        if hovered {
            self.ink.paint(at, ctx, app);
        } else {
            self.normal.paint(at, ctx, app);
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
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        match event {
            DispatchedEvent::MouseDown {
                position,
                button: BUTTON_PRIMARY,
            } if contains(bounds, *position) => {
                self.pressed = true;
                true
            }
            DispatchedEvent::MouseUp {
                position,
                button: BUTTON_PRIMARY,
            } if self.pressed => {
                self.pressed = false;
                if contains(bounds, *position) {
                    if let Some(on_click) = &self.on_click {
                        (on_click.borrow_mut())();
                    }
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }
}

/// HK/HN: one collapsible section header. The label is the Overview title's
/// own size/weight (the section label must not be a smaller caption), then its
/// disclosure chevron immediately after the text, then the compact count chip
/// immediately after the chevron. The text+chevron pair is the hover target;
/// the chip is a separate cell and never joins the title's ink swap.
pub(super) fn overview_section_header(
    app: &AppContext,
    label: &str,
    count: usize,
    collapsed: bool,
    key: &'static str,
    on_toggle: Rc<RefCell<dyn FnMut(String)>>,
) -> (Box<dyn Element>, OverviewAction) {
    let run: Rc<RefCell<dyn FnMut()>> = {
        let on_toggle = Rc::clone(&on_toggle);
        let key = key.to_string();
        Rc::new(RefCell::new(move || (on_toggle.borrow_mut())(key.clone())))
    };
    let click_run = Rc::clone(&run);
    let chevron = if collapsed {
        "chevron-right"
    } else {
        "chevron-down"
    };
    let content = |color: ColorToken| -> Box<dyn Element> {
        Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(5.0)
            .with_child(
                Text::new(label.to_string())
                    .with_font_size(SIDEBAR_TITLE_SIZE)
                    .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                    .with_theme_color(color, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .with_child(
                Icon::new(chevron)
                    .with_size(popover::SECTION_ICON_SIZE)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish()
    };
    let title = HoverInk::new(content(ColorToken::Muted), content(ColorToken::Text))
        .with_padding(EdgeInsets::new(8.0, 4.0, 0.0, 4.0))
        .with_on_click(move || (click_run.borrow_mut())())
        .finish();
    let mut header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(title);
    if let Some(chip) = overview_count_chip(app, count) {
        header = header.with_child(chip);
    }
    let header = header.with_child(Spacer::new().finish()).finish();
    // HQ: the whole header row is the fold target, not only the text+chevron
    // pair. The title keeps its own HoverInk click (it consumes the press
    // first); this quiet row answers taps on the count chip and the empty
    // space to its right, so every pixel of the header toggles the section.
    // It paints no band: the reference's only hover response is the title ink.
    let row_run = Rc::clone(&run);
    let header = HoverRow::new(header)
        .with_quiet_hover()
        .with_fill_width()
        .with_on_click(move || (row_run.borrow_mut())())
        .finish();
    (header, OverviewAction::new(run, false))
}

/// HN: the compact numeric chip after a section's chevron. It is the same
/// muted meta type as the old trailing count, now in a tight pill on the
/// header's own baseline; a zero/absent count draws no chip at all.
fn overview_count_chip(app: &AppContext, count: usize) -> Option<Box<dyn Element>> {
    (count > 0).then(|| {
        Container::new(
            Text::new(count.to_string())
                .with_font_size(SIDEBAR_MUTED_SIZE)
                .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .with_max_lines(1)
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::Hover)))
        .with_corner_radius(6.0)
        .with_padding(EdgeInsets::new(5.0, 1.0, 5.0, 1.0))
        .finish()
    })
}

pub(super) fn overview_action_card(
    app: &AppContext,
    icon: &'static str,
    label: &str,
    meta: Option<String>,
    selected: bool,
    run: Rc<RefCell<dyn FnMut()>>,
    closes: bool,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> (Box<dyn Element>, OverviewAction) {
    overview_action_card_with(
        app,
        |app| {
            Icon::new(icon)
                .with_size(SIDEBAR_LEADING_SLOT_W)
                .with_theme_color(ColorToken::Muted, app)
                .finish()
        },
        label,
        meta,
        selected,
        run,
        closes,
        on_close,
    )
}

/// The same action card with a caller-built leading mark, used by the subagent
/// roster for its status circle. The title, meta, hit target and keyboard row
/// are the shared card's, so only the 16 pt leading slot differs.
pub(super) fn overview_action_card_with(
    app: &AppContext,
    leading: impl FnOnce(&AppContext) -> Box<dyn Element>,
    label: &str,
    meta: Option<String>,
    selected: bool,
    run: Rc<RefCell<dyn FnMut()>>,
    closes: bool,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> (Box<dyn Element>, OverviewAction) {
    let click_run = Rc::clone(&run);
    let click_close = Rc::clone(&on_close);
    let row = overview_icon_card_with_leading(
        app,
        leading(app),
        label.to_string(),
        meta,
        selected,
        move || {
            (click_run.borrow_mut())();
            if closes {
                (click_close.borrow_mut())();
            }
        },
    );
    let action = OverviewAction::new(run, closes);
    let row = track_bounds(row, action.bounds());
    (row, action)
}

/// 640: the muted "See all"/"See less" control. At rest it is muted ink; under
/// the pointer the same text turns to the normal ink. It paints no background,
/// fill or chip — the reference's toggle is text alone — and the whole padded
/// line is its hit target.
pub(super) struct OverviewSeeAll {
    muted: Box<dyn Element>,
    ink: Box<dyn Element>,
    padding: EdgeInsets,
    on_click: Rc<RefCell<dyn FnMut()>>,
    focused: bool,
    pressed: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl OverviewSeeAll {
    pub(super) fn new(app: &AppContext, on_click: impl FnMut() + 'static) -> Self {
        let muted = Text::new("See all")
            .with_font_size(SIDEBAR_MUTED_SIZE)
            .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
            .with_theme_color(ColorToken::Muted, app)
            .with_max_lines(1)
            .finish();
        let ink = Text::new("See all")
            .with_font_size(SIDEBAR_MUTED_SIZE)
            .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish();
        Self {
            muted,
            ink,
            // The leading inset puts the label on the rows' text x, while the
            // space to its right and below keeps a comfortable target.
            padding: EdgeInsets::new(0.0, 4.0, popover::ROW_PADDING_X, 4.0),
            on_click: Rc::new(RefCell::new(on_click)),
            focused: false,
            pressed: false,
            size: None,
            origin: None,
        }
    }

    pub(super) fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub(super) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for OverviewSeeAll {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let inner = SizeConstraint::new(
            Vector2F::zero(),
            vec2f(
                (constraint.max.x - self.padding.left - self.padding.right).max(0.0),
                (constraint.max.y - self.padding.top - self.padding.bottom).max(0.0),
            ),
        );
        let muted = self.muted.layout(inner, ctx, app);
        let ink = self.ink.layout(inner, ctx, app);
        let size = vec2f(
            muted.x.max(ink.x) + self.padding.left + self.padding.right,
            muted.y.max(ink.y) + self.padding.top + self.padding.bottom,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let bounds = self.bounds();
        let hovered = bounds.is_some_and(|bounds| ctx.hovered(bounds));
        let at = vec2f(origin.x + self.padding.left, origin.y + self.padding.top);
        if hovered || self.focused {
            self.ink.paint(at, ctx, app);
        } else {
            self.muted.paint(at, ctx, app);
        }
        if self.focused {
            if let (Some(renderer), Some(bounds)) = (ctx.renderer.as_mut(), bounds) {
                renderer.stroke_rect(
                    rectf(
                        bounds.min_x() + 1.0,
                        bounds.min_y() + 1.0,
                        bounds.width() - 2.0,
                        bounds.height() - 2.0,
                    ),
                    app.theme.color(ColorToken::Focus),
                    2.0,
                    SIDEBAR_ROW_RADIUS,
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
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        match event {
            DispatchedEvent::MouseDown {
                position,
                button: BUTTON_PRIMARY,
            } if contains(bounds, *position) => {
                self.pressed = true;
                true
            }
            DispatchedEvent::MouseUp {
                position,
                button: BUTTON_PRIMARY,
            } if self.pressed => {
                self.pressed = false;
                if contains(bounds, *position) {
                    (self.on_click.borrow_mut())();
                    true
                } else {
                    false
                }
            }
            // 1424: the root's Tab cycle focuses this control; Enter/Space is
            // its keyboard activation, matching the click.
            DispatchedEvent::KeyDown { key, .. }
                if self.focused && matches!(key.as_str(), "Enter" | " " | "Space") =>
            {
                (self.on_click.borrow_mut())();
                true
            }
            _ => false,
        }
    }
}

/// The Overview popover's body: the active pane's real Review/Files/Terminal
/// actions, then the live background-task and sub-agent rows and the registered
/// workflows. The last three groups fold through the same app-owned
/// `collapsed_sections` cell the sidebar uses.
pub(super) fn build_overview_popover_content(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> (Rc<RefCell<Box<dyn Element>>>, Vec<OverviewAction>) {
    OVERVIEW_ACTION_SEQ.with(|seq| seq.set(0));
    let highlight = OVERVIEW_HIGHLIGHT.with(Cell::get);
    let active = state.active_pane_id;
    let mut flat: Vec<OverviewAction> = Vec::new();
    // The title and close control are pinned: only the rows below them are the
    // scrolling body, so the popover always says what it is and can be closed
    // however far the list is scrolled.
    let header = overview_popover_header(app, Rc::clone(&on_close));
    let mut body = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(popover::ROW_SPACING);

    let on_diff = actions.on_diff_panel.clone();
    let review = Rc::new(RefCell::new(move || {
        (on_diff.borrow_mut())(active, DiffPanelAction::Open(None))
    }));
    let (row, action) = overview_action_card(
        app,
        "review-file",
        "Review",
        None,
        Some(flat.len()) == highlight,
        review,
        true,
        Rc::clone(&on_close),
    );
    body = body.with_child(row);
    flat.push(action);

    let on_files_tab = actions.on_open_files_tab.clone();
    let files = Rc::new(RefCell::new(move || (on_files_tab.borrow_mut())()));
    let (row, action) = overview_action_card(
        app,
        "file",
        "Files",
        None,
        Some(flat.len()) == highlight,
        files,
        true,
        Rc::clone(&on_close),
    );
    body = body.with_child(row);
    flat.push(action);

    // The main-work-area terminal panel is gone, so the Terminal row opens
    // the side panel's existing Terminal tab instead of a bottom dock or a
    // workspace pane.
    let on_terminal = actions.on_side_tab.clone();
    let terminal = Rc::new(RefCell::new(move || {
        (on_terminal.borrow_mut())(crate::state::SideTabAction::Add(
            crate::state::SideTabKind::Terminal,
        ))
    }));
    let (row, action) = overview_action_card(
        app,
        "terminal-square",
        "Terminal",
        None,
        Some(flat.len()) == highlight,
        terminal,
        true,
        Rc::clone(&on_close),
    );
    body = body.with_child(row);
    flat.push(action);

    let on_toggle_section = actions.on_toggle_section.clone();

    // HK: every section is built only when it has content, and each one opens
    // with the section rule. The order is the requested launch order:
    // Workflows, Subagents, Artifacts, Side Questions, Background Tasks.
    if !state.workflows.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_WORKFLOWS_KEY);
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for workflow in &state.workflows {
                let on_workflows = actions.on_workflows.clone();
                let run: Rc<RefCell<dyn FnMut()>> =
                    Rc::new(RefCell::new(move || (on_workflows.borrow_mut())()));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    "workflow",
                    &workflow.name,
                    None,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let (block, action) = overview_section_block(
            app,
            state,
            "Workflows",
            state.workflows.len(),
            OVERVIEW_WORKFLOWS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            None,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let mut subagents: Vec<_> = state
        .pane_chat
        .get(&active)
        .map(|pane| pane.sub_agents.values().cloned().collect())
        .unwrap_or_default();
    subagents.sort_by(|left, right| {
        left.description
            .cmp(&right.description)
            .then_with(|| left.child_id.cmp(&right.child_id))
    });
    if state.overview_section_enabled("Subagents") && !subagents.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_SUBAGENTS_KEY);
        let total = subagents.len();
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for subagent in subagents {
                let label = if subagent.description.trim().is_empty() {
                    subagent.subagent_type.clone()
                } else {
                    subagent.description.clone()
                };
                let on_open = actions.on_open_sub_agent.clone();
                let child = subagent.child_id.clone();
                let run: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
                    (on_open.borrow_mut())(active, child.clone())
                }));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let status = subagent.status;
                let (row, action) = overview_action_card_with(
                    app,
                    move |app| {
                        goble_ui::elements::SubAgentStatusCircle::new(status)
                            .with_phase(state.work_dock_phase)
                            .finish()
                    },
                    &label,
                    None,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let (block, action) = overview_section_block(
            app,
            state,
            "Subagents",
            total,
            OVERVIEW_SUBAGENTS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            None,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let artifacts = &state.artifacts;
    if state.overview_section_enabled("Artifacts") && !artifacts.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_ARTIFACTS_KEY);
        let total = artifacts.len();
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for artifact in artifacts.iter().take(4.min(total)) {
                let on_open = actions.on_open_artifact.clone();
                let path = artifact.path.clone();
                let run: Rc<RefCell<dyn FnMut()>> =
                    Rc::new(RefCell::new(move || (on_open.borrow_mut())(path.clone())));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    "file",
                    &artifact.title,
                    None,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_ARTIFACTS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, action) = overview_section_block(
            app,
            state,
            "Artifacts",
            total,
            OVERVIEW_ARTIFACTS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    if state.overview_section_enabled("Side Questions") && !state.side_questions.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_SIDE_QUESTIONS_KEY);
        let total = state.side_questions.len();
        let first = if total <= 4 { 0 } else { total - 4 };
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for question in &state.side_questions[first..] {
                let on_side_tab = actions.on_side_tab.clone();
                let meta = question.active.then(|| "Open".to_string());
                let run: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
                    (on_side_tab.borrow_mut())(SideTabAction::Add(SideTabKind::Agent))
                }));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card(
                    app,
                    "side-question",
                    &question.title,
                    meta,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_SIDE_QUESTIONS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, action) = overview_section_block(
            app,
            state,
            "Side Questions",
            total,
            OVERVIEW_SIDE_QUESTIONS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let tasks: Vec<_> = state
        .pane_background_tasks
        .get(&active)
        .cloned()
        .unwrap_or_default();
    if state.overview_section_enabled("Background Tasks") && !tasks.is_empty() {
        let collapsed = section_collapsed(state, OVERVIEW_TASKS_KEY);
        let total = tasks.len();
        let first = if total <= 4 { 0 } else { total - 4 };
        let mut rows = Vec::new();
        let mut row_actions = Vec::new();
        if !collapsed {
            for task in &tasks[first..] {
                let label = if task.description.trim().is_empty() {
                    "Background task"
                } else {
                    task.description.as_str()
                };
                let running = task.is_running();
                let failed = task.status == goble_core::harness::ToolCallStatus::Error;
                let on_side_tab = actions.on_side_tab.clone();
                let task_id = task.id.clone();
                let run: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
                    (on_side_tab.borrow_mut())(SideTabAction::OpenTaskOutput(task_id.clone()))
                }));
                let selected = Some(flat.len() + row_actions.len() + 1) == highlight;
                let (row, action) = overview_action_card_with(
                    app,
                    move |_app| {
                        StatusMark::new(StatusMarkKind::for_terminal(running, failed)).finish()
                    },
                    label,
                    None,
                    selected,
                    run,
                    true,
                    Rc::clone(&on_close),
                );
                rows.push(row);
                row_actions.push(action);
            }
        }
        let see_all = (total > 4).then(|| {
            overview_section_see_all(
                app,
                state,
                OVERVIEW_TASKS_SEE_ALL,
                actions.on_open_overview_section_page.clone(),
            )
        });
        let (block, action) = overview_section_block(
            app,
            state,
            "Background Tasks",
            total,
            OVERVIEW_TASKS_KEY,
            Rc::clone(&on_toggle_section),
            rows,
            see_all,
        );
        body = body.with_child(block);
        flat.push(action);
        flat.extend(row_actions);
    }

    let scroll = Scrollable::new(body.finish(), Axis::Vertical)
        .with_state(overview_scroll())
        .with_fit_content(true)
        .finish();
    let content = goble_ui::elements::PinnedScrollBody::new(header, scroll).finish();
    let panel = Container::new(content)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(popover::RADIUS)
        .with_padding(EdgeInsets::uniform(popover::PADDING))
        .finish();
    (Rc::new(RefCell::new(panel)), flat)
}
