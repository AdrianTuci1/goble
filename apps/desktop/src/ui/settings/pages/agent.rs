//! Settings → Application: notifications, remote control, the app version and
//! the advanced update-check preference.
//!
//! The page is the reference Application composition: a Notifications card
//! with the OS preferences button, the single Remote control toggle, the
//! Version card with the running build and a collapsible Advanced Settings
//! section holding the automatic update-check preference.

use goble_core::config::ConfigFile;

use super::super::fields;
use super::super::model::{ActionModel, PageModel, RowModel, SectionModel};
use super::super::state::{SettingsAction, SettingsUiState};
use super::{problem_section, toggle_row};

/// The fold id for Application's "Advanced Settings" heading. Its presence in
/// the settings fold set means the user collapsed the section.
pub const ADVANCED_FOLD_ID: &str = "application.advanced-settings";

pub fn page(state: &SettingsUiState) -> PageModel {
    let mut sections = Vec::new();
    if let Some(problems) = problem_section(state, ConfigFile::Config) {
        sections.push(problems);
    }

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

    sections.push(
        SectionModel::new("remote-control", "Remote control").with_row(toggle_row(
            state,
            "remote.enabled",
            "Enable Remote Control",
            "Work with local agents from another device.",
            true,
        )),
    );

    sections.push(
        SectionModel::new("version", "Version").with_row(
            RowModel::new("app.version", "App version", "")
                .read_only(crate::app_version()),
        ),
    );

    let advanced_open = !state.folds.contains(ADVANCED_FOLD_ID);
    sections.push(
        SectionModel::new("advanced-settings", "Advanced Settings")
            .with_fold(
                advanced_open,
                SettingsAction::ToggleFold(ADVANCED_FOLD_ID.to_string()),
            )
            .with_row(toggle_row(
                state,
                "app.automatic_update_check",
                "Automatic check for updates",
                "Automatically prompt you to restart the app when a new update is available. When disabled, you can check for updates manually from the app menu.",
                true,
            )),
    );

    PageModel::new(sections)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::settings::model::ControlModel;

    #[test]
    fn application_sections_match_the_reference_composition() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let titles: Vec<&str> = model.sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "Notifications",
                "Remote control",
                "Version",
                "Advanced Settings"
            ]
        );
        let notification = model
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .find(|row| row.id == "notifications.system")
            .expect("the notification settings row");
        assert_eq!(notification.label, "Notification settings");
        assert_eq!(
            notification.hint,
            "To modify notification settings, open your operating system's system preferences."
        );
        let remote = model
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .find(|row| row.id == "remote.enabled")
            .expect("the remote control toggle");
        assert_eq!(remote.label, "Enable Remote Control");
        assert_eq!(remote.hint, "Work with local agents from another device.");
        match &remote.control {
            ControlModel::Toggle { path, value, .. } => {
                assert_eq!(path, "remote.enabled");
                assert!(*value);
            }
            other => panic!("Remote control is a toggle, got {other:?}"),
        }
        let version = model
            .sections
            .iter()
            .flat_map(|s| s.rows.iter())
            .find(|row| row.id == "app.version")
            .expect("the app version row");
        assert_eq!(version.label, "App version");
    }

    #[test]
    fn advanced_settings_folds_the_update_preference() {
        let mut state = SettingsUiState::default();
        let open = page(&state);
        assert!(open
            .interactive_rows()
            .iter()
            .any(|row| row.id == "app.automatic_update_check"));
        state.folds.insert(ADVANCED_FOLD_ID.to_string());
        let closed = page(&state);
        assert!(!closed
            .interactive_rows()
            .iter()
            .any(|row| row.id == "app.automatic_update_check"));
        assert!(closed.sections.iter().any(|s| s.title == "Advanced Settings"));
    }
}
