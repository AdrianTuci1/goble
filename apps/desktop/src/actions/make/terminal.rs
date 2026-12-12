//! Terminal action bindings: one field of [`UiActions`] per
//! callback this surface owns. Moved verbatim from the former `make_actions`.

use super::asks::*;
use super::spaces::*;
use super::*;

pub(super) struct TerminalBindings {
    pub on_shell_line: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_close_pane: Rc<RefCell<dyn FnMut()>>,
    pub on_close_unsaved_save: Rc<RefCell<dyn FnMut()>>,
    pub on_close_unsaved_discard: Rc<RefCell<dyn FnMut()>>,
    pub on_close_unsaved_cancel: Rc<RefCell<dyn FnMut()>>,
    pub on_new_terminal: Rc<RefCell<dyn FnMut()>>,
    pub on_terminal_command: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_run_shell_command: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_launch_tui_agent: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_select_space: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_switch_space: Rc<RefCell<dyn FnMut(i32)>>,
    pub on_add_space: Rc<RefCell<dyn FnMut()>>,
    pub on_close_space: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_add_space_with_medium: Rc<RefCell<dyn FnMut(String)>>,
    pub on_add_agent_space: Rc<RefCell<dyn FnMut()>>,
    pub on_new_cloud_agent: Rc<RefCell<dyn FnMut()>>,
    pub on_open_add_medium: Rc<RefCell<dyn FnMut()>>,
    pub on_add_medium_draft_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_add_medium_focus_change: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_add_medium_close: Rc<RefCell<dyn FnMut()>>,
    pub on_space_press: Rc<RefCell<dyn FnMut(usize, Vector2F)>>,
    pub on_space_hover: Rc<RefCell<dyn FnMut(Option<usize>)>>,
    pub on_space_reorder: Rc<RefCell<dyn FnMut(usize, usize)>>,
    pub on_space_release: Rc<RefCell<dyn FnMut()>>,
    pub on_pane_activate: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_pane_navigate: Rc<RefCell<dyn FnMut(NavDir)>>,
    pub on_pane_drag_start: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_pane_drag_move: Rc<RefCell<dyn FnMut(u64, f32)>>,
    pub on_pane_drag_end: Rc<RefCell<dyn FnMut()>>,
    pub on_pane_lift: Rc<RefCell<dyn FnMut(u64, Vector2F)>>,
    pub on_pane_lift_move: Rc<RefCell<dyn FnMut(Vector2F, Option<usize>, Option<PaneDropTarget>)>>,
    pub on_pane_drop: Rc<RefCell<dyn FnMut(Option<usize>, Option<PaneDropTarget>)>>,
    pub on_agent_delete: Rc<RefCell<dyn FnMut(String)>>,
}

pub(super) fn bindings(ctx: &MakeContext<'_>) -> TerminalBindings {
    let state = Rc::clone(ctx.state);
    let desktop = ctx.desktop.clone();
    let media = Rc::clone(ctx.media);
    let on_run_shell_command = Rc::clone(&state);
    let desktop_run_shell = desktop.clone();
    let on_shell_line = Rc::clone(&state);
    let desktop_shell_line = desktop.clone();
    let on_new_terminal = Rc::clone(&state);
    let on_close_pane = Rc::clone(&state);
    let on_close_unsaved_save = Rc::clone(&state);
    let on_close_unsaved_discard = Rc::clone(&state);
    let on_close_unsaved_cancel = Rc::clone(&state);
    let on_terminal_cmd = Rc::clone(&state);
    let on_launch_tui_agent = Rc::clone(&state);
    let desktop_launch_tui = desktop.clone();
    let on_select_space = Rc::clone(&state);
    let on_switch_space = Rc::clone(&state);
    let on_add_space = Rc::clone(&state);
    let on_add_space_with_medium = Rc::clone(&state);
    let on_add_agent_space = Rc::clone(&state);
    let on_new_cloud_agent = Rc::clone(&state);
    let on_open_add_medium = Rc::clone(&state);
    let on_add_medium_draft_change = Rc::clone(&state);
    let on_add_medium_focus_change = Rc::clone(&state);
    let on_add_medium_close = Rc::clone(&state);
    let on_space_press = Rc::clone(&state);
    let on_space_hover = Rc::clone(&state);
    let on_space_reorder = Rc::clone(&state);
    let on_space_release = Rc::clone(&state);
    let on_close_space = Rc::clone(&state);
    let on_pane_activate = Rc::clone(&state);
    let on_pane_navigate = Rc::clone(&state);
    let on_pane_drag_start = Rc::clone(&state);
    let on_pane_drag_move = Rc::clone(&state);
    let on_pane_drag_end = Rc::clone(&state);
    let on_pane_lift = Rc::clone(&state);
    let on_pane_lift_move = Rc::clone(&state);
    let on_pane_drop = Rc::clone(&state);
    let on_agent_delete = Rc::clone(&state);
    let desktop_new_terminal = desktop.clone();
    let desktop_close_pane = desktop.clone();
    let desktop_close_unsaved_save = desktop.clone();
    let desktop_close_unsaved_discard = desktop.clone();
    let desktop_term_cmd = desktop.clone();
    let desktop_select_space = desktop.clone();
    let desktop_switch_space = desktop.clone();
    let desktop_close_space = desktop.clone();
    let desktop_add_space = desktop.clone();
    let desktop_add_space_with_medium = desktop.clone();
    let desktop_add_agent = desktop.clone();
    let desktop_new_cloud_agent = desktop.clone();
    let desktop_space_reorder = desktop.clone();
    let desktop_pane_activate = desktop.clone();
    let desktop_pane_navigate = desktop.clone();
    let desktop_pane_drag = desktop.clone();
    let desktop_pane_drop = desktop.clone();
    let desktop_agent_delete = desktop.clone();
    let media_new_terminal = Rc::clone(&media);
    let media_term_cmd = Rc::clone(&media);
    let media_add_space = Rc::clone(&media);
    let media_add_space_with_medium = Rc::clone(&media);
    let media_add_agent = Rc::clone(&media);
    let media_new_cloud_agent = Rc::clone(&media);
    let media_select_space = Rc::clone(&media);
    let media_switch_space = Rc::clone(&media);
    let media_close_space = Rc::clone(&media);
    TerminalBindings {
        on_shell_line: Rc::new(RefCell::new(move |pane_id: u64, line: String| {
            let mut state = on_shell_line.borrow_mut();
            state.note_shell_line(pane_id, &line);
            if !crate::terminal::command_installed(&line) {
                return;
            }
            if let Some(spec) =
                crate::terminal::TuiAgent::detect(&line).and_then(|agent| agent.spec())
            {
                state.bind_pane_harness_chat(pane_id, spec, desktop_shell_line.as_deref());
                state.open_harness_agent_view(pane_id);
            }
        })),
        on_close_pane: Rc::new(RefCell::new(move || {
            let mut state = on_close_pane.borrow_mut();
            let pane_id = state.active_pane_id;
            state.request_close_pane(pane_id, desktop_close_pane.as_deref());
        })),
        on_close_unsaved_save: Rc::new(RefCell::new(move || {
            let mut state = on_close_unsaved_save.borrow_mut();
            // Only one of the two can be pending: a file chip or a whole pane.
            state.close_pending_file_save(desktop_close_unsaved_save.as_deref());
            state.close_pending_pane_save(desktop_close_unsaved_save.as_deref());
        })),
        on_close_unsaved_discard: Rc::new(RefCell::new(move || {
            let mut state = on_close_unsaved_discard.borrow_mut();
            state.close_pending_file_discard(desktop_close_unsaved_discard.as_deref());
            state.close_pending_pane_discard(desktop_close_unsaved_discard.as_deref());
        })),
        on_close_unsaved_cancel: Rc::new(RefCell::new(move || {
            let mut state = on_close_unsaved_cancel.borrow_mut();
            state.cancel_pending_file_close();
            state.cancel_pending_pane_close();
        })),
        // Cmd+Enter in a terminal pane: route the pane's current input through
        // the default harness (an agent turn), scoped to that pane's own
        // conversation + cwd + medium/project. This mirrors `on_send_message`
        // for the chat composer, but keyed to the terminal's pane so the turn
        // lands on the right conversation and project.
        // Cmd/Ctrl+Enter in a terminal pane: run the turn on the terminal's own
        // conversation. A brand-new conversation is only created once, when the
        // pane has no conversation yet, so subsequent messages keep appending to
        // the thread the user is on (no accidental new conversation each send).
        on_new_terminal: Rc::new(RefCell::new(move || {
            let (mut state, media) = (on_new_terminal.borrow_mut(), media_new_terminal.borrow());
            split_active_pane(
                &mut state,
                SplitDir::Vertical,
                desktop_new_terminal.as_ref(),
                &media,
                PaneKind::Terminal,
            );
            drop(media);
            if let Some(desktop) = &desktop_new_terminal {
                state.save_panes(desktop);
            }
        })),
        on_terminal_command: Rc::new(RefCell::new(move |pane_id: u64, text: String| {
            let mut state = on_terminal_cmd.borrow_mut();
            // The terminal pane's cwd is the working dir its shell was spawned
            // in; keep that path so the agent turn is scoped to the same folder.
            let cwd = state
                .pane_sessions
                .get(&pane_id)
                .map(|s| s.path.clone())
                .unwrap_or_default();
            // A turn that cannot run opens no conversation either: no model means
            // nothing to answer the prompt, so the composer shows the notice band
            // and the sidebar gains no row for a turn that never happened.
            if state.can_run_agent_turn(pane_id) && !state.pane_owns_conversation(pane_id) {
                state.bind_pane_new_conversation(pane_id, desktop_term_cmd.as_deref());
            }
            // Re-seat the pane's path (a fresh pane session may not have one).
            if let Some(session) = state.pane_sessions.get_mut(&pane_id) {
                if session.path.is_empty() {
                    session.path = cwd.clone();
                }
            }
            send_agent_prompt(
                &mut state,
                desktop_term_cmd.as_ref(),
                &media_term_cmd,
                &text,
                pane_id,
            );
        })),
        // The terminal pane's rich input: a submitted line is a shell command
        // for this pane's own PTY, exactly what the grid above the bar does
        // with a line the user types there.
        on_run_shell_command: Rc::new(RefCell::new(move |pane_id: u64, text: String| {
            let mut state = on_run_shell_command.borrow_mut();
            // The shell's own bar: the command is the shell's, so it stays in
            // the shell's history (no conversation to own it). Attachments are
            // an agent-turn payload and a shell command has nowhere to put them,
            // so they stay on the composer for the next agent submit rather than
            // being silently eaten here.
            run_terminal_command(
                &mut state,
                &text,
                pane_id,
                None,
                desktop_run_shell.as_deref(),
            );
            // The composer cleared its own editor on submit; the app-owned draft
            // is what the next frame rebuilds that editor from, so it clears
            // here too — for this pane, which the submit just activated.
            if let Some(session) = state.pane_sessions.get_mut(&pane_id) {
                session.draft.clear();
            }
            if state.active_pane_id == pane_id {
                state.composer_draft.clear();
            }
        })),
        // Launch a real TUI agent (codex/claude/...) inside a pane's PTY. The
        // pane must already have a terminal session (a terminal pane); we ensure
        // one so a freshly split pane also works, then hand the command to the
        // shell and flip the pane to native-first agent mode.
        on_launch_tui_agent: Rc::new(RefCell::new(move |pane_id: u64, command: String| {
            // The shell starts in this pane's own directory, the directory its
            // pill names: a shell started anywhere else reports where it landed,
            // and the pane follows its own shell.
            let (cwd, terminal) = {
                let state = on_launch_tui_agent.borrow();
                (
                    state
                        .pane_sessions
                        .get(&pane_id)
                        .map(|session| session.path.clone())
                        .unwrap_or_default(),
                    state.terminal.clone(),
                )
            };
            {
                let mut reg = terminal.borrow_mut();
                reg.ensure_session(pane_id, &cwd);
                reg.launch_agent(pane_id, &command);
                reg.set_input(pane_id, String::new());
            }
            // The launched harness is a conversation of its own: it takes a
            // sidebar chat named for it, exactly as the same command typed into
            // the shell's bar does — and its agent view opens with it, so the
            // harness is worked through goble's agent surface rather than its
            // TUI screen. A harness this machine does not have keeps the shell's
            // own `command not found` as its answer, with no view for a program
            // that is not there.
            let spec = crate::terminal::command_installed(&command)
                .then(|| crate::terminal::TuiAgent::detect(&command))
                .flatten()
                .and_then(|agent| agent.spec());
            if let Some(spec) = spec {
                let mut state = on_launch_tui_agent.borrow_mut();
                state.bind_pane_harness_chat(pane_id, spec, desktop_launch_tui.as_deref());
                state.open_harness_agent_view(pane_id);
            }
        })),
        on_select_space: Rc::new(RefCell::new(move |index: usize| {
            let mut state = on_select_space.borrow_mut();
            if index < state.spaces.len() {
                state.active_space = index;
                state.spaces[index].recompute_layout();
                state.active_pane_id = state.spaces[index].root.first_leaf_id();
                // The tab carries the environment it was opened on. Bring the
                // window's selector (and the sidebar's filter) onto it, or the
                // tab would show the previous tab's conversations.
                state.workspace_routing = None;
                adopt_space_medium(&mut state, &media_select_space, index);
            }
            state.sync_side_panel_to_active_conversation(desktop_select_space.as_deref());
            state.sync_active_view();
            if let Some(desktop) = &desktop_select_space {
                state.refresh_messages(desktop);
                state.save_panes(desktop);
            }
            adopt_space_routing(&mut state, index);
        })),
        // Walk the tab strip (Ctrl+Tab / Ctrl+Shift+Tab). A single-tab
        // workspace has nowhere to go, so nothing is refreshed or persisted.
        on_switch_space: Rc::new(RefCell::new(move |delta: i32| {
            let mut state = on_switch_space.borrow_mut();
            if !state.switch_space(delta) {
                return;
            }
            let active = state.active_space;
            state.workspace_routing = None;
            adopt_space_medium(&mut state, &media_switch_space, active);
            state.sync_side_panel_to_active_conversation(desktop_switch_space.as_deref());
            state.sync_active_view();
            if let Some(desktop) = &desktop_switch_space {
                state.refresh_messages(desktop);
                state.save_panes(desktop);
            }
            adopt_space_routing(&mut state, active);
        })),
        // Close a space (tab) by index. The last remaining space is never
        // removed: it resets to a fresh empty chat pane, so closing a tab never
        // exits the program (the previous behavior owned the single pane and a
        // close on it tore the window down).
        on_add_space: Rc::new(RefCell::new(move || {
            let mut state = on_add_space.borrow_mut();
            let medium_id = media_add_space.borrow().selected_medium_id().to_string();
            let routing = crate::media::medium_routing(&medium_id);
            let id = state.next_pane_id;
            state.next_pane_id += 1;
            // An unnamed space: its tab derives its label from what it holds —
            // here the working directory the pane opens in.
            state.spaces.push(
                Space::unnamed(Pane::Leaf {
                    id,
                    kind: PaneKind::Terminal,
                })
                .with_medium(medium_id.clone()),
            );
            state.active_space = state.spaces.len() - 1;
            state.active_pane_id = id;
            state.workspace_routing = Some(WorkspaceRouting::from_routing(routing));
            ensure_pane_hover(&mut state, id);
            // A new space is a plain PTY with its own cwd. No conversation is
            // created here: the thread appears only once an agent turn runs in
            // the pane (see `on_terminal_command`), so opening a workspace never
            // leaves an empty "New conversation" row behind.
            let project_id = media_add_space
                .borrow()
                .default_project_for_medium(&medium_id);
            let path = default_pane_path(&project_id, desktop_add_space.as_deref());
            state.set_active_pane_path(path);
            state.refresh_space_labels();
            state.sync_active_view();
            if let Some(desktop) = &desktop_add_space {
                state.save_panes(desktop);
            }
        })),
        // Add a new space whose default environment is `medium_id`: open a fresh
        // PTY pane scoped to that medium's default project. The workspace has no
        // conversation until an agent turn runs in it.
        on_close_space: Rc::new(RefCell::new(move |index: usize| {
            let mut state = on_close_space.borrow_mut();
            close_space_at(&mut state, index, desktop_close_space.as_deref());
            // The tab that took the closed one's place brings its own
            // environment with it.
            let active = state.active_space;
            adopt_space_medium(&mut state, &media_close_space, active);
            state.sync_side_panel_to_active_conversation(desktop_close_space.as_deref());
            adopt_space_routing(&mut state, active);
        })),
        on_add_space_with_medium: Rc::new(RefCell::new(move |medium_id: String| {
            let mut state = on_add_space_with_medium.borrow_mut();
            // A space on Remote before anything is configured asks for the
            // configuration first; saving opens the space.
            if medium_id == "remote" && !state.remote_configured() {
                state.open_remote_settings_tab(desktop_add_space_with_medium.as_deref());
                return;
            }
            add_space_with_medium(
                &mut state,
                &media_add_space_with_medium,
                desktop_add_space_with_medium.as_deref(),
                &medium_id,
            );
        })),
        // A new space holding an agent pane: the surface a fresh conversation
        // starts on, in the environment "+" would use. It is the sidebar's "New
        // conversation" row without the subject — the tab opens on the
        // placeholder, which the agent replaces once it has answered in it.
        on_add_agent_space: Rc::new(RefCell::new(move || {
            let mut state = on_add_agent_space.borrow_mut();
            create_conversation_space(
                &mut state,
                &media_add_agent,
                desktop_add_agent.as_ref(),
                NEW_CONVERSATION_TITLE,
                None,
            );
        })),
        // "Cloud agent": the surface a run on a worker starts on. The tab holds
        // an agent pane over a fresh conversation routed to Remote, so the
        // pane opens as a viewer and its landing invites the run. Remote asks
        // for its configuration first, exactly as the environment rows do.
        on_new_cloud_agent: Rc::new(RefCell::new(move || {
            let mut state = on_new_cloud_agent.borrow_mut();
            if !state.remote_configured() {
                state.open_remote_settings_tab(desktop_new_cloud_agent.as_deref());
                return;
            }
            create_conversation_space(
                &mut state,
                &media_new_cloud_agent,
                desktop_new_cloud_agent.as_ref(),
                NEW_CONVERSATION_TITLE,
                Some("remote"),
            );
            // A ready platform table is where the worker ships: the tab's
            // viewer then has a sandbox behind it instead of only a routing.
            let Some(agent) = state
                .remote_agents
                .iter()
                .find(|agent| agent.enabled && agent.missing.is_empty())
                .cloned()
            else {
                return;
            };
            let Some(desktop) = desktop_new_cloud_agent.clone() else {
                return;
            };
            state.begin_remote_deploy(&agent);
            // The environment's project, when it names a durable one: the
            // service takes the only project when nothing is named.
            let selected = media_new_cloud_agent
                .borrow()
                .selected_project_id()
                .to_string();
            let project = desktop
                .list_projects()
                .into_iter()
                .find(|project| project.project_id.0 == selected)
                .map(|project| project.project_id.0);
            drop(state);
            spawn_remote_deploy(desktop, agent.name, project);
        })),
        // The topbar "+" menu's "Add new medium…" item opens the add-medium dialog.
        on_open_add_medium: Rc::new(RefCell::new(move || {
            let mut state = on_open_add_medium.borrow_mut();
            state.add_medium_dialog_open = true;
            state.add_medium_draft.clear();
            state.add_medium_focused = true;
        })),
        on_add_medium_draft_change: Rc::new(RefCell::new(move |value: String| {
            on_add_medium_draft_change.borrow_mut().add_medium_draft = value;
        })),
        on_add_medium_focus_change: Rc::new(RefCell::new(move |focused: bool| {
            on_add_medium_focus_change.borrow_mut().add_medium_focused = focused;
        })),
        on_add_medium_close: Rc::new(RefCell::new(move || {
            let mut state = on_add_medium_close.borrow_mut();
            state.add_medium_dialog_open = false;
            state.add_medium_draft.clear();
            state.add_medium_focused = false;
        })),
        on_space_press: Rc::new(RefCell::new(move |index: usize, at: Vector2F| {
            let mut state = on_space_press.borrow_mut();
            state.space_press = Some(index);
            state.space_press_at = Some(at);
            state.space_hover = Some(index);
            // The press, not the release, is what the double click is counted
            // from: the count is warp-new's own rule (`SpacePressRun`), read
            // here and acted on by `on_workspace_click` when the button comes
            // back up. A press on a different tab, or one that arrives after
            // the window, starts a run of its own.
            let now = std::time::Instant::now();
            let run = state.space_press_run.clone();
            let count = run
                .borrow()
                .filter(|run| {
                    run.index == index
                        && now.duration_since(run.pressed_at).as_millis() <= MULTI_CLICK_INTERVAL_MS
                })
                .map(|run| run.count + 1)
                .unwrap_or(1);
            *run.borrow_mut() = Some(SpacePressRun {
                index,
                pressed_at: now,
                count,
            });
        })),
        on_space_hover: Rc::new(RefCell::new(move |hover: Option<usize>| {
            on_space_hover.borrow_mut().space_hover = hover;
        })),
        on_space_reorder: Rc::new(RefCell::new(move |from: usize, to: usize| {
            let mut state = on_space_reorder.borrow_mut();
            let len = state.spaces.len();
            if from >= len || to >= len {
                return;
            }
            // The tab follows the pointer from `to` on, even while it has not
            // crossed a neighbour yet: that is what tells the release this was
            // a drag and not a click. A move that changes nothing still records
            // it, so a press that travelled never turns into a select.
            state.space_drag = Some(to);
            if from == to {
                return;
            }
            state.reorder_space(from, to);
            if let Some(desktop) = &desktop_space_reorder {
                state.save_panes(desktop);
            }
        })),
        on_space_release: Rc::new(RefCell::new(move || {
            let mut state = on_space_release.borrow_mut();
            state.space_press = None;
            state.space_press_at = None;
            state.space_drag = None;
            state.space_hover = None;
        })),
        on_pane_activate: Rc::new(RefCell::new(move |id: u64| {
            let mut state = on_pane_activate.borrow_mut();
            state.focus_pane(id);
            // A click on a floating pane raises it: its place in the z-order is
            // the space's own state and is persisted with the rect.
            let space_idx = state.active_space;
            if let Some(space) = state.spaces.get_mut(space_idx) {
                if space.layout == LayoutKind::Floating
                    || space
                        .floating
                        .iter()
                        .any(|pane| pane.pane_id == id && pane.overlay)
                {
                    space.raise_pane(id);
                }
            }
            state.sync_active_view();
            if let Some(desktop) = &desktop_pane_activate {
                state.refresh_messages(desktop);
                state.save_panes(desktop);
            }
        })),
        // Ctrl/Cmd+Arrow: move focus to the pane adjacent to the active one in
        // the active space. The focus highlight follows `active_pane_id`.
        on_pane_navigate: Rc::new(RefCell::new(move |dir: NavDir| {
            let mut state = on_pane_navigate.borrow_mut();
            if state.current_tab != AppTab::Chat {
                return;
            }
            let space_idx = state.active_space;
            let Some(space) = state.spaces.get(space_idx) else {
                return;
            };
            if let Some(next) = space.navigate(state.active_pane_id, dir) {
                state.focus_pane(next);
                state.sync_active_view();
                if let Some(desktop) = &desktop_pane_navigate {
                    state.refresh_messages(desktop);
                    state.save_panes(desktop);
                }
            }
        })),
        on_pane_drag_start: Rc::new(RefCell::new(move |id: u64| {
            on_pane_drag_start.borrow_mut().dragging_pane_id = Some(id);
        })),
        on_pane_drag_move: Rc::new(RefCell::new(move |id: u64, ratio: f32| {
            let mut state = on_pane_drag_move.borrow_mut();
            let space_idx = state.active_space;
            if let Some(space) = state.spaces.get_mut(space_idx) {
                space.set_ratio(id, ratio);
            }
        })),
        on_pane_drag_end: Rc::new(RefCell::new(move || {
            let mut state = on_pane_drag_end.borrow_mut();
            state.dragging_pane_id = None;
            if let Some(desktop) = &desktop_pane_drag {
                state.save_panes(desktop);
            }
        })),
        on_pane_lift: Rc::new(RefCell::new(move |pane_id: u64, position: Vector2F| {
            on_pane_lift.borrow_mut().begin_pane_lift(pane_id, position);
        })),
        on_pane_lift_move: Rc::new(RefCell::new(
            move |position: Vector2F, drop_index: Option<usize>, drop_target| {
                on_pane_lift_move
                    .borrow_mut()
                    .drag_pane_to(position, drop_index, drop_target);
            },
        )),
        // Drop the lifted pane on the tab strip, where it becomes a tab of its
        // own carrying the pane itself (its id and its kind, so its PTY, its
        // conversation and its file follow it), or beside the pane it was
        // released over in the active space, where it becomes a new split. A
        // release over neither cancels. The space it left collapses onto its
        // surviving pane, is consumed when it held nothing else, or — the last
        // one — resets to a fresh empty chat pane exactly as closing it would,
        // so the window is never left without a tab.
        on_pane_drop: Rc::new(RefCell::new(
            move |drop_index: Option<usize>, drop_target| {
                let mut state = on_pane_drop.borrow_mut();
                match state.release_pane_drag(drop_index, drop_target) {
                    crate::state::PaneDrop::MovedInSpace => {
                        state.refresh_space_labels();
                        state.sync_active_view();
                        if let Some(desktop) = &desktop_pane_drop {
                            state.refresh_messages(desktop);
                            state.save_panes(desktop);
                        }
                    }
                    crate::state::PaneDrop::NewTab(moved) => {
                        if let Some(fresh) = moved.reset_pane {
                            ensure_pane_hover(&mut state, fresh);
                            state.bind_pane_new_conversation(fresh, desktop_pane_drop.as_deref());
                        }
                        state.refresh_space_labels();
                        state.sync_active_view();
                        if let Some(desktop) = &desktop_pane_drop {
                            state.refresh_messages(desktop);
                            state.save_panes(desktop);
                        }
                    }
                    crate::state::PaneDrop::Cancelled => {}
                }
            },
        )),
        on_agent_delete: Rc::new(RefCell::new(move |id: String| {
            let mut state = on_agent_delete.borrow_mut();
            state.conversations.retain(|c| c.id != id);
            state.agent_cards.remove(&id);
            if state.selected_id.as_deref() == Some(id.as_str()) {
                let next = state.conversations.first().map(|c| c.id.clone());
                // If the deleted conversation was the active pane's own
                // conversation, rebind the pane to the next selected one.
                let owned_by_active = state
                    .pane_sessions
                    .get(&state.active_pane_id)
                    .map(|s| s.conversation_id == id)
                    .unwrap_or(false);
                state.selected_id = next.clone();
                if let Some(next) = next {
                    if owned_by_active {
                        state.bind_active_pane_conversation(next, desktop_agent_delete.as_deref());
                    }
                }
            }
        })),
    }
}
