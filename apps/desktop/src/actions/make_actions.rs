use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::agent::Trigger;
use goble_core::worker::WorkerId;
use goble_core::workflow::WorkflowId;
use goble_desktop_service::DesktopState;
use goble_terminal::blocks::BlockView;
use goble_ui::elements::{resolve_content_width, LaneEdge};
use goble_ui::geometry::Vector2F;
use goble_ui::platform::WindowControl;
use goble_ui::theme::ThemePreset;
use goble_ui::{ChatMessage, ChatRole};

use super::pane_ops::{
    close_space_at, ensure_pane_hover, open_diff_pane, open_explorer_pane, open_file_pane,
    open_pane_harness, open_ssh_host_pane, reconnect_ssh_host, split_active_pane,
};
use super::prompt::{
    run_terminal_command, send_agent_prompt, send_agent_prompt_with_attachments,
    send_sub_agent_prompt,
};
use crate::media::MediaState;
use crate::state::{
    default_pane_path, home_workspace_path, routing_to_str, DiffGitResult, InboxKind,
    SideTabAction, SideTabKind, SpaceMenu, SpacePressRun, UiState, MULTI_CLICK_INTERVAL_MS,
    NEW_CONVERSATION_TITLE,
};
use crate::terminal::{classify_input, InputClass};
use crate::ui::color_picker::ColorTarget;
use crate::ui::pickers::{change_directory_command, checkout_branch_command};
use crate::ui::{
    AgentDashboardAction, AppTab, ArchivedFilter, CronEntry, DiffPanelAction, FileMenuAction,
    FloatingDrag, FloatingDragMode, LayoutKind, NavDir, NewProjectAction, NewProjectResource,
    NewProjectTarget, OnboardingAction, Pane, PaneKind, SettingsCategory, SideChatAction,
    SidebarView, Space, SplitDir, TabMenuAction, UiActions, WorkspaceRouting,
};

/// Answer the question the pane's turn is suspended on, resuming it through the
/// harness. The pane reports Working until the turn's next event lands, so the
/// panel clears the moment the answer is on its way. Returns false when the pane
/// has no question to answer.
fn answer_pending_ask(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    pane_id: u64,
    response: &str,
    credential: Option<(String, String)>,
) -> bool {
    if !state
        .pane_runtime
        .get(&pane_id)
        .is_some_and(|rt| rt.pending_ask.is_some())
    {
        return false;
    }
    let model = if state.selected_model.trim().is_empty() {
        state.settings_llm_model.clone()
    } else {
        state.selected_model.clone()
    };
    let Some((desktop, chat_id)) =
        desktop.and_then(|desktop| state.pane_conversation_id(pane_id).map(|id| (desktop, id)))
    else {
        // No runtime to resume: the question goes with the turn it belonged to.
        if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
            rt.pending_ask = None;
        }
        state.pending_ask = None;
        return true;
    };
    match desktop.resume_chat_turn(
        &chat_id,
        response,
        credential,
        &state.settings_llm_provider,
        &model,
    ) {
        Ok(_) => {
            if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                rt.busy = true;
                rt.pending_ask = None;
                rt.agent_state = crate::state::PaneAgentState::Working;
            }
            state.agent_busy = true;
            state.pending_ask = None;
            state.settle_inbox_prompts(pane_id, &chat_id, &[InboxKind::Question]);
        }
        Err(e) => log::warn!("resume_chat_turn failed: {e}"),
    }
    state.refresh_messages(desktop);
    true
}

/// Submit the prompt a running turn has queued, right now.
///
/// This is the second Enter on a composer whose first Enter queued a message.
/// A turn that is only busy is cancelled and the prompt starts fresh; a turn
/// suspended on a command approval is settled with a rejection first, and the
/// queued prompt goes out when that turn's `finished` event lands — starting a
/// second turn over the suspended one would race the harness session.
fn flush_queued_prompt(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
) {
    let pane_id = state.active_pane_id;
    let model = if state.selected_model.trim().is_empty() {
        state.settings_llm_model.clone()
    } else {
        state.selected_model.clone()
    };
    // Nothing can run without a runtime and a conversation, so the prompt is
    // only taken once both are known: an empty submit must not eat the queue.
    let Some(desktop) = desktop else {
        return;
    };
    let Some(chat_id) = state.pane_conversation_id(pane_id) else {
        return;
    };
    let Some(prompt) = state
        .pane_runtime
        .get_mut(&pane_id)
        .and_then(|rt| rt.queued_prompt.take())
    else {
        return;
    };
    state.queued_prompt = None;

    // A question the turn is suspended on is answered by the queued prompt: the
    // user is responding to the panel, not starting a second turn over it.
    if answer_pending_ask(state, Some(desktop), pane_id, &prompt, None) {
        return;
    }

    // A command the harness is suspended on has no running future to cancel:
    // reject it, which resumes the turn, and let the finish event submit the
    // prompt through the queue.
    let pending = state
        .pane_runtime
        .get(&pane_id)
        .and_then(|rt| rt.pending_command.clone());
    if let Some(proposal) = pending {
        let decision =
            goble_core::harness::CommandDecision::Reject("superseded by a new message".to_string());
        crate::telemetry::approval_superseded();
        match desktop.resume_command_chat_turn(&chat_id, decision) {
            Ok(_) => {
                state.resume_command_decision(pane_id, &proposal.id);
                state.agent_busy = true;
                if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                    rt.queued_prompt = Some(prompt.clone());
                }
                state.queued_prompt = Some(prompt);
            }
            Err(e) => {
                log::warn!("resume_command_chat_turn (send now) failed: {e}");
            }
        }
        state.refresh_messages(desktop);
        return;
    }

    let _ = desktop.cancel_chat_turn(&chat_id);
    let (medium_id, project_id, session_id) = {
        let media = media.borrow();
        let session_id = if media.selected_session_id().is_empty() {
            chat_id.clone()
        } else {
            media.selected_session_id().to_string()
        };
        (
            media.selected_medium_id().to_string(),
            media.selected_project_id().to_string(),
            session_id,
        )
    };
    let pane_session = state.pane_session(pane_id, &chat_id);
    if let Err(e) = crate::runtime::run_turn(
        desktop,
        &chat_id,
        &prompt,
        &state.settings_llm_provider,
        &model,
        state.workspace_routing,
        &medium_id,
        &project_id,
        &session_id,
        &state.composer_path,
        Some(state.selected_harness.as_str()),
        pane_session,
        state.pane_controls(pane_id).approval_mode.harness_mode(),
    ) {
        log::warn!("run_chat_turn (queued) failed: {e}");
    } else {
        // A prompt submitted from the queue names the conversation the same way
        // a typed one does: only a conversation still under the placeholder is
        // named (and only that one asks the model for a subject), so a queued
        // second prompt leaves the first one's subject alone.
        if state.name_conversation_from_prompt(&chat_id, &prompt, desktop) {
            crate::state::spawn_title_generation(
                desktop,
                &chat_id,
                &prompt,
                &state.settings_llm_provider,
                &model,
            );
        }
        state.begin_turn(pane_id);
        state.agent_busy = true;
    }
    state.refresh_messages(desktop);
}

/// Ship the worker a cloud-agent tab runs on. The deploy is a provider call,
/// so it runs on the tokio runtime the UI thread already entered; its outcome
/// reaches the UI as the `remote:deploy` event the service emits.
fn spawn_remote_deploy(desktop: Arc<DesktopState>, agent: String, project: Option<String>) {
    tokio::spawn(async move {
        match desktop
            .deploy_remote_agent(project.as_deref(), &agent)
            .await
        {
            Ok(sandbox) => log::info!(
                "remote agent `{agent}` deployed into {} · {}",
                sandbox.provider,
                sandbox.sandbox_name
            ),
            Err(error) => log::warn!("remote agent `{agent}` failed to deploy: {error}"),
        }
    });
}

/// The body a "New cron" starts from: one phase and one agent call, so the row
/// it creates is runnable immediately instead of being an empty definition.
const NEW_CRON_SCRIPT: &str = r#"let meta = #{
    name: "New scheduled task",
    description: "Created from the crons drawer",
    phases: [#{ title: "Run" }]
};

phase("Run");
let result = agent("Carry out this scheduled task and report what you did.");
complete(#{ output: result.output });
"#;

pub fn make_actions(
    state: Rc<RefCell<UiState>>,
    desktop: Option<Arc<DesktopState>>,
    media: Rc<RefCell<MediaState>>,
    window_control: WindowControl,
    ui_zoom: Rc<RefCell<f32>>,
) -> UiActions {
    let on_search_change = Rc::clone(&state);
    let on_search_focus_change = Rc::clone(&state);
    let on_create_change = Rc::clone(&state);
    let on_create_focus_change = Rc::clone(&state);
    let on_create_submit = Rc::clone(&state);
    let on_toggle_sidebar = Rc::clone(&state);
    let desktop_toggle_sidebar = desktop.clone();
    let on_diff_panel = Rc::clone(&state);
    let desktop_diff_panel = desktop.clone();
    let on_file_menu = Rc::clone(&state);
    let on_file_menu_action = Rc::clone(&state);
    let on_file_menu_close = Rc::clone(&state);
    let on_media_preview = Rc::clone(&state);
    let media_preview_window = window_control.clone();
    let desktop_file_menu = desktop.clone();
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
    let on_open_files_tab = Rc::clone(&state);
    let on_file_spotlight = Rc::clone(&state);
    let on_toggle_side_file_tree = Rc::clone(&state);
    let on_toggle_markdown_preview = Rc::clone(&state);
    let on_file_find = Rc::clone(&state);
    let on_open_explorer = Rc::clone(&state);
    let desktop_explorer = desktop.clone();
    let on_open_file_floating = Rc::clone(&state);
    let desktop_open_file_floating = desktop.clone();
    let on_dock_float = Rc::clone(&state);
    let desktop_dock_float = desktop.clone();
    // The review pane's own view choices are app-owned cells shared with the
    // UI; clone the handle once, before any action closure borrows the state.
    let review_views = {
        let state = state.borrow();
        Rc::clone(&state.diff_reviews)
    };
    let on_global_search_change = Rc::clone(&state);
    let on_global_search_focus_change = Rc::clone(&state);
    let on_workspace_click = Rc::clone(&state);
    let on_space_rename_change = Rc::clone(&state);
    let on_space_rename_focus = Rc::clone(&state);
    let on_space_rename_commit = Rc::clone(&state);
    let on_space_rename_cancel = Rc::clone(&state);
    let desktop_space_rename_focus = desktop.clone();
    let desktop_space_rename_commit = desktop.clone();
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
    let on_run_shell_command = Rc::clone(&state);
    let desktop_run_shell = desktop.clone();
    let on_cmd_enter = Rc::clone(&state);
    let on_send_to_cloud = Rc::clone(&state);
    let on_attach = Rc::clone(&state);
    let on_voice = Rc::clone(&state);
    let on_model_select = Rc::clone(&state);
    let on_select_harness_state = Rc::clone(&state);
    let desktop_select_harness = desktop.clone();
    let on_select_dir = Rc::clone(&state);
    let desktop_select_dir = desktop.clone();
    let on_select_medium = Rc::clone(&media);
    let on_create_medium = Rc::clone(&media);
    let create_medium_new_project = Rc::clone(&on_create_medium);
    let on_select_branch = Rc::clone(&state);
    let desktop_select_branch = desktop.clone();
    let on_stop = Rc::clone(&state);
    let on_open_sub_agent = Rc::clone(&state);
    let on_stop_sub_agent = Rc::clone(&state);
    let on_stop_running_work = Rc::clone(&state);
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
    let on_show_pane_terminal = Rc::clone(&state);
    let on_toggle_terminal_dock = Rc::clone(&state);
    let on_terminal_dock_height = Rc::clone(&state);
    let on_open_agent_view = Rc::clone(&state);
    let on_send_queued = Rc::clone(&state);
    let on_dismiss_queued = Rc::clone(&state);
    let on_dismiss_side_insert = Rc::clone(&state);
    let on_settings = Rc::clone(&state);
    let on_close_settings_overlay = Rc::clone(&state);
    let on_toggle_side_panel_maximized = Rc::clone(&state);
    let on_side_tab = Rc::clone(&state);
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
    let on_settings_category = Rc::clone(&state);
    let on_settings_category_step = Rc::clone(&state);
    let on_settings_focus_move = Rc::clone(&state);
    let on_settings_focus_into_pane = Rc::clone(&state);
    let on_settings_focus_out_of_pane = Rc::clone(&state);
    let on_settings_activate = Rc::clone(&state);
    let on_settings_commit_field = Rc::clone(&state);
    let on_settings_cancel_field = Rc::clone(&state);
    let on_environment_group_draft_change = Rc::clone(&state);
    let on_environment_create_group = Rc::clone(&state);
    let on_environment_open_group = Rc::clone(&state);
    let on_environment_delete_group = Rc::clone(&state);
    let on_environment_secret_name_change = Rc::clone(&state);
    let on_environment_secret_value_change = Rc::clone(&state);
    let on_environment_save_secret = Rc::clone(&state);
    let on_environment_edit_secret = Rc::clone(&state);
    let on_environment_delete_secret = Rc::clone(&state);
    // The handle the Settings -> Environment rows persist through. One clone
    // per closure: several callbacks need it at once.
    let desktop_environment_create = desktop.clone();
    let desktop_environment_delete = desktop.clone();
    let desktop_environment_save = desktop.clone();
    let desktop_environment_secret_delete = desktop.clone();
    let on_set_theme_target = Rc::clone(&state);
    let on_toggle_invert_scroll = Rc::clone(&state);
    let on_set_scroll_speed = Rc::clone(&state);
    let on_set_font_size = Rc::clone(&state);
    let on_reload_model_config = Rc::clone(&state);
    let on_reload_remote_agents = Rc::clone(&state);
    let on_setup_remote_with_agent = Rc::clone(&state);
    let desktop_setup_remote_with_agent = desktop.clone();
    let media_setup_remote_with_agent = Rc::clone(&media);
    let on_setup_hub_with_agent = Rc::clone(&state);
    let desktop_setup_hub_with_agent = desktop.clone();
    let media_setup_hub_with_agent = Rc::clone(&media);
    let on_reload_ssh_hosts = Rc::clone(&state);
    let on_projects = Rc::clone(&state);
    let on_workflows = Rc::clone(&state);
    let on_executions = Rc::clone(&state);
    let on_timeline = Rc::clone(&state);
    let on_costs = Rc::clone(&state);
    let on_mcps = Rc::clone(&state);
    let on_open_crons = Rc::clone(&state);
    let on_close_crons = Rc::clone(&state);
    let on_toggle_workflow_view = Rc::clone(&state);
    let on_toggle_shortcuts_help = Rc::clone(&state);
    let on_close_shortcuts_help = Rc::clone(&state);
    let on_shortcuts_help_type = Rc::clone(&state);
    let on_shortcuts_help_backspace = Rc::clone(&state);
    let on_shortcuts_help_clear_filter = Rc::clone(&state);
    let on_shortcuts_help_escape = Rc::clone(&state);
    let on_shortcuts_help_move = Rc::clone(&state);
    let on_toggle_right_sidebar = Rc::clone(&state);
    let on_toggle_fullscreen = Rc::clone(&state);
    let on_toggle_pane_maximized = Rc::clone(&state);
    let on_clear_transcript = Rc::clone(&state);
    let on_cron_create = Rc::clone(&state);
    let on_cron_delete = Rc::clone(&state);
    let on_cron_trigger = Rc::clone(&state);
    let on_cron_toggle = Rc::clone(&state);
    let on_toggle_automations = Rc::clone(&state);
    let on_toggle_customizations = Rc::clone(&state);
    let desktop_cron_toggle = desktop.clone();
    let on_sidebar_drag_start = Rc::clone(&state);
    let on_sidebar_drag_move = Rc::clone(&state);
    let on_sidebar_drag_end = Rc::clone(&state);
    let on_side_split_drag_start = Rc::clone(&state);
    let on_side_split_drag_move = Rc::clone(&state);
    let on_side_split_drag_end = Rc::clone(&state);
    let on_content_lane_drag_start = Rc::clone(&state);
    let on_content_lane_drag_move = Rc::clone(&state);
    let on_content_lane_drag_end = Rc::clone(&state);
    let on_split_right = Rc::clone(&state);
    let on_split_down = Rc::clone(&state);
    let on_cycle_layout = Rc::clone(&state);
    let on_float_start = Rc::clone(&state);
    let on_float_rect = Rc::clone(&state);
    let on_float_rect_end = Rc::clone(&state);
    let on_float_minimize = Rc::clone(&state);
    let on_float_restore = Rc::clone(&state);
    let on_open_ssh_host_picker = Rc::clone(&state);
    let on_open_ssh_target = Rc::clone(&state);
    let on_close_ssh_target = Rc::clone(&state);
    let on_ssh_target_change = Rc::clone(&state);
    let on_ssh_target_focus = Rc::clone(&state);
    let on_ssh_choose_config = Rc::clone(&state);
    let on_ssh_target_connect = Rc::clone(&state);
    let on_ssh_pick_config_host = Rc::clone(&state);
    let on_close_ssh_host_picker = Rc::clone(&state);
    let on_ssh_host_move = Rc::clone(&state);
    let on_ssh_host_pick = Rc::clone(&state);
    let on_ssh_reconnect = Rc::clone(&state);
    let on_ssh_reconnect_dismiss = Rc::clone(&state);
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
    let on_space_menu = Rc::clone(&state);
    let on_space_menu_close = Rc::clone(&state);
    let on_space_menu_action = Rc::clone(&state);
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
    let on_settings_back = Rc::clone(&state);
    let on_settings_navigate = Rc::clone(&state);
    let on_toggle_dark_mode = Rc::clone(&state);
    let on_set_theme_primary = Rc::clone(&state);
    let on_set_theme_secondary = Rc::clone(&state);
    let on_set_theme_accent = Rc::clone(&state);
    let on_set_theme_bg = Rc::clone(&state);
    let on_set_theme_surface = Rc::clone(&state);
    let on_set_theme_preset = Rc::clone(&state);
    let on_reset_theme_colors = Rc::clone(&state);
    let on_save_profile = Rc::clone(&state);
    let on_profile_name_change = Rc::clone(&state);
    let on_default_model_state = Rc::clone(&state);
    let on_toggle_telemetry_state = Rc::clone(&state);
    let on_onboarding_state = Rc::clone(&state);
    let on_save_llm = Rc::clone(&state);
    let on_add_worker = Rc::clone(&state);
    let on_remove_worker = Rc::clone(&state);
    let on_vault_unlock = Rc::clone(&state);
    let on_create_cluster = Rc::clone(&state);
    let on_unlock_cluster = Rc::clone(&state);
    let on_add_authorized_key = Rc::clone(&state);
    let on_remove_authorized_key = Rc::clone(&state);
    let on_open_url = Rc::clone(&state);
    let on_new_project = Rc::clone(&state);
    let desktop_new_project = desktop.clone();
    let media_new_project = Rc::clone(&media);
    let on_config_llm_key = Rc::clone(&state);
    let on_open_config_file = Rc::clone(&state);
    let on_open_models_settings = Rc::clone(&state);
    let on_choose_workspace = Rc::clone(&state);
    let on_open_remote_settings = Rc::clone(&state);
    let on_close_llm_dialog = Rc::clone(&state);
    let on_dismiss_llm_key_banner = Rc::clone(&state);
    let on_dismiss_workspace_choice = Rc::clone(&state);
    let on_dismiss_onboarding_tip = Rc::clone(&state);
    let on_toggle_command_palette = Rc::clone(&state);
    let on_close_command_palette = Rc::clone(&state);
    let on_command_palette_change = Rc::clone(&state);
    let on_command_palette_move = Rc::clone(&state);

    let desktop_create = desktop.clone();
    let desktop_select = desktop.clone();
    let desktop_send = desktop.clone();
    let desktop_side_chat = desktop.clone();
    let desktop_side_tab = desktop.clone();
    let desktop_side_split_end = desktop.clone();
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
    let desktop_vim = desktop.clone();
    let desktop_auto_save = desktop.clone();
    let desktop_default_model = desktop.clone();
    let desktop_onboarding = desktop.clone();
    let desktop_commit_settings_field = desktop.clone();
    let desktop_fork = desktop.clone();
    let desktop_set_harness = desktop.clone();
    let desktop_show_terminal = desktop.clone();
    let desktop_send_queued = desktop.clone();
    let desktop_cron_create = desktop.clone();
    let desktop_cron_delete = desktop.clone();
    let desktop_cron_trigger = desktop.clone();
    let desktop_save_llm = desktop.clone();
    let desktop_dark_mode = desktop.clone();
    let desktop_theme_primary = desktop.clone();
    let desktop_theme_secondary = desktop.clone();
    let desktop_theme_accent = desktop.clone();
    let desktop_theme_bg = desktop.clone();
    let desktop_theme_surface = desktop.clone();
    let desktop_theme_preset = desktop.clone();
    let desktop_reset_theme = desktop.clone();
    let desktop_reload_model = desktop.clone();
    let desktop_reload_remote_agents = desktop.clone();
    let ui_zoom_font = ui_zoom.clone();
    let desktop_add_worker = desktop.clone();
    let desktop_remove_worker = desktop.clone();
    let desktop_unlock_vault = desktop.clone();
    let desktop_create_cluster = desktop.clone();
    let desktop_unlock_cluster = desktop.clone();
    let desktop_choose_workspace = desktop.clone();
    let desktop_open_remote_settings = desktop.clone();
    let desktop_dismiss_key = desktop.clone();
    let desktop_dismiss_workspace = desktop.clone();
    let desktop_split_right = desktop.clone();
    let desktop_split_down = desktop.clone();
    let desktop_cycle_layout = desktop.clone();
    let desktop_float_rect_end = desktop.clone();
    let desktop_float_minimize = desktop.clone();
    let desktop_float_restore = desktop.clone();
    let desktop_ssh_host = desktop.clone();
    let desktop_ssh_target = desktop.clone();
    let desktop_ssh_reconnect = desktop.clone();
    let desktop_file_view = desktop.clone();
    let desktop_open_config = desktop.clone();
    // Opening `~/.goble/config.toml` is both a `UiActions` field and a settings
    // row, so it is built once and shared: the button, `Enter` and the notice
    // band all run this closure.
    let action_open_config_file: Rc<RefCell<dyn FnMut()>> = {
        let state = Rc::clone(&on_open_config_file);
        let desktop = desktop_open_config.clone();
        Rc::new(RefCell::new(move || {
            // The API keys and the models live in the home's `config.toml`, so
            // the notice band opens that file in a pane beside the pane that
            // noticed the missing key. The home is the one the app itself
            // reads: `GobleHome::locate()`, the same path `DesktopState` loads
            // at startup and the model dialog saves to.
            let Ok(home) = goble_core::app_home::GobleHome::locate() else {
                log::warn!("cannot locate the Goble home to open config.toml");
                return;
            };
            let mut state = state.borrow_mut();
            open_file_pane(
                &mut state,
                home.config_path().to_string_lossy().to_string(),
                desktop.as_ref(),
            );
        }))
    };
    // One chip in a file pane's topbar shows the file it names. The pane keeps
    // every file it opened, so this only moves the one it shows; the buffers
    // are keyed by file, so an unsaved edit on the one left behind survives.
    let on_file_chip_select = Rc::clone(&state);
    let desktop_file_chip = desktop.clone();
    let action_file_chip_select: Rc<RefCell<dyn FnMut(u64, String)>> = {
        let state = Rc::clone(&on_file_chip_select);
        let desktop = desktop_file_chip.clone();
        Rc::new(RefCell::new(move |pane_id: u64, path: String| {
            let mut state = state.borrow_mut();
            if state.show_file_in_pane(pane_id, path) {
                state.focus_pane(pane_id);
                state.sync_active_view();
                if let Some(desktop) = desktop.as_deref() {
                    state.save_panes(desktop);
                }
            }
        }))
    };
    // The chip's own "x" closes that one file. A dirty buffer asks first, and
    // the pane stays as long as it holds another file.
    let on_file_chip_close = Rc::clone(&state);
    let desktop_file_chip_close = desktop.clone();
    let action_file_chip_close: Rc<RefCell<dyn FnMut(u64, String)>> = {
        let state = Rc::clone(&on_file_chip_close);
        let desktop = desktop_file_chip_close.clone();
        Rc::new(RefCell::new(move |pane_id: u64, path: String| {
            state
                .borrow_mut()
                .request_close_file(pane_id, path, desktop.as_deref());
        }))
    };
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
    let desktop_workspace_click = desktop.clone();
    let desktop_space_menu_action = desktop.clone();
    let desktop_pane_activate = desktop.clone();
    let desktop_pane_navigate = desktop.clone();
    let desktop_pane_drag = desktop.clone();
    let desktop_pane_drop = desktop.clone();
    let desktop_agent_delete = desktop.clone();
    let media_send = Rc::clone(&media);
    let media_side_chat = Rc::clone(&media);
    let media_cmd_enter = Rc::clone(&media);
    let media_send_to_cloud = Rc::clone(&media);
    let media_send_queued = Rc::clone(&media);
    let media_split_right = Rc::clone(&media);
    let media_split_down = Rc::clone(&media);
    let media_ssh_host = Rc::clone(&media);
    let media_ssh_target = Rc::clone(&media);
    let media_new_terminal = Rc::clone(&media);
    let media_term_cmd = Rc::clone(&media);
    let media_add_space = Rc::clone(&media);
    let media_add_space_with_medium = Rc::clone(&media);
    let media_add_agent = Rc::clone(&media);
    let media_new_cloud_agent = Rc::clone(&media);
    let media_select_space = Rc::clone(&media);
    let media_switch_space = Rc::clone(&media);
    let media_close_space = Rc::clone(&media);
    let media_workspace_click = Rc::clone(&media);

    // The settings overlay runs these through `with_settings_key_activation`
    // as well as from the controls themselves, so the behaviour that already
    // lives in an action is created once and shared by both paths.
    let action_toggle_dark_mode: Rc<RefCell<dyn FnMut(bool)>> =
        Rc::new(RefCell::new(move |enabled: bool| {
            on_toggle_dark_mode.borrow_mut().settings_dark_mode = enabled;
            if let Some(desktop) = &desktop_dark_mode {
                let mut config = desktop.config();
                config.theme.dark = enabled;
                if let Err(e) = desktop.save_config(&config) {
                    log::warn!("save_config (theme) failed: {e}");
                }
            }
        }));
    let action_set_theme_target: Rc<RefCell<dyn FnMut(ColorTarget)>> =
        Rc::new(RefCell::new(move |target: ColorTarget| {
            on_set_theme_target.borrow_mut().theme_color_target = target;
        }));
    // A preset (or the Default row) is the whole palette, so picking one drops
    // the five channel overrides as well: the page then shows the theme exactly
    // as it is defined. The wheel still refines it afterwards.
    let action_set_theme_preset: Rc<RefCell<dyn FnMut(Option<ThemePreset>)>> =
        Rc::new(RefCell::new(move |preset: Option<ThemePreset>| {
            let key = preset.map(|preset| preset.key().to_string());
            {
                let mut state = on_set_theme_preset.borrow_mut();
                state.theme_preset = key.clone();
                state.theme_primary = None;
                state.theme_secondary = None;
                state.theme_accent = None;
                state.theme_bg = None;
                state.theme_surface = None;
            }
            if let Some(desktop) = &desktop_theme_preset {
                let mut config = desktop.config();
                config.theme.preset = key;
                config.theme.primary = None;
                config.theme.secondary = None;
                config.theme.accent = None;
                config.theme.bg = None;
                config.theme.surface = None;
                if let Err(e) = desktop.save_config(&config) {
                    log::warn!("save_config (theme) failed: {e}");
                }
            }
        }));
    // The Themes stepper walks Default and the presets in order, wrapping at
    // both ends. Every step goes through the preset action, so it persists and
    // drops the overrides exactly as picking a base does.
    // Remote agents are read by the same config reader the models use: reload
    // the file into the desktop state, then copy its `[remote_agents.*]` map
    // into the page's rows. The state's own pinned path wins, so a test or a
    // tool that names a file is read instead of the user's home.
    // Setting Remote or the hub up is a conversation: the page opens an agent
    // pane whose first message is the brief, built from the config the app has
    // loaded. The agent asks for what is missing and writes the answers through
    // `goble-cli setup`, so the file keeps its header and the sections it does
    // not own.
    let action_setup_remote_with_agent: Rc<RefCell<dyn FnMut()>> =
        Rc::new(RefCell::new(move || {
            let mut state = on_setup_remote_with_agent.borrow_mut();
            open_setup_conversation(
                &mut state,
                desktop_setup_remote_with_agent.as_ref(),
                &media_setup_remote_with_agent,
                goble_core::config::SetupTarget::Remote,
            );
        }));
    let action_setup_hub_with_agent: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
        let mut state = on_setup_hub_with_agent.borrow_mut();
        open_setup_conversation(
            &mut state,
            desktop_setup_hub_with_agent.as_ref(),
            &media_setup_hub_with_agent,
            goble_core::config::SetupTarget::Hub,
        );
    }));
    // Remote is configured on the Settings page it belongs to. Every chooser
    // that names it before anything is configured opens that page with the
    // keyboard on the form, so there is one place to configure and one shape
    // to learn.
    let action_open_remote_settings: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
        on_open_remote_settings
            .borrow_mut()
            .open_remote_settings_tab(desktop_open_remote_settings.as_deref());
    }));
    // `~/.ssh` is read by the state (which owns the Connections page's cache),
    // so the row and `Enter` on it take one path.
    // Updates: both buttons go through the state, which owns the checker, so
    // the page and the banner share one path.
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
            {
                let controls = state.pane_controls_mut(pane_id);
                controls.model = model.clone();
                *controls.model_menu_open.borrow_mut() = false;
                // The model tray closes with the pick: the chip shows the new
                // model, and the next open starts on the root menu.
            }
            if pane_id == state.active_pane_id {
                state.selected_model = model;
                *state.model_menu_open.borrow_mut() = false;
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
    let action_choose_workspace: Rc<RefCell<dyn FnMut(WorkspaceRouting)>> =
        Rc::new(RefCell::new(move |routing: WorkspaceRouting| {
            let mut state = on_choose_workspace.borrow_mut();
            // Remote with nowhere to run asks for the configuration first: a
            // pane opened now could only report "no paired worker".
            if routing == WorkspaceRouting::Remote && !state.remote_configured() {
                state.open_remote_settings_tab(desktop_choose_workspace.as_deref());
                return;
            }
            state.workspace_routing = Some(routing);
            state.show_workspace_choice = false;
            state.show_llm_key_banner = false;
            // Persist the decision on the selected conversation so it survives
            // restarts and is tracked per-conversation.
            if let Some(desktop) = &desktop_choose_workspace {
                if let Some(chat_id) = state.selected_id.clone() {
                    if let Err(e) =
                        desktop.set_chat_workspace_routing(&chat_id, Some(routing_to_str(routing)))
                    {
                        log::warn!("set_chat_workspace_routing failed: {e}");
                    }
                }
            }
            // The first-run flow is complete: show a short getting-started tip
            // over the conversation and mark the run as done so a returning
            // run skips the onboarding overlays entirely.
            state.show_onboarding_tip = true;
            state.onboarding_done = true;
            crate::telemetry::onboarding_completed();
            if let Some(desktop) = &desktop_choose_workspace {
                if let Err(e) = desktop.set_onboarding_done() {
                    log::warn!("set_onboarding_done failed: {e}");
                }
            }
            // Returning to chat lets the conversation continue in the chosen
            // workspace.
            state.current_tab = AppTab::Chat;
        }));
    // First-run onboarding: the three answers and the step buttons. Finishing
    // writes the same store keys the Profile page edits.
    let action_onboarding: Rc<RefCell<dyn FnMut(OnboardingAction)>> = {
        let state = on_onboarding_state;
        let desktop = desktop_onboarding;
        Rc::new(RefCell::new(move |action: OnboardingAction| {
            let mut state = state.borrow_mut();
            match action {
                OnboardingAction::SelectUsage(usage) => state.onboarding_usage = usage,
                OnboardingAction::NameChanged(name) => state.onboarding_name = name,
                OnboardingAction::SetDataSharing(share) => state.onboarding_share = share,
                OnboardingAction::Next => {
                    if state.onboarding_is_last_step() {
                        state.complete_onboarding(desktop.as_deref());
                    } else {
                        state.onboarding_next_step();
                    }
                }
                OnboardingAction::Back => state.onboarding_back(),
                OnboardingAction::Replay => state.replay_onboarding(),
            }
        }))
    };
    // The name field's caret: taking it remembers what the field held, and
    // leaving it without pressing Enter puts that value back.
    // The Agent & Approval page's default model: one pick from the menu writes
    // `[models] default`, so a new agent and the next launch start on it.
    // The focused row's own value step, shared by the arrow keys and by `Enter`
    // on a row that holds one (a stepper advances, the channel column moves on).
    // The steppers run through the actions that own their bounds and, for the
    // font, the shared zoom cell; the rest belongs to the state.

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
    UiActions {
        review_views,
        on_spotlight,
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
            *state.pane_controls_mut(pane_id).slash_index.borrow_mut() = 0;
            *state
                .pane_controls_mut(pane_id)
                .slash_dismissed
                .borrow_mut() = false;
        })),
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
            *state.pane_controls_mut(pane_id).slash_index.borrow_mut() = 0;
        })),
        on_slash_dismiss: Rc::new(RefCell::new(move || {
            let mut state = on_slash_dismiss.borrow_mut();
            // Escape: the menu goes away and the draft stays as typed, so the
            // flag — not the draft — is what closes it.
            let pane_id = state.active_pane_id;
            *state
                .pane_controls_mut(pane_id)
                .slash_dismissed
                .borrow_mut() = true;
            *state.pane_controls_mut(pane_id).slash_index.borrow_mut() = 0;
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
        on_composer_focus_change: Rc::new(RefCell::new(move |focused: bool| {
            on_composer_focus_change.borrow_mut().composer_focused = focused;
        })),
        // The side panel's Agent tab is a real conversation of its own, keyed by
        // the reserved side pane id: its draft, attachments and turn live on
        // that session, never on the active pane's. The first prompt binds a new
        // conversation (named like any other from the prompt), so the side tab
        // starts empty instead of showing the main pane's chat.
        on_side_chat: Rc::new(RefCell::new(move |action: SideChatAction| {
            let mut state = on_side_chat.borrow_mut();
            let pane_id = crate::state::SIDE_AGENT_PANE_ID;
            match action {
                SideChatAction::Draft(value) => {
                    state.pane_sessions.entry(pane_id).or_default().draft = value;
                    // The draft is the slash menu's query: typing restarts the
                    // menu and brings it back after Escape, exactly as it does
                    // in a pane's composer.
                    *state.pane_controls_mut(pane_id).slash_index.borrow_mut() = 0;
                    *state
                        .pane_controls_mut(pane_id)
                        .slash_dismissed
                        .borrow_mut() = false;
                }
                SideChatAction::Focus(focused) => {
                    state.side_composer_focused = focused;
                }
                SideChatAction::Attach => {
                    if let Some(path) = goble_ui::platform::current::pick_file() {
                        state.attach_pane_file(pane_id, path);
                    }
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
        on_load_older: Rc::new(RefCell::new(move |pane_id: u64| {
            if let Some(desktop) = on_load_older_desktop.as_ref() {
                let mut state = on_load_older_state.borrow_mut();
                state.load_older_chat_page(pane_id, desktop);
            }
        })),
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
                    .and_then(|rt| rt.queued_prompt.as_ref())
                    .is_some();
                if queued {
                    flush_queued_prompt(&mut state, desktop_send.as_ref(), &media_send);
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
                let conversation = match state.pane_view(pane_id) {
                    BlockView::Agent { conversation_id } => Some(conversation_id),
                    BlockView::Terminal if !state.pane_is_terminal(pane_id) => {
                        state.pane_conversation_id(pane_id)
                    }
                    BlockView::Terminal => None,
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
                let rt = state.pane_runtime.entry(pane_id).or_default();
                rt.queued_prompt = Some(queued_prompt.clone());
                state.queued_prompt = Some(queued_prompt);
                if state.send_immediately {
                    // The Execution preference: the prompt is queued and then
                    // flushed immediately, cancelling the running turn through
                    // the same path as the second-Enter "Send now" gesture.
                    flush_queued_prompt(&mut state, desktop_send.as_ref(), &media_send);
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
        on_attach: Rc::new(RefCell::new(move || {
            let mut state = on_attach.borrow_mut();
            let pane_id = state.active_pane_id;
            if let Some(path) = goble_ui::platform::current::pick_file() {
                state.attach_pane_file(pane_id, path);
            }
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
                let created = root.and_then(|root| create_linked_worktree(&cwd, &root));
                match created {
                    Ok(path) => {
                        state.set_pane_path(pane_id, path.clone());
                        if let (Some(chat), Some(desktop)) = (
                            state.pane_conversation_id(pane_id),
                            desktop_select_branch.as_ref(),
                        ) {
                            if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                                log::warn!("set_chat_working_dir failed: {e}");
                            }
                        }
                    }
                    Err(reason) => {
                        log::warn!("worktree create failed: {reason}");
                        state.show_toast(crate::state::ToastKind::WorktreeFailed { reason });
                    }
                }
                let flag = state.pane_controls(pane_id).branch_menu_open.clone();
                *flag.borrow_mut() = false;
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
                rt.queued_prompt = None;
            }
            state.pending_ask = None;
            state.queued_prompt = None;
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
            if let (Some(desktop), Some(chat_id)) =
                (&desktop_stop, state.pane_conversation_id(pane_id))
            {
                let _ = desktop.cancel_chat_turn(&chat_id);
            }
            state.stop_turn(pane_id);
            state.agent_busy = false;
        })),
        // A sub-agent row's click enters the child's own conversation in the
        // pane the row was drawn in (S6): the child's card goes into the pane's
        // block list, the pane's filter points at the child, and the child's
        // rows are read from the store under the child's chat id.
        on_open_sub_agent: Rc::new(RefCell::new(move |pane_id: u64, child_id: String| {
            on_open_sub_agent.borrow_mut().open_sub_agent(
                pane_id,
                &child_id,
                desktop_open_sub_agent.as_deref(),
            );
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
        // Esc from the child view puts the pane back on the conversation it came
        // from; the child's card stays in the block list.
        on_close_sub_agent: Rc::new(RefCell::new(move |pane_id: u64| {
            on_close_sub_agent
                .borrow_mut()
                .close_sub_agent_view(pane_id);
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
            move |pane_id: u64,
                  proposal_id: String,
                  decision: goble_core::harness::CommandDecision| {
                let mut state = on_command_decision.borrow_mut();
                let chat_id = state.pane_conversation_id(pane_id);
                if let (Some(desktop), Some(chat_id)) = (&desktop_command, chat_id) {
                    crate::telemetry::approval_decision(&decision);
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
        on_thinking_select: action_select_thinking.clone(),
        on_toggle_vim_mode: action_toggle_vim_mode.clone(),
        on_toggle_auto_save_on_close: action_toggle_auto_save_on_close.clone(),
        clipboard: crate::clipboard::system_clipboard(),
        // The transcript footer's Fork: a new conversation inheriting this
        // pane's transcript, bound to the pane that asked for it.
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
        on_set_pane_harness_mode: Rc::new(RefCell::new(move |pane_id: u64, on: bool| {
            let mut state = on_set_harness_mode.borrow_mut();
            if on {
                open_pane_harness(&mut state, pane_id, desktop_set_harness.as_ref());
            } else {
                state.pane_controls_mut(pane_id).harness_mode = false;
                state.leave_agent_view(pane_id);
            }
        })),
        // Esc at a chat pane's agent view: the pane has no shell behind it, so
        // the way to a terminal is to make the pane one. The conversation stays
        // bound, so Cmd+Enter opens its agent view over that shell again.
        on_show_pane_terminal: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_show_pane_terminal.borrow_mut();
            if state.show_pane_terminal(pane_id) {
                state.sync_active_view();
                if let Some(desktop) = &desktop_show_terminal {
                    state.save_panes(desktop);
                }
            }
        })),
        // The header's terminal icon opens the pane's bottom dock instead of
        // switching the whole pane to a shell. The first open starts a real PTY
        // in the pane's own directory.
        on_toggle_terminal_dock: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_toggle_terminal_dock.borrow_mut();
            state.toggle_terminal_dock(pane_id);
        })),
        on_terminal_dock_height: Rc::new(RefCell::new(move |pane_id: u64, height: f32| {
            let mut state = on_terminal_dock_height.borrow_mut();
            state.set_terminal_dock_height(pane_id, height);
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
        on_send_queued: Rc::new(RefCell::new(move || {
            let mut state = on_send_queued.borrow_mut();
            flush_queued_prompt(&mut state, desktop_send_queued.as_ref(), &media_send_queued);
        })),
        on_dismiss_queued: Rc::new(RefCell::new(move || {
            let mut state = on_dismiss_queued.borrow_mut();
            let pane_id = state.active_pane_id;
            if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                rt.queued_prompt = None;
            }
            state.queued_prompt = None;
        })),
        // The MAIN composer's blue Side Question chip: dismissing it drops the
        // queued insertion for the conversation it belongs to.
        on_dismiss_side_insert: Rc::new(RefCell::new(move || {
            let mut state = on_dismiss_side_insert.borrow_mut();
            state.dismiss_side_insert();
        })),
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
        on_announcement_jump: Rc::new(RefCell::new(move || {
            on_announcement_jump.borrow_mut().jump_to_announcement();
        })),
        on_announcement_dismiss: Rc::new(RefCell::new(move || {
            on_announcement_dismiss.borrow_mut().dismiss_announcement();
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
                        state.pane_runtime.entry(pane).or_default().queued_prompt =
                            Some(text.clone());
                        state.queued_prompt = Some(text);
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
                    if let Some(desktop) = desktop_agent_dashboard.as_ref() {
                        if let Err(e) = desktop.store_clone().delete_chat(&id) {
                            log::warn!("delete_chat (dashboard) failed: {e}");
                            return;
                        }
                    }
                    state.conversations.retain(|entry| entry.id != id);
                    state.agent_cards.remove(&id);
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
                        state.toggle_diff_wrap(pane_id);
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
                        spawn_git_job(
                            cwd,
                            GitJob::Commit(message),
                            Arc::clone(&controls.diff_git_result),
                        );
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
                        spawn_git_job(cwd, GitJob::Push, Arc::clone(&controls.diff_git_result));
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
                        spawn_git_job(cwd, GitJob::CreatePr, Arc::clone(&controls.diff_git_result));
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
                        spawn_git_job(
                            cwd,
                            GitJob::Revert(path),
                            Arc::clone(&controls.diff_git_result),
                        );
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
        on_file_menu_close: Rc::new(RefCell::new(move || {
            on_file_menu_close.borrow_mut().dismiss_file_menu();
        })),
        on_media_preview: Rc::new(RefCell::new(move |action: crate::state::MediaPreviewAction| {
            match action {
                crate::state::MediaPreviewAction::ToggleFullscreen => {
                    let mut state = on_media_preview.borrow_mut();
                    state.fullscreen = !state.fullscreen;
                    media_preview_window.set_fullscreen(state.fullscreen);
                }
                other => on_media_preview.borrow_mut().apply_media_preview_action(other),
            }
        })),
        on_file_menu_action: Rc::new(RefCell::new(move |action: FileMenuAction| {
            let mut state = on_file_menu_action.borrow_mut();
            let Some(target) = state.file_menu.borrow().clone() else {
                return;
            };
            state.dismiss_file_menu();
            match action {
                FileMenuAction::Open => {
                    // A photo/video "Open" is its native preview tab, exactly
                    // like clicking the row; everything else keeps the code
                    // pane it has always opened.
                    if crate::state::PreviewKind::from_path(&target.path).is_some() {
                        state.open_media_preview(target.path);
                    } else {
                        open_file_pane(&mut state, target.path, desktop_file_menu.as_ref());
                    }
                }
                FileMenuAction::OpenFloating => {
                    state.open_file_in_floating(target.path, desktop_file_menu.as_deref());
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
                    let result = state
                        .spaces
                        .iter()
                        .find_map(|space| space.diff_leaf_for(&revert.repo))
                        .map(|pane_id| {
                            let controls = state.pane_controls(pane_id);
                            *controls.diff_git_status.borrow_mut() =
                                Some((format!("Reverting {}…", revert.git_path), true));
                            *controls.diff_git_busy.borrow_mut() = true;
                            controls.diff_git_result.clone()
                        })
                        .unwrap_or_else(|| Arc::new(std::sync::Mutex::new(None)));
                    spawn_git_job(revert.repo, GitJob::Revert(revert.git_path), result);
                }
                FileMenuAction::OpenEditor => {
                    if let Err(error) = crate::state::open_local_path(&target.path) {
                        log::warn!("open {} in the editor: {error}", target.path);
                    }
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
        on_toggle_overview_section: Rc::new(RefCell::new(move |title: String| {
            on_toggle_overview_section
                .borrow_mut()
                .toggle_overview_section(&title);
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
            let Some(path) = goble_ui::platform::current::pick_directory() else {
                return;
            };
            let mut state = on_add_workspace.borrow_mut();
            state.add_workspace(&path, desktop_add_workspace.as_deref());
        })),
        on_bind_project: Rc::new(RefCell::new(move || {
            let Some(path) = goble_ui::platform::current::pick_directory() else {
                return;
            };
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
        })),
        on_new_project_conversation: Rc::new(RefCell::new(move || {
            let Some(path) = goble_ui::platform::current::pick_directory() else {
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
            let mut state = on_new_project.borrow_mut();
            match action {
                NewProjectAction::Open(target) => state.open_new_project_dialog(target),
                NewProjectAction::Close => state.close_new_project_dialog(),
                NewProjectAction::SelectTab(tab) => state.new_project.select_tab(tab),
                NewProjectAction::AddPath => {
                    let target = state.new_project.target;
                    let Some(path) = goble_ui::platform::current::pick_directory() else {
                        return;
                    };
                    state.close_new_project_dialog();
                    complete_new_project(
                        &mut state,
                        desktop_new_project.as_ref(),
                        &media_new_project,
                        target,
                        path,
                    );
                }
                NewProjectAction::SelectResource(resource) => match resource {
                    NewProjectResource::UploadFiles => {
                        let target = state.new_project.target;
                        let Some(file) = goble_ui::platform::current::pick_file() else {
                            return;
                        };
                        let path = std::path::Path::new(&file)
                            .parent()
                            .map(|parent| parent.to_string_lossy().to_string())
                            .filter(|parent| !parent.trim().is_empty())
                            .unwrap_or(file);
                        state.close_new_project_dialog();
                        complete_new_project(
                            &mut state,
                            desktop_new_project.as_ref(),
                            &media_new_project,
                            target,
                            path,
                        );
                    }
                    NewProjectResource::GoogleDrive | NewProjectResource::GitHub => {
                        state.show_toast(crate::state::ToastKind::ResourceNotConnected {
                            resource: resource.label().to_string(),
                        });
                    }
                },
                NewProjectAction::LearnMore => {
                    if let Err(e) =
                        crate::state::open_external_url("https://goble.dev/docs/remote-resources")
                    {
                        log::warn!("Learn more link not opened: {e}");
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
                    let media = media_sidebar_workspace_new_session.borrow();
                    open_ssh_host_pane(
                        &mut state,
                        desktop_sidebar_workspace_new_session.as_ref(),
                        &media,
                        &host,
                    );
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
            on_open_file_from_chat.borrow_mut().open_file_from_chat(path);
        })),
        on_reveal_side_folder: Rc::new(RefCell::new(move |path: String| {
            on_reveal_side_folder.borrow_mut().reveal_side_folder(path);
        })),
        on_open_artifact: Rc::new(RefCell::new(move |path: String| {
            on_open_artifact.borrow_mut().open_artifact(path);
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
        on_toggle_markdown_preview: Rc::new(RefCell::new(move || {
            on_toggle_markdown_preview
                .borrow_mut()
                .toggle_side_file_markdown();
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
                    close_space_at(&mut state, index, desktop_space_menu_action.as_deref());
                }
                // Every other tab goes, from the far end inwards, so the index
                // of the tab being kept never shifts under the removals.
                TabMenuAction::CloseOthers => {
                    for other in (index + 1..state.spaces.len()).rev() {
                        close_space_at(&mut state, other, desktop_space_menu_action.as_deref());
                    }
                    for other in (0..index).rev() {
                        close_space_at(&mut state, other, desktop_space_menu_action.as_deref());
                    }
                    // What is left is the tab the menu was opened on, and it is
                    // the one on screen.
                    if let Some(desktop) = &desktop_space_menu_action {
                        state.save_panes(desktop);
                    }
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
        on_settings: Rc::new(RefCell::new(move || {
            let mut state = on_settings.borrow_mut();
            // Opening Settings (or Customizations, which shares this action)
            // leaves the Automations page first: the two surfaces must never
            // overlap, and the sidebar stays navigation.
            state.leave_content_pages();
            // 1031: cached open. The files were read at startup and a write
            // refreshes them; integration detection runs on its own thread.
            state.open_settings_tab(None);
        })),
        on_open_models_settings: Rc::new(RefCell::new(move || {
            let started = std::time::Instant::now();
            let mut state = on_open_models_settings.borrow_mut();
            state.leave_content_pages();
            state.settings.page = crate::ui::SettingsCategory::Providers;
            state.settings_overlay_open = true;
            state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            state.settings.focused_field = None;
            eprintln!("[settings-profile] open={:?} (models)", started.elapsed());
        })),
        on_close_settings_overlay: Rc::new(RefCell::new(move || {
            let mut state = on_close_settings_overlay.borrow_mut();
            state.settings_overlay_open = false;
            state.settings.environment_modal = None;
        })),
        on_toggle_side_panel_maximized: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_side_panel_maximized.borrow_mut();
            state.side_panel_maximized = !state.side_panel_maximized;
        })),
        // The side panel's tab strip. Selecting, closing, adding and the
        // horizontal swipe all land here; the state machine keeps the strip
        // non-empty and the selection in range.
        on_side_tab: Rc::new(RefCell::new(move |action: SideTabAction| {
            let mut state = on_side_tab.borrow_mut();
            state.ensure_side_tabs();
            match action {
                SideTabAction::Select(index) => state.select_side_tab(index),
                SideTabAction::Close(index) => state.close_side_tab(index),
                SideTabAction::Add(kind) => state.add_side_tab(kind),
                SideTabAction::Cycle(step) => state.cycle_side_tab(step),
                SideTabAction::ToggleRail => {
                    state.side_rail_open = !state.side_rail_open;
                }
                SideTabAction::Reorder(from, to) => state.reorder_side_tab(from, to),
                SideTabAction::ContinueSideQuestion => {
                    if state
                        .continue_side_question(desktop_side_tab.as_deref())
                        .is_some()
                    {
                        state.sync_active_view();
                    }
                }
                SideTabAction::DeleteSideQuestion => {
                    state.delete_side_question(desktop_side_tab.as_deref());
                }
                SideTabAction::ShowSideQuestionOrigin => {
                    state.show_side_question_origin(desktop_side_tab.as_deref());
                }
                SideTabAction::InsertSideQuestionIntoMain => {
                    state.insert_side_question_into_main();
                }
            }
            // The Terminal tab mounts the live grid: make sure the active
            // pane's PTY exists before that surface reads it (the dock starts
            // it on open; a tab can be opened without the dock).
            if state.active_side_tab_kind() == crate::state::SideTabKind::Terminal {
                let pane_id = state.active_pane_id;
                let cwd = state
                    .pane_sessions
                    .get(&pane_id)
                    .map(|session| session.path.clone())
                    .unwrap_or_default();
                state.terminal.borrow_mut().ensure_session(pane_id, &cwd);
            }
            if let Some(desktop) = desktop_side_tab.as_deref() {
                state.persist_current_side_panel(desktop);
            }
        })),
        on_onboarding: action_onboarding.clone(),
        // The settings tab's one dispatch. Every page row, field commit, dialog
        // and key gesture goes through it; `settings_actions.rs` is the single
        // call site for the file-backed settings service.
        settings: crate::actions::settings_actions::make_settings_actions(
            Rc::clone(&state),
            desktop.clone(),
            Rc::clone(&media),
        ),
        on_setup_remote_with_agent: action_setup_remote_with_agent.clone(),
        on_setup_hub_with_agent: action_setup_hub_with_agent.clone(),
        // Settings → Agent & Approval, and every place that chooses Remote:
        // one page holds the form that configures how Remote is reached.
        on_open_remote_settings: action_open_remote_settings.clone(),
        on_projects: Rc::new(RefCell::new(move || {
            on_projects.borrow_mut().current_tab = AppTab::Projects;
        })),
        // Harness observability navigation. Each of these toggles its page:
        // clicking the currently-open page returns to the chat workspace, so
        // the user always has an obvious path back.
        on_workflows: Rc::new(RefCell::new(move || {
            let mut state = on_workflows.borrow_mut();
            state.current_tab = if state.current_tab == AppTab::Workflows {
                AppTab::Chat
            } else {
                AppTab::Workflows
            };
        })),
        on_executions: Rc::new(RefCell::new(move || {
            let mut state = on_executions.borrow_mut();
            state.current_tab = if state.current_tab == AppTab::Executions {
                AppTab::Chat
            } else {
                AppTab::Executions
            };
        })),
        on_timeline: Rc::new(RefCell::new(move || {
            let mut state = on_timeline.borrow_mut();
            state.current_tab = if state.current_tab == AppTab::Timeline {
                AppTab::Chat
            } else {
                AppTab::Timeline
            };
        })),
        on_costs: Rc::new(RefCell::new(move || {
            let mut state = on_costs.borrow_mut();
            state.current_tab = if state.current_tab == AppTab::Costs {
                AppTab::Chat
            } else {
                AppTab::Costs
            };
        })),
        on_mcps: Rc::new(RefCell::new(move || {
            let mut state = on_mcps.borrow_mut();
            state.current_tab = if state.current_tab == AppTab::Mcps {
                AppTab::Chat
            } else {
                AppTab::Mcps
            };
        })),
        on_plugins: Rc::new(RefCell::new(move || {
            log::info!("plugins pressed (coming soon)");
        })),
        on_open_crons: Rc::new(RefCell::new(move || {
            on_open_crons.borrow_mut().crons_open = true;
        })),
        on_close_crons: Rc::new(RefCell::new(move || {
            on_close_crons.borrow_mut().crons_open = false;
        })),
        on_toggle_workflow_view: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_workflow_view.borrow_mut();
            // With no pane tree there is no surface to put the view on.
            if state.spaces.is_empty() {
                return;
            }
            let pane_id = state.active_pane_id;
            state.toggle_workflow_view(pane_id);
        })),
        on_toggle_shortcuts_help: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_shortcuts_help.borrow_mut();
            let opening = !state.shortcuts_help_open;
            state.shortcuts_help_open = opening;
            if opening {
                // The panel opens on the whole table: the last filter, the last
                // highlight and the list's scroll position do not outlive it.
                state.shortcuts_help_filter.clear();
                state.shortcuts_help_index = 0;
                state.shortcuts_help_scroll.borrow_mut().reset();
            }
        })),
        on_close_shortcuts_help: Rc::new(RefCell::new(move || {
            on_close_shortcuts_help.borrow_mut().shortcuts_help_open = false;
        })),
        on_shortcuts_help_type: Rc::new(RefCell::new(move |ch: char| {
            let mut state = on_shortcuts_help_type.borrow_mut();
            state.shortcuts_help_filter.push(ch);
            // A narrower list starts at its first row.
            state.shortcuts_help_index = 0;
        })),
        on_shortcuts_help_backspace: Rc::new(RefCell::new(move || {
            let mut state = on_shortcuts_help_backspace.borrow_mut();
            state.shortcuts_help_filter.pop();
            state.shortcuts_help_index = 0;
        })),
        on_shortcuts_help_clear_filter: Rc::new(RefCell::new(move || {
            let mut state = on_shortcuts_help_clear_filter.borrow_mut();
            state.shortcuts_help_filter.clear();
            state.shortcuts_help_index = 0;
        })),
        on_shortcuts_help_escape: Rc::new(RefCell::new(move || {
            let mut state = on_shortcuts_help_escape.borrow_mut();
            if state.shortcuts_help_filter.is_empty() {
                state.shortcuts_help_open = false;
            } else {
                state.shortcuts_help_filter.clear();
                state.shortcuts_help_index = 0;
            }
        })),
        on_shortcuts_help_move: Rc::new(RefCell::new(move |step: i32| {
            let mut state = on_shortcuts_help_move.borrow_mut();
            // The rows the current filter leaves are the list the highlight
            // moves through, so it can never point at a hidden row.
            let rows = crate::ui::shortcuts_help::visible_row_count(&state.shortcuts_help_filter);
            state.shortcuts_help_index = if rows == 0 {
                0
            } else {
                (state.shortcuts_help_index as i32 + step).clamp(0, rows as i32 - 1) as usize
            };
        })),
        on_toggle_right_sidebar: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_right_sidebar.borrow_mut();
            state.right_sidebar_open = !state.right_sidebar_open;
            // Opening the panel lands on Overview, the surface the default
            // opens on, whichever tab was showing when it was collapsed.
            if state.right_sidebar_open {
                state.open_side_panel();
            }
            state.start_side_panel_animation();
        })),
        // Toggle the agent/window borderless fullscreen. The fullscreen flag is
        // app-owned so it survives the per-frame rebuild; the platform window
        // follows via `window_control`.
        on_toggle_fullscreen: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_fullscreen.borrow_mut();
            state.fullscreen = !state.fullscreen;
            window_control.set_fullscreen(state.fullscreen);
        })),
        // The pane header's expand control: one pane at a time is drawn over the
        // whole panes space. A second press on the same pane puts the tree back,
        // so the pane returns to the place it had — the layout is untouched.
        on_toggle_pane_maximized: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_toggle_pane_maximized.borrow_mut();
            let retract = state.maximized_pane == Some(pane_id);
            // A pane has nothing to expand over while its space holds one: the
            // tree already is that pane. warp-new's toggle refuses the same case
            // (`pane_count() > 1`). Taking the expansion back is never refused,
            // so a pane left expanded by an edit that removed its neighbour
            // still has a way out.
            let expandable = state
                .spaces
                .get(state.active_space)
                .is_some_and(|space| space.root.leaf_count() > 1);
            if !retract && !expandable {
                return;
            }
            // The pane that takes the space is the pane the app works in, so the
            // expansion moves the focus with it.
            state.focus_pane(pane_id);
            state.maximized_pane = if retract { None } else { Some(pane_id) };
            state.sync_active_view();
        })),
        on_cron_create: Rc::new(RefCell::new(move || {
            let mut state = on_cron_create.borrow_mut();
            if let Some(desktop) = &desktop_cron_create {
                match desktop.create_workflow_with_script(
                    "New scheduled task",
                    "Created from the crons drawer",
                    NEW_CRON_SCRIPT,
                    Trigger::Cron {
                        expression: "0 12 * * *".to_string(),
                    },
                ) {
                    Ok(_) => state.refresh_crons(desktop),
                    Err(e) => log::warn!("create_workflow failed: {e}"),
                }
            } else {
                let id = format!("cr-{}", state.crons.len() + 1);
                state.crons.push(CronEntry::new(
                    id,
                    "New scheduled task",
                    "0 12 * * *",
                    "never",
                ));
            }
        })),
        on_cron_delete: Rc::new(RefCell::new(move |id: String| {
            let mut state = on_cron_delete.borrow_mut();
            if let Some(desktop) = &desktop_cron_delete {
                if let Err(e) = desktop.delete_workflow(&WorkflowId(id.clone())) {
                    log::warn!("delete_workflow failed: {e}");
                }
                state.refresh_crons(desktop);
            } else {
                state.crons.retain(|cron| cron.id != id);
            }
        })),
        on_cron_trigger: Rc::new(RefCell::new(move |id: String| {
            let mut state = on_cron_trigger.borrow_mut();
            let name = state
                .crons
                .iter()
                .find(|cron| cron.id == id)
                .map(|cron| cron.name.clone())
                .unwrap_or_else(|| id.clone());
            match &desktop_cron_trigger {
                // A trigger starts a real run on the workflow's body; the run
                // ledger and the run overlay are what report its progress.
                Some(desktop) => match desktop.run_workflow(&id) {
                    Ok(()) => {
                        state.refresh_crons(desktop);
                        state.push_active_message(ChatMessage::from_markdown(
                            ChatRole::Assistant,
                            format!("Started “{name}”. Its run appears in Workflow Runs."),
                        ));
                    }
                    Err(e) => state.push_active_message(ChatMessage::from_markdown(
                        ChatRole::Assistant,
                        format!("Could not start “{name}”: {e}"),
                    )),
                },
                None => {
                    state.push_active_message(ChatMessage::from_markdown(
                        ChatRole::Assistant,
                        format!("Started “{name}”."),
                    ));
                    let pane_id = state.active_pane_id;
                    if let Some(rt) = state.pane_runtime.get_mut(&pane_id) {
                        rt.busy = true;
                    }
                    state.agent_busy = true;
                }
            }
        })),
        on_toggle_automations: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_automations.borrow_mut();
            state.toggle_automations();
        })),
        // The sidebar's Customizations row opens its OWN content page, not the
        // Settings overlay. The page is intentionally empty; the point is that
        // it owns the content area exactly as Automations does.
        on_toggle_customizations: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_customizations.borrow_mut();
            state.toggle_customizations();
        })),
        on_cron_toggle: Rc::new(RefCell::new(move |id: String, enabled: bool| {
            let mut state = on_cron_toggle.borrow_mut();
            if let Some(desktop) = desktop_cron_toggle.as_ref() {
                if let Err(error) = desktop.set_workflow_enabled(&id, enabled) {
                    log::warn!("set_workflow_enabled failed: {error}");
                } else {
                    state.refresh_crons(desktop);
                }
            }
        })),
        on_sidebar_drag_start: Rc::new(RefCell::new(move |pointer_x: f32| {
            let mut state = on_sidebar_drag_start.borrow_mut();
            state.sidebar_drag_origin_x = pointer_x;
            state.sidebar_drag_start_width = state.sidebar_width;
            state.sidebar_dragging = true;
        })),
        on_sidebar_drag_move: Rc::new(RefCell::new(move |pointer_x: f32| {
            let mut state = on_sidebar_drag_move.borrow_mut();
            let delta = pointer_x - state.sidebar_drag_origin_x;
            state.sidebar_width = (state.sidebar_drag_start_width + delta).clamp(200.0, 480.0);
        })),
        on_sidebar_drag_end: Rc::new(RefCell::new({
            let desktop = desktop.clone();
            let state = on_sidebar_drag_end;
            move || {
                let width = {
                    let mut state = state.borrow_mut();
                    state.sidebar_dragging = false;
                    state.sidebar_width
                };
                if let Some(desktop) = desktop.as_ref() {
                    if let Err(error) = desktop.set_ui_sidebar_width(width) {
                        log::warn!("set_ui_sidebar_width failed: {error}");
                    }
                }
            }
        })),
        // The shared main/side-panel boundary. The element resolves the
        // pointer to a ratio of the measured content width and clamps it to
        // the cards' minimum widths, so the handler only stores the answer.
        on_side_split_drag_start: Rc::new(RefCell::new(move || {
            on_side_split_drag_start.borrow_mut().side_split_dragging = true;
        })),
        on_side_split_drag_move: Rc::new(RefCell::new(move |ratio: f32| {
            let mut state = on_side_split_drag_move.borrow_mut();
            if ratio.is_finite() {
                state.side_split_ratio = ratio.clamp(0.25, 0.75);
            }
        })),
        on_side_split_drag_end: Rc::new(RefCell::new(move || {
            let mut state = on_side_split_drag_end.borrow_mut();
            state.side_split_dragging = false;
            // The ratio lives in the persisted pane layout: committing it on
            // drag end is what makes the split survive a restart. Saving on
            // every move would write the file once per pixel.
            if let Some(desktop) = desktop_side_split_end.as_ref() {
                state.save_panes(desktop);
            }
        })),
        on_content_lane_drag_start: Rc::new(RefCell::new(
            move |pane_id: u64, pointer_x: f32, edge: LaneEdge, base_width: f32, column: f32| {
                let mut state = on_content_lane_drag_start.borrow_mut();
                state.content_lane_drag_pane = Some(pane_id);
                state.content_lane_drag_origin_x = pointer_x;
                state.content_lane_drag_start_width = base_width;
                state.content_lane_drag_column = column;
                state.content_lane_drag_edge = Some(edge);
                state.content_lane_drag_start_pref =
                    state.content_lane_prefs.get(&pane_id).copied();
                state.content_lane_drag_moved = false;
                // Freeze this pane's live width where the drag grabbed it:
                // without a preference the ratio would keep resolving under
                // the pointer. Only this pane's entry is written.
                state
                    .content_lane_prefs
                    .insert(pane_id, resolve_content_width(column, Some(base_width)));
                state.content_lane_dragging = true;
            },
        )),
        on_content_lane_drag_move: Rc::new(RefCell::new(move |pointer_x: f32| {
            let mut state = on_content_lane_drag_move.borrow_mut();
            let Some(pane_id) = state.content_lane_drag_pane else {
                return;
            };
            // The drag is symmetric about the centre: dragging either edge
            // outward by `dx` widens the content by `2 * dx`.
            let sign = state
                .content_lane_drag_edge
                .map(LaneEdge::outward_sign)
                .unwrap_or(1.0);
            let delta = (pointer_x - state.content_lane_drag_origin_x) * sign;
            let requested = state.content_lane_drag_start_width + 2.0 * delta;
            // Resolve now, so the stored preference is already the width the
            // lane can show: on release it is committed as-is. The pane's own
            // column clamps it, and only this pane's entry changes.
            let width = resolve_content_width(state.content_lane_drag_column, Some(requested));
            state.content_lane_prefs.insert(pane_id, width);
            state.content_lane_drag_moved = true;
        })),
        on_content_lane_drag_end: Rc::new(RefCell::new(move || {
            let mut state = on_content_lane_drag_end.borrow_mut();
            if let Some(pane_id) = state.content_lane_drag_pane {
                // A click that grabbed a handle without dragging leaves THAT
                // pane's width axis exactly as it was: no preference is
                // committed (an entry that existed is restored, a missing one
                // stays missing).
                if !state.content_lane_drag_moved {
                    match state.content_lane_drag_start_pref {
                        Some(pref) => {
                            state.content_lane_prefs.insert(pane_id, pref);
                        }
                        None => {
                            state.content_lane_prefs.remove(&pane_id);
                        }
                    }
                }
            }
            state.content_lane_dragging = false;
            state.content_lane_drag_edge = None;
            state.content_lane_drag_pane = None;
        })),
        on_split_right: Rc::new(RefCell::new(move || {
            let (mut state, media) = (on_split_right.borrow_mut(), media_split_right.borrow());
            // The new pane is an agent *and* a terminal: a terminal leaf whose
            // harness is open. A chat leaf has no shell to return to, so the
            // pane would have no way back to the terminal mode (Esc, and the
            // pane's own `esc for terminal` chip, both need one).
            split_active_pane(
                &mut state,
                SplitDir::Horizontal,
                desktop_split_right.as_ref(),
                &media,
                PaneKind::Terminal,
            );
            drop(media);
            let pane_id = state.active_pane_id;
            open_pane_harness(&mut state, pane_id, desktop_split_right.as_ref());
            if let Some(desktop) = &desktop_split_right {
                state.save_panes(desktop);
            }
        })),
        on_split_down: Rc::new(RefCell::new(move || {
            let (mut state, media) = (on_split_down.borrow_mut(), media_split_down.borrow());
            // A stacked split opens a chat pane, not a terminal: the terminal
            // lives in the side panel / dock.
            split_active_pane(
                &mut state,
                SplitDir::Vertical,
                desktop_split_down.as_ref(),
                &media,
                PaneKind::Chat,
            );
            drop(media);
            if let Some(desktop) = &desktop_split_down {
                state.save_panes(desktop);
            }
        })),
        // Cmd+Shift+L and the palette: BSP → master-stack → floating →
        // carousel. The space keeps its tree, so switching back never loses a
        // pane.
        on_cycle_layout: Rc::new(RefCell::new(move || {
            let mut state = on_cycle_layout.borrow_mut();
            state.cycle_space_layout(desktop_cycle_layout.as_deref());
            state.sync_active_view();
        })),
        // A press on a floating pane's header or its bottom-right grip. The
        // pane is raised as it starts moving, the way clicking a window does.
        on_float_start: Rc::new(RefCell::new(
            move |pane_id: u64, mode: FloatingDragMode, position: Vector2F, area: Vector2F| {
                let mut state = on_float_start.borrow_mut();
                let space_idx = state.active_space;
                let original = state
                    .spaces
                    .get(space_idx)
                    .and_then(|space| space.floating_rect(pane_id));
                let Some(original) = original else {
                    return;
                };
                *state.floating_drag.borrow_mut() = Some(FloatingDrag {
                    pane_id,
                    mode,
                    start: position,
                    original,
                    area,
                });
                state.focus_pane(pane_id);
                if let Some(space) = state.spaces.get_mut(space_idx) {
                    space.raise_pane(pane_id);
                }
            },
        )),
        on_float_rect: Rc::new(RefCell::new(
            move |pane_id: u64, rect: crate::ui::PaneRect| {
                let mut state = on_float_rect.borrow_mut();
                let space_idx = state.active_space;
                if let Some(space) = state.spaces.get_mut(space_idx) {
                    space.set_floating_rect(pane_id, rect);
                }
            },
        )),
        on_float_rect_end: Rc::new(RefCell::new(move || {
            let state = on_float_rect_end.borrow_mut();
            state.floating_drag.borrow_mut().take();
            if let Some(desktop) = &desktop_float_rect_end {
                state.save_panes(desktop);
            }
        })),
        // A window's minimize control: the window keeps its rect and its place
        // in the z-order and becomes a chip in the dock. When it was the pane
        // the keyboard was in, focus moves to the next visible window, so the
        // keys never stay on a window nobody can see.
        on_float_minimize: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_float_minimize.borrow_mut();
            let space_idx = state.active_space;
            let active_id = state.active_pane_id;
            let mut next = None;
            if let Some(space) = state.spaces.get_mut(space_idx) {
                space.minimize_pane(pane_id);
                if active_id == pane_id {
                    next = space.visible_leaf_ids().first().copied();
                }
            }
            let dragged = state
                .floating_drag
                .borrow()
                .as_ref()
                .is_some_and(|drag| drag.pane_id == pane_id);
            if dragged {
                state.floating_drag.borrow_mut().take();
            }
            if let Some(next) = next {
                state.focus_pane(next);
                state.sync_active_view();
            }
            if let Some(desktop) = &desktop_float_minimize {
                state.save_panes(desktop);
            }
        })),
        // A dock chip: the window comes back at the rect it was docked with and
        // takes the focus, exactly as clicking an OS window's taskbar button
        // does.
        on_float_restore: Rc::new(RefCell::new(move |pane_id: u64| {
            let mut state = on_float_restore.borrow_mut();
            let space_idx = state.active_space;
            if let Some(space) = state.spaces.get_mut(space_idx) {
                space.restore_pane(pane_id);
            }
            state.focus_pane(pane_id);
            state.sync_active_view();
            if let Some(desktop) = &desktop_float_restore {
                state.save_panes(desktop);
            }
        })),
        // Cmd+Shift+N: read the saved hosts, then show the picker. The read
        // happens on open so an edit to hosts.toml is seen without a restart.
        on_open_ssh_target: Rc::new(RefCell::new(move || {
            on_open_ssh_target.borrow_mut().open_ssh_target();
        })),
        on_close_ssh_target: Rc::new(RefCell::new(move || {
            on_close_ssh_target.borrow_mut().close_ssh_target();
        })),
        on_ssh_target_change: Rc::new(RefCell::new(move |draft: String| {
            on_ssh_target_change
                .borrow_mut()
                .set_ssh_target_draft(draft);
        })),
        on_ssh_target_focus: Rc::new(RefCell::new(move |focused: bool| {
            on_ssh_target_focus
                .borrow_mut()
                .set_ssh_target_focus(focused);
        })),
        on_ssh_choose_config: Rc::new(RefCell::new(move || {
            let Some(path) = goble_ui::platform::current::pick_file() else {
                return;
            };
            on_ssh_choose_config.borrow_mut().choose_ssh_config(path);
        })),
        on_ssh_target_connect: {
            let desktop = desktop_ssh_target.clone();
            let media = Rc::clone(&media_ssh_target);
            Rc::new(RefCell::new(move || {
                let mut state = on_ssh_target_connect.borrow_mut();
                if let Some(host) = state.connect_ssh_target(desktop.as_deref()) {
                    let media = media.borrow();
                    open_ssh_host_pane(&mut state, desktop.as_ref(), &media, &host);
                }
            }))
        },
        on_ssh_pick_config_host: {
            let desktop = desktop_ssh_target.clone();
            let media = Rc::clone(&media_ssh_target);
            Rc::new(RefCell::new(move |index: usize| {
                let mut state = on_ssh_pick_config_host.borrow_mut();
                if let Some(host) = state.pick_ssh_config_host(index, desktop.as_deref()) {
                    let media = media.borrow();
                    open_ssh_host_pane(&mut state, desktop.as_ref(), &media, &host);
                }
            }))
        },
        on_open_ssh_host_picker: Rc::new(RefCell::new(move || {
            let mut state = on_open_ssh_host_picker.borrow_mut();
            state.reload_saved_hosts();
            state.ssh_host_picker_index = 0;
            state.ssh_host_picker_open = true;
            state.command_palette_open = false;
        })),
        on_close_ssh_host_picker: Rc::new(RefCell::new(move || {
            on_close_ssh_host_picker.borrow_mut().ssh_host_picker_open = false;
        })),
        on_ssh_host_move: Rc::new(RefCell::new(move |step: i32| {
            let mut state = on_ssh_host_move.borrow_mut();
            let len = state.ssh_host_entries.len();
            state.ssh_host_picker_index = if len == 0 {
                0
            } else {
                (state.ssh_host_picker_index as i32 + step).clamp(0, len as i32 - 1) as usize
            };
        })),
        on_ssh_host_pick: Rc::new(RefCell::new(move |index: usize| {
            let mut state = on_ssh_host_pick.borrow_mut();
            let host = state.ssh_host_entries.get(index).cloned();
            state.ssh_host_picker_open = false;
            if let Some(host) = host {
                let media = media_ssh_host.borrow();
                open_ssh_host_pane(&mut state, desktop_ssh_host.as_ref(), &media, &host);
            }
        })),
        // The reconnect offer: restart the pane's dead shell and run its host's
        // line again. The saved host list is read here when the picker has not
        // filled it yet (a pane restored after a restart).
        on_ssh_reconnect: Rc::new(RefCell::new(move || {
            let mut state = on_ssh_reconnect.borrow_mut();
            let Some((pane_id, name)) = state.ssh_reconnect_prompt.take() else {
                return;
            };
            if state.ssh_host_entries.is_empty() {
                state.reload_saved_hosts();
            }
            if !reconnect_ssh_host(&mut state, desktop_ssh_reconnect.as_ref(), pane_id, &name) {
                log::warn!("saved host `{name}` is no longer in hosts.toml");
            }
        })),
        on_ssh_reconnect_dismiss: Rc::new(RefCell::new(move || {
            on_ssh_reconnect_dismiss.borrow_mut().ssh_reconnect_prompt = None;
        })),
        // A line typed straight into the grid reaches the shell without the
        // rich input bar, so the SSH binding is read here too. A line that names
        // a TUI harness is a harness launch like any other: it takes its
        // conversation and its agent view opens on it, rather than leaving the
        // user looking at the CLI's own screen. A harness this machine does not
        // have stays a shell line, so the shell's own `command not found`
        // answers it instead of a surface for a program that is not there.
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
        on_settings_back: Rc::new(RefCell::new(move || {
            on_settings_back.borrow_mut().current_tab = AppTab::Chat;
        })),
        on_toggle_dark_mode: action_toggle_dark_mode.clone(),
        // Set a custom theme color (as `#rrggbb`) and persist it in config so
        // the live scheme matches what the color wheel picked.
        on_set_theme_primary: Rc::new(RefCell::new(move |hex: String| {
            on_set_theme_primary.borrow_mut().theme_primary = Some(hex.clone());
            if let Some(desktop) = &desktop_theme_primary {
                let mut config = desktop.config();
                config.theme.primary = Some(hex);
                if let Err(e) = desktop.save_config(&config) {
                    log::warn!("save_config (theme) failed: {e}");
                }
            }
        })),
        on_set_theme_secondary: Rc::new(RefCell::new(move |hex: String| {
            on_set_theme_secondary.borrow_mut().theme_secondary = Some(hex.clone());
            if let Some(desktop) = &desktop_theme_secondary {
                let mut config = desktop.config();
                config.theme.secondary = Some(hex);
                if let Err(e) = desktop.save_config(&config) {
                    log::warn!("save_config (theme) failed: {e}");
                }
            }
        })),
        on_set_theme_accent: Rc::new(RefCell::new(move |hex: String| {
            on_set_theme_accent.borrow_mut().theme_accent = Some(hex.clone());
            if let Some(desktop) = &desktop_theme_accent {
                let mut config = desktop.config();
                config.theme.accent = Some(hex);
                if let Err(e) = desktop.save_config(&config) {
                    log::warn!("save_config (theme) failed: {e}");
                }
            }
        })),
        on_set_theme_bg: Rc::new(RefCell::new(move |hex: String| {
            on_set_theme_bg.borrow_mut().theme_bg = Some(hex.clone());
            if let Some(desktop) = &desktop_theme_bg {
                let mut config = desktop.config();
                config.theme.bg = Some(hex);
                if let Err(e) = desktop.save_config(&config) {
                    log::warn!("save_config (theme) failed: {e}");
                }
            }
        })),
        on_set_theme_surface: Rc::new(RefCell::new(move |hex: String| {
            on_set_theme_surface.borrow_mut().theme_surface = Some(hex.clone());
            if let Some(desktop) = &desktop_theme_surface {
                let mut config = desktop.config();
                config.theme.surface = Some(hex);
                if let Err(e) = desktop.save_config(&config) {
                    log::warn!("save_config (theme) failed: {e}");
                }
            }
        })),
        // Picking a preset (or Default) clears the channel overrides, so the
        // palette shown is exactly the one the row names.
        on_set_theme_preset: action_set_theme_preset.clone(),
        on_save_llm: Rc::new(RefCell::new(
            move |provider: String,
                  model: String,
                  api_key: String,
                  base_url: String,
                  temperature: String| {
                let mut state = on_save_llm.borrow_mut();
                state.settings_llm_provider = provider.clone();
                state.settings_llm_model = model;
                state.settings_llm_api_key = api_key;
                state.settings_llm_base_url = base_url;
                state.settings_llm_temperature = temperature;
                if let Some(desktop) = &desktop_save_llm {
                    let base = if state.settings_llm_base_url.trim().is_empty() {
                        None
                    } else {
                        Some(state.settings_llm_base_url.as_str())
                    };
                    let temperature = state.settings_llm_temperature.parse::<f32>().ok();
                    if let Err(e) = desktop.set_llm_setting(
                        &provider,
                        &state.settings_llm_api_key,
                        base,
                        &state.settings_llm_model,
                        temperature,
                    ) {
                        log::warn!("set_llm_setting failed: {e}");
                    }
                    // Mirror the configured model into the global
                    // `~/.goble/config.toml` so it shows in the composer's
                    // model tray / slash picker (models are config-driven).
                    let mut config = desktop.config();
                    let model_id = state.settings_llm_model.trim().to_string();
                    if !model_id.is_empty() {
                        // The adopted schema keys a model by slug; an entry that
                        // already declares this id keeps its slug.
                        let slug = config
                            .model_for(&model_id)
                            .map(|(slug, _)| slug.to_string())
                            .unwrap_or_else(|| model_id.clone());
                        let entry = config.model.entry(slug.clone()).or_default();
                        entry.model = model_id.clone();
                        if entry.name.is_none() {
                            entry.name = Some(model_id.clone());
                        }
                        if !state.settings_llm_base_url.trim().is_empty() {
                            entry.base_url = Some(state.settings_llm_base_url.clone());
                        }
                        if !state.settings_llm_api_key.trim().is_empty() {
                            entry.api_key = Some(state.settings_llm_api_key.clone());
                        }
                        entry.hidden = None;
                        config.models.default = Some(slug);
                    }
                    if let Err(e) = desktop.save_config(&config) {
                        log::warn!("save_config (llm) failed: {e}");
                    }
                }
                // The composer should reflect the newly configured model.
                state.selected_model = state.settings_llm_model.clone();
                if let Some(desktop) = &desktop_save_llm {
                    state.models = desktop.available_models(&state.settings_llm_provider);
                }
                state.llm_dialog_open = false;
                // First run: now that a key is configured, ask where the agent
                // should run before continuing the conversation.
                if !state.settings_llm_api_key.trim().is_empty() {
                    state.show_llm_key_banner = false;
                    state.show_workspace_choice = true;
                }
            },
        )),
        on_add_worker: Rc::new(RefCell::new(move |name: String, url: String| {
            let mut state = on_add_worker.borrow_mut();
            let id = format!(
                "w-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0)
            );
            if let Some(desktop) = &desktop_add_worker {
                if let Err(e) = desktop.add_worker(WorkerId(id), name.clone(), url) {
                    log::warn!("add_worker failed: {e}");
                }
                state.refresh_settings_all(desktop);
            } else {
                state.settings_workers.push((id, name, url, false));
            }
        })),
        on_remove_worker: Rc::new(RefCell::new(move |id: String| {
            let mut state = on_remove_worker.borrow_mut();
            if let Some(desktop) = &desktop_remove_worker {
                desktop.remove_worker(&WorkerId(id.clone()));
                state.refresh_settings_all(desktop);
            } else {
                state.settings_workers.retain(|w| w.0 != id);
            }
        })),
        // A link clicked in the transcript follows the Browser page's
        // "Open links in" choice: the guarded external opener by default, or
        // the built-in side-panel Browser tab. Both paths refuse every
        // non-http(s) scheme first.
        on_open_url: Rc::new(RefCell::new(move |url: String| {
            if crate::state::web_scheme(&url).is_none() {
                log::warn!("transcript link not opened: refusing non-http(s) URL: {url}");
                return;
            }
            let opens_in_built_in = on_open_url.borrow().settings.browser_open_links == 1;
            if opens_in_built_in {
                let mut state = on_open_url.borrow_mut();
                *state.browser_url.borrow_mut() = url.clone();
                state.settings.record_browser_visit(&url);
                state.add_side_tab(SideTabKind::Browser);
                state.right_sidebar_open = true;
                return;
            }
            if let Err(e) = crate::state::open_external_url(&url) {
                log::warn!("transcript link not opened: {e}");
            }
        })),
        on_config_llm_key: Rc::new(RefCell::new(move || {
            let mut state = on_config_llm_key.borrow_mut();
            state.prime_llm_form();
            state.llm_dialog_open = true;
        })),
        on_open_config_file: Rc::clone(&action_open_config_file),
        on_file_chip_select: Rc::clone(&action_file_chip_select),
        on_file_chip_close: Rc::clone(&action_file_chip_close),
        on_close_llm_dialog: Rc::new(RefCell::new(move || {
            on_close_llm_dialog.borrow_mut().llm_dialog_open = false;
        })),
        on_choose_workspace: action_choose_workspace.clone(),
        // First-run: dismiss the model-key banner without configuring a key.
        // This is not a dead end: it marks onboarding complete so the flow
        // moves on, and the user can still configure a key later via settings.
        on_dismiss_llm_key_banner: Rc::new(RefCell::new(move || {
            let mut state = on_dismiss_llm_key_banner.borrow_mut();
            state.show_llm_key_banner = false;
            state.onboarding_done = true;
            crate::telemetry::onboarding_completed();
            if let Some(desktop) = &desktop_dismiss_key {
                if let Err(e) = desktop.set_onboarding_done() {
                    log::warn!("set_onboarding_done failed: {e}");
                }
            }
        })),
        // First-run: dismiss the local/remote workspace choice without deciding.
        on_dismiss_workspace_choice: Rc::new(RefCell::new(move || {
            let mut state = on_dismiss_workspace_choice.borrow_mut();
            state.show_workspace_choice = false;
            state.show_llm_key_banner = false;
            state.onboarding_done = true;
            crate::telemetry::onboarding_completed();
            if let Some(desktop) = &desktop_dismiss_workspace {
                if let Err(e) = desktop.set_onboarding_done() {
                    log::warn!("set_onboarding_done failed: {e}");
                }
            }
            state.current_tab = AppTab::Chat;
        })),
        // First-run: dismiss the compact getting-started tip.
        on_dismiss_onboarding_tip: Rc::new(RefCell::new(move || {
            on_dismiss_onboarding_tip.borrow_mut().show_onboarding_tip = false;
        })),
        // Cmd+K: toggle the command palette overlay.
        on_toggle_command_palette: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_command_palette.borrow_mut();
            let was_open = state.command_palette_open;
            state.command_palette_open = !was_open;
            if state.command_palette_open {
                state.command_palette_query.clear();
                state.command_palette_index = 0;
            }
        })),
        on_close_command_palette: Rc::new(RefCell::new(move || {
            on_close_command_palette.borrow_mut().command_palette_open = false;
        })),
        on_command_palette_change: Rc::new(RefCell::new(move |value: String| {
            let mut state = on_command_palette_change.borrow_mut();
            state.command_palette_query = value;
            state.command_palette_index = 0;
        })),
        on_command_palette_move: Rc::new(RefCell::new(move |index: usize| {
            on_command_palette_move.borrow_mut().command_palette_index = index;
        })),
    }
}

/// Bring the window's environment selector onto the tab at `index`.
///
/// A space carries the medium it was opened on, but the sidebar filter and the
/// topbar's selector read the window's selected medium. Without this, a switch
/// onto a local tab would keep listing the previous tab's environment and the
/// local conversations would stay out of sight.
fn adopt_space_medium(state: &mut UiState, media: &Rc<RefCell<MediaState>>, index: usize) {
    let Some(medium_id) = state.spaces.get(index).map(|space| space.medium.clone()) else {
        return;
    };
    if !medium_id.trim().is_empty() {
        let _ = media.borrow_mut().select_medium(&medium_id);
    }
}

/// What a setup conversation reads before it starts: Remote's tables and the
/// hub's file, plus which provider keys this machine's environment carries.
fn setup_status(desktop: &DesktopState) -> goble_core::config::SetupStatus {
    let config = desktop.config();
    let home = goble_core::app_home::GobleHome::locate().ok();
    let config_path = desktop
        .config_path()
        .or_else(|| home.as_ref().map(|home| home.config_path()));
    let hub_path = home.as_ref().map(|home| home.hub_config_path());
    let hub = hub_path
        .as_ref()
        .and_then(|path| goble_core::config::HubConfig::load(path).ok().flatten());
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let fallback_config = std::path::PathBuf::from("~/.goble/config.toml");
    let fallback_hub = std::path::PathBuf::from("~/.goble/hub.toml");
    goble_core::config::SetupStatus::from_config(
        &config,
        config_path.as_deref().unwrap_or(&fallback_config),
        hub_path.as_deref().unwrap_or(&fallback_hub),
        hub.as_ref(),
        &env,
    )
}

/// Open a conversation whose first message is the setup brief for `target`.
///
/// The brief carries the current state, the providers and the exact
/// `goble-cli setup` commands, so the agent asks for the missing values and
/// writes them through the CLI rather than rewriting the config by hand.
pub(crate) fn open_setup_conversation(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    target: goble_core::config::SetupTarget,
) {
    let Some(desktop) = desktop else {
        return;
    };
    let cli = goble_core::binaries::goble_cli().display().to_string();
    let brief = setup_status(desktop).brief(target, &cli);
    let title = match target {
        goble_core::config::SetupTarget::Remote => "Remote setup",
        goble_core::config::SetupTarget::Hub => "Hub setup",
    };
    create_conversation_space(state, media, Some(desktop), title, None);
    let pane_id = state.active_pane_id;
    if !send_agent_prompt(state, Some(desktop), media, &brief, pane_id) {
        log::warn!("the setup conversation could not start a turn");
    }
}

/// Open a new space holding one agent pane over a conversation of its own,
/// titled `title`, in `medium` (or the environment currently selected when
/// none is named).
///
/// The tab is left unnamed — its label derives from the conversation it holds —
/// and the conversation belongs to the selected environment, so its card lands
/// in the matching sidebar folder. Shared by the sidebar's "New conversation"
/// row (with the subject typed there) and the topbar menu's "New Agent" (with
/// the placeholder): both open the same surface.
/// Complete the Create Project dialog for `target`: the composer binds the
/// active conversation, Conversations starts a new one, and Projects adopts the
/// folder as a workspace. All three persist the chosen directory.
fn complete_new_project(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    target: NewProjectTarget,
    path: String,
) {
    state.leave_content_pages();
    match target {
        NewProjectTarget::Composer => {
            state.set_active_pane_path(path.clone());
            if let (Some(chat), Some(desktop)) = (
                state.pane_conversation_id(state.active_pane_id),
                desktop.as_ref(),
            ) {
                if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                    log::warn!("set_chat_working_dir failed: {e}");
                }
            }
        }
        NewProjectTarget::Conversations => {
            create_conversation_space(state, media, desktop, NEW_CONVERSATION_TITLE, None);
            let pane = state.active_pane_id;
            state.set_active_pane_path(path.clone());
            if let (Some(chat), Some(desktop)) =
                (state.pane_conversation_id(pane), desktop.as_ref())
            {
                if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                    log::warn!("set_chat_working_dir failed: {e}");
                }
            }
        }
        NewProjectTarget::Projects => {
            let _ = state.add_workspace(&path, desktop.map(|desktop| &**desktop));
        }
    }
}

fn create_conversation_space(
    state: &mut UiState,
    media: &Rc<RefCell<MediaState>>,
    desktop: Option<&Arc<DesktopState>>,
    title: &str,
    medium: Option<&str>,
) {
    let desktop_state: Option<&DesktopState> = desktop.map(|desktop| &**desktop);
    let medium_id = match medium {
        Some(medium_id) => medium_id.to_string(),
        None => media.borrow().selected_medium_id().to_string(),
    };
    let routing = crate::media::medium_routing(&medium_id);
    // A space opened on a named environment brings that environment with it,
    // so the sidebar lists the conversations that belong to the new tab.
    let _ = media.borrow_mut().select_medium(&medium_id);
    let id = state.next_pane_id;
    state.next_pane_id += 1;
    // An unnamed space: its tab derives its label from what it holds — here the
    // conversation bound to its pane, so the tab reads `New Agent` until that
    // conversation has a subject.
    state.spaces.push(
        Space::unnamed(Pane::Leaf {
            id,
            kind: PaneKind::Chat,
        })
        .with_medium(medium_id.clone()),
    );
    state.active_space = state.spaces.len() - 1;
    state.active_pane_id = id;
    state.workspace_routing = Some(WorkspaceRouting::from_routing(routing));
    ensure_pane_hover(state, id);
    // A new conversation starts unbound: the project is chosen explicitly from
    // the composer's project pill, so it lands in the home workspace until
    // then (1346). A workspace row's New session sets its path immediately
    // after, overriding the fallback.
    let project_id = media.borrow().default_project_for_medium(&medium_id);
    let path = if title == NEW_CONVERSATION_TITLE {
        home_workspace_path()
    } else {
        default_pane_path(&project_id, desktop_state)
    };
    state.set_active_pane_path(path.clone());
    state.bind_pane_new_conversation_titled(id, title, desktop_state);
    if let Some(conversation_id) = state.pane_conversation_id(id) {
        // The conversation belongs to the selected environment — so its card
        // lands in the matching sidebar folder — and starts where its pane does,
        // which is what the card's directory says.
        if let Some(desktop) = desktop_state {
            if let Err(e) = desktop.set_chat_workspace_routing(&conversation_id, Some(routing)) {
                log::warn!("set_chat_workspace_routing failed: {e}");
            }
            if !path.trim().is_empty() {
                if let Err(e) = desktop.set_chat_working_dir(&conversation_id, &path) {
                    log::warn!("set_chat_working_dir failed: {e}");
                }
            }
        }
        // Bind it to the active pane (the new one) and load its empty
        // transcript, so the tab starts on a clean thread.
        state.bind_active_pane_conversation(conversation_id, desktop_state);
    }
    // A space opened on an environment whose conversations run on a worker holds
    // a viewer pane from the start: the conversation's shell is the worker's, so
    // the pane is never given a local terminal it would only have to be torn out
    // of (and never a pty process it should not have spawned). A local
    // environment keeps the agent pane it always had.
    if let Some(desktop) = desktop_state {
        state.adopt_routing(id, Some(WorkspaceRouting::from_routing(routing)), desktop);
    }
    open_pane_harness(state, id, desktop);
    state.refresh_space_labels();
    state.sync_active_view();
    if let Some(desktop) = desktop_state {
        state.refresh_from_desktop(desktop);
        state.save_panes(desktop);
    }
}

/// Open a new space whose default environment is `medium_id`: a fresh PTY pane
/// scoped to that medium's default project. The workspace has no conversation
/// until an agent turn runs in it. Shared by the topbar "+" menu and by the
/// remote-setup dialog, which opens the space after it configures the
/// environment the space asked for.
fn add_space_with_medium(
    state: &mut UiState,
    media: &Rc<RefCell<MediaState>>,
    desktop: Option<&DesktopState>,
    medium_id: &str,
) {
    let routing = crate::media::medium_routing(medium_id);
    let id = state.next_pane_id;
    state.next_pane_id += 1;
    state.spaces.push(
        Space::unnamed(Pane::Leaf {
            id,
            kind: PaneKind::Terminal,
        })
        .with_medium(medium_id.to_string()),
    );
    state.active_space = state.spaces.len() - 1;
    state.active_pane_id = id;
    state.workspace_routing = Some(WorkspaceRouting::from_routing(routing));
    // Make the chosen environment the active medium so the new space's turns
    // run there and the sidebar shows that environment's folders.
    let _ = media.borrow_mut().select_medium(medium_id);
    ensure_pane_hover(state, id);
    // No conversation is created here: the thread appears only once an agent
    // turn runs in the pane, so a new tab never leaves an empty "New
    // conversation" row behind.
    let project_id = media.borrow().default_project_for_medium(medium_id);
    let path = default_pane_path(&project_id, desktop);
    state.set_active_pane_path(path);
    state.refresh_space_labels();
    state.sync_active_view();
    if let Some(desktop) = desktop {
        state.save_panes(desktop);
    }
}

/// Fall back to the tab's environment for the turn route when the pane did not
/// name one of its own. A conversation's persisted routing is the pane's own
/// choice and wins; a tab whose fresh pane has no conversation yet routes where
/// the tab was opened.
fn adopt_space_routing(state: &mut UiState, index: usize) {
    if state.workspace_routing.is_some() {
        return;
    }
    let Some(medium_id) = state.spaces.get(index).map(|space| space.medium.clone()) else {
        return;
    };
    if !medium_id.trim().is_empty() {
        state.workspace_routing = Some(WorkspaceRouting::from_routing(
            crate::media::medium_routing(&medium_id),
        ));
    }
}

/// One git job the review pane can start. The commit carries the message the
/// bar held when the user pressed Commit.
enum GitJob {
    Commit(String),
    Push,
    CreatePr,
    Revert(String),
}

/// Run `job` in `cwd` on its own thread and put its word in `result`. A push
/// or a pull request waits on the network, so the frame must not.
fn spawn_git_job(cwd: String, job: GitJob, result: DiffGitResult) {
    std::thread::spawn(move || {
        let outcome = run_git_job(&cwd, job);
        if let Ok(mut slot) = result.lock() {
            *slot = Some(outcome);
        }
    });
}

fn run_git_job(cwd: &str, job: GitJob) -> Result<String, String> {
    match job {
        GitJob::Commit(message) => {
            let add = git(cwd, &["add", "-A"])?;
            if !add.status.success() {
                return Err(git_failure(&add));
            }
            let commit = git(cwd, &["commit", "-m", &message])?;
            if !commit.status.success() {
                return Err(git_failure(&commit));
            }
            Ok("Committed".to_string())
        }
        GitJob::Push => {
            push_branch(cwd)?;
            Ok("Pushed".to_string())
        }
        GitJob::CreatePr => {
            // `gh` asks a terminal where to push a branch that has no upstream,
            // and a worker has no terminal. Pushing first makes the branch's
            // remote explicit, so the pull request is the only question left.
            push_branch(cwd)?;
            let output = Command::new("gh")
                .current_dir(cwd)
                .args(["pr", "create", "--fill"])
                .output()
                .map_err(|error| format!("gh is not available: {error}"))?;
            if !output.status.success() {
                return Err(git_failure(&output));
            }
            Ok(first_line(&output.stdout).unwrap_or_else(|| "Pull request created".to_string()))
        }
        GitJob::Revert(path) => {
            let tracked = git(cwd, &["ls-files", "--error-unmatch", "--", &path])?;
            let output = if tracked.status.success() {
                git(cwd, &["checkout", "HEAD", "--", &path])?
            } else {
                // An untracked file has no `HEAD` version to restore; its whole
                // content is the change, so reverting removes it.
                git(cwd, &["clean", "-f", "--", &path])?
            };
            if !output.status.success() {
                return Err(git_failure(&output));
            }
            Ok(format!("Reverted {path}"))
        }
    }
}

/// Create a linked git worktree of the repository `cwd` sits in, under
/// `worktrees_root`, on a fresh branch. The current checkout is not touched:
/// `git worktree add` writes the repository's metadata and a second checkout.
/// The new worktree's absolute path is the success value.
pub(crate) fn create_linked_worktree(
    cwd: &str,
    worktrees_root: &std::path::Path,
) -> Result<String, String> {
    let root = crate::ui::pickers::repo_root(cwd)
        .ok_or_else(|| "the current folder is not a git repository".to_string())?;
    let repo_name = root
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "repo".to_string());
    let slug: String = repo_name
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    std::fs::create_dir_all(worktrees_root)
        .map_err(|error| format!("could not create the worktrees folder: {error}"))?;
    let root_text = root.to_string_lossy().to_string();
    for attempt in 0..64u32 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let dest = worktrees_root.join(format!("{slug}-{stamp}{suffix}"));
        if dest.exists() {
            continue;
        }
        let branch = format!("goble/{slug}-{stamp}{suffix}");
        let dest_text = dest.to_string_lossy().to_string();
        let output = git(
            &root_text,
            &["worktree", "add", "-b", &branch, &dest_text, "HEAD"],
        )?;
        if output.status.success() {
            return Ok(dest_text);
        }
        return Err(git_failure(&output));
    }
    Err("could not find a free worktree name".to_string())
}

/// Push the checked-out branch. A branch that was never pushed has no
/// upstream; the first push creates one. Any other refusal is reported as it
/// came.
fn push_branch(cwd: &str) -> Result<(), String> {
    let push = git(cwd, &["push"])?;
    if push.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&push.stderr);
    if !stderr.contains("no upstream") && !stderr.contains("set-upstream") {
        return Err(git_failure(&push));
    }
    let set = git(cwd, &["push", "--set-upstream", "origin", "HEAD"])?;
    if !set.status.success() {
        return Err(git_failure(&set));
    }
    Ok(())
}

fn git(cwd: &str, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("git")
        .arg("--no-optional-locks")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .map_err(|error| format!("git is not available: {error}"))
}

/// The one line a failure is reported by: the last non-empty line git wrote,
/// which is the reason rather than the hint above it.
fn git_failure(output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    last_line(&stderr)
        .or_else(|| last_line(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_else(|| "git failed".to_string())
}

fn first_line(bytes: &[u8]) -> Option<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

fn last_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Run the global search over the active pane's working directory and store the
/// rows. The query field calls this when the query changes, never per frame:
/// the search reads every file under the root, so it runs on the worker's own
/// thread and the frame collects the answer when it lands. Clearing the query
/// abandons a walk in flight and clears the results rather than searching for
/// nothing.
fn run_global_search(state: &mut UiState) {
    let query = state.global_search_query.clone();
    if query.trim().is_empty() {
        state.global_search_worker.cancel();
        state.global_search_rows.clear();
        state.global_search_searched = false;
        state.global_search_error = None;
        return;
    }
    let root = state.active_working_directory();
    state.global_search_worker.search(&root, &query);
    // Until the walk answers, the summary says it is still searching. The rows
    // of the previous query stay on screen meanwhile, so typing does not blank
    // the band on every keystroke.
    state.global_search_searched = false;
    state.global_search_error = None;
}

#[cfg(test)]
mod worktree_tests {
    use super::*;

    fn git(cwd: &std::path::Path, args: &[&str]) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    /// The branch menu's Work in a New Worktree row creates a linked checkout
    /// under the worktrees root and leaves the repository's current checkout
    /// on its original branch.
    #[test]
    fn a_new_worktree_leaves_the_checkout_untouched() {
        let dir = tempfile::tempdir().expect("temp dir");
        let repo = dir.path().join("fsd-carla");
        std::fs::create_dir_all(&repo).expect("repo dir");
        if !git(&repo, &["init", "--initial-branch=main"]) {
            return; // no git on this machine
        }
        if !git(
            &repo,
            &[
                "-c",
                "user.email=test@example.com",
                "-c",
                "user.name=Test",
                "commit",
                "--allow-empty",
                "-m",
                "init",
            ],
        ) {
            return;
        }
        let before = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("git head");
        let root = dir.path().join("worktrees");
        let worktree = create_linked_worktree(&repo.to_string_lossy(), &root)
            .expect("the worktree is created");
        let worktree = std::path::PathBuf::from(worktree);
        assert!(
            worktree.is_dir(),
            "the linked checkout exists: {worktree:?}"
        );
        assert!(
            worktree.join(".git").exists(),
            "the linked checkout has its own git pointer: {worktree:?}"
        );
        assert_ne!(worktree, repo, "the current checkout is not reused");

        // The original repository still points at main and the same commit.
        let branch = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["branch", "--show-current"])
            .output()
            .expect("git branch");
        assert_eq!(
            String::from_utf8_lossy(&branch.stdout).trim(),
            "main",
            "the current checkout is untouched"
        );
        let after = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("git head");
        assert_eq!(
            before.stdout, after.stdout,
            "the checkout's HEAD did not move"
        );
        assert!(git(&repo, &["worktree", "list"]));
    }
}
