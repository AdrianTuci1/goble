//! Settings → Environment: global network secrets and environment variables.
//!
//! The page is the DSH composition: two heading rows (title, count badge and a
//! blue add action), the muted explanation of how each kind reaches a cloud
//! environment, and one rounded 1px card that holds either the empty sentence
//! or the saved rows. The Add/Edit overlays are modal dialogs — a scrim, a
//! rounded-16 card and a 1px border — not the settings side sheet, so they own
//! the window while they are up. The rows' Delete opens the same modal
//! primitive as a destructive confirmation; only its Delete button removes the
//! entry, while x/Cancel dismiss it.
//!
//! Values are write-only: a saved row paints bullets, never the stored value.

use std::rc::Rc;

use goble_ui::color::ColorU;
use goble_ui::elements::settings::{SettingsButton, SettingsSelect, SettingsTextField};
use goble_ui::elements::{
    AppContext, Border, Container, CrossAxisAlignment, Divider, EdgeInsets, Element, Empty, Fill,
    Flex, Icon, IconButton, MainAxisAlignment, MainAxisSize, Text, TextArea,
};
use goble_ui::geometry::vec2f;
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::overlay_kit;
use crate::ui::settings::model::{PageBody, PageModel};
use crate::ui::settings::state::{
    EnvironmentField, EnvironmentModal, EnvironmentVariableForm, GithubConnectForm,
    NetworkSecretForm, SettingsAction, SettingsActions, SettingsUiState,
    NETWORK_SECRET_AUTH_FORMATS,
};

/// The shared inset for settings page list cards: top, bottom, left and right
/// all use the same 12pt gap so the first/last rows never float in a taller
/// blank band.
pub(super) const SETTINGS_LIST_INSET: f32 = 12.0;

/// The page title's muted orientation line (the reference copy, verbatim). The
/// settings test asserts the page description is this exact sentence.
#[allow(dead_code)]
pub const PAGE_DESCRIPTION: &str =
    "Configure global network secrets and environment variables for your cloud environments.";

/// The blue action buttons' ink. It is white in both themes, like the
/// reference's primary buttons over the accent fill.
const ACCENT_INK: ColorU = ColorU::new(0xff, 0xff, 0xff, 0xff);

/// The reference delete confirmation's red. Held independent of the theme
/// error token so the destructive action keeps the reference's soft red in
/// both colour schemes; its label is white.
const DANGER_RED: ColorU = ColorU::new(0xde, 0x55, 0x55, 0xff);
/// The delete action's label ink, white over [`DANGER_RED`] in both themes.
const DANGER_INK: ColorU = ColorU::new(0xff, 0xff, 0xff, 0xff);

/// The page model. The Environment body is element-built (see [`render_body`]),
/// so the generic section list is empty; the `PageBody` marker tells the shared
/// renderer to mount the composition under the title.
pub fn page(_state: &SettingsUiState) -> PageModel {
    PageModel::new(Vec::new()).with_body(PageBody::Environment)
}

/// Draw the two Environment sections under the page title and description.
pub fn render_body(
    app: &AppContext,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let mut children: Vec<Box<dyn Element>> = Vec::new();

    // ---- Network secrets -------------------------------------------------
    children.push(section_header(
        app,
        "Network secrets",
        settings.network_secrets.len(),
        action_button(app, "+ Add secret", SettingsAction::EnvOpenSecret, actions),
    ));
    children.push(gap(8.0));
    children.push(muted_line(
        app,
        "Never exposed inside your environment. Injected by the proxy only on requests to allowed hosts.",
    ));
    children.push(gap(12.0));
    if settings.network_secrets.is_empty() {
        children.push(full_width(empty_card(
            app,
            "No global network secrets saved yet.",
        )));
    } else {
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for (index, entry) in settings.network_secrets.iter().enumerate() {
            if index > 0 {
                rows.push(Divider::horizontal().finish());
            }
            let dispatch_edit = actions.dispatch.clone();
            let edit_name = entry.name.clone();
            let dispatch_delete = actions.dispatch.clone();
            let delete_name = entry.name.clone();
            let edit = move || {
                (dispatch_edit.borrow_mut())(SettingsAction::EnvEditSecret(edit_name.clone()))
            };
            let delete = move || {
                (dispatch_delete.borrow_mut())(SettingsAction::EnvDeleteSecret(delete_name.clone()))
            };
            rows.push(saved_row(
                app,
                &entry.name,
                &format!(
                    "{} · {} · {}",
                    mask(),
                    entry.allowed_hosts,
                    NETWORK_SECRET_AUTH_FORMATS
                        .get(entry.auth_format)
                        .copied()
                        .unwrap_or("Bearer")
                ),
                edit,
                delete,
            ));
        }
        children.push(full_width(card(app, rows)));
    }

    children.push(gap(24.0));

    // ---- Environment variables ------------------------------------------
    children.push(section_header(
        app,
        "Environment variables",
        settings.environment_variables.len(),
        action_button(
            app,
            "+ Add variable",
            SettingsAction::EnvOpenVariable,
            actions,
        ),
    ));
    children.push(gap(8.0));
    children.push(muted_line(
        app,
        "Available directly inside your environment. Code running in the environment can read these values.",
    ));
    children.push(gap(12.0));
    if settings.environment_variables.is_empty() {
        children.push(full_width(empty_card(
            app,
            "No global environment variables saved yet.",
        )));
    } else {
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for (index, entry) in settings.environment_variables.iter().enumerate() {
            if index > 0 {
                rows.push(Divider::horizontal().finish());
            }
            let dispatch_edit = actions.dispatch.clone();
            let edit_key = entry.key.clone();
            let dispatch_delete = actions.dispatch.clone();
            let delete_key = entry.key.clone();
            let edit = move || {
                (dispatch_edit.borrow_mut())(SettingsAction::EnvEditVariable(edit_key.clone()))
            };
            let delete = move || {
                (dispatch_delete.borrow_mut())(SettingsAction::EnvDeleteVariableByKey(
                    delete_key.clone(),
                ))
            };
            rows.push(saved_row(
                app,
                &entry.name,
                &format!("{} = {}", entry.key, mask()),
                edit,
                delete,
            ));
        }
        children.push(full_width(card(app, rows)));
    }

    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

pub(super) fn gap(height: f32) -> Box<dyn Element> {
    Empty::new().with_size(vec2f(0.0, height)).finish()
}

/// Make a card claim the page's full content width instead of shrinking to its
/// sentence.
pub(super) fn full_width(child: Box<dyn Element>) -> Box<dyn Element> {
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(goble_ui::elements::Expanded::new(child).finish())
        .finish()
}

fn mask() -> String {
    "•".repeat(10)
}

pub(super) fn section_header(
    app: &AppContext,
    title: &str,
    count: usize,
    action: Box<dyn Element>,
) -> Box<dyn Element> {
    let heading = Text::new(title)
        .with_font_size(16.0)
        .with_line_height(1.2)
        .with_weight(FontWeight::SemiBold)
        .with_color(app.theme.color(ColorToken::Text))
        .finish();
    let badge = Container::new(
        Text::new(count.to_string())
            .with_font_size(11.0)
            .with_weight(FontWeight::Medium)
            .with_color(app.theme.color(ColorToken::Muted))
            .finish(),
    )
    .with_padding(EdgeInsets::new(7.0, 2.0, 7.0, 2.0))
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_corner_radius(10.0)
    .finish();
    let left = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(heading)
        .with_child(badge)
        .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(left)
        .with_child(action)
        .finish()
}

pub(super) fn muted_line(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(13.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(ColorToken::Muted))
        .finish()
}

pub(super) fn empty_card(app: &AppContext, text: &str) -> Box<dyn Element> {
    Container::new(
        Text::new(text)
            .with_font_size(13.0)
            .with_line_height(1.4)
            .with_color(app.theme.color(ColorToken::Muted))
            .finish(),
    )
    .with_padding(EdgeInsets::new(SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET))
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(14.0)
    .finish()
}

/// A list card: the rows share one 1px casing, separated by hairlines.
pub(super) fn card(app: &AppContext, rows: Vec<Box<dyn Element>>) -> Box<dyn Element> {
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_children(rows)
            .finish(),
    )
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(14.0)
    .finish()
}

/// One saved row: the name, a masked value line, and the edit/delete icons.
pub(super) fn saved_row(
    app: &AppContext,
    name: &str,
    value: &str,
    edit: impl FnMut() + 'static,
    delete: impl FnMut() + 'static,
) -> Box<dyn Element> {
    action_row(
        app,
        name,
        value,
        vec![
            icon_button(app, "edit", edit),
            icon_button(app, "trash-02", delete),
        ],
    )
}

/// One saved-list row: the name, a muted value line and a trailing group of
/// icon actions. Shared by Environment and Models so the two lists keep the
/// exact same height, padding, radius and icon/label layout.
pub(super) fn action_row(
    app: &AppContext,
    name: &str,
    value: &str,
    actions: Vec<Box<dyn Element>>,
) -> Box<dyn Element> {
    action_row_with_icon(app, None, name, value, actions)
}

/// The same row with an optional leading provider/harness icon, so a model
/// list's provider rows line up like the composer's model rows.
pub(super) fn action_row_with_icon(
    app: &AppContext,
    leading_icon: Option<&'static str>,
    name: &str,
    value: &str,
    actions: Vec<Box<dyn Element>>,
) -> Box<dyn Element> {
    let mut name_row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0);
    if let Some(icon) = leading_icon {
        name_row = name_row.with_child(
            Icon::new(icon)
                .with_size(16.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    name_row = name_row.with_child(
        Text::new(name)
            .with_font_size(14.0)
            .with_weight(FontWeight::Medium)
            .with_color(app.theme.color(ColorToken::Text))
            .finish(),
    );
    let labels = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(3.0)
        .with_child(name_row.finish())
        .with_child(
            Text::new(value)
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    let actions = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(2.0)
        .with_children(actions)
        .finish();
    let content = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(labels)
        .with_child(actions)
        .finish();
    goble_ui::elements::HoverRow::new(content)
        .with_padding(EdgeInsets::new(SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET))
        .with_corner_radius(12.0)
        .finish()
}

pub(super) fn icon_button(
    app: &AppContext,
    icon: &'static str,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    IconButton::new(
        Icon::new(icon)
            .with_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(vec2f(26.0, 26.0))
    .with_on_click(on_click)
    .finish()
}

pub(super) fn action_button(
    app: &AppContext,
    label: &str,
    action: SettingsAction,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    SettingsButton::new(label)
        .primary()
        .with_height(30.0)
        .with_fill(app.theme.color(ColorToken::Accent))
        .with_ink(ACCENT_INK)
        .with_on_click(move || (dispatch.borrow_mut())(action.clone()))
        .finish()
}

// ---------------------------------------------------------------------------
// Add / Edit overlays
// ---------------------------------------------------------------------------

/// The modal panel for the open Environment overlay, or `None` when none is
/// open. The caller wraps it in the app's `Dialog` (scrim + centred card), so
/// the modal is not the settings sheet.
pub fn render_modal(
    app: &AppContext,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Option<Box<dyn Element>> {
    let modal = settings.environment_modal.as_ref()?;
    // The confirmation is the same modal primitive with a destructive footer,
    // not a second dialog type.
    if let EnvironmentModal::DeleteSecret(name) = modal {
        return Some(delete_confirmation(
            app,
            "Delete Network Secret",
            name,
            actions,
        ));
    }
    if let EnvironmentModal::DeleteVariable { name, .. } = modal {
        return Some(delete_confirmation(
            app,
            "Delete Environment Variable",
            name,
            actions,
        ));
    }
    let (title, description, body) = match modal {
        EnvironmentModal::Secret(form) => (
            "Add Network Secret",
            "Never exposed inside your environment. The proxy injects this secret only on requests to allowed hosts.",
            secret_form(app, settings, form, actions),
        ),
        EnvironmentModal::Variable(form) => (
            "Add Environment Variable",
            "Code in the environment can read this value directly. Use Network Secrets for API keys instead.",
            variable_form(app, settings, form, actions),
        ),
        EnvironmentModal::Github(form) => (
            "Connect GitHub",
            "Paste a GitHub personal access token. It is stored as GITHUB_TOKEN for your environments, so the agent can clone and push private repositories.",
            github_form(app, settings, form, actions),
        ),
        EnvironmentModal::DeleteSecret(_) | EnvironmentModal::DeleteVariable { .. } => {
            unreachable!("delete confirmations returned above")
        }
    };
    // The form body scrolls inside the shared compact sheet while the
    // Cancel/Save footer stays pinned and visible.
    let body = Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(title_row(app, title, actions))
            .with_child(gap(12.0))
            .with_child(muted_line(app, description))
            .with_child(gap(18.0))
            .with_child(body)
            .finish(),
    )
    .with_padding(EdgeInsets::uniform(24.0))
    .finish();
    let footer = Container::new(footer(app, modal, actions))
        .with_padding(EdgeInsets::new(24.0, 0.0, 24.0, 24.0))
        .finish();
    Some(overlay_kit::modal_shell(
        app,
        body,
        footer,
        Rc::clone(&settings.sheet_scroll),
    ))
}

/// The delete confirmation matching `settings-delete-secret.webp`: title, x,
/// the body sentence quoting the entry's display name, then right-aligned
/// neutral Cancel and destructive-red Delete pills.
fn delete_confirmation(
    app: &AppContext,
    title: &str,
    name: &str,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let body =
        format!("Are you sure you want to delete {name}? Deleted secrets cannot be recovered.");
    Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(title_row(app, title, actions))
            .with_child(gap(20.0))
            .with_child(
                Text::new(body)
                    .with_font_size(15.0)
                    .with_line_height(1.5)
                    .with_color(app.theme.color(ColorToken::Text))
                    .finish(),
            )
            .with_child(gap(28.0))
            .with_child(delete_footer(app, actions))
            .finish(),
    )
    .with_padding(EdgeInsets::uniform(24.0))
    .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(16.0)
    .finish()
}

/// The confirmation's right-aligned actions: a neutral pill that dismisses
/// without deleting, and the destructive red pill that removes the entry.
fn delete_footer(app: &AppContext, actions: &SettingsActions) -> Box<dyn Element> {
    let cancel_dispatch = actions.dispatch.clone();
    let delete_dispatch = actions.dispatch.clone();
    let cancel = SettingsButton::new("Cancel")
        .primary()
        .with_fill(app.theme.color(ColorToken::Selected))
        .with_ink(app.theme.color(ColorToken::Text))
        .with_height(32.0)
        .pill()
        .with_on_click(move || (cancel_dispatch.borrow_mut())(SettingsAction::EnvCloseModal))
        .finish();
    let delete = SettingsButton::new("Delete")
        .primary()
        .with_fill(DANGER_RED)
        .with_ink(DANGER_INK)
        .with_height(32.0)
        .pill()
        .with_on_click(move || (delete_dispatch.borrow_mut())(SettingsAction::EnvConfirmDelete))
        .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(12.0)
        .with_child(cancel)
        .with_child(delete)
        .finish()
}

fn title_row(app: &AppContext, title: &str, actions: &SettingsActions) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    Flex::row()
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
            .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::EnvCloseModal))
            .finish(),
        )
        .finish()
}

fn paste_row(app: &AppContext, actions: &SettingsActions) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    let hint = Text::new("Paste a single KEY=VALUE line or fill fields below")
        .with_font_size(13.0)
        .with_color(app.theme.color(ColorToken::Muted))
        .finish();
    let paste = SettingsButton::new("Paste .env")
        .ghost()
        .with_ink(app.theme.color(ColorToken::Text))
        .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::EnvPasteEnv))
        .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(hint)
        .with_child(paste)
        .finish()
}

fn field_label(app: &AppContext, label: &str) -> Box<dyn Element> {
    Text::new(label)
        .with_font_size(13.0)
        .with_weight(FontWeight::SemiBold)
        .with_color(app.theme.color(ColorToken::Text))
        .finish()
}

fn field_block(app: &AppContext, label: &str, field: Box<dyn Element>) -> Box<dyn Element> {
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(6.0)
        .with_child(field_label(app, label))
        .with_child(field)
        .finish()
}

fn helper_text(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(ColorToken::Muted))
        .finish()
}

fn text_field(
    settings: &SettingsUiState,
    actions: &SettingsActions,
    field: EnvironmentField,
    value: &str,
    placeholder: &str,
) -> Box<dyn Element> {
    let focused = settings.focused_field.as_deref() == Some(field.id());
    let change_dispatch = actions.dispatch.clone();
    let focus_dispatch = actions.dispatch.clone();
    SettingsTextField::new()
        .with_value(value.to_string())
        .with_placeholder(placeholder.to_string())
        .with_focused(focused)
        .with_on_change(move |value| {
            (change_dispatch.borrow_mut())(SettingsAction::EnvModalField { field, value })
        })
        .with_on_focus_change(move |focused| {
            (focus_dispatch.borrow_mut())(SettingsAction::EnvModalFocus(if focused {
                Some(field)
            } else {
                None
            }))
        })
        .finish()
}

fn variable_value_field(
    app: &AppContext,
    settings: &SettingsUiState,
    actions: &SettingsActions,
    value: &str,
) -> Box<dyn Element> {
    let field = EnvironmentField::VariableValue;
    let focused = settings.focused_field.as_deref() == Some(field.id());
    let change_dispatch = actions.dispatch.clone();
    let focus_dispatch = actions.dispatch.clone();
    let area: Box<dyn Element> = TextArea::new()
        .with_value(value.to_string())
        .with_placeholder("Enter value (hidden after saving; multiline supported)")
        .with_focused(focused)
        .with_multiline(true)
        .with_font_size(12.0)
        .with_line_height(1.45)
        .with_min_height(92.0)
        .with_full_width(true)
        .with_on_change(move |value| {
            (change_dispatch.borrow_mut())(SettingsAction::EnvModalField { field, value })
        })
        .with_on_focus_change(move |focused| {
            (focus_dispatch.borrow_mut())(SettingsAction::EnvModalFocus(if focused {
                Some(field)
            } else {
                None
            }))
        })
        .finish();
    Container::new(area)
        .with_padding(EdgeInsets::uniform(10.0))
        .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
        .with_border(
            Border::all(1.0).with_border_color(app.theme.color(if focused {
                ColorToken::Focus
            } else {
                ColorToken::Border
            })),
        )
        .with_corner_radius(8.0)
        .finish()
}

fn secret_form(
    app: &AppContext,
    settings: &SettingsUiState,
    form: &NetworkSecretForm,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let mut children: Vec<Box<dyn Element>> = vec![paste_row(app, actions), gap(16.0)];
    children.push(field_block(
        app,
        "Name",
        text_field(
            settings,
            actions,
            EnvironmentField::SecretName,
            &form.name,
            "e.g. Service API Key",
        ),
    ));
    children.push(gap(14.0));
    children.push(field_block(
        app,
        "Secret value",
        text_field(
            settings,
            actions,
            EnvironmentField::SecretValue,
            &form.value,
            "Paste secret key (hidden after saving)",
        ),
    ));
    children.push(gap(14.0));
    children.push(field_block(
        app,
        "Allowed hosts",
        text_field(
            settings,
            actions,
            EnvironmentField::AllowedHosts,
            &form.allowed_hosts,
            "api.example.com, *.example.com",
        ),
    ));
    children.push(gap(6.0));
    children.push(helper_text(
        app,
        "At least one host is required (comma-separated). Leaving this empty does not allow all hosts.",
    ));
    children.push(gap(14.0));
    children.push(field_label(app, "Auth format"));
    children.push(gap(6.0));
    children.push(auth_select(settings, form.auth_format, actions));
    children.push(gap(14.0));
    children.push(field_block(
        app,
        "Placeholder env var",
        text_field(
            settings,
            actions,
            EnvironmentField::PlaceholderEnv,
            &form.placeholder_env,
            "MY_API_KEY",
        ),
    ));
    children.push(gap(6.0));
    children.push(helper_text(
        app,
        "Your environment gets a fake placeholder value under this name. The proxy swaps in the real secret only on requests to allowed hosts.",
    ));
    if let Some(error) = form.error.as_ref() {
        children.push(gap(10.0));
        children.push(
            Text::new(error.clone())
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Error))
                .finish(),
        );
    }
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

fn auth_select(
    settings: &SettingsUiState,
    selected: usize,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let path = "environment-form.auth";
    let (open, menu_id) = settings.select_menu(path);
    let open_changed = Rc::clone(&settings.select_open);
    let own_path = path.to_string();
    let dispatch = actions.dispatch.clone();
    SettingsSelect::new(NETWORK_SECRET_AUTH_FORMATS.iter().copied())
        .with_selected(selected.min(NETWORK_SECRET_AUTH_FORMATS.len() - 1))
        .with_fill_width(true)
        .with_open(open)
        .with_menu_id(menu_id)
        .with_on_open_change(move |is_open| {
            if !is_open {
                return;
            }
            for (candidate, cell) in open_changed.borrow().iter() {
                if candidate != &own_path {
                    *cell.borrow_mut() = false;
                }
            }
        })
        .with_on_change(move |index| {
            (dispatch.borrow_mut())(SettingsAction::EnvModalAuthFormat(index))
        })
        .finish()
}

fn variable_form(
    app: &AppContext,
    settings: &SettingsUiState,
    form: &EnvironmentVariableForm,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let mut children: Vec<Box<dyn Element>> = vec![paste_row(app, actions), gap(16.0)];
    children.push(field_block(
        app,
        "Name",
        text_field(
            settings,
            actions,
            EnvironmentField::VariableName,
            &form.name,
            "e.g. App Environment",
        ),
    ));
    children.push(gap(14.0));
    children.push(field_block(
        app,
        "Key",
        text_field(
            settings,
            actions,
            EnvironmentField::VariableKey,
            &form.key,
            "APP_ENV",
        ),
    ));
    children.push(gap(14.0));
    children.push(field_label(app, "Value"));
    children.push(gap(6.0));
    children.push(variable_value_field(app, settings, actions, &form.value));
    if let Some(error) = form.error.as_ref() {
        children.push(gap(10.0));
        children.push(
            Text::new(error.clone())
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Error))
                .finish(),
        );
    }
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

fn github_form(
    app: &AppContext,
    settings: &SettingsUiState,
    form: &GithubConnectForm,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let mut children: Vec<Box<dyn Element>> = vec![
        field_block(
            app,
            "Personal access token",
            text_field(
                settings,
                actions,
                EnvironmentField::GithubToken,
                &form.token,
                "ghp_… or github_pat_…",
            ),
        ),
        gap(8.0),
        helper_text(
            app,
            "Stored as GITHUB_TOKEN · Used only by your environments, never shown in the transcript.",
        ),
    ];
    if let Some(error) = form.error.as_ref() {
        children.push(gap(10.0));
        children.push(
            Text::new(error.clone())
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Error))
                .finish(),
        );
    }
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

fn footer(
    app: &AppContext,
    modal: &EnvironmentModal,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let cancel_dispatch = actions.dispatch.clone();
    let save_dispatch = actions.dispatch.clone();
    let save_label = match modal {
        EnvironmentModal::Secret(_) => "Save Secret",
        EnvironmentModal::Variable(_) => "Save Variable",
        EnvironmentModal::Github(_) => "Connect",
        EnvironmentModal::DeleteSecret(_) | EnvironmentModal::DeleteVariable { .. } => {
            unreachable!("delete confirmations use delete_footer")
        }
    };
    let cancel = SettingsButton::new("Cancel")
        .with_height(32.0)
        .with_on_click(move || (cancel_dispatch.borrow_mut())(SettingsAction::EnvCloseModal))
        .finish();
    let save = SettingsButton::new(save_label)
        .primary()
        .with_height(32.0)
        .with_fill(app.theme.color(ColorToken::Accent))
        .with_ink(ACCENT_INK)
        .with_on_click(move || (save_dispatch.borrow_mut())(SettingsAction::EnvSaveModal))
        .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(cancel)
        .with_child(save)
        .finish()
}
