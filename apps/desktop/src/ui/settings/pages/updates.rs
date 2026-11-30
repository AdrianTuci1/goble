//! Settings → Notifications: the notification switch this build owns, the
//! honest row for the system notifications it does not, and a read-only update
//! status notice. Checking and installing an update stay on the Updates page.
//!
//! The toggle is file-backed: `app.in_app_notifications` is written through the
//! same `SetToggle` dispatch as every other scalar setting, and the row reads
//! the projection so an edit made by hand in config.toml shows up here.

use super::super::model::{PageModel, RowModel, SectionModel};
use super::super::state::{SettingsUiState, StatusKind};

pub fn page(state: &SettingsUiState) -> PageModel {
    let mut sections = Vec::new();
    sections.push(
        SectionModel::new("notifications", "Notifications")
            .with_description("How Goble tells you a turn finished.")
            .with_row(super::toggle_row(
                state,
                "app.in_app_notifications",
                "In-app announcements",
                "The turn-finished banner inside Goble.",
                true,
            ))
            .with_row(super::unavailable_row(
                "system-notifications",
                "System notifications",
                "A system banner when a turn finishes.",
                "system notifications are not wired into this build",
            )),
    );

    // A read-only status notice, not the Updates page: the checker's view is
    // useful context here, but its Check and Install controls stay there.
    let view = &state.update_view;
    let version = if view.current_version.is_empty() {
        "unknown (this build carries no version)".to_string()
    } else {
        view.current_version.clone()
    };
    let channel = if view.channel.is_empty() {
        "unknown".to_string()
    } else {
        view.channel.clone()
    };
    let mut status = SectionModel::new("update-status", "Update status")
        .with_description("Read-only update status from the checker.")
        .with_row(
            RowModel::new(
                "updates.version",
                "This build",
                "The build that is running.",
            )
            .read_only(version),
        )
        .with_row(
            RowModel::new(
                "updates.channel",
                "Channel",
                "The release channel this build follows.",
            )
            .read_only(channel)
            .with_status(StatusKind::Muted, view.status.clone()),
        )
        .with_row(
            RowModel::new(
                "updates.last-check",
                "Last check",
                "When the release host was last checked.",
            )
            .read_only(
                view.last_check
                    .clone()
                    .unwrap_or_else(|| "never".to_string()),
            ),
        );
    match view.available.as_ref() {
        Some(available) => {
            status = status.with_row(
                RowModel::new(
                    "updates.available",
                    "Update available",
                    "The release the checker last offered.",
                )
                .read_only(available.detail())
                .with_status(
                    StatusKind::Info,
                    if available.rollback {
                        "A rollback to a previous build is offered."
                    } else {
                        "A newer build is published."
                    },
                ),
            );
        }
        None => {
            status = status.with_row(
                RowModel::new(
                    "updates.none",
                    "No update available",
                    "No newer build is published.",
                )
                .read_only(view.phase.label().to_string()),
            );
        }
    }
    if let Some(error) = view.error.clone() {
        status = status.with_row(
            RowModel::new(
                "updates.error",
                "Last check failed",
                "The rows show the last known state.",
            )
            .read_only("error")
            .with_status(StatusKind::Error, error),
        );
    }
    sections.push(status);

    sections.push(
        SectionModel::new("notifications-note", "How notifications work")
            .with_description("The switch is stored in config.toml."),
    );
    PageModel::new(sections)
}
