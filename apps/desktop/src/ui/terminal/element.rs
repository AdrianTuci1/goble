//! The [`Element`] impl: the pane's layout, painting and event dispatch.

use goble_terminal::{MouseAction, MouseButton};
use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::Vector2F;

use super::mouse_button;
use super::TerminalView;

impl Element for TerminalView {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.rebuild(app, constraint);
        let width = constraint.max.x.max(constraint.min.x);
        // Fill the viewport height so the pane is a solid, clickable surface.
        let height = constraint.max.y.max(constraint.min.y);
        let size = Vector2F::new(width, height);
        if let Some(root) = self.root.as_mut() {
            root.layout(
                SizeConstraint::new(Vector2F::zero(), Vector2F::new(width, height)),
                ctx,
                app,
            );
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(root) = self.root.as_mut() {
            root.paint(origin, ctx, app);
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
        // The bar's open menus are painted by the frame's last layer, outside
        // this tree and over the shell's output. Give a pointer or wheel that
        // lands on one of their rects to the panel before the block view
        // behind it: a press on a slash row belongs to the row, not to the
        // block the card covers, and a wheel over the transcript keeps the
        // transcript's scroll.
        if let Some(overlay) = self.composer_overlay.clone() {
            let panel = match event {
                DispatchedEvent::MouseDown { position, .. }
                | DispatchedEvent::MouseUp { position, .. }
                | DispatchedEvent::MouseMove { position } => overlay.borrow().panel_at(*position),
                DispatchedEvent::Scroll { position, .. } => match position {
                    Some(position) => overlay.borrow().panel_at(*position),
                    None => overlay.borrow().panel(),
                },
                _ => None,
            };
            if let Some(panel) = panel {
                let consumed = panel.borrow_mut().dispatch_event(event, ctx, app);
                if !matches!(event, DispatchedEvent::Scroll { .. }) || consumed {
                    return true;
                }
            }
        }
        match event {
            DispatchedEvent::MouseDown { position, button } => {
                if let Some(bounds) = self.bounds() {
                    if !contains(bounds, *position) {
                        return false;
                    }
                } else {
                    return false;
                }
                (self.on_activate.borrow_mut())(self.pane_id);
                // The shared input bar is a child of the pane and owns its own
                // gestures — its editor, its footer buttons and the menus those
                // buttons open (which paint above the bar, so a bounds test on
                // the bar alone would miss them). A click it does not take is a
                // click on the shell, handled below. The bar's editor is
                // configured not to blur on a click outside it (the rich input
                // is the pane's only typing surface), so a click on the output
                // leaves the keyboard where it is.
                if let Some(root) = self.root.as_mut() {
                    if root.dispatch_event(event, ctx, app) {
                        return true;
                    }
                }
                // A click on a conversation card reopens that conversation's
                // agent view. The card sits on top of the grid, so it consumes
                // the press instead of reporting it to the program. (The card's
                // own probe never consumes a click, so it was checked here.)
                if let Some(conversation_id) = self.card_at(*position) {
                    (self.on_open_agent_view.borrow_mut())(self.pane_id, conversation_id);
                    return true;
                }
                let Some(button) = mouse_button(*button) else {
                    return true;
                };
                // A right press is the pane's context menu, hung from the
                // point it landed on. It is not a click on the shell: no
                // selection or caret is made or cleared.
                if button == MouseButton::Right {
                    self.last_cell = self.cell_at(*position);
                    self.pressed = Some(button);
                    self.press_position = Some(*position);
                    self.open_context_menu(app, *position);
                    return true;
                }
                // A primary press focuses the pane and clears whatever the
                // previous gesture selected. It does not make a new selection
                // or draw a caret: only a drag that travels does that.
                if button == MouseButton::Left && self.mouse_selects() {
                    self.terminal.borrow_mut().clear_selection(self.pane_id);
                    self.pressed = Some(button);
                    self.press_position = Some(*position);
                    self.last_cell = self.cell_at(*position);
                    return true;
                }
                if let Some(cell) = self.cell_at(*position) {
                    self.last_cell = Some(cell);
                    self.pressed = Some(button);
                    self.report_mouse(MouseAction::Press(button), cell);
                }
                true
            }
            DispatchedEvent::MouseUp { position, button } => {
                // The bar's own gesture (its buttons fire on release) if the
                // release is over it; otherwise the release is the grid's.
                if let Some(root) = self.root.as_mut() {
                    if root.dispatch_event(event, ctx, app) {
                        return true;
                    }
                }
                // The right press was the context menu, not a program report:
                // release it without sending the pty an unbalanced button-up.
                if mouse_button(*button) == Some(MouseButton::Right)
                    && self.pressed == Some(MouseButton::Right)
                {
                    self.pressed = None;
                    self.press_position = None;
                    return true;
                }
                if mouse_button(*button) == Some(MouseButton::Left) {
                    let cells = self.end_mouse_selection();
                    let blocks = self.end_block_mouse_selection();
                    if cells || blocks {
                        // A drag ends in a copy, the way grok-build's selection
                        // does: releasing the button puts what the drag covered
                        // on the clipboard without a Cmd+C. The highlight stays.
                        self.copy_dragged_selection();
                        self.pressed = None;
                        self.press_position = None;
                        self.last_cell = self.cell_at(*position).or(self.last_cell);
                        return true;
                    }
                    // A press with no travel is a click. It still resolves a
                    // double/triple click into a word or line, but a single
                    // click leaves no selection, caret or insertion cell.
                    if self.pressed == Some(MouseButton::Left) {
                        if let Some(origin) = self.press_position.take() {
                            let clicked = if self.cell_at(origin).is_some() {
                                self.begin_mouse_selection(origin)
                            } else {
                                self.begin_block_mouse_selection(origin)
                            };
                            if clicked {
                                let count = self
                                    .terminal
                                    .borrow()
                                    .pane_ui(self.pane_id)
                                    .and_then(|ui| ui.last_click)
                                    .map_or(1, |click| click.count);
                                let _ = self.end_mouse_selection();
                                let _ = self.end_block_mouse_selection();
                                if count >= 2 {
                                    self.copy_dragged_selection();
                                } else {
                                    self.terminal.borrow_mut().clear_selection(self.pane_id);
                                }
                                self.pressed = None;
                                self.last_cell = self.cell_at(*position).or(self.last_cell);
                                return true;
                            }
                        }
                    }
                    self.pressed = None;
                    self.press_position = None;
                }
                // A release is reported even when the pointer has already left
                // the pane: the program is still holding the button down.
                let Some(cell) = self.cell_at(*position).or(self.last_cell) else {
                    return false;
                };
                self.last_cell = Some(cell);
                self.pressed = None;
                if let Some(button) = mouse_button(*button) {
                    self.report_mouse(MouseAction::Release(button), cell);
                }
                true
            }
            DispatchedEvent::MouseMove { position } => {
                self.pointer = Some(*position);
                // Hover belongs to whatever is under the pointer: the bar's
                // controls, or the grid's cells (a drag/move report).
                if let Some(root) = self.root.as_mut() {
                    let _ = root.dispatch_event(event, ctx, app);
                }
                self.handle_mouse_move(*position);
                // Motion is never consumed: the pane does not own the pointer.
                false
            }
            DispatchedEvent::Scroll { delta, precise, .. } => {
                if !self.pointer_inside() {
                    return false;
                }
                // The block view's own viewport takes the wheel first (it
                // consumes it only while the pointer is over it); a grid — a
                // full-screen program, or a shell with no block yet — scrolls
                // the session's scrollback instead.
                if let Some(root) = self.root.as_mut() {
                    if root.dispatch_event(event, ctx, app) {
                        return true;
                    }
                }
                if self.handle_wheel(delta.y, *precise) {
                    app.note_scroll_move();
                }
                true
            }
            // The window gained or lost the focus. Only the active pane is the
            // one the user is looking at, so only it reports the change.
            DispatchedEvent::Focus { gained } => {
                self.report_focus(*gained);
                false
            }
            DispatchedEvent::KeyDown { key, modifiers } => {
                // Only the active terminal pane receives keystrokes; a background
                // pane must not steal them from the active pane.
                if !self.active {
                    return false;
                }
                // An open context menu owns the keyboard: the tree's menu
                // handles its navigation and Escape, and a key it leaves does
                // not fall through to the shell behind the menu.
                if self.terminal.borrow().context_menu(self.pane_id).is_some() {
                    if let Some(root) = self.root.as_mut() {
                        if root.dispatch_event(event, ctx, app) {
                            return true;
                        }
                    }
                    if key == "Escape"
                        && !modifiers.command
                        && !modifiers.ctrl
                        && !modifiers.alt
                        && !modifiers.shift
                    {
                        self.terminal.borrow_mut().close_context_menu(self.pane_id);
                        app.open_menus.close();
                    }
                    return true;
                }
                // Selection, copy mode and the find bar are handled before the
                // tree and before the shell. Copy mode and the find bar are
                // modal; with neither on, the terminal's normal input is
                // untouched.
                if self.handle_copy_key(key, *modifiers) {
                    return true;
                }
                // A suspended command owns the keys. The card's editor takes
                // them through the tree; a key it leaves stops here instead of
                // falling through to the shell under a decision nobody made.
                if self.approval_pending {
                    if let Some(root) = self.root.as_mut() {
                        let _ = root.dispatch_event(event, ctx, app);
                    }
                    return true;
                }
                // While the find bar is up its query field is the pane's typing
                // surface, so the keys are routed into the tree, where that
                // field sits ahead of the composer.
                if self.find_open() {
                    if let Some(root) = self.root.as_mut() {
                        return root.dispatch_event(event, ctx, app);
                    }
                    return true;
                }
                // The pane's filter keys are handled before the tree, the way the
                // app's own global chords are: the rich input is this pane's
                // typing surface, so a chord the pane means for itself must not
                // be typed into it.
                if self.handle_filter_key(key, *modifiers) {
                    return true;
                }
                // While the filter bar's field holds the caret, the keys belong
                // to the tree, where that field sits ahead of the composer. It
                // is the pane's typing surface for as long as it is up.
                if self.filter_field_focused() {
                    if let Some(root) = self.root.as_mut() {
                        return root.dispatch_event(event, ctx, app);
                    }
                    return false;
                }
                // While the shared bar holds the keyboard its editor gets the
                // keys (typing, Backspace, Enter to submit); the shell gets them
                // again as soon as the editor is not the focused one.
                if self.composer_focused {
                    if let Some(root) = self.root.as_mut() {
                        return root.dispatch_event(event, ctx, app);
                    }
                    return false;
                }
                self.handle_key(key, *modifiers)
            }
            _ => false,
        }
    }
}
