//! Action wiring, split by surface: each group module owns the [`UiActions`]
//! callbacks for one part of the app and returns them as a bindings struct.
//! `make_actions` assembles the full set; the helpers below keep the shared
//! space, setup, git and search behavior out of the groups.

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
    MediaPreviewAction, SideTabAction, SideTabKind, SpaceMenu, SpacePressRun,
    UiState, MULTI_CLICK_INTERVAL_MS, NEW_CONVERSATION_TITLE,
};
use crate::terminal::{classify_input, InputClass};
use crate::ui::pickers::{change_directory_command, checkout_branch_command};
use crate::ui::{
    AgentDashboardAction, AppTab, ArchivedFilter, CronEntry, DiffPanelAction, FileMenuAction,
    FloatingDrag, FloatingDragMode, LayoutKind, NavDir, NewProjectAction, NewProjectResource,
    NewProjectTarget, OnboardingAction, Pane, PaneDropTarget, PaneKind, PaneRect, SideChatAction,
    SidebarView, Space, SplitDir, TabMenuAction, UiActions, WorkspaceRouting,
};

mod chat;
mod panels;
mod settings;
mod shell;
mod terminal;

mod asks;
mod git;
mod search;
mod setup;
mod spaces;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use crate::state::DiffReviewState;

pub(crate) use setup::open_setup_conversation;

/// The handles every action group clones from.
struct MakeContext<'a> {
    state: &'a Rc<RefCell<UiState>>,
    desktop: &'a Option<Arc<DesktopState>>,
    media: &'a Rc<RefCell<MediaState>>,
    window_control: &'a WindowControl,
}

/// Build every callback the view tree dispatches through.
pub fn make_actions(
    state: Rc<RefCell<UiState>>,
    desktop: Option<Arc<DesktopState>>,
    media: Rc<RefCell<MediaState>>,
    window_control: WindowControl,
    ui_zoom: Rc<RefCell<f32>>,
) -> UiActions {
    let context = MakeContext {
        state: &state,
        desktop: &desktop,
        media: &media,
        window_control: &window_control,
    };
    // Kept in the public signature for callers; no action group reads it.
    let _ = ui_zoom;
    let chat = chat::bindings(&context);
    let panels = panels::bindings(&context);
    let shell = shell::bindings(&context);
    let terminal = terminal::bindings(&context);
    let settings = settings::bindings(&context);

    UiActions {
        on_search_change: chat.on_search_change,
        on_search_focus_change: chat.on_search_focus_change,
        on_create_change: chat.on_create_change,
        on_create_focus_change: chat.on_create_focus_change,
        on_create_submit: chat.on_create_submit,
        on_select_conversation: chat.on_select_conversation,
        on_select_tab: chat.on_select_tab,
        on_composer_change: chat.on_composer_change,
        on_composer_focus_change: chat.on_composer_focus_change,
        on_side_chat: chat.on_side_chat,
        on_send_message: chat.on_send_message,
        on_load_older: chat.on_load_older,
        on_agent_prompt: chat.on_agent_prompt,
        on_cmd_enter: chat.on_cmd_enter,
        on_send_to_cloud: chat.on_send_to_cloud,
        on_slash_move: chat.on_slash_move,
        on_slash_close: chat.on_slash_close,
        on_slash_dismiss: chat.on_slash_dismiss,
        on_composer_insert: chat.on_composer_insert,
        on_composer_insert_block: chat.on_composer_insert_block,
        on_attach: chat.on_attach,
        on_voice: chat.on_voice,
        on_select_model: chat.on_select_model,
        on_model_select: chat.on_model_select,
        on_thinking_select: chat.on_thinking_select,
        on_select_harness: chat.on_select_harness,
        on_select_dir: chat.on_select_dir,
        on_select_branch: chat.on_select_branch,
        on_copy: chat.on_copy,
        on_copy_terminal: chat.on_copy_terminal,
        on_clear_transcript: chat.on_clear_transcript,
        on_stop: chat.on_stop,
        on_open_sub_agent: chat.on_open_sub_agent,
        on_stop_sub_agent: chat.on_stop_sub_agent,
        on_stop_running_work: chat.on_stop_running_work,
        on_open_running_work: chat.on_open_running_work,
        on_close_sub_agent: chat.on_close_sub_agent,
        on_send_sub_agent_message: chat.on_send_sub_agent_message,
        on_toggle_work_section: chat.on_toggle_work_section,
        on_show_all_work_section: chat.on_show_all_work_section,
        on_open_workflow_run: chat.on_open_workflow_run,
        on_select_workflow_run: chat.on_select_workflow_run,
        on_close_workflow_view: chat.on_close_workflow_view,
        on_answer_ask: chat.on_answer_ask,
        on_skip_ask: chat.on_skip_ask,
        on_command_decision: chat.on_command_decision,
        on_toggle_auto_approve: chat.on_toggle_auto_approve,
        on_toggle_agent_teamwork: chat.on_toggle_agent_teamwork,
        on_select_approval_mode: chat.on_select_approval_mode,
        on_toggle_vim_mode: chat.on_toggle_vim_mode,
        on_toggle_auto_save_on_close: chat.on_toggle_auto_save_on_close,
        on_fork_conversation: chat.on_fork_conversation,
        clipboard: chat.clipboard,
        on_set_pane_harness_mode: chat.on_set_pane_harness_mode,
        on_show_pane_terminal: chat.on_show_pane_terminal,
        on_toggle_terminal_dock: chat.on_toggle_terminal_dock,
        on_terminal_dock_height: chat.on_terminal_dock_height,
        on_open_agent_view: chat.on_open_agent_view,
        on_send_queued: chat.on_send_queued,
        on_edit_queued: chat.on_edit_queued,
        on_delete_queued: chat.on_delete_queued,
        on_toggle_queued_collapsed: chat.on_toggle_queued_collapsed,
        on_dismiss_side_insert: chat.on_dismiss_side_insert,
        on_menu: panels.on_menu,
        on_inbox: panels.on_inbox,
        on_close_inbox: panels.on_close_inbox,
        on_inbox_move: panels.on_inbox_move,
        on_inbox_ack: panels.on_inbox_ack,
        on_inbox_ack_all: panels.on_inbox_ack_all,
        on_inbox_jump: panels.on_inbox_jump,
        on_inbox_jump_to: panels.on_inbox_jump_to,
        on_announcement_jump: panels.on_announcement_jump,
        on_announcement_dismiss: panels.on_announcement_dismiss,
        on_agent_dashboard: panels.on_agent_dashboard,
        on_settings: shell.on_settings,
        on_open_models_settings: shell.on_open_models_settings,
        on_add_model: shell.on_add_model,
        on_close_settings_overlay: shell.on_close_settings_overlay,
        on_toggle_side_panel_maximized: shell.on_toggle_side_panel_maximized,
        on_side_tab: shell.on_side_tab,
        settings: shell.settings,
        on_toggle_sidebar: panels.on_toggle_sidebar,
        on_nav_back: panels.on_nav_back,
        on_nav_forward: panels.on_nav_forward,
        on_diff_panel: panels.on_diff_panel,
        on_file_menu: panels.on_file_menu,
        on_file_menu_action: panels.on_file_menu_action,
        on_file_menu_close: panels.on_file_menu_close,
        on_media_preview: panels.on_media_preview,
        on_toggle_markdown_preview: panels.on_toggle_markdown_preview,
        on_toggle_conversations_expanded: panels.on_toggle_conversations_expanded,
        on_select_sidebar_view: panels.on_select_sidebar_view,
        on_toggle_section: panels.on_toggle_section,
        on_toggle_overview_see_all: panels.on_toggle_overview_see_all,
        on_open_overview_section_page: panels.on_open_overview_section_page,
        on_close_overview_section_page: panels.on_close_overview_section_page,
        on_toggle_overview_section: panels.on_toggle_overview_section,
        on_toggle_star: panels.on_toggle_star,
        on_session_rename_start: panels.on_session_rename_start,
        on_inline_title_rename: panels.on_inline_title_rename,
        on_session_rename_draft: panels.on_session_rename_draft,
        on_session_rename_caret: panels.on_session_rename_caret,
        on_session_rename_commit: panels.on_session_rename_commit,
        on_session_rename_cancel: panels.on_session_rename_cancel,
        on_fork_conversation_by_id: panels.on_fork_conversation_by_id,
        on_copy_conversation_id: panels.on_copy_conversation_id,
        on_copy_menu_value: panels.on_copy_menu_value,
        on_archive_conversation: panels.on_archive_conversation,
        on_unarchive_conversation: panels.on_unarchive_conversation,
        on_archive_confirm: panels.on_archive_confirm,
        on_archive_cancel: panels.on_archive_cancel,
        on_archived_filter_change: panels.on_archived_filter_change,
        on_add_workspace: panels.on_add_workspace,
        on_bind_project: panels.on_bind_project,
        on_new_project_conversation: panels.on_new_project_conversation,
        on_clear_project: panels.on_clear_project,
        on_new_project: panels.on_new_project,
        on_sidebar_workspace_new_session: panels.on_sidebar_workspace_new_session,
        on_sidebar_workspace_rename_start: panels.on_sidebar_workspace_rename_start,
        on_sidebar_workspace_rename_draft: panels.on_sidebar_workspace_rename_draft,
        on_sidebar_workspace_rename_commit: panels.on_sidebar_workspace_rename_commit,
        on_sidebar_workspace_rename_cancel: panels.on_sidebar_workspace_rename_cancel,
        on_sidebar_workspace_show_in_finder: panels.on_sidebar_workspace_show_in_finder,
        on_sidebar_workspace_delete: panels.on_sidebar_workspace_delete,
        on_sidebar_workspace_menu: panels.on_sidebar_workspace_menu,
        on_toast_dismiss: panels.on_toast_dismiss,
        on_toggle_explorer_dir: panels.on_toggle_explorer_dir,
        on_toggle_explorer_all: panels.on_toggle_explorer_all,
        on_explorer_file_click: panels.on_explorer_file_click,
        on_open_file_side: panels.on_open_file_side,
        on_open_file_from_chat: panels.on_open_file_from_chat,
        on_reveal_side_folder: panels.on_reveal_side_folder,
        on_open_artifact: panels.on_open_artifact,
        on_open_skill: panels.on_open_skill,
        on_open_files_tab: panels.on_open_files_tab,
        on_file_spotlight: panels.on_file_spotlight,
        on_toggle_side_file_tree: panels.on_toggle_side_file_tree,
        on_file_find: panels.on_file_find,
        on_open_explorer: panels.on_open_explorer,
        on_open_file_floating: panels.on_open_file_floating,
        on_dock_float: panels.on_dock_float,
        review_views: chat.review_views,
        on_spotlight: chat.on_spotlight,
        on_global_search_change: panels.on_global_search_change,
        on_global_search_focus_change: panels.on_global_search_focus_change,
        on_workspace_click: panels.on_workspace_click,
        on_space_menu: panels.on_space_menu,
        on_space_menu_close: panels.on_space_menu_close,
        on_space_menu_action: panels.on_space_menu_action,
        on_space_rename_change: panels.on_space_rename_change,
        on_space_rename_focus: panels.on_space_rename_focus,
        on_space_rename_commit: panels.on_space_rename_commit,
        on_space_rename_cancel: panels.on_space_rename_cancel,
        on_onboarding: shell.on_onboarding,
        on_setup_remote_with_agent: shell.on_setup_remote_with_agent,
        on_setup_hub_with_agent: shell.on_setup_hub_with_agent,
        on_open_remote_settings: shell.on_open_remote_settings,
        on_projects: shell.on_projects,
        on_workflows: shell.on_workflows,
        on_executions: shell.on_executions,
        on_timeline: shell.on_timeline,
        on_costs: shell.on_costs,
        on_mcps: shell.on_mcps,
        on_plugins: shell.on_plugins,
        on_open_crons: shell.on_open_crons,
        on_close_crons: shell.on_close_crons,
        on_toggle_workflow_view: shell.on_toggle_workflow_view,
        on_toggle_shortcuts_help: shell.on_toggle_shortcuts_help,
        on_close_shortcuts_help: shell.on_close_shortcuts_help,
        on_shortcuts_help_type: shell.on_shortcuts_help_type,
        on_shortcuts_help_backspace: shell.on_shortcuts_help_backspace,
        on_shortcuts_help_clear_filter: shell.on_shortcuts_help_clear_filter,
        on_shortcuts_help_escape: shell.on_shortcuts_help_escape,
        on_shortcuts_help_move: shell.on_shortcuts_help_move,
        on_toggle_right_sidebar: shell.on_toggle_right_sidebar,
        on_toggle_fullscreen: shell.on_toggle_fullscreen,
        on_toggle_pane_maximized: shell.on_toggle_pane_maximized,
        on_cron_create: shell.on_cron_create,
        on_cron_delete: shell.on_cron_delete,
        on_cron_trigger: shell.on_cron_trigger,
        on_cron_toggle: shell.on_cron_toggle,
        on_toggle_automations: shell.on_toggle_automations,
        on_toggle_customizations: shell.on_toggle_customizations,
        on_sidebar_drag_start: shell.on_sidebar_drag_start,
        on_sidebar_drag_move: shell.on_sidebar_drag_move,
        on_sidebar_drag_end: shell.on_sidebar_drag_end,
        on_side_split_drag_start: shell.on_side_split_drag_start,
        on_side_split_drag_move: shell.on_side_split_drag_move,
        on_side_split_drag_end: shell.on_side_split_drag_end,
        on_content_lane_drag_start: shell.on_content_lane_drag_start,
        on_content_lane_drag_move: shell.on_content_lane_drag_move,
        on_content_lane_drag_end: shell.on_content_lane_drag_end,
        on_split_right: shell.on_split_right,
        on_split_down: shell.on_split_down,
        on_cycle_layout: shell.on_cycle_layout,
        on_float_start: shell.on_float_start,
        on_float_rect: shell.on_float_rect,
        on_float_rect_end: shell.on_float_rect_end,
        on_float_minimize: shell.on_float_minimize,
        on_float_restore: shell.on_float_restore,
        on_open_ssh_host_picker: shell.on_open_ssh_host_picker,
        on_open_ssh_target: shell.on_open_ssh_target,
        on_close_ssh_target: shell.on_close_ssh_target,
        on_ssh_target_change: shell.on_ssh_target_change,
        on_ssh_target_focus: shell.on_ssh_target_focus,
        on_ssh_choose_config: shell.on_ssh_choose_config,
        on_ssh_target_connect: shell.on_ssh_target_connect,
        on_ssh_pick_config_host: shell.on_ssh_pick_config_host,
        on_close_ssh_host_picker: shell.on_close_ssh_host_picker,
        on_ssh_host_move: shell.on_ssh_host_move,
        on_ssh_host_pick: shell.on_ssh_host_pick,
        on_shell_line: terminal.on_shell_line,
        on_ssh_reconnect: shell.on_ssh_reconnect,
        on_ssh_reconnect_dismiss: shell.on_ssh_reconnect_dismiss,
        on_ssh_switch_to_this_computer: shell.on_ssh_switch_to_this_computer,
        on_ssh_stop_server: shell.on_ssh_stop_server,
        on_ssh_retry: shell.on_ssh_retry,
        on_close_pane: terminal.on_close_pane,
        on_close_unsaved_save: terminal.on_close_unsaved_save,
        on_close_unsaved_discard: terminal.on_close_unsaved_discard,
        on_close_unsaved_cancel: terminal.on_close_unsaved_cancel,
        on_new_terminal: terminal.on_new_terminal,
        on_terminal_command: terminal.on_terminal_command,
        on_run_shell_command: terminal.on_run_shell_command,
        on_launch_tui_agent: terminal.on_launch_tui_agent,
        on_select_space: terminal.on_select_space,
        on_switch_space: terminal.on_switch_space,
        on_add_space: terminal.on_add_space,
        on_close_space: terminal.on_close_space,
        on_add_space_with_medium: terminal.on_add_space_with_medium,
        on_add_agent_space: terminal.on_add_agent_space,
        on_new_cloud_agent: terminal.on_new_cloud_agent,
        on_open_add_medium: terminal.on_open_add_medium,
        on_add_medium_draft_change: terminal.on_add_medium_draft_change,
        on_add_medium_focus_change: terminal.on_add_medium_focus_change,
        on_add_medium_close: terminal.on_add_medium_close,
        on_space_press: terminal.on_space_press,
        on_space_hover: terminal.on_space_hover,
        on_space_reorder: terminal.on_space_reorder,
        on_space_release: terminal.on_space_release,
        on_pane_activate: terminal.on_pane_activate,
        on_pane_navigate: terminal.on_pane_navigate,
        on_pane_drag_start: terminal.on_pane_drag_start,
        on_pane_drag_move: terminal.on_pane_drag_move,
        on_pane_drag_end: terminal.on_pane_drag_end,
        on_pane_lift: terminal.on_pane_lift,
        on_pane_lift_move: terminal.on_pane_lift_move,
        on_pane_drop: terminal.on_pane_drop,
        on_agent_delete: terminal.on_agent_delete,
        on_settings_back: settings.on_settings_back,
        on_toggle_dark_mode: settings.on_toggle_dark_mode,
        on_set_theme_primary: settings.on_set_theme_primary,
        on_set_theme_secondary: settings.on_set_theme_secondary,
        on_set_theme_accent: settings.on_set_theme_accent,
        on_set_theme_bg: settings.on_set_theme_bg,
        on_set_theme_surface: settings.on_set_theme_surface,
        on_set_theme_preset: settings.on_set_theme_preset,
        on_save_llm: settings.on_save_llm,
        on_add_worker: settings.on_add_worker,
        on_remove_worker: settings.on_remove_worker,
        on_open_url: settings.on_open_url,
        on_config_llm_key: settings.on_config_llm_key,
        on_open_config_file: settings.on_open_config_file,
        on_file_chip_select: settings.on_file_chip_select,
        on_file_chip_close: settings.on_file_chip_close,
        on_choose_workspace: settings.on_choose_workspace,
        on_close_llm_dialog: settings.on_close_llm_dialog,
        on_dismiss_llm_key_banner: settings.on_dismiss_llm_key_banner,
        on_dismiss_workspace_choice: settings.on_dismiss_workspace_choice,
        on_dismiss_onboarding_tip: settings.on_dismiss_onboarding_tip,
        on_toggle_command_palette: settings.on_toggle_command_palette,
        on_close_command_palette: settings.on_close_command_palette,
        on_command_palette_change: settings.on_command_palette_change,
        on_command_palette_move: settings.on_command_palette_move,
    }
}
