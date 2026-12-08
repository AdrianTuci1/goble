use super::*;

impl Element for SidebarTraySeparator {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = if constraint.max.x.is_finite() {
            constraint.max.x
        } else {
            0.0
        };
        let size = vec2f(
            width,
            SIDEBAR_MENU_SEPARATOR_HEIGHT + 2.0 * SIDEBAR_MENU_SEPARATOR_MARGIN,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rect(
                rectf(
                    origin.x + SIDEBAR_MENU_SEPARATOR_INSET,
                    origin.y + SIDEBAR_MENU_SEPARATOR_MARGIN,
                    (size.x - 2.0 * SIDEBAR_MENU_SEPARATOR_INSET).max(0.0),
                    SIDEBAR_MENU_SEPARATOR_HEIGHT,
                ),
                app.theme.color(ColorToken::Border),
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

impl Element for ConversationListItem {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.ensure_root(app);
        let row = self.row.as_mut().unwrap().layout(constraint, ctx, app);
        self.row_height = row.y;
        // The card is the row: the tray is anchored to the control and takes no
        // room, so opening it never moves the cards around it.
        let size = row;
        self.menu_size = None;
        if let Some(menu) = self.menu.as_ref() {
            let menu_size = menu.borrow_mut().layout(
                SizeConstraint::loose(vec2f(TRAY_MAX_WIDTH, 400.0)),
                ctx,
                app,
            );
            self.menu_size = Some(menu_size);
        }
        // The control's box is fixed, so it is laid out tight and placed by
        // `paint` rather than by any parent's cursor.
        if let Some(dots) = self.dots.as_mut() {
            let _ = dots.layout(SizeConstraint::tight(vec2f(DOTS_SIZE, DOTS_SIZE)), ctx, app);
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };

        // The card's band, then everything inside it clipped to the card so a
        // long one-line title or path is cut at the card's right edge instead of
        // spilling into the main area.
        let card = rectf(origin.x, origin.y, size.x, size.y);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(card, self.bg, 0.0);
            renderer.clip_rect(card);
        }

        // The row stops at the content's trailing edge, and short of the control
        // too while the control is drawn, so the title is cut at the inset rather
        // than painted over the band's edge or under the dots. The menu and the
        // control are painted past that clip — inside the card's own, which
        // keeps them within the surface they belong to.
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.clip_rect(self.row_clip(origin, size));
        }
        if let Some(row) = self.row.as_mut() {
            row.paint(origin, ctx, app);
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }
        if let Some(bounds) = self.dots_bounds() {
            if let Some(dots) = self.dots.as_mut() {
                dots.paint(vec2f(bounds.min_x(), bounds.min_y()), ctx, app);
            }
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }

        // The tray, in its own card below the control. It is painted here so a
        // caller that paints the card alone still draws its tray, and queued
        // into the frame's last paint layer with the same element so the cards
        // painted after this one cannot cover it: the two paints are the same
        // card at the same place, and the second one is the frame's last.
        if let Some(bounds) = self.menu_bounds() {
            if let Some(menu) = self.menu.as_ref() {
                let at = vec2f(bounds.min_x(), bounds.min_y());
                menu.borrow_mut().paint(at, ctx, app);
                app.hover_chips
                    .borrow_mut()
                    .push_shared(at, Rc::clone(menu));
            }
        }

        // Fade the trailing edge of the content until the 3-dot menu appears
        // (the row is then clipped clear of the dots). It ends on the content's
        // own edge, so the cut the row's clip makes there is a fade rather than
        // a hard line. Skip while the menu is open so the fade never covers the
        // delete button.
        let ui = self.ui.borrow();
        if !ui.hover && !ui.menu_open {
            let fade_w = 24.0_f32;
            let content_width = size.x - CARD_CONTENT_INSET;
            if content_width > fade_w {
                let rect = rectf(origin.x + content_width - fade_w, origin.y, fade_w, size.y);
                if let Some(renderer) = ctx.renderer.as_mut() {
                    renderer.fill_rect_fade_right(rect, self.bg, 0.0);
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
        self.ensure_root(app);
        let bounds = match self.bounds() {
            Some(b) => b,
            None => return false,
        };

        // The tray's keys are its own while it is open; every other key and
        // every key while it is closed reaches the row.
        if self.menu_key(event) {
            return true;
        }

        // Let the 3-dot control first (it is painted over the row and its
        // gutter is its own), then the tray's rows, then the row: otherwise the
        // card itself would swallow the click. The tray is anchored outside the
        // card's band, so only the events that land on it go to it.
        if let Some(dots) = self.dots.as_mut() {
            if dots.dispatch_event(event, ctx, app) {
                return true;
            }
        }
        let takes_menu = self.menu_takes_event(event);
        if let Some(menu) = self.menu.as_mut() {
            if takes_menu && menu.borrow_mut().dispatch_event(event, ctx, app) {
                return true;
            }
        }
        if let Some(row) = self.row.as_mut() {
            if row.dispatch_event(event, ctx, app) {
                return true;
            }
        }

        if let DispatchedEvent::MouseMove { position } = event {
            // A pointer on the tray is still on the card: the tray is the
            // control's own surface, and reading it as "left the card" would put
            // the tray away as soon as the pointer reached it.
            let inside = contains(bounds, *position) || self.menu_takes_event(event);
            let mut ui = self.ui.borrow_mut();
            ui.hover = inside;
            if !inside {
                ui.close_menu();
            }
            return false;
        }

        let on_select = self.on_select.clone();
        let mut select = move || {
            if let Some(cb) = on_select.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut select)
    }
}

pub fn card_bounds(item: &ConversationListItem) -> Option<RectF> {
    item.bounds()
}

impl Element for SidebarIconButton {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.ensure_root(app);
        let tight = SizeConstraint::tight(vec2f(self.button_size, self.button_size));
        let _ = self.child.as_mut().unwrap().layout(tight, ctx, app);
        let _ = constraint;
        self.size = Some(vec2f(self.button_size, self.button_size));
        vec2f(self.button_size, self.button_size)
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        if let Some((cell, key)) = &self.hover_key {
            let hovered = ctx.hovered(bounds);
            let mut cell = cell.borrow_mut();
            if hovered {
                *cell = Some(key.clone());
            } else if cell.as_deref() == Some(key.as_str()) {
                *cell = None;
            }
        }
        if self.hovered {
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.fill_rounded_rect(
                    bounds,
                    app.theme.color(ColorToken::Hover),
                    self.radius.unwrap_or_else(|| app.theme.radius_px()),
                );
            }
        }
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
        let _ = app;
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let on_click = self.on_click.clone();
        let mut run = move || {
            if let Some(cb) = on_click.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut run)
    }
}

impl Element for SidebarGroupRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // The label cell the strip leaves: the content width less the leading
        // slot, both gaps and the strip. A row that is not showing its strip
        // gives the label the whole run, like DSH's flex row.
        let strip = self.strip_width();
        let trailing = if strip > 0.0 {
            strip + SIDEBAR_LABEL_GAP
        } else {
            0.0
        };
        let label_width = if constraint.max.x.is_finite() {
            Some(
                (constraint.max.x
                    - 2.0 * SIDEBAR_PAINT_INSET
                    - SIDEBAR_ROW_PADDING_START
                    - SIDEBAR_ROW_PADDING_END
                    - if false {
                        0.0
                    } else {
                        SIDEBAR_LEADING_SLOT_W + SIDEBAR_LABEL_GAP
                    }
                    - trailing)
                    .max(0.0),
            )
        } else {
            None
        };
        self.ensure_root(app, label_width);
        let size = self.child.as_mut().unwrap().layout(constraint, ctx, app);
        self.size = Some(size);
        self.tray_size = None;
        if let Some(tray) = self.tray.as_ref() {
            let tray_size = tray.borrow_mut().layout(
                SizeConstraint::loose(vec2f(SIDEBAR_MENU_MAX_WIDTH, 400.0)),
                ctx,
                app,
            );
            self.tray_size = Some(tray_size);
        }
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        if let Some((cell, key)) = &self.hover_key {
            let hovered = ctx.hovered(bounds);
            let mut cell = cell.borrow_mut();
            if hovered {
                *cell = Some(key.clone());
            } else if cell.as_deref() == Some(key.as_str()) {
                *cell = None;
            }
        }
        let menu_open = self.menu_open();
        let card = rectf(
            origin.x + SIDEBAR_PAINT_INSET,
            origin.y,
            (size.x - 2.0 * SIDEBAR_PAINT_INSET).max(0.0),
            size.y,
        );
        if let Some(renderer) = ctx.renderer.as_mut() {
            let fill = if menu_open {
                Some(ColorToken::Selected)
            } else if self.hovered {
                Some(ColorToken::Hover)
            } else {
                None
            };
            if let Some(token) = fill {
                renderer.fill_rounded_rect(card, app.theme.color(token), SIDEBAR_ROW_RADIUS);
            }
            renderer.clip_rect(card);
        }
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }
        // The strip's glyphs, painted after the label so they sit above it and
        // read muted at rest, primary while the pointer is on the control.
        for (kind, glyph, hit) in self.quick_action_boxes() {
            let icon = match kind {
                WorkspaceQuick::More => SIDEBAR_ICON_ELLIPSIS,
                WorkspaceQuick::NewSession => SIDEBAR_ICON_NEW_CHAT,
            };
            let icon_size = match kind {
                WorkspaceQuick::More => SIDEBAR_ACTION_SLOT,
                WorkspaceQuick::NewSession => SIDEBAR_QUICK_ICON,
            };
            let ink = if ctx.hovered(hit) {
                ColorToken::Text
            } else {
                ColorToken::Muted
            };
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.draw_icon(
                    vec2f(
                        glyph.min_x() + (SIDEBAR_QUICK_SLOT - icon_size) / 2.0,
                        glyph.min_y() + (SIDEBAR_LEADING_SLOT_H - icon_size) / 2.0,
                    ),
                    icon,
                    icon_size,
                    app.theme.color(ink),
                );
            }
        }
        // The tray reports itself and its surface to the window's open-menu
        // registry and paints inside a menu surface, so its own hover survives
        // while the rest of the window is gated.
        if let Some(tray_bounds) = self.tray_bounds() {
            if let Some(tray) = self.tray.as_ref() {
                let at = vec2f(tray_bounds.min_x(), tray_bounds.min_y());
                let mut surfaces = vec![tray_bounds];
                surfaces.extend(self.tray_corridor());
                app.open_menus.report(
                    WORKSPACE_TRAY_MENU_ID,
                    self.tray_close(),
                    surfaces,
                    MenuPointer::Paint,
                );
                if let Some(anchor) = self.tray_anchor() {
                    app.open_menus.report_anchor(WORKSPACE_TRAY_MENU_ID, anchor);
                }
                ctx.enter_menu_surface();
                tray.borrow_mut().paint(at, ctx, app);
                app.hover_chips
                    .borrow_mut()
                    .push_shared(at, Rc::clone(tray));
                ctx.leave_menu_surface();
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
        if self.child.is_none() {
            self.ensure_root(app, None);
        }
        let Some(bounds) = self.bounds() else {
            return false;
        };

        if self.menu_key(event) {
            return true;
        }

        // The strip's own controls take the press before the row does: the
        // dots toggle the tray, the create control starts a conversation. Only
        // the press acts (the release is consumed with it) so the row's own
        // toggle never fires from the same click.
        if self.showing_actions() {
            if let Some(position) = pointer_position(event) {
                for (kind, _, hit) in self.quick_action_boxes() {
                    if !contains(hit, position) {
                        continue;
                    }
                    match event {
                        DispatchedEvent::MouseDown { .. } => {
                            match kind {
                                WorkspaceQuick::More => self.toggle_menu(app),
                                WorkspaceQuick::NewSession => {
                                    if let Some(callback) = self.on_create_session.clone() {
                                        (callback.borrow_mut())();
                                    }
                                }
                            }
                            return true;
                        }
                        DispatchedEvent::MouseUp { .. } => return true,
                        _ => {}
                    }
                }
            }
        }

        if self.menu_open() {
            let takes_menu = self.menu_takes_event(event);
            if takes_menu {
                if let Some(tray) = self.tray.as_mut() {
                    if tray.borrow_mut().dispatch_event(event, ctx, app) {
                        return true;
                    }
                }
            }
            // A press on the row itself (outside the tray) dismisses the tray
            // first: the row underneath is a toggle, and running it while the
            // menu is up would read as two actions from one click. Only the
            // press is handled here — moves still reach the rows, and a press
            // anywhere else in the window is the root view's outside-dismiss
            // (it runs the tray's reported close handle).
            let press = matches!(
                event,
                DispatchedEvent::MouseDown { .. } | DispatchedEvent::MouseUp { .. }
            );
            let inside_row = pointer_position(event).is_some_and(|at| contains(bounds, at));
            if press && inside_row {
                self.ui.borrow_mut().close_menu();
                return true;
            }
        }

        if let Some(child) = self.child.as_mut() {
            if child.dispatch_event(event, ctx, app) {
                return true;
            }
        }

        let on_click = self.on_click.clone();
        let mut run = move || {
            if let Some(cb) = on_click.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut run)
    }
}

/// A 32pt sidebar action row (the "New conversation" entry point): a leading
/// glyph and a label, hovering like a group row.
///
/// Its painted card is inset from the row's own box by [`SIDEBAR_PAINT_INSET`]
/// like the list rows, so it lines up with them; a caller that wants the row to

impl Element for SidebarActionRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.ensure_root(app);
        let size = self.child.as_mut().unwrap().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        if let Some((cell, key)) = &self.hover_key {
            let hovered = ctx.hovered(bounds);
            let mut cell = cell.borrow_mut();
            if hovered {
                *cell = Some(key.clone());
            } else if cell.as_deref() == Some(key.as_str()) {
                *cell = None;
            }
        }
        let card = rectf(
            origin.x + self.paint_inset,
            origin.y,
            (size.x - 2.0 * self.paint_inset).max(0.0),
            size.y,
        );
        if let Some(renderer) = ctx.renderer.as_mut() {
            let fill = if self.selected {
                // Owner: a selected action reads in its hover tone at rest,
                // and INVERTS under the pointer (the selected tone).
                Some(if self.hovered {
                    ColorToken::Selected
                } else {
                    ColorToken::Hover
                })
            } else if self.hovered {
                Some(ColorToken::Hover)
            } else {
                None
            };
            if let Some(token) = fill {
                renderer.fill_rounded_rect(card, app.theme.color(token), SIDEBAR_ROW_RADIUS);
            }
            if self.selected {
                // The selected action chip carries its own 1 px casing.
                renderer.stroke_rect(
                    card,
                    app.theme.color(ColorToken::Border),
                    1.0,
                    SIDEBAR_ROW_RADIUS,
                );
            }
            renderer.clip_rect(card);
        }
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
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
        let _ = app;
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let on_click = self.on_click.clone();
        let mut run = move || {
            if let Some(cb) = on_click.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut run)
    }
}

impl Element for SidebarSessionRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // One trailing width in every state, so the title cell (and the baked
        // ellipsis built from `title_width`) cannot reflow between rest, hover
        // and tray-open.
        let trailing_width = self.trailing_slot();
        let title_width = if constraint.max.x.is_finite() {
            Some(
                (constraint.max.x
                    - 2.0 * SIDEBAR_PAINT_INSET
                    - SIDEBAR_ROW_PADDING_START
                    - SIDEBAR_ROW_PADDING_END
                    - if self.leading_mark {
                        SIDEBAR_LEADING_SLOT_W + SIDEBAR_LABEL_GAP
                    } else {
                        0.0
                    }
                    - 6.0
                    - trailing_width
                    // A remote title shares its cell with the cloud after it,
                    // so the text clips before the icon instead of under it.
                    - self.title_cloud_slot())
                .max(0.0),
            )
        } else {
            None
        };
        self.title_width = title_width.unwrap_or(0.0);
        // The hover card's dwell and the title's marquee both run on the frame
        // clock the row's hover keeps awake (`RootView::wants_animation`).
        {
            let mut ui = self.ui.borrow_mut();
            if self.hovered && !ui.menu_open {
                let now = std::time::Instant::now();
                let since = *ui.hover_card_since.get_or_insert(now);
                if now.duration_since(since).as_millis() >= 800 {
                    ui.hover_card_open = true;
                }
                let overflow = measure_text(
                    &self.title,
                    SIDEBAR_TITLE_SIZE,
                    SIDEBAR_TITLE_LINE,
                    f32::INFINITY,
                )
                .x - self.title_width.max(0.0).min(f32::MAX);
                if overflow > 8.0 {
                    let last = ui.marquee_last.unwrap_or(now);
                    let dt = now.duration_since(last).as_secs_f32();
                    ui.marquee_offset = (ui.marquee_offset + dt * 30.0).min(overflow + 8.0);
                    ui.marquee_last = Some(now);
                }
            } else {
                ui.hover_card_since = None;
                ui.hover_card_open = false;
                ui.marquee_offset = 0.0;
                ui.marquee_last = None;
            }
        }
        self.ensure_root(app, title_width);
        let size = self.child.as_mut().unwrap().layout(constraint, ctx, app);
        self.row_size = Some(size);
        self.hover_card_size = None;
        if self.hover_card.is_some() {
            let card_size = self.hover_card.as_ref().unwrap().borrow_mut().layout(
                SizeConstraint::loose(vec2f(HOVER_CARD_WIDTH, 400.0)),
                ctx,
                app,
            );
            self.hover_card_size = Some(card_size);
        }
        self.size = Some(size);
        self.tray_size = None;
        if let Some(tray) = self.tray.as_ref() {
            let tray_size = tray.borrow_mut().layout(
                SizeConstraint::loose(vec2f(SIDEBAR_MENU_MAX_WIDTH, 400.0)),
                ctx,
                app,
            );
            self.tray_size = Some(tray_size);
        }
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        if let Some((cell, key)) = &self.hover_key {
            let hovered = ctx.hovered(bounds);
            let mut cell = cell.borrow_mut();
            if hovered {
                *cell = Some(key.clone());
            } else if cell.as_deref() == Some(key.as_str()) {
                *cell = None;
            }
        }
        let menu_open = self.ui.borrow().menu_open;
        let card = rectf(
            origin.x + SIDEBAR_PAINT_INSET,
            origin.y,
            (size.x - 2.0 * SIDEBAR_PAINT_INSET).max(0.0),
            size.y,
        );
        // The row a drag was lifted from reads as a raised card above the list.
        let drag_source = self.drag.as_ref().is_some_and(|drag| {
            let drag = drag.borrow();
            drag.active && drag.press.as_ref().is_some_and(|press| press.id == self.id)
        });
        if let Some(renderer) = ctx.renderer.as_mut() {
            let fill = if drag_source {
                Some(ColorToken::SurfaceRaised)
            } else if self.selected || menu_open {
                Some(ColorToken::Selected)
            } else if self.hovered {
                Some(ColorToken::Hover)
            } else {
                None
            };
            if let Some(token) = fill {
                renderer.fill_rounded_rect(card, app.theme.color(token), SIDEBAR_ROW_RADIUS);
            }
            if drag_source {
                renderer.stroke_rect(
                    card,
                    app.theme.color(ColorToken::Border),
                    1.0,
                    SIDEBAR_ROW_RADIUS,
                );
            }
            if self.focus {
                renderer.stroke_rect(
                    rectf(
                        card.min_x() + 1.0,
                        card.min_y() + 1.0,
                        card.width() - 2.0,
                        card.height() - 2.0,
                    ),
                    app.theme.color(ColorToken::Focus),
                    2.0,
                    SIDEBAR_ROW_RADIUS,
                );
            }
            renderer.clip_rect(card);
        }
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
        // The hover strip's glyphs: muted until the pointer is on one, primary
        // while it is (DSH's `iconButton` ink ramp). Painted after the row's own
        // content so they sit over the cell the title keeps clear of.
        for (kind, glyph, hit) in self.quick_action_boxes() {
            let (icon, icon_size) = match kind {
                SessionQuick::More => (SIDEBAR_ICON_ELLIPSIS, SIDEBAR_ACTION_SLOT),
                SessionQuick::Archive => (
                    if self.archived {
                        SIDEBAR_ICON_UNARCHIVE
                    } else {
                        SIDEBAR_ICON_ARCHIVE
                    },
                    SIDEBAR_QUICK_ICON,
                ),
                SessionQuick::Pin => (
                    if self.starred {
                        SIDEBAR_ICON_PIN_FILL
                    } else {
                        SIDEBAR_ICON_PIN_OUTLINE
                    },
                    SIDEBAR_QUICK_ICON,
                ),
            };
            let ink = if ctx.hovered(hit) {
                ColorToken::Text
            } else {
                ColorToken::Muted
            };
            if let Some(renderer) = ctx.renderer.as_mut() {
                let inset = (SIDEBAR_QUICK_SLOT - icon_size) / 2.0;
                renderer.draw_icon(
                    vec2f(glyph.min_x() + inset, glyph.min_y() + inset),
                    icon,
                    icon_size,
                    app.theme.color(ink),
                );
            }
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }
        // The insert marker: a 2pt rule plus the DSH arrow head.
        let marker = self
            .drag
            .as_ref()
            .and_then(|drag| drag.borrow().marker_for(&self.id));
        if let Some(after) = marker {
            let y = if after {
                origin.y + size.y - 1.0
            } else {
                origin.y
            };
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.fill_rect(
                    rectf(card.min_x(), y - 1.0, card.width(), 2.0),
                    app.theme.color(ColorToken::Focus),
                );
                renderer.draw_icon(
                    vec2f(card.min_x() + 2.0, y - 7.0),
                    SIDEBAR_ICON_TRIANGLE_RIGHT,
                    14.0,
                    app.theme.color(ColorToken::Focus),
                );
            }
        }
        // The hover card sits beside the row, over the main content, queued
        // into the frame's top layer with the tray. Its left edge is 8pt off the
        // row's painted fill (not its layout box), matching the web's card.
        if let (Some(card), Some(card_size)) = (self.hover_card.as_ref(), self.hover_card_size) {
            let at = vec2f(origin.x + size.x - SIDEBAR_PAINT_INSET + 8.0, origin.y);
            card.borrow_mut().paint(at, ctx, app);
            let _ = card_size;
            app.hover_chips
                .borrow_mut()
                .push_shared(at, Rc::clone(card));
        }
        // The tray, queued into the frame's top layer so nothing painted after
        // this row can cover it. While it is up it reports itself and its
        // surface to the window's open-menu registry, and paints inside a menu
        // surface so its own hover survives the gate the root view applies to
        // everything the menu covers.
        if let Some(tray_bounds) = self.tray_bounds() {
            if let Some(tray) = self.tray.as_ref() {
                let at = vec2f(tray_bounds.min_x(), tray_bounds.min_y());
                let mut surfaces = vec![tray_bounds];
                surfaces.extend(self.tray_corridor());
                app.open_menus.report(
                    SESSION_TRAY_MENU_ID,
                    self.tray_close(),
                    surfaces,
                    MenuPointer::Paint,
                );
                if let Some(anchor) = self.tray_anchor() {
                    app.open_menus.report_anchor(SESSION_TRAY_MENU_ID, anchor);
                }
                ctx.enter_menu_surface();
                tray.borrow_mut().paint(at, ctx, app);
                app.hover_chips
                    .borrow_mut()
                    .push_shared(at, Rc::clone(tray));
                ctx.leave_menu_surface();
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
        if self.child.is_none() {
            self.ensure_root(app, None);
        }
        let Some(bounds) = self.bounds() else {
            return false;
        };

        if self.menu_key(event) {
            return true;
        }

        // The hover strip's own controls take the press before the row does:
        // the dots open or close the tray, Archive and Pin run their durable
        // actions. Only the press acts (the release is consumed with it), so the
        // row's own click never fires from the same click and the tray never
        // toggles twice.
        if self.hovered || self.ui.borrow().menu_open {
            for (kind, _, hit) in self.quick_action_boxes() {
                if !pointer_inside(event, hit) {
                    continue;
                }
                match event {
                    DispatchedEvent::MouseDown { .. } => {
                        match kind {
                            SessionQuick::More => {
                                let open = self.ui.borrow().menu_open;
                                if open {
                                    // Closing through the registry runs the same
                                    // close handle every other dismissal path
                                    // uses (and drops the ui borrow first, so the
                                    // handle can take it).
                                    app.open_menus.close();
                                } else {
                                    app.open_menus.open(SESSION_TRAY_MENU_ID, self.tray_close());
                                    let mut ui = self.ui.borrow_mut();
                                    if !ui.menu_open {
                                        ui.menu_open = true;
                                        // DSH opens the menu unfilled; the first
                                        // arrow key enters the row walk.
                                        ui.highlight = NO_HIGHLIGHT;
                                    }
                                }
                            }
                            SessionQuick::Archive => {
                                if let Some(callback) = self.on_quick_archive.clone() {
                                    (callback.borrow_mut())();
                                }
                            }
                            SessionQuick::Pin => {
                                if let Some(callback) = self.on_quick_pin.clone() {
                                    (callback.borrow_mut())();
                                }
                            }
                        }
                        return true;
                    }
                    DispatchedEvent::MouseUp { .. } => return true,
                    _ => {}
                }
            }
        }
        if self.ui.borrow().menu_open {
            let takes_menu = self.menu_takes_event(event);
            if takes_menu {
                if let Some(tray) = self.tray.as_mut() {
                    if tray.borrow_mut().dispatch_event(event, ctx, app) {
                        return true;
                    }
                }
            }
        }

        // Drag reorder: the press arms the gesture, travel past the slop turns
        // it into a drag, and the release on a row reports the drop.
        if let Some(drag_cell) = self.drag.clone() {
            if let Some(handled) = self.handle_drag(event, bounds, &drag_cell, app) {
                return handled;
            }
        }

        if let Some(child) = self.child.as_mut() {
            if child.dispatch_event(event, ctx, app) {
                return true;
            }
        }

        let on_click = self.on_click.clone();
        let mut run = move || {
            if let Some(cb) = on_click.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut run)
    }
}

/// Cut `text` to at most `max_lines` wrapped lines at `max_width`, ending the
/// last line in an ellipsis when anything had to go.
///
/// [`Text`] wraps at its measured width but only clamps its *box* height, so a
/// run that needs more lines than the clamp still paints the overflow. The
/// hover card's title wraps two lines the way the web clamps it with CSS, so
/// the cut is made here in the builder: the line count comes from the same
/// wrapper the renderer draws with ([`wrapped_lines`]), and the longest prefix
/// whose wrapped form *plus* the ellipsis still fits the line budget is kept.
pub(crate) fn clamp_to_lines(
    text: &str,
    font_size: f32,
    line_height: f32,
    max_width: f32,
    max_lines: usize,
) -> String {
    let lines_for = |candidate: &str| {
        wrapped_lines(
            candidate,
            font_size,
            line_height,
            max_width,
            FontWeight::Regular,
            FontFamily::System,
            false,
        )
        .len()
    };
    if lines_for(text) <= max_lines {
        return text.to_string();
    }
    // The wrap only ever gains lines as the run grows, so the longest prefix
    // that fits with the ellipsis can be binary-searched.
    let chars: Vec<char> = text.chars().collect();
    let fits = |len: usize| {
        let mut candidate: String = chars[..len].iter().collect();
        candidate.push('…');
        lines_for(&candidate) <= max_lines
    };
    let (mut low, mut high) = (0usize, chars.len());
    while low < high {
        let mid = (low + high + 1) / 2;
        if fits(mid) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut kept: String = chars[..low].iter().collect();
    kept.push('…');
    kept
}

/// One row's hover card: the full title, the directory it works in, its
/// relative time and its live status. The card is drawn beside the row by the
/// frame's top layer, so it can reach over the main content the way DSH's does.
///
/// The card is a fixed 244pt wide box: the column stretches its children to the
/// content width and the title wraps to two lines (ellipsized past that), so a
/// long conversation name can never widen the card past its canvas slot.
pub(super) fn sidebar_hover_card(
    app: &AppContext,
    title: &str,
    directory: Option<&str>,
    time_label: &str,
    status: ConversationStatus,
    archived: bool,
) -> Box<dyn Element> {
    let inner_width = HOVER_CARD_WIDTH - 2.0 * HOVER_CARD_PADDING;
    let title_text = clamp_to_lines(
        title,
        SIDEBAR_TITLE_SIZE,
        SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE,
        inner_width,
        2,
    );
    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(8.0)
        .with_child(
            Text::new(title_text)
                .with_font_size(SIDEBAR_TITLE_SIZE)
                .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                .with_max_lines(2)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        );
    if let Some(directory) = directory {
        column = column.with_child(
            Text::new(truncate_with_ellipsis(
                &abbreviate_home(directory),
                SIDEBAR_MUTED_SIZE,
                SIDEBAR_MUTED_LINE,
                inner_width,
            ))
            .with_font_size(SIDEBAR_MUTED_SIZE)
            .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
            .with_max_lines(1)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        );
    }
    column = column.with_child(
        Text::new(time_label.to_string())
            .with_font_size(SIDEBAR_MUTED_SIZE)
            .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    );
    let status_label = match status {
        ConversationStatus::Running => Some(("Running", ColorToken::Muted)),
        ConversationStatus::Waiting => Some(("Waiting for you", ColorToken::Warning)),
        // 1388: the finished state is one simple dot in the live Appearance
        // accent — the card is context, not a success badge or a check icon.
        ConversationStatus::Success => Some(("Done", ColorToken::Accent)),
        ConversationStatus::Error => Some(("The last turn failed", ColorToken::Error)),
        _ => None,
    };
    if let Some((label, color)) = status_label {
        let mut line = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(sidebar_status_dot(color, app));
        line = line.with_child(
            Text::new(label.to_string())
                .with_font_size(SIDEBAR_MUTED_SIZE)
                .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
        column = column.with_child(line.finish());
    }
    if archived {
        column = column.with_child(
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(8.0)
                .with_child(
                    Icon::new("archive")
                        .with_size(12.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_child(
                    Text::new("Archived".to_string())
                        .with_font_size(SIDEBAR_MUTED_SIZE)
                        .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .finish(),
        );
    }
    ConstrainedBox::new(
        Container::new(column.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_border(app.theme.color(ColorToken::Border).into())
            .with_corner_radius(12.0)
            .with_padding(EdgeInsets::new(
                HOVER_CARD_PADDING,
                12.0,
                HOVER_CARD_PADDING,
                12.0,
            ))
            .finish(),
    )
    .with_width(HOVER_CARD_WIDTH)
    .finish()
}

impl SidebarMarqueeTitle {
    pub(super) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for SidebarMarqueeTitle {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = if self.width > 0.0 {
            self.width.min(constraint.max.x)
        } else {
            constraint.max.x
        };
        let size = vec2f(width, SIDEBAR_TITLE_LINE);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.clip_rect(bounds);
            renderer.draw_text(
                vec2f(origin.x - self.offset, origin.y),
                self.text.clone(),
                SIDEBAR_TITLE_SIZE,
                app.theme.color(ColorToken::Text),
                f32::INFINITY,
                SIDEBAR_TITLE_LINE,
            );
            renderer.pop_clip();
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

impl Element for SidebarList {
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
        if self.child.dispatch_event(event, ctx, app) {
            return true;
        }
        if matches!(event, DispatchedEvent::MouseUp { .. }) {
            let mut drag = self.drag.borrow_mut();
            if drag.active || drag.press.is_some() {
                drag.clear();
            }
        }
        false
    }
}
