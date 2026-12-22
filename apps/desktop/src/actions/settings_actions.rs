//! The settings surface's one dispatch: the single call site for the
//! file-backed settings service.
//!
//! `make_settings_actions` builds the closure the settings tab's [`SettingsActions`]
//! holds; every rail row, control, field commit, form button and key gesture goes
//! through it. The work is split in three:
//!
//! 1. **Navigation and focus** mutate [`SettingsUiState`](crate::ui::settings::SettingsUiState)
//!    only, and resolve the page's row order from the same page model the
//!    renderer draws ([`crate::ui::settings::pages::page_model`]).
//! 2. **Scalar rows** build a path-op batch (`ConfigOp::set`/`unset`) and call
//!    `DesktopState::apply_setting_ops` with the revision the page rendered from.
//!    A stale revision is surfaced as the conflict notice, never overwritten.
//! 3. **Collections** (models, connectors, hosts, environments, vault, updates)
//!    call the service's own CRUD/probe/test functions, so the file and the
//!    runtime registry stay in step.
//!
//! Every error reaches the page as a sentence; a success replaces the view with
//! the fresh projection the service returned, so the revision held is always the
//! one on disk.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::config::{
    ConfigError, ConfigFile, ConfigOp, ConfigRevision, ConfigValue, RemoteMode,
};
use goble_desktop_service::state::{
    HarnessDraft, HostDraft, McpDraft, McpTransportDraft, ModelDraft, ModelProbeDraft,
};
use goble_desktop_service::DesktopState;

use crate::state::UiState;
use crate::ui::settings::fields;
use crate::ui::settings::model::ControlModel;
use crate::ui::settings::pages;
use crate::ui::settings::state::{
    BrowserRulesForm, CatalogProvider, ConnectorForm, EnvironmentField, EnvironmentModal,
    EnvironmentVariableForm, GithubConnectForm, HarnessForm, HarnessFormField, HostForm,
    InterfaceLayout, ModelAddMode, ModelCandidate, ModelFetchState, ModelForm, ModelFormField,
    ModelFormToggle, ModelProtocol, ModelRowDraft, ModelRowField, NetworkSecretForm,
    SettingsAction, SettingsActions, SettingsForm, SettingsUiState, StatusKind,
};
use crate::ui::SettingsCategory;

/// Build the settings tab's actions from the app state and the service.
pub fn make_settings_actions(
    state: Rc<std::cell::RefCell<UiState>>,
    desktop: Option<Arc<DesktopState>>,
    media: Rc<std::cell::RefCell<crate::media::MediaState>>,
) -> SettingsActions {
    SettingsActions::new(move |action| {
        let mut state_ref = state.borrow_mut();
        handle(&mut state_ref, desktop.as_ref(), &media, action);
    })
}

fn handle(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<std::cell::RefCell<crate::media::MediaState>>,
    action: SettingsAction,
) {
    // Every dispatch reads the page the leaf shows; the state's copy is kept in
    // step so a stale page cannot dispatch against the wrong rows. A state with
    // no settings leaf (a test fixture) keeps the page its own state names.
    if state.settings_pane().is_some() {
        state.settings.page = state.settings_page();
    }
    match action {
        SettingsAction::SetSendImmediately(value) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            state.send_immediately = value;
            state.settings.send_immediately = value;
            write_ops(
                state,
                desktop,
                ConfigFile::Config,
                vec![fields::bool_op("app.send_immediately", value)],
            );
        }
        SettingsAction::SetInterfaceLayout(layout) => {
            // Show the choice at once; without a service the page still
            // reflects it and the notice says the file was not touched.
            state.settings.interface_layout = layout;
            state.interface_layout =
                crate::state::InterfaceLayout::from_config(Some(layout.value()));
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            write_ops(
                state,
                desktop,
                ConfigFile::Config,
                vec![fields::select_op(
                    "app.interface_layout",
                    Some(layout.value()),
                )],
            );
        }
        SettingsAction::BrowserSetOpenLinks(index) => {
            state.settings.browser_open_links = index.min(1);
            let label = if state.settings.browser_open_links == 0 {
                "External Browser"
            } else {
                "Built-in Browser"
            };
            state
                .settings
                .set_status(StatusKind::Success, format!("Links open in {label}."));
        }
        SettingsAction::BrowserChangeDownloadDir => {
            // The picker is modal and answers before the next frame. A build
            // with no native chooser says so instead of inventing a path.
            match goble_ui::platform::current::pick_directory() {
                Some(path) => state.settings.set_browser_download_dir(path),
                None => {
                    state.settings.browser_download_status = Some((
                        StatusKind::Warning,
                        "No directory picker is available in this build.".to_string(),
                    ));
                    state.settings.set_status(
                        StatusKind::Warning,
                        "No directory picker is available in this build.",
                    );
                }
            }
        }
        SettingsAction::BrowserClearHistory => {
            let (history, autocomplete) = state.settings.clear_browser_activity();
            let text = if history == 0 && autocomplete == 0 {
                "Browsing history and autocomplete were already empty.".to_string()
            } else {
                format!(
                    "Cleared {history} visited URL{} and {autocomplete} autocomplete suggestion{}.",
                    if history == 1 { "" } else { "s" },
                    if autocomplete == 1 { "" } else { "s" },
                )
            };
            state.settings.browser_history_status = Some((StatusKind::Success, text.clone()));
            state.settings.set_status(StatusKind::Success, text);
        }
        SettingsAction::BrowserEditRules => {
            let form = BrowserRulesForm::from_state(&state.settings);
            state.settings.clear_draft("browser-rules.allowed");
            state.settings.clear_draft("browser-rules.denied");
            state.settings.form = Some(SettingsForm::BrowserRules(Box::new(form)));
            open_sheet(state);
        }
        SettingsAction::BrowserSaveRules => save_browser_rules(state),
        SettingsAction::Navigate(page) => {
            state.settings_set_page(page);
            state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            state.settings.row_index = 0;
            state.settings.focused_field = None;
            state.settings.theme_select_open = false;
            state.settings.environment_modal = None;
            state.settings.close_select_menus();
            state.settings.scroll.borrow_mut().reset();
            // The Providers page's accounts and per-CLI folds read live PATH
            // detection, so opening it re-scans.
            if page == SettingsCategory::Providers {
                load_harnesses(state, desktop);
            }
        }
        SettingsAction::FocusRail => {
            state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            state.settings.search_focused = false;
            state.settings.focused_field = None;
        }
        SettingsAction::FocusPage => {
            let count = page_model(state).control_count();
            if count > 0 {
                state.settings.region = crate::ui::settings::SettingsRegion::Page;
                state.settings.row_index = state.settings.row_index.min(count - 1);
            }
        }
        SettingsAction::FocusSearch(focused) => {
            state.settings.search_focused = focused;
            if focused {
                state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            }
        }
        SettingsAction::Search(query) => {
            state.settings.search = query;
            state.settings.search_focused = true;
            state.settings.region = crate::ui::settings::SettingsRegion::Rail;
        }
        SettingsAction::SearchChar(character) => {
            if character == "\u{8}" {
                state.settings.search.pop();
            } else if !character.is_empty() {
                state.settings.search.push_str(&character);
            }
        }
        SettingsAction::ClearSearch => {
            state.settings.search.clear();
            state.settings.search_focused = false;
        }
        SettingsAction::ShortcutsSearch(query) => {
            state.settings.shortcuts_search = query;
            state.settings.shortcuts_search_focused = true;
        }
        SettingsAction::ShortcutsSearchFocus(focused) => {
            state.settings.shortcuts_search_focused = focused;
        }
        SettingsAction::ShortcutsClearSearch => {
            state.settings.shortcuts_search.clear();
            state.settings.shortcuts_search_focused = false;
        }
        SettingsAction::ShortcutRemap(id) => {
            let label = id.trim_start_matches("shortcut.");
            if state.settings.shortcuts.remove(label).is_some() {
                persist_shortcuts(state, desktop);
                state.settings.set_status(
                    StatusKind::Success,
                    format!("Removed the custom chord for {label}."),
                );
            } else {
                state
                    .settings
                    .set_status(StatusKind::Info, pages::REMAP_UNAVAILABLE);
            }
        }
        SettingsAction::ShortcutAdd(id) => {
            state.settings.shortcuts_recording =
                Some(id.trim_start_matches("shortcut.").to_string());
            state.settings.shortcuts_recorded.clear();
        }
        SettingsAction::ShortcutCancel => {
            state.settings.shortcuts_recording = None;
            state.settings.shortcuts_recorded.clear();
        }
        SettingsAction::ShortcutCapture { key, modifiers } => {
            let mut chord: Vec<String> = modifiers.clone();
            let modifier_only = matches!(
                key.as_str(),
                "Shift" | "Control" | "Alt" | "Meta" | "Command" | "Super" | "CapsLock"
            );
            if !modifier_only {
                chord.push(key);
            }
            state.settings.shortcuts_recorded = chord.clone();
            if !modifier_only && !chord.is_empty() {
                if let Some(label) = state.settings.shortcuts_recording.clone() {
                    state.settings.shortcuts.insert(label.clone(), chord);
                    state.settings.shortcuts_recording = None;
                    state.settings.shortcuts_recorded.clear();
                    persist_shortcuts(state, desktop);
                    state
                        .settings
                        .set_status(StatusKind::Success, format!("Added a shortcut to {label}."));
                }
            }
        }
        SettingsAction::OpenSystemNotificationSettings => {
            match crate::state::open_system_notification_settings() {
                Ok(()) => state.settings.set_status(
                    StatusKind::Success,
                    "Opened the system notification settings.",
                ),
                Err(error) => state.settings.set_status(
                    StatusKind::Warning,
                    format!("Could not open the system notification settings: {error}"),
                ),
            }
        }
        SettingsAction::RefreshIntegrations => {
            // 1031: detection is a background pass; the page keeps the last
            // snapshot while the new one runs and the frame loop folds it in.
            goble_core::integration::refresh_snapshot_all_cached();
            state.settings.set_status(
                StatusKind::Success,
                "Refreshing integration detection in the background.",
            );
        }
        SettingsAction::IntegrationConnect(id) => {
            let snapshot = state
                .settings
                .integrations
                .iter()
                .find(|integration| integration.id == id)
                .cloned();
            let Some(snapshot) = snapshot else {
                state
                    .settings
                    .set_status(StatusKind::Error, format!("{id} is not an integration."));
                return;
            };
            if !snapshot.installed {
                state.settings.set_status(
                    StatusKind::Warning,
                    format!(
                        "{} is not installed; install it and run its login command.",
                        snapshot.name
                    ),
                );
                return;
            }
            let Some(path) = snapshot.path.as_ref() else {
                state.settings.set_status(
                    StatusKind::Warning,
                    "The integration has no executable path.",
                );
                return;
            };
            match std::process::Command::new(path).arg("login").spawn() {
                Ok(child) => {
                    // The integration login helper may wait for the browser;
                    // reap it in the background instead of leaving a zombie.
                    goble_ui::platform::reap_child(child);
                    state.settings.set_status(
                        StatusKind::Info,
                        format!(
                            "Started {} login. Finish in the browser, then refresh.",
                            snapshot.name
                        ),
                    )
                }
                Err(error) => state.settings.set_status(
                    StatusKind::Error,
                    format!("Could not start {} login: {error}", snapshot.name),
                ),
            }
        }
        SettingsAction::ClearColorPreview => {
            *state.settings.color_preview.borrow_mut() = None;
        }
        SettingsAction::PreviewColor { channel, color } => {
            // 521: live preview only; no settings write and no config reload.
            *state.settings.color_preview.borrow_mut() = Some((channel, color));
        }
        SettingsAction::ShortcutDelete(id) => {
            let label = id.trim_start_matches("shortcut.");
            state.settings.shortcuts.remove(label);
            persist_shortcuts(state, desktop);
        }
        SettingsAction::Step(delta) => step_focus(state, delta),
        SettingsAction::Adjust(delta) => {
            if let Some(row) = focused_row(state) {
                if let Some(action) = row.adjust_action(delta) {
                    handle(state, desktop, media, action);
                    return;
                }
            }
            // Left on the page with nothing to adjust steps back to the rail.
            if delta < 0 && state.settings.region == crate::ui::settings::SettingsRegion::Page {
                state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            }
        }
        SettingsAction::Activate => activate(state, desktop, media),
        SettingsAction::Back => {
            if state.settings.focused_field.is_some() {
                let id = state.settings.focused_field.clone().unwrap_or_default();
                handle(state, desktop, media, SettingsAction::ClearField { id });
            } else if state.settings.region == crate::ui::settings::SettingsRegion::Sheet {
                close_sheet(state);
            } else if state.settings.region == crate::ui::settings::SettingsRegion::Page {
                state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            }
        }
        SettingsAction::ToggleFold(id) => {
            if !state.settings.folds.remove(&id) {
                state.settings.folds.insert(id);
            }
        }
        SettingsAction::RefreshHarnesses => load_harnesses(state, desktop),
        SettingsAction::ToggleThemeSelect(open) => {
            state.settings.theme_select_open = open;
        }
        SettingsAction::ToggleCodePreview(open) => {
            state.settings.code_preview_open = open;
        }
        SettingsAction::EditHarness(id) => {
            let status = state
                .settings
                .harnesses
                .iter()
                .find(|harness| harness.id == id)
                .cloned();
            let from_config = state
                .settings
                .config
                .as_ref()
                .and_then(|view| view.sections.harnesses.iter().find(|h| h.id == id))
                .cloned();
            let (name, command, args, enabled) = match (status, from_config) {
                (_status, Some(config)) => (
                    config.name.clone(),
                    config.command.clone().unwrap_or_default(),
                    config.args.join(" "),
                    config.enabled,
                ),
                (Some(status), None) => (
                    status.name.clone(),
                    String::new(),
                    status.args.join(" "),
                    status.enabled,
                ),
                (None, None) => (id.clone(), String::new(), String::new(), true),
            };
            state.settings.form = Some(SettingsForm::Harness(Box::new(HarnessForm {
                editing: Some(id),
                name,
                command,
                args,
                enabled,
                errors: Default::default(),
                status: None,
                dirty: false,
            })));
            clear_form_drafts(state, "harness-form.");
            open_sheet(state);
            focus_first_harness_field(state);
        }
        SettingsAction::HarnessFormText { field, value } => {
            let id = field.id().to_string();
            state.settings.set_draft(&id, value.clone());
            if let Some(SettingsForm::Harness(form)) = state.settings.form.as_mut() {
                form.errors.remove(&id);
                form.status = None;
                form.dirty = true;
                match field {
                    HarnessFormField::Command => form.command = value,
                    HarnessFormField::Args => form.args = value,
                }
            }
        }
        SettingsAction::HarnessFormFocus(field) => {
            state.settings.focused_field = field.map(|field| field.id().to_string());
        }
        SettingsAction::HarnessFocusStep { backwards } => {
            let next = match state.settings.form.as_ref() {
                Some(SettingsForm::Harness(form)) => {
                    form.cycle_focus(state.settings.focused_field.as_deref(), backwards)
                }
                _ => None,
            };
            state.settings.focused_field = next;
        }
        SettingsAction::HarnessFormEnabled(enabled) => {
            if let Some(SettingsForm::Harness(form)) = state.settings.form.as_mut() {
                form.enabled = enabled;
                form.dirty = true;
            }
        }
        SettingsAction::SaveHarnessForm => save_harness_form(state, desktop),
        SettingsAction::RequestCloseHarness => close_sheet(state),
        SettingsAction::SetDraft { id, value } => {
            state.settings.set_draft(&id, value.clone());
            // A form's draft lives in the drafts map too, so the form's own
            // field copy is updated for the save path.
            update_form_draft(state, &id, &value);
        }
        SettingsAction::CommitField { id } => commit_field(state, desktop, media, &id),
        SettingsAction::ClearField { id } => {
            state.settings.clear_draft(&id);
            if state.settings.focused_field.as_deref() == Some(id.as_str()) {
                state.settings.focused_field = None;
            }
            if id == "env_new_group" {
                state.settings.env_new_group.clear();
            }
        }
        SettingsAction::SetToggle { path, value } => {
            if let Some(updated) = form_toggle(&mut state.settings, &path, value) {
                if !updated {
                    return;
                }
                return;
            }
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            write_ops(
                state,
                desktop,
                ConfigFile::Config,
                vec![fields::bool_op(&path, value)],
            );
            if path.starts_with("harness.") {
                load_harnesses(state, Some(desktop));
            }
        }
        SettingsAction::SetSelect { path, index } => set_select(state, desktop, &path, index),
        SettingsAction::SetSlider { path, value } => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            write_ops(
                state,
                desktop,
                ConfigFile::Config,
                vec![fields::number_op(&path, value)],
            );
        }
        SettingsAction::SetText { path, value } => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let file = crate::ui::settings::model::path_file(&path);
            write_ops(state, desktop, file, vec![fields::text_op(&path, &value)]);
        }
        SettingsAction::Reset { path } => {
            if path == "env_new_group" {
                state.settings.env_new_group.clear();
                state.settings.clear_draft("env_new_group");
                return;
            }
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            write_ops(
                state,
                desktop,
                ConfigFile::Config,
                vec![fields::reset_op(&path)],
            );
        }
        SettingsAction::SaveSubagentLimits {
            max_depth,
            parallelism,
        } => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_limits_error(
                    "This build has no desktop service, so the limits were not saved.".into(),
                );
                no_service(state);
                return;
            };
            let ops = vec![
                ConfigOp::set(
                    &["app", "max_subagent_depth"],
                    ConfigValue::Int(i64::from(max_depth)),
                ),
                ConfigOp::set(
                    &["app", "subagent_parallelism"],
                    ConfigValue::Int(i64::from(parallelism)),
                ),
            ];
            match write_ops_result(state, desktop, ConfigFile::Config, ops) {
                Ok(_) => state.plugins_page.borrow().mark_limits_saved(
                    max_depth,
                    parallelism,
                    format!("Saved to config.toml: depth {max_depth}, parallelism {parallelism}."),
                ),
                Err(error) => state.plugins_page.borrow().set_limits_error(error.notice()),
            }
        }
        SettingsAction::ResetSubagentLimits => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_limits_error(
                    "This build has no desktop service, so the defaults were not written.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![
                    ConfigOp::unset(&["app", "max_subagent_depth"]),
                    ConfigOp::unset(&["app", "subagent_parallelism"]),
                ],
            ) {
                Ok(_) => state
                    .plugins_page
                    .borrow()
                    .mark_limits_reset("Reset to the defaults: depth 1, parallelism 8.".into()),
                Err(error) => state.plugins_page.borrow().set_limits_error(error.notice()),
            }
        }
        SettingsAction::SaveWebSearchMode { mode } => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_search_error(
                    "This build has no desktop service, so the mode was not saved.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![ConfigOp::set(
                    &["app", "web_search_mode"],
                    ConfigValue::Str(mode.clone()),
                )],
            ) {
                Ok(_) => state
                    .plugins_page
                    .borrow()
                    .mark_search_saved(&mode, format!("Saved search mode: {mode}.")),
                Err(error) => state.plugins_page.borrow().set_search_error(error.notice()),
            }
        }
        SettingsAction::ResetWebSearchMode => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_search_error(
                    "This build has no desktop service, so the default was not written.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![ConfigOp::unset(&["app", "web_search_mode"])],
            ) {
                Ok(_) => state
                    .plugins_page
                    .borrow()
                    .mark_search_reset("Reset to the default: Automatic.".into()),
                Err(error) => state.plugins_page.borrow().set_search_error(error.notice()),
            }
        }
        SettingsAction::SaveParallelToolCalls { max_parallel } => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_agent_loop_error(
                    "This build has no desktop service, so the limit was not saved.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![ConfigOp::set(
                    &["app", "parallel_tool_calls"],
                    ConfigValue::Int(i64::from(max_parallel)),
                )],
            ) {
                Ok(_) => state.plugins_page.borrow().mark_agent_loop_saved(
                    max_parallel,
                    format!("Saved to config.toml: {max_parallel} parallel tool calls."),
                ),
                Err(error) => state
                    .plugins_page
                    .borrow()
                    .set_agent_loop_error(error.notice()),
            }
        }
        SettingsAction::ResetParallelToolCalls => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_agent_loop_error(
                    "This build has no desktop service, so the default was not written.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![ConfigOp::unset(&["app", "parallel_tool_calls"])],
            ) {
                Ok(_) => state
                    .plugins_page
                    .borrow()
                    .mark_agent_loop_reset("Reset to the default: 10 parallel tool calls.".into()),
                Err(error) => state
                    .plugins_page
                    .borrow()
                    .set_agent_loop_error(error.notice()),
            }
        }
        SettingsAction::SaveShellLimits {
            timeout_ms,
            output_cap_bytes,
        } => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_shell_error(
                    "This build has no desktop service, so the limits were not saved.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![
                    ConfigOp::set(
                        &["app", "shell_command_timeout_ms"],
                        ConfigValue::Int(i64::from(timeout_ms)),
                    ),
                    ConfigOp::set(
                        &["app", "shell_output_cap_bytes"],
                        ConfigValue::Int(i64::from(output_cap_bytes)),
                    ),
                ],
            ) {
                Ok(_) => state.plugins_page.borrow().mark_shell_saved(
                    timeout_ms,
                    output_cap_bytes,
                    format!(
                        "Saved to config.toml: {timeout_ms} ms timeout, {output_cap_bytes} bytes per stream."
                    ),
                ),
                Err(error) => state.plugins_page.borrow().set_shell_error(error.notice()),
            }
        }
        SettingsAction::ResetShellLimits => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_shell_error(
                    "This build has no desktop service, so the defaults were not written.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![
                    ConfigOp::unset(&["app", "shell_command_timeout_ms"]),
                    ConfigOp::unset(&["app", "shell_output_cap_bytes"]),
                ],
            ) {
                Ok(_) => state.plugins_page.borrow().mark_shell_reset(
                    "Reset to the defaults: 60000 ms, 64000 bytes per stream.".into(),
                ),
                Err(error) => state.plugins_page.borrow().set_shell_error(error.notice()),
            }
        }
        SettingsAction::SaveCuaConfig {
            enabled,
            allow_system_input,
            consent,
        } => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_cua_error(
                    "This build has no desktop service, so computer use was not saved.".into(),
                );
                no_service(state);
                return;
            };
            let normalized_consent = match consent.as_str() {
                "always" => "always",
                "deny" => "deny",
                _ => "ask",
            };
            let ops = vec![
                ConfigOp::set(&["cua", "enabled"], ConfigValue::Bool(enabled)),
                ConfigOp::set(
                    &["cua", "allow_system_input"],
                    ConfigValue::Bool(allow_system_input),
                ),
                ConfigOp::set(
                    &["cua", "consent"],
                    ConfigValue::Str(normalized_consent.to_string()),
                ),
            ];
            match write_ops_result(state, desktop, ConfigFile::Config, ops) {
                Ok(_) => state.plugins_page.borrow().mark_cua_saved(
                    enabled,
                    allow_system_input,
                    normalized_consent,
                    format!(
                        "Saved computer use: {} · {} · consent {}.",
                        if enabled { "enabled" } else { "disabled" },
                        if allow_system_input {
                            "system input allowed"
                        } else {
                            "background input only"
                        },
                        normalized_consent
                    ),
                ),
                Err(error) => state.plugins_page.borrow().set_cua_error(error.notice()),
            }
        }
        SettingsAction::ResetCuaConfig => {
            let Some(desktop) = desktop else {
                state.plugins_page.borrow().set_cua_error(
                    "This build has no desktop service, so the defaults were not written.".into(),
                );
                no_service(state);
                return;
            };
            match write_ops_result(
                state,
                desktop,
                ConfigFile::Config,
                vec![
                    ConfigOp::unset(&["cua", "enabled"]),
                    ConfigOp::unset(&["cua", "allow_system_input"]),
                    ConfigOp::unset(&["cua", "consent"]),
                ],
            ) {
                Ok(_) => state.plugins_page.borrow().mark_cua_reset(
                    "Reset computer use: disabled, system input off, consent ask.".into(),
                ),
                Err(error) => state.plugins_page.borrow().set_cua_error(error.notice()),
            }
        }
        SettingsAction::ResetThemeColours => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let ops = [
                fields::reset_op("theme.preset"),
                fields::reset_op("theme.accent"),
                fields::reset_op("theme.primary"),
                fields::reset_op("theme.secondary"),
                fields::reset_op("theme.bg"),
                fields::reset_op("theme.surface"),
            ];
            write_ops(state, desktop, ConfigFile::Config, ops.to_vec());
        }
        SettingsAction::Reload => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            state.refresh_settings_all(desktop);
            load_harnesses(state, Some(desktop));
            state
                .settings
                .set_status(StatusKind::Success, "Reloaded from the files.");
        }
        SettingsAction::OpenFile(file) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            if let Some(path) = desktop.settings_path(file) {
                // 1762: a Settings file link opens the ordinary side-panel file
                // tab (its own chip, breadcrumbs, close control and context
                // menu). It never splits the layout or replaces an existing
                // split, so the file appears beside the conversation instead
                // of stealing half of it.
                state.open_file_tab(path.to_string_lossy().to_string());
            } else {
                state.settings.notice(
                    StatusKind::Error,
                    "This build has no settings file to open.",
                );
            }
        }
        SettingsAction::OpenSettingsFolder => {
            if let Some(path) = state.settings.paths.home.clone() {
                // 1762: a folder is not a file tab. "Open settings folder"
                // reveals it in the platform file manager, exactly like the
                // workspace row's "Show in Finder": no pane split, no file
                // pane and no change to an existing split.
                state.reveal_workspace_in_file_manager(&path.to_string_lossy());
            }
        }
        // ---- models ----------------------------------------------------
        SettingsAction::NewModel => {
            let models = state.settings.models();
            state.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::add_for(&models))));
            clear_form_drafts(state, "model-form.");
            open_sheet(state);
            focus_first_model_field(state);
        }
        SettingsAction::EditModel(slug) => {
            let models = state.settings.models();
            let Some(selected) = models.iter().find(|model| model.slug == slug).cloned() else {
                return;
            };
            // One provider owns one endpoint/key and every table that shares
            // its route: editing any of its rows edits the provider as a whole.
            let route = selected
                .provider
                .clone()
                .unwrap_or_else(|| selected.slug.clone());
            let group: Vec<_> = models
                .iter()
                .filter(|model| {
                    model.provider.clone().unwrap_or_else(|| model.slug.clone()) == route
                })
                .cloned()
                .collect();
            state.settings.form = Some(SettingsForm::Model(Box::new(ModelForm::edit(
                &route, &group,
            ))));
            clear_form_drafts(state, "model-form.");
            open_sheet(state);
            focus_first_model_field(state);
        }
        SettingsAction::DeleteModel(slug) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let expected = state.settings.config_revision();
            match desktop.delete_config_model(&slug, expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Deleted [model.{slug}] from config.toml."),
                    );
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        SettingsAction::TestModel(slug) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            state.settings.busy = true;
            let result = desktop.test_model_connection(&slug);
            state.settings.busy = false;
            let (kind, text) = match result {
                Ok(report) => (
                    if report.ok {
                        StatusKind::Success
                    } else {
                        StatusKind::Error
                    },
                    report.line(),
                ),
                Err(error) => (StatusKind::Error, error),
            };
            state
                .settings
                .test_results
                .insert(format!("model.{slug}"), (kind, text.clone()));
            state.settings.set_status(kind, text);
        }
        SettingsAction::TestHarness(id) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let result = desktop.test_harness(&id);
            let (kind, text) = match result {
                Ok(status) => (
                    StatusKind::Success,
                    format!(
                        "{} · {}{}",
                        status.name,
                        status
                            .version
                            .clone()
                            .unwrap_or_else(|| "no version reported".to_string()),
                        match status.path.clone() {
                            Some(path) if !path.is_empty() => format!(" · {path}"),
                            _ => String::new(),
                        }
                    ),
                ),
                Err(error) => (StatusKind::Error, error),
            };
            state
                .settings
                .test_results
                .insert(format!("harness.{id}"), (kind, text.clone()));
            state.settings.set_status(kind, text);
        }
        SettingsAction::SetDefaultModel(slug) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let expected = state.settings.config_revision();
            match desktop.set_default_model_config(&slug, expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("New sessions start on {slug}."),
                    );
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        SettingsAction::ModelSetMode(index) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.switch_mode(ModelAddMode::from_index(index));
            }
        }
        SettingsAction::ModelSetCatalogProvider(id) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.select_catalog_provider(&id, false);
                form.dirty = true;
                form.errors.clear();
            }
        }
        SettingsAction::ModelSetProtocol(index) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                let old = form.protocol();
                if let Some(protocol) = ModelProtocol::ALL.get(index).copied() {
                    // Move the placeholder endpoint with the protocol when the
                    // field still holds the protocol's own default.
                    if form.base_url.trim().is_empty() || form.base_url.trim() == old.default_base()
                    {
                        form.base_url = protocol.default_base().to_string();
                    }
                    form.protocol = protocol.id().to_string();
                    form.dirty = true;
                    form.errors.clear();
                }
            }
        }
        SettingsAction::ModelFormText { field, value } => {
            let id = model_form_id(field).to_string();
            state.settings.set_draft(&id, value.clone());
            update_model_form(state, field, value);
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.dirty = true;
                form.confirm_discard = false;
            }
        }
        SettingsAction::ModelFormToggle { field, value } => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                match field {
                    ModelFormToggle::Hidden => form.hidden = value,
                    ModelFormToggle::SetDefault => form.set_default = value,
                    ModelFormToggle::RemoveKey => form.remove_key = value,
                }
                form.dirty = true;
                form.confirm_discard = false;
            }
        }
        SettingsAction::ModelFormFocus(field) => {
            state.settings.focused_field = field.map(|field| model_form_id(field).to_string());
        }
        SettingsAction::ModelFocusStep { backwards } => {
            let next = match state.settings.form.as_ref() {
                Some(SettingsForm::Model(form))
                    if !form.confirm_discard
                        && !form.fetch.as_ref().is_some_and(|fetch| fetch.picker_open) =>
                {
                    form.cycle_focus(state.settings.focused_field.as_deref(), backwards)
                }
                // The confirmation and the discovery picker have no text
                // fields to step through; Tab stays where it is.
                _ => return,
            };
            state.settings.focused_field = next;
        }
        SettingsAction::FocusField(id) => {
            state.settings.focused_field = id;
        }
        SettingsAction::ModelRowAdd => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.models.push(ModelRowDraft::default());
                form.dirty = true;
                form.errors.remove("models");
            }
        }
        SettingsAction::ModelRowDelete(index) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                if index < form.models.len() {
                    form.models.remove(index);
                    form.errors.clear();
                    form.dirty = true;
                }
            }
        }
        SettingsAction::ModelRowText {
            index,
            field,
            value,
        } => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                if let Some(row) = form.models.get_mut(index) {
                    match field {
                        ModelRowField::Id => row.id = value,
                        ModelRowField::Name => row.name = value,
                        ModelRowField::ContextWindow => row.context_window = value,
                        ModelRowField::MaxOutputTokens => row.max_output_tokens = value,
                    }
                    form.errors.remove(&field.key(index));
                    form.dirty = true;
                    form.confirm_discard = false;
                }
            }
        }
        SettingsAction::ModelRowInput {
            index,
            input,
            value,
        } => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                if let Some(row) = form.models.get_mut(index) {
                    row.set_input(&input, value);
                    form.dirty = true;
                }
            }
        }
        SettingsAction::ModelFetchModels => discover_models(state, desktop),
        SettingsAction::ModelFetchSearch(query) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                if let Some(fetch) = form.fetch.as_mut() {
                    fetch.search = query;
                }
            }
        }
        SettingsAction::ModelFetchToggle(id) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                if let Some(fetch) = form.fetch.as_mut() {
                    if !fetch.picked.remove(&id) {
                        fetch.picked.insert(id);
                    }
                }
            }
        }
        SettingsAction::ModelFetchSelectAll => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                if let Some(fetch) = form.fetch.as_mut() {
                    let ids: Vec<String> = fetch.visible().iter().map(|c| c.id.clone()).collect();
                    fetch.picked.extend(ids);
                }
            }
        }
        SettingsAction::ModelFetchDeselectAll => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                if let Some(fetch) = form.fetch.as_mut() {
                    let ids: Vec<String> = fetch.visible().iter().map(|c| c.id.clone()).collect();
                    for id in ids {
                        fetch.picked.remove(&id);
                    }
                }
            }
        }
        SettingsAction::ModelFetchApply => apply_fetch(state),
        SettingsAction::ModelFetchClose => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.fetch = None;
            }
        }
        SettingsAction::SaveModelForm => save_model_form(state, desktop),
        SettingsAction::RequestCloseModel => request_close_model(state),
        SettingsAction::CancelForm => close_sheet(state),
        // ---- connectors ------------------------------------------------
        SettingsAction::NewConnector => {
            state.settings.form = Some(SettingsForm::Connector(Box::new(ConnectorForm {
                editing: None,
                name: String::new(),
                transport: 0,
                url: String::new(),
                command: String::new(),
                args: String::new(),
                enabled: true,
            })));
            clear_form_drafts(state, "connector-form.");
            open_sheet(state);
        }
        SettingsAction::EditConnector(name) => {
            if let Some(server) = state
                .settings
                .config
                .as_ref()
                .and_then(|view| view.sections.mcp.iter().find(|mcp| mcp.name == name))
                .cloned()
            {
                state.settings.form = Some(SettingsForm::Connector(Box::new(ConnectorForm {
                    editing: Some(server.name.clone()),
                    name: server.name.clone(),
                    transport: if server.url.is_some() { 0 } else { 1 },
                    url: server.url.clone().unwrap_or_default(),
                    command: server.command.clone().unwrap_or_default(),
                    args: server.args.join(" "),
                    enabled: server.enabled,
                })));
                clear_form_drafts(state, "connector-form.");
                open_sheet(state);
            }
        }
        SettingsAction::DeleteConnector(name) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let expected = state.settings.config_revision();
            match desktop.delete_mcp_config(&name, expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Deleted [mcp_servers.{name}] and its registry row."),
                    );
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        SettingsAction::TestConnector(name) => {
            if name.is_empty() {
                state
                    .settings
                    .set_status(StatusKind::Muted, "Save the connector first, then test it.");
                return;
            }
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let result = desktop.test_mcp_config(&name);
            let (kind, text) = match result {
                Ok(tools) => (
                    StatusKind::Success,
                    format!("connected · {} tool(s)", tools.len()),
                ),
                Err(error) => (StatusKind::Error, error),
            };
            state
                .settings
                .test_results
                .insert(format!("mcp.{name}"), (kind, text.clone()));
            state.settings.set_status(kind, text);
        }
        SettingsAction::ConnectorFormText { field, value } => {
            let id = connector_form_id(field).to_string();
            state.settings.set_draft(&id, value.clone());
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                match field {
                    crate::ui::settings::state::ConnectorFormField::Name => form.name = value,
                    crate::ui::settings::state::ConnectorFormField::Url => form.url = value,
                    crate::ui::settings::state::ConnectorFormField::Command => form.command = value,
                    crate::ui::settings::state::ConnectorFormField::Args => form.args = value,
                }
            }
        }
        SettingsAction::ConnectorFormTransport(transport) => {
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                form.transport = transport;
            }
        }
        SettingsAction::ConnectorFormEnabled(enabled) => {
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                form.enabled = enabled;
            }
        }
        SettingsAction::SaveConnectorForm => save_connector_form(state, desktop),
        // ---- hosts -----------------------------------------------------
        SettingsAction::NewHost => {
            let form = HostForm::default();
            let first = form.first_focus_field();
            state.settings.form = Some(SettingsForm::Host(Box::new(form)));
            clear_form_drafts(state, "host-form.");
            open_sheet(state);
            state.settings.focused_field = first;
        }
        SettingsAction::EditHost(name) => {
            if let Some(host) = state
                .settings
                .saved_hosts()
                .iter()
                .find(|host| host.name == name)
                .cloned()
            {
                let form = HostForm {
                    editing: Some(host.name.clone()),
                    name: host.name.clone(),
                    host: host.host.clone(),
                    user: host.user.clone().unwrap_or_default(),
                    port: host.port.map(|port| port.to_string()).unwrap_or_default(),
                    identity: host.identity.clone().unwrap_or_default(),
                    ..HostForm::default()
                };
                let first = form.first_focus_field();
                state.settings.form = Some(SettingsForm::Host(Box::new(form)));
                clear_form_drafts(state, "host-form.");
                open_sheet(state);
                state.settings.focused_field = first;
            }
        }
        SettingsAction::DeleteHost(name) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let expected = state.settings.revision(ConfigFile::Hosts);
            match desktop.delete_host(&name, expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    state
                        .settings
                        .set_status(StatusKind::Success, format!("Deleted saved host {name}."));
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        SettingsAction::TestHost(name) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let result = desktop.test_host(&name);
            let (kind, text) = match result {
                Ok(line) => (StatusKind::Success, line),
                Err(error) => (StatusKind::Error, error),
            };
            state
                .settings
                .test_results
                .insert(format!("host.{name}"), (kind, text.clone()));
            state.settings.set_status(kind, text);
        }
        SettingsAction::HostFormText { field, value } => {
            let id = host_form_id(field).to_string();
            state.settings.set_draft(&id, value.clone());
            if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
                form.errors.remove(&id);
                form.status = None;
                form.dirty = true;
                match field {
                    crate::ui::settings::state::HostFormField::Name => form.name = value,
                    crate::ui::settings::state::HostFormField::Host => form.host = value,
                    crate::ui::settings::state::HostFormField::User => form.user = value,
                    crate::ui::settings::state::HostFormField::Port => form.port = value,
                    crate::ui::settings::state::HostFormField::Identity => form.identity = value,
                }
            }
        }
        SettingsAction::HostFormFocus(field) => {
            state.settings.focused_field = field.map(|field| field.id().to_string());
        }
        SettingsAction::HostFocusStep { backwards } => {
            let next = match state.settings.form.as_ref() {
                Some(SettingsForm::Host(form)) => {
                    form.cycle_focus(state.settings.focused_field.as_deref(), backwards)
                }
                _ => None,
            };
            state.settings.focused_field = next;
        }
        SettingsAction::SaveHostForm => save_host_form(state, desktop),
        SettingsAction::RequestCloseHost => close_sheet(state),
        // ---- project pages ---------------------------------------------
        SettingsAction::OpenProject(id) => {
            state.sync_settings_projects();
            state.settings.open_project = Some(id);
            state.settings.project_name_editing = false;
            state.settings.project_name_focused = false;
            state.settings.project_name_draft.clear();
            state.settings.focused_field = None;
            state.settings.region = crate::ui::settings::SettingsRegion::Rail;
            state.settings.scroll.borrow_mut().reset();
            state.settings.close_select_menus();
        }
        SettingsAction::CloseProject => {
            state.settings.open_project = None;
            state.settings.project_name_editing = false;
            state.settings.project_name_focused = false;
            state.settings.project_name_draft.clear();
            state.settings.focused_field = None;
            state.settings.scroll.borrow_mut().reset();
        }
        SettingsAction::ProjectRenameStart => {
            let name = state
                .settings
                .open_project
                .as_ref()
                .and_then(|id| {
                    state
                        .settings
                        .projects
                        .iter()
                        .find(|project| &project.id == id)
                })
                .map(|project| project.name.clone());
            if let Some(name) = name {
                state.settings.project_name_editing = true;
                state.settings.project_name_draft = name;
                state.settings.project_name_focused = true;
                state.settings.focused_field = None;
            }
        }
        SettingsAction::ProjectRenameDraft(value) => {
            state.settings.project_name_draft = value;
            state.settings.project_name_focused = true;
        }
        SettingsAction::ProjectRenameFocus(focused) => {
            state.settings.project_name_focused = focused;
            if !focused && state.settings.project_name_editing {
                commit_project_rename(state, desktop);
            }
        }
        SettingsAction::ProjectRenameCommit => commit_project_rename(state, desktop),
        SettingsAction::ProjectRenameCancel => {
            state.settings.project_name_editing = false;
            state.settings.project_name_focused = false;
            state.settings.project_name_draft.clear();
        }
        SettingsAction::ProjectAddFolder => match goble_ui::platform::current::pick_directory() {
            Some(path) => add_folder_to_open_project(state, desktop, &path),
            None => {
                state.settings.set_status(
                    StatusKind::Warning,
                    "No folder picker is available in this build.",
                );
            }
        },
        SettingsAction::ProjectAddFolderPath(path) => {
            add_folder_to_open_project(state, desktop, &path);
        }
        SettingsAction::ProjectRemoveFolder { project, path } => {
            let desktop_state = desktop.map(|desktop| &**desktop);
            if state.remove_project_folder(&project, &path, desktop_state) {
                state
                    .settings
                    .set_status(StatusKind::Success, format!("Removed folder {path}."));
            }
        }
        SettingsAction::ProjectPluginToggle { project, plugin } => {
            let desktop_state = desktop.map(|desktop| &**desktop);
            if let Some(target) = state
                .settings
                .projects
                .iter()
                .find(|candidate| candidate.id == project)
                .and_then(|candidate| {
                    candidate
                        .plugins
                        .iter()
                        .find(|entry| entry.id == plugin)
                        .map(|entry| (entry.name.clone(), entry.enabled))
                })
            {
                if state.toggle_project_plugin(&project, &plugin, desktop_state) {
                    let next = !target.1;
                    state.settings.set_status(
                        StatusKind::Success,
                        format!(
                            "{} {}.",
                            target.0,
                            if next { "enabled" } else { "disabled" }
                        ),
                    );
                }
            }
        }
        SettingsAction::ProjectPluginCopy { project, plugin } => {
            let desktop_state = desktop.map(|desktop| &**desktop);
            if state.copy_project_plugin(&project, &plugin, desktop_state) {
                state
                    .settings
                    .set_status(StatusKind::Success, "Copied the plugin.".to_string());
            }
        }
        SettingsAction::ProjectPluginDelete { project, plugin } => {
            let desktop_state = desktop.map(|desktop| &**desktop);
            if state.delete_project_plugin(&project, &plugin, desktop_state) {
                state
                    .settings
                    .set_status(StatusKind::Success, "Deleted the plugin.".to_string());
            }
        }
        SettingsAction::ProjectTogglePlugins(project) => {
            if !state.settings.project_plugins_collapsed.remove(&project) {
                state.settings.project_plugins_collapsed.insert(project);
            }
        }
        SettingsAction::ProjectToggleBreakdown { project, breakdown } => {
            let key = format!("{project}:{breakdown}");
            if !state.settings.project_breakdowns_open.remove(&key) {
                state.settings.project_breakdowns_open.insert(key);
            }
        }
        SettingsAction::ProjectDelete(project) => {
            let name = state
                .settings
                .projects
                .iter()
                .find(|candidate| candidate.id == project)
                .map(|candidate| candidate.name.clone())
                .unwrap_or_else(|| project.clone());
            let desktop_state = desktop.map(|desktop| &**desktop);
            state.delete_workspace(&project, desktop_state);
            if state.settings.open_project.as_deref() == Some(project.as_str()) {
                state.settings.open_project = None;
                state.settings.project_name_editing = false;
                state.settings.project_name_focused = false;
                state.settings.project_name_draft.clear();
                state.settings.focused_field = None;
            }
            state.settings.project_plugins_collapsed.remove(&project);
            state
                .settings
                .project_breakdowns_open
                .retain(|key| !key.starts_with(&format!("{project}:")));
            state
                .settings
                .set_status(StatusKind::Success, format!("Deleted project {name}."));
        }
        // ---- environments ----------------------------------------------
        SettingsAction::EnvNewGroup(value) => {
            state.settings.env_new_group = value.clone();
            state.settings.set_draft("env_new_group", value);
        }
        SettingsAction::EnvCreateGroup => {
            let name = state
                .settings
                .draft("env_new_group", &state.settings.env_new_group)
                .trim()
                .to_string();
            if name.is_empty() {
                state
                    .settings
                    .set_status(StatusKind::Muted, "Name the group first.");
                return;
            }
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let op = ConfigOp::set(&["groups", name.as_str()], ConfigValue::Table(Vec::new()));
            let expected = state.settings.revision(ConfigFile::Environment);
            match desktop.apply_setting_ops(ConfigFile::Environment, &[op], expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    state.settings.clear_draft("env_new_group");
                    state.settings.env_new_group.clear();
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Created the group {name} in environment.toml."),
                    );
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        SettingsAction::EnvOpenGroup(group) => {
            if state.settings.env_open_group.as_deref() == Some(group.as_str()) {
                state.settings.env_open_group = None;
            } else {
                state.settings.env_open_group = Some(group);
            }
        }
        SettingsAction::EnvDeleteGroup(group) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let op = ConfigOp::unset(&["groups", group.as_str()]);
            let expected = state.settings.revision(ConfigFile::Environment);
            match desktop.apply_setting_ops(ConfigFile::Environment, &[op], expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    if state.settings.env_open_group.as_deref() == Some(group.as_str()) {
                        state.settings.env_open_group = None;
                    }
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Deleted the group {group} from environment.toml."),
                    );
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        SettingsAction::EnvVarName { group, value } => {
            let id = format!("env.{group}.new-name");
            state.settings.set_draft(&id, value);
        }
        SettingsAction::EnvVarValue { group, value } => {
            let id = format!("env.{group}.new-value");
            state.settings.set_draft(&id, value);
        }
        SettingsAction::EnvAddVariable { group } => {
            let name_id = format!("env.{group}.new-name");
            let value_id = format!("env.{group}.new-value");
            let name = state.settings.draft(&name_id, "").trim().to_string();
            let value = state.settings.draft(&value_id, "").to_string();
            if name.is_empty() || value.is_empty() {
                state
                    .settings
                    .set_status(StatusKind::Muted, "A variable needs a name and a value.");
                return;
            }
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let op = ConfigOp::set(
                &["groups", group.as_str(), name.as_str()],
                ConfigValue::Str(value),
            );
            let expected = state.settings.revision(ConfigFile::Environment);
            match desktop.apply_setting_ops(ConfigFile::Environment, &[op], expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    state.settings.clear_draft(&name_id);
                    state.settings.clear_draft(&value_id);
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Wrote {name} into the group {group}."),
                    );
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        SettingsAction::EnvDeleteVariable { group, name } => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let op = ConfigOp::unset(&["groups", group.as_str(), name.as_str()]);
            let expected = state.settings.revision(ConfigFile::Environment);
            match desktop.apply_setting_ops(ConfigFile::Environment, &[op], expected.as_ref()) {
                Ok(view) => {
                    state.adopt_settings_view(view);
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Removed {name} from the group {group}."),
                    );
                    state.refresh_settings_all(desktop);
                }
                Err(error) => write_error(state, desktop, error),
            }
        }
        // ---- vault -----------------------------------------------------
        SettingsAction::VaultPassphrase(value) => {
            state.settings.vault.passphrase = value.clone();
            state.settings.set_draft("vault.passphrase", value);
        }
        SettingsAction::VaultUnlock => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let passphrase = state
                .settings
                .draft("vault.passphrase", &state.settings.vault.passphrase)
                .to_string();
            match desktop.unlock_vault(passphrase) {
                Ok(keys) => {
                    state.settings.vault.unlocked = true;
                    state.settings.vault.passphrase.clear();
                    state.settings.clear_draft("vault.passphrase");
                    state.settings.vault.secrets = desktop
                        .list_vault_secrets()
                        .into_iter()
                        .map(|secret| (secret.key, secret.updated_at))
                        .collect();
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Vault unlocked · {} secret(s).", keys.len()),
                    );
                }
                Err(error) => state
                    .settings
                    .set_status(StatusKind::Error, format!("Unlock failed: {error}")),
            }
        }
        SettingsAction::VaultNewKey(value) => {
            state.settings.vault.new_key = value.clone();
            state.settings.set_draft("vault.new_key", value);
        }
        SettingsAction::VaultNewValue(value) => {
            state.settings.vault.new_value = value.clone();
            state.settings.set_draft("vault.new_value", value);
        }
        SettingsAction::VaultAdd => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            let key = state
                .settings
                .draft("vault.new_key", &state.settings.vault.new_key)
                .trim()
                .to_string();
            let value = state
                .settings
                .draft("vault.new_value", &state.settings.vault.new_value)
                .to_string();
            if key.is_empty() || value.is_empty() {
                state
                    .settings
                    .set_status(StatusKind::Muted, "A secret needs a name and a value.");
                return;
            }
            match desktop.set_vault_secret(&key, &value) {
                Ok(()) => {
                    state.settings.vault.new_key.clear();
                    state.settings.vault.new_value.clear();
                    state.settings.clear_draft("vault.new_key");
                    state.settings.clear_draft("vault.new_value");
                    state.settings.vault.secrets = desktop
                        .list_vault_secrets()
                        .into_iter()
                        .map(|secret| (secret.key, secret.updated_at))
                        .collect();
                    state
                        .settings
                        .set_status(StatusKind::Success, format!("Stored {key} in the vault."));
                }
                Err(error) => state.settings.set_status(
                    StatusKind::Error,
                    format!("Could not store the secret: {error}"),
                ),
            }
        }
        SettingsAction::VaultDelete(key) => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            match desktop.delete_vault_secret(&key) {
                Ok(()) => {
                    state
                        .settings
                        .vault
                        .secrets
                        .retain(|(stored, _)| *stored != key);
                    state
                        .settings
                        .set_status(StatusKind::Success, format!("Deleted {key}."));
                }
                Err(error) => state.settings.set_status(
                    StatusKind::Error,
                    format!("Could not delete the secret: {error}"),
                ),
            }
        }
        SettingsAction::VaultLock => {
            let Some(desktop) = desktop else {
                no_service(state);
                return;
            };
            desktop.set_vault_passphrase(String::new());
            state.settings.vault.unlocked = false;
            state.settings.vault.secrets.clear();
            state
                .settings
                .set_status(StatusKind::Muted, "Vault locked for this session.");
        }
        // ---- Environment (global network secrets + variables) ----------
        SettingsAction::EnvOpenSecret => {
            state.settings.environment_modal =
                Some(EnvironmentModal::Secret(NetworkSecretForm::default()));
            state.settings.focused_field = Some(EnvironmentField::SecretName.id().to_string());
            state.settings.close_select_menus();
        }
        SettingsAction::EnvEditSecret(name) => {
            let existing = state
                .settings
                .network_secrets
                .iter()
                .find(|entry| entry.name == name)
                .cloned();
            let Some(entry) = existing else {
                state
                    .settings
                    .set_status(StatusKind::Error, format!("No saved secret named {name}."));
                return;
            };
            state.settings.environment_modal = Some(EnvironmentModal::Secret(NetworkSecretForm {
                editing: Some(entry.name.clone()),
                name: entry.name,
                value: entry.value,
                allowed_hosts: entry.allowed_hosts,
                auth_format: entry.auth_format,
                placeholder_env: entry.placeholder_env,
                error: None,
            }));
            state.settings.focused_field = Some(EnvironmentField::SecretName.id().to_string());
            state.settings.close_select_menus();
        }
        SettingsAction::EnvDeleteSecret(name) => {
            // The row's Delete opens the confirmation; the entry is only
            // removed by EnvConfirmDelete.
            state.settings.environment_modal = Some(EnvironmentModal::DeleteSecret(name));
            state.settings.focused_field = None;
            state.settings.close_select_menus();
        }
        SettingsAction::EnvOpenVariable => {
            state.settings.environment_modal = Some(EnvironmentModal::Variable(
                EnvironmentVariableForm::default(),
            ));
            state.settings.focused_field = Some(EnvironmentField::VariableName.id().to_string());
            state.settings.close_select_menus();
        }
        SettingsAction::EnvOpenVariableNamed { variable, title } => {
            let key = variable.unwrap_or_default().trim().to_string();
            let name = if title.trim().is_empty() {
                if key.is_empty() {
                    String::new()
                } else {
                    key.clone()
                }
            } else {
                title.trim().to_string()
            };
            state.settings.environment_modal =
                Some(EnvironmentModal::Variable(EnvironmentVariableForm {
                    editing: None,
                    name,
                    key,
                    value: String::new(),
                    error: None,
                }));
            state.settings.focused_field = Some(EnvironmentField::VariableValue.id().to_string());
            state.settings.close_select_menus();
        }
        SettingsAction::EnvOpenGithub => {
            state.settings.environment_modal =
                Some(EnvironmentModal::Github(GithubConnectForm::default()));
            state.settings.focused_field = Some(EnvironmentField::GithubToken.id().to_string());
            state.settings.close_select_menus();
        }
        SettingsAction::EnvEditVariable(key) => {
            let existing = state
                .settings
                .environment_variables
                .iter()
                .find(|entry| entry.key == key)
                .cloned();
            let Some(entry) = existing else {
                state.settings.set_status(
                    StatusKind::Error,
                    format!("No saved environment variable named {key}."),
                );
                return;
            };
            state.settings.environment_modal =
                Some(EnvironmentModal::Variable(EnvironmentVariableForm {
                    editing: Some(entry.key.clone()),
                    name: entry.name,
                    key: entry.key,
                    value: entry.value,
                    error: None,
                }));
            state.settings.focused_field = Some(EnvironmentField::VariableName.id().to_string());
            state.settings.close_select_menus();
        }
        SettingsAction::EnvDeleteVariableByKey(key) => {
            let existing = state
                .settings
                .environment_variables
                .iter()
                .find(|entry| entry.key == key)
                .map(|entry| entry.name.clone());
            let Some(name) = existing else {
                state.settings.set_status(
                    StatusKind::Error,
                    format!("No saved environment variable named {key}."),
                );
                return;
            };
            state.settings.environment_modal = Some(EnvironmentModal::DeleteVariable { key, name });
            state.settings.focused_field = None;
            state.settings.close_select_menus();
        }
        SettingsAction::EnvConfirmDelete => {
            let modal = state.settings.environment_modal.clone();
            let (deleted, message) = match modal {
                Some(EnvironmentModal::DeleteSecret(name)) => {
                    state
                        .settings
                        .network_secrets
                        .retain(|entry| entry.name != name);
                    (true, format!("Deleted the secret {name}."))
                }
                Some(EnvironmentModal::DeleteVariable { key, name }) => {
                    state
                        .settings
                        .environment_variables
                        .retain(|entry| entry.key != key);
                    (true, format!("Deleted the environment variable {name}."))
                }
                _ => (false, String::new()),
            };
            if !deleted {
                return;
            }
            state.settings.environment_modal = None;
            state.settings.focused_field = None;
            state.settings.close_select_menus();
            state.settings.set_status(StatusKind::Success, message);
        }
        SettingsAction::EnvModalField { field, value } => {
            let Some(modal) = state.settings.environment_modal.as_mut() else {
                return;
            };
            match (modal, field) {
                (EnvironmentModal::Secret(form), EnvironmentField::SecretName) => {
                    form.name = value;
                    form.error = None;
                }
                (EnvironmentModal::Secret(form), EnvironmentField::SecretValue) => {
                    form.value = value;
                    form.error = None;
                }
                (EnvironmentModal::Secret(form), EnvironmentField::AllowedHosts) => {
                    form.allowed_hosts = value;
                    form.error = None;
                }
                (EnvironmentModal::Secret(form), EnvironmentField::PlaceholderEnv) => {
                    form.placeholder_env = value;
                    form.error = None;
                }
                (EnvironmentModal::Variable(form), EnvironmentField::VariableName) => {
                    form.name = value;
                    form.error = None;
                }
                (EnvironmentModal::Variable(form), EnvironmentField::VariableKey) => {
                    form.key = value;
                    form.error = None;
                }
                (EnvironmentModal::Variable(form), EnvironmentField::VariableValue) => {
                    form.value = value;
                    form.error = None;
                }
                (EnvironmentModal::Github(form), EnvironmentField::GithubToken) => {
                    form.token = value;
                    form.error = None;
                }
                _ => {}
            }
        }
        SettingsAction::EnvModalFocus(field) => {
            state.settings.focused_field = field.map(|field| field.id().to_string());
        }
        SettingsAction::EnvModalAuthFormat(index) => {
            if let Some(EnvironmentModal::Secret(form)) = state.settings.environment_modal.as_mut()
            {
                form.auth_format =
                    index.min(crate::ui::settings::state::NETWORK_SECRET_AUTH_FORMATS.len() - 1);
            }
        }
        SettingsAction::EnvPasteEnv => {
            let Some(modal) = state.settings.environment_modal.clone() else {
                return;
            };
            let pasted = crate::clipboard::system_clipboard()
                .borrow_mut()
                .read()
                .unwrap_or_default();
            let Some((key, value)) = parse_env_variable(&pasted) else {
                if let Some(modal) = state.settings.environment_modal.as_mut() {
                    match modal {
                        EnvironmentModal::Secret(form) => {
                            form.error =
                                Some("The clipboard has no KEY=VALUE line to paste.".to_string())
                        }
                        EnvironmentModal::Variable(form) => {
                            form.error =
                                Some("The clipboard has no KEY=VALUE line to paste.".to_string())
                        }
                        EnvironmentModal::Github(form) => {
                            form.error =
                                Some("Paste a GitHub token, not a KEY=VALUE line.".to_string())
                        }
                        EnvironmentModal::DeleteSecret(_)
                        | EnvironmentModal::DeleteVariable { .. } => {}
                    }
                }
                return;
            };
            match modal {
                EnvironmentModal::Secret(form) => {
                    if let Some(EnvironmentModal::Secret(live)) =
                        state.settings.environment_modal.as_mut()
                    {
                        live.name = key.clone();
                        live.value = value;
                        live.placeholder_env = key;
                        live.error = None;
                    }
                    let _ = form;
                }
                EnvironmentModal::Variable(form) => {
                    if let Some(EnvironmentModal::Variable(live)) =
                        state.settings.environment_modal.as_mut()
                    {
                        live.name = key.clone();
                        live.key = key;
                        live.value = value;
                        live.error = None;
                    }
                    let _ = form;
                }
                EnvironmentModal::Github(form) => {
                    if let Some(EnvironmentModal::Github(live)) =
                        state.settings.environment_modal.as_mut()
                    {
                        live.token = value;
                        live.error = None;
                    }
                    let _ = form;
                }
                EnvironmentModal::DeleteSecret(_) | EnvironmentModal::DeleteVariable { .. } => {}
            }
        }
        SettingsAction::EnvSaveModal => {
            let Some(modal) = state.settings.environment_modal.clone() else {
                return;
            };
            match modal {
                EnvironmentModal::Secret(form) => {
                    let name = form.name.trim().to_string();
                    let value = form.value.clone();
                    let hosts = form.allowed_hosts.trim().to_string();
                    if name.is_empty() || value.is_empty() || hosts.is_empty() {
                        if let Some(EnvironmentModal::Secret(live)) =
                            state.settings.environment_modal.as_mut()
                        {
                            live.error = Some(
                                "Name, secret value and at least one allowed host are required."
                                    .to_string(),
                            );
                        }
                        return;
                    }
                    let entry = crate::ui::settings::state::NetworkSecretEntry {
                        name: name.clone(),
                        value,
                        allowed_hosts: hosts,
                        auth_format: form.auth_format,
                        placeholder_env: form.placeholder_env.trim().to_string(),
                    };
                    match form.editing.as_deref() {
                        Some(old) => {
                            if let Some(existing) = state
                                .settings
                                .network_secrets
                                .iter_mut()
                                .find(|entry| entry.name == old)
                            {
                                *existing = entry;
                            } else {
                                state.settings.network_secrets.push(entry);
                            }
                        }
                        None => state.settings.network_secrets.push(entry),
                    }
                    state.settings.environment_modal = None;
                    state.settings.focused_field = None;
                    state.settings.close_select_menus();
                    state
                        .settings
                        .set_status(StatusKind::Success, format!("Saved the secret {name}."));
                }
                EnvironmentModal::Github(form) => {
                    let token = form.token.trim().to_string();
                    if token.is_empty() {
                        if let Some(EnvironmentModal::Github(live)) =
                            state.settings.environment_modal.as_mut()
                        {
                            live.error = Some("A GitHub token is required.".to_string());
                        }
                        return;
                    }
                    let entry = crate::ui::settings::state::EnvironmentVariableEntry {
                        name: "GitHub".to_string(),
                        key: "GITHUB_TOKEN".to_string(),
                        value: token,
                    };
                    if let Some(existing) = state
                        .settings
                        .environment_variables
                        .iter_mut()
                        .find(|entry| entry.key == "GITHUB_TOKEN")
                    {
                        *existing = entry;
                    } else {
                        state.settings.environment_variables.push(entry);
                    }
                    state.settings.environment_modal = None;
                    state.settings.focused_field = None;
                    state.settings.close_select_menus();
                    state.settings.set_status(
                        StatusKind::Success,
                        "GitHub connected · the token is stored as GITHUB_TOKEN.",
                    );
                }
                EnvironmentModal::Variable(form) => {
                    let name = form.name.trim().to_string();
                    let key = form.key.trim().to_string();
                    let value = form.value.clone();
                    if name.is_empty() || key.is_empty() || value.is_empty() {
                        if let Some(EnvironmentModal::Variable(live)) =
                            state.settings.environment_modal.as_mut()
                        {
                            live.error = Some("Name, key and value are required.".to_string());
                        }
                        return;
                    }
                    if key.chars().any(char::is_whitespace) {
                        if let Some(EnvironmentModal::Variable(live)) =
                            state.settings.environment_modal.as_mut()
                        {
                            live.error = Some("The key cannot contain spaces.".to_string());
                        }
                        return;
                    }
                    let entry = crate::ui::settings::state::EnvironmentVariableEntry {
                        name,
                        key: key.clone(),
                        value,
                    };
                    match form.editing.as_deref() {
                        Some(old) => {
                            if let Some(existing) = state
                                .settings
                                .environment_variables
                                .iter_mut()
                                .find(|entry| entry.key == old)
                            {
                                *existing = entry;
                            } else {
                                state.settings.environment_variables.push(entry);
                            }
                        }
                        None => state.settings.environment_variables.push(entry),
                    }
                    state.settings.environment_modal = None;
                    state.settings.focused_field = None;
                    state.settings.close_select_menus();
                    state.settings.set_status(
                        StatusKind::Success,
                        format!("Saved the environment variable {key}."),
                    );
                }
                EnvironmentModal::DeleteSecret(_) | EnvironmentModal::DeleteVariable { .. } => {}
            }
        }
        SettingsAction::EnvCloseModal => {
            state.settings.environment_modal = None;
            state.settings.focused_field = None;
            state.settings.close_select_menus();
        }
        SettingsAction::SetupRemoteWithAgent => {
            crate::actions::make_actions::open_setup_conversation(
                state,
                desktop,
                media,
                goble_core::config::SetupTarget::Remote,
            );
        }
        SettingsAction::SetupHubWithAgent => {
            crate::actions::make_actions::open_setup_conversation(
                state,
                desktop,
                media,
                goble_core::config::SetupTarget::Hub,
            );
        }
        SettingsAction::CheckUpdates => {
            state.check_for_updates();
            state
                .settings
                .set_status(StatusKind::Muted, "Asking the release host…");
        }
        SettingsAction::InstallUpdate => {
            state.install_available_update();
            state
                .settings
                .set_status(StatusKind::Muted, "Installing the offered release…");
        }
    }
    // After any dispatch, re-read anything a write changed that the page does
    // not own: the app's live theme, the remote choosers' view and the vault.
    if let Some(desktop) = desktop {
        state.settings.update_view = state.update_view.clone();
        let _ = desktop;
    }
}

/// The first `KEY=VALUE` line in pasted text (a `.env` line, with optional
/// `export`, quotes or a leading `#` skipped). Shared with the modal's Paste
/// .env action and pinned by a test.
pub(crate) fn parse_env_variable(text: &str) -> Option<(String, String)> {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty()
            || key.contains(char::is_whitespace)
            || !key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            continue;
        }
        let mut value = value.trim().to_string();
        if value.len() >= 2 {
            let first = value.chars().next().unwrap_or('\0');
            let last = value.chars().last().unwrap_or('\0');
            if (first == '"' && last == '"') || (first == '\'' && last == '\'') {
                value = value[1..value.len() - 1].to_string();
            }
        }
        return Some((key.to_string(), value));
    }
    None
}

fn page_model(state: &UiState) -> crate::ui::settings::pages::PageModel {
    pages::page_model(state.settings.page, &state.settings)
}

fn focused_row(state: &UiState) -> Option<crate::ui::settings::RowModel> {
    match state.settings.region {
        crate::ui::settings::SettingsRegion::Sheet => sheet_focused_row(state),
        _ => page_model(state).row_at(state.settings.row_index).cloned(),
    }
}

/// The open side sheet's form, as a section (title, fields, Save/Cancel).
fn sheet_model(state: &UiState) -> Option<crate::ui::settings::SectionModel> {
    pages::form_section(&state.settings)
}

fn sheet_focused_row(state: &UiState) -> Option<crate::ui::settings::RowModel> {
    let section = sheet_model(state)?;
    section
        .rows
        .iter()
        .filter(|row| !row.disabled && row.control.is_interactive())
        .nth(state.settings.sheet_row)
        .cloned()
}

fn sheet_row_count(state: &UiState) -> usize {
    sheet_model(state)
        .map(|section| {
            section
                .rows
                .iter()
                .filter(|row| !row.disabled && row.control.is_interactive())
                .count()
        })
        .unwrap_or(0)
}

/// Open a form in the side sheet: the sheet owns the keyboard.
/// Put the caret in the overlay's first editable field when it opens, so the
/// modal is keyboard-ready without a click and focus never starts behind it.
fn focus_first_model_field(state: &mut UiState) {
    let first = match state.settings.form.as_ref() {
        Some(SettingsForm::Model(form)) => form.first_focus_field(),
        _ => None,
    };
    state.settings.focused_field = first;
}

/// Put the caret in the agent-CLI overlay's first editable field when it opens.
fn focus_first_harness_field(state: &mut UiState) {
    let first = match state.settings.form.as_ref() {
        Some(SettingsForm::Harness(form)) => form.first_focus_field(),
        _ => None,
    };
    state.settings.focused_field = first;
}

fn open_sheet(state: &mut UiState) {
    state.settings.region = crate::ui::settings::SettingsRegion::Sheet;
    state.settings.sheet_row = 0;
    state.settings.focused_field = None;
    state.settings.theme_select_open = false;
    state.settings.sheet_scroll.borrow_mut().reset();
}

/// Close the side sheet and give the page its keyboard back.
fn close_sheet(state: &mut UiState) {
    clear_all_form_drafts(state);
    state.settings.form = None;
    state.settings.focused_field = None;
    state.settings.sheet_row = 0;
    if state.settings.region == crate::ui::settings::SettingsRegion::Sheet {
        state.settings.region = crate::ui::settings::SettingsRegion::Page;
    }
    state.settings.sheet_scroll.borrow_mut().reset();
}

/// Re-scan the catalog's harnesses on PATH and store the detection result.
fn load_harnesses(state: &mut UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(desktop) = desktop else {
        return;
    };
    state.settings.harnesses = desktop.list_harnesses();
}

fn step_focus(state: &mut UiState, delta: i32) {
    let delta = delta.signum();
    if delta == 0 {
        return;
    }
    match state.settings.region {
        crate::ui::settings::SettingsRegion::Rail => {
            let count = SettingsCategory::ALL.len() as i32;
            let next = (state.settings.nav_index as i32 + delta).rem_euclid(count);
            let page = SettingsCategory::ALL[next as usize];
            state.settings_set_page(page);
            state.settings.nav_index = next as usize;
            state.settings.row_index = 0;
            state.settings.focused_field = None;
        }
        crate::ui::settings::SettingsRegion::Page => {
            let count = page_model(state).control_count();
            if count == 0 {
                return;
            }
            state.settings.row_index =
                (state.settings.row_index as i32 + delta).clamp(0, count as i32 - 1) as usize;
            state.settings.focused_field = None;
        }
        crate::ui::settings::SettingsRegion::Sheet => {
            let count = sheet_row_count(state);
            if count == 0 {
                return;
            }
            state.settings.sheet_row =
                (state.settings.sheet_row as i32 + delta).clamp(0, count as i32 - 1) as usize;
            state.settings.focused_field = None;
        }
    }
}

fn activate(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<std::cell::RefCell<crate::media::MediaState>>,
) {
    match state.settings.region {
        crate::ui::settings::SettingsRegion::Rail => {
            if state.settings.search_focused {
                state.settings_search_navigate();
            } else {
                let page = SettingsCategory::ALL[state
                    .settings
                    .nav_index
                    .min(SettingsCategory::ALL.len() - 1)];
                state.settings_set_page(page);
                state.settings.region = crate::ui::settings::SettingsRegion::Page;
                state.settings.row_index = 0;
            }
        }
        crate::ui::settings::SettingsRegion::Page => {
            let Some(row) = focused_row(state) else {
                return;
            };
            // A text row puts the caret in its field on the first Enter; a
            // second one commits (the key handler routes Enter to CommitField
            // while the caret is in).
            if let ControlModel::Text { id, .. } = row.control.clone() {
                if state.settings.focused_field.as_deref() != Some(id.as_str()) {
                    state.settings.focused_field = Some(id.clone());
                    state.settings.set_draft(&id, control_value_text(&row));
                    return;
                }
            }
            if let Some(action) = row.primary_action() {
                handle(state, desktop, media, action);
            }
        }
        crate::ui::settings::SettingsRegion::Sheet => {
            let Some(row) = focused_row(state) else {
                return;
            };
            if let ControlModel::Text { id, .. } = row.control.clone() {
                if state.settings.focused_field.as_deref() != Some(id.as_str()) {
                    state.settings.focused_field = Some(id.clone());
                    state.settings.set_draft(&id, control_value_text(&row));
                    return;
                }
            }
            if let Some(action) = row.primary_action() {
                handle(state, desktop, media, action);
            }
        }
    }
}

fn control_value_text(row: &crate::ui::settings::RowModel) -> String {
    match &row.control {
        ControlModel::Text { value, .. } => value.clone(),
        ControlModel::Select {
            options, selected, ..
        } => options.get(*selected).cloned().unwrap_or_default(),
        _ => String::new(),
    }
}

fn commit_field(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<std::cell::RefCell<crate::media::MediaState>>,
    id: &str,
) {
    state.settings.focused_field = None;
    // Form and draft-only fields are committed by the form's own Save button;
    // committing the row just keeps the draft.
    if is_form_field(id) {
        return;
    }
    if id == "env_new_group" || id.starts_with("env.") || id.starts_with("vault.") {
        return;
    }
    let value = state.settings.drafts.get(id).cloned().unwrap_or_default();
    let Some(desktop) = desktop else {
        no_service(state);
        return;
    };
    let path = id.to_string();
    write_ops(
        state,
        desktop,
        ConfigFile::Config,
        vec![fields::text_op(&path, &value)],
    );
    state.settings.clear_draft(id);
}

fn is_form_field(id: &str) -> bool {
    id.starts_with("model-form.")
        || id.starts_with("connector-form.")
        || id.starts_with("host-form.")
        || id.starts_with("harness-form.")
        || id.starts_with("browser-rules.")
}

fn set_select(state: &mut UiState, desktop: Option<&Arc<DesktopState>>, path: &str, index: usize) {
    let Some(desktop) = desktop else {
        no_service(state);
        return;
    };
    match path {
        "connector-form.transport" => {
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                form.transport = index.min(1);
            }
            return;
        }
        "models.default" => {
            let slug = state
                .settings
                .models()
                .get(index)
                .map(|model| model.slug.clone());
            if let Some(slug) = slug {
                let expected = state.settings.config_revision();
                match desktop.set_default_model_config(&slug, expected.as_ref()) {
                    Ok(view) => {
                        state.adopt_settings_view(view);
                        state.settings.set_status(
                            StatusKind::Success,
                            format!("New sessions start on {slug}."),
                        );
                        state.refresh_settings_all(desktop);
                    }
                    Err(error) => write_error(state, desktop, error),
                }
            }
            return;
        }
        "theme.preset" => {
            // Picking a palette is the whole base, so the five channel
            // overrides are dropped with it: the page then shows the palette as
            // the preset defines it, exactly like the old theme picker.
            let mut ops = vec![fields::palette_select_op(
                &state.settings,
                "theme.preset",
                index,
            )];
            for key in ["accent", "primary", "secondary", "bg", "surface"] {
                ops.push(fields::reset_op(&format!("theme.{key}")));
            }
            state.settings.theme_select_open = false;
            write_ops(state, desktop, ConfigFile::Config, ops);
            return;
        }
        "theme.mode" => {
            // The segment is System/Light/Dark. `[theme] dark` stays the
            // resolved base for older readers and for System; `mode` records
            // the user's choice so it reloads exactly.
            let (mode, dark) = match index {
                0 => ("system", state.settings_dark_mode),
                1 => ("light", false),
                _ => ("dark", true),
            };
            let ops = vec![
                fields::select_op("theme.mode", Some(mode)),
                fields::bool_op("theme.dark", dark),
            ];
            write_ops(state, desktop, ConfigFile::Config, ops);
            return;
        }
        "theme.contrast" => {
            let value = if index == 1 { "strong" } else { "default" };
            let op = fields::select_op("theme.contrast", Some(value));
            write_ops(state, desktop, ConfigFile::Config, vec![op]);
            return;
        }
        "app.font_family" => {
            let value = fields::font_options().get(index).cloned();
            if let Some(value) = value {
                let op = fields::select_op("app.font_family", Some(&value));
                write_ops(state, desktop, ConfigFile::Config, vec![op]);
            }
            return;
        }
        "app.font_size" => {
            const SIZES: [f32; 3] = [12.0, 14.0, 16.0];
            if let Some(px) = SIZES.get(index) {
                let op = fields::number_op("app.font_size", px / 14.0);
                write_ops(state, desktop, ConfigFile::Config, vec![op]);
            }
            return;
        }
        "app.conversation_width" => {
            const WIDTHS: [&str; 4] = ["narrow", "default", "wide", "fill"];
            if let Some(width) = WIDTHS.get(index) {
                let op = fields::select_op("app.conversation_width", Some(width));
                write_ops(state, desktop, ConfigFile::Config, vec![op]);
            }
            return;
        }
        "app.approval_mode" => {
            let modes = fields::approval_modes();
            if let Some(mode) = modes.get(index) {
                let op = fields::select_op("app.approval_mode", Some(mode));
                write_ops(state, desktop, ConfigFile::Config, vec![op]);
            }
            return;
        }
        "app.send_message_shortcut" => {
            let value = if index == 1 { "cmd-enter" } else { "enter" };
            let op = fields::select_op("app.send_message_shortcut", Some(value));
            write_ops(state, desktop, ConfigFile::Config, vec![op]);
            return;
        }
        "remote.mode" => {
            let value = if index == 1 { "gateway" } else { "platform" };
            let op = fields::select_op("remote.mode", Some(value));
            write_ops(state, desktop, ConfigFile::Config, vec![op]);
            return;
        }
        _ => {}
    }
    // The row's select options are labels; the stored value is the label unless
    // a page built the options from a value list. The generic path stores the
    // option text, which is what `FIELDS` enums use.
    let Some(row) = focused_row(state) else {
        return;
    };
    let value = match &row.control {
        ControlModel::Select { options, .. } => options.get(index).cloned(),
        _ => None,
    };
    let Some(value) = value else {
        return;
    };
    let op = fields::select_op(path, Some(&value));
    write_ops(state, desktop, ConfigFile::Config, vec![op]);
}

fn write_ops(
    state: &mut UiState,
    desktop: &Arc<DesktopState>,
    file: ConfigFile,
    ops: Vec<ConfigOp>,
) {
    let _ = write_ops_result(state, desktop, file, ops);
}

/// The write path with its outcome returned, for a surface that shows the
/// service's own sentence (Plugins → Subagent limits) instead of the settings
/// page's generic notice.
fn write_ops_result(
    state: &mut UiState,
    desktop: &Arc<DesktopState>,
    file: ConfigFile,
    ops: Vec<ConfigOp>,
) -> Result<goble_core::config::ConfigView, ConfigError> {
    let expected = state.settings.revision(file);
    match desktop.apply_setting_ops(file, &ops, expected.as_ref()) {
        Ok(view) => {
            state.adopt_settings_view(view.clone());
            state.settings.set_status(
                StatusKind::Success,
                format!("Saved to {}.", file.file_name()),
            );
            state.refresh_settings_all(desktop);
            Ok(view)
        }
        Err(error) => {
            write_error(state, desktop, error.clone());
            Err(error)
        }
    }
}

fn write_error(state: &mut UiState, desktop: &Arc<DesktopState>, error: ConfigError) {
    if error.is_conflict() {
        // The file is the truth: reload it and ask for the edit again instead
        // of overwriting the other writer's change.
        state.refresh_settings_files(desktop);
        let file = error.file().unwrap_or(ConfigFile::Config);
        state.settings.conflict_notice(file);
        return;
    }
    let file = error.file().unwrap_or(ConfigFile::Config);
    state.settings.notice(
        StatusKind::Error,
        format!("{}: {}", file.file_name(), error.notice()),
    );
}

fn no_service(state: &mut UiState) {
    state.settings.notice(
        StatusKind::Muted,
        "This build has no desktop service, so the settings files were not touched.",
    );
}

// ---------------------------------------------------------------------------
// The forms
// ---------------------------------------------------------------------------

fn clear_form_drafts(state: &mut UiState, prefix: &str) {
    let keys: Vec<String> = state
        .settings
        .drafts
        .keys()
        .filter(|key| key.starts_with(prefix))
        .cloned()
        .collect();
    for key in keys {
        state.settings.drafts.remove(&key);
    }
}

fn clear_all_form_drafts(state: &mut UiState) {
    clear_form_drafts(state, "model-form.");
    clear_form_drafts(state, "connector-form.");
    clear_form_drafts(state, "host-form.");
    clear_form_drafts(state, "harness-form.");
    clear_form_drafts(state, "browser-rules.");
}

fn model_form_id(field: ModelFormField) -> &'static str {
    field.id()
}

fn connector_form_id(field: crate::ui::settings::state::ConnectorFormField) -> &'static str {
    use crate::ui::settings::state::ConnectorFormField as F;
    match field {
        F::Name => "connector-form.name",
        F::Url => "connector-form.url",
        F::Command => "connector-form.command",
        F::Args => "connector-form.args",
    }
}

fn host_form_id(field: crate::ui::settings::state::HostFormField) -> &'static str {
    use crate::ui::settings::state::HostFormField as F;
    match field {
        F::Name => "host-form.name",
        F::Host => "host-form.host",
        F::User => "host-form.user",
        F::Port => "host-form.port",
        F::Identity => "host-form.identity",
    }
}

fn update_model_form(state: &mut UiState, field: ModelFormField, value: String) {
    if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
        match field {
            // The legacy `Slug` field is the custom provider's route id.
            ModelFormField::ProviderId | ModelFormField::Slug => form.provider_id = value,
            ModelFormField::DisplayName => form.display_name = value,
            ModelFormField::Name => {
                form.display_name = value.clone();
                if let Some(row) = form.models.first_mut() {
                    row.name = value;
                }
            }
            ModelFormField::BaseUrl => form.base_url = value,
            ModelFormField::ApiKey => form.api_key = value,
            ModelFormField::ApiKeyEnv => form.api_key_env = value,
            ModelFormField::ModelId => {
                if let Some(row) = form.models.first_mut() {
                    row.id = value;
                }
            }
            ModelFormField::MaxCompletionTokens => {
                if let Some(row) = form.models.first_mut() {
                    row.max_output_tokens = value;
                }
            }
            ModelFormField::ContextWindow => {
                if let Some(row) = form.models.first_mut() {
                    row.context_window = value;
                }
            }
        }
    }
}

fn update_form_draft(state: &mut UiState, id: &str, value: &str) {
    let value = value.to_string();
    match id {
        "model-form.slug" => update_model_form(state, ModelFormField::Slug, value),
        "model-form.model_id" => update_model_form(state, ModelFormField::ModelId, value),
        "model-form.name" => update_model_form(state, ModelFormField::Name, value),
        "model-form.base_url" => update_model_form(state, ModelFormField::BaseUrl, value),
        "model-form.api_key" => update_model_form(state, ModelFormField::ApiKey, value),
        "model-form.api_key_env" => update_model_form(state, ModelFormField::ApiKeyEnv, value),
        "model-form.max_tokens" => {
            update_model_form(state, ModelFormField::MaxCompletionTokens, value)
        }
        "model-form.context_window" => {
            update_model_form(state, ModelFormField::ContextWindow, value)
        }
        "connector-form.name" => {
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                form.name = value;
            }
        }
        "connector-form.url" => {
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                form.url = value;
            }
        }
        "connector-form.command" => {
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                form.command = value;
            }
        }
        "connector-form.args" => {
            if let Some(SettingsForm::Connector(form)) = state.settings.form.as_mut() {
                form.args = value;
            }
        }
        "browser-rules.allowed" => {
            if let Some(SettingsForm::BrowserRules(form)) = state.settings.form.as_mut() {
                form.allowed = value;
            }
        }
        "browser-rules.denied" => {
            if let Some(SettingsForm::BrowserRules(form)) = state.settings.form.as_mut() {
                form.denied = value;
            }
        }
        "host-form.name" => {
            if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
                form.name = value;
            }
        }
        "host-form.host" => {
            if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
                form.host = value;
            }
        }
        "host-form.user" => {
            if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
                form.user = value;
            }
        }
        "host-form.port" => {
            if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
                form.port = value;
            }
        }
        "host-form.identity" => {
            if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
                form.identity = value;
            }
        }
        _ => {}
    }
}

/// Save the browser subagent's URL rules from the open sheet, then close it and
/// report what was stored on the Browser Subagent row.
fn save_browser_rules(state: &mut UiState) {
    let Some(SettingsForm::BrowserRules(form)) = state.settings.form.clone() else {
        return;
    };
    let allowed = parse_rule_lines(&form.allowed);
    let denied = parse_rule_lines(&form.denied);
    state.settings.browser_rules_allowed = allowed;
    state.settings.browser_rules_denied = denied;
    let text = format!(
        "Saved {} allowed and {} denied browser rules.",
        state.settings.browser_rules_allowed.len(),
        state.settings.browser_rules_denied.len(),
    );
    state.settings.browser_rules_status = Some((StatusKind::Success, text.clone()));
    state.settings.set_status(StatusKind::Success, text);
    close_sheet(state);
}

/// One non-empty, trimmed rule per line; duplicates are collapsed so saving the
/// same draft twice does not double a rule.
fn parse_rule_lines(text: &str) -> Vec<String> {
    let mut rules: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !rules.iter().any(|rule| rule == line) {
            rules.push(line.to_string());
        }
    }
    rules
}

/// A toggle that belongs to an open form is handled here and answers `Some`.
fn form_toggle(state: &mut SettingsUiState, path: &str, value: bool) -> Option<bool> {
    match path {
        "model-form.hidden" => {
            if let Some(SettingsForm::Model(form)) = state.form.as_mut() {
                form.hidden = value;
                return Some(true);
            }
        }
        "model-form.set_default" => {
            if let Some(SettingsForm::Model(form)) = state.form.as_mut() {
                form.set_default = value;
                return Some(true);
            }
        }
        "connector-form.enabled" => {
            if let Some(SettingsForm::Connector(form)) = state.form.as_mut() {
                form.enabled = value;
                return Some(true);
            }
        }
        "harness-form.enabled" => {
            if let Some(SettingsForm::Harness(form)) = state.form.as_mut() {
                form.enabled = value;
                return Some(true);
            }
        }
        _ => {}
    }
    None
}

fn parse_optional<T: std::str::FromStr>(value: &str) -> Option<T> {
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        value.parse().ok()
    }
}

/// Dismiss the model overlay. A clean form closes immediately; a dirty one
/// first raises the discard confirmation (the second request clears it and
/// returns to the form). The overlay's X, Cancel, Escape and outside press all
/// come through here.
fn request_close_model(state: &mut UiState) {
    if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
        if form.busy {
            return;
        }
        if form.confirm_discard {
            form.confirm_discard = false;
            return;
        }
        if form.dirty {
            form.confirm_discard = true;
            return;
        }
    }
    close_sheet(state);
}

/// The probe/discovery target: exactly what the form currently shows.
fn probe_draft(form: &ModelForm) -> ModelProbeDraft {
    ModelProbeDraft {
        base_url: non_empty(&form.base_url),
        api_key: non_empty(&form.api_key),
        api_key_env: non_empty(&form.api_key_env),
        provider_hint: non_empty(&form.provider_route()),
        protocol: non_empty(&form.protocol),
    }
}

/// Fetch available models against the endpoint the form shows. Nothing is
/// saved: a successful reply only opens the searchable picker.
fn discover_models(state: &mut UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(desktop) = desktop else {
        no_service(state);
        return;
    };
    let Some(SettingsForm::Model(form)) = state.settings.form.clone() else {
        return;
    };
    if form.busy {
        return;
    }
    if let Some(reason) = form.discovery_blocker() {
        if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
            form.status = Some((StatusKind::Error, reason));
        }
        return;
    }
    let mut draft = probe_draft(&form);
    // Editing a provider with a saved key: the redacted form never carries it,
    // so the discovery request resolves it from the same config entry a turn
    // would use instead of asking the user to retype it.
    if draft.api_key.is_none() {
        let route = form.provider_route();
        let model_id = form
            .models
            .iter()
            .find(|row| !row.id.trim().is_empty())
            .map(|row| row.id.trim().to_string());
        if let Some(model_id) = model_id {
            if let Some(setting) = desktop.effective_llm_setting(&route, &model_id) {
                if !setting.api_key.trim().is_empty() {
                    draft.api_key = Some(setting.api_key);
                }
            }
        }
    }
    if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
        form.busy = true;
        form.status = None;
        form.errors.clear();
    }
    let result = desktop.probe_model_draft(&draft);
    if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
        form.busy = false;
    }
    match result {
        Ok(report) if report.ok => {
            let mut seen = std::collections::BTreeSet::new();
            let candidates: Vec<ModelCandidate> = if report.details.is_empty() {
                report
                    .models
                    .into_iter()
                    .filter(|id| seen.insert(id.clone()))
                    .map(|id| ModelCandidate {
                        id,
                        input_types: vec!["text".to_string()],
                        ..ModelCandidate::default()
                    })
                    .collect()
            } else {
                report
                    .details
                    .into_iter()
                    .filter(|model| seen.insert(model.id.clone()))
                    .map(ModelCandidate::from)
                    .collect()
            };
            if candidates.is_empty() {
                if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                    form.status = Some((
                        StatusKind::Warning,
                        "The provider listed no models. Add them by hand.".to_string(),
                    ));
                }
                return;
            }
            let configured: std::collections::BTreeSet<String> = form
                .models
                .iter()
                .map(|row| row.id.trim().to_string())
                .filter(|id| !id.is_empty())
                .collect();
            let picked = if configured.is_empty() {
                candidates.iter().map(|model| model.id.clone()).collect()
            } else {
                candidates
                    .iter()
                    .filter(|model| configured.contains(&model.id))
                    .map(|model| model.id.clone())
                    .collect()
            };
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.fetch = Some(ModelFetchState {
                    candidates,
                    picked,
                    search: String::new(),
                    picker_open: true,
                });
                form.status = None;
            }
        }
        Ok(report) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.status = Some((StatusKind::Error, report.note));
            }
        }
        Err(error) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.status = Some((StatusKind::Error, error));
            }
        }
    }
}

/// Apply the picker's checked candidates to the editable rows. Checked
/// candidates that are new are appended with their disclosed metadata; rows
/// whose id is absent from the reply are kept; a checked configured row keeps
/// its tuned values.
fn apply_fetch(state: &mut UiState) {
    let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() else {
        return;
    };
    let Some(fetch) = form.fetch.clone() else {
        return;
    };
    let listed: std::collections::BTreeSet<String> = fetch
        .candidates
        .iter()
        .map(|model| model.id.clone())
        .collect();
    let configured = !form.models.is_empty();
    let kept: Vec<ModelRowDraft> = form
        .models
        .iter()
        .filter(|row| {
            let id = row.id.trim();
            id.is_empty() || !listed.contains(id) || fetch.picked.contains(id)
        })
        .cloned()
        .collect();
    let kept_ids: std::collections::BTreeSet<String> = kept
        .iter()
        .map(|row| row.id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect();
    let added: Vec<ModelRowDraft> = fetch
        .candidates
        .iter()
        .filter(|candidate| {
            fetch.picked.contains(&candidate.id) && !kept_ids.contains(&candidate.id)
        })
        .map(ModelRowDraft::from_candidate)
        .collect();
    if configured && kept.is_empty() && added.is_empty() {
        form.status = Some((
            StatusKind::Error,
            "Keep at least one model checked.".to_string(),
        ));
        return;
    }
    let mut models = kept;
    models.extend(added);
    form.models = models;
    form.fetch = None;
    form.status = None;
    form.errors.clear();
    form.dirty = true;
}

/// The slug a `[model.*]` table is written under. Existing rows keep their
/// table; a new row gets the provider's route when it is free, else
/// `<route>-<model-id>`.
fn model_slug(
    route: &str,
    model_id: &str,
    existing: &std::collections::BTreeMap<String, String>,
    used: &mut std::collections::BTreeSet<String>,
) -> String {
    if let Some(slug) = existing.get(model_id) {
        used.insert(slug.clone());
        return slug.clone();
    }
    let segment = |value: &str| {
        let mut out = String::new();
        let mut dash = false;
        for ch in value.chars() {
            if ch.is_ascii_alphanumeric() {
                out.push(ch.to_ascii_lowercase());
                dash = false;
            } else if !dash && !out.is_empty() {
                out.push('-');
                dash = true;
            }
        }
        let out = out.trim_matches('-').to_string();
        if out.is_empty() {
            "model".to_string()
        } else {
            out
        }
    };
    let mut slug = if route.trim().is_empty() {
        segment(model_id)
    } else if !used.contains(route) {
        route.to_string()
    } else {
        format!("{route}-{}", segment(model_id))
    };
    let base = slug.clone();
    let mut suffix = 2;
    while used.contains(&slug) {
        slug = format!("{base}-{suffix}");
        suffix += 1;
    }
    used.insert(slug.clone());
    slug
}

fn save_model_form(state: &mut UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(desktop) = desktop else {
        no_service(state);
        return;
    };
    let Some(SettingsForm::Model(form)) = state.settings.form.clone() else {
        return;
    };
    if form.busy {
        return;
    }
    let all_models = state.settings.models();
    let route = form.provider_route();
    let existing_models: Vec<_> = all_models
        .iter()
        .filter(|model| model.provider.clone().unwrap_or_else(|| model.slug.clone()) == route)
        .cloned()
        .collect();
    let existing_provider_ids: Vec<String> = all_models
        .iter()
        .map(|model| model.provider.clone().unwrap_or_else(|| model.slug.clone()))
        .filter(|id| id != &route)
        .collect();
    let errors = form.validate(&existing_provider_ids);
    if !errors.is_empty() {
        if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
            form.errors = errors;
            form.status = Some((
                StatusKind::Error,
                "Check the highlighted fields before saving.".to_string(),
            ));
        }
        state
            .settings
            .set_status(StatusKind::Error, "Model provider was not saved.");
        return;
    }
    let protocol = form.protocol().id().to_string();
    let mut existing_slug: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    for model in &existing_models {
        existing_slug.insert(model.model_id.clone(), model.slug.clone());
    }
    let mut used: std::collections::BTreeSet<String> = all_models
        .iter()
        .filter(|model| model.provider.clone().unwrap_or_else(|| model.slug.clone()) != route)
        .map(|model| model.slug.clone())
        .collect();
    let mut ops: Vec<ConfigOp> = Vec::new();
    let mut saved_slugs: Vec<String> = Vec::new();
    let mut first_slug: Option<String> = None;
    let api_key = if form.remove_key {
        Some(String::new())
    } else if form.api_key.trim().is_empty() {
        None
    } else {
        Some(form.api_key.trim().to_string())
    };
    let mut rows: Vec<(usize, &ModelRowDraft, String)> = Vec::new();
    for (index, row) in form.models.iter().enumerate() {
        if row.id.trim().is_empty() {
            continue;
        }
        let slug = model_slug(&route, row.id.trim(), &existing_slug, &mut used);
        rows.push((index, row, slug));
    }
    for (index, row, slug) in &rows {
        let id = row.id.trim();
        let path = |leaf: &str| ["model".to_string(), slug.clone(), leaf.to_string()];
        let set = |ops: &mut Vec<ConfigOp>, leaf: &str, value: ConfigValue| {
            let path = path(leaf);
            let refs: Vec<&str> = path.iter().map(String::as_str).collect();
            ops.push(ConfigOp::set(&refs, value));
        };
        let unset = |ops: &mut Vec<ConfigOp>, leaf: &str| {
            let path = path(leaf);
            let refs: Vec<&str> = path.iter().map(String::as_str).collect();
            ops.push(ConfigOp::unset(&refs));
        };
        set(&mut ops, "model", ConfigValue::Str(id.to_string()));
        if row.name.trim().is_empty() {
            unset(&mut ops, "name");
        } else {
            set(
                &mut ops,
                "name",
                ConfigValue::Str(row.name.trim().to_string()),
            );
        }
        set(
            &mut ops,
            "base_url",
            ConfigValue::Str(form.base_url.trim().to_string()),
        );
        set(&mut ops, "provider", ConfigValue::Str(route.clone()));
        set(&mut ops, "protocol", ConfigValue::Str(protocol.clone()));
        let mut inputs = row.input_types.clone();
        inputs.sort();
        inputs.dedup();
        set(&mut ops, "input_types", ConfigValue::StrArray(inputs));
        set(&mut ops, "order", ConfigValue::Int(*index as i64));
        set(&mut ops, "hidden", ConfigValue::Bool(form.hidden));
        if form.api_key_env.trim().is_empty() {
            unset(&mut ops, "api_key_env");
        } else {
            set(
                &mut ops,
                "api_key_env",
                ConfigValue::Str(form.api_key_env.trim().to_string()),
            );
        }
        if let Some(key) = &api_key {
            if key.is_empty() {
                unset(&mut ops, "api_key");
            } else {
                set(&mut ops, "api_key", ConfigValue::Str(key.clone()));
            }
        }
        match row.context_window.trim().parse::<u64>() {
            Ok(value) if value > 0 => {
                set(&mut ops, "context_window", ConfigValue::Int(value as i64));
            }
            _ => unset(&mut ops, "context_window"),
        }
        match row.max_output_tokens.trim().parse::<u32>() {
            Ok(value) if value > 0 => {
                set(
                    &mut ops,
                    "max_completion_tokens",
                    ConfigValue::Int(value as i64),
                );
            }
            _ => unset(&mut ops, "max_completion_tokens"),
        }
        if first_slug.is_none() {
            first_slug = Some(slug.clone());
        }
        saved_slugs.push(slug.clone());
    }
    // A provider edit also removes the tables its draft no longer names (a
    // deleted row, or a renamed provider route).
    for model in &existing_models {
        if !saved_slugs.contains(&model.slug) {
            let path = ["model", model.slug.as_str()];
            ops.push(ConfigOp::unset(&path));
            if model.is_default {
                ops.push(ConfigOp::unset(&["models", "default"]));
            }
        }
    }
    if form.set_default {
        if let Some(slug) = &first_slug {
            ops.push(ConfigOp::set(
                &["models", "default"],
                ConfigValue::Str(slug.clone()),
            ));
        }
    }
    let expected = state.settings.config_revision();
    match desktop.apply_setting_ops(ConfigFile::Config, &ops, expected.as_ref()) {
        Ok(view) => {
            state.adopt_settings_view(view);
            close_sheet(state);
            let saved = saved_slugs.len();
            state.settings.set_status(
                StatusKind::Success,
                format!("Saved {route} and {saved} model(s) to config.toml."),
            );
            state.refresh_settings_all(desktop);
        }
        Err(error) => {
            if let Some(SettingsForm::Model(form)) = state.settings.form.as_mut() {
                form.status = Some((StatusKind::Error, error.notice()));
            }
            write_error(state, desktop, error);
        }
    }
}

fn save_connector_form(state: &mut UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(desktop) = desktop else {
        no_service(state);
        return;
    };
    let Some(SettingsForm::Connector(form)) = state.settings.form.clone() else {
        return;
    };
    let field = |id: &str, fallback: &str| state.settings.draft(id, fallback).trim().to_string();
    let name = if form.editing.is_some() {
        form.editing.clone().unwrap_or_else(|| form.name.clone())
    } else {
        field("connector-form.name", &form.name)
    };
    if name.is_empty() {
        state.settings.set_status(
            StatusKind::Error,
            "A connector needs a name (its table key).",
        );
        return;
    }
    let transport = if form.transport == 0 {
        McpTransportDraft::Http {
            url: field("connector-form.url", &form.url),
        }
    } else {
        McpTransportDraft::Stdio {
            command: field("connector-form.command", &form.command),
            args: field("connector-form.args", &form.args)
                .split_whitespace()
                .map(str::to_string)
                .collect(),
            env: BTreeMap::new(),
        }
    };
    let draft = McpDraft {
        transport,
        enabled: form.enabled,
    };
    let expected = state.settings.config_revision();
    match desktop.upsert_mcp_config(&name, &draft, expected.as_ref()) {
        Ok(view) => {
            state.adopt_settings_view(view);
            close_sheet(state);
            state.settings.set_status(
                StatusKind::Success,
                format!("Saved [mcp_servers.{name}] and synced the registry."),
            );
            state.refresh_settings_all(desktop);
        }
        Err(error) => write_error(state, desktop, error),
    }
}

fn save_host_form(state: &mut UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(desktop) = desktop else {
        no_service(state);
        return;
    };
    let Some(SettingsForm::Host(form)) = state.settings.form.clone() else {
        return;
    };
    let field = |id: &str, fallback: &str| state.settings.draft(id, fallback).trim().to_string();
    let mut checked = form.clone();
    checked.name = field("host-form.name", &form.name);
    checked.host = field("host-form.host", &form.host);
    checked.user = field("host-form.user", &form.user);
    checked.port = field("host-form.port", &form.port);
    checked.identity = field("host-form.identity", &form.identity);
    let existing: Vec<String> = state
        .settings
        .saved_hosts()
        .iter()
        .map(|host| host.name.clone())
        .collect();
    let errors = checked.validate(&existing);
    if !errors.is_empty() {
        if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
            form.errors = errors;
            form.status = Some((
                StatusKind::Error,
                "Check the highlighted fields before adding the host.".to_string(),
            ));
        }
        state
            .settings
            .set_status(StatusKind::Error, "Host was not saved.");
        return;
    }
    let draft = HostDraft {
        name: checked.name,
        host: checked.host,
        user: non_empty(&checked.user),
        port: parse_optional::<u16>(&checked.port),
        identity: non_empty(&checked.identity),
    };
    let expected = state.settings.revision(ConfigFile::Hosts);
    match desktop.upsert_host(form.editing.as_deref(), &draft, expected.as_ref()) {
        Ok(view) => {
            state.adopt_settings_view(view);
            close_sheet(state);
            state
                .settings
                .set_status(StatusKind::Success, format!("Saved host {}.", draft.name));
            state.refresh_settings_all(desktop);
        }
        Err(error) => {
            if let Some(SettingsForm::Host(form)) = state.settings.form.as_mut() {
                form.status = Some((StatusKind::Error, error.notice()));
            }
            write_error(state, desktop, error);
        }
    }
}

fn commit_project_rename(state: &mut UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(project) = state.settings.open_project.clone() else {
        return;
    };
    let name = state.settings.project_name_draft.trim().to_string();
    let desktop_state = desktop.map(|desktop| &**desktop);
    match state.rename_project(&project, &name, desktop_state) {
        Ok(()) => {
            state.settings.project_name_editing = false;
            state.settings.project_name_focused = false;
            state.settings.project_name_draft.clear();
            state
                .settings
                .set_status(StatusKind::Success, format!("Renamed project to {name}."));
        }
        Err(error) => {
            state.settings.set_status(StatusKind::Error, error);
        }
    }
}

fn add_folder_to_open_project(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    path: &str,
) {
    let Some(project) = state.settings.open_project.clone() else {
        return;
    };
    let desktop_state = desktop.map(|desktop| &**desktop);
    if state.add_project_folder(&project, path, desktop_state) {
        state
            .settings
            .set_status(StatusKind::Success, format!("Added folder {path}."));
    } else if !path.trim().is_empty() {
        state.settings.set_status(
            StatusKind::Warning,
            "That folder is already part of this project.",
        );
    }
}

fn save_harness_form(state: &mut UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(desktop) = desktop else {
        no_service(state);
        return;
    };
    let Some(SettingsForm::Harness(form)) = state.settings.form.clone() else {
        return;
    };
    let Some(id) = form.editing.clone().filter(|id| !id.trim().is_empty()) else {
        if let Some(SettingsForm::Harness(form)) = state.settings.form.as_mut() {
            form.status = Some((
                StatusKind::Error,
                "A harness override needs a catalog id.".to_string(),
            ));
        }
        state
            .settings
            .set_status(StatusKind::Error, "A harness override needs a catalog id.");
        return;
    };
    let field = |id: &str, fallback: &str| state.settings.draft(id, fallback).trim().to_string();
    let command = non_empty(&field("harness-form.command", &form.command));
    let args: Vec<String> = field("harness-form.args", &form.args)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let draft = HarnessDraft {
        enabled: Some(form.enabled),
        command,
        // An empty argument list clears the override array rather than leaving
        // the catalog's arguments in place: the form shows what will launch.
        args: Some(args),
        env: None,
    };
    let expected = state.settings.config_revision();
    match desktop.upsert_harness(&id, &draft, expected.as_ref()) {
        Ok(view) => {
            state.adopt_settings_view(view);
            close_sheet(state);
            start_harness_scan(state, desktop);
            state.settings.set_status(
                StatusKind::Success,
                format!("Saved [harness.{id}] to config.toml."),
            );
        }
        Err(error) => {
            if let Some(SettingsForm::Harness(form)) = state.settings.form.as_mut() {
                form.status = Some((StatusKind::Error, error.notice()));
            }
            write_error(state, desktop, error);
        }
    }
}

/// After a harness write, re-read the detection so the row's status is the
/// service's answer, not a stale one.
fn start_harness_scan(state: &mut UiState, desktop: &Arc<DesktopState>) {
    state.settings.harnesses = desktop.list_harnesses();
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// Keep the `RemoteMode` import referenced: the remote-mode select writes the
/// spelling this enum owns.
#[allow(dead_code)]
fn _mode(mode: RemoteMode) -> String {
    match mode {
        RemoteMode::Platform => "platform".to_string(),
        RemoteMode::Gateway => "gateway".to_string(),
    }
}

/// Keep `ConfigRevision` named: the dispatch always fences against the revision
/// the page rendered from.
#[allow(dead_code)]
fn _revision(_: &ConfigRevision) {}

/// 370: write the custom shortcut map through the app's settings store.
fn persist_shortcuts(state: &UiState, desktop: Option<&Arc<DesktopState>>) {
    let Some(desktop) = desktop else { return };
    match serde_json::to_string(&state.settings.shortcuts) {
        Ok(json) => {
            if let Err(error) = desktop.set_ui_shortcuts(&json) {
                log::warn!("set_ui_shortcuts failed: {error}");
            }
        }
        Err(error) => log::warn!("serialize shortcuts failed: {error}"),
    }
}
