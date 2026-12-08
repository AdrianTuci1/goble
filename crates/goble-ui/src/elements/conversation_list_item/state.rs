use super::*;

/// Per-card interaction state that must survive the per-frame element rebuild.
/// Owned by the app (a map keyed by conversation id) and shared with the card
/// through `Rc<RefCell<_>>`, so hover / the delete menu persist across frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct AgentCardUi {
    pub hover: bool,
    pub menu_open: bool,
    /// The tray's highlighted row, [`STAR_ROW`] or [`DELETE_ROW`]. The app owns
    /// it with the rest of the card's state so the keyboard selection survives
    /// the rebuild; it is reset when the tray closes.
    pub highlight: usize,
    /// When the pointer reached the row, for the hover card's 800ms dwell.
    /// `None` while the pointer is away.
    pub hover_card_since: Option<std::time::Instant>,
    /// Whether the hover card has finished its dwell and is drawn.
    pub hover_card_open: bool,
    /// How far the hovered title's marquee has crawled, in points.
    pub marquee_offset: f32,
    /// The last frame the marquee advanced on, so it travels at a constant
    /// speed rather than one frame-width per rebuild.
    pub marquee_last: Option<std::time::Instant>,
}

impl AgentCardUi {
    /// Put the tray away with its highlight back on the first row, where the
    /// next open starts.
    pub fn close_menu(&mut self) {
        self.menu_open = false;
        self.highlight = STAR_ROW;
    }
}

impl SidebarDrag {
    /// Forget the whole gesture.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether `id` currently carries the insert marker, and on which side.
    pub fn marker_for(&self, id: &str) -> Option<bool> {
        self.marker
            .as_ref()
            .filter(|(target, _)| target == id)
            .map(|(_, after)| *after)
    }
}

impl SidebarGroupUi {
    /// Put the tray away and reset the keyboard highlight.
    pub fn close_menu(&mut self) {
        self.menu_open = false;
        self.highlight = NO_HIGHLIGHT;
    }
}

impl ConversationListItem {
    /// The tray's first row, which is where opening it puts the highlight.
    pub(super) fn first_menu_row(&self) -> usize {
        if self.on_toggle_star.is_some() {
            STAR_ROW
        } else {
            DELETE_ROW
        }
    }

    /// `index` clamped to a row this card actually draws: a card with no star
    /// action has only the delete row.
    pub(super) fn menu_row(&self, index: usize) -> usize {
        if self.on_toggle_star.is_some() {
            index.min(DELETE_ROW)
        } else {
            DELETE_ROW
        }
    }

    /// The 3-dot control's box. It is pinned to the card's trailing edge —
    /// `dots_inset` in from it — and centred on the row's band, so neither the
    /// title's width nor the menu's height can move it. `None` while the card
    /// draws no control.
    ///
    /// The arithmetic the sidebar relies on: the card's trailing edge sits on
    /// the sidebar's own padding, and the control is `dots_inset` further in, so
    /// `sidebar_padding + dots_inset` is the gap between the dots and the
    /// sidebar's edge.
    pub(super) fn dots_bounds(&self) -> Option<RectF> {
        let (origin, size) = (self.origin?, self.size?);
        self.dots.as_ref()?;
        Some(rectf(
            origin.x() + size.x - self.dots_inset - DOTS_SIZE,
            origin.y() + (self.row_height - DOTS_SIZE) / 2.0,
            DOTS_SIZE,
            DOTS_SIZE,
        ))
    }

    /// The tray's box: hung from the 3-dot control it belongs to, on the
    /// control's right side — a `TRAY_GAP` past the dots and top-aligned with
    /// them — so it opens into the space beside the sidebar instead of over the
    /// cards below. `None` until the tray has been laid out.
    pub(super) fn menu_bounds(&self) -> Option<RectF> {
        let dots = self.dots_bounds()?;
        let menu_size = self.menu_size?;
        self.menu.as_ref()?;
        Some(rectf(
            dots.max_x() + TRAY_GAP,
            dots.min_y(),
            menu_size.x,
            menu_size.y,
        ))
    }

    /// Whether `position` is on the tray's surface — the tray's own box and the
    /// `TRAY_GAP`-wide strip between it and the control. The tray sits a few
    /// points right of the dots, so a pointer walking from the control into the
    /// tray crosses that strip: without it the card would read the crossing as
    /// the pointer leaving and put the tray away before it arrived.
    pub(super) fn pointer_on_menu(&self, position: Vector2F) -> bool {
        let Some(bounds) = self.menu_bounds() else {
            return false;
        };
        let bridge = rectf(
            bounds.min_x() - TRAY_GAP,
            bounds.min_y(),
            TRAY_GAP,
            bounds.height(),
        );
        contains(bounds, position) || contains(bridge, position)
    }

    /// The pointer's position on a mouse event, or `None` for the events that
    /// carry no pointer (keys, focus, scroll).
    pub(super) fn pointer_position(event: &DispatchedEvent) -> Option<Vector2F> {
        match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. }
            | DispatchedEvent::MouseMove { position } => Some(*position),
            _ => None,
        }
    }

    /// Whether the tray's own rows are the ones the event is for. The tray is
    /// anchored below the row and so lies outside the card's own band: gating on
    /// it is what keeps a press on the tray from reaching the row behind it (and
    /// keeps a pointer move on the tray from reading as a pointer that left the
    /// card). A non-pointer event is the tray's to answer: it holds the only
    /// focusable rows of the two.
    pub(super) fn menu_takes_event(&self, event: &DispatchedEvent) -> bool {
        match Self::pointer_position(event) {
            None => true,
            Some(position) => self.pointer_on_menu(position),
        }
    }

    /// The area the row may paint in: the card's content box, which stops at the
    /// content inset on the trailing edge (the text is measured with nothing to
    /// wrap against, so the clip is what cuts it at that inset), and clear of
    /// the control's gutter while the control is drawn. It is the row's own band
    /// only, so the menu below it is not clipped with the row.
    pub(super) fn row_clip(&self, origin: Vector2F, size: Vector2F) -> RectF {
        let content_right = size.x - CARD_CONTENT_INSET;
        let right = if self.dots.is_some() {
            content_right.min(size.x - self.dots_inset - DOTS_SIZE - DOTS_CLEARANCE)
        } else {
            content_right
        };
        rectf(origin.x, origin.y, right.max(0.0), self.row_height)
    }

    /// The menu's star row, or `None` when the card was given no star action.
    /// Starring closes the menu: the choice is made, and the card and the
    /// sidebar's Starred section already show it.
    pub(super) fn star_row(&self, app: &AppContext, selected: bool) -> Option<Box<dyn Element>> {
        let on_toggle = self.on_toggle_star.clone()?;
        let xs = app.theme.spacing_px(SpacingToken::Xs);
        let starred = self.starred;
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(xs)
            .with_child(
                Icon::new(if starred { "star-filled" } else { "star" })
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Text::new(if starred { "Unstar" } else { "Star" })
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_size(12.0)
                    .finish(),
            )
            .finish();
        let ui = Rc::clone(&self.ui);
        Some(
            HoverRow::new(row)
                .with_padding(menu_row_padding(app))
                .with_selected(selected)
                .with_on_click(move || {
                    ui.borrow_mut().close_menu();
                    (on_toggle.borrow_mut())();
                })
                .finish(),
        )
    }

    pub(super) fn delete_row(&self, app: &AppContext, selected: bool) -> Box<dyn Element> {
        let xs = app.theme.spacing_px(SpacingToken::Xs);
        let on_delete = self.on_delete.clone();
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(xs)
            .with_child(
                Icon::new("trash")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Error, app)
                    .finish(),
            )
            .with_child(
                Text::new("Delete conversation")
                    .with_theme_color(ColorToken::Error, app)
                    .with_font_size(12.0)
                    .finish(),
            )
            .finish();
        HoverRow::new(row)
            .with_padding(menu_row_padding(app))
            .with_selected(selected)
            .with_on_click(move || {
                if let Some(cb) = on_delete.as_ref() {
                    (cb.borrow_mut())();
                }
            })
            .finish()
    }

    /// The tray's keys, answered only while it is open: the arrows move the
    /// highlight between its rows, Enter runs the highlighted row and puts the
    /// tray away, and Escape puts it away. A key the tray does not take is left
    /// to the row.
    pub(super) fn menu_key(&mut self, event: &DispatchedEvent) -> bool {
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt || !self.ui.borrow().menu_open {
            return false;
        }
        match key.as_str() {
            "ArrowUp" | "ArrowDown" => {
                let current = self.menu_row(self.ui.borrow().highlight);
                let first = self.first_menu_row();
                let next = if key == "ArrowDown" {
                    (current + 1).min(DELETE_ROW)
                } else {
                    current.saturating_sub(1).max(first)
                };
                self.ui.borrow_mut().highlight = next;
                true
            }
            "Enter" => {
                let highlighted = self.menu_row(self.ui.borrow().highlight);
                self.run_menu_row(highlighted);
                true
            }
            "Escape" => {
                self.ui.borrow_mut().close_menu();
                true
            }
            _ => false,
        }
    }

    /// Run the action of the tray's row `index` and put the tray away: the
    /// keyboard's Enter, which chooses a row the pointer never touched.
    pub(super) fn run_menu_row(&self, index: usize) {
        self.ui.borrow_mut().close_menu();
        let callback = if index == STAR_ROW {
            self.on_toggle_star.clone()
        } else {
            self.on_delete.clone()
        };
        if let Some(cb) = callback {
            (cb.borrow_mut())();
        }
    }
}
