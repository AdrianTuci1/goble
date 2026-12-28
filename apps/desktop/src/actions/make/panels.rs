//! Panels action bindings: one field of [`UiActions`] per
//! callback this surface owns. Moved verbatim from the former `make_actions`.

use super::asks::*;
use super::git::*;
use super::search::*;
use super::spaces::*;
use super::*;
use goble_ui::platform::current::{PickOutcome, PickRequest};

pub(super) struct PanelsBindings {
    pub on_menu: Rc<RefCell<dyn FnMut()>>,
    pub on_inbox: Rc<RefCell<dyn FnMut()>>,
    pub on_close_inbox: Rc<RefCell<dyn FnMut()>>,
    pub on_inbox_move: Rc<RefCell<dyn FnMut(i32)>>,
    pub on_inbox_ack: Rc<RefCell<dyn FnMut()>>,
    pub on_inbox_ack_all: Rc<RefCell<dyn FnMut()>>,
    pub on_inbox_jump: Rc<RefCell<dyn FnMut()>>,
    pub on_inbox_jump_to: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_announcement_jump: Rc<RefCell<dyn FnMut(String)>>,
    pub on_announcement_dismiss: Rc<RefCell<dyn FnMut(String)>>,
    pub on_agent_dashboard: Rc<RefCell<dyn FnMut(AgentDashboardAction)>>,
    pub on_toggle_sidebar: Rc<RefCell<dyn FnMut()>>,
    pub on_nav_back: Rc<RefCell<dyn FnMut()>>,
    pub on_nav_forward: Rc<RefCell<dyn FnMut()>>,
    pub on_diff_panel: Rc<RefCell<dyn FnMut(u64, DiffPanelAction)>>,
    pub on_file_menu: Rc<RefCell<dyn FnMut(String, String, Vector2F)>>,
    pub on_file_menu_action: Rc<RefCell<dyn FnMut(FileMenuAction)>>,
    pub on_file_menu_close: Rc<RefCell<dyn FnMut()>>,
    pub on_media_preview: Rc<RefCell<dyn FnMut(MediaPreviewAction)>>,
    pub on_toggle_markdown_preview: Rc<RefCell<dyn FnMut()>>,
    pub on_file_view: Rc<RefCell<dyn FnMut(FileViewAction)>>,
    pub on_toggle_conversations_expanded: Rc<RefCell<dyn FnMut()>>,
    pub on_select_sidebar_view: Rc<RefCell<dyn FnMut(SidebarView)>>,
    pub on_toggle_section: Rc<RefCell<dyn FnMut(String)>>,
    pub on_toggle_overview_see_all: Rc<RefCell<dyn FnMut(String)>>,
    pub on_open_overview_section_page: Rc<RefCell<dyn FnMut(String)>>,
    pub on_close_overview_section_page: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_overview_section: Rc<RefCell<dyn FnMut(String)>>,
    pub on_toggle_star: Rc<RefCell<dyn FnMut(String)>>,
    pub on_session_rename_start: Rc<RefCell<dyn FnMut(String)>>,
    pub on_inline_title_rename: Rc<RefCell<dyn FnMut(String)>>,
    pub on_session_rename_draft: Rc<RefCell<dyn FnMut(String)>>,
    pub on_session_rename_caret: Rc<RefCell<dyn FnMut(usize, f32, bool)>>,
    pub on_session_rename_commit: Rc<RefCell<dyn FnMut()>>,
    pub on_session_rename_cancel: Rc<RefCell<dyn FnMut()>>,
    pub on_fork_conversation_by_id: Rc<RefCell<dyn FnMut(String)>>,
    pub on_copy_conversation_id: Rc<RefCell<dyn FnMut(String)>>,
    pub on_copy_menu_value: Rc<RefCell<dyn FnMut(String, String)>>,
    pub on_archive_conversation: Rc<RefCell<dyn FnMut(String)>>,
    pub on_unarchive_conversation: Rc<RefCell<dyn FnMut(String)>>,
    pub on_archive_confirm: Rc<RefCell<dyn FnMut()>>,
    pub on_archive_cancel: Rc<RefCell<dyn FnMut()>>,
    pub on_archived_filter_change: Rc<RefCell<dyn FnMut(ArchivedFilter)>>,
    pub on_add_workspace: Rc<RefCell<dyn FnMut()>>,
    pub on_bind_project: Rc<RefCell<dyn FnMut()>>,
    pub on_new_project_conversation: Rc<RefCell<dyn FnMut()>>,
    pub on_clear_project: Rc<RefCell<dyn FnMut()>>,
    pub on_new_project: Rc<RefCell<dyn FnMut(NewProjectAction)>>,
    pub on_sidebar_workspace_new_session: Rc<RefCell<dyn FnMut(String, String)>>,
    pub on_sidebar_workspace_rename_start: Rc<RefCell<dyn FnMut(String, String)>>,
    pub on_sidebar_workspace_rename_draft: Rc<RefCell<dyn FnMut(String)>>,
    pub on_sidebar_workspace_rename_commit: Rc<RefCell<dyn FnMut()>>,
    pub on_sidebar_workspace_rename_cancel: Rc<RefCell<dyn FnMut()>>,
    pub on_sidebar_workspace_show_in_finder: Rc<RefCell<dyn FnMut(String)>>,
    pub on_sidebar_workspace_delete: Rc<RefCell<dyn FnMut(String)>>,
    pub on_sidebar_workspace_menu: Rc<RefCell<dyn FnMut(Option<String>)>>,
    pub on_toast_dismiss: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_explorer_dir: Rc<RefCell<dyn FnMut(String)>>,
    pub on_toggle_explorer_all: Rc<RefCell<dyn FnMut()>>,
    pub on_explorer_file_click: Rc<RefCell<dyn FnMut(String)>>,
    pub on_open_file_side: Rc<RefCell<dyn FnMut(String)>>,
    pub on_open_file_from_chat: Rc<RefCell<dyn FnMut(String)>>,
    pub on_reveal_side_folder: Rc<RefCell<dyn FnMut(String)>>,
    pub on_open_artifact: Rc<RefCell<dyn FnMut(String)>>,
    pub on_open_skill: Rc<RefCell<dyn FnMut(String)>>,
    pub on_open_files_tab: Rc<RefCell<dyn FnMut()>>,
    pub on_file_spotlight: Rc<RefCell<dyn FnMut(crate::ui::file_spotlight::FileSpotlightAction)>>,
    pub on_toggle_side_file_tree: Rc<RefCell<dyn FnMut()>>,
    pub on_file_find: Rc<RefCell<dyn FnMut(crate::ui::file_find::FileFindAction)>>,
    pub on_open_explorer: Rc<RefCell<dyn FnMut()>>,
    pub on_open_file_floating: Rc<RefCell<dyn FnMut(String)>>,
    pub on_dock_float: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_global_search_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_global_search_focus_change: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_workspace_click: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_space_menu: Rc<RefCell<dyn FnMut(usize, goble_ui::Vector2F)>>,
    pub on_space_menu_close: Rc<RefCell<dyn FnMut()>>,
    pub on_space_menu_action: Rc<RefCell<dyn FnMut(usize, TabMenuAction)>>,
    pub on_space_rename_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_space_rename_focus: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_space_rename_commit: Rc<RefCell<dyn FnMut()>>,
    pub on_space_rename_cancel: Rc<RefCell<dyn FnMut()>>,
}

pub(super) fn bindings(ctx: &MakeContext<'_>) -> PanelsBindings {
    let state = Rc::clone(ctx.state);
    let desktop = ctx.desktop.clone();
    let media = Rc::clone(ctx.media);
    let window_control = ctx.window_control.clone();
    let on_toggle_sidebar = Rc::clone(&state);
    let desktop_toggle_sidebar = desktop.clone();
    let on_diff_panel = Rc::clone(&state);
    let desktop_diff_panel = desktop.clone();
    let on_file_menu = Rc::clone(&state);
    let on_file_menu_action = Rc::clone(&state);
    let on_file_menu_close = Rc::clone(&state);
    let on_media_preview = Rc::clone(&state);
    let media_preview_window = window_control.clone();
    let on_toggle_conversations_expanded = Rc::clone(&state);
    let on_select_sidebar_view = Rc::clone(&state);
    let on_toggle_section = Rc::clone(&state);
    let on_toggle_overview_see_all = Rc::clone(&state);
    let on_open_overview_section_page = Rc::clone(&state);
    let on_close_overview_section_page = Rc::clone(&state);
    let on_toggle_overview_section = Rc::clone(&state);
    let on_toggle_star = Rc::clone(&state);
    let desktop_toggle_star = desktop.clone();
    let on_session_rename_start = Rc::clone(&state);
    let on_session_rename_draft = Rc::clone(&state);
    let on_session_rename_caret = Rc::clone(&state);
    let on_session_rename_commit = Rc::clone(&state);
    let desktop_session_rename_commit = desktop.clone();
    let on_session_rename_cancel = Rc::clone(&state);
    let on_inline_title_rename = Rc::clone(&state);
    let on_fork_conversation_by_id = Rc::clone(&state);
    let desktop_fork_conversation = desktop.clone();
    let on_copy_conversation_id = Rc::clone(&state);
    let on_copy_menu_value = Rc::clone(&state);
    let on_archive_conversation = Rc::clone(&state);
    let desktop_archive_conversation = desktop.clone();
    let on_unarchive_conversation = Rc::clone(&state);
    let desktop_unarchive_conversation = desktop.clone();
    let on_archive_confirm = Rc::clone(&state);
    let desktop_archive_confirm = desktop.clone();
    let on_archive_cancel = Rc::clone(&state);
    let on_archived_filter_change = Rc::clone(&state);
    let on_add_workspace = Rc::clone(&state);
    let on_bind_project = Rc::clone(&state);
    let desktop_bind_project = desktop.clone();
    let on_new_project_conversation = Rc::clone(&state);
    let desktop_new_project_conversation = desktop.clone();
    let on_clear_project = Rc::clone(&state);
    let desktop_clear_project = desktop.clone();
    let desktop_add_workspace = desktop.clone();
    let on_sidebar_workspace_new_session = Rc::clone(&state);
    let media_sidebar_workspace_new_session = Rc::clone(&media);
    let desktop_sidebar_workspace_new_session = desktop.clone();
    let on_sidebar_workspace_rename_start = Rc::clone(&state);
    let on_sidebar_workspace_rename_draft = Rc::clone(&state);
    let on_sidebar_workspace_rename_commit = Rc::clone(&state);
    let desktop_sidebar_workspace_rename_commit = desktop.clone();
    let on_sidebar_workspace_rename_cancel = Rc::clone(&state);
    let on_sidebar_workspace_show_in_finder = Rc::clone(&state);
    let on_sidebar_workspace_delete = Rc::clone(&state);
    let desktop_sidebar_workspace_delete = desktop.clone();
    let on_sidebar_workspace_menu = Rc::clone(&state);
    let on_toast_dismiss = Rc::clone(&state);
    let on_toggle_explorer_dir = Rc::clone(&state);
    let on_toggle_explorer_all = Rc::clone(&state);
    let on_explorer_file_click = Rc::clone(&state);
    let on_open_file_side = Rc::clone(&state);
    let on_open_file_from_chat = Rc::clone(&state);
    let on_reveal_side_folder = Rc::clone(&state);
    let on_open_artifact = Rc::clone(&state);
    let on_open_skill = Rc::clone(&state);
    let on_open_files_tab = Rc::clone(&state);
    let on_file_spotlight = Rc::clone(&state);
    let on_toggle_side_file_tree = Rc::clone(&state);
    let on_toggle_markdown_preview = Rc::clone(&state);
    let on_file_view = Rc::clone(&state);
    let desktop_file_view = desktop.clone();
    let on_file_find = Rc::clone(&state);
    let on_open_explorer = Rc::clone(&state);
    let desktop_explorer = desktop.clone();
    let on_open_file_floating = Rc::clone(&state);
    let desktop_open_file_floating = desktop.clone();
    let on_dock_float = Rc::clone(&state);
    let desktop_dock_float = desktop.clone();
    // The review pane's own view choices are app-owned cells shared with the
    // UI; clone the handle once, before any action closure borrows the state.
    let on_global_search_change = Rc::clone(&state);
    let on_global_search_focus_change = Rc::clone(&state);
    let on_workspace_click = Rc::clone(&state);
    let on_space_rename_change = Rc::clone(&state);
    let on_space_rename_focus = Rc::clone(&state);
    let on_space_rename_commit = Rc::clone(&state);
    let on_space_rename_cancel = Rc::clone(&state);
    let desktop_space_rename_focus = desktop.clone();
    let desktop_space_rename_commit = desktop.clone();
    let on_create_medium = Rc::clone(&media);
    let create_medium_new_project = Rc::clone(&on_create_medium);
    let on_inbox = Rc::clone(&state);
    let on_close_inbox = Rc::clone(&state);
    let on_inbox_move = Rc::clone(&state);
    let on_inbox_ack = Rc::clone(&state);
    let on_inbox_ack_all = Rc::clone(&state);
    let on_inbox_jump = Rc::clone(&state);
    let on_inbox_jump_to = Rc::clone(&state);
    let on_announcement_jump = Rc::clone(&state);
    let on_announcement_dismiss = Rc::clone(&state);
    let on_agent_dashboard = Rc::clone(&state);
    let desktop_agent_dashboard = desktop.clone();
    let media_agent_dashboard = Rc::clone(&media);
    let on_space_menu = Rc::clone(&state);
    let on_space_menu_close = Rc::clone(&state);
    let on_space_menu_action = Rc::clone(&state);
    let on_new_project = Rc::clone(&state);
    let desktop_new_project = desktop.clone();
    let media_new_project = Rc::clone(&media);
    let desktop_workspace_click = desktop.clone();
    let desktop_space_menu_action = desktop.clone();
    let media_workspace_click = Rc::clone(&media);

    // The settings overlay runs these through `with_settings_key_activation`
    // as well as from the controls themselves, so the behaviour that already
    // lives in an action is created once and shared by both paths.
    PanelsBindings {
        on_menu: Rc::new(RefCell::new(move || {
            log::info!("menu pressed");
        })),
        on_inbox: Rc::new(RefCell::new(move || {
            let mut state = on_inbox.borrow_mut();
            let opening = !state.inbox_open;
            state.inbox_open = opening;
            if opening {
                state.clamp_inbox_index();
                state.inbox_error = None;
                state.inbox_scroll.borrow_mut().reset();
            }
        })),
        on_close_inbox: Rc::new(RefCell::new(move || {
            let mut state = on_close_inbox.borrow_mut();
            state.inbox_open = false;
            state.inbox_error = None;
        })),
        on_inbox_move: Rc::new(RefCell::new(move |step: i32| {
            let mut state = on_inbox_move.borrow_mut();
            let len = state.inbox.len();
            state.inbox_index = if len == 0 {
                0
            } else {
                (state.inbox_index as i32 + step).clamp(0, len as i32 - 1) as usize
            };
            state.inbox_error = None;
        })),
        on_inbox_ack: Rc::new(RefCell::new(move || {
            let mut state = on_inbox_ack.borrow_mut();
            let index = state.inbox_index;
            if let Some(id) = state.inbox.get(index).map(|item| item.id.clone()) {
                state.ack_inbox(&id);
            }
        })),
        on_inbox_ack_all: Rc::new(RefCell::new(move || {
            on_inbox_ack_all.borrow_mut().ack_all();
        })),
        on_inbox_jump: Rc::new(RefCell::new(move || {
            let mut state = on_inbox_jump.borrow_mut();
            let index = state.inbox_index;
            if state.jump_to_inbox_item(index) {
                state.inbox_open = false;
            }
        })),
        on_inbox_jump_to: Rc::new(RefCell::new(move |index: usize| {
            let mut state = on_inbox_jump_to.borrow_mut();
            state.inbox_index = index;
            if state.jump_to_inbox_item(index) {
                state.inbox_open = false;
            }
        })),
        on_announcement_jump: Rc::new(RefCell::new(move |id: String| {
            on_announcement_jump.borrow_mut().jump_to_announcement(&id);
        })),
        on_announcement_dismiss: Rc::new(RefCell::new(move |id: String| {
            on_announcement_dismiss.borrow_mut().dismiss_announcement(&id);
        })),
        // The agent-management panel: a roster of conversations with the
        // peek/reply box and the dispatch box grok-build's dashboard has. The
        // panel is an overlay, so its open flag and drafts live in the app
        // state and the tree is rebuilt from them every frame.
        on_agent_dashboard: Rc::new(RefCell::new(move |action: AgentDashboardAction| {
            let mut state = on_agent_dashboard.borrow_mut();
            match action {
                AgentDashboardAction::Toggle => {
                    let opening = !state.agent_dashboard.open;
                    state.agent_dashboard.open = opening;
                    state.agent_dashboard.search_focused = false;
                    state.agent_dashboard.reply_focused = false;
                    state.agent_dashboard.dispatch_focused = false;
                    state.agent_dashboard.rename = None;
                    state.agent_dashboard.rename_focused = false;
                    state.agent_dashboard.confirm_delete = None;
                    if opening {
                        state.agent_dashboard.query.clear();
                        state.agent_dashboard.selected = None;
                        state.agent_dashboard.reply.clear();
                        state.agent_dashboard.dispatch.clear();
                        state.agent_dashboard.dispatch_open = false;
                        state.agent_dashboard.scroll.borrow_mut().reset();
                    }
                }
                AgentDashboardAction::Close => {
                    state.agent_dashboard.open = false;
                    state.agent_dashboard.search_focused = false;
                    state.agent_dashboard.reply_focused = false;
                    state.agent_dashboard.dispatch_focused = false;
                    state.agent_dashboard.dispatch_open = false;
                    state.agent_dashboard.dispatch.clear();
                    state.agent_dashboard.rename = None;
                    state.agent_dashboard.rename_focused = false;
                    state.agent_dashboard.confirm_delete = None;
                    // The row the pointer was over belongs to a panel that is
                    // no longer drawn; reopening must not start with a stale
                    // hover on it.
                    *state.agent_dashboard.hovered_row.borrow_mut() = None;
                }
                AgentDashboardAction::Select(id) => {
                    // A cursor on a row gives the prompt a reply target, so the
                    // dispatch prompt steps aside with its draft.
                    state.agent_dashboard.dispatch_open = false;
                    state.agent_dashboard.dispatch_focused = false;
                    state.agent_dashboard.dispatch.clear();
                    state.agent_dashboard.selected = id;
                    // A draft belongs to the row it was typed for, so a
                    // cursor move never carries it to another agent.
                    state.agent_dashboard.reply.clear();
                    state.agent_dashboard.reply_focused = false;
                    state.agent_dashboard.rename = None;
                    state.agent_dashboard.rename_focused = false;
                    state.agent_dashboard.confirm_delete = None;
                    // The response card starts at the top of the new row's
                    // output rather than where the last one was scrolled to.
                    state.agent_dashboard.response_scroll.borrow_mut().reset();
                }
                AgentDashboardAction::Search(query) => {
                    state.agent_dashboard.query = query;
                    state.agent_dashboard.scroll.borrow_mut().reset();
                }
                AgentDashboardAction::SearchFocus(focused) => {
                    state.agent_dashboard.search_focused = focused;
                }
                AgentDashboardAction::SetReplyDraft(text) => {
                    state.agent_dashboard.reply = text;
                }
                AgentDashboardAction::ReplyFocus(focused) => {
                    state.agent_dashboard.reply_focused = focused;
                }
                AgentDashboardAction::Reply(id) => {
                    let text = state.agent_dashboard.reply.trim().to_string();
                    if text.is_empty() {
                        return;
                    }
                    // The reply talks to the row's own agent. A conversation
                    // no pane holds yet is opened in a tab first, so the
                    // turn has the pane a prompt needs.
                    let pane = match state.pane_id_for_conversation(&id) {
                        Some(pane) => pane,
                        None => {
                            state.open_conversation_tab(
                                id.clone(),
                                desktop_agent_dashboard.as_deref(),
                            );
                            state.active_pane_id
                        }
                    };
                    let busy = state
                        .pane_runtime
                        .get(&pane)
                        .map(|rt| rt.busy)
                        .unwrap_or(false);
                    if busy {
                        // A turn is in flight: the same queue the composer
                        // uses, so the reply lands instead of interrupting.
                        state.queue_prompt(pane, text);
                    } else {
                        send_agent_prompt(
                            &mut state,
                            desktop_agent_dashboard.as_ref(),
                            &media_agent_dashboard,
                            &text,
                            pane,
                        );
                    }
                    state.agent_dashboard.reply.clear();
                }
                AgentDashboardAction::SetDispatchDraft(text) => {
                    state.agent_dashboard.dispatch = text;
                }
                AgentDashboardAction::DispatchFocus(focused) => {
                    state.agent_dashboard.dispatch_focused = focused;
                    if focused {
                        // The prompt line is out even with the new-agent
                        // drawer closed; putting the caret in it is what puts
                        // the panel in dispatch mode.
                        state.agent_dashboard.dispatch_open = true;
                    }
                }
                AgentDashboardAction::ToggleDispatch => {
                    let opening = !state.agent_dashboard.dispatch_open;
                    state.agent_dashboard.dispatch_open = opening;
                    // The prompt starts a new agent, so raising it steps the
                    // cursor off the row it was on; retracting it drops the
                    // half-typed prompt and gives the field back.
                    state.agent_dashboard.selected = None;
                    state.agent_dashboard.reply.clear();
                    state.agent_dashboard.reply_focused = false;
                    state.agent_dashboard.rename = None;
                    state.agent_dashboard.rename_focused = false;
                    state.agent_dashboard.confirm_delete = None;
                    state.agent_dashboard.dispatch.clear();
                    state.agent_dashboard.dispatch_focused = opening;
                }
                AgentDashboardAction::NewAgent => {
                    // Escape's own shortcut, grok-build's `Esc: New Agent`:
                    // leave the row, keep the prompt's draft, and put the
                    // caret where the new agent is typed.
                    state.agent_dashboard.selected = None;
                    state.agent_dashboard.reply.clear();
                    state.agent_dashboard.reply_focused = false;
                    state.agent_dashboard.rename = None;
                    state.agent_dashboard.rename_focused = false;
                    state.agent_dashboard.confirm_delete = None;
                    state.agent_dashboard.dispatch_open = true;
                    state.agent_dashboard.dispatch_focused = true;
                }
                AgentDashboardAction::Dispatch => {
                    let text = state.agent_dashboard.dispatch.trim().to_string();
                    if text.is_empty() {
                        return;
                    }
                    // Dispatch always starts a new conversation, never the
                    // one the cursor is on: the cursor is navigation, not a
                    // reply target (grok-build's dashboard rule).
                    let Some(desktop) = desktop_agent_dashboard.as_ref() else {
                        return;
                    };
                    let id = match desktop.create_chat(NEW_CONVERSATION_TITLE, None, None) {
                        Ok(id) => id,
                        Err(e) => {
                            log::warn!("create_chat (dashboard dispatch) failed: {e}");
                            return;
                        }
                    };
                    state.refresh_conversations(desktop);
                    state.open_conversation_tab(id.clone(), Some(desktop));
                    let pane = state.active_pane_id;
                    send_agent_prompt(
                        &mut state,
                        Some(desktop),
                        &media_agent_dashboard,
                        &text,
                        pane,
                    );
                    state.agent_dashboard.dispatch.clear();
                    state.agent_dashboard.dispatch_open = false;
                    state.agent_dashboard.dispatch_focused = false;
                    // Enter is what opens the output: the card follows the
                    // conversation the dispatch just started, so its response
                    // lands where the user sent the prompt from.
                    state.agent_dashboard.selected = Some(id);
                    state.agent_dashboard.response_scroll.borrow_mut().reset();
                }
                AgentDashboardAction::Stop(id) => {
                    if let Some(desktop) = desktop_agent_dashboard.as_ref() {
                        let _ = desktop.cancel_chat_turn(&id);
                    }
                    if let Some(pane) = state.pane_id_for_conversation(&id) {
                        state.stop_turn(pane);
                        state.agent_busy = false;
                    }
                }
                AgentDashboardAction::Delete(id) => {
                    // The first click arms the row, the second one deletes
                    // it, so a stray press cannot wipe a conversation.
                    if state.agent_dashboard.confirm_delete.as_deref() != Some(id.as_str()) {
                        state.agent_dashboard.confirm_delete = Some(id);
                        return;
                    }
                    state.agent_dashboard.confirm_delete = None;
                    let remote_project = desktop_agent_dashboard
                        .as_ref()
                        .and_then(|desktop| desktop.remote_project_for_chat(&id));
                    if let Some(desktop) = desktop_agent_dashboard.as_ref() {
                        if let Err(e) = desktop.store_clone().delete_chat(&id) {
                            log::warn!("delete_chat (dashboard) failed: {e}");
                            return;
                        }
                    }
                    state.conversations.retain(|entry| entry.id != id);
                    state.agent_cards.remove(&id);
                    if let (Some(desktop), Some(project)) =
                        (desktop_agent_dashboard.as_ref(), remote_project)
                    {
                        spawn_remote_release(Arc::clone(desktop), project);
                    }
                    if state.agent_dashboard.selected.as_deref() == Some(id.as_str()) {
                        state.agent_dashboard.selected = None;
                        state.agent_dashboard.reply.clear();
                        state.agent_dashboard.reply_focused = false;
                    }
                    // A pane the deleted conversation was bound to has no
                    // thread left to run, so the active one moves to the
                    // next conversation, the way the sidebar's delete does.
                    let owned_by_active = state
                        .pane_sessions
                        .get(&state.active_pane_id)
                        .map(|session| session.conversation_id == id)
                        .unwrap_or(false);
                    if owned_by_active {
                        if let Some(next) =
                            state.conversations.first().map(|entry| entry.id.clone())
                        {
                            state.bind_active_pane_conversation(
                                next,
                                desktop_agent_dashboard.as_deref(),
                            );
                        }
                    }
                    state.refresh_space_labels();
                }
                AgentDashboardAction::BeginRename(id) => {
                    let name = state
                        .conversations
                        .iter()
                        .find(|entry| entry.id == id)
                        .map(|entry| entry.name.clone())
                        .unwrap_or_default();
                    state.agent_dashboard.selected = Some(id.clone());
                    state.agent_dashboard.rename = Some((id, name));
                    state.agent_dashboard.rename_focused = true;
                    state.agent_dashboard.reply_focused = false;
                    state.agent_dashboard.search_focused = false;
                    state.agent_dashboard.dispatch_focused = false;
                }
                AgentDashboardAction::RenameDraft(text) => {
                    if let Some((_, draft)) = state.agent_dashboard.rename.as_mut() {
                        *draft = text;
                    }
                }
                AgentDashboardAction::CommitRename => {
                    let Some((id, draft)) = state.agent_dashboard.rename.take() else {
                        return;
                    };
                    state.agent_dashboard.rename_focused = false;
                    let title = draft.trim();
                    if title.is_empty() {
                        return;
                    }
                    if let Some(desktop) = desktop_agent_dashboard.as_ref() {
                        if let Err(e) = desktop.set_chat_title(&id, title) {
                            log::warn!("set_chat_title (dashboard) failed: {e}");
                        }
                    }
                    if let Some(entry) = state.conversations.iter_mut().find(|entry| entry.id == id)
                    {
                        entry.name = title.to_string();
                    }
                    state.refresh_space_labels();
                }
                AgentDashboardAction::CancelRename => {
                    state.agent_dashboard.rename = None;
                    state.agent_dashboard.rename_focused = false;
                }
                AgentDashboardAction::ToggleGrouping => {
                    state.agent_dashboard.grouping = state.agent_dashboard.grouping.next();
                    state.agent_dashboard.scroll.borrow_mut().reset();
                }
            }
        })),
        // The review pane's own interactions. Every view choice lives in the
        // pane's controls, so the per-frame rebuild keeps it; the two app
        // effects are opening the pane (and a file from it) and the clipboard.
        on_toggle_sidebar: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_sidebar.borrow_mut();
            // Below the responsive breakpoint the toggle re-expands the
            // auto-collapsed sidebar over the squeezed panes and leaves the
            // visibility preference for the wide layout (DSH's
            // `narrowExpanded`); above it, it is the ordinary toggle.
            let sidebar_from = state.sidebar_fraction();
            state.toggle_sidebar_responsive();
            state.start_sidebar_animation_from(sidebar_from);
            if let Some(desktop) = desktop_toggle_sidebar.as_deref() {
                if let Err(error) = desktop.set_ui_sidebar_visible(state.sidebar_visible) {
                    log::warn!("set_ui_sidebar_visible failed: {error}");
                }
            }
        })),
        on_nav_back: {
            let state = Rc::clone(&state);
            let desktop = desktop.clone();
            Rc::new(RefCell::new(move || {
                let _ = state.borrow_mut().navigate_back(desktop.as_deref());
            }))
        },
        on_nav_forward: {
            let state = Rc::clone(&state);
            let desktop = desktop.clone();
            Rc::new(RefCell::new(move || {
                let _ = state.borrow_mut().navigate_forward(desktop.as_deref());
            }))
        },
        on_diff_panel: Rc::new(RefCell::new(
            move |pane_id: u64, action: DiffPanelAction| {
                let mut state = on_diff_panel.borrow_mut();
                match action {
                    DiffPanelAction::Open(file) => {
                        open_diff_pane(&mut state, pane_id, file, desktop_diff_panel.as_ref());
                    }
                    DiffPanelAction::Select(file) => {
                        state.select_diff_file(pane_id, file);
                    }
                    DiffPanelAction::SetFileOpen(path, open) => {
                        let controls = state.pane_controls_mut(pane_id);
                        controls.diff_expanded.borrow_mut().insert(path, open);
                    }
                    DiffPanelAction::SetFileEditing(path, edit) => {
                        // The press is in this pane whichever body it asks
                        // for: the editor left behind must not keep taking
                        // keys once the pane is not the active one.
                        state.focus_pane(pane_id);
                        let controls = state.pane_controls_mut(pane_id);
                        if edit {
                            // The body is the file's own text, so the block is
                            // unfolded before it is shown.
                            controls
                                .diff_expanded
                                .borrow_mut()
                                .insert(path.clone(), true);
                        } else if controls.diff_edit_focus.borrow().as_deref()
                            == Some(path.as_str())
                        {
                            *controls.diff_edit_focus.borrow_mut() = None;
                        }
                        controls.diff_editing.borrow_mut().insert(path, edit);
                    }
                    DiffPanelAction::Focus => {
                        state.focus_pane(pane_id);
                    }
                    DiffPanelAction::ToggleSidebar => {
                        let controls = state.pane_controls_mut(pane_id);
                        let sidebar = controls.diff_sidebar.clone();
                        let open = *sidebar.borrow();
                        *sidebar.borrow_mut() = !open;
                    }
                    DiffPanelAction::ToggleView => {
                        state.toggle_diff_view(pane_id);
                    }
                    DiffPanelAction::ToggleWrap => {
                        let enabled = state.toggle_word_wrap();
                        if let Some(desktop) = desktop_diff_panel.as_ref() {
                            if let Err(error) = desktop.set_word_wrap(enabled) {
                                log::warn!("set_word_wrap failed: {error}");
                            }
                        }
                    }
                    DiffPanelAction::Refresh => {
                        state.request_diff_refresh(pane_id);
                    }
                    DiffPanelAction::DownloadFile(path) => {
                        let name = path
                            .rsplit('/')
                            .next()
                            .unwrap_or(path.as_str())
                            .to_string();
                        match state.download_file(&path) {
                            Ok(_) => state.show_toast(crate::state::ToastKind::Downloaded { name }),
                            Err(reason) => {
                                state.show_toast(crate::state::ToastKind::DownloadFailed { reason })
                            }
                        }
                    }
                    DiffPanelAction::RevealFile(path) => {
                        state.reveal_workspace_in_file_manager(&path);
                    }
                    DiffPanelAction::ToggleDir(path) => {
                        state.toggle_diff_dir(pane_id, &path);
                    }
                    DiffPanelAction::CopyContent(path) => {
                        // The comparison is a snapshot of the working tree, so
                        // copying the file reads it now rather than copying the
                        // selected diff's text: "Copy content" means the file,
                        // the way DSH's review copy does.
                        let controls = state.pane_controls_mut(pane_id);
                        match std::fs::read_to_string(&path) {
                            Ok(text) => crate::clipboard::copy_text(&text),
                            Err(error) => {
                                *controls.diff_git_status.borrow_mut() =
                                    Some((format!("Cannot copy {path}: {error}"), false));
                            }
                        }
                    }
                    DiffPanelAction::OpenFloating(path) => {
                        state.open_file_in_floating(path, desktop_diff_panel.as_deref());
                    }
                    DiffPanelAction::ToggleCommit => {
                        state.focus_pane(pane_id);
                        let controls = state.pane_controls_mut(pane_id);
                        let open = controls.diff_commit_open.clone();
                        let showing = *open.borrow();
                        *open.borrow_mut() = !showing;
                        *controls.diff_commit_focus.borrow_mut() = !showing;
                        *controls.diff_commit_menu_open.borrow_mut() = false;
                    }
                    DiffPanelAction::OpenCommit(reason) => {
                        state.focus_pane(pane_id);
                        let controls = state.pane_controls_mut(pane_id);
                        *controls.diff_commit_open.borrow_mut() = true;
                        *controls.diff_commit_focus.borrow_mut() = true;
                        *controls.diff_commit_menu_open.borrow_mut() = false;
                        *controls.diff_git_status.borrow_mut() = Some((reason, false));
                    }
                    DiffPanelAction::SetCommitMessage(message) => {
                        let controls = state.pane_controls_mut(pane_id);
                        *controls.diff_commit_message.borrow_mut() = message;
                        *controls.diff_commit_focus.borrow_mut() = true;
                    }
                    DiffPanelAction::Commit => {
                        state.focus_pane(pane_id);
                        let cwd = state.pane_cwd(pane_id);
                        let controls = state.pane_controls_mut(pane_id);
                        if *controls.diff_git_busy.borrow() {
                            // A second job would race the first. The control
                            // keeps its shape; pressing it opens the flow and
                            // reports the job already in progress.
                            let reason = controls
                                .diff_git_status
                                .borrow()
                                .as_ref()
                                .map(|(text, _)| text.clone())
                                .unwrap_or_else(|| "A git job is already running".to_string());
                            *controls.diff_commit_open.borrow_mut() = true;
                            *controls.diff_commit_focus.borrow_mut() = true;
                            *controls.diff_commit_menu_open.borrow_mut() = false;
                            *controls.diff_git_status.borrow_mut() = Some((reason, true));
                            return;
                        }
                        let message = controls.diff_commit_message.borrow().trim().to_string();
                        if message.is_empty() {
                            // A commit needs its message: the bar opens on the
                            // field the user has to fill, with the reason in the
                            // status line instead of a silent no-op.
                            *controls.diff_commit_open.borrow_mut() = true;
                            *controls.diff_commit_focus.borrow_mut() = true;
                            *controls.diff_commit_menu_open.borrow_mut() = false;
                            *controls.diff_git_status.borrow_mut() =
                                Some(("Write a commit message first".to_string(), false));
                            return;
                        }
                        let Some(cwd) = cwd else {
                            *controls.diff_git_status.borrow_mut() =
                                Some(("No working tree here".to_string(), false));
                            return;
                        };
                        *controls.diff_commit_open.borrow_mut() = false;
                        *controls.diff_commit_focus.borrow_mut() = false;
                        *controls.diff_commit_menu_open.borrow_mut() = false;
                        *controls.diff_git_status.borrow_mut() =
                            Some(("Committing…".to_string(), true));
                        *controls.diff_git_busy.borrow_mut() = true;
                        let result = Arc::clone(&controls.diff_git_result);
                        let handle = state.start_git_job(Some(pane_id));
                        spawn_git_job(cwd, GitJob::Commit(message), result, Some(handle));
                    }
                    DiffPanelAction::Push => {
                        let cwd = state.pane_cwd(pane_id);
                        let controls = state.pane_controls_mut(pane_id);
                        *controls.diff_commit_menu_open.borrow_mut() = false;
                        let Some(cwd) = cwd else {
                            *controls.diff_git_status.borrow_mut() =
                                Some(("No working tree here".to_string(), false));
                            return;
                        };
                        *controls.diff_git_status.borrow_mut() =
                            Some(("Pushing…".to_string(), true));
                        *controls.diff_git_busy.borrow_mut() = true;
                        let result = Arc::clone(&controls.diff_git_result);
                        let handle = state.start_git_job(Some(pane_id));
                        spawn_git_job(cwd, GitJob::Push, result, Some(handle));
                    }
                    DiffPanelAction::CreatePr => {
                        let cwd = state.pane_cwd(pane_id);
                        let controls = state.pane_controls_mut(pane_id);
                        *controls.diff_commit_menu_open.borrow_mut() = false;
                        let Some(cwd) = cwd else {
                            *controls.diff_git_status.borrow_mut() =
                                Some(("No working tree here".to_string(), false));
                            return;
                        };
                        *controls.diff_git_status.borrow_mut() =
                            Some(("Opening a pull request…".to_string(), true));
                        *controls.diff_git_busy.borrow_mut() = true;
                        let result = Arc::clone(&controls.diff_git_result);
                        let handle = state.start_git_job(Some(pane_id));
                        spawn_git_job(cwd, GitJob::CreatePr, result, Some(handle));
                    }
                    DiffPanelAction::CopyLink(path) => {
                        crate::clipboard::copy_text(&format!("file://{path}"));
                    }
                    DiffPanelAction::ConfirmRevert(path) => {
                        let controls = state.pane_controls_mut(pane_id);
                        *controls.diff_revert_confirm.borrow_mut() = Some(path);
                    }
                    DiffPanelAction::CancelRevert => {
                        let controls = state.pane_controls_mut(pane_id);
                        *controls.diff_revert_confirm.borrow_mut() = None;
                    }
                    DiffPanelAction::RevertFile(path) => {
                        let cwd = state.pane_cwd(pane_id);
                        let controls = state.pane_controls_mut(pane_id);
                        *controls.diff_revert_confirm.borrow_mut() = None;
                        let Some(cwd) = cwd else {
                            *controls.diff_git_status.borrow_mut() =
                                Some(("No working tree here".to_string(), false));
                            return;
                        };
                        *controls.diff_git_status.borrow_mut() =
                            Some((format!("Reverting {path}…"), true));
                        *controls.diff_git_busy.borrow_mut() = true;
                        let result = Arc::clone(&controls.diff_git_result);
                        let handle = state.start_git_job(Some(pane_id));
                        spawn_git_job(cwd, GitJob::Revert(path), result, Some(handle));
                    }
                    DiffPanelAction::OpenExternal(path) => {
                        let controls = state.pane_controls_mut(pane_id);
                        if let Err(error) = crate::state::open_local_path(&path) {
                            *controls.diff_git_status.borrow_mut() = Some((error, false));
                        }
                    }
                    DiffPanelAction::OpenFileTab(path) => {
                        state.open_file_tab(path);
                    }
                    DiffPanelAction::OpenFile(path) => {
                        // Y: a file reference opens the side panel's Files tab;
                        // it never splits or retargets a main pane.
                        state.open_file_side(path);
                    }
                    DiffPanelAction::CopyPaths(paths) => {
                        crate::clipboard::copy_text(&paths.join("\n"));
                    }
                }
            },
        )),
        // The file row/card context menu. Opening stores the one target; the
        // tree rebuilds the panel from it, and every row comes back here.
        on_file_menu: Rc::new(RefCell::new(
            move |path: String, copy_path: String, at: Vector2F| {
                on_file_menu
                    .borrow_mut()
                    .open_file_menu(path, copy_path, at);
            },
        )),
        on_file_menu_action: Rc::new(RefCell::new(move |action: FileMenuAction| {
            let mut state = on_file_menu_action.borrow_mut();
            let Some(target) = state.file_menu.borrow().clone() else {
                return;
            };
            state.dismiss_file_menu();
            match action {
                FileMenuAction::OpenInSidePanel => {
                    // The file row menu is the same navigation as clicking the
                    // row: every file (and a photo/video, through its native
                    // preview) opens in the side panel's tab strip. It never
                    // splits the main layout or floats a pane over the chat.
                    state.open_file_side(target.path);
                }
                FileMenuAction::CopyPath => {
                    crate::clipboard::copy_text(&target.copy_path);
                }
                FileMenuAction::RevealInFinder => {
                    // The platform call is the real one (NSWorkspace on macOS,
                    // the desktop's file manager elsewhere); on failure the
                    // state raises the same reveal toast the workspace row
                    // uses, so the menu never pretends the folder opened.
                    state.reveal_workspace_in_file_manager(&target.path);
                }
                FileMenuAction::Revert => {
                    let Some(revert) = target.revert else {
                        return;
                    };
                    // The review pane that owns the repository is the one that
                    // shows the job's outcome; a menu opened over the explorer
                    // still reverts, it just has no card to update.
                    let pane_id = state
                        .spaces
                        .iter()
                        .find_map(|space| space.diff_leaf_for(&revert.repo));
                    let result = match pane_id {
                        Some(pane_id) => {
                            let controls = state.pane_controls(pane_id);
                            *controls.diff_git_status.borrow_mut() =
                                Some((format!("Reverting {}…", revert.git_path), true));
                            *controls.diff_git_busy.borrow_mut() = true;
                            controls.diff_git_result.clone()
                        }
                        None => Arc::new(std::sync::Mutex::new(None)),
                    };
                    let handle = state.start_git_job(pane_id);
                    spawn_git_job(
                        revert.repo,
                        GitJob::Revert(revert.git_path),
                        result,
                        Some(handle),
                    );
                }
                FileMenuAction::OpenEditor => {
                    if let Err(error) = crate::state::open_local_path(&target.path) {
                        log::warn!("open {} in the editor: {error}", target.path);
                    }
                }
            }
        })),
        on_file_menu_close: Rc::new(RefCell::new(move || {
            on_file_menu_close.borrow_mut().dismiss_file_menu();
        })),
        on_media_preview: Rc::new(RefCell::new(
            move |action: crate::state::MediaPreviewAction| match action {
                crate::state::MediaPreviewAction::ToggleFullscreen => {
                    let mut state = on_media_preview.borrow_mut();
                    state.fullscreen = !state.fullscreen;
                    media_preview_window.set_fullscreen(state.fullscreen);
                }
                other => on_media_preview
                    .borrow_mut()
                    .apply_media_preview_action(other),
            },
        )),
        on_toggle_markdown_preview: Rc::new(RefCell::new(move || {
            on_toggle_markdown_preview
                .borrow_mut()
                .toggle_side_file_markdown();
        })),
        on_file_view: Rc::new(RefCell::new(move |action: FileViewAction| {
            let mut state = on_file_view.borrow_mut();
            match action {
                FileViewAction::ToggleWrap => {
                    let enabled = state.toggle_word_wrap();
                    if let Some(desktop) = desktop_file_view.as_ref() {
                        if let Err(error) = desktop.set_word_wrap(enabled) {
                            log::warn!("set_word_wrap failed: {error}");
                        }
                    }
                }
                FileViewAction::Refresh(path) => {
                    state.request_file_refresh(&path);
                }
                FileViewAction::ToggleSidebar => {
                    state.toggle_side_file_tree();
                }
                FileViewAction::CopyContent(path) => match std::fs::read_to_string(&path) {
                    Ok(text) => crate::clipboard::copy_text(&text),
                    Err(error) => {
                        log::warn!("copy content {path}: {error}");
                        state.show_toast(crate::state::ToastKind::CopyFailed {
                            what: "file content".to_string(),
                        });
                    }
                },
                FileViewAction::DownloadFile(path) => {
                    let name = path
                        .rsplit('/')
                        .next()
                        .unwrap_or(path.as_str())
                        .to_string();
                    match state.download_file(&path) {
                        Ok(_) => state.show_toast(crate::state::ToastKind::Downloaded { name }),
                        Err(reason) => {
                            state.show_toast(crate::state::ToastKind::DownloadFailed { reason })
                        }
                    }
                }
                FileViewAction::CopyPath(path) => {
                    crate::clipboard::copy_text(&path);
                }
                FileViewAction::Reveal(path) => {
                    state.reveal_workspace_in_file_manager(&path);
                }
                FileViewAction::Find => {
                    state.toggle_file_find();
                }
                FileViewAction::ToggleMarkdownPreview => {
                    state.toggle_side_file_markdown();
                }
                FileViewAction::ReviewChanges(pane_id) => {
                    open_diff_pane(&mut state, pane_id, None, desktop_file_view.as_ref());
                }
            }
        })),
        on_toggle_conversations_expanded: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_conversations_expanded.borrow_mut();
            state.conversations_expanded = !state.conversations_expanded;
            // Entering the list always starts at the top, and a collapsed list
            // has nothing to scroll.
            state.sidebar_scroll.borrow_mut().reset();
        })),
        on_select_sidebar_view: Rc::new(RefCell::new(move |view: SidebarView| {
            let mut state = on_select_sidebar_view.borrow_mut();
            state.sidebar_view = view;
            // Each view has its own list and its own offset, so switching views
            // starts that list at the top. A field the view opens on takes the
            // query it already holds with the caret at its end, never at an
            // index the query the field last typed into left behind.
            match view {
                SidebarView::Agents => {
                    state.sidebar_scroll.borrow_mut().reset();
                    let end = state.search_query.chars().count();
                    *state.sidebar_search_caret.borrow_mut() = end;
                }
                SidebarView::Explorer => state.explorer_scroll.borrow_mut().reset(),
                SidebarView::Search => {
                    state.global_search_scroll.borrow_mut().reset();
                    let end = state.global_search_query.chars().count();
                    *state.global_search_caret.borrow_mut() = end;
                }
            }
        })),
        on_toggle_section: Rc::new(RefCell::new(move |key: String| {
            let mut state = on_toggle_section.borrow_mut();
            if !state.collapsed_sections.remove(&key) {
                state.collapsed_sections.insert(key);
            }
        })),
        on_toggle_overview_see_all: Rc::new(RefCell::new(move |key: String| {
            let mut state = on_toggle_overview_see_all.borrow_mut();
            if !state.overview_expanded_sections.remove(&key) {
                state.overview_expanded_sections.insert(key);
            }
        })),
        on_open_overview_section_page: Rc::new(RefCell::new(move |key: String| {
            on_open_overview_section_page
                .borrow_mut()
                .open_overview_section_page(key);
        })),
        on_close_overview_section_page: Rc::new(RefCell::new(move || {
            on_close_overview_section_page
                .borrow_mut()
                .close_overview_section_page();
        })),
        on_toggle_overview_section: Rc::new(RefCell::new(move |title: String| {
            on_toggle_overview_section
                .borrow_mut()
                .toggle_overview_section(&title);
        })),
        on_toggle_star: Rc::new(RefCell::new(move |id: String| {
            let mut state = on_toggle_star.borrow_mut();
            let starred = !state.starred_conversations.contains(&id);
            // The pin is durable (`chats.starred`): write through the service
            // first, so a failed write leaves the row and the store agreeing.
            if let Some(desktop) = desktop_toggle_star.as_deref() {
                if let Err(error) = desktop.set_chat_starred(&id, starred) {
                    log::warn!("set_chat_starred({id}, {starred}) failed: {error}");
                    return;
                }
            } else {
                log::warn!("star: no desktop state; the pin stays session-local");
            }
            if starred {
                state.starred_conversations.insert(id);
            } else {
                state.starred_conversations.remove(&id);
            }
        })),
        on_session_rename_start: Rc::new(RefCell::new(move |id: String| {
            on_session_rename_start.borrow_mut().begin_rename(&id);
        })),
        on_inline_title_rename: Rc::new(RefCell::new(move |id: String| {
            on_inline_title_rename.borrow_mut().begin_inline_rename(&id);
        })),
        on_session_rename_draft: Rc::new(RefCell::new(move |draft: String| {
            on_session_rename_draft.borrow_mut().rename_draft(draft);
        })),
        on_session_rename_caret: Rc::new(RefCell::new(
            move |caret: usize, scroll: f32, select_all: bool| {
                on_session_rename_caret
                    .borrow_mut()
                    .rename_caret(caret, scroll, select_all);
            },
        )),
        on_session_rename_commit: Rc::new(RefCell::new(move || {
            on_session_rename_commit
                .borrow_mut()
                .commit_rename(desktop_session_rename_commit.as_deref());
        })),
        on_session_rename_cancel: Rc::new(RefCell::new(move || {
            on_session_rename_cancel.borrow_mut().cancel_rename();
        })),
        on_fork_conversation_by_id: Rc::new(RefCell::new(move |id: String| {
            let mut state = on_fork_conversation_by_id.borrow_mut();
            if state
                .fork_conversation_by_id(&id, desktop_fork_conversation.as_deref())
                .is_none()
            {
                log::warn!("fork conversation {id}: no store or the fork failed");
            }
        })),
        on_copy_conversation_id: Rc::new(RefCell::new(move |id: String| {
            on_copy_conversation_id
                .borrow_mut()
                .copy_conversation_id(&id);
        })),
        on_copy_menu_value: Rc::new(RefCell::new(move |what: String, value: String| {
            on_copy_menu_value
                .borrow_mut()
                .copy_menu_value(&what, &value);
        })),
        on_archive_conversation: Rc::new(RefCell::new(move |id: String| {
            on_archive_conversation
                .borrow_mut()
                .archive_conversation(&id, desktop_archive_conversation.as_deref());
        })),
        on_unarchive_conversation: Rc::new(RefCell::new(move |id: String| {
            on_unarchive_conversation
                .borrow_mut()
                .unarchive_conversation(&id, desktop_unarchive_conversation.as_deref());
        })),
        on_archive_confirm: Rc::new(RefCell::new(move || {
            on_archive_confirm
                .borrow_mut()
                .confirm_archive(desktop_archive_confirm.as_deref());
        })),
        on_archive_cancel: Rc::new(RefCell::new(move || {
            on_archive_cancel.borrow_mut().cancel_archive();
        })),
        on_archived_filter_change: Rc::new(RefCell::new(move |filter: ArchivedFilter| {
            on_archived_filter_change
                .borrow_mut()
                .set_archived_filter(filter);
        })),
        // The Workspaces header's "+": pick a directory in the platform's own
        // panel and adopt it as a Workspace (DSH's add-workspace flow: the
        // native chooser is the one step the OS owns). The panel is modal and
        // this handler runs on the UI thread, so the answer is in hand before
        // the next frame; a cancelled pick (or a platform with no picker) adds
        // nothing. It writes no conversation: the separate "New conversation"
        // row, and each workspace row's own New-session control, do that.
        on_add_workspace: Rc::new(RefCell::new(move || {
            match goble_ui::platform::current::pick(PickRequest::Directory) {
                PickOutcome::Picked(paths) => {
                    if let Some(path) = paths.into_iter().next() {
                        let mut state = on_add_workspace.borrow_mut();
                        state.add_workspace(&path, desktop_add_workspace.as_deref());
                    }
                }
                PickOutcome::Cancelled => {}
                PickOutcome::Unavailable => {
                    crate::actions::picker::report_unavailable(
                        &mut on_add_workspace.borrow_mut(),
                        "folder",
                    );
                }
            }
        })),
        on_bind_project: Rc::new(RefCell::new(move || {
            match goble_ui::platform::current::pick(PickRequest::Directory) {
                PickOutcome::Picked(paths) => {
                    if let Some(path) = paths.into_iter().next() {
                        let mut state = on_bind_project.borrow_mut();
                        state.leave_content_pages();
                        state.set_active_pane_path(path.clone());
                        if let Some(chat) = state.pane_conversation_id(state.active_pane_id) {
                            if let Some(desktop) = desktop_bind_project.as_ref() {
                                if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                                    log::warn!("set_chat_working_dir failed: {e}");
                                }
                            }
                        }
                    }
                }
                PickOutcome::Cancelled => {}
                PickOutcome::Unavailable => {
                    crate::actions::picker::report_unavailable(
                        &mut on_bind_project.borrow_mut(),
                        "folder",
                    );
                }
            }
        })),
        on_new_project_conversation: Rc::new(RefCell::new(move || {
            match goble_ui::platform::current::pick(PickRequest::Directory) {
                PickOutcome::Picked(paths) => {
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    let mut state = on_new_project_conversation.borrow_mut();
                    state.leave_content_pages();
                    create_conversation_space(
                        &mut state,
                        &create_medium_new_project,
                        desktop_new_project_conversation.as_ref(),
                        NEW_CONVERSATION_TITLE,
                        None,
                    );
                    let pane = state.active_pane_id;
                    state.set_active_pane_path(path.clone());
                    if let Some(chat) = state.pane_conversation_id(pane) {
                        if let Some(desktop) = desktop_new_project_conversation.as_ref() {
                            if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                                log::warn!("set_chat_working_dir failed: {e}");
                            }
                        }
                    }
                }
                PickOutcome::Cancelled => {}
                PickOutcome::Unavailable => {
                    crate::actions::picker::report_unavailable(
                        &mut on_new_project_conversation.borrow_mut(),
                        "folder",
                    );
                }
            }
        })),
        on_clear_project: Rc::new(RefCell::new(move || {
            let mut state = on_clear_project.borrow_mut();
            state.leave_content_pages();
            // 1346: clearing the project returns the pane to the user's home
            // directory — a real workspace for the Files tree, file search,
            // shell cwd and composer context. A project chosen later overrides
            // it again, and the choice is persisted with the pane (and the
            // conversation when one is bound).
            let home = home_workspace_path();
            let pane = state.active_pane_id;
            state.set_active_pane_path(home.clone());
            state.pane_controls_mut(pane).branch.clear();
            if let Some(chat) = state.pane_conversation_id(pane) {
                if let Some(desktop) = desktop_clear_project.as_ref() {
                    if let Err(e) = desktop.set_chat_working_dir(&chat, &home) {
                        log::warn!("set_chat_working_dir failed: {e}");
                    }
                    state.save_panes(desktop);
                }
            }
        })),
        // Create Project: one dispatcher for the modal. The picker and the
        // durable project write live here; the dialog itself only reports a
        // gesture. A completed Add Folder/Add Resource closes the dialog and
        // updates the project; Skip/X close it without touching anything.
        on_new_project: Rc::new(RefCell::new(move |action: NewProjectAction| {
            // The chooser is modal and may pump a nested platform event loop:
            // never hold the state borrow while it is open.
            match action {
                NewProjectAction::AddPath => {
                    let target = on_new_project.borrow().new_project.target;
                    match goble_ui::platform::current::pick(PickRequest::Directory) {
                        PickOutcome::Picked(paths) => {
                            let Some(path) = paths.into_iter().next() else {
                                return;
                            };
                            let mut state = on_new_project.borrow_mut();
                            state.close_new_project_dialog();
                            complete_new_project(
                                &mut state,
                                desktop_new_project.as_ref(),
                                &media_new_project,
                                target,
                                path,
                            );
                        }
                        PickOutcome::Cancelled => {}
                        PickOutcome::Unavailable => {
                            crate::actions::picker::report_unavailable(
                                &mut on_new_project.borrow_mut(),
                                "folder",
                            );
                        }
                    }
                }
                NewProjectAction::SelectResource(NewProjectResource::UploadFiles) => {
                    let target = on_new_project.borrow().new_project.target;
                    match goble_ui::platform::current::pick(PickRequest::Files {
                        multiple: false,
                    }) {
                        PickOutcome::Picked(paths) => {
                            let Some(file) = paths.into_iter().next() else {
                                return;
                            };
                            let path = std::path::Path::new(&file)
                                .parent()
                                .map(|parent| parent.to_string_lossy().to_string())
                                .filter(|parent| !parent.trim().is_empty())
                                .unwrap_or(file);
                            let mut state = on_new_project.borrow_mut();
                            state.close_new_project_dialog();
                            complete_new_project(
                                &mut state,
                                desktop_new_project.as_ref(),
                                &media_new_project,
                                target,
                                path,
                            );
                        }
                        PickOutcome::Cancelled => {}
                        PickOutcome::Unavailable => {
                            crate::actions::picker::report_unavailable(
                                &mut on_new_project.borrow_mut(),
                                "file",
                            );
                        }
                    }
                }
                other => {
                    let mut state = on_new_project.borrow_mut();
                    match other {
                        NewProjectAction::Open(target) => state.open_new_project_dialog(target),
                        NewProjectAction::Close => state.close_new_project_dialog(),
                        NewProjectAction::SelectTab(tab) => state.new_project.select_tab(tab),
                        NewProjectAction::SelectResource(resource) => {
                            state.show_toast(crate::state::ToastKind::ResourceNotConnected {
                                resource: resource.label().to_string(),
                            });
                        }
                        NewProjectAction::LearnMore => {
                            if let Err(e) = crate::state::open_external_url(
                                "https://goble.dev/docs/remote-resources",
                            ) {
                                log::warn!("Learn more link not opened: {e}");
                            }
                        }
                        NewProjectAction::AddPath => {
                            unreachable!("handled above without holding the state borrow")
                        }
                    }
                }
            }
        })),
        // A workspace row's New-session control: a conversation in that
        // workspace's directory, so its card lands under the workspace's folder
        // group (which is the directory's last segment).
        on_sidebar_workspace_new_session: Rc::new(RefCell::new(
            move |path: String, target: String| {
                let mut state = on_sidebar_workspace_new_session.borrow_mut();
                state.leave_content_pages();
                if target.starts_with("ssh:") {
                    let Some(host) = state.ssh_workspace_host(&target) else {
                        state.show_toast(crate::state::ToastKind::RemoteUnavailable);
                        return;
                    };
                    let _ = &media_sidebar_workspace_new_session;
                    let _ = &desktop_sidebar_workspace_new_session;
                    let label = target
                        .strip_prefix("ssh:")
                        .unwrap_or(&host.name)
                        .to_string();
                    if let Err(error) = state.request_ssh_window(host, label) {
                        log::warn!("{error}");
                    }
                    return;
                }
                create_conversation_space(
                    &mut state,
                    &media_sidebar_workspace_new_session,
                    desktop_sidebar_workspace_new_session.as_ref(),
                    NEW_CONVERSATION_TITLE,
                    None,
                );
                let pane_id = state.active_pane_id;
                state.set_active_pane_path(path.clone());
                if let Some(desktop) = desktop_sidebar_workspace_new_session.as_deref() {
                    if let Some(conversation_id) = state.pane_conversation_id(pane_id) {
                        if let Err(error) = desktop.set_chat_working_dir(&conversation_id, &path) {
                            log::warn!("set_chat_working_dir({conversation_id}) failed: {error}");
                        }
                    }
                    state.refresh_from_desktop(desktop);
                    state.save_panes(desktop);
                }
            },
        )),
        on_sidebar_workspace_rename_start: Rc::new(RefCell::new(
            move |path: String, title: String| {
                on_sidebar_workspace_rename_start
                    .borrow_mut()
                    .begin_workspace_rename(&path, &title);
            },
        )),
        on_sidebar_workspace_rename_draft: Rc::new(RefCell::new(move |draft: String| {
            on_sidebar_workspace_rename_draft
                .borrow_mut()
                .workspace_rename_draft(draft);
        })),
        on_sidebar_workspace_rename_commit: Rc::new(RefCell::new(move || {
            on_sidebar_workspace_rename_commit
                .borrow_mut()
                .commit_workspace_rename(desktop_sidebar_workspace_rename_commit.as_deref());
        })),
        on_sidebar_workspace_rename_cancel: Rc::new(RefCell::new(move || {
            on_sidebar_workspace_rename_cancel
                .borrow_mut()
                .cancel_workspace_rename();
        })),
        // DSH's workspace "Show in Finder": the real platform reveal
        // (`NSWorkspace` on macOS). The workspace's directory is the row's own
        // path — the stored Workspace's, or the folder the section's sessions
        // imply — so a folder group the user never added reveals too.
        on_sidebar_workspace_show_in_finder: Rc::new(RefCell::new(move |path: String| {
            on_sidebar_workspace_show_in_finder
                .borrow_mut()
                .reveal_workspace_in_file_manager(&path);
        })),
        on_sidebar_workspace_delete: Rc::new(RefCell::new(move |path: String| {
            on_sidebar_workspace_delete
                .borrow_mut()
                .delete_workspace(&path, desktop_sidebar_workspace_delete.as_deref());
        })),
        // One menu at a time: opening a workspace row's tray closes the other
        // workspace trays and every session row's tray.
        on_sidebar_workspace_menu: Rc::new(RefCell::new(move |open: Option<String>| {
            on_sidebar_workspace_menu
                .borrow_mut()
                .set_workspace_menu(open.as_deref());
        })),
        on_toast_dismiss: Rc::new(RefCell::new(move || {
            on_toast_dismiss.borrow_mut().dismiss_toast();
        })),
        on_toggle_explorer_dir: Rc::new(RefCell::new(move |path: String| {
            let mut state = on_toggle_explorer_dir.borrow_mut();
            if !state.explorer_expanded.remove(&path) {
                state.explorer_expanded.insert(path);
            }
        })),
        on_toggle_explorer_all: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_explorer_all.borrow_mut();
            if !state.explorer_expanded.is_empty() {
                state.explorer_expanded.clear();
            } else {
                let root = state.active_working_directory();
                state.explorer_expanded = crate::ui::explorer::all_directories(&root);
            }
        })),
        on_explorer_file_click: Rc::new(RefCell::new(move |path: String| {
            on_explorer_file_click.borrow_mut().open_file_side(path);
        })),
        on_open_file_side: Rc::new(RefCell::new(move |path: String| {
            on_open_file_side.borrow_mut().open_file_side(path);
        })),
        on_open_file_from_chat: Rc::new(RefCell::new(move |path: String| {
            on_open_file_from_chat
                .borrow_mut()
                .open_file_from_chat(path);
        })),
        on_reveal_side_folder: Rc::new(RefCell::new(move |path: String| {
            on_reveal_side_folder.borrow_mut().reveal_side_folder(path);
        })),
        on_open_artifact: Rc::new(RefCell::new(move |path: String| {
            on_open_artifact.borrow_mut().open_artifact(path);
        })),
        on_open_skill: Rc::new(RefCell::new(move |name: String| {
            on_open_skill.borrow_mut().open_skill_document(name);
        })),
        on_open_files_tab: Rc::new(RefCell::new(move || {
            on_open_files_tab.borrow_mut().open_files_tab();
        })),
        on_file_spotlight: Rc::new(RefCell::new(
            move |action: crate::ui::file_spotlight::FileSpotlightAction| {
                use crate::ui::file_spotlight::FileSpotlightAction;
                let mut state = on_file_spotlight.borrow_mut();
                match action {
                    FileSpotlightAction::Open => state.open_file_spotlight(),
                    FileSpotlightAction::Close => state.close_file_spotlight(),
                    FileSpotlightAction::Query(query) => state.set_file_spotlight_query(query),
                    FileSpotlightAction::Move(step) => state.move_file_spotlight(step),
                    FileSpotlightAction::Activate(index) => state.activate_file_spotlight(index),
                    FileSpotlightAction::ToggleExpanded => state.toggle_file_spotlight_expanded(),
                }
            },
        )),
        on_toggle_side_file_tree: Rc::new(RefCell::new(move || {
            on_toggle_side_file_tree
                .borrow_mut()
                .toggle_side_file_tree();
        })),
        on_file_find: Rc::new(RefCell::new(
            move |action: crate::ui::file_find::FileFindAction| {
                use crate::ui::file_find::FileFindAction;
                let mut state = on_file_find.borrow_mut();
                match action {
                    FileFindAction::Toggle => state.toggle_file_find(),
                    FileFindAction::Close => state.close_file_find(),
                    FileFindAction::Query(query) => state.set_file_find_query(query),
                    FileFindAction::Focus(focused) => state.set_file_find_focus(focused),
                    FileFindAction::Caret(caret, scroll) => {
                        state.set_file_find_caret(caret, scroll)
                    }
                    FileFindAction::ToggleCase => state.toggle_file_find_case(),
                    FileFindAction::ToggleWholeWord => state.toggle_file_find_whole_word(),
                    FileFindAction::ToggleRegex => state.toggle_file_find_regex(),
                    FileFindAction::Next => state.next_file_find(),
                    FileFindAction::Previous => state.previous_file_find(),
                }
            },
        )),
        on_open_explorer: Rc::new(RefCell::new(move || {
            let mut state = on_open_explorer.borrow_mut();
            open_explorer_pane(&mut state, desktop_explorer.as_ref());
        })),
        // DSH's "Open in floating panel": the file pane opens first (beside the
        // active pane, or as a chip in the file pane already in front), then the
        // active space arranges every leaf as a floating window.
        on_open_file_floating: Rc::new(RefCell::new(move |path: String| {
            let mut state = on_open_file_floating.borrow_mut();
            state.open_file_in_floating(path, desktop_open_file_floating.as_deref());
        })),
        // The docked side of the same choice: the one floated window returns to
        // the layout it was opened over, still in the pane tree.
        on_dock_float: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_dock_float.borrow_mut();
            state.dock_floating_pane(pane_id, desktop_dock_float.as_deref());
        })),
        on_global_search_change: Rc::new(RefCell::new(move |value: String| {
            let mut state = on_global_search_change.borrow_mut();
            state.global_search_query = value;
            run_global_search(&mut state);
        })),
        on_global_search_focus_change: Rc::new(RefCell::new(move |focused: bool| {
            on_global_search_focus_change
                .borrow_mut()
                .global_search_focused = focused;
        })),
        on_workspace_click: Rc::new(RefCell::new(move |index: usize| {
            let mut state = on_workspace_click.borrow_mut();
            state.leave_content_pages();
            if index >= state.spaces.len() {
                return;
            }
            // The press this release ends is what the gesture is counted from
            // (see `on_space_press`), not the time of the release: `count` names
            // the tab too, so clicking two different tabs quickly is not a
            // double click, and a press held long does not eat the window.
            let count = state
                .space_press_run
                .borrow()
                .filter(|run| run.index == index)
                .map(|run| run.count)
                .unwrap_or(1);
            if count == 2 {
                state.begin_space_rename(index);
                return;
            }
            // A single click selects the clicked workspace (Warp-style chip row).
            if state.active_space != index {
                state.active_space = index;
                state.spaces[index].recompute_layout();
                state.active_pane_id = state.spaces[index].root.first_leaf_id();
                state.workspace_routing = None;
                adopt_space_medium(&mut state, &media_workspace_click, index);
                state.sync_active_view();
                if let Some(desktop) = &desktop_workspace_click {
                    state.refresh_messages(desktop);
                    state.save_panes(desktop);
                }
                adopt_space_routing(&mut state, index);
            }
        })),
        // The menu a right click on a tab opens: hung from the point the click
        // landed on, which is where the bar paints it.
        on_space_menu: Rc::new(RefCell::new(move |index: usize, at: Vector2F| {
            let state = on_space_menu.borrow_mut();
            if index >= state.spaces.len() {
                return;
            }
            // A second right click on the tab the menu is already open on closes
            // it again, the way warp-new's toggle does.
            let open_here = state
                .space_menu
                .borrow()
                .map(|menu| menu.index == index)
                .unwrap_or(false);
            if open_here {
                *state.space_menu.borrow_mut() = None;
                return;
            }
            *state.space_menu.borrow_mut() = Some(SpaceMenu { index, at });
        })),
        // The menu closed itself: a press landed outside the panel, so the tab
        // it belongs to is dropped here — otherwise the next frame would build
        // the same menu open again.
        on_space_menu_close: Rc::new(RefCell::new(move || {
            let state = on_space_menu_close.borrow();
            *state.space_menu.borrow_mut() = None;
        })),
        on_space_menu_action: Rc::new(RefCell::new(move |index: usize, action: TabMenuAction| {
            let mut state = on_space_menu_action.borrow_mut();
            // Choosing a row closes the menu whether or not the row does
            // anything, which is what a menu does.
            *state.space_menu.borrow_mut() = None;
            if index >= state.spaces.len() {
                return;
            }
            match action {
                TabMenuAction::Rename => state.begin_space_rename(index),
                // The typed name is given up, which is the whole of it: the
                // label is derived from what the tab holds again the next time
                // the tree is rebuilt (`refresh_space_labels` runs before every
                // frame's snapshot), so a terminal tab reads its directory once
                // more and an agent tab its conversation's subject.
                TabMenuAction::ResetName => {
                    state.spaces[index].named = false;
                    if let Some(desktop) = &desktop_space_menu_action {
                        state.save_panes(desktop);
                    }
                }
                TabMenuAction::MoveLeft => {
                    if index > 0 {
                        state.reorder_space(index, index - 1);
                        if let Some(desktop) = &desktop_space_menu_action {
                            state.save_panes(desktop);
                        }
                    }
                }
                TabMenuAction::Close => {
                    let closed =
                        close_space_at(&mut state, index, desktop_space_menu_action.as_deref());
                    release_conversations_on_close(
                        desktop_space_menu_action.as_ref(),
                        closed,
                    );
                }
                // Every other tab goes, from the far end inwards, so the index
                // of the tab being kept never shifts under the removals.
                TabMenuAction::CloseOthers => {
                    let mut closed = Vec::new();
                    for other in (index + 1..state.spaces.len()).rev() {
                        closed.extend(close_space_at(
                            &mut state,
                            other,
                            desktop_space_menu_action.as_deref(),
                        ));
                    }
                    for other in (0..index).rev() {
                        closed.extend(close_space_at(
                            &mut state,
                            other,
                            desktop_space_menu_action.as_deref(),
                        ));
                    }
                    // What is left is the tab the menu was opened on, and it is
                    // the one on screen.
                    if let Some(desktop) = &desktop_space_menu_action {
                        state.save_panes(desktop);
                    }
                    release_conversations_on_close(
                        desktop_space_menu_action.as_ref(),
                        closed,
                    );
                }
                TabMenuAction::SetColor(color) => {
                    state.spaces[index].color = color;
                    if let Some(desktop) = &desktop_space_menu_action {
                        state.save_panes(desktop);
                    }
                }
            }
        })),
        on_space_rename_change: Rc::new(RefCell::new(move |value: String| {
            on_space_rename_change.borrow_mut().space_rename_draft = value;
        })),
        on_space_rename_focus: Rc::new(RefCell::new(move |focused: bool| {
            let mut state = on_space_rename_focus.borrow_mut();
            state.space_rename_focused = focused;
            // Blur commits the rename (Enter commits via `on_space_rename_commit`).
            if !focused && state.space_rename_editing {
                let draft = state.space_rename_draft.clone();
                state.rename_active_space(draft, desktop_space_rename_focus.as_deref());
                state.space_rename_editing = false;
            }
        })),
        on_space_rename_commit: Rc::new(RefCell::new(move || {
            let mut state = on_space_rename_commit.borrow_mut();
            let draft = state.space_rename_draft.clone();
            state.rename_active_space(draft, desktop_space_rename_commit.as_deref());
            state.space_rename_editing = false;
            state.space_rename_focused = false;
        })),
        on_space_rename_cancel: Rc::new(RefCell::new(move || {
            let mut state = on_space_rename_cancel.borrow_mut();
            state.space_rename_editing = false;
            state.space_rename_focused = false;
            state.space_rename_draft.clear();
        })),
        // Settings is an overlay now, not a pane: opening it reads the files
        // again (they stay the source of truth) and floats the sheet over the
        // workspace without taking a tab.
    }
}
