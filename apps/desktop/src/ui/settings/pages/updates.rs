//! Settings → Notifications: the reference page served by the legacy
//! `Updates` category (the rail's Notifications row navigates to it).
//!
//! Only the three reference cards live here: General's agent-notification
//! switch, Sound's agent sounds switch with its 0-100 volume slider, and the
//! Notifications card with the pill button that opens the OS notification
//! preferences. Every control is file-backed through the same scalar settings
//! dispatch as the rest of the surface, and reads the projection so edits made
//! by hand in config.toml show up here.

use super::super::fields;
use super::super::model::{ActionModel, PageModel, RowModel, SectionModel};
use super::super::state::{SettingsAction, SettingsUiState};
use super::toggle_row;

/// The title the page draws over its content (the rail row is Notifications;
/// the legacy category label is Updates).
pub const PAGE_TITLE: &str = "Notifications";
/// The muted subtitle under the title.
pub const PAGE_SUBTITLE: &str = "Manage your notification preferences.";
/// The stored volume key's schema default, mirrored for the row read.
pub const DEFAULT_VOLUME: i64 = 100;

pub fn page(state: &SettingsUiState) -> PageModel {
    let mut sections = Vec::new();

    sections.push(SectionModel::new("general", "General").with_row(toggle_row(
        state,
        "app.agent_notifications",
        "Enable notifications for agent",
        "Show system notifications when your action is needed or the agent finishes.",
        true,
    )));

    let volume = fields::app_i64(state, "agent_sound_volume", DEFAULT_VOLUME) as f32;
    let mut volume_row = RowModel::new(
        "app.agent_sound_volume",
        "Volume",
        "Set the volume of agent sounds.",
    )
    .slider("app.agent_sound_volume", volume, 0.0, 100.0, 1.0);
    if !fields::is_default(state, "app.agent_sound_volume") {
        volume_row = volume_row.with_reset(SettingsAction::Reset {
            path: "app.agent_sound_volume".to_string(),
        });
    }
    sections.push(
        SectionModel::new("sound", "Sound")
            .with_row(toggle_row(
                state,
                "app.agent_sounds",
                "Enable sounds for agent",
                "Play a sound when your action is needed or the agent finishes.",
                false,
            ))
            .with_row(volume_row),
    );

    sections.push(
        SectionModel::new("notifications", "Notifications").with_row(
            RowModel::new(
                "notifications.system",
                "Notification settings",
                "To modify notification settings, open your operating system's system preferences.",
            )
            .buttons(vec![ActionModel::new(
                "Open System Preferences",
                SettingsAction::OpenSystemNotificationSettings,
            )
            .pill()]),
        ),
    );

    PageModel::new(sections)
        .with_title(PAGE_TITLE)
        .with_subtitle(PAGE_SUBTITLE)
}
