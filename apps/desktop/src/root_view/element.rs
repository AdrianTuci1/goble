//! The [`Element`] impl: layout, paint, size and the global shortcuts.

use goble_terminal::blocks::BlockView;
use goble_ui::elements::terminal_block::toggle_terminal_filter;
use goble_ui::elements::MenuPointer;
use goble_ui::event::{DispatchedEvent, BUTTON_PRIMARY};
use goble_ui::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint, Vector2F,
};

use super::RootView;

impl RootView {
    /// The shared cell of the pane whose transcript currently has the enlarged
    /// photo preview open, if any. The active pane wins, then the side panel or
    /// any other pane's open preview.
    fn open_photo_preview_cell(&self) -> Option<std::rc::Rc<std::cell::RefCell<Option<String>>>> {
        let state = self.state.borrow();
        let from_controls = |controls: &crate::state::PaneControls| {
            let open = controls.photo_preview.borrow().is_some();
            open.then(|| std::rc::Rc::clone(&controls.photo_preview))
        };
        state
            .pane_controls
            .get(&state.active_pane_id)
            .and_then(from_controls)
            .or_else(|| state.pane_controls.values().find_map(from_controls))
    }
}

impl Element for RootView {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // Apply the live theme (base dark/light + custom primary/secondary/
        // accent from the color wheel) before the tree is rebuilt this frame.
        self.apply_theme();
        // Responsive layout: the frame's own width decides the sidebar collapse
        // and the secondary-panel steps, so a resize settles in the frame that
        // caused it (DeepSeek Harness measures the viewport the same way).
        let frame_width = constraint.max.x;
        if frame_width.is_finite() && frame_width > 0.0 {
            self.state.borrow_mut().update_responsive(frame_width);
        }
        // Publish the window the frame is actually laying out into. Every
        // floating surface (menus, the model card, tooltips) reads this to
        // flip above/below and clamp inside the window; on a resize the same
        // value changes and the open surface re-measures in this frame.
        if constraint.max.x.is_finite() && constraint.max.y.is_finite() {
            app.set_window_size(constraint.max);
        }
        self.rebuild(app);
        // The frame being laid out is the one the request asked for.
        self.redraw_requested = false;
        let size = self.element.layout(constraint, ctx, app);
        let _ = self.hover_chips.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        #[cfg(target_os = "macos")]
        self.refresh_status_item();
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        // The menu that was open on the previous frame owns the pointer over its
        // own surface: seed the gate before anything paints, so the rows, pills
        // and tooltips behind it are told the pointer is not over them. The
        // menus paint-report their surface below, for the frame after this one.
        // The cursor is re-decided from scratch every frame: without this reset
        // a resize cursor set by a split/lane over its handle would stick after
        // the pointer moved away (nothing else requests Default).
        app.window_control
            .set_cursor(goble_ui::platform::window::CursorKind::Default);
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        // Paint-time hover is gated by the context, but a few cells are written
        // by pointer *events* as well (a workspace tab's hover, a pane header's
        // chip). While the pointer is on the open menu those cells belong to the
        // menu too, so they are cleared here, after this frame's events and
        // before anything paints from them: the surface behind the menu rests.
        if ctx.pointer_on_open_menu() {
            let mut state = self.state.borrow_mut();
            state.space_hover = None;
            for hover in state.pane_hover.values() {
                *hover.borrow_mut() = false;
            }
        }
        self.element.paint(origin, ctx, app);
        // The chips hovered this frame go last, after the panes and after every
        // overlay the tree mounted, so nothing the tree painted covers them.
        // They are a menu's own top-layer surfaces too (a row's tray, the usage
        // panel), so while the pointer is on the open menu they paint inside its
        // surface: the menu keeps its own hover when its last layer draws it,
        // instead of reading its own rows as the elements behind it.
        if ctx.pointer_on_open_menu() {
            ctx.enter_menu_surface();
        }
        self.hover_chips.paint(origin, ctx, app);
        if ctx.menu_surface_depth > 0 {
            ctx.leave_menu_surface();
        }
        // Reconcile what painted open with the one open menu (adopting an
        // action-driven open, closing stragglers), then mirror the result into
        // the app state the rest of the desktop reads.
        app.open_menus.end_paint();
        ctx.open_menu_surfaces.clear();
        let open = app.open_menus.id();
        let mut changed = false;
        {
            let mut state = self.state.borrow_mut();
            if state.open_menu != open {
                state.open_menu = open;
                changed = true;
            }
        }
        if changed {
            // A menu that closed itself while the tree painted (or one adopted
            // after an action) needs the frame that shows its absence.
            self.redraw_requested = true;
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    /// Whether the frame clock still has a reason to run: an agent turn, a tool
    /// call, a running sub-agent child, a pending approval or question, a
    /// command printing into a pane, or a transcript gliding to content that
    /// arrived while it was following. Everything else is event-driven, so an
    /// idle window idles instead of rebuilding and repainting the same frame.
    fn wants_animation(&self) -> bool {
        // A transition the state made outside the frame clock — a chord
        // modifier that went down or came up, a window that lost the keyboard —
        // is due a frame now, not at the next idle heartbeat.
        if self.redraw_requested {
            return true;
        }
        // An image decode still running on the worker earns the frame that
        // swaps its placeholder for the pixels; once it lands the count drops
        // back to zero and the window idles again.
        if self.image_pending.get() > 0 {
            return true;
        }
        // A flyout with a pending hover-grace swap/close needs the frame that
        // applies it, even if the pointer has come to rest.
        if goble_ui::elements::popup_menu::hover_grace_pending() {
            return true;
        }
        // 1031: keep the frame clock alive while the background integration
        // detection pass is running, so its rows reach the Providers page as
        // soon as the thread lands them instead of at the next idle beat.
        if goble_core::integration::snapshot_all_pending() {
            return true;
        }
        let state = self.state.borrow();
        // A harness title/session lookup runs on its own thread; keep the
        // clock alive until its answer reaches the sidebar card.
        if state.harness_title_lookups_pending() {
            return true;
        }
        // A preview's background decode landing, or a playing video's next
        // frame, is only seen on a frame: keep the clock live until it settles.
        if state.previews_pending() {
            return true;
        }
        // The composer's `@` listing is being read on its worker: keep the
        // clock live so the rows reach the band as soon as it answers.
        if self.mention.is_pending() {
            return true;
        }
        // A debounced global search is waiting out its quiet period, or its
        // answer is still on the worker: keep the clock live until it lands.
        if state.global_search_pending() {
            return true;
        }
        // The Open File spotlight is waiting for its background walk.
        if state.recent_files_loading {
            return true;
        }
        // A file save is running on its worker; keep the clock live so its
        // result (and the pane's saved marker) lands as soon as it finishes.
        if self.file_cache.borrow().saves_pending() || self.diff_files.borrow().saves_pending() {
            return true;
        }
        // The side panel's opening/closing transition is a short width
        // animation; it needs the active frame rate until it lands.
        if state.side_panel_animating() || state.sidebar_animating() {
            return true;
        }
        // Announcement cards are put away by their own deadlines, which are
        // only reached on a frame: keep the clock running while any remain.
        if !state.announcements.is_empty() {
            return true;
        }
        // The session menu's toast is put away by its own deadline the same
        // way: keep the clock running until it has gone.
        if state.toast.is_some() {
            return true;
        }
        // A Show request needs the frame that paints the row and the frame
        // that scrolls to it; keep the clock live until the view reports the
        // reveal applied.
        if state.reveal_request.is_some() {
            return true;
        }
        let live = state.live_work();
        if live.turn_busy
            || !live.executions.is_empty()
            || !live.tool_calls.is_empty()
            // A pane whose only work is a background child still has a row and
            // a chip to keep current, so the clock stays live for it.
            || live.running_sub_agents > 0
            || live.pending_approval.is_some()
            || live.pending_question.is_some()
        {
            return true;
        }
        // A glide is over in a fraction of a second: at the idle rate (250ms a
        // frame) it would arrive in one visible step instead of travelling.
        let gliding = state
            .pane_chat_scroll
            .values()
            .chain(state.pane_terminal_scroll.values())
            .chain(
                state
                    .pane_controls
                    .values()
                    .flat_map(|controls| [&controls.diff_scroll, &controls.diff_list_scroll]),
            )
            .any(|scroll| scroll.borrow().is_animating());
        if gliding {
            return true;
        }
        // A card's sideways swipe glides on the same clock as the column's
        // vertical one; it is kept per file, so it is asked for separately.
        let sideways = state.pane_controls.values().any(|controls| {
            controls
                .diff_hscroll
                .borrow()
                .values()
                .any(|scroll| scroll.borrow().is_animating())
        });
        if sideways {
            return true;
        }
        let running = state.terminal.borrow().any_running_command();
        if running {
            return true;
        }
        // A Workspaces row under the pointer owns two delayed effects: the
        // hover card's dwell and the clipped title's marquee crawl. Both need
        // frames while the pointer rests, so the sidebar's shared hover cell
        // keeps the clock awake.
        let sidebar_hovering = state.sidebar_hover_row.borrow().is_some();
        sidebar_hovering
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        if let DispatchedEvent::Focus { gained } = event {
            self.state.borrow_mut().set_window_focused(*gained);
        }
        // The chord modifier's own press and release decide whether the
        // sidebar's conversation cards and every workspace tab advertise their
        // shortcut numbers. Tracked before the shortcuts, so the frame this
        // key lands in already draws the hints, and tracked whatever the tree
        // does with the event below.
        self.track_chord_modifier(event);
        // The enlarged transcript photo preview is a full-window modal on the
        // root/top overlay layer. While it is open it owns every pointer and
        // keyboard event: the topbar and panels behind it cannot be clicked
        // through, Escape closes it, and global shortcuts do not fire behind
        // it. The overlay element itself handles the close X and backdrop.
        if let Some(preview_cell) = self.open_photo_preview_cell() {
            if let DispatchedEvent::KeyDown { key, modifiers } = event {
                if key == "Escape"
                    && !modifiers.command
                    && !modifiers.ctrl
                    && !modifiers.alt
                    && !modifiers.shift
                {
                    *preview_cell.borrow_mut() = None;
                    self.redraw_requested = true;
                    return true;
                }
            }
            let handled = self.element.dispatch_event(event, ctx, app);
            if handled {
                self.redraw_requested = true;
            }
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
        // A backdrop press that dismissed a modal (the photo preview or a
        // dialog) swallows its matching release even if the modal's frame has
        // already rebuilt closed, so the release cannot activate the control
        // that sat behind the scrim.
        if matches!(event, DispatchedEvent::MouseUp { .. })
            && app.modal_dismiss_press.replace(false)
        {
            return true;
        }
        // The open menu has the window's pointer and Escape before any element
        // behind it does: a press outside it is the one dismiss path for every
        // menu, and a move over its surface is not a move over what it covers.
        if self.guard_open_menu(event, ctx, app) {
            return true;
        }
        // Overlay Escape is structural: the topmost surface closes and the
        // event stops there. Without this, a settings sheet or spotlight whose
        // own key handler was not the focus owner let Escape fall through to
        // the shell, which is how a stale terminal surface could reappear.
        if let DispatchedEvent::KeyDown { key, modifiers } = event {
            if key == "Escape"
                && !modifiers.command
                && !modifiers.ctrl
                && !modifiers.alt
                && !modifiers.shift
            {
                let mut state = self.state.borrow_mut();
                // V: the inline topbar title editor owns Escape and cancels
                // without writing. The focused TextInput does not forward the
                // key to its ancestor KeyHandler, so the structural overlay
                // pass handles it here.
                if state
                    .sidebar_rename
                    .as_ref()
                    .is_some_and(|rename| rename.inline)
                {
                    state.cancel_rename();
                    self.redraw_requested = true;
                    return true;
                }
                if state.spotlight.open {
                    if *state.spotlight.scope_menu_open.borrow() {
                        *state.spotlight.scope_menu_open.borrow_mut() = false;
                    } else if *state.spotlight.options_menu_open.borrow() {
                        *state.spotlight.options_menu_open.borrow_mut() = false;
                    } else {
                        state.spotlight.open = false;
                        state.spotlight.focused = false;
                    }
                    self.redraw_requested = true;
                    return true;
                }
                if state.settings_overlay_open {
                    // Models -> Add/Edit and Conversations -> Add host are the
                    // topmost modals: Escape closes that overlay (or raises the
                    // model form's discard confirmation) instead of tearing down
                    // the Settings sheet underneath it.
                    if matches!(
                        state.settings.form.as_ref(),
                        Some(crate::ui::settings::SettingsForm::Model(_))
                    ) {
                        drop(state);
                        if let Some(actions) = &self.actions {
                            (actions.settings.dispatch.borrow_mut())(
                                crate::ui::settings::state::SettingsAction::RequestCloseModel,
                            );
                        }
                        self.redraw_requested = true;
                        return true;
                    }
                    if matches!(
                        state.settings.form.as_ref(),
                        Some(crate::ui::settings::SettingsForm::Host(_))
                    ) {
                        drop(state);
                        if let Some(actions) = &self.actions {
                            (actions.settings.dispatch.borrow_mut())(
                                crate::ui::settings::state::SettingsAction::RequestCloseHost,
                            );
                        }
                        self.redraw_requested = true;
                        return true;
                    }
                    if matches!(
                        state.settings.form.as_ref(),
                        Some(crate::ui::settings::SettingsForm::Harness(_))
                    ) {
                        drop(state);
                        if let Some(actions) = &self.actions {
                            (actions.settings.dispatch.borrow_mut())(
                                crate::ui::settings::state::SettingsAction::RequestCloseHarness,
                            );
                        }
                        self.redraw_requested = true;
                        return true;
                    }
                    // The individual project page steps Back before the
                    // settings sheet itself closes; an active rename cancels
                    // first.
                    if state.settings.open_project.is_some() {
                        let action = if state.settings.project_name_editing {
                            crate::ui::settings::state::SettingsAction::ProjectRenameCancel
                        } else {
                            crate::ui::settings::state::SettingsAction::CloseProject
                        };
                        drop(state);
                        if let Some(actions) = &self.actions {
                            (actions.settings.dispatch.borrow_mut())(action);
                        }
                        self.redraw_requested = true;
                        return true;
                    }
                    state.settings_overlay_open = false;
                    self.redraw_requested = true;
                    return true;
                }
                if state.automations_open {
                    state.leave_automations();
                    self.redraw_requested = true;
                    return true;
                }
                if state.customizations_open {
                    // A Plugins settings surface is stacked over the page:
                    // Escape leaves that surface first, preserving the page and
                    // any unsaved draft, and only a second Escape leaves
                    // Customizations.
                    if state.plugins_page.borrow().surface_open() {
                        state.plugins_page.borrow().close_surface();
                    } else {
                        state.leave_customizations();
                    }
                    self.redraw_requested = true;
                    return true;
                }
                // AG: Escape hides the topmost floating file window (it docks
                // back into the layout its close control docks into).
                let floating = state.spaces.get(state.active_space).and_then(|space| {
                    space
                        .floating
                        .iter()
                        .rev()
                        .find(|pane| pane.overlay && !pane.minimized)
                        .map(|pane| pane.pane_id)
                });
                if let Some(pane) = floating {
                    if state.dock_floating_pane(pane, None) {
                        self.redraw_requested = true;
                        return true;
                    }
                }
            }
        }
        // 349: the Automations popover owns Up/Down/Enter while it is open.
        if let DispatchedEvent::KeyDown { key, .. } = event {
            if self.state.borrow().automations_open {
                if let Some(actions) = &self.actions {
                    match key.as_str() {
                        "ArrowDown" | "ArrowUp" => {
                            let mut state = self.state.borrow_mut();
                            let len = state.crons.len() + 1;
                            let delta = if key == "ArrowDown" { 1 } else { -1 };
                            let current = if state.automations_highlight < len {
                                state.automations_highlight as i32
                            } else if delta > 0 {
                                -1
                            } else {
                                len as i32
                            };
                            state.automations_highlight =
                                (current + delta).rem_euclid(len as i32) as usize;
                            self.redraw_requested = true;
                            return true;
                        }
                        "Enter" => {
                            let (index, enabled, id) = {
                                let state = self.state.borrow();
                                let index = state.automations_highlight;
                                let cron = state.crons.get(index);
                                (
                                    index,
                                    cron.map(|cron| cron.enabled),
                                    cron.map(|cron| cron.id.clone()),
                                )
                            };
                            if let (Some(enabled), Some(id)) = (enabled, id) {
                                (actions.on_cron_toggle.borrow_mut())(id, !enabled);
                            } else if index >= self.state.borrow().crons.len() {
                                (actions.on_cron_create.borrow_mut())();
                            }
                            self.redraw_requested = true;
                            return true;
                        }
                        _ => {}
                    }
                }
            }
        }
        // 1424: the side-panel Overview's keyboard path. "See all" is a
        // mouse-only row element, so the root owns its Tab focus cycle and
        // Enter/Space activation, and the full section page's Back control.
        // The keys are only taken when no text field or composer has focus.
        if let DispatchedEvent::KeyDown { key, modifiers } = event {
            if !modifiers.ctrl && !modifiers.command && !modifiers.alt {
                let mut state = self.state.borrow_mut();
                let overview_active = state.right_sidebar_open
                    && state.active_side_tab_kind() == crate::state::SideTabKind::Overview;
                if overview_active {
                    let page_open = state.overview_section_page.clone();
                    if let Some(page) = page_open {
                        let handled = match key.as_str() {
                            "Escape" | "Backspace" | "ArrowLeft" => {
                                state.close_overview_section_page();
                                true
                            }
                            "Tab" => {
                                *state.overview_focus_key.borrow_mut() = Some(
                                    crate::ui::chrome::OVERVIEW_SECTION_BACK_FOCUS.to_string(),
                                );
                                true
                            }
                            "Enter" | " " | "Space" => {
                                let focused = state.overview_focus_key.borrow().clone()
                                    == Some(
                                        crate::ui::chrome::OVERVIEW_SECTION_BACK_FOCUS.to_string(),
                                    );
                                if focused {
                                    state.close_overview_section_page();
                                    true
                                } else {
                                    false
                                }
                            }
                            _ => {
                                let _ = page;
                                false
                            }
                        };
                        if handled {
                            drop(state);
                            self.redraw_requested = true;
                            return true;
                        }
                    } else {
                        let typing = state.global_search_focused
                            || state.search_focused
                            || state.create_focused
                            || state.composer_focused
                            || state.side_composer_focused
                            || state.space_rename_focused;
                        if !typing {
                            let keys = state.overview_see_all_keys();
                            if key == "Tab" && !keys.is_empty() {
                                let focus = state.overview_focus_key.borrow().clone();
                                let current = focus.as_deref().and_then(|focus| {
                                    focus
                                        .strip_prefix(
                                            crate::ui::chrome::OVERVIEW_SEE_ALL_FOCUS_PREFIX,
                                        )
                                        .and_then(|section| {
                                            keys.iter().position(|key| key == section)
                                        })
                                });
                                let next = match current {
                                    Some(index) if modifiers.shift => {
                                        (index + keys.len() - 1) % keys.len()
                                    }
                                    Some(index) => (index + 1) % keys.len(),
                                    None if modifiers.shift => keys.len() - 1,
                                    None => 0,
                                };
                                *state.overview_focus_key.borrow_mut() = Some(
                                    crate::ui::chrome::overview_see_all_focus_key(&keys[next]),
                                );
                                drop(state);
                                self.redraw_requested = true;
                                return true;
                            }
                            if matches!(key.as_str(), "Enter" | " " | "Space") {
                                let focus = state.overview_focus_key.borrow().clone();
                                let section = focus.as_deref().and_then(|focus| {
                                    focus
                                        .strip_prefix(
                                            crate::ui::chrome::OVERVIEW_SEE_ALL_FOCUS_PREFIX,
                                        )
                                        .map(str::to_string)
                                });
                                if let Some(section) = section {
                                    if keys.iter().any(|key| key == &section) {
                                        state.open_overview_section_page(section);
                                        drop(state);
                                        self.redraw_requested = true;
                                        return true;
                                    }
                                }
                            }
                            if key == "Escape" && state.overview_focus_key.borrow().is_some() {
                                *state.overview_focus_key.borrow_mut() = None;
                                drop(state);
                                self.redraw_requested = true;
                                return true;
                            }
                        }
                    }
                }
            }
        }
        // Global shortcuts (warp-new style pane splitting + pane focus
        // navigation + the command palette). These are handled before the tree
        // so a focused composer cannot swallow the keys.
        if let Some(actions) = &self.actions {
            if let DispatchedEvent::KeyDown { .. } = event {
                // The onboarding overlay owns the keyboard while it is up: no
                // chord opens a panel or moves a pane behind it. The overlay
                // itself decides what the key means.
                if self.state.borrow().onboarding_open {
                    return self.element.dispatch_event(event, ctx, app);
                }
                let DispatchedEvent::KeyDown { key, modifiers } = event else {
                    return false;
                };
                let has_ctrl_cmd = modifiers.ctrl || modifiers.command;
                // Cmd+K opens the keyboard shortcuts panel, the one menu that
                // lists the chords. Ctrl+. is the same panel's own chord.
                if has_ctrl_cmd && !modifiers.shift && key.eq_ignore_ascii_case("k") {
                    (actions.on_toggle_shortcuts_help.borrow_mut())();
                    return true;
                }
                // Cmd/Ctrl+, opens Settings, the same command the macOS native
                // app menu binds. Handling it before the tree gives Windows and
                // Linux the advertised chord as well.
                if has_ctrl_cmd && !modifiers.shift && !modifiers.alt && key == "," {
                    (actions.on_settings.borrow_mut())();
                    return true;
                }
                // Cmd/Ctrl+Shift+I toggles the global inbox: approvals,
                // questions and terminal reports from every pane.
                if has_ctrl_cmd && modifiers.shift && key.eq_ignore_ascii_case("i") {
                    (actions.on_inbox.borrow_mut())();
                    return true;
                }
                if has_ctrl_cmd && !modifiers.shift && key == " " {
                    (actions.on_split_right.borrow_mut())();
                    return true;
                }
                // Ctrl+. opens the keyboard shortcuts panel, grok-build's own
                // binding for its cheatsheet. Shift is not part of the chord, so
                // it stays free for whatever the panes bind next.
                if modifiers.ctrl && !modifiers.shift && !modifiers.alt && key == "." {
                    (actions.on_toggle_shortcuts_help.borrow_mut())();
                    return true;
                }
                if has_ctrl_cmd && modifiers.shift && key.eq_ignore_ascii_case("d") {
                    (actions.on_split_down.borrow_mut())();
                    return true;
                }
                // Linux/Windows title-bar menu shortcuts: F11 toggles
                // fullscreen and Ctrl+Shift+B toggles the right sidebar, the
                // same commands the native macOS menu binds to its own chords.
                #[cfg(not(target_os = "macos"))]
                {
                    if key == "F11" && !has_ctrl_cmd && !modifiers.alt && !modifiers.shift {
                        (actions.on_toggle_fullscreen.borrow_mut())();
                        return true;
                    }
                    if has_ctrl_cmd
                        && modifiers.shift
                        && !modifiers.alt
                        && key.eq_ignore_ascii_case("b")
                    {
                        (actions.on_toggle_right_sidebar.borrow_mut())();
                        return true;
                    }
                }
                // Cmd/Ctrl+Shift+E folds or unfolds the whole Files tree: every
                // open folder closes, or every folder under the root opens.
                if has_ctrl_cmd && modifiers.shift && key.eq_ignore_ascii_case("e") {
                    (actions.on_toggle_explorer_all.borrow_mut())();
                    return true;
                }
                // Cmd/Ctrl+Shift+L cycles the active space's layout through
                // BSP, master-stack, floating and carousel.
                if has_ctrl_cmd && modifiers.shift && key.eq_ignore_ascii_case("l") {
                    (actions.on_cycle_layout.borrow_mut())();
                    return true;
                }
                // Cmd/Ctrl+Shift+N opens the saved-host picker: a new terminal
                // pane bound to an arbitrary `ssh -t` host.
                if has_ctrl_cmd && modifiers.shift && key.eq_ignore_ascii_case("n") {
                    (actions.on_open_ssh_host_picker.borrow_mut())();
                    return true;
                }
                // Cmd/Ctrl+Shift+W opens the workflow runs in the active pane,
                // or closes the view already there.
                if has_ctrl_cmd && modifiers.shift && key.eq_ignore_ascii_case("w") {
                    (actions.on_toggle_workflow_view.borrow_mut())();
                    return true;
                }
                if has_ctrl_cmd && !modifiers.shift && key.eq_ignore_ascii_case("w") {
                    (actions.on_close_pane.borrow_mut())();
                    return true;
                }
                // Cmd/Ctrl+F raises the active agent pane's whole-transcript
                // filter, the bar the transcript draws over its terminal blocks.
                // A shell pane answers the same chord itself, beside Cmd+Shift+F
                // and the alternate-screen rule, so the root leaves every shell
                // pane's filter keys to that pane.
                if has_ctrl_cmd
                    && !modifiers.shift
                    && !modifiers.alt
                    && key.eq_ignore_ascii_case("f")
                {
                    let mut state = self.state.borrow_mut();
                    let pane_id = state.active_pane_id;
                    if matches!(state.pane_view(pane_id), BlockView::Agent { .. }) {
                        let filter = state
                            .terminal_global_filters
                            .entry(pane_id)
                            .or_default()
                            .clone();
                        drop(state);
                        toggle_terminal_filter(&filter);
                        return true;
                    }
                }
                // Ctrl+Tab / Ctrl+Shift+Tab walk the tab strip. Ctrl only: the
                // OS eats Cmd+Tab before the window sees it, and staying off
                // the Cmd family keeps the chord clear of the menus.
                if modifiers.ctrl && !modifiers.command && key == "Tab" {
                    let delta = if modifiers.shift { -1 } else { 1 };
                    (actions.on_switch_space.borrow_mut())(delta);
                    return true;
                }
                // Cmd/Ctrl+N starts a new conversation, the same action the
                // sidebar's "New conversation" row runs (and focuses the new
                // composer). The shifted chord stays the SSH host picker above.
                if has_ctrl_cmd
                    && !modifiers.shift
                    && !modifiers.alt
                    && key.eq_ignore_ascii_case("n")
                {
                    (actions.on_create_submit.borrow_mut())();
                    return true;
                }
                // Cmd/Ctrl+1 … Cmd/Ctrl+9 select the 1st … 9th conversation in
                // the sidebar's visible list order — the numbers its cards
                // advertise while the chord modifier is held. Remote/SSH
                // windows carry their own list in state, so the same mapping
                // selects from that window's conversations. A digit past the
                // list does nothing. Only the modifier makes it a chord, so a
                // digit typed into a field still arrives as text.
                if has_ctrl_cmd && !modifiers.shift && !modifiers.alt {
                    if let Some(slot) = conversation_digit(key) {
                        // The cached model is the exact order the last frame's
                        // sidebar drew, so the advertised digit selects that
                        // card without re-filtering the list on the key event.
                        let target = self.sidebar_cache.model.visible_ids.get(slot).cloned();
                        if let Some(id) = target {
                            (actions.on_select_conversation.borrow_mut())(id);
                        }
                        return true;
                    }
                }
                // Cmd/Ctrl+Shift+1 … Cmd/Ctrl+Shift+8 select a workspace by the
                // number its tab advertises while the chord modifier is held:
                // the shifted family keeps workspace switching working now that
                // Cmd/Ctrl+1..9 belongs to the sidebar's conversation cards.
                // There is no ninth workspace slot, as in a browser's tab
                // strip, and a digit past the last tab does nothing.
                if has_ctrl_cmd && modifiers.shift && !modifiers.alt {
                    if let Some(index) = workspace_digit(key) {
                        if index < self.state.borrow().spaces.len() {
                            // A chord is not a click: it never continues the
                            // pointer's multi-click run, so landing on a tab
                            // that was double-clicked a moment ago selects it
                            // instead of reopening its rename field.
                            self.state.borrow_mut().space_press_run.borrow_mut().take();
                            (actions.on_workspace_click.borrow_mut())(index);
                            return true;
                        }
                    }
                }
                // Pane focus navigation: Ctrl/Cmd+Arrows move between panes.
                if has_ctrl_cmd && !modifiers.shift && !modifiers.alt {
                    let dir = match key.as_str() {
                        "ArrowLeft" => Some(crate::ui::NavDir::Left),
                        "ArrowRight" => Some(crate::ui::NavDir::Right),
                        "ArrowUp" => Some(crate::ui::NavDir::Up),
                        "ArrowDown" => Some(crate::ui::NavDir::Down),
                        _ => None,
                    };
                    if let Some(dir) = dir {
                        (actions.on_pane_navigate.borrow_mut())(dir);
                        return true;
                    }
                }
            }
        }
        self.element.dispatch_event(event, ctx, app)
    }
}

impl RootView {
    /// The open menu's claim on the window, before the tree sees the event.
    ///
    /// Returns true when the event was the menu's and must not reach anything
    /// else. The rules are the native counterpart of a portal-rendered menu in
    /// the web:
    ///
    /// * an `Escape` closes the menu and goes no further;
    /// * a press on the menu's own surface is left to the tree (the menu's
    ///   elements handle it);
    /// * a press on the menu's own trigger is left alone as well — the menu
    ///   toggles itself through it, the way a drop-down's trigger does;
    /// * a press anywhere else closes the menu first, and then goes on to what
    ///   it landed on (the web's document `pointerdown` listener does not
    ///   swallow the click either: the page still reacts, the menu only steps
    ///   out of the way);
    /// * a pointer move over the surface of a paint-hover menu is the menu's
    ///   and is not passed on, so nothing behind it updates hover from the
    ///   event stream. Menus that move their own highlight from pointer events
    ///   (the composer's model card, the slash card) still receive them.
    fn guard_open_menu(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        if !app.open_menus.is_open() {
            return false;
        }
        // A top-layer menu that overlaps other interactive surfaces (the
        // model popover over the queued card, side panel or another popover)
        // receives presses on its own surface directly, before the tree can
        // hand them to the element painted underneath it.
        if let DispatchedEvent::Scroll {
            position: Some(position),
            ..
        } = event
        {
            if app.open_menus.pointer_on_surface(*position) {
                if let Some(target) = app.open_menus.pointer_target() {
                    return target.borrow_mut().dispatch_event(event, ctx, app);
                }
            }
        }
        match event {
            DispatchedEvent::KeyDown { key, modifiers } => {
                // Plain Escape only: a chorded Escape belongs to whatever binds
                // it. Menu keyboard navigation (arrows, Enter) is untouched.
                if key == "Escape"
                    && !modifiers.command
                    && !modifiers.ctrl
                    && !modifiers.alt
                    && !modifiers.shift
                {
                    app.open_menus.close();
                    self.redraw_requested = true;
                    return true;
                }
                false
            }
            DispatchedEvent::MouseDown { position, button } => {
                // Only the primary button dismisses: a right press is a gesture
                // of its own (it is what opens a context menu, and on the tab a
                // context menu already belongs to it closes that menu through
                // its own toggle), so treating it as a dismissal would have the
                // two cancel out.
                if *button != BUTTON_PRIMARY {
                    return false;
                }
                if app.open_menus.pointer_on_surface(*position) {
                    if let Some(target) = app.open_menus.pointer_target() {
                        let _ = target.borrow_mut().dispatch_event(event, ctx, app);
                        return true;
                    }
                    return false;
                }
                if app.open_menus.pointer_on_anchor(*position) {
                    return false;
                }
                app.open_menus.close();
                self.redraw_requested = true;
                // The press itself is not the menu's: let the control or row it
                // landed on take it, now that the menu is out of the way.
                false
            }
            DispatchedEvent::MouseUp { position, button } => {
                // The matching release of a press on a top-layer menu's own
                // surface belongs to that menu too (row clicks fire on the
                // release); do not let it fall through to an overlapping
                // element underneath.
                if *button != BUTTON_PRIMARY {
                    return false;
                }
                if app.open_menus.pointer_on_surface(*position) {
                    if let Some(target) = app.open_menus.pointer_target() {
                        let _ = target.borrow_mut().dispatch_event(event, ctx, app);
                        return true;
                    }
                }
                false
            }
            DispatchedEvent::MouseMove { position } => {
                app.open_menus.pointer() == MenuPointer::Paint
                    && app.open_menus.pointer_on_surface(*position)
            }
            _ => false,
        }
    }
}

/// The conversation slot a chord digit names: `1` is the first visible card,
/// `9` the ninth. Every other key names no conversation.
fn conversation_digit(key: &str) -> Option<usize> {
    key.parse::<usize>()
        .ok()
        .filter(|digit| (1..=9).contains(digit))
        .map(|digit| digit - 1)
}

/// The workspace a chord digit names under the shifted workspace chord: `1`
/// is the first tab, `8` the eighth. `9` is left out, as in a browser's tab
/// strip. Some keyboard layouts report Shift+1 as `!` (and so on) in the key
/// event, so both the layout's shifted symbol and the bare digit name the slot.
fn workspace_digit(key: &str) -> Option<usize> {
    let digit = match key {
        "!" => 1,
        "@" => 2,
        "#" => 3,
        "$" => 4,
        "%" => 5,
        "^" => 6,
        "&" => 7,
        "*" => 8,
        other => other.parse::<usize>().ok()?,
    };
    (1..=8).contains(&digit).then_some(digit - 1)
}

/// Whether `modifiers` reports the platform's chord modifier down: Command on
/// macOS, Ctrl everywhere else — the two the tab hints spell out. Either key
/// counts so the sidebar/tab hints follow the same chords the root's own
/// shortcuts accept (`has_ctrl_cmd = ctrl || command`).
fn chord_modifier_down(modifiers: &goble_ui::event::ModifiersState) -> bool {
    modifiers.command || modifiers.ctrl
}

impl RootView {
    /// Keep the chord-modifier flag in step with the keyboard. A modifier key
    /// reports itself as a bare modifier change rather than as a key press, so
    /// the platform forwards it as one; a key press or release that carries the
    /// modifiers is read too, and a window that loses the keyboard clears the
    /// flag outright — Cmd-Tabbing away sends no release for the key that was
    /// down, and the hints would otherwise stay painted.
    ///
    /// Nothing here consumes the event: a release that changes nothing is
    /// ordinary typing as far as the tree is concerned.
    fn track_chord_modifier(&mut self, event: &DispatchedEvent) {
        let held = match event {
            DispatchedEvent::Modifiers { modifiers } => chord_modifier_down(modifiers),
            DispatchedEvent::KeyDown { modifiers, .. } => chord_modifier_down(modifiers),
            DispatchedEvent::KeyUp { modifiers, .. } => chord_modifier_down(modifiers),
            DispatchedEvent::Focus { gained: false } => false,
            _ => return,
        };
        if self.state.borrow_mut().set_command_held(held) {
            self.redraw_requested = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use goble_ui::elements::{Axis, Scrollable};
    use goble_ui::geometry::vec2f;
    use goble_ui::{ScrollState, SizeConstraint};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    /// Mount a real root over an in-memory store, as the root-view cases do.
    fn root() -> (RootView, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let view = RootView::new(&AppContext::default(), &desktop, None);
        // Mounting the first window starts the app's background integration
        // detection pass, which deliberately holds the frame clock open until
        // it lands. A case about an idle window measures the window, not that
        // startup pass, so let it finish first.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while goble_core::integration::snapshot_all_pending() {
            assert!(
                std::time::Instant::now() < deadline,
                "the startup integration detection pass settles"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        (view, dir)
    }

    /// A transcript glide is over in a fraction of a second, which the idle
    /// heartbeat (250ms a frame) cannot carry: while one runs, the frame clock
    /// has to stay at the active rate, and it has to let go once the glide has
    /// landed.
    #[test]
    fn a_transcript_glide_keeps_the_frame_clock_at_the_active_rate() {
        let (view, _dir) = root();
        assert!(
            !view.wants_animation(),
            "a window with nothing in flight idles"
        );

        // Pane 1's transcript, as the app itself registers it.
        let scroll = {
            let mut state = view.state.borrow_mut();
            state.ensure_pane_controls();
            state
                .pane_chat_scroll
                .entry(1)
                .or_insert_with(|| Rc::new(RefCell::new(ScrollState::following())))
                .clone()
        };
        let app = AppContext::default();
        let constraint = SizeConstraint::loose(vec2f(400.0, 200.0));
        let laid_out = |height: f32| {
            Scrollable::new(
                goble_ui::elements::Empty::new()
                    .with_size(vec2f(100.0, height))
                    .finish(),
                Axis::Vertical,
            )
            .with_state(Rc::clone(&scroll))
            .layout(constraint, &mut LayoutContext, &app);
        };

        // The pane opens on its transcript, at the end of it.
        laid_out(400.0);
        assert!(!view.wants_animation(), "an opened transcript is at rest");

        // A long answer arrives in one frame: the transcript glides to it.
        laid_out(3000.0);
        assert!(
            scroll.borrow().is_animating(),
            "the new content is glided to, not jumped to"
        );
        assert!(
            view.wants_animation(),
            "the glide needs the active frame rate"
        );

        // The glide lands, and the window goes quiet again.
        while scroll.borrow().is_animating() {
            scroll.borrow_mut().advance(0.016);
        }
        assert!(
            !view.wants_animation(),
            "a landed glide no longer asks for frames"
        );
    }
}
