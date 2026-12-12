//! Settings action bindings: one field of [`UiActions`] per
//! callback this surface owns. Moved verbatim from the former `make_actions`.

use super::*;

pub(super) struct SettingsBindings {
    pub on_settings_back: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_dark_mode: Rc<RefCell<dyn FnMut(bool)>>,
    pub on_set_theme_primary: Rc<RefCell<dyn FnMut(String)>>,
    pub on_set_theme_secondary: Rc<RefCell<dyn FnMut(String)>>,
    pub on_set_theme_accent: Rc<RefCell<dyn FnMut(String)>>,
    pub on_set_theme_bg: Rc<RefCell<dyn FnMut(String)>>,
    pub on_set_theme_surface: Rc<RefCell<dyn FnMut(String)>>,
    pub on_set_theme_preset: Rc<RefCell<dyn FnMut(Option<goble_ui::theme::ThemePreset>)>>,
    pub on_save_llm: Rc<RefCell<dyn FnMut(String, String, String, String, String)>>,
    pub on_add_worker: Rc<RefCell<dyn FnMut(String, String)>>,
    pub on_remove_worker: Rc<RefCell<dyn FnMut(String)>>,
    pub on_open_url: Rc<RefCell<dyn FnMut(String)>>,
    pub on_config_llm_key: Rc<RefCell<dyn FnMut()>>,
    pub on_open_config_file: Rc<RefCell<dyn FnMut()>>,
    pub on_file_chip_select: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_file_chip_close: Rc<RefCell<dyn FnMut(u64, String)>>,
    pub on_choose_workspace: Rc<RefCell<dyn FnMut(WorkspaceRouting)>>,
    pub on_close_llm_dialog: Rc<RefCell<dyn FnMut()>>,
    pub on_dismiss_llm_key_banner: Rc<RefCell<dyn FnMut()>>,
    pub on_dismiss_workspace_choice: Rc<RefCell<dyn FnMut()>>,
    pub on_dismiss_onboarding_tip: Rc<RefCell<dyn FnMut()>>,
    pub on_toggle_command_palette: Rc<RefCell<dyn FnMut()>>,
    pub on_close_command_palette: Rc<RefCell<dyn FnMut()>>,
    pub on_command_palette_change: Rc<RefCell<dyn FnMut(String)>>,
    pub on_command_palette_move: Rc<RefCell<dyn FnMut(usize)>>,
}

pub(super) fn bindings(ctx: &MakeContext<'_>) -> SettingsBindings {
    let state = Rc::clone(ctx.state);
    let desktop = ctx.desktop.clone();
    let on_settings_back = Rc::clone(&state);
    let on_toggle_dark_mode = Rc::clone(&state);
    let on_set_theme_primary = Rc::clone(&state);
    let on_set_theme_secondary = Rc::clone(&state);
    let on_set_theme_accent = Rc::clone(&state);
    let on_set_theme_bg = Rc::clone(&state);
    let on_set_theme_surface = Rc::clone(&state);
    let on_set_theme_preset = Rc::clone(&state);
    let on_save_llm = Rc::clone(&state);
    let on_add_worker = Rc::clone(&state);
    let on_remove_worker = Rc::clone(&state);
    let on_open_url = Rc::clone(&state);
    let on_config_llm_key = Rc::clone(&state);
    let on_open_config_file = Rc::clone(&state);
    let on_choose_workspace = Rc::clone(&state);
    let on_close_llm_dialog = Rc::clone(&state);
    let on_dismiss_llm_key_banner = Rc::clone(&state);
    let on_dismiss_workspace_choice = Rc::clone(&state);
    let on_dismiss_onboarding_tip = Rc::clone(&state);
    let on_toggle_command_palette = Rc::clone(&state);
    let on_close_command_palette = Rc::clone(&state);
    let on_command_palette_change = Rc::clone(&state);
    let on_command_palette_move = Rc::clone(&state);

    let desktop_save_llm = desktop.clone();
    let desktop_dark_mode = desktop.clone();
    let desktop_theme_primary = desktop.clone();
    let desktop_theme_secondary = desktop.clone();
    let desktop_theme_accent = desktop.clone();
    let desktop_theme_bg = desktop.clone();
    let desktop_theme_surface = desktop.clone();
    let desktop_theme_preset = desktop.clone();
    let desktop_add_worker = desktop.clone();
    let desktop_remove_worker = desktop.clone();
    let desktop_choose_workspace = desktop.clone();
    let desktop_dismiss_key = desktop.clone();
    let desktop_dismiss_workspace = desktop.clone();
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
    SettingsBindings {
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
        on_choose_workspace: action_choose_workspace.clone(),
        // First-run: dismiss the model-key banner without configuring a key.
        // This is not a dead end: it marks onboarding complete so the flow
        // moves on, and the user can still configure a key later via settings.
        on_close_llm_dialog: Rc::new(RefCell::new(move || {
            on_close_llm_dialog.borrow_mut().llm_dialog_open = false;
        })),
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
