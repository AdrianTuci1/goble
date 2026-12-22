//! The connector form's side sheet.
//!
//! Settings → Browser no longer lists MCP servers (the reference Browser page
//! is the built-in-browser/subagent composition), but the connector add/edit
//! form stays in the shared form registry so a caller holding a connector form
//! can still render and save it.

use super::super::model::{ActionModel, RowModel, SectionModel};
use super::super::state::{ConnectorForm, SettingsAction, SettingsUiState, StatusKind};

pub(super) fn connector_form_section(
    state: &SettingsUiState,
    form: &ConnectorForm,
) -> SectionModel {
    let title = match &form.editing {
        Some(name) => format!("Edit connector · {name}"),
        None => "Add connector".to_string(),
    };
    let field = |id: &str, fallback: &str| state.draft(id, fallback).to_string();
    let mut section = SectionModel::new("connector-form", title)
        .with_description("Saved as an mcp_servers table.")
        .with_header_action(ActionModel::new("Cancel", SettingsAction::CancelForm))
        .with_row(
            RowModel::new(
                "connector-form.name",
                "Name",
                "The table name and the registry name.",
            )
            .text(
                "connector-form.name",
                field("connector-form.name", &form.name),
                "penpot",
            ),
        )
        .with_row(
            RowModel::new(
                "connector-form.transport",
                "Transport",
                "HTTP endpoint or stdio command.",
            )
            .select(
                "connector-form.transport",
                vec!["Streamable HTTP".to_string(), "stdio command".to_string()],
                form.transport,
            ),
        );
    if form.transport == 0 {
        section = section.with_row(
            RowModel::new(
                "connector-form.url",
                "URL",
                "The HTTP endpoint for this server.",
            )
            .text(
                "connector-form.url",
                field("connector-form.url", &form.url),
                "http://localhost:4400/mcp",
            ),
        );
    } else {
        section = section
            .with_row(
                RowModel::new(
                    "connector-form.command",
                    "Command",
                    "The stdio program to run.",
                )
                .text(
                    "connector-form.command",
                    field("connector-form.command", &form.command),
                    "npx",
                ),
            )
            .with_row(
                RowModel::new(
                    "connector-form.args",
                    "Arguments",
                    "Arguments for the command, separated by spaces.",
                )
                .text(
                    "connector-form.args",
                    field("connector-form.args", &form.args),
                    "-y @modelcontextprotocol/server-filesystem ~/code",
                ),
            );
    }
    section = section
        .with_row(
            RowModel::new(
                "connector-form.enabled",
                "Enabled",
                "Sync this server into the registry.",
            )
            .toggle("connector-form.enabled", form.enabled),
        )
        .with_row({
            let editing = form.editing.clone().unwrap_or_default();
            let testing = state
                .busy_tests
                .contains(&format!("mcp.{editing}"));
            let test = ActionModel::new(
                if testing { "Testing…" } else { "Test" },
                SettingsAction::TestConnector(editing),
            )
            .with_icon("plug")
            .disabled();
            let mut row = RowModel::new(
                "connector-form.actions",
                "Save",
                "Test probes tools before saving.",
            )
            .buttons(vec![
                test,
                ActionModel::new("Save connector", SettingsAction::SaveConnectorForm).primary(),
                ActionModel::new("Cancel", SettingsAction::CancelForm),
            ]);
            if testing {
                row = row.with_status(StatusKind::Info, "Testing connector…");
            }
            row
        });
    section
}
