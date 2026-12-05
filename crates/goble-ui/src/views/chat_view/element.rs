use goble_core::harness::ToolCallStatus;
use crate::elements::{
    AppContext, Element, LayoutContext, PaintContext, Point, SelectionMove, SelectionPoint,
    SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::Vector2F;

use super::ChatView;

impl Element for ChatView {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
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
                        let target = (scroll.offset() + (top - viewport.min_y() - margin))
                            .clamp(0.0, max);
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
        self.sub_agents.values().any(|row| row.is_running())
            || (self.animations
                && (self.shows_working_row()
                    || self.messages.iter().any(|message| {
                        message
                            .tool_calls
                            .iter()
                            .any(|call| matches!(call.status, ToolCallStatus::Pending | ToolCallStatus::Running))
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
            // outside this tree; a press on one of its cards belongs to that
            // card (its Stop), not to a transcript row the card covers.
            let running_work = self.running_work_overlay.borrow().panel_at(position);
            if let Some(panel) = running_work {
                panel.borrow_mut().dispatch_event(event, ctx, app);
                return true;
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
                let movement = if modifiers.shift
                    && !modifiers.ctrl
                    && !modifiers.command
                    && !modifiers.alt
                {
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
                                SelectionMove::Right
                                | SelectionMove::Down
                                | SelectionMove::End => SelectionPoint::new(0, 0),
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
                        } else {
                            // A press in the transcript's gap — or on a terminal
                            // block, which draws its own grid and its own cursor
                            // and never records app-selectable text — is not a
                            // text gesture. It puts an older highlight away and
                            // starts no second selection.
                            selection.borrow_mut().cancel();
                        }
                    } else {
                        // A press anywhere else (the composer, the filter bar)
                        // is not a text gesture: put the highlight away.
                        selection.borrow_mut().cancel();
                    }
                }
                DispatchedEvent::MouseMove { position } => {
                    if selection.borrow().is_dragging() {
                        let point = selection.borrow().point_at_if_over_text(*position);
                        if let Some(point) = point {
                            selection.borrow_mut().extend(point);
                        }
                    }
                }
                DispatchedEvent::MouseUp { position, .. } => {
                    if selection.borrow().is_dragging() {
                        // The release point is the end even when the last move
                        // did not arrive.
                        let point = selection.borrow().point_at_if_over_text(*position);
                        if let Some(point) = point {
                            selection.borrow_mut().extend(point);
                        }
                        let copied = selection.borrow_mut().finish();
                        if let Some(text) = copied {
                            if let Some(copy) = self.on_copy_terminal.as_ref() {
                                (copy.borrow_mut())(text);
                            }
                            return true;
                        }
                    }
                }
                // The frozen rows do not follow the scroll, so a selection that
                // stayed would point at text that moved away.
                DispatchedEvent::Scroll { .. } => selection.borrow_mut().cancel(),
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
                // letters, would otherwise be taken by these folds.
                && self.composer_proposal.is_none()
                && self.pending_ask.is_none()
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
