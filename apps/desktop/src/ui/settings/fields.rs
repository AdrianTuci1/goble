//! Reading the settings projection for the scalar rows.
//!
//! The settings pages are rendered from a redacted [`ConfigView`]: the service
//! never hands the UI the file's text, only the typed sections. This module is
//! the one place that maps a dotted path (`app.friendly_name`,
//! `theme.preset`, `remote.gateway_url`) to that projection, so a page says
//! *which setting* it draws and not how to dig it out of three structs.
//!
//! Every reader returns the *stored* value: `None` means the key is absent,
//! which the schema defines as "the default is in force". A row shows the
//! default in that case and offers no reset; a write of the default value is a
//! `Set`, and the reset action is an `Unset` (see `actions::settings_actions`).

use goble_core::config::{
    AppView, ConfigOp, ConfigValue, RemoteView, ThemeView, APPROVAL_MODES, FIELDS,
};
use goble_telemetry::{Consent, ConsentSource};
use goble_ui::theme::ThemePreset;

use super::state::{ConversationWidth, InterfaceLayout, SettingsUiState};

/// The approval modes as the labels the composer writes.
pub fn approval_modes() -> Vec<&'static str> {
    APPROVAL_MODES.to_vec()
}

/// The palette options: `(label, value)`; the default base has no stored value
/// and is the first option. Its label follows the resolved mode, so a dark
/// config reads "Default Dark" as in the Appearance reference.
pub fn palette_options(state: &SettingsUiState) -> Vec<(String, Option<String>)> {
    let dark = theme_bool(state, "dark", true);
    let mut options = vec![(
        if dark {
            "Default Dark"
        } else {
            "Default Light"
        }
        .to_string(),
        None,
    )];
    for preset in ThemePreset::ALL {
        options.push((
            preset.display_name().to_string(),
            Some(preset.key().to_string()),
        ));
    }
    options
}

/// The `[app]` section of the loaded `config.toml`.
pub fn app(state: &SettingsUiState) -> AppView {
    state
        .config
        .as_ref()
        .map(|view| view.sections.app.clone())
        .unwrap_or_default()
}

/// The `[theme]` section.
pub fn theme(state: &SettingsUiState) -> ThemeView {
    state
        .config
        .as_ref()
        .map(|view| view.sections.theme.clone())
        .unwrap_or_default()
}

/// The `[remote]` section.
pub fn remote(state: &SettingsUiState) -> RemoteView {
    state
        .config
        .as_ref()
        .map(|view| view.sections.remote.clone())
        .unwrap_or_default()
}

/// The live telemetry consent in force. The Settings projection carries the
/// value the app last read from the telemetry handle; a state built outside the
/// app (a page unit test) falls back to the process handle and then to "off".
pub fn telemetry_consent(state: &SettingsUiState) -> Consent {
    state
        .telemetry_consent
        .or_else(|| goble_telemetry::global().map(|telemetry| telemetry.consent()))
        .unwrap_or(Consent {
            upload: false,
            source: ConsentSource::Default,
        })
}

/// A row status when an environment variable controls telemetry, so the page
/// says why the switch will not move uploads.
pub fn telemetry_environment_status(state: &SettingsUiState) -> Option<&'static str> {
    match telemetry_consent(state).source {
        ConsentSource::DoNotTrack => {
            Some("DO_NOT_TRACK is set in the environment; uploads stay off.")
        }
        ConsentSource::Environment => {
            Some("GOBLE_TELEMETRY is set in the environment; it controls uploads.")
        }
        _ => None,
    }
}

pub fn app_bool(state: &SettingsUiState, key: &str, default: bool) -> bool {
    if key == "telemetry" {
        return telemetry_consent(state).upload;
    }
    let Some(app) = state.config.as_ref().map(|view| &view.sections.app) else {
        return default;
    };
    match key {
        "in_app_notifications" => app.in_app_notifications.unwrap_or(default),
        "agent_notifications" => app.agent_notifications.unwrap_or(default),
        "agent_sounds" => app.agent_sounds.unwrap_or(default),
        "invert_scroll" => app.invert_scroll.unwrap_or(default),
        "auto_save_on_close" => app.auto_save_on_close.unwrap_or(default),
        "auto_approve" => app.auto_approve.unwrap_or(default),
        "vim_mode" => app.vim_mode.unwrap_or(default),
        "send_immediately" => app.send_immediately.unwrap_or(default),
        "automatic_update_check" => app.automatic_update_check.unwrap_or(default),
        "seasonal_touches" => app.seasonal_touches.unwrap_or(default),
        "context_quota_indicator" => app.context_quota_indicator.unwrap_or(default),
        "screen_reader_mode" => app.screen_reader_mode.unwrap_or(default),
        _ => default,
    }
}

pub fn app_text(state: &SettingsUiState, key: &str) -> String {
    let Some(app) = state.config.as_ref().map(|view| &view.sections.app) else {
        return match key {
            "approval_mode" => "manual".to_string(),
            "web_search_mode" => "automatic".to_string(),
            "interface_layout" => InterfaceLayout::default().value().to_string(),
            "send_message_shortcut" => "enter".to_string(),
            "font_family" => "Google Sans".to_string(),
            "conversation_width" => "default".to_string(),
            _ => String::new(),
        };
    };
    match key {
        "friendly_name" => app.friendly_name.clone().unwrap_or_default(),
        "usage" => app.usage.clone().unwrap_or_default(),
        "approval_mode" => app
            .approval_mode
            .clone()
            .unwrap_or_else(|| "manual".to_string()),
        "web_search_mode" => app
            .web_search_mode
            .clone()
            .unwrap_or_else(|| "automatic".to_string()),
        "interface_layout" => app
            .interface_layout
            .clone()
            .unwrap_or_else(|| InterfaceLayout::default().value().to_string()),
        "send_message_shortcut" => app
            .send_message_shortcut
            .clone()
            .unwrap_or_else(|| "enter".to_string()),
        "font_family" => app
            .font_family
            .clone()
            .unwrap_or_else(|| "Google Sans".to_string()),
        "conversation_width" => app
            .conversation_width
            .clone()
            .unwrap_or_else(|| "default".to_string()),
        _ => String::new(),
    }
}

/// The Interface Layout the stored config selects; an absent key is Software
/// Engineering, the product default.
pub fn interface_layout(state: &SettingsUiState) -> InterfaceLayout {
    InterfaceLayout::from_value(&app_text(state, "interface_layout"))
}

pub fn app_i64(state: &SettingsUiState, key: &str, default: i64) -> i64 {
    let Some(app) = state.config.as_ref().map(|view| &view.sections.app) else {
        return default;
    };
    match key {
        "scroll_speed" => app.scroll_speed.unwrap_or(default),
        "agent_sound_volume" => app.agent_sound_volume.unwrap_or(default),
        "max_subagent_depth" => app.max_subagent_depth.unwrap_or(default),
        "subagent_parallelism" => app.subagent_parallelism.unwrap_or(default),
        "parallel_tool_calls" => app.parallel_tool_calls.unwrap_or(default),
        "shell_command_timeout_ms" => app.shell_command_timeout_ms.unwrap_or(default),
        "shell_output_cap_bytes" => app.shell_output_cap_bytes.unwrap_or(default),
        _ => default,
    }
}

pub fn app_f64(state: &SettingsUiState, key: &str, default: f64) -> f64 {
    state
        .config
        .as_ref()
        .and_then(|view| view.sections.app.font_size)
        .unwrap_or(default)
}

pub fn theme_bool(state: &SettingsUiState, key: &str, default: bool) -> bool {
    match key {
        "dark" => state
            .config
            .as_ref()
            .and_then(|view| view.sections.theme.dark)
            .unwrap_or(default),
        _ => default,
    }
}

pub fn theme_text(state: &SettingsUiState, key: &str) -> Option<String> {
    let theme = state
        .config
        .as_ref()
        .map(|view| &view.sections.theme)?;
    match key {
        "preset" => theme.preset.clone(),
        "mode" => theme.mode.clone(),
        "contrast" => theme.contrast.clone(),
        "accent" => theme.accent.clone(),
        "primary" => theme.primary.clone(),
        "secondary" => theme.secondary.clone(),
        "bg" => theme.bg.clone(),
        "surface" => theme.surface.clone(),
        _ => None,
    }
}

pub fn remote_text(state: &SettingsUiState, key: &str) -> String {
    let Some(remote) = state
        .config
        .as_ref()
        .map(|view| &view.sections.remote)
    else {
        return String::new();
    };
    match key {
        "mode" => remote.mode.clone(),
        "gateway_url" => remote.gateway_url.clone().unwrap_or_default(),
        _ => String::new(),
    }
}

/// Whether an inline worker token is configured (the value itself is never
/// projected).
pub fn remote_worker_token_set(state: &SettingsUiState) -> bool {
    state
        .config
        .as_ref()
        .map(|view| view.sections.remote.worker_token.set)
        .unwrap_or(false)
}

/// Whether Remote control is enabled; an absent key means the product
/// default, on.
pub fn remote_enabled(state: &SettingsUiState) -> bool {
    state
        .config
        .as_ref()
        .map(|view| view.sections.remote.enabled)
        .unwrap_or_else(|| RemoteView::default().enabled)
}

/// The Send message segment: 0 Enter (default), 1 Cmd+Enter.
pub fn send_message_shortcut_index(state: &SettingsUiState) -> usize {
    match app_text(state, "send_message_shortcut").as_str() {
        "cmd-enter" => 1,
        _ => 0,
    }
}

/// The `[models] default` slug.
pub fn default_model(state: &SettingsUiState) -> String {
    state
        .config
        .as_ref()
        .and_then(|view| view.sections.default_model.clone())
        .unwrap_or_default()
}

/// The display value the schema would show for a path, from the projection.
pub fn display_value(state: &SettingsUiState, path: &str) -> Option<String> {
    let mut segments = path.split('.');
    let section = segments.next()?;
    let key = segments.next()?;
    match section {
        "app" => match key {
            "friendly_name" | "usage" | "approval_mode" | "interface_layout" | "font_family"
            | "conversation_width" | "web_search_mode" | "send_message_shortcut" => {
                Some(app_text(state, key))
            }
            "scroll_speed" => Some(app_i64(state, key, 50).to_string()),
            "agent_sound_volume" => Some(app_i64(state, key, 100).to_string()),
            "max_subagent_depth" => Some(app_i64(state, key, 1).to_string()),
            "subagent_parallelism" => Some(app_i64(state, key, 8).to_string()),
            "parallel_tool_calls" => Some(app_i64(state, key, 10).to_string()),
            "shell_command_timeout_ms" => Some(app_i64(state, key, 60_000).to_string()),
            "shell_output_cap_bytes" => Some(app_i64(state, key, 64_000).to_string()),
            "font_size" => Some(app_f64(state, key, 1.0).to_string()),
            "telemetry"
            | "in_app_notifications"
            | "agent_notifications"
            | "agent_sounds"
            | "invert_scroll"
            | "auto_save_on_close"
            | "auto_approve"
            | "vim_mode"
            | "send_immediately"
            | "automatic_update_check"
            | "seasonal_touches"
            | "context_quota_indicator"
            | "screen_reader_mode" => {
                // The fallback is the schema's own default, so an absent key
                // compares equal to it and offers no reset.
                let fallback = schema_default(path)
                    .and_then(|value| value.parse::<bool>().ok())
                    .unwrap_or(false);
                Some(app_bool(state, key, fallback).to_string())
            }
            _ => None,
        },
        "theme" => {
            theme_text(state, key).or_else(|| Some(theme_bool(state, key, false).to_string()))
        }
        "remote" if key == "enabled" => Some(remote_enabled(state).to_string()),
        "remote" => Some(remote_text(state, key)),
        "models" if key == "default" => Some(default_model(state)),
        _ => None,
    }
}

/// The schema's display default for a path, if it has one.
pub fn schema_default(path: &str) -> Option<String> {
    let segments: Vec<String> = path.split('.').map(str::to_string).collect();
    FIELDS
        .iter()
        .find(|spec| {
            spec.path
                .iter()
                .zip(&segments)
                .all(|(a, b)| *a == b.as_str())
        })
        .and_then(|spec| spec.default.map(|value| value.to_string()))
}

/// The label/hint copy the schema holds for a path. The pages use it so a row
/// says what the file documentation says; a page that needs different copy for
/// its context overrides it.
pub fn schema_copy(path: &str) -> Option<(&'static str, &'static str)> {
    let segments: Vec<String> = path.split('.').map(str::to_string).collect();
    FIELDS
        .iter()
        .find(|spec| {
            spec.path.len() == segments.len()
                && spec
                    .path
                    .iter()
                    .zip(&segments)
                    .all(|(expected, actual)| *expected == "*" || *expected == actual.as_str())
        })
        .map(|spec| (spec.label, spec.description))
}

/// Whether the stored value is the effective default, so the reset affordance
/// is offered only when there is something to reset.
pub fn is_default(state: &SettingsUiState, path: &str) -> bool {
    if path == "app.telemetry" {
        // Reset restores the build's channel default in telemetry.json, so it is
        // offered whenever a user preference is in force or the old config key
        // still exists.
        let user_setting = telemetry_consent(state).source == ConsentSource::UserSetting;
        let config_key = state
            .config
            .as_ref()
            .and_then(|view| view.sections.app.telemetry)
            .is_some();
        return !user_setting && !config_key;
    }
    let Some(default) = schema_default(path) else {
        return false;
    };
    match display_value(state, path) {
        Some(value) => value == default,
        None => true,
    }
}

/// The reset action for a path: an `Unset`, which restores the schema default
/// without writing a duplicate of it into the file.
pub fn reset_op(path: &str) -> ConfigOp {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    ConfigOp::unset(&segments)
}

/// A text write: an empty field unsets the key (the file's default), any other
/// value sets it.
pub fn text_op(path: &str, value: &str) -> ConfigOp {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if value.is_empty() {
        ConfigOp::unset(&segments)
    } else {
        ConfigOp::set(&segments, ConfigValue::Str(value.to_string()))
    }
}

/// A toggle write.
pub fn bool_op(path: &str, value: bool) -> ConfigOp {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    ConfigOp::set(&segments, ConfigValue::Bool(value))
}

/// A select write: the option's stored value. `None` means "the default", and
/// the write is an unset.
pub fn select_op(path: &str, value: Option<&str>) -> ConfigOp {
    match value {
        None | Some("") => reset_op(path),
        Some(value) => {
            let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
            ConfigOp::set(&segments, ConfigValue::Str(value.to_string()))
        }
    }
}

/// A slider write: integers where the schema says integer, floats otherwise.
pub fn number_op(path: &str, value: f32) -> ConfigOp {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if path.ends_with("scroll_speed") || path.ends_with("agent_sound_volume") {
        ConfigOp::set(&segments, ConfigValue::Int(value.round() as i64))
    } else {
        ConfigOp::set(
            &segments,
            ConfigValue::Float((value as f64 * 100.0).round() / 100.0),
        )
    }
}

/// The palette's selected index for the stored preset.
pub fn palette_index(state: &SettingsUiState) -> usize {
    let stored = theme_text(state, "preset").unwrap_or_default();
    palette_options(state)
        .into_iter()
        .position(|(_, value)| value.as_deref().unwrap_or("") == stored)
        .unwrap_or(0)
}

/// The palette's stored value at `index`, as a select op.
pub fn palette_select_op(state: &SettingsUiState, path: &str, index: usize) -> ConfigOp {
    let options = palette_options(state);
    let value = options.get(index).and_then(|(_, value)| value.clone());
    select_op(path, value.as_deref())
}

/// The Appearance theme segment: 0 System, 1 Light, 2 Dark.
pub fn theme_mode_index(state: &SettingsUiState) -> usize {
    match theme_text(state, "mode").unwrap_or_default().as_str() {
        "system" => 0,
        "light" => 1,
        "dark" => 2,
        _ if theme_bool(state, "dark", true) => 2,
        _ => 1,
    }
}

/// The Appearance contrast segment: 0 Default, 1 Strong.
pub fn theme_contrast_index(state: &SettingsUiState) -> usize {
    match theme_text(state, "contrast").unwrap_or_default().as_str() {
        "strong" => 1,
        _ => 0,
    }
}

/// The Chat Layout conversation-width segment: 0 Narrow, 1 Default, 2 Wide,
/// 3 Fill. An absent or unknown value is the product default.
pub fn conversation_width_index(state: &SettingsUiState) -> usize {
    match app_text(state, "conversation_width").as_str() {
        "narrow" => 0,
        "wide" => 2,
        "fill" => 3,
        _ => 1,
    }
}

/// The Chat Layout width the stored config selects; an absent key is Default.
pub fn conversation_width(state: &SettingsUiState) -> ConversationWidth {
    ConversationWidth::from_value(&app_text(state, "conversation_width"))
}

/// The bundled interface font families. "Google Sans" is the product name for
/// the bundled text face; Roboto and Hack are the other shipped families.
pub fn font_options() -> Vec<String> {
    ["Google Sans", "Roboto", "Hack"]
        .into_iter()
        .map(str::to_string)
        .collect()
}

pub fn font_index(state: &SettingsUiState) -> usize {
    let stored = app_text(state, "font_family");
    font_options()
        .iter()
        .position(|option| option == &stored)
        .unwrap_or(0)
}

/// The approval-mode's selected index.
pub fn approval_index(state: &SettingsUiState) -> usize {
    let stored = app_text(state, "approval_mode");
    approval_modes()
        .iter()
        .position(|mode| *mode == stored)
        .unwrap_or(1)
}

/// The remote mode's selected index.
pub fn remote_mode_index(state: &SettingsUiState) -> usize {
    match remote_text(state, "mode").as_str() {
        "gateway" => 1,
        _ => 0,
    }
}

/// The default model's selected index in the model list.
pub fn default_model_index(state: &SettingsUiState) -> usize {
    let stored = default_model(state);
    state
        .models()
        .iter()
        .position(|model| model.slug == stored)
        .unwrap_or(0)
}
