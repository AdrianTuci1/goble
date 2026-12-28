//! Shell action bindings: one field of [`UiActions`] per
//! callback this surface owns. Moved verbatim from the former `make_actions`.

use super::asks::*;
use super::setup::*;
use super::*;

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

pub(super) struct ShellBindings {
    pub on_settings: Rc<RefCell<dyn FnMut()>>,
    pub on_open_models_settings: Rc<RefCell<dyn FnMut()>>,
    pub on_add_model: Rc<RefCell<dyn FnMut()>>,
    pub on_close_settings_overlay: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_side_panel_maximized: Rc<RefCell<dyn FnMut()>>,
    pub on_side_tab: Rc<RefCell<dyn FnMut(SideTabAction)>>,
    pub settings: crate::ui::settings::SettingsActions,
    pub on_onboarding: Rc<RefCell<dyn FnMut(OnboardingAction)>>,
    pub on_setup_remote_with_agent: Rc<RefCell<dyn FnMut()>>,
    pub on_setup_hub_with_agent: Rc<RefCell<dyn FnMut()>>,
    pub on_open_remote_settings: Rc<RefCell<dyn FnMut()>>,
    pub on_projects: Rc<RefCell<dyn FnMut()>>,
    pub on_workflows: Rc<RefCell<dyn FnMut()>>,
    pub on_executions: Rc<RefCell<dyn FnMut()>>,
    pub on_timeline: Rc<RefCell<dyn FnMut()>>,
    pub on_costs: Rc<RefCell<dyn FnMut()>>,
    pub on_mcps: Rc<RefCell<dyn FnMut()>>,
    pub on_plugins: Rc<RefCell<dyn FnMut()>>,
    pub on_open_crons: Rc<RefCell<dyn FnMut()>>,
    pub on_close_crons: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_workflow_view: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_shortcuts_help: Rc<RefCell<dyn FnMut()>>,
    pub on_close_shortcuts_help: Rc<RefCell<dyn FnMut()>>,
    pub on_shortcuts_help_type: Rc<RefCell<dyn FnMut(char)>>,
    pub on_shortcuts_help_backspace: Rc<RefCell<dyn FnMut()>>,
    pub on_shortcuts_help_clear_filter: Rc<RefCell<dyn FnMut()>>,
    pub on_shortcuts_help_escape: Rc<RefCell<dyn FnMut()>>,
    pub on_shortcuts_help_move: Rc<RefCell<dyn FnMut(i32)>>,
    pub on_toggle_right_sidebar: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_fullscreen: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_pane_maximized: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_cron_create: Rc<RefCell<dyn FnMut()>>,
    pub on_cron_delete: Rc<RefCell<dyn FnMut(String)>>,
    pub on_cron_trigger: Rc<RefCell<dyn FnMut(String)>>,
    pub on_cron_toggle: Rc<RefCell<dyn FnMut(String, bool)>>,
    pub on_toggle_automations: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_customizations: Rc<RefCell<dyn FnMut()>>,
    pub on_sidebar_drag_start: Rc<RefCell<dyn FnMut(f32)>>,
    pub on_sidebar_drag_move: Rc<RefCell<dyn FnMut(f32)>>,
    pub on_sidebar_drag_end: Rc<RefCell<dyn FnMut()>>,
    pub on_side_split_drag_start: Rc<RefCell<dyn FnMut()>>,
    pub on_side_split_drag_move: Rc<RefCell<dyn FnMut(f32)>>,
    pub on_side_split_drag_end: Rc<RefCell<dyn FnMut()>>,
    pub on_content_lane_drag_start: Rc<RefCell<dyn FnMut(u64, f32, LaneEdge, f32, f32)>>,
    pub on_content_lane_drag_move: Rc<RefCell<dyn FnMut(f32)>>,
    pub on_content_lane_drag_end: Rc<RefCell<dyn FnMut()>>,
    pub on_split_right: Rc<RefCell<dyn FnMut()>>,
    pub on_split_down: Rc<RefCell<dyn FnMut()>>,
    pub on_cycle_layout: Rc<RefCell<dyn FnMut()>>,
    pub on_float_start: Rc<RefCell<dyn FnMut(u64, FloatingDragMode, Vector2F, Vector2F)>>,
    pub on_float_rect: Rc<RefCell<dyn FnMut(u64, PaneRect)>>,
    pub on_float_rect_end: Rc<RefCell<dyn FnMut()>>,
    pub on_float_minimize: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_float_restore: Rc<RefCell<dyn FnMut(u64)>>,
    pub on_open_ssh_host_picker: Rc<RefCell<dyn FnMut()>>,
    pub on_open_ssh_target: Rc<RefCell<dyn FnMut()>>,
    pub on_close_ssh_target: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_target_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_ssh_target_focus: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_ssh_choose_config: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_target_connect: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_pick_config_host: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_close_ssh_host_picker: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_host_move: Rc<RefCell<dyn FnMut(i32)>>,
    pub on_ssh_host_pick: Rc<RefCell<dyn FnMut(usize)>>,
    pub on_ssh_reconnect: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_reconnect_dismiss: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_switch_to_this_computer: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_stop_server: Rc<RefCell<dyn FnMut()>>,
    pub on_ssh_retry: Rc<RefCell<dyn FnMut()>>,
}

pub(super) fn bindings(ctx: &MakeContext<'_>) -> ShellBindings {
    let state = Rc::clone(ctx.state);
    let desktop = ctx.desktop.clone();
    let media = Rc::clone(ctx.media);
    let window_control = ctx.window_control.clone();
    let on_settings = Rc::clone(&state);
    let on_close_settings_overlay = Rc::clone(&state);
    let on_toggle_side_panel_maximized = Rc::clone(&state);
    let on_side_tab = Rc::clone(&state);
    let on_setup_remote_with_agent = Rc::clone(&state);
    let desktop_setup_remote_with_agent = desktop.clone();
    let media_setup_remote_with_agent = Rc::clone(&media);
    let on_setup_hub_with_agent = Rc::clone(&state);
    let desktop_setup_hub_with_agent = desktop.clone();
    let media_setup_hub_with_agent = Rc::clone(&media);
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
    let on_ssh_switch_to_this_computer = Rc::clone(&state);
    let on_ssh_stop_server = Rc::clone(&state);
    let on_ssh_retry = Rc::clone(&state);
    let on_onboarding_state = Rc::clone(&state);
    let on_open_models_settings = Rc::clone(&state);
    let on_add_model = Rc::clone(&state);
    let on_open_remote_settings = Rc::clone(&state);
    let desktop_side_tab = desktop.clone();
    let desktop_side_split_end = desktop.clone();
    let desktop_onboarding = desktop.clone();
    let desktop_cron_create = desktop.clone();
    let desktop_cron_delete = desktop.clone();
    let desktop_cron_trigger = desktop.clone();
    let desktop_open_remote_settings = desktop.clone();
    let desktop_split_right = desktop.clone();
    let desktop_split_down = desktop.clone();
    let desktop_cycle_layout = desktop.clone();
    let desktop_float_rect_end = desktop.clone();
    let desktop_float_minimize = desktop.clone();
    let desktop_float_restore = desktop.clone();
    let desktop_ssh_host = desktop.clone();
    let desktop_ssh_target = desktop.clone();
    let desktop_ssh_reconnect = desktop.clone();
    let desktop_ssh_switch = desktop.clone();
    let media_split_right = Rc::clone(&media);
    let media_split_down = Rc::clone(&media);
    let media_ssh_host = Rc::clone(&media);
    let media_ssh_target = Rc::clone(&media);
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

    ShellBindings {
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
            let mut state = on_open_models_settings.borrow_mut();
            state.leave_content_pages();
            state.settings.page = crate::ui::SettingsCategory::Providers;
            state.settings_overlay_open = true;
            state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            state.settings.focused_field = None;
        })),
        on_add_model: Rc::new(RefCell::new(move || {
            let mut state = on_add_model.borrow_mut();
            state.leave_content_pages();
            state.settings.page = crate::ui::SettingsCategory::Providers;
            state.settings_overlay_open = true;
            let models = state.settings.models();
            state.settings.form = Some(crate::ui::settings::SettingsForm::Model(Box::new(
                crate::ui::settings::ModelForm::add_for(&models),
            )));
            state.settings.drafts.retain(|key, _| !key.starts_with("model-form."));
            state.settings.region = crate::ui::settings::SettingsRegion::Sheet;
            state.settings.sheet_row = 0;
            state.settings.focused_field = None;
            state.settings.theme_select_open = false;
            state.settings.sheet_scroll.borrow_mut().reset();
        })),
        on_close_settings_overlay: Rc::new(RefCell::new(move || {
            let mut state = on_close_settings_overlay.borrow_mut();
            state.settings_overlay_open = false;
            state.settings.environment_modal = None;
        })),
        on_toggle_side_panel_maximized: Rc::new(RefCell::new(move || {
            let mut state = on_toggle_side_panel_maximized.borrow_mut();
            state.side_panel_maximized = !state.side_panel_maximized;
            // Restoring the split hides the floating side composer (when the
            // panel is not on the Side Question tab); release its focus so the
            // main pane's keyboard is not left locked out.
            if !state.side_panel_maximized
                && state.active_side_tab_kind() != crate::state::SideTabKind::Agent
            {
                state.side_composer_focused = false;
            }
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
                SideTabAction::Add(kind) => {
                    state.add_side_tab(kind);
                    // The main-panel Overview's Terminal row opens the side
                    // panel's Terminal tab; bring the panel forward when it
                    // was collapsed. The side panel's own launcher already has
                    // it open, so this is a no-op there.
                    if kind == crate::state::SideTabKind::Terminal
                        && !state.right_sidebar_open
                    {
                        state.right_sidebar_open = true;
                        state.start_side_panel_animation();
                    }
                }
                SideTabAction::Cycle(step) => state.cycle_side_tab(step),
                SideTabAction::ToggleRail => {
                    state.side_rail_open = !state.side_rail_open;
                }
                SideTabAction::SelectTerminal(pane_id) => {
                    state.select_side_terminal(pane_id);
                }
                SideTabAction::OpenTaskOutput(task_id) => {
                    state.open_side_task_output(task_id);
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
                    let conversation = state
                        .pane_sessions
                        .get(&crate::state::SIDE_AGENT_PANE_ID)
                        .map(|session| session.conversation_id.clone())
                        .filter(|conversation| !conversation.trim().is_empty());
                    let remote_project = conversation
                        .as_deref()
                        .and_then(|conversation| {
                            desktop_side_tab
                                .as_ref()
                                .and_then(|desktop| desktop.remote_project_for_chat(conversation))
                        });
                    if state.delete_side_question(desktop_side_tab.as_deref()) {
                        if let (Some(desktop), Some(project)) =
                            (desktop_side_tab.as_ref(), remote_project)
                        {
                            spawn_remote_release(Arc::clone(desktop), project);
                        }
                    }
                }
                SideTabAction::ShowSideQuestionOrigin => {
                    state.show_side_question_origin(desktop_side_tab.as_deref());
                }
                SideTabAction::InsertSideQuestionIntoMain => {
                    state.insert_side_question_into_main();
                }
            }
            // The Terminal tab mounts the live grid: make sure its one
            // attached terminal exists before that surface reads it. The
            // attachment is remembered, so re-opening the tab focuses the
            // same shell instead of starting another.
            if state.active_side_tab_kind() == crate::state::SideTabKind::Terminal {
                state.ensure_side_terminal();
            }
            if let Some(desktop) = desktop_side_tab.as_deref() {
                state.persist_current_side_panel(desktop);
            }
        })),
        settings: crate::actions::settings_actions::make_settings_actions(
            Rc::clone(&state),
            desktop.clone(),
            Rc::clone(&media),
        ),
        on_onboarding: action_onboarding.clone(),
        // The settings tab's one dispatch. Every page row, field commit, dialog
        // and key gesture goes through it; `settings_actions.rs` is the single
        // call site for the file-backed settings service.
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
            } else {
                // Closing the panel hides its composer: it must not keep the
                // keyboard captured from the main panes.
                state.side_composer_focused = false;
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
            // Split-right REPLACES the side panel: the two never coexist. The
            // panel closes in the same frame the split opens, so the topbar's
            // trailing column belongs to the secondary pane (X only), not to
            // the panel's tab strip/maximize/toggle.
            if state.right_sidebar_open || state.side_panel_anim.is_some() {
                state.right_sidebar_open = false;
                state.side_panel_maximized = false;
                state.side_panel_anim = None;
                state.side_composer_focused = false;
            }
            // The new pane is an agent chat pane: the main-work-area terminal
            // pane is gone, so a split right opens the same conversation
            // surface a split down does.
            split_active_pane(
                &mut state,
                SplitDir::Horizontal,
                desktop_split_right.as_ref(),
                &media,
                PaneKind::Chat,
            );
            drop(media);
            if let Some(desktop) = &desktop_split_right {
                state.save_panes(desktop);
            }
        })),
        on_split_down: Rc::new(RefCell::new(move || {
            let (mut state, media) = (on_split_down.borrow_mut(), media_split_down.borrow());
            // A stacked split opens a chat pane: the interactive terminal
            // lives only in the side panel.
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
        on_open_ssh_host_picker: Rc::new(RefCell::new(move || {
            let mut state = on_open_ssh_host_picker.borrow_mut();
            state.reload_saved_hosts();
            state.ssh_host_picker_index = 0;
            state.ssh_host_picker_open = true;
            state.command_palette_open = false;
        })),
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
            match goble_ui::platform::current::pick(
                goble_ui::platform::current::PickRequest::Files { multiple: false },
            ) {
                goble_ui::platform::current::PickOutcome::Picked(paths) => {
                    if let Some(path) = paths.into_iter().next() {
                        on_ssh_choose_config.borrow_mut().choose_ssh_config(path);
                    }
                }
                goble_ui::platform::current::PickOutcome::Cancelled => {}
                goble_ui::platform::current::PickOutcome::Unavailable => {
                    crate::actions::picker::report_unavailable(
                        &mut on_ssh_choose_config.borrow_mut(),
                        "file",
                    );
                }
            }
        })),
        on_ssh_target_connect: {
            let desktop = desktop_ssh_target.clone();
            Rc::new(RefCell::new(move || {
                let mut state = on_ssh_target_connect.borrow_mut();
                if let Some(host) = state.connect_ssh_target(desktop.as_deref()) {
                    let label = state.ssh_target_label(&host);
                    if let Err(error) = state.request_ssh_window(host, label) {
                        log::warn!("{error}");
                    }
                }
            }))
        },
        on_ssh_pick_config_host: {
            let desktop = desktop_ssh_target.clone();
            Rc::new(RefCell::new(move |index: usize| {
                let mut state = on_ssh_pick_config_host.borrow_mut();
                if let Some(host) = state.pick_ssh_config_host(index, desktop.as_deref()) {
                    let label = host.name.clone();
                    if let Err(error) = state.request_ssh_window(host, label) {
                        log::warn!("{error}");
                    }
                }
            }))
        },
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
            let _ = &desktop_ssh_host;
            let _ = &media_ssh_host;
            if let Some(host) = host {
                let label = host.name.clone();
                if let Err(error) = state.request_ssh_window(host, label) {
                    log::warn!("{error}");
                }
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
        on_ssh_switch_to_this_computer: {
            let desktop = desktop_ssh_switch.clone();
            Rc::new(RefCell::new(move || {
                on_ssh_switch_to_this_computer
                    .borrow_mut()
                    .switch_ssh_to_this_computer(desktop.as_deref());
            }))
        },
        on_ssh_stop_server: Rc::new(RefCell::new(move || {
            on_ssh_stop_server.borrow_mut().stop_ssh_server();
        })),
        on_ssh_retry: Rc::new(RefCell::new(move || {
            on_ssh_retry.borrow_mut().retry_ssh_connection();
        })),
        // A line typed straight into the grid reaches the shell without the
        // rich input bar, so the SSH binding is read here too. A line that names
        // a TUI harness is a harness launch like any other: it takes its
        // conversation and its agent view opens on it, rather than leaving the
        // user looking at the CLI's own screen. A harness this machine does not
        // have stays a shell line, so the shell's own `command not found`
        // answers it instead of a surface for a program that is not there.
    }
}
