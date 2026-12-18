//! Settings → Conversations: the conversation list is the sidebar's job, while
//! the saved SSH bindings this page edits are in `hosts.toml`.
//!
//! A saved host is a name → target binding the app can open a pane on; the SSH
//! config rows are read-only because goble never writes the user's `~/.ssh`
//! (the existing product rule). Saved hosts and `~/.ssh/config` hosts are
//! both SSH host bindings, so they live together under one clearly labelled
//! "SSH hosts" section. Nothing on this page reads key material.

use goble_core::config::{ConfigFile, HostView};
use goble_ui::elements::settings::{SettingsButton, SettingsTextField};
use goble_ui::elements::{
    AppContext, Axis, Border, Container, CrossAxisAlignment, Element, Empty, Expanded, Fill, Flex,
    Icon, IconButton, MainAxisAlignment, MainAxisSize, Scrollable, Text,
};
use goble_ui::geometry::vec2f;
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::super::model::{ActionModel, PageModel, RowModel, SectionModel};
use super::super::state::{
    HostForm, HostFormField, SettingsAction, SettingsActions, SettingsForm, SettingsUiState,
    StatusKind,
};
use super::{add_action, problem_section, unavailable_row};

pub fn page(state: &SettingsUiState) -> PageModel {
    let mut sections = Vec::new();
    sections.push(
        SectionModel::new("conversations", "Conversations")
            .with_description("Conversations live in the sidebar.")
            .with_row(
                RowModel::new(
                    "conversations.source",
                    "Conversation list",
                    "Open and organize conversations in the sidebar.",
                )
                .read_only("Sidebar")
                .with_status(StatusKind::Muted, "Managed from the sidebar"),
            )
            .with_row(
                RowModel::new(
                    "conversations.organize",
                    "Conversation organization",
                    "Groups follow the sidebar's project grouping.",
                )
                .read_only("Sidebar")
                .with_status(StatusKind::Muted, "Managed from the sidebar"),
            ),
    );
    if let Some(problems) = problem_section(state, ConfigFile::Hosts) {
        sections.push(problems);
    }

    let hosts = state.saved_hosts().to_vec();
    let mut rows: Vec<RowModel> = Vec::new();
    rows.push(
        RowModel::new(
            "saved-hosts",
            "Saved hosts",
            "Host bindings recorded in hosts.toml.",
        )
        .read_only(if hosts.is_empty() {
            "none".to_string()
        } else {
            format!("{} saved", hosts.len())
        })
        .with_status(StatusKind::Muted, "Add or edit them in this section."),
    );
    for host in &hosts {
        rows.push(host_row(state, host));
    }
    if hosts.is_empty() {
        rows.push(
            RowModel::new(
                "hosts-empty",
                "No saved hosts",
                "A name and target saved in hosts.toml.",
            )
            .with_status(
                StatusKind::Muted,
                "Add one to open a pane on it from the app.",
            ),
        );
    }

    // ~/.ssh/config is read, never written.
    rows.push(
        RowModel::new(
            "ssh-config",
            "SSH config",
            "Read-only SSH hosts from the config file.",
        )
        .read_only("~/.ssh/config")
        .with_status(StatusKind::Muted, "Read-only"),
    );
    let mut ssh_rows: Vec<RowModel> = Vec::new();
    if let Some(ssh) = state.ssh_hosts.as_ref() {
        for host in &ssh.hosts {
            ssh_rows.push(
                RowModel::new(
                    format!("ssh.{}", host.alias),
                    host.alias.clone(),
                    format!("{} · {}", host.target(), host.identity_files.join(", ")),
                )
                .read_only(format!("{}:{}", host.hostname, host.port)),
            );
        }
    }
    if ssh_rows.is_empty() {
        ssh_rows.push(
            RowModel::new(
                "ssh-empty",
                "No SSH hosts found",
                "No SSH hosts found in the config.",
            )
            .with_status(StatusKind::Muted, "Read-only; Goble never writes ~/.ssh."),
        );
    }
    rows.extend(ssh_rows);
    sections.push(
        SectionModel::new("ssh-hosts", "SSH hosts")
            .with_description("Saved bindings plus read-only SSH hosts.")
            .with_header_action(add_action("Add host", SettingsAction::NewHost))
            .with_rows(rows),
    );
    sections.push(
        SectionModel::new("hosts-unavailable", "SSH options not in this build")
            .with_row(unavailable_row(
                "ssh-keys",
                "Manage SSH keys",
                "Generate or import a key from Settings.",
                "key files are read only, never written",
            ))
            .with_row(unavailable_row(
                "known-hosts",
                "Known hosts",
                "Edit the known-hosts file here.",
                "the file is read only",
            )),
    );
    sections.push(
        SectionModel::new("files", "This file").with_row(super::open_file_row(
            ConfigFile::Hosts,
            "hosts.toml",
            &state
                .hosts
                .as_ref()
                .map(|view| view.path.clone())
                .unwrap_or_else(|| "~/.goble/hosts.toml".to_string()),
        )),
    );
    PageModel::new(sections)
}

fn host_row(state: &SettingsUiState, host: &HostView) -> RowModel {
    let mut hint = host.host.clone();
    if let Some(user) = host.user.clone() {
        hint = format!("{user}@{hint}");
    }
    if let Some(port) = host.port {
        hint.push_str(&format!(":{port}"));
    }
    if let Some(identity) = host.identity.clone() {
        hint.push_str(&format!(" · identity {identity}"));
    }
    let mut row =
        RowModel::new(format!("host.{}", host.name), host.name.clone(), hint).buttons(vec![
            ActionModel::new("Test", SettingsAction::TestHost(host.name.clone())).with_icon("plug"),
            ActionModel::new("Edit", SettingsAction::EditHost(host.name.clone())).with_icon("edit"),
            ActionModel::new("Delete", SettingsAction::DeleteHost(host.name.clone()))
                .with_icon("trash-02")
                .destructive(),
        ]);
    if let Some((kind, text)) = state.test_results.get(&format!("host.{}", host.name)) {
        row = row.with_status(*kind, text.clone());
    }
    row
}

pub(super) fn host_form_section(state: &SettingsUiState, form: &HostForm) -> SectionModel {
    let title = match &form.editing {
        Some(name) => format!("Edit host · {name}"),
        None => "Add host".to_string(),
    };
    let field = |id: &str, fallback: &str| state.draft(id, fallback).to_string();
    SectionModel::new("host-form", title)
        .with_description("Saved as one hosts.toml entry.")
        .with_header_action(ActionModel::new("Cancel", SettingsAction::CancelForm))
        .with_row(
            RowModel::new("host-form.name", "Name", "The row's name in this page.").text(
                "host-form.name",
                field("host-form.name", &form.name),
                "staging",
            ),
        )
        .with_row(
            RowModel::new(
                "host-form.host",
                "Host",
                "The hostname or IP to connect to.",
            )
            .text(
                "host-form.host",
                field("host-form.host", &form.host),
                "staging.example.com",
            ),
        )
        .with_row(
            RowModel::new("host-form.user", "User", "The SSH user for this host.").text(
                "host-form.user",
                field("host-form.user", &form.user),
                "deploy",
            ),
        )
        .with_row(
            RowModel::new("host-form.port", "Port", "The SSH port, usually 22.").text(
                "host-form.port",
                field("host-form.port", &form.port),
                "22",
            ),
        )
        .with_row(
            RowModel::new(
                "host-form.identity",
                "Identity file",
                "The private key file path.",
            )
            .text(
                "host-form.identity",
                field("host-form.identity", &form.identity),
                "~/.ssh/id_ed25519",
            ),
        )
        .with_row(
            RowModel::new(
                "host-form.actions",
                "Save",
                "Test uses a five-second timeout.",
            )
            .buttons(vec![
                ActionModel::new("Save host", SettingsAction::SaveHostForm).primary(),
                ActionModel::new("Cancel", SettingsAction::CancelForm),
            ]),
        )
}


// ---------------------------------------------------------------------------
// Add / Edit host overlay
// ---------------------------------------------------------------------------

/// The Add/Edit host form as the centred app modal (scrim + rounded card +
/// Cancel/Add), the same pattern as Add model. It never opens the right-side
/// sheet and leaves the sidebar untouched.
pub fn render_host_modal(
    app: &AppContext,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let Some(SettingsForm::Host(form)) = settings.form.as_ref() else {
        return Empty::new().finish();
    };
    let editing = form.editing.is_some();
    let title = match &form.editing {
        Some(name) => format!("Edit host · {name}"),
        None => "Add host".to_string(),
    };
    let close_dispatch = actions.dispatch.clone();
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(
            Text::new(title)
                .with_font_size(18.0)
                .with_line_height(1.2)
                .with_weight(FontWeight::SemiBold)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            IconButton::new(
                Icon::new("x")
                    .with_size(13.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_size(vec2f(26.0, 26.0))
            .with_on_click(move || {
                (close_dispatch.borrow_mut())(SettingsAction::RequestCloseHost);
            })
            .finish(),
        )
        .finish();

    let field_value = |field: HostFormField, fallback: &str| {
        settings
            .draft(field.id(), fallback)
            .to_string()
    };
    let mut children: Vec<Box<dyn Element>> = vec![header];
    children.push(Empty::new().with_size(vec2f(0.0, 18.0)).finish());
    for (field, label, placeholder, fallback) in [
        (
            HostFormField::Name,
            "Name",
            "staging",
            form.name.as_str(),
        ),
        (
            HostFormField::Host,
            "Host",
            "staging.example.com",
            form.host.as_str(),
        ),
        (
            HostFormField::User,
            "User",
            "deploy",
            form.user.as_str(),
        ),
        (
            HostFormField::Port,
            "Port",
            "22",
            form.port.as_str(),
        ),
        (
            HostFormField::Identity,
            "Identity file",
            "~/.ssh/id_ed25519",
            form.identity.as_str(),
        ),
    ] {
        let value = field_value(field, fallback);
        let focused = settings.focused_field.as_deref() == Some(field.id());
        let change_dispatch = actions.dispatch.clone();
        let focus_dispatch = actions.dispatch.clone();
        let submit_dispatch = actions.dispatch.clone();
        let input = SettingsTextField::new()
            .with_value(value)
            .with_placeholder(placeholder)
            .with_focused(focused)
            .with_pill()
            .with_on_change(move |value| {
                (change_dispatch.borrow_mut())(SettingsAction::HostFormText { field, value });
            })
            .with_on_focus_change(move |focused| {
                (focus_dispatch.borrow_mut())(SettingsAction::HostFormFocus(if focused {
                    Some(field)
                } else {
                    None
                }));
            })
            .with_on_submit(move || {
                (submit_dispatch.borrow_mut())(SettingsAction::SaveHostForm);
            })
            .finish();
        let mut block = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(6.0)
            .with_child(
                Text::new(label)
                    .with_font_size(13.0)
                    .with_weight(FontWeight::SemiBold)
                    .with_color(app.theme.color(ColorToken::Text))
                    .finish(),
            )
            .with_child(input);
        if let Some(error) = form.errors.get(field.id()) {
            block = block.with_child(
                Text::new(error.clone())
                    .with_font_size(12.0)
                    .with_line_height(1.4)
                    .with_color(app.theme.color(ColorToken::Error))
                    .finish(),
            );
        }
        children.push(block.finish());
        children.push(Empty::new().with_size(vec2f(0.0, 14.0)).finish());
    }
    if let Some((kind, text)) = form.status.as_ref() {
        let token = match kind {
            StatusKind::Success => ColorToken::Success,
            StatusKind::Warning => ColorToken::Error,
            StatusKind::Error => ColorToken::Error,
            _ => ColorToken::Muted,
        };
        children.push(
            Text::new(text.clone())
                .with_font_size(12.0)
                .with_line_height(1.4)
                .with_color(app.theme.color(token))
                .finish(),
        );
        children.push(Empty::new().with_size(vec2f(0.0, 12.0)).finish());
    }
    let body = Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_children(children)
            .finish(),
    )
    .with_padding(goble_ui::elements::EdgeInsets::uniform(24.0))
    .finish();
    let scroll = Scrollable::new(body, Axis::Vertical)
        .with_state(std::rc::Rc::clone(&settings.sheet_scroll))
        .with_scrollbar(true)
        .finish();
    let cancel_dispatch = actions.dispatch.clone();
    let save_dispatch = actions.dispatch.clone();
    let cancel = SettingsButton::new("Cancel")
        .with_height(32.0)
        .with_on_click(move || {
            (cancel_dispatch.borrow_mut())(SettingsAction::RequestCloseHost);
        })
        .finish();
    let save = SettingsButton::new(if editing { "Save" } else { "Add" })
        .primary()
        .with_height(32.0)
        .with_fill(app.theme.color(ColorToken::Accent))
        .with_ink(goble_ui::color::ColorU::new(0xff, 0xff, 0xff, 0xff))
        .with_on_click(move || {
            (save_dispatch.borrow_mut())(SettingsAction::SaveHostForm);
        })
        .finish();
    let footer = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::End)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(cancel)
            .with_child(save)
            .finish(),
    )
    .with_padding(goble_ui::elements::EdgeInsets::new(24.0, 0.0, 24.0, 24.0))
    .finish();
    let panel = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(scroll).finish())
        .with_child(footer)
        .finish();
    Container::new(panel)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(16.0)
        .finish()
}
