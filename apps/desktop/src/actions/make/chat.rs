//! Chat action bindings: one field of [`UiActions`] per
//! callback this surface owns. Moved verbatim from the former `make_actions`.

use super::asks::*;
use super::spaces::*;
use super::*;

pub(super) struct ChatBindings {
    pub on_search_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_search_focus_change: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_create_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_create_focus_change: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_create_submit: Rc<RefCell<dyn FnMut()>>,
    pub on_select_conversation: Rc<RefCell<dyn FnMut(String)>>,
    pub on_select_tab: Rc<RefCell<dyn FnMut(AppTab)>>,
    pub on_composer_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_composer_focus_change: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_side_chat: Rc<RefCell<dyn FnMut(SideChatAction)>>,
    pub on_send_message: Rc<RefCell<dyn FnMut(String)>>,
    pub on_load_older: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_agent_prompt: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_cmd_enter: Rc<RefCell<dyn FnMut(String)>>,
    pub on_send_to_cloud: Rc<RefCell<dyn FnMut(String)>>,
    pub on_slash_move: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_slash_close: Rc<RefCell<dyn FnMut()>>,
    pub on_slash_dismiss: Rc<RefCell<dyn FnMut()>>,
    pub on_composer_insert: Rc<RefCell<dyn FnMut(String)>>,
    pub on_composer_insert_block: Rc<RefCell<dyn FnMut(Option<String>, String)>>,
    pub on_attach: Rc<RefCell<dyn FnMut()>>,
    pub on_image: Rc<RefCell<dyn FnMut()>>,
    pub on_remove_composer_attachment: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_voice: Rc<RefCell<dyn FnMut()>>,
    pub on_select_model: Rc<RefCell<dyn FnMut()>>,
    pub on_model_select: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_thinking_select: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_select_harness: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_select_dir: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_select_branch: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_copy: Rc<RefCell<dyn FnMut()>>,
    pub on_copy_terminal: Rc<RefCell<dyn FnMut(String)>>,
    pub on_clear_transcript: Rc<RefCell<dyn FnMut()>>,
    pub on_stop: Rc<RefCell<dyn FnMut()>>,
    pub on_open_sub_agent: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_stop_sub_agent: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_stop_running_work: Rc<RefCell<dyn FnMut(u64, goble_ui::RunningWorkKind, String)>>,
    pub on_open_running_work: Rc<RefCell<dyn FnMut(u64, goble_ui::RunningWorkKind, String)>>,
    pub on_close_sub_agent: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_send_sub_agent_message: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_toggle_work_section: Rc<RefCell<dyn FnMut(goble_ui::WorkSection)>>,
    pub on_show_all_work_section: Rc<RefCell<dyn FnMut(goble_ui::WorkSection)>>,
    pub on_open_workflow_run: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_select_workflow_run: Rc<RefCell<dyn FnMut(u64, Option<String>)>>,
    pub on_close_workflow_view: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_answer_ask: Rc<RefCell<dyn FnMut(String, Option<(String, String)>)>>,
    pub on_skip_ask: Rc<RefCell<dyn FnMut()>>,
    pub on_command_decision: Rc<RefCell<dyn FnMut(u64, goble_ui::elements::DecisionOutcome)>>,
    pub on_toggle_auto_approve: Rc<RefCell<dyn FnMut(u64, bool)>>,
    pub on_toggle_agent_teamwork: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_select_approval_mode: Rc<RefCell<dyn FnMut(u64, goble_ui::ApprovalMode)>>,
    pub on_toggle_vim_mode: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_toggle_auto_save_on_close: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_fork_conversation: Rc<RefCell<dyn FnMut(u64)>>,
    pub clipboard: Rc<RefCell<dyn goble_ui::vim::Clipboard>>,
    pub on_set_pane_harness_mode: Rc<RefCell<dyn FnMut(u64, bool)>>,
    pub on_open_agent_view: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_send_queued: Rc<RefCell<dyn FnMut(u64, usize)>>,
    pub on_edit_queued: Rc<RefCell<dyn FnMut(u64, usize)>>,
    pub on_delete_queued: Rc<RefCell<dyn FnMut(u64, usize)>>,
    pub on_toggle_queued_collapsed: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_dismiss_side_insert: Rc<RefCell<dyn FnMut()>>,
    pub review_views: Rc<RefCell<HashMap<u64, DiffReviewState>>>,
    pub on_spotlight: Rc<RefCell<dyn FnMut(crate::ui::spotlight::SpotlightAction)>>,
}

pub(super) fn bindings(ctx: &MakeContext<'_>) -> ChatBindings {
    let state = Rc::clone(ctx.state);
    let desktop = ctx.desktop.clone();
    let media = Rc::clone(ctx.media);
    let on_search_change = Rc::clone(&state);
    let on_search_focus_change = Rc::clone(&state);
    let on_create_change = Rc::clone(&state);
    let on_create_focus_change = Rc::clone(&state);
    let on_create_submit = Rc::clone(&state);
    let review_views = {
        let state = state.borrow();
        Rc::clone(&state.diff_reviews)
    };
    let on_select_conversation = Rc::clone(&state);
    let on_select_tab = Rc::clone(&state);
    let on_composer_change = Rc::clone(&state);
    let on_side_chat = Rc::clone(&state);
    let on_slash_move = Rc::clone(&state);
    let on_slash_close = Rc::clone(&state);
    let on_slash_dismiss = Rc::clone(&state);
    let on_composer_insert = Rc::clone(&state);
    let on_composer_insert_block = Rc::clone(&state);
    let on_composer_focus_change = Rc::clone(&state);
    let on_send_message = Rc::clone(&state);
    let on_load_older_state = Rc::clone(&state);
    let on_load_older_desktop = desktop.clone();
    let on_agent_prompt = Rc::clone(&state);
    let desktop_title = desktop.clone();
    let on_cmd_enter = Rc::clone(&state);
    let on_send_to_cloud = Rc::clone(&state);
    let on_attach = Rc::clone(&state);
    let on_image = Rc::clone(&state);
    let on_remove_composer_attachment = Rc::clone(&state);
    let on_voice = Rc::clone(&state);
    let on_model_select = Rc::clone(&state);
    let on_select_harness_state = Rc::clone(&state);
    let desktop_select_harness = desktop.clone();
    let on_select_dir = Rc::clone(&state);
    let desktop_select_dir = desktop.clone();
    let on_select_medium = Rc::clone(&media);
    let on_create_medium = Rc::clone(&media);
    let on_select_branch = Rc::clone(&state);
    let on_stop = Rc::clone(&state);
    let on_open_sub_agent = Rc::clone(&state);
    let on_stop_sub_agent = Rc::clone(&state);
    let on_stop_running_work = Rc::clone(&state);
    let on_open_running_work = Rc::clone(&state);
    let on_close_sub_agent = Rc::clone(&state);
    let on_send_sub_agent_message = Rc::clone(&state);
    let desktop_send_sub_agent_message = desktop.clone();
    let media_send_sub_agent_message = Rc::clone(&media);
    let on_toggle_work_section = Rc::clone(&state);
    let on_show_all_work_section = Rc::clone(&state);
    let on_open_workflow_run = Rc::clone(&state);
    let on_select_workflow_run = Rc::clone(&state);
    let on_close_workflow_view = Rc::clone(&state);
    let desktop_open_sub_agent = desktop.clone();
    let desktop_stop_sub_agent = desktop.clone();
    let desktop_stop_running_work = desktop.clone();
    let desktop_open_running_work = desktop.clone();
    let on_answer_ask = Rc::clone(&state);
    let on_skip_ask = Rc::clone(&state);
    let on_command_decision = Rc::clone(&state);
    let on_toggle_auto_approve = Rc::clone(&state);
    let on_toggle_agent_teamwork = Rc::clone(&state);
    let on_select_approval_mode_state = Rc::clone(&state);
    let on_select_thinking_state = Rc::clone(&state);
    let on_toggle_vim_mode = Rc::clone(&state);
    let on_toggle_auto_save_on_close = Rc::clone(&state);
    let on_fork_conversation = Rc::clone(&state);
    let on_set_harness_mode = Rc::clone(&state);
    let on_open_agent_view = Rc::clone(&state);
    let on_send_queued = Rc::clone(&state);
    let on_edit_queued = Rc::clone(&state);
    let on_delete_queued = Rc::clone(&state);
    let on_toggle_queued_collapsed = Rc::clone(&state);
    let on_dismiss_side_insert = Rc::clone(&state);
    let on_clear_transcript = Rc::clone(&state);
    let desktop_create = desktop.clone();
    let desktop_select = desktop.clone();
    let desktop_send = desktop.clone();
    let desktop_side_chat = desktop.clone();
    let desktop_cmd_enter = desktop.clone();
    let desktop_send_to_cloud = desktop.clone();
    let desktop_stop = desktop.clone();
    let desktop_answer = desktop.clone();
    let desktop_skip = desktop.clone();
    let desktop_command = desktop.clone();
    let desktop_auto = desktop.clone();
    let desktop_teamwork = desktop.clone();
    let desktop_approval_mode = desktop.clone();
    let desktop_thinking = desktop.clone();
    let desktop_model_select = desktop.clone();
    let desktop_vim = desktop.clone();
    let desktop_auto_save = desktop.clone();
    let desktop_fork = desktop.clone();
    let desktop_set_harness = desktop.clone();
    let desktop_send_queued = desktop.clone();
    let media_send = Rc::clone(&media);
    let media_side_chat = Rc::clone(&media);
    let media_cmd_enter = Rc::clone(&media);
    let media_send_to_cloud = Rc::clone(&media);
    let media_send_queued = Rc::clone(&media);
    let action_toggle_auto_approve: Rc<RefCell<dyn FnMut(u64, bool)>> =
        Rc::new(RefCell::new(move |pane_id: u64, enabled: bool| {
            // This switch answers `ask_user` questions automatically; it is
            // not the approval mode. Writing a mode here would silently
            // replace the preset the user chose in the composer, so the two
            // controls stay independent.
            let mut state = on_toggle_auto_approve.borrow_mut();
            state.pane_controls_mut(pane_id).auto_approve = enabled;
            state.auto_approve = enabled;
            if let Some(desktop) = &desktop_auto {
                if let Err(e) = desktop.set_auto_approve(enabled) {
                    log::warn!("set_auto_approve failed: {e}");
                }
            }
        }));
    // The model popover's first-level "Enable agent teamwork" switch. The
    // state changes on the frame of the press and the settings store keeps it,
    // so reopening the card (or restarting) reads the same value.
    let action_toggle_agent_teamwork: Rc<RefCell<dyn FnMut(bool)>> =
        Rc::new(RefCell::new(move |enabled: bool| {
            on_toggle_agent_teamwork.borrow_mut().agent_teamwork = enabled;
            if let Some(desktop) = &desktop_teamwork {
                if let Err(e) = desktop.set_agent_teamwork(enabled) {
                    log::warn!("set_agent_teamwork failed: {e}");
                }
            }
        }));
    // The pane's approval mode: how a proposed command reaches the shell. The
    // control and Shift+Tab both land here, so the pane's stored mode is the
    // one policy the turn and the composer read.
    let action_select_approval_mode: Rc<RefCell<dyn FnMut(u64, goble_ui::ApprovalMode)>> =
        Rc::new(RefCell::new(move |pane_id: u64, mode| {
            let mut state = on_select_approval_mode_state.borrow_mut();
            // The mode is app-wide: a choice in one pane's menu is the policy
            // the proposal path, every other composer and the next launch read.
            state.set_approval_mode(mode, desktop_approval_mode.as_deref());
            *state
                .pane_controls_mut(pane_id)
                .approval_menu_open
                .borrow_mut() = false;
        }));
    // The model tray's thinking column: the level a pane's next turn plans
    // with. It is stored on the conversation, so reopening the chat brings back
    // the level its turns actually ran at.
    let action_select_thinking: Rc<RefCell<dyn FnMut(u64, String)>> =
        Rc::new(RefCell::new(move |pane_id: u64, level: String| {
            let mut state = on_select_thinking_state.borrow_mut();
            let chat_id = state
                .pane_sessions
                .get(&pane_id)
                .map(|session| session.conversation_id.clone())
                .unwrap_or_default();
            let controls = state.pane_controls_mut(pane_id);
            controls.thinking = level.clone();
            *controls.model_tray_open.borrow_mut() = false;
            if chat_id.trim().is_empty() {
                return;
            }
            if let Some(desktop) = &desktop_thinking {
                if let Err(e) = desktop.set_chat_thinking_level(&chat_id, &level) {
                    log::warn!("set_chat_thinking_level for {chat_id} failed: {e}");
                }
                // Keep the legacy boolean view in step for readers that still
                // ask the two-state question.
                let _ = desktop.set_chat_reasoning(&chat_id, level != "off");
            }
        }));
    // A taken model: the pane's own choice, from the flat list or from the
    // tray's columns. Both bands close with the pick, and the window's
    // selection follows when the pane is the active one.
    let action_model_select: Rc<RefCell<dyn FnMut(u64, String)>> =
        Rc::new(RefCell::new(move |pane_id: u64, model: String| {
            let mut state = on_model_select.borrow_mut();
            let chat_id = state
                .pane_sessions
                .get(&pane_id)
                .map(|session| session.conversation_id.clone())
                .unwrap_or_default();
            {
                let controls = state.pane_controls_mut(pane_id);
                controls.model = model.clone();
                *controls.model_menu_open.borrow_mut() = false;
                // The model tray closes with the pick: the chip shows the new
                // model, and the next open starts on the root menu.
            }
            if pane_id == state.active_pane_id {
                state.selected_model = model.clone();
                *state.model_menu_open.borrow_mut() = false;
            }
            if !chat_id.trim().is_empty() {
                if let Some(desktop) = &desktop_model_select {
                    if let Err(e) = desktop.set_chat_selected_model(&chat_id, &model) {
                        log::warn!("set_chat_selected_model for {chat_id} failed: {e}");
                    }
                }
            }
        }));
    // Modal (vim) editing for the rich input, off by default. The choice is
    // persisted; turning it off drops every pane's half-typed command and
    // returns its editor to insert mode, so no pane is left in a mode whose
    // keys the editor no longer reads.
    let action_toggle_vim_mode: Rc<RefCell<dyn FnMut(bool)>> =
        Rc::new(RefCell::new(move |enabled: bool| {
            let mut state = on_toggle_vim_mode.borrow_mut();
            state.vim_mode = enabled;
            for controls in state.pane_controls.values_mut() {
                controls.vim.borrow_mut().reset();
            }
            if let Some(desktop) = &desktop_vim {
                if let Err(e) = desktop.set_vim_mode(enabled) {
                    log::warn!("set_vim_mode failed: {e}");
                }
            }
        }));
    // A dirty file view asks before its pane closes unless this is on; then
    // the close saves it first. The choice persists across restarts.
    let action_toggle_auto_save_on_close: Rc<RefCell<dyn FnMut(bool)>> =
        Rc::new(RefCell::new(move |enabled: bool| {
            let mut state = on_toggle_auto_save_on_close.borrow_mut();
            state.auto_save_on_close = enabled;
            if let Some(desktop) = &desktop_auto_save {
                if let Err(e) = desktop.set_auto_save_on_close(enabled) {
                    log::warn!("set_auto_save_on_close failed: {e}");
                }
            }
        }));
    let on_spotlight = {
        let state = Rc::clone(&state);
        let desktop = desktop.clone();
        Rc::new(RefCell::new(
            move |action: crate::ui::spotlight::SpotlightAction| {
                use crate::ui::spotlight::{filtered_conversations, SpotlightAction};
                let mut state = state.borrow_mut();
                match action {
                    SpotlightAction::Open => {
                        state.spotlight.open = true;
                        state.spotlight.focused = true;
                        state.spotlight.selected = 0;
                        *state.spotlight.scope_menu_open.borrow_mut() = false;
                        *state.spotlight.options_menu_open.borrow_mut() = false;
                    }
                    SpotlightAction::Close => {
                        state.spotlight.open = false;
                        state.spotlight.focused = false;
                        *state.spotlight.scope_menu_open.borrow_mut() = false;
                        *state.spotlight.options_menu_open.borrow_mut() = false;
                    }
                    SpotlightAction::Escape => {
                        if *state.spotlight.scope_menu_open.borrow() {
                            *state.spotlight.scope_menu_open.borrow_mut() = false;
                        } else if *state.spotlight.options_menu_open.borrow() {
                            *state.spotlight.options_menu_open.borrow_mut() = false;
                        } else {
                            state.spotlight.open = false;
                            state.spotlight.focused = false;
                        }
                    }
                    SpotlightAction::Query(query) => {
                        state.spotlight.query = query;
                        state.spotlight.selected = 0;
                    }
                    SpotlightAction::Scope(scope) => {
                        state.spotlight.scope = scope;
                        state.spotlight.selected = 0;
                        *state.spotlight.scope_menu_open.borrow_mut() = false;
                    }
                    SpotlightAction::Sort(sort) => {
                        state.spotlight.sort = sort;
                        *state.spotlight.options_menu_open.borrow_mut() = false;
                    }
                    SpotlightAction::ToggleFilter(filter) => {
                        match filter {
                            crate::ui::spotlight::SpotlightFilter::Unread => {
                                state.spotlight.only_unread = !state.spotlight.only_unread
                            }
                            crate::ui::spotlight::SpotlightFilter::Archived => {
                                state.spotlight.only_archived = !state.spotlight.only_archived
                            }
                            crate::ui::spotlight::SpotlightFilter::Automations => {
                                state.spotlight.only_automations = !state.spotlight.only_automations
                            }
                        }
                        state.spotlight.selected = 0;
                    }
                    SpotlightAction::ToggleScopeMenu => {
                        let open = *state.spotlight.scope_menu_open.borrow();
                        *state.spotlight.scope_menu_open.borrow_mut() = !open;
                        *state.spotlight.options_menu_open.borrow_mut() = false;
                    }
                    SpotlightAction::ToggleOptionsMenu => {
                        let open = *state.spotlight.options_menu_open.borrow();
                        *state.spotlight.options_menu_open.borrow_mut() = !open;
                        *state.spotlight.scope_menu_open.borrow_mut() = false;
                    }
                    SpotlightAction::Select(index) => state.spotlight.selected = index,
                    SpotlightAction::Move(delta) => {
                        let len = match state.spotlight.scope {
                            crate::ui::spotlight::SpotlightScope::Conversations => {
                                filtered_conversations(&state.conversations, &state.spotlight).len()
                            }
                            crate::ui::spotlight::SpotlightScope::Projects => {
                                crate::ui::spotlight::filtered_projects(
                                    &state.conversations,
                                    &state.spotlight.query,
                                )
                                .len()
                            }
                            crate::ui::spotlight::SpotlightScope::Commands => {
                                crate::ui::spotlight::commands().len()
                            }
                            crate::ui::spotlight::SpotlightScope::Files => {
                                state.global_search_rows.len()
                            }
                        };
                        if len == 0 {
                            state.spotlight.selected = 0;
                        } else {
                            let next = (state.spotlight.selected as i64 + delta as i64)
                                .rem_euclid(len as i64)
                                as usize;
                            state.spotlight.selected = next;
                        }
                    }
                    SpotlightAction::Activate => {
                        state.leave_content_pages();
                        match state.spotlight.scope {
                            crate::ui::spotlight::SpotlightScope::Conversations => {
                                let rows =
                                    filtered_conversations(&state.conversations, &state.spotlight);
                                let id = rows
                                    .get(state.spotlight.selected)
                                    .map(|entry| entry.id.clone());
                                state.spotlight.open = false;
                                state.spotlight.focused = false;
                                if let Some(id) = id {
                                    state.open_conversation_from_sidebar(id, desktop.as_deref());
                                }
                            }
                            crate::ui::spotlight::SpotlightScope::Commands => {
                                let query = state.spotlight.query.to_lowercase();
                                let rows: Vec<(String, String)> = crate::ui::spotlight::commands()
                                    .into_iter()
                                    .filter(|(name, description)| {
                                        query.is_empty()
                                            || name.to_lowercase().contains(&query)
                                            || description.to_lowercase().contains(&query)
                                    })
                                    .map(|(name, description)| {
                                        (name.to_string(), description.to_string())
                                    })
                                    .collect();
                                let name = rows
                                    .get(state.spotlight.selected)
                                    .map(|(name, _)| name.clone());
                                state.spotlight.open = false;
                                state.spotlight.focused = false;
                                match name.as_deref() {
                                    Some("Toggle sidebar") => {
                                        state.sidebar_visible = !state.sidebar_visible;
                                    }
                                    Some("Open Settings") => {
                                        state.open_settings_tab(None);
                                        state.settings_overlay_open = true;
                                    }
                                    Some("Review changes") => {
                                        let pane = state.active_pane_id;
                                        let file = None;
                                        crate::actions::pane_ops::open_diff_pane(
                                            &mut state,
                                            pane,
                                            file,
                                            desktop.as_ref(),
                                        );
                                    }
                                    _ => {}
                                }
                            }
                            crate::ui::spotlight::SpotlightScope::Projects
                            | crate::ui::spotlight::SpotlightScope::Files => {
                                state.spotlight.open = false;
                                state.spotlight.focused = false;
                            }
                        }
                    }
                }
            },
        )) as Rc<RefCell<dyn FnMut(crate::ui::spotlight::SpotlightAction)>>
    };
    // The decision card reports variants, not raw commands: an allow maps
    // to Approve/Edit (an edited command is an edit), a refusal to Reject
    // with the user's follow-up text, and Skip to a bare refusal so the
    // suspended harness turn resumes instead of waiting forever.
    fn command_decision_for(
        state: &UiState,
        pane_id: u64,
        outcome: &goble_ui::elements::DecisionOutcome,
    ) -> goble_core::harness::CommandDecision {
        use goble_core::harness::CommandDecision;
        if outcome.dismissed || !outcome.allows() {
            let follow_up = if outcome.follow_up.trim().is_empty() {
                outcome.variant.follow_up.clone().unwrap_or_default()
            } else {
                outcome.follow_up.clone()
            };
            return CommandDecision::Reject(follow_up);
        }
        let original = state
            .pane_runtime
            .get(&pane_id)
            .and_then(|rt| rt.pending_command.as_ref())
            .map(goble_ui::CommandProposalUi::command)
            .unwrap_or_default();
        if outcome.command == original {
            CommandDecision::Approve(outcome.command.clone())
        } else {
            CommandDecision::Edit(outcome.command.clone())
        }
    }

    ChatBindings {
        on_search_change: Rc::new(RefCell::new(move |value: String| {
            on_search_change.borrow_mut().search_query = value;
        })),
        on_search_focus_change: Rc::new(RefCell::new(move |focused: bool| {
            on_search_focus_change.borrow_mut().search_focused = focused;
        })),
        on_create_change: Rc::new(RefCell::new(move |value: String| {
            on_create_change.borrow_mut().new_conversation_draft = value;
        })),
        on_create_focus_change: Rc::new(RefCell::new(move |focused: bool| {
            on_create_focus_change.borrow_mut().create_focused = focused;
        })),
        // "New conversation" — the sidebar's row and the palette's entry — opens
        // a tab of its own: a fresh space holding one agent leaf over a
        // conversation of its own. The tab on screen is left alone, so the row
        // never disturbs the pane the user is working in.
        //
        // The row carries no model check: with nothing runnable the tab still
        // opens and the agent view's notice band names what is missing, which is
        // the only surface that can explain it.
        on_create_submit: Rc::new(RefCell::new(move || {
            let mut state = on_create_submit.borrow_mut();
            // Navigating out of Automations closes its page: the sidebar stays
            // usable while it is open, so New conversation must leave it.
            state.leave_content_pages();
            // The subject the row was given names the conversation from the
            // start; a blank one means the user clicked the row directly, so the
            // conversation opens on the placeholder, which the agent replaces
            // with a subject of its own once it has answered in it.
            let title = if state.new_conversation_draft.trim().is_empty() {
                NEW_CONVERSATION_TITLE.to_string()
            } else {
                state.new_conversation_draft.trim().to_string()
            };
            create_conversation_space(
                &mut state,
                &on_create_medium,
                desktop_create.as_ref(),
                &title,
                None,
            );
            state.new_conversation_draft.clear();
            // The new conversation's composer takes the keyboard: the row, the
            // palette and Cmd/Ctrl+N all land the user ready to type.
            state.composer_focused = true;
            state.side_composer_focused = false;
            state.search_focused = false;
            state.create_focused = false;
        })),
        on_select_conversation: Rc::new(RefCell::new(move |id: String| {
            let mut state = on_select_conversation.borrow_mut();
            // Picking a conversation from the sidebar leaves the Automations
            // page: the page is content, the sidebar is navigation.
            state.leave_content_pages();
            // An archived row is not openable: it raises the notice instead of
            // navigating. Every other row opens a tab of its own in the top bar
            // (or brings the one already showing it forward).
            state.open_conversation_from_sidebar(id.clone(), desktop_select.as_deref());
        })),
        on_select_tab: Rc::new(RefCell::new(move |tab: AppTab| {
            let mut state = on_select_tab.borrow_mut();
            state.leave_content_pages();
            state.current_tab = tab;
        })),
        on_composer_change: Rc::new(RefCell::new(move |value: String| {
            let mut state = on_composer_change.borrow_mut();
            state.set_active_pane_draft(value);
            // The draft is the slash menu's query, so a new query starts the
            // menu's selection over at the first row — and typing brings the
            // menu back after Escape put it away.
            let pane_id = state.active_pane_id;
            let controls = state.pane_controls_mut(pane_id);
            *controls.slash_index.borrow_mut() = 0;
            *controls.slash_dismissed.borrow_mut() = false;
            controls.slash_scroll.reset();
        })),
        on_composer_focus_change: Rc::new(RefCell::new(move |focused: bool| {
            let mut state = on_composer_focus_change.borrow_mut();
            state.composer_focused = focused;
            // One composer owns the keyboard at a time: focusing the main pane
            // releases the side-question composer so its transcript shortcuts
            // and caret go quiet too.
            if focused {
                state.side_composer_focused = false;
            }
        })),
        // The side panel's Agent tab is a real conversation of its own, keyed by
        // the reserved side pane id: its draft, attachments and turn live on
        // that session, never on the active pane's. The first prompt binds a new
        // conversation (named like any other from the prompt), so the side tab
        // starts empty instead of showing the main pane's chat.
        on_side_chat: Rc::new(RefCell::new(move |action: SideChatAction| {
            // The chooser is modal and may run a nested platform event loop on
            // macOS, so never hold the state borrow while it is open.
            let action = match action {
                SideChatAction::Attach => {
                    let outcome = goble_ui::platform::current::pick(
                        goble_ui::platform::current::PickRequest::Files { multiple: true },
                    );
                    let mut state = on_side_chat.borrow_mut();
                    crate::actions::picker::attach_picked(
                        &mut state,
                        crate::state::SIDE_AGENT_PANE_ID,
                        outcome,
                        false,
                    );
                    return;
                }
                SideChatAction::Image => {
                    let outcome = goble_ui::platform::current::pick(
                        goble_ui::platform::current::PickRequest::Images { multiple: true },
                    );
                    let mut state = on_side_chat.borrow_mut();
                    crate::actions::picker::attach_picked(
                        &mut state,
                        crate::state::SIDE_AGENT_PANE_ID,
                        outcome,
                        true,
                    );
                    return;
                }
                other => other,
            };
            let mut state = on_side_chat.borrow_mut();
            let pane_id = crate::state::SIDE_AGENT_PANE_ID;
            match action {
                SideChatAction::Draft(value) => {
                    state.pane_sessions.entry(pane_id).or_default().draft = value;
                    // The draft is the slash menu's query: typing restarts the
                    // menu and brings it back after Escape, exactly as it does
                    // in a pane's composer.
                    let controls = state.pane_controls_mut(pane_id);
                    *controls.slash_index.borrow_mut() = 0;
                    *controls.slash_dismissed.borrow_mut() = false;
                    controls.slash_scroll.reset();
                }
                SideChatAction::Focus(focused) => {
                    state.side_composer_focused = focused;
                    // The side composer and the main panes never share the
                    // keyboard: focusing the side question drops the main
                    // composer's focus flag so its editor stops taking keys.
                    if focused {
                        state.composer_focused = false;
                    }
                }
                // Handled before the state borrow above (the modal picker runs
                // off the lock); unreachable here, kept for exhaustiveness.
                SideChatAction::Attach | SideChatAction::Image => unreachable!(),
                SideChatAction::RemoveAttachment(index) => {
                    state.remove_pane_attachment(pane_id, index);
                }
                SideChatAction::Send(text) => {
                    let attachments = state.pane_attachments(pane_id);
                    if text.trim().is_empty() && attachments.is_empty() {
                        return;
                    }
                    // The side tab owns a conversation of its own: the first
                    // send creates it, and later sends keep appending to it.
                    // It never adopts the sidebar's selection the way an
                    // unbound pane's fallback does.
                    if !state.pane_owns_conversation(pane_id) {
                        // The side question is about the main turn on screen:
                        // capture it before the side conversation starts, so
                        // the bubble header and Show have a stable origin.
                        state.capture_side_question_origin();
                    }
                    let newly_bound =
                        state.can_run_agent_turn(pane_id) && !state.pane_owns_conversation(pane_id);
                    if newly_bound {
                        state.bind_side_question_conversation(desktop_side_chat.as_deref());
                    }
                    // The side question carries the main conversation's most
                    // recent turns as hidden system context. It is written once
                    // (the call is a no-op when the row already exists), before
                    // the first question, so every later side turn reads the
                    // same context from the side conversation's history. Main
                    // is only read here.
                    if let Some(desktop) = desktop_side_chat.as_deref() {
                        state.ensure_side_question_context(desktop);
                    }
                    let ran = send_agent_prompt_with_attachments(
                        &mut state,
                        desktop_side_chat.as_ref(),
                        &media_side_chat,
                        &text,
                        pane_id,
                        &attachments,
                    );
                    // The side composer is not the active pane's, so the
                    // helper's active-pane draft clear does not reach it.
                    if ran {
                        state
                            .pane_sessions
                            .entry(pane_id)
                            .or_default()
                            .draft
                            .clear();
                    }
                }
            }
        })),
        // The TUI pane's rich input: the line goes to the CLI agent's own
        // stdin (with the per-agent delivery warp-new uses), so a harness keeps
        // its native screen and its own conversation while goble supplies the
        // composer under it.
        on_send_message: Rc::new(RefCell::new(move |text: String| {
            let mut state = on_send_message.borrow_mut();
            // The active pane owns the composer, so route the turn to its own
            // conversation (an independent session per pane).
            let pane_id = state.active_pane_id;
            // The files the composer carries: they are part of this submission,
            // not decoration, so every agent path below hands them to the turn.
            let attachments = state.pane_attachments(pane_id);
            // A queued Side Question is part of this submission too: the next
            // send into its own conversation carries the side question's words
            // in front of the draft. Taking it here clears the chip on send;
            // switching conversations could never have shown it in the first
            // place, because it is keyed by the conversation id.
            let text = state
                .take_side_insert_for_send(pane_id, &text)
                .unwrap_or(text);
            // An empty submit with nothing attached is the second Enter: the
            // prompt the first one queued is sent now instead of waiting for the
            // turn to finish. With files attached it is a real submission (an
            // attachment-only draft), so it falls through.
            if text.trim().is_empty() && attachments.is_empty() {
                let queued = state
                    .pane_runtime
                    .get(&pane_id)
                    .is_some_and(|rt| !rt.queued_prompts.is_empty());
                if queued {
                    // The second Enter on the empty composer flushes the
                    // queue's head: single Enter only queues, this gesture is
                    // "send now" for the message the user just queued.
                    flush_queued_prompt_at(
                        &mut state,
                        desktop_send.as_ref(),
                        &media_send,
                        pane_id,
                        0,
                    );
                }
                return;
            }
            // The chat composer is a prompt line in agent mode (an active agent
            // conversation): an input is an agent prompt unless it starts with
            // `!`, which forces a terminal command (warp-new input model).
            let classified = classify_input(&text, true);
            if let Some(InputClass::TerminalCommand(cmd)) = classified {
                // A `!` line typed in an agent view is that conversation's
                // command, so the conversation draws it: the block belongs to
                // the conversation and not to the shell behind Esc. The pane's
                // view names it, and it is read the one way the app reads a
                // pane's surface (`pane_view`), so the conversation the
                // command is filed under is the one the pane is drawing.
                //
                // A chat pane's composer is its conversation's agent composer
                // whatever the pane's terminal filter says — `pane_view`
                // describes the terminal surface, and a chat pane has none —
                // so a line typed there is filed under the conversation the
                // pane shows. Reading it as the shell's would run the line in
                // a terminal behind the pane instead of the conversation.
                // There is no terminal pane behind a chat pane any more, so a
                // `!` line always belongs to the conversation the pane shows.
                let conversation = match state.pane_view(pane_id) {
                    BlockView::Agent { conversation_id } => Some(conversation_id),
                    BlockView::Terminal => state.pane_conversation_id(pane_id),
                };
                // A harness the line names has to be able to take a
                // conversation of its own, so the desktop that owns the
                // sidebar goes with the command.
                run_terminal_command(
                    &mut state,
                    &cmd,
                    pane_id,
                    conversation.as_deref(),
                    desktop_send.as_deref(),
                );
                // The line ran, so the input it was typed in is spent; the
                // app-owned draft is what the next frame rebuilds that
                // editor from. Files stay on the composer: a shell command
                // has nowhere to put them, and they belong to the next
                // agent turn instead of being silently eaten here.
                state.set_active_pane_draft(String::new());
                return;
            }
            // Everything else is an agent prompt. An attachment-only draft has no
            // text to classify; the files are the whole submission.
            let prompt = match classified {
                Some(InputClass::AgentPrompt(prompt)) => prompt,
                None if text.trim().is_empty() && !attachments.is_empty() => String::new(),
                _ => return,
            };
            // The turn is waiting on a question, not working: what the user
            // types at the composer is the answer, so it resumes the turn
            // instead of queueing a second one over it. Files cannot answer a
            // question, so they stay on the composer until the turn settles.
            if state
                .pane_runtime
                .get(&pane_id)
                .is_some_and(|rt| rt.pending_ask.is_some())
            {
                if prompt.trim().is_empty() {
                    return;
                }
                answer_pending_ask(&mut state, desktop_send.as_ref(), pane_id, &prompt, None);
                state.set_active_pane_draft(String::new());
                return;
            }
            let pane_busy = state
                .pane_runtime
                .get(&pane_id)
                .map(|r| r.busy)
                .unwrap_or(false);
            // While a turn is running, don't start a second one (that would
            // interrupt the agent). Queue the prompt and render it as a pending
            // block; sent when the turn finishes or via "Send now". The queued
            // payload is exactly what will run, so the attachments are folded
            // into it (the same block the live turn would carry) and the chips
            // are spent with the submission.
            if pane_busy {
                let queued_prompt = crate::runtime::with_attachments(&prompt, &attachments);
                state.queue_prompt(pane_id, queued_prompt);
                if state.send_immediately {
                    // The Execution preference: the prompt is queued and then
                    // flushed immediately, cancelling the running turn through
                    // the same path as the second-Enter "Send now" gesture.
                    flush_queued_prompt_at(
                        &mut state,
                        desktop_send.as_ref(),
                        &media_send,
                        pane_id,
                        0,
                    );
                }
                state.set_active_pane_draft(String::new());
                state.pane_attachments.remove(&pane_id);
                return;
            }
            send_agent_prompt_with_attachments(
                &mut state,
                desktop_send.as_ref(),
                &media_send,
                &prompt,
                pane_id,
                &attachments,
            );
        })),
        // Cmd/Ctrl+Enter in a chat composer: run the turn on the active pane's
        // own conversation, creating it when the pane has none. A conversation
        // the pane already owns is reused, so subsequent messages keep appending
        // to the thread the user is on (no accidental new conversation each
        // send) — but a pane that owns none starts one here rather than
        // adopting the conversation the sidebar last selected.
        on_load_older: Rc::new(RefCell::new(move |pane_id: u64| {
            if let Some(desktop) = on_load_older_desktop.as_ref() {
                let mut state = on_load_older_state.borrow_mut();
                state.load_older_chat_page(pane_id, desktop);
            }
        })),
        on_agent_prompt: Rc::new(RefCell::new(move |pane_id: u64, text: String| {
            let mut state = on_agent_prompt.borrow_mut();
            state
                .terminal
                .borrow_mut()
                .submit_agent_prompt(pane_id, &text);
            if let Some(session) = state.pane_sessions.get_mut(&pane_id) {
                session.draft.clear();
            }
            if state.active_pane_id == pane_id {
                state.composer_draft.clear();
                state.set_active_pane_draft(String::new());
            }
            // A CLI harness keeps its transcript in its own store, so the
            // prompt it was just sent is all goble sees of the conversation: a
            // card still named for its harness takes the subject the prompt
            // names, exactly as a native conversation is named from what was
            // said in it. A card already named keeps that name.
            let harness = state.terminal.borrow().pane_harness(pane_id);
            if let (Some(desktop), Some(conversation_id), Some(harness)) = (
                desktop_title.as_deref(),
                state.pane_conversation_id(pane_id),
                harness,
            ) {
                state.retitle_unnamed_harness_conversation(
                    &conversation_id,
                    harness,
                    crate::state::deterministic_subject(&text),
                    desktop,
                );
            }
        })),
        on_cmd_enter: Rc::new(RefCell::new(move |text: String| {
            let mut state = on_cmd_enter.borrow_mut();
            let pane_id = state.active_pane_id;
            let attachments = state.pane_attachments(pane_id);
            // Cmd+Enter with nothing typed and nothing attached is the gesture
            // that opens the pane's agent view; the switch itself belongs to the
            // caller, so there is no prompt to send here. With files attached the
            // draft is a real submission even with no text.
            if text.trim().is_empty() && attachments.is_empty() {
                return;
            }
            // A turn that cannot run opens no conversation either: with no model
            // there is nothing to answer the prompt, so the pane keeps whatever
            // conversation it had (usually none) and the composer shows the
            // notice band.
            //
            // The pane's *own* conversation is what counts, not
            // `pane_conversation_id`: that one falls back to the sidebar's
            // selection for a pane with nothing bound, and binding by it would
            // send this gesture into the conversation that was active before.
            if state.can_run_agent_turn(pane_id) && !state.pane_owns_conversation(pane_id) {
                state.bind_pane_new_conversation(pane_id, desktop_cmd_enter.as_deref());
            }
            send_agent_prompt_with_attachments(
                &mut state,
                desktop_cmd_enter.as_ref(),
                &media_cmd_enter,
                &text,
                pane_id,
                &attachments,
            );
        })),
        // Cmd/Ctrl+Alt+Enter (warp-new's `⌘⌥⏎`): "send to cloud" is the routing
        // choice plus the ordinary submit. The conversation is pointed at the
        // cloud medium — the same write `on_choose_workspace` makes — and the
        // draft runs through the shared send path. There is no remote transport
        // in this tree, so nothing here reports a remote run as if it happened:
        // the routing is the whole gesture.
        on_send_to_cloud: Rc::new(RefCell::new(move |text: String| {
            let mut state = on_send_to_cloud.borrow_mut();
            let pane_id = state.active_pane_id;
            let attachments = state.pane_attachments(pane_id);
            // Nothing typed and nothing attached is nothing to route: the
            // composer's chord fires either way, and an empty draft is the
            // host's no-op (the same rule `on_cmd_enter` keeps). Files alone are
            // a submission.
            if text.trim().is_empty() && attachments.is_empty() {
                return;
            }
            state.workspace_routing = Some(WorkspaceRouting::Remote);
            // The same rule as the plain chord: a pane that owns no conversation
            // starts one here instead of routing the previously selected one.
            if state.can_run_agent_turn(pane_id) && !state.pane_owns_conversation(pane_id) {
                state.bind_pane_new_conversation(pane_id, desktop_send_to_cloud.as_deref());
            }
            // Persist the choice on the conversation the turn will run on, so
            // it survives a restart and is tracked per conversation.
            if let (Some(desktop), Some(chat_id)) =
                (&desktop_send_to_cloud, state.pane_conversation_id(pane_id))
            {
                if let Err(e) = desktop.set_chat_workspace_routing(
                    &chat_id,
                    Some(routing_to_str(WorkspaceRouting::Remote)),
                ) {
                    log::warn!("set_chat_workspace_routing failed: {e}");
                }
            }
            send_agent_prompt_with_attachments(
                &mut state,
                desktop_send_to_cloud.as_ref(),
                &media_send_to_cloud,
                &text,
                pane_id,
                &attachments,
            );
        })),
        // The attach control: open the system's own file picker and carry the
        // chosen path as an attachment of the pane's rich input. The panel is
        // modal and this handler runs on the UI thread, so the answer is here
        // before the next frame; no answer (cancelled, or a platform with no
        // picker) adds nothing. The path rides the next agent submit's payload
        // (see `send_agent_prompt_with_attachments`); a shell command leaves it
        // attached rather than eating it.
        on_slash_move: Rc::new(RefCell::new(move |index: usize| {
            let mut state = on_slash_move.borrow_mut();
            let pane_id = state.active_pane_id;
            *state.pane_controls_mut(pane_id).slash_index.borrow_mut() = index;
        })),
        on_slash_close: Rc::new(RefCell::new(move || {
            let mut state = on_slash_close.borrow_mut();
            // A command ran, so the bar it was typed in is spent: clearing the
            // draft empties the editor and closes the menu with it.
            state.set_active_pane_draft(String::new());
            let pane_id = state.active_pane_id;
            let controls = state.pane_controls_mut(pane_id);
            *controls.slash_index.borrow_mut() = 0;
            controls.slash_scroll.reset();
        })),
        on_slash_dismiss: Rc::new(RefCell::new(move || {
            let mut state = on_slash_dismiss.borrow_mut();
            // Escape: the menu goes away and the draft stays as typed, so the
            // flag — not the draft — is what closes it.
            let pane_id = state.active_pane_id;
            let controls = state.pane_controls_mut(pane_id);
            *controls.slash_index.borrow_mut() = 0;
            *controls.slash_dismissed.borrow_mut() = true;
            controls.slash_scroll.reset();
        })),
        on_composer_insert: Rc::new(RefCell::new(move |text: String| {
            on_composer_insert
                .borrow_mut()
                .insert_active_pane_trigger_text(text);
        })),
        on_composer_insert_block: Rc::new(RefCell::new(
            move |language: Option<String>, code: String| {
                on_composer_insert_block
                    .borrow_mut()
                    .insert_active_pane_code_block(language, code);
            },
        )),
        on_attach: Rc::new(RefCell::new(move || {
            let pane_id = on_attach.borrow().active_pane_id;
            let outcome = goble_ui::platform::current::pick(
                goble_ui::platform::current::PickRequest::Files { multiple: true },
            );
            let mut state = on_attach.borrow_mut();
            crate::actions::picker::attach_picked(&mut state, pane_id, outcome, false);
        })),
        // Add image: the image-filtered, multi-select chooser. Only photo
        // attachments reach the composer (as thumbnails), repeated picks of the
        // same path collapse in `attach_pane_file`.
        on_image: Rc::new(RefCell::new(move || {
            let pane_id = on_image.borrow().active_pane_id;
            let outcome = goble_ui::platform::current::pick(
                goble_ui::platform::current::PickRequest::Images { multiple: true },
            );
            let mut state = on_image.borrow_mut();
            crate::actions::picker::attach_picked(&mut state, pane_id, outcome, true);
        })),
        on_remove_composer_attachment: Rc::new(RefCell::new(move |index: usize| {
            let mut state = on_remove_composer_attachment.borrow_mut();
            let pane_id = state.active_pane_id;
            state.remove_pane_attachment(pane_id, index);
        })),
        on_voice: Rc::new(RefCell::new(move || {
            on_voice
                .borrow_mut()
                .push_active_message(ChatMessage::from_markdown(
                    ChatRole::Assistant,
                    "(voice input coming soon)",
                ));
        })),
        on_select_model: Rc::new(RefCell::new(move || {
            log::info!("model selector pressed");
        })),
        on_model_select: action_model_select.clone(),
        // The environment control selects the medium the conversation's turns
        // run on, not a registered harness; an unknown medium id is ignored. A
        // conversation running on a worker keeps its own choice: it is persisted
        // on that conversation (A3), so the pair of panes showing two
        // conversations never shares one environment, and the turn the pane
        // submits carries it. A pane with no environment control — every local
        // conversation — keeps selecting the window's environment.
        on_thinking_select: action_select_thinking.clone(),
        on_select_harness: Rc::new(RefCell::new(move |pane_id: u64, medium_id: String| {
            let viewer = on_select_harness_state.borrow().pane_is_viewer(pane_id);
            let known = on_select_medium.borrow().has_medium(&medium_id);
            // A local pane picking Remote before anything is configured gets
            // the setup dialog; the menu closes and nothing else moves.
            if known && !viewer && medium_id == "remote" {
                let mut state = on_select_harness_state.borrow_mut();
                if !state.remote_configured() {
                    state.open_remote_settings_tab(desktop_select_harness.as_deref());
                    let flag = state.pane_controls_mut(pane_id).harness_menu_open.clone();
                    *flag.borrow_mut() = false;
                    *state.harness_menu_open.borrow_mut() = false;
                    return;
                }
            }
            if known && viewer {
                let mut state = on_select_harness_state.borrow_mut();
                let conversation = state.pane_conversation_id(pane_id).unwrap_or_default();
                if let (Some(desktop), false) = (&desktop_select_harness, conversation.is_empty()) {
                    if let Err(e) = desktop.set_chat_medium(&conversation, Some(&medium_id)) {
                        log::warn!("set_chat_medium failed: {e}");
                    }
                }
                // The pane shows the choice on the next frame, whether or not the
                // conversation's row could be written.
                state.pane_controls_mut(pane_id).environment = medium_id.clone();
            } else if known {
                // A pane with no environment of its own — every local pane —
                // selects the window's environment, which is what its turns run
                // on. The tab it sits in carries that environment too, so the
                // composer chip names the choice the user just made. An unknown
                // id changes nothing; the menu still closes.
                let _ = on_select_medium.borrow_mut().select_medium(&medium_id);
                let mut state = on_select_harness_state.borrow_mut();
                if let Some(space) = state
                    .spaces
                    .iter_mut()
                    .find(|space| space.leaf_kind(pane_id).is_some())
                {
                    space.medium = medium_id.clone();
                }
            }
            let mut state = on_select_harness_state.borrow_mut();
            {
                let controls = state.pane_controls_mut(pane_id);
                let flag = controls.harness_menu_open.clone();
                *flag.borrow_mut() = false;
            }
            *state.harness_menu_open.borrow_mut() = false;
        })),
        // The working-directory pill's selection, warp-new's model: the menu
        // browses the machine and the choice moves the pane. A pane that owns a
        // shell is told to `cd` — the very command the user would type, run in
        // that pane's own pty — and the pane's recorded directory follows, so
        // the pill and the branch under it describe where the shell now is. A
        // pane that has no shell yet has nowhere to run it, so its directory is
        // recorded for the shell it will start and for its composer.
        on_select_dir: Rc::new(RefCell::new(move |pane_id: u64, path: String| {
            let mut state = on_select_dir.borrow_mut();
            if path == crate::ui::pickers::NEW_PROJECT_ROW {
                let flag = state.pane_controls(pane_id).dir_menu_open.clone();
                *flag.borrow_mut() = false;
                state.open_new_project_dialog(NewProjectTarget::Composer);
                return;
            }
            if path == crate::ui::pickers::NO_PROJECT_ROW {
                state.leave_content_pages();
                // 1346: "No Project" is the home workspace, not an empty one.
                // The pane keeps a real directory so the file tree, search,
                // shell cwd and composer context keep working, and the choice
                // is persisted with the pane and its conversation like a
                // project choice is.
                let home = home_workspace_path();
                state.set_pane_path(pane_id, home.clone());
                // The project is gone, so the branch it showed is gone too.
                state.pane_controls_mut(pane_id).branch.clear();
                let flag = state.pane_controls(pane_id).dir_menu_open.clone();
                *flag.borrow_mut() = false;
                if let (Some(chat), Some(desktop)) = (
                    state.pane_conversation_id(pane_id),
                    desktop_select_dir.as_ref(),
                ) {
                    if let Err(e) = desktop.set_chat_working_dir(&chat, &home) {
                        log::warn!("set_chat_working_dir failed: {e}");
                    }
                    state.save_panes(desktop);
                }
                return;
            }
            let has_shell = state.terminal.borrow().sessions.contains_key(&pane_id);
            if has_shell {
                run_terminal_command(
                    &mut state,
                    &change_directory_command(&path),
                    pane_id,
                    None,
                    None,
                );
            }
            state.set_pane_path(pane_id, path.clone());
            // Persist the choice on the conversation as well as the pane, so
            // the folder the user picked is the one its next turn runs in.
            if let (Some(chat), Some(desktop)) = (
                state.pane_conversation_id(pane_id),
                desktop_select_dir.as_ref(),
            ) {
                if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                    log::warn!("set_chat_working_dir failed: {e}");
                }
            }
        })),
        // The branch chip's selection: `git checkout '<branch>'` in the pane's
        // own shell when it has one, the command warp-new runs. The chip always
        // binds the chosen branch to the pane — a pane with no shell yet has
        // nowhere to run the checkout, but the branch its next turn is scoped to
        // is still the user's choice.
        on_select_branch: Rc::new(RefCell::new(move |pane_id: u64, branch: String| {
            let mut state = on_select_branch.borrow_mut();
            if branch == crate::ui::pickers::NEW_WORKTREE_ROW {
                // The reference's last branch row: a linked worktree under the
                // app home, checked out on its own branch, so the current
                // checkout is never touched. The pane follows it and the
                // branch chip re-reads the new worktree's branch.
                let cwd = state
                    .pane_sessions
                    .get(&pane_id)
                    .map(|session| session.path.clone())
                    .unwrap_or_default();
                let root = goble_core::app_home::GobleHome::locate()
                    .map(|home| home.worktrees_dir())
                    .map_err(|error| error.to_string());
                let flag = state.pane_controls(pane_id).branch_menu_open.clone();
                *flag.borrow_mut() = false;
                match root {
                    Ok(root) => state.start_linked_worktree(pane_id, cwd, root),
                    Err(reason) => {
                        log::warn!("worktree create failed: {reason}");
                        state.show_toast(crate::state::ToastKind::WorktreeFailed { reason });
                    }
                }
                return;
            }
            let has_shell = state.terminal.borrow().sessions.contains_key(&pane_id);
            if has_shell {
                run_terminal_command(
                    &mut state,
                    &checkout_branch_command(&branch),
                    pane_id,
                    None,
                    None,
                );
            }
            {
                let controls = state.pane_controls_mut(pane_id);
                controls.branch = branch.clone();
                let flag = controls.branch_menu_open.clone();
                *flag.borrow_mut() = false;
            }
            if pane_id == state.active_pane_id {
                state.composer_branch = branch;
            }
        })),
        on_copy: Rc::new(RefCell::new(move || {
            log::info!("copy transcript pressed");
        })),
        // Copy a terminal block's text to the system clipboard. The clipboard
        // helper chooses the platform's tool and keeps an in-process copy when
        // none is installed, so the block copy works everywhere.
        on_copy_terminal: Rc::new(RefCell::new(move |text: String| {
            crate::clipboard::copy_text(&text);
        })),
        // Clear the active pane's in-memory transcript
        // (messages + suspended ask + queued prompt). The backend store is left
        // intact so the conversation can be recovered by restarting the session.
        on_clear_transcript: Rc::new(RefCell::new(move || {
            let mut state = on_clear_transcript.borrow_mut();
            let pane_id = state.active_pane_id;
            if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                rt.messages.clear();
                rt.pending_ask = None;
                rt.reset_command_edit();
                rt.queued_prompts.clear();
            }
            state.pending_ask = None;
            state.clear_queued_interaction(pane_id);
            let chat_id = state.pane_conversation_id(pane_id).unwrap_or_default();
            state.settle_inbox_prompts(
                pane_id,
                &chat_id,
                &[InboxKind::Approval, InboxKind::Question],
            );
            state.sync_active_view();
        })),
        on_stop: Rc::new(RefCell::new(move || {
            let mut state = on_stop.borrow_mut();
            let pane_id = state.active_pane_id;
            // Cancellation is the pane's turn, not whatever the sidebar last
            // selected: the conversation is the pane's own binding.
            if state.remote_backend().is_some() {
                state.send_remote_cancel(pane_id);
            } else if let (Some(desktop), Some(chat_id)) =
                (&desktop_stop, state.pane_conversation_id(pane_id))
            {
                let _ = desktop.cancel_chat_turn(&chat_id);
            }
            state.stop_turn(pane_id);
            state.agent_busy = false;
        })),
        // A sub-agent row's click opens the child in the SIDE PANEL's own
        // Subagent tab — never a modal and never a pane takeover. The same
        // gesture is used by the parent transcript's Started row, the Overview
        // roster and the running-work popover.
        on_open_sub_agent: Rc::new(RefCell::new(move |_pane_id: u64, child_id: String| {
            on_open_sub_agent
                .borrow_mut()
                .open_side_sub_agent(&child_id, desktop_open_sub_agent.as_deref());
        })),
        // The Stop on a running child's row cancels that child's own turn, by
        // the child's conversation id; the parent's turn is left running, and
        // the child's row reads cancelled at once rather than waiting for the
        // child's finish event.
        on_stop_sub_agent: Rc::new(RefCell::new(move |pane_id: u64, child_id: String| {
            if let Some(desktop) = desktop_stop_sub_agent.as_deref() {
                let _ = desktop.cancel_chat_turn(&child_id);
            }
            on_stop_sub_agent
                .borrow_mut()
                .cancel_sub_agent(pane_id, &child_id);
        })),
        // The running-work popover's Stop. A child stops its own conversation
        // and leaves the parent's turn alone; a task has no cancellation of its
        // own, so the action cancels the turn that owns it and clears the
        // pane's live work (the state method says why the siblings go too).
        on_stop_running_work: Rc::new(RefCell::new(
            move |pane_id: u64, kind: goble_ui::RunningWorkKind, id: String| match kind {
                goble_ui::RunningWorkKind::SubAgent => {
                    if let Some(desktop) = desktop_stop_running_work.as_deref() {
                        let _ = desktop.cancel_chat_turn(&id);
                    }
                    on_stop_running_work
                        .borrow_mut()
                        .cancel_sub_agent(pane_id, &id);
                }
                goble_ui::RunningWorkKind::Task => {
                    let chat_id = on_stop_running_work
                        .borrow()
                        .pane_conversation_id(pane_id)
                        .unwrap_or_default();
                    if let (Some(desktop), false) =
                        (desktop_stop_running_work.as_deref(), chat_id.is_empty())
                    {
                        let _ = desktop.cancel_chat_turn(&chat_id);
                    }
                    on_stop_running_work.borrow_mut().stop_task(pane_id, &id);
                }
            },
        )),
        // A press on one of the running-work popover's cards opens that work:
        // a subagent in its own side-panel tab, a task in the Background Task
        // Output tab. The panel is brought forward when it was collapsed.
        on_open_running_work: Rc::new(RefCell::new(
            move |_pane_id: u64, kind: goble_ui::RunningWorkKind, id: String| {
                let mut state = on_open_running_work.borrow_mut();
                match kind {
                    goble_ui::RunningWorkKind::SubAgent => {
                        state.open_side_sub_agent(&id, desktop_open_running_work.as_deref());
                    }
                    goble_ui::RunningWorkKind::Task => {
                        state.open_side_task_output(id);
                        state.right_sidebar_open = true;
                        state.start_side_panel_animation();
                    }
                }
            },
        )),
        // Esc from the child view puts the pane back on the conversation it came
        // from; the child's card stays in the block list.
        on_close_sub_agent: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_close_sub_agent.borrow_mut();
            if pane_id == crate::state::SIDE_SUB_AGENT_PANE_ID {
                state.close_side_sub_agent();
            } else {
                state.close_sub_agent_view(pane_id);
            }
        })),
        // A message typed in a child view goes to that child's own
        // conversation, not to the pane's parent conversation: see
        // `send_sub_agent_prompt`.
        on_send_sub_agent_message: Rc::new(RefCell::new(move |pane_id: u64, text: String| {
            let mut state = on_send_sub_agent_message.borrow_mut();
            let Some(child_id) = state
                .sub_agent_views
                .get(&pane_id)
                .map(|view| view.child_id.clone())
            else {
                return;
            };
            if send_sub_agent_prompt(
                &mut state,
                desktop_send_sub_agent_message.as_ref(),
                &media_send_sub_agent_message,
                pane_id,
                &child_id,
                &text,
            ) {
                // The line ran, so the draft it was typed in is spent; the
                // app-owned cell is what the next frame rebuilds the
                // child's composer from.
                if let Some(view) = state.sub_agent_views.get(&pane_id) {
                    *view.draft.borrow_mut() = String::new();
                    *view.caret.borrow_mut() = 0;
                }
            }
        })),
        on_toggle_work_section: Rc::new(RefCell::new(move |section: goble_ui::WorkSection| {
            on_toggle_work_section
                .borrow_mut()
                .toggle_work_section(section);
        })),
        on_show_all_work_section: Rc::new(RefCell::new(move |section: goble_ui::WorkSection| {
            on_show_all_work_section
                .borrow_mut()
                .show_all_work_section(section);
        })),
        on_open_workflow_run: Rc::new(RefCell::new(move |pane_id: u64, run_id: String| {
            on_open_workflow_run
                .borrow_mut()
                .open_workflow_view(pane_id, Some(run_id));
        })),
        on_select_workflow_run: Rc::new(RefCell::new(
            move |pane_id: u64, run_id: Option<String>| {
                on_select_workflow_run
                    .borrow_mut()
                    .select_workflow_run(pane_id, run_id);
            },
        )),
        on_close_workflow_view: Rc::new(RefCell::new(move |pane_id: u64| {
            on_close_workflow_view
                .borrow_mut()
                .close_workflow_view(pane_id);
        })),
        on_answer_ask: Rc::new(RefCell::new(
            move |response: String, credential: Option<(String, String)>| {
                let mut state = on_answer_ask.borrow_mut();
                let pane_id = state.active_pane_id;
                answer_pending_ask(
                    &mut state,
                    desktop_answer.as_ref(),
                    pane_id,
                    &response,
                    credential,
                );
            },
        )),
        on_skip_ask: Rc::new(RefCell::new(move || {
            let mut state = on_skip_ask.borrow_mut();
            let model = if state.selected_model.trim().is_empty() {
                state.settings_llm_model.clone()
            } else {
                state.selected_model.clone()
            };
            let pane_id = state.active_pane_id;
            if state.remote_backend().is_some() {
                if state.send_remote_answer_user(pane_id, "(skipped)") {
                    state.skip_pending_ask(pane_id);
                    state.agent_busy = true;
                    state.pending_ask = None;
                }
                if let Some(desktop) = &desktop_skip {
                    state.refresh_messages(desktop);
                }
                return;
            }
            if let (Some(desktop), Some(chat_id)) =
                (&desktop_skip, state.pane_conversation_id(pane_id))
            {
                if let Err(e) = desktop.resume_chat_turn(
                    &chat_id,
                    "(skipped)",
                    None,
                    &state.settings_llm_provider,
                    &model,
                ) {
                    log::warn!("resume_chat_turn (skip) failed: {e}");
                } else {
                    // The skipped question resumes the turn, so the pane reports
                    // Working at once rather than waiting for its next event.
                    state.skip_pending_ask(pane_id);
                    state.agent_busy = true;
                    state.pending_ask = None;
                }
                state.refresh_messages(desktop);
            } else {
                if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                    rt.pending_ask = None;
                }
                state.pending_ask = None;
                let chat_id = state.pane_conversation_id(pane_id).unwrap_or_default();
                state.settle_inbox_prompts(pane_id, &chat_id, &[InboxKind::Question]);
            }
        })),
        // Answer a suspended command proposal from the composer's card: approve
        // or edit runs the chosen text through the harness's resume path, reject
        // fails the tool call. Either way the turn resumes and settles, so the
        // pane cannot be left busy on a suspension with no path back.
        on_command_decision: Rc::new(RefCell::new(
            move |pane_id: u64, outcome: goble_ui::elements::DecisionOutcome| {
                let mut state = on_command_decision.borrow_mut();
                let chat_id = state.pane_conversation_id(pane_id);
                let proposal_id = outcome.request_id.clone();
                let decision = command_decision_for(&state, pane_id, &outcome);
                if state.remote_backend().is_some() {
                    crate::telemetry::approval_decision(&decision);
                    state.apply_decision_scope(pane_id, &outcome);
                    if state.send_remote_command_decision(pane_id, decision) {
                        state.resume_command_decision(pane_id, &proposal_id);
                        state.agent_busy = true;
                    }
                    if let Some(desktop) = &desktop_command {
                        state.refresh_messages(desktop);
                    }
                    return;
                }
                if let (Some(desktop), Some(chat_id)) = (&desktop_command, chat_id) {
                    crate::telemetry::approval_decision(&decision);
                    // The allow scopes are the decision's footprint: write the
                    // program into the conversation or the app-wide policy
                    // before the resumed turn can propose its next command.
                    state.apply_decision_scope(pane_id, &outcome);
                    if outcome.allows()
                        && outcome.variant.scope == goble_ui::elements::DecisionScope::Always
                    {
                        state.persist_approval_allowlist(Some(desktop.as_ref()));
                    }
                    match desktop.resume_command_chat_turn(&chat_id, decision) {
                        Ok(_) => {
                            // The decision resumes the suspended turn: record
                            // that it is running before the card clears, so the
                            // pane's derived state is Working immediately.
                            state.resume_command_decision(pane_id, &proposal_id);
                            state.agent_busy = true;
                        }
                        Err(e) => log::warn!("resume_command_chat_turn failed: {e}"),
                    }
                    state.refresh_messages(desktop);
                }
            },
        )),
        on_toggle_auto_approve: action_toggle_auto_approve.clone(),
        on_toggle_agent_teamwork: action_toggle_agent_teamwork.clone(),
        on_select_approval_mode: action_select_approval_mode.clone(),
        on_toggle_vim_mode: action_toggle_vim_mode.clone(),
        on_toggle_auto_save_on_close: action_toggle_auto_save_on_close.clone(),
        on_fork_conversation: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_fork_conversation.borrow_mut();
            if state
                .fork_pane_conversation(pane_id, desktop_fork.as_deref())
                .is_some()
                && pane_id == state.active_pane_id
            {
                state.sync_active_view();
            }
        })),
        // Cmd+Enter at a terminal pane's rich input activates the harness for
        // that pane; Esc turns it back off (plain pty). Per pane, so one pane
        // can run the harness while its sibling stays a plain shell.
        //
        // Activating the harness is entering that pane's agent view: the pane
        // needs a conversation of its own to show, so one is bound on the first
        // entry, its card is pushed into the block list (the way back at the
        // terminal) and the pane's filter points at the conversation. Esc is
        // the reverse: the pane's filter returns to the terminal, and the card
        // stays in the list.
        clipboard: crate::clipboard::system_clipboard(),
        // The transcript footer's Fork: a new conversation inheriting this
        // pane's transcript, bound to the pane that asked for it.
        on_set_pane_harness_mode: Rc::new(RefCell::new(move |pane_id: u64, on: bool| {
            let mut state = on_set_harness_mode.borrow_mut();
            if on {
                open_pane_harness(&mut state, pane_id, desktop_set_harness.as_ref());
            } else {
                state.pane_controls_mut(pane_id).harness_mode = false;
                state.leave_agent_view(pane_id);
            }
        })),
        // A click on the card a conversation left behind in the terminal enters
        // that conversation's agent view; the harness input comes with it, the
        // same way Cmd+Enter does.
        on_open_agent_view: Rc::new(RefCell::new(
            move |pane_id: u64, conversation_id: String| {
                let mut state = on_open_agent_view.borrow_mut();
                state.pane_controls_mut(pane_id).harness_mode = true;
                let label = state.conversation_name(&conversation_id);
                state.enter_agent_view(pane_id, &conversation_id, &label);
            },
        )),
        // "Send now" on one queued row: cancel the running turn and start the
        // prompt that row names. The rows behind it keep their order and are
        // sent by the turn-finish path as each turn ends.
        on_send_queued: Rc::new(RefCell::new(
            move |pane_id: u64, index: usize| {
                let mut state = on_send_queued.borrow_mut();
                flush_queued_prompt_at(
                    &mut state,
                    desktop_send_queued.as_ref(),
                    &media_send_queued,
                    pane_id,
                    index,
                );
            },
        )),
        // Pencil: put the row's words back into the composer and drop the row.
        // The user's next Enter submits it like any draft.
        on_edit_queued: Rc::new(RefCell::new(move |pane_id: u64, index: usize| {
            let mut state = on_edit_queued.borrow_mut();
            let Some(prompt) = state.take_queued_prompt(pane_id, index) else {
                return;
            };
            if let Some(session) = state.pane_sessions.get_mut(&pane_id) {
                session.draft = prompt.clone();
            }
            if state.active_pane_id == pane_id {
                state.composer_draft = prompt;
                state.composer_focused = true;
            }
        })),
        // Trash: drop one row, leaving the rest of the queue in order.
        on_delete_queued: Rc::new(RefCell::new(move |pane_id: u64, index: usize| {
            let mut state = on_delete_queued.borrow_mut();
            state.take_queued_prompt(pane_id, index);
        })),
        // The header's disclosure chevron: fold the card for the conversation
        // this pane shows. The fold is app-owned per conversation, so another
        // conversation keeps its own expanded state.
        on_toggle_queued_collapsed: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_toggle_queued_collapsed.borrow_mut();
            let Some(conversation_id) = state.pane_conversation_id(pane_id) else {
                return;
            };
            state.toggle_queued_messages_collapsed(&conversation_id);
        })),
        // The MAIN composer's blue Side Question chip: dismissing it drops the
        // queued insertion for the conversation it belongs to.
        on_dismiss_side_insert: Rc::new(RefCell::new(move || {
            let mut state = on_dismiss_side_insert.borrow_mut();
            state.dismiss_side_insert();
        })),
        review_views,
        on_spotlight,
    }
}
