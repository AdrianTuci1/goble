use crate::elements::credential_card::{CredentialAction, CredentialRequest};
use crate::elements::{
    AppContext, Element, LayoutContext, PaintContext, Point, SelectionMove, SelectionPoint,
    SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::Vector2F;
use goble_core::harness::ToolCallStatus;

use super::ChatView;

/// How close to the transcript's top or bottom edge a drag scrolls, in points.
const DRAG_AUTOSCROLL_EDGE: f32 = 28.0;
/// The fastest autoscroll, in points per frame, reached at the edge itself.
const DRAG_AUTOSCROLL_STEP: f32 = 22.0;

impl ChatView {
    /// The scroll step a live transcript drag asks for: positive when the
    /// pointer is at the bottom edge (content moves up), negative at the top.
    /// `None` when no drag is live, the pointer is away from both edges, or
    /// the region is already at the end it would travel toward.
    fn drag_autoscroll_step(&self) -> Option<f32> {
        let pointer = self.drag_pointer?;
        let selection = self.transcript_selection.as_ref()?;
        if !selection.borrow().is_dragging() {
            return None;
        }
        let viewport = (*self.transcript_viewport.borrow())?;
        // A pointer that wandered into the sidebar or the composer is not
        // dragging the transcript's edge any more.
        if pointer.x < viewport.min_x() - 32.0 || pointer.x > viewport.max_x() + 32.0 {
            return None;
        }
        let top_edge = viewport.min_y() + DRAG_AUTOSCROLL_EDGE;
        let bottom_edge = viewport.max_y() - DRAG_AUTOSCROLL_EDGE;
        let (direction, depth) = if pointer.y < top_edge {
            (-1.0, (top_edge - pointer.y).min(DRAG_AUTOSCROLL_EDGE))
        } else if pointer.y > bottom_edge {
            (1.0, (pointer.y - bottom_edge).min(DRAG_AUTOSCROLL_EDGE))
        } else {
            return None;
        };
        let scroll = self.scroll.borrow();
        let max = scroll.max_offset();
        if direction < 0.0 && scroll.offset() <= 0.5 {
            return None;
        }
        if direction > 0.0 && scroll.offset() >= max - 0.5 {
            return None;
        }
        // The last pixels before the edge scroll at full speed; the middle of
        // the edge band is proportionally slower, so the pointer can be parked
        // where the reader wants it.
        let strength = (depth / DRAG_AUTOSCROLL_EDGE).clamp(0.2, 1.0);
        Some(direction * strength * DRAG_AUTOSCROLL_STEP)
    }

    /// Apply the frame's autoscroll and keep the frozen selection on the text
    /// that scrolled under the pointer. The scroll delta comes back from the
    /// region (it clamps at the content ends), and the same delta moves the
    /// recorded rows, so the selection band stays on its glyphs while the new
    /// rows answer the pointer.
    fn apply_drag_autoscroll(&mut self) {
        let Some(step) = self.drag_autoscroll_step() else {
            return;
        };
        let Some(pointer) = self.drag_pointer else {
            return;
        };
        let before = self.scroll.borrow().offset();
        self.scroll.borrow_mut().scroll_by(step);
        let moved = self.scroll.borrow().offset() - before;
        if moved.abs() < 0.01 {
            return;
        }
        let Some(selection) = self.transcript_selection.as_ref() else {
            return;
        };
        let mut selection = selection.borrow_mut();
        selection.translate(-moved);
        if let Some(point) = selection.point_at_if_over_text(pointer) {
            selection.extend(point);
        }
    }
}

impl Element for ChatView {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // A cached row records into one recording for the life of its view
        // scope. Adopt that recording before the rebuild builds (or reuses)
        // the rows, so the frame that reuses a cached row still records the
        // text a press will read.
        if let Some(cache) = self.row_cache.clone() {
            let recording = cache.borrow_mut().recording(self.row_cache_scope);
            if !std::rc::Rc::ptr_eq(&recording, &self.text_recording) {
                self.text_recording = recording;
            }
        }
        // A drag parked at the edge keeps scrolling and extending its
        // selection on every frame, not only when a pointer move arrives.
        self.apply_drag_autoscroll();
        // The topbar floats above the transcript (its tray must paint over the
        // messages), so its height is measured first and reserved in the column
        // the rebuild lays out under it.
        let header_height = self
            .header
            .as_mut()
            .map(|header| header.layout(constraint, ctx, app).y)
            .unwrap_or(0.0);
        self.rebuild(app, header_height);
        let size = self.root.as_mut().unwrap().layout(constraint, ctx, app);
        self.size = Some(size);
        // A reveal request is applied after the tree is measured: the target
        // row's painted top (from the last frame) and the transcript's painted
        // viewport give the offset that puts it near the top. The frame then
        // paints at the new offset on the next pass; the host reads `applied`
        // back and drops the request.
        if let Some(reveal) = self.reveal.as_ref() {
            if !*reveal.applied.borrow() {
                if let Some(top) = *reveal.geometry.borrow() {
                    let mut scroll = self.scroll.borrow_mut();
                    if let Some(viewport) = scroll.painted_viewport() {
                        let margin = 24.0;
                        let max = scroll.max_offset();
                        let target =
                            (scroll.offset() + (top - viewport.min_y() - margin)).clamp(0.0, max);
                        let delta = target - scroll.offset();
                        if delta.abs() > 0.5 {
                            scroll.scroll_by(delta);
                        }
                        *reveal.applied.borrow_mut() = true;
                    }
                }
            }
        }
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.root.as_mut().unwrap().paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    /// A running child's spinner is the pane's only animation when no dock is
    /// mounted — the sub-agent takeover draws none — so the transcript asks for
    /// frames itself while a child is still working.
    fn wants_animation(&self) -> bool {
        self.drag_autoscroll_step().is_some()
            || self.sub_agents.values().any(|row| row.is_running())
            || (self.animations && !self.running_work.is_empty())
            || (self.animations
                && (self.has_live_chain_row()
                    || self.messages.iter().any(|message| {
                        message.tool_calls.iter().any(|call| {
                            matches!(
                                call.status,
                                ToolCallStatus::Pending | ToolCallStatus::Running
                            ) && goble_core::harness::tool_kind_for(&call.name)
                                != goble_core::harness::ToolKind::SubAgent
                                && !self
                                    .sub_agents
                                    .get(&call.id)
                                    .is_some_and(|row| !row.is_running())
                        })
                    })))
            || self
                .reveal
                .as_ref()
                .is_some_and(|reveal| !*reveal.applied.borrow())
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut crate::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        // The enlarged photo preview is modal: it owns the pointer and the
        // keyboard while open. Escape closes it directly (even before the next
        // frame rebuilds the overlay), and every other event goes to the
        // overlay tree first so the transcript and composer behind it stay
        // inert.
        if self.photo_preview.borrow().is_some() {
            if let DispatchedEvent::KeyDown { key, modifiers } = event {
                if key == "Escape"
                    && !modifiers.command
                    && !modifiers.ctrl
                    && !modifiers.alt
                    && !modifiers.shift
                {
                    *self.photo_preview.borrow_mut() = None;
                    return true;
                }
            }
            let handled = self
                .root
                .as_mut()
                .map(|root| root.dispatch_event(event, ctx, app))
                .unwrap_or(false);
            let modal_event = matches!(
                event,
                DispatchedEvent::KeyDown { .. }
                    | DispatchedEvent::MouseDown { .. }
                    | DispatchedEvent::MouseUp { .. }
                    | DispatchedEvent::MouseMove { .. }
                    | DispatchedEvent::Scroll { .. }
            );
            return handled || modal_event;
        }
        // The slash-command card is painted by the frame's last layer, outside
        // this tree, and it hangs over the transcript. Route a pointer event on
        // the card to it before the transcript's rows behind it get a chance: a
        // press on a command belongs to the command, not to a tool row under
        // the card that dispatch order would otherwise reach first.
        let pointer = match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. }
            | DispatchedEvent::MouseMove { position } => Some(*position),
            _ => None,
        };
        if let Some(position) = pointer {
            // The running-work popover is painted by the frame's last layer,
            // outside this tree; a press on one of its rows belongs to that
            // row, not to a transcript row the panel covers.
            let running_work = self.running_work_overlay.borrow().panel_at(position);
            if let Some(panel) = running_work {
                panel.borrow_mut().dispatch_event(event, ctx, app);
                return true;
            }
            // A move over the rest of the pane still updates the panel's own
            // scroll hit-test while it is open: the wheel that follows a move
            // off a row must not scroll the transcript under the popover.
            if *self.running_work_open.borrow()
                && matches!(event, DispatchedEvent::MouseMove { .. })
            {
                if let Some(panel) = self.running_work_overlay.borrow().panel() {
                    panel.borrow_mut().dispatch_event(event, ctx, app);
                }
            }
            let panel = self.composer_slash_overlay.borrow().panel_at(position);
            if let Some(panel) = panel {
                // The card owns every pointer event on its surface, even one
                // its rows do not use (the casing between rows), so nothing
                // behind it reacts to the same press.
                panel.borrow_mut().dispatch_event(event, ctx, app);
                return true;
            }
        }
        // The wheel belongs to the open running-work list while it is up. The
        // scroll body ignores it when the pointer is not over its own viewport,
        // so the transcript keeps its wheel everywhere else.
        if matches!(event, DispatchedEvent::Scroll { .. }) && *self.running_work_open.borrow() {
            if let Some(panel) = self.running_work_overlay.borrow().panel() {
                if panel.borrow_mut().dispatch_event(event, ctx, app) {
                    return true;
                }
            }
        }
        // The same for the composer's open panels, but only while the pointer
        // is over a panel's own rect: a wheel over the transcript keeps
        // scrolling the transcript even when the command list is up. A wheel
        // without a position (a test/scripted dispatch) goes to the topmost
        // panel as the fallback.
        if let DispatchedEvent::Scroll { position, .. } = event {
            let state = self.composer_slash_overlay.borrow();
            let panel = match position {
                Some(position) => state.panel_at(*position),
                None => state.panel(),
            };
            drop(state);
            if let Some(panel) = panel {
                if panel.borrow_mut().dispatch_event(event, ctx, app) {
                    return true;
                }
            }
        }

        // A queued row holds the keyboard focus: its card is painted by the
        // last layer, outside this tree, so dispatch its keys here before the
        // composer and the transcript see them. The topmost panel is tried
        // first; the slash list leaves keys to the composer, which owns the
        // draft that filters it.
        if self.queued_messages_focus.borrow().is_some() {
            let panels = self.composer_slash_overlay.borrow().panels();
            for panel in panels {
                if panel.borrow_mut().dispatch_event(event, ctx, app) {
                    return true;
                }
            }
        }

        // Inline credential cards are keyboard reachable without a pointer:
        // Tab walks the cards in transcript order, Enter/Space fires the
        // focused card's Add/Connect, and Escape puts the focus away. The
        // composer, a pending question and a command proposal all own the
        // keyboard themselves, so the cards only take it when none do.
        if let DispatchedEvent::KeyDown { key, modifiers } = event {
            let transcript_keyboard = self.pane_active
                && !self.composer_focused
                && self.composer_proposal.is_none()
                && self.pending_ask.is_none()
                && self.queued_messages_focus.borrow().is_none();
            if transcript_keyboard && !modifiers.ctrl && !modifiers.command && !modifiers.alt {
                let requests: Vec<CredentialRequest> = self
                    .messages
                    .iter()
                    .flat_map(super::transcript::credential_requests_for)
                    .collect();
                if key == "Tab" && !requests.is_empty() {
                    let current = self.credential_focus.borrow().clone();
                    let position = current
                        .as_deref()
                        .and_then(|id| requests.iter().position(|request| request.id == id));
                    let next = match position {
                        Some(index) if modifiers.shift => {
                            (index + requests.len() - 1) % requests.len()
                        }
                        Some(index) => (index + 1) % requests.len(),
                        None if modifiers.shift => requests.len() - 1,
                        None => 0,
                    };
                    *self.credential_focus.borrow_mut() = Some(requests[next].id.clone());
                    return true;
                }
                if matches!(key.as_str(), "Enter" | " " | "Space") {
                    let focused = self.credential_focus.borrow().clone();
                    if let Some(request) = focused
                        .as_deref()
                        .and_then(|id| requests.iter().find(|request| request.id == id))
                    {
                        let satisfied = request.is_satisfied(&self.credential_environment);
                        if !satisfied {
                            let action: CredentialAction = request.action();
                            if let Some(callback) = self.on_credential_action.as_ref() {
                                (callback.borrow_mut())(action);
                                return true;
                            }
                        }
                    }
                }
                if key == "Escape" && self.credential_focus.borrow().is_some() {
                    *self.credential_focus.borrow_mut() = None;
                    return true;
                }
            }
        }

        // Keyboard selection over the transcript. The composer owns the
        // keyboard whenever it is focused, and a proposal/question card owns
        // it while it waits on the user; only then does the transcript turn
        // Shift+Arrow/Home/End and Cmd/Ctrl+C into a selection gesture.
        if let (Some(selection), DispatchedEvent::KeyDown { key, modifiers }) =
            (self.transcript_selection.as_ref(), event)
        {
            let transcript_keyboard = self.pane_active
                && !self.composer_focused
                && self.composer_proposal.is_none()
                && self.pending_ask.is_none();
            if transcript_keyboard {
                let copy_chord = (modifiers.command || modifiers.ctrl)
                    && !modifiers.shift
                    && !modifiers.alt
                    && key.eq_ignore_ascii_case("c");
                if copy_chord {
                    let copied = selection.borrow().selected_text();
                    if let Some(text) = copied {
                        if let Some(copy) = self.on_copy_terminal.as_ref() {
                            (copy.borrow_mut())(text);
                            return true;
                        }
                    }
                }
                let movement =
                    if modifiers.shift && !modifiers.ctrl && !modifiers.command && !modifiers.alt {
                        match key.as_str() {
                            "ArrowLeft" => Some(SelectionMove::Left),
                            "ArrowRight" => Some(SelectionMove::Right),
                            "ArrowUp" => Some(SelectionMove::Up),
                            "ArrowDown" => Some(SelectionMove::Down),
                            "Home" => Some(SelectionMove::Home),
                            "End" => Some(SelectionMove::End),
                            _ => None,
                        }
                    } else {
                        None
                    };
                if let Some(movement) = movement {
                    // A selection that is already live extends from its own
                    // frozen text. With no selection (or after a plain click)
                    // the caret the click left is the anchor; with no caret at
                    // all the direction picks the end it can travel from.
                    let needs_text = selection.borrow().text().is_empty();
                    if needs_text {
                        let recording = self.text_recording.borrow().clone();
                        if recording.is_empty() {
                            return false;
                        }
                        let point = match selection.borrow().cursor() {
                            Some(point) => recording.clamp_point(point),
                            None => match movement {
                                SelectionMove::Left | SelectionMove::Up | SelectionMove::Home => {
                                    recording.end_point()
                                }
                                SelectionMove::Right | SelectionMove::Down | SelectionMove::End => {
                                    SelectionPoint::new(0, 0)
                                }
                            },
                        };
                        selection.borrow_mut().begin_keyboard(recording, point);
                    }
                    let mut selection = selection.borrow_mut();
                    let Some(current) = selection.cursor() else {
                        return false;
                    };
                    let next = selection.text().move_point(current, movement);
                    if next != current {
                        selection.extend_keyboard(next);
                    }
                    return true;
                }
            }
        }

        // Drag-to-copy over the transcript. The press freezes the rows the last
        // paint recorded, so the pointer keeps reading the text the user pressed
        // on while the stream moves. The events still reach the tree: a press on
        // a tool row or a link is that element's click, and a plain click with
        // no drag copies nothing.
        if let Some(selection) = self.transcript_selection.as_ref() {
            match event {
                DispatchedEvent::MouseDown { position, .. } => {
                    let inside = self
                        .transcript_viewport
                        .borrow()
                        .map(|bounds| {
                            position.x >= bounds.min().x
                                && position.x <= bounds.max().x
                                && position.y >= bounds.min().y
                                && position.y <= bounds.max().y
                        })
                        .unwrap_or(false);
                    if inside {
                        let recording = self.text_recording.borrow().clone();
                        if let Some(point) = recording.point_at_if_over_text(*position) {
                            selection.borrow_mut().begin(recording, point);
                            self.drag_pointer = Some(*position);
                        } else {
                            // A press in the transcript's gap — or on a terminal
                            // block, which draws its own grid and its own cursor
                            // and never records app-selectable text — is not a
                            // text gesture. It puts an older highlight away and
                            // starts no second selection.
                            selection.borrow_mut().cancel();
                            self.drag_pointer = None;
                        }
                    } else {
                        // A press anywhere else (the composer, the filter bar)
                        // is not a text gesture: put the highlight away.
                        selection.borrow_mut().cancel();
                        self.drag_pointer = None;
                    }
                }
                DispatchedEvent::MouseMove { position } => {
                    if selection.borrow().is_dragging() {
                        // Keep the pointer even when it is in the gap between
                        // rows: parked at an edge it is the autoscroll handle.
                        self.drag_pointer = Some(*position);
                        let point = selection.borrow().point_at_if_over_text(*position);
                        if let Some(point) = point {
                            selection.borrow_mut().extend(point);
                        }
                    }
                }
                DispatchedEvent::MouseUp { position, .. } => {
                    let copied = if selection.borrow().is_dragging() {
                        // The release point is the end even when the last move
                        // did not arrive.
                        let point = selection.borrow().point_at_if_over_text(*position);
                        if let Some(point) = point {
                            selection.borrow_mut().extend(point);
                        }
                        selection.borrow_mut().finish()
                    } else {
                        None
                    };
                    self.drag_pointer = None;
                    if let Some(text) = copied {
                        if let Some(copy) = self.on_copy_terminal.as_ref() {
                            (copy.borrow_mut())(text);
                        }
                        return true;
                    }
                }
                // The frozen rows do not follow the scroll, so a selection that
                // stayed would point at text that moved away. Autoscroll is the
                // one scroll that keeps it: it moves the frozen rows itself.
                DispatchedEvent::Scroll { .. } => {
                    selection.borrow_mut().cancel();
                    self.drag_pointer = None;
                }
                _ => {}
            }
        }

        // A details panel anchored to the footer's pill scrolls away with it:
        // any wheel in the pane puts it away. The transcript's own `Scrollable`
        // consumes the wheel before it could reach the footer element, so the
        // view closes the app-owned flag here rather than leaving a floating
        // panel over a transcript that just moved under it.
        if let DispatchedEvent::Scroll { .. } = event {
            if *self.usage_open.borrow() {
                *self.usage_open.borrow_mut() = false;
            }
        }

        // `e` advances the transcript's tool calls one step through
        // Collapsed -> Truncated -> Expanded. It is a transcript key only while
        // the composer is not holding the keyboard, so typing an `e` into a
        // draft still inserts it.
        if let DispatchedEvent::KeyDown { key, modifiers } = event {
            let transcript_key = self.pane_active
                && !self.composer_focused
                // A card waiting on the user owns the keys: the command
                // editor's arrows, and the question panel's arrows and
                // letters, would otherwise be taken by these folds. A queued
                // row the keyboard focused owns the same keys first.
                && self.composer_proposal.is_none()
                && self.pending_ask.is_none()
                && self.queued_messages_focus.borrow().is_none()
                && !modifiers.ctrl
                && !modifiers.command
                && !modifiers.alt;
            if transcript_key {
                match key.as_str() {
                    // grok-build's fold keys: Right opens the selected entry,
                    // Left closes it. The transcript has no cursor of its own,
                    // so the newest foldable row is the one they act on — the
                    // live run is what the pane tails.
                    "ArrowRight" => return self.expand_latest_fold(),
                    "ArrowLeft" => return self.collapse_latest_fold(),
                    "e" => {
                        self.advance_tool_folds();
                        return true;
                    }
                    _ => {}
                }
            }
        }
        let consumed = self
            .root
            .as_mut()
            .map(|root| root.dispatch_event(event, ctx, app))
            .unwrap_or(false);
        // Escape is the way back from a read-only transcript (the sub-agent
        // child view) — but only once the tree had its chance: a composer
        // proposal consumes Escape as its reject, and that wins.
        if !consumed {
            if let DispatchedEvent::KeyDown { key, modifiers } = event {
                if self.pane_active
                    && key == "Escape"
                    && !modifiers.ctrl
                    && !modifiers.command
                    && !modifiers.alt
                {
                    if let Some(cb) = self.on_escape.as_ref() {
                        (cb.borrow_mut())();
                        return true;
                    }
                }
            }
        }
        consumed
    }
}
