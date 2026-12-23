//! Settings → Providers: the provider accounts this build can really reach.
//!
//! Two layers, all file-backed:
//!
//! - **Models** — the `[model.<slug>]` tables and the `[models] default` pick,
//!   with each row opening the provider configuration overlay;
//! - **Agent CLIs** — one clickable list row per catalog harness with its
//!   icon, running/configured state and launch command; a row click opens the
//!   `[harness.<id>]` configuration overlay.
//!
//! The Add/Edit model, host and agent-CLI forms are centred overlays over the
//! list; the remaining forms are side sheets (`state.form`). Every write goes
//! through the same revision-fenced document editor.

use goble_core::config::{ConfigFile, HarnessView, ModelView};
use goble_core::harness::HarnessStatus;

use goble_ui::elements::{
    Axis, Border, Checkbox, ConstrainedBox, Container, CrossAxisAlignment, Divider, EdgeInsets,
    Element, Empty, Expanded, Fill, Flex, HoverRow, Icon, MainAxisAlignment, MainAxisSize,
    Scrollable, Text,
};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;
use goble_ui::theme::FontFamily;

use super::super::fields;
use super::super::model::{ActionModel, PageBody, PageModel, RowModel, SectionModel};
use super::super::state::{HarnessForm, SettingsAction, SettingsUiState, StatusKind};
use super::environment::{
    action_button, action_row, card, empty_card, gap, icon_button, muted_line,
    section_header, SETTINGS_LIST_INSET,
};
use super::overlay_kit;
use super::{add_action, problem_section};

pub fn page(state: &SettingsUiState) -> PageModel {
    let mut sections = Vec::new();
    if let Some(problems) = problem_section(state, ConfigFile::Config) {
        sections.push(problems);
    }

    // [models] default — the model new sessions start on.
    let models = state.models();
    let mut default_section = SectionModel::new("default-model", "Default model")
        .with_description("The model new sessions start on.");
    if models.is_empty() {
        default_section = default_section.with_row(
            RowModel::new(
                "models.default",
                "No models configured",
                "Add a model table below.",
            )
            .disabled()
            .with_status(StatusKind::Muted, "The file has no [model.*] table yet."),
        );
    } else {
        let options: Vec<String> = models.iter().map(|model| model.slug.clone()).collect();
        let selected = fields::default_model_index(state);
        default_section = default_section.with_row(
            RowModel::new(
                "models.default",
                "Default model",
                "The slug new sessions start on.",
            )
            .select("models.default", options, selected),
        );
    }
    sections.push(default_section);

    sections.push(model_list_section(state, "Models"));

    // Agent CLIs: the same one-card list interaction as Models.
    // Rows are clickable and open the configuration overlay; the list carries
    // each CLI's icon, running/configured state and no per-row action buttons.
    sections.push(agent_cli_list_section(state));

    sections.push(
        SectionModel::new("files", "This file").with_row(super::open_file_row(
            ConfigFile::Config,
            "config.toml",
            &state.file_line(),
        )),
    );
    PageModel::new(sections).with_body(PageBody::Models)
}

/// The page model for the provider/model list. The rows stay in the keyboard
/// model (one focus stop per model), while the rendered rows carry no action
/// buttons: a row click opens the configuration overlay.
fn model_list_section(state: &SettingsUiState, title: &str) -> SectionModel {
    let mut model_rows: Vec<RowModel> = Vec::new();
    for model in state.models() {
        model_rows.push(model_row(state, model));
    }
    if model_rows.is_empty() {
        model_rows.push(
            RowModel::new(
                "models-empty",
                "No providers yet",
                "An endpoint, model id and key.",
            )
            .with_status(StatusKind::Muted, "Add one to send turns to an API."),
        );
    }
    SectionModel::new("models", title)
        .with_description("One config table per provider.")
        .with_header_action(add_action("Add model", SettingsAction::NewModel))
        .with_rows(model_rows)
}

/// One provider group in the Models list.
struct ModelListGroup<'a> {
    label: String,
    /// `None` for a provider without a known icon: the heading and its rows
    /// reserve the empty icon slot instead of drawing a fallback glyph.
    icon: Option<&'static str>,
    models: Vec<&'a ModelView>,
}

fn provider_label(route: &str) -> String {
    match route.trim().to_ascii_lowercase().as_str() {
        "openai" => "OpenAI".to_string(),
        "anthropic" => "Anthropic".to_string(),
        "xai" | "x-ai" => "xAI".to_string(),
        "google" | "gemini" => "Google".to_string(),
        "deepseek" => "DeepSeek".to_string(),
        "kimi" | "moonshot" => "Kimi".to_string(),
        "mistral" => "Mistral".to_string(),
        "groq" => "Groq".to_string(),
        "ollama" => "Ollama".to_string(),
        "openrouter" => "OpenRouter".to_string(),
        "local" => "Local".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Custom".to_string(),
            }
        }
    }
}

fn provider_icon(route: &str) -> Option<&'static str> {
    match route.trim().to_ascii_lowercase().as_str() {
        "deepseek" => Some("harness-deepseek"),
        "" | "goble" => Some("harness-goble"),
        other => goble_core::harness::harness_for(other).map(|spec| spec.icon),
    }
}

/// The provider/model grouping, in the config's provider order and each
/// provider's explicit `order` (falling back to its config position).
fn model_list_groups(settings: &SettingsUiState) -> Vec<ModelListGroup<'_>> {
    let mut groups: Vec<(String, Vec<(usize, &ModelView)>)> = Vec::new();
    for (index, model) in settings.models().iter().enumerate() {
        let route = model
            .provider
            .clone()
            .unwrap_or_else(|| model.slug.clone());
        match groups.iter_mut().find(|(candidate, _)| *candidate == route) {
            Some((_, list)) => list.push((index, model)),
            None => groups.push((route, vec![(index, model)])),
        }
    }
    groups
        .into_iter()
        .map(|(route, mut list)| {
            list.sort_by_key(|(index, model)| (model.order.unwrap_or(*index as u32), *index));
            ModelListGroup {
                label: provider_label(&route),
                icon: provider_icon(&route),
                models: list.into_iter().map(|(_, model)| model).collect(),
            }
        })
        .collect()
}

fn model_list_detail(settings: &SettingsUiState, model: &ModelView) -> String {
    let mut detail = format!(
        "{} · {}",
        model.model_id,
        model
            .base_url
            .as_deref()
            .unwrap_or("provider default endpoint")
    );
    if model.is_default {
        detail.push_str(" · default");
    }
    let key = format!("model.{}", model.slug);
    if settings.busy_tests.contains(&key) {
        detail.push_str(" · testing…");
    } else if let Some((_, text)) = settings.test_results.get(&key) {
        detail.push_str(" · ");
        detail.push_str(text);
    }
    detail
}

/// The Models list, drawn with the Environment page's own list primitives:
/// the same heading row with the count badge and blue action, the same muted
/// explanation line and the same one-casing card. Rows carry the provider
/// glyph and model copy only — no action buttons — and a row click opens the
/// provider configuration overlay.
pub fn render_models_section(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    render_models_section_titled(app, settings, actions, "Models")
}

/// The provider/model list with an explicit heading. `render_page` passes the
/// section model's own label so the heading follows the page model.
pub fn render_models_section_titled(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
    title: &str,
) -> Box<dyn Element> {
    let models = settings.models();
    let action = action_button(app, "+ Add model", SettingsAction::NewModel, actions);
    let mut children: Vec<Box<dyn Element>> = vec![
        section_header(app, title, models.len(), action),
        gap(8.0),
        muted_line(app, "One config table per provider."),
        gap(12.0),
    ];
    if models.is_empty() {
        children.push(super::environment::full_width(empty_card(
            app,
            "No models configured yet.",
        )));
    } else {
        let mut rows: Vec<Box<dyn Element>> = Vec::new();
        for (group_index, group) in model_list_groups(settings).iter().enumerate() {
            if group_index > 0 {
                rows.push(Divider::horizontal().finish());
            }
            rows.push(provider_heading(app, &group.label, group.icon));
            for (model_index, model) in group.models.iter().enumerate() {
                if model_index > 0 {
                    rows.push(Divider::horizontal().finish());
                }
                rows.push(model_row_env(
                    app,
                    settings,
                    model,
                    group.icon,
                    actions,
                ));
            }
        }
        children.push(super::environment::full_width(card(app, rows)));
    }
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

fn icon_slot(
    app: &goble_ui::elements::AppContext,
    icon: Option<&'static str>,
    size: f32,
) -> Box<dyn Element> {
    match icon {
        Some(icon) => Icon::new(icon)
            .with_size(size)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        // No fallback glyph: keep the exact slot width and leave it empty so
        // labels stay aligned with iconed rows.
        None => Empty::new()
            .with_size(goble_ui::geometry::vec2f(size, size))
            .finish(),
    }
}

fn provider_heading(app: &goble_ui::elements::AppContext, label: &str, icon: Option<&'static str>) -> Box<dyn Element> {
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(icon_slot(app, icon, 14.0))
        .with_child(
            Text::new(label.to_string())
                .with_font_size(12.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    Container::new(row)
        .with_padding(EdgeInsets::new(SETTINGS_LIST_INSET, 10.0, SETTINGS_LIST_INSET, 4.0))
        .finish()
}

fn model_row_env(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    model: &ModelView,
    icon: Option<&'static str>,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let detail = model_list_detail(settings, model);
    let labels = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(3.0)
        .with_child(
            Text::new(model.name.clone().unwrap_or_else(|| model.slug.clone()))
                .with_font_size(14.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            Text::new(detail)
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    let content = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(12.0)
        .with_child(icon_slot(app, icon, 16.0))
        .with_child(Expanded::new(labels).finish())
        .finish();
    let dispatch = actions.dispatch.clone();
    let slug = model.slug.clone();
    HoverRow::new(content)
        .with_padding(EdgeInsets::new(SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET))
        .with_corner_radius(12.0)
        .with_fill_width()
        .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::EditModel(slug.clone())))
        .finish()
}

// ---------------------------------------------------------------------------
// Agent CLIs (clickable list like Models)
// ---------------------------------------------------------------------------

/// The Agent CLIs list shows at most this many rows on first view. When more
/// rows exist, a `Load more` row at the bottom of the card reveals **all**
/// remaining rows in one click (not another four-row page); the control then
/// disappears and the expanded flag lives in [`SettingsUiState`] so the full
/// catalog stays visible across per-frame rebuilds and fold changes.
pub const AGENT_CLI_INITIAL_ROWS: usize = 4;

/// One row in the Agent CLIs list, projected from either the live detection
/// status or (before a scan) the `[harness.*]` override tables in the file.
struct AgentCliRow {
    id: String,
    name: String,
    /// `None` for a CLI without a catalog icon: the row keeps an empty icon
    /// slot instead of drawing a generic fallback.
    icon: Option<&'static str>,
    detail: String,
}

fn harness_icon(id: &str) -> Option<&'static str> {
    goble_core::harness::harness_by_id(id).map(|spec| spec.icon)
}

/// The list rows in the same order as the Models list: configured/detected
/// entries first, the rest of the catalog after, preserving catalog order
/// within each group.
fn agent_cli_rows(state: &SettingsUiState) -> Vec<AgentCliRow> {
    let integration_for = |id: &str| {
        state
            .integrations
            .iter()
            .find(|integration| integration.id.eq_ignore_ascii_case(id))
    };
    let integration_detail = |integration: &goble_core::integration::IntegrationSnapshot| {
        let mut parts = vec![integration.health.label().to_string()];
        if !integration.auth.trim().is_empty() {
            parts.push(integration.auth.clone());
        }
        parts.push(format!("{} model(s)", integration.models.len()));
        parts.join(" · ")
    };
    if !state.harnesses.is_empty() {
        let mut harnesses = state.harnesses.clone();
        harnesses.sort_by_key(|harness| !(harness.installed || harness.configured));
        let mut rows: Vec<AgentCliRow> = harnesses
            .iter()
            .map(|harness| {
                let mut detail = format!(
                    "{} · {} · {}",
                    harness_state_label(harness),
                    harness.command,
                    if harness.configured {
                        "configured"
                    } else {
                        "catalog"
                    }
                );
                if let Some(integration) = integration_for(&harness.id) {
                    detail.push_str(" · ");
                    detail.push_str(&integration_detail(integration));
                }
                let key = format!("harness.{}", harness.id);
                if state.busy_tests.contains(&key) {
                    detail.push_str(" · testing…");
                } else if let Some((_, text)) = state.test_results.get(&key) {
                    detail.push_str(" · ");
                    detail.push_str(text);
                }
                AgentCliRow {
                    id: harness.id.clone(),
                    name: harness.name.clone(),
                    icon: harness_icon(&harness.id),
                    detail,
                }
            })
            .collect();
        // Integrations that are not in the static CLI catalog (for example the
        // shared ACP Registry adapter) still get a Settings row so their
        // detection/auth/model state is visible.
        for integration in &state.integrations {
            if rows
                .iter()
                .any(|row| row.id.eq_ignore_ascii_case(&integration.id))
            {
                continue;
            }
            let icon = if goble_core::harness::harness_by_id(&integration.id).is_some() {
                harness_icon(&integration.id)
            } else {
                None
            };
            rows.push(AgentCliRow {
                id: integration.id.clone(),
                name: integration.name.clone(),
                icon,
                detail: format!(
                    "{} · {} · catalog",
                    integration_detail(integration),
                    integration.detail
                ),
            });
        }
        return rows;
    }
    // Before the first scan, the config's own harness tables are still honest
    // rows: each carries its configured override and launch command.
    let fallback: Vec<HarnessView> = state
        .config
        .as_ref()
        .map(|view| view.sections.harnesses.clone())
        .unwrap_or_default();
    fallback
        .iter()
        .map(|harness| {
            let command = harness
                .command
                .clone()
                .unwrap_or_else(|| harness.name.clone());
            let state_label = if harness.enabled {
                "not scanned"
            } else {
                "disabled"
            };
            AgentCliRow {
                id: harness.id.clone(),
                name: harness.name.clone(),
                icon: harness_icon(&harness.id),
                detail: format!("{state_label} · {command} · configured"),
            }
        })
        .collect()
}

fn harness_state_label(harness: &HarnessStatus) -> &'static str {
    if !harness.enabled {
        "disabled"
    } else if harness.installed {
        "running"
    } else {
        "not found"
    }
}

fn agent_cli_list_section(state: &SettingsUiState) -> SectionModel {
    let rows = agent_cli_rows(state);
    let visible_count = agent_cli_visible_count(rows.len(), state.agent_clis_expanded);
    let mut model_rows: Vec<RowModel> = Vec::new();
    for row in rows.iter().take(visible_count) {
        let mut entry = RowModel::new(
            format!("harness.{}", row.id),
            row.name.clone(),
            row.detail.clone(),
        )
        .read_only(String::new());
        if let Some(icon) = row.icon {
            entry = entry.with_leading_icon(icon);
        }
        model_rows.push(entry);
    }
    if model_rows.is_empty() {
        model_rows.push(
            RowModel::new(
                "harnesses-empty",
                "No agent CLIs configured",
                "Scan PATH to detect the catalog CLIs.",
            )
            .with_status(StatusKind::Muted, "Nothing is configured yet."),
        );
    }
    SectionModel::new("harnesses", "Agent CLIs")
        .with_description("Catalogued agent CLIs and their overrides.")
        .with_header_action(ActionModel::new(
            "Scan PATH",
            SettingsAction::RefreshHarnesses,
        ))
        .with_rows(model_rows)
}

/// How many Agent CLI rows are visible in the current expanded state. The
/// catalog order is already resolved by [`agent_cli_rows`]; this only decides
/// whether the initial four-row slice is used.
fn agent_cli_visible_count(total: usize, expanded: bool) -> usize {
    if expanded {
        total
    } else {
        total.min(AGENT_CLI_INITIAL_ROWS)
    }
}

/// Whether the card ends with the `Load more` row: only when the full list
/// outgrows the initial view and the user has not expanded it yet.
fn agent_cli_shows_load_more(total: usize, expanded: bool) -> bool {
    !expanded && total > AGENT_CLI_INITIAL_ROWS
}

/// Render the Agent CLIs list with the Environment/Models list primitives: a
/// 16pt heading with count badge and blue action, a muted explanation and one
/// radius-14 card. Rows carry the CLI icon and copy only; clicking a row opens
/// the configuration overlay and returns to this same list.
pub fn render_agent_clis_section(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
    title: &str,
) -> Box<dyn Element> {
    let rows = agent_cli_rows(settings);
    let total = rows.len();
    let visible_count = agent_cli_visible_count(total, settings.agent_clis_expanded);
    let show_load_more = agent_cli_shows_load_more(total, settings.agent_clis_expanded);
    let action = action_button(
        app,
        "Scan PATH",
        SettingsAction::RefreshHarnesses,
        actions,
    );
    let mut children: Vec<Box<dyn Element>> = vec![
        // The badge always counts the whole catalog, never only the visible
        // four-row slice.
        section_header(app, title, total, action),
        gap(8.0),
        muted_line(app, "Catalogued agent CLIs and their overrides."),
        gap(12.0),
    ];
    if rows.is_empty() {
        children.push(super::environment::full_width(empty_card(
            app,
            "No agent CLIs configured yet.",
        )));
    } else {
        let mut list: Vec<Box<dyn Element>> = Vec::new();
        for (index, row) in rows.iter().take(visible_count).enumerate() {
            if index > 0 {
                list.push(Divider::horizontal().finish());
            }
            list.push(agent_cli_row_env(app, row, actions));
        }
        if show_load_more {
            if visible_count > 0 {
                list.push(Divider::horizontal().finish());
            }
            list.push(agent_cli_load_more_env(app, actions));
        }
        children.push(super::environment::full_width(card(app, list)));
    }
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

/// The trailing row that reveals every remaining catalog CLI in one click. It
/// lives inside the list card with the same full-width hit target and 12pt
/// inset as a CLI row, so its spacing and hover band match the list around it.
fn agent_cli_load_more_env(
    app: &goble_ui::elements::AppContext,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let label = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(
            Text::new("Load more")
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Accent))
                .finish(),
        )
        .finish();
    let dispatch = actions.dispatch.clone();
    HoverRow::new(label)
        .with_padding(EdgeInsets::new(
            SETTINGS_LIST_INSET,
            SETTINGS_LIST_INSET,
            SETTINGS_LIST_INSET,
            SETTINGS_LIST_INSET,
        ))
        .with_corner_radius(12.0)
        .with_fill_width()
        .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::LoadMoreAgentClis))
        .finish()
}

fn agent_cli_row_env(
    app: &goble_ui::elements::AppContext,
    row: &AgentCliRow,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let labels = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(3.0)
        .with_child(
            Text::new(row.name.clone())
                .with_font_size(14.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            Text::new(row.detail.clone())
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    let content = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(12.0)
        .with_child(icon_slot(app, row.icon, 16.0))
        .with_child(Expanded::new(labels).finish())
        .finish();
    let dispatch = actions.dispatch.clone();
    let id = row.id.clone();
    HoverRow::new(content)
        .with_padding(EdgeInsets::new(SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET, SETTINGS_LIST_INSET))
        .with_corner_radius(12.0)
        .with_fill_width()
        .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::EditHarness(id.clone())))
        .finish()
}

// ---------------------------------------------------------------------------
// Rows and side-sheet sections
// ---------------------------------------------------------------------------

fn model_row(state: &SettingsUiState, model: &ModelView) -> RowModel {
    let hint = model_list_detail(state, model);
    let mut row = RowModel::new(
        format!("model.{}", model.slug),
        model.name.clone().unwrap_or_else(|| model.slug.clone()),
        hint,
    )
    // The list has no row action buttons; clicking the row opens the
    // configuration overlay. The row model still describes the entry so the
    // page's focus order and copy stay in one place.
    .read_only(String::new());
    if let Some((kind, text)) = state.test_results.get(&format!("model.{}", model.slug)) {
        row = row.with_status(*kind, text.clone());
    }
    row
}

pub(super) fn model_form_section(
    state: &SettingsUiState,
    form: &super::super::state::ModelForm,
) -> SectionModel {
    let title = match &form.editing {
        Some(provider) => format!("Edit model provider · {provider}"),
        None => "Add model provider".to_string(),
    };
    let mode = match form.mode {
        super::super::state::ModelAddMode::Catalog => "Third-party model provider",
        super::super::state::ModelAddMode::Custom => "Custom model API",
    };
    let mut rows = vec![
        RowModel::new("model-form.mode", "How to add", "The provider form's mode.").read_only(mode),
        RowModel::new(
            "model-form.provider",
            if form.mode == super::super::state::ModelAddMode::Catalog {
                "Provider"
            } else {
                "Provider ID"
            },
            "The provider this endpoint belongs to.",
        )
        .text(
            "model-form.provider",
            if form.mode == super::super::state::ModelAddMode::Catalog {
                form.catalog_provider.clone()
            } else {
                form.provider_id.clone()
            },
            "acme-gateway",
        ),
        form_text(
            "model-form.base_url",
            "Base URL",
            "The provider HTTP endpoint.",
            &state.draft("model-form.base_url", &form.base_url),
            "https://api.example.com/v1",
            false,
        ),
    ];
    rows.push(
        RowModel::new(
            "model-form.api_key",
            "API key",
            "Write-only; empty keeps the stored key.",
        )
        .secret(
            "model-form.api_key",
            state.draft("model-form.api_key", ""),
            false,
        ),
    );
    rows.push(
        RowModel::new("model-form.models", "Models", "The editable model list.")
            .read_only(format!("{} model(s)", form.models.len())),
    );
    rows.push(
        RowModel::new(
            "model-form.actions",
            "Save",
            "Save writes the provider and its model tables.",
        )
        .buttons(vec![
            ActionModel::new("Save provider", SettingsAction::SaveModelForm).primary(),
            ActionModel::new("Cancel", SettingsAction::CancelForm),
        ]),
    );
    SectionModel::new("model-form", title)
        .with_description("Saved as model tables in config.toml.")
        .with_header_action(ActionModel::new("Cancel", SettingsAction::CancelForm))
        .with_rows(rows)
}

pub(super) fn harness_form_section(state: &SettingsUiState, form: &HarnessForm) -> SectionModel {
    let title = format!("Configure {}", form.name);
    let field = |id: &str, fallback: &str| state.draft(id, fallback).to_string();
    SectionModel::new("harness-form", title)
        .with_description("Writes one harness override table.")
        .with_header_action(ActionModel::new("Cancel", SettingsAction::CancelForm))
        .with_row(
            RowModel::new(
                "harness-form.name",
                "Harness",
                "The catalog id for this override.",
            )
            .read_only(form.editing.clone().unwrap_or_default()),
        )
        .with_row(
            RowModel::new(
                "harness-form.command",
                "Launch command",
                "Empty restores the catalog command.",
            )
            .text(
                "harness-form.command",
                field("harness-form.command", &form.command),
                "claude",
            ),
        )
        .with_row(
            RowModel::new(
                "harness-form.args",
                "Arguments",
                "Space-separated; empty uses catalog arguments.",
            )
            .text(
                "harness-form.args",
                field("harness-form.args", &form.args),
                "--acp",
            ),
        )
        .with_row(
            RowModel::new(
                "harness-form.enabled",
                "Enabled",
                "Offer this CLI in the picker.",
            )
            .toggle("harness-form.enabled", form.enabled),
        )
        .with_row(
            RowModel::new(
                "harness-form.actions",
                "Save",
                "Save writes the override table.",
            )
            .buttons(vec![
                ActionModel::new("Save harness", SettingsAction::SaveHarnessForm).primary(),
                ActionModel::new("Cancel", SettingsAction::CancelForm),
            ]),
        )
}

fn form_text(
    id: &str,
    label: &str,
    hint: &str,
    value: &str,
    placeholder: &str,
    locked: bool,
) -> RowModel {
    let mut row = RowModel::new(id, label, hint).text(id, value, placeholder);
    if locked {
        // The slug is the table's identity: an edit renames nothing, so the
        // field shows the current slug and refuses a change.
        row = row.disabled().with_status(
            StatusKind::Muted,
            "The slug is the table's name; add a new model to use another.",
        );
    }
    row
}

// ---------------------------------------------------------------------------
// Agent CLI configuration overlay
// ---------------------------------------------------------------------------

/// The agent-CLI configuration menu as the shared centred overlay: the same
/// scrim/sheet/Cancel/Save pattern as Add model, with pill text fields,
/// matching labels, hints, validation/error style and focus rings. Saving
/// returns to the same Models/Agent CLIs list.
pub fn render_harness_modal(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let Some(super::super::state::SettingsForm::Harness(form)) = settings.form.as_ref() else {
        return Empty::new().finish();
    };
    let title = format!("Configure {}", form.name);
    let close_dispatch = actions.dispatch.clone();
    let mut children: Vec<Box<dyn Element>> = vec![
        overlay_kit::modal_title(app, &title, move || {
            (close_dispatch.borrow_mut())(SettingsAction::RequestCloseHarness);
        }),
        overlay_kit::gap(10.0),
        overlay_kit::hint_line(
            app,
            "Override how this agent CLI launches. Empty fields fall back to the catalog.",
        ),
    ];
    if let Some(integration) = form.editing.as_deref().and_then(|id| {
        settings
            .integrations
            .iter()
            .find(|integration| integration.id.eq_ignore_ascii_case(id))
    }) {
        let mut summary = format!(
            "{} · {} · {} model(s)",
            integration.health.label(),
            integration.auth,
            integration.models.len()
        );
        if let Some(version) = integration.version.as_deref() {
            summary.push_str(&format!(" · {version}"));
        }
        if !integration.health.eq(&goble_core::integration::IntegrationHealth::Connected)
            && !integration.detail.trim().is_empty()
        {
            summary.push_str(&format!(" · {}", integration.detail));
        }
        children.push(overlay_kit::gap(8.0));
        children.push(overlay_kit::hint_line(app, &summary));
    }
    children.push(overlay_kit::gap(10.0));

    let command_id = super::super::state::HarnessFormField::Command.id();
    let command_value = settings.draft(command_id, &form.command).to_string();
    let command_focused = settings.focused_field.as_deref() == Some(command_id);
    let change_dispatch = actions.dispatch.clone();
    let focus_dispatch = actions.dispatch.clone();
    let submit_dispatch = actions.dispatch.clone();
    let command_field = goble_ui::elements::settings::SettingsTextField::new()
        .with_value(command_value)
        .with_placeholder("claude")
        .with_focused(command_focused)
        .with_pill()
        .with_on_change(move |value| {
            (change_dispatch.borrow_mut())(SettingsAction::HarnessFormText {
                field: super::super::state::HarnessFormField::Command,
                value,
            });
        })
        .with_on_focus_change(move |focused| {
            (focus_dispatch.borrow_mut())(SettingsAction::HarnessFormFocus(if focused {
                Some(super::super::state::HarnessFormField::Command)
            } else {
                None
            }));
        })
        .with_on_submit(move || {
            (submit_dispatch.borrow_mut())(SettingsAction::SaveHarnessForm);
        })
        .finish();
    children.push(overlay_kit::field_block(
        app,
        "Launch command",
        command_field,
        Some("Empty restores the catalog command.".to_string()),
        form.errors.get(command_id).cloned(),
    ));
    children.push(overlay_kit::gap(12.0));

    let args_id = super::super::state::HarnessFormField::Args.id();
    let args_value = settings.draft(args_id, &form.args).to_string();
    let args_focused = settings.focused_field.as_deref() == Some(args_id);
    let change_dispatch = actions.dispatch.clone();
    let focus_dispatch = actions.dispatch.clone();
    let submit_dispatch = actions.dispatch.clone();
    let args_field = goble_ui::elements::settings::SettingsTextField::new()
        .with_value(args_value)
        .with_placeholder("--acp")
        .with_focused(args_focused)
        .with_pill()
        .with_on_change(move |value| {
            (change_dispatch.borrow_mut())(SettingsAction::HarnessFormText {
                field: super::super::state::HarnessFormField::Args,
                value,
            });
        })
        .with_on_focus_change(move |focused| {
            (focus_dispatch.borrow_mut())(SettingsAction::HarnessFormFocus(if focused {
                Some(super::super::state::HarnessFormField::Args)
            } else {
                None
            }));
        })
        .with_on_submit(move || {
            (submit_dispatch.borrow_mut())(SettingsAction::SaveHarnessForm);
        })
        .finish();
    children.push(overlay_kit::field_block(
        app,
        "Arguments",
        args_field,
        Some("Space-separated arguments; empty uses the catalog arguments.".to_string()),
        form.errors.get(args_id).cloned(),
    ));
    children.push(overlay_kit::gap(12.0));

    let toggle_dispatch = actions.dispatch.clone();
    let enabled = form.enabled;
    let toggle = goble_ui::elements::settings::SettingsToggle::new(enabled)
        .with_on_change(move || {
            (toggle_dispatch.borrow_mut())(SettingsAction::HarnessFormEnabled(!enabled));
        })
        .finish();
    let toggle_labels = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(3.0)
        .with_child(overlay_kit::field_label(app, "Enabled"))
        .with_child(overlay_kit::hint_line(app, "Offer this CLI in the picker."))
        .finish();
    children.push(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(toggle_labels)
            .with_child(toggle)
            .finish(),
    );
    if let Some((kind, text)) = form.status.as_ref() {
        children.push(overlay_kit::gap(12.0));
        children.push(overlay_kit::status_line(app, *kind, text));
    }
    children.push(overlay_kit::gap(4.0));

    let body = overlay_kit::modal_body(children);
    let cancel_dispatch = actions.dispatch.clone();
    let cancel = overlay_kit::cancel_button("Cancel", move || {
        (cancel_dispatch.borrow_mut())(SettingsAction::RequestCloseHarness);
    });
    let save_dispatch = actions.dispatch.clone();
    let save = overlay_kit::primary_button(app, "Save", move || {
        (save_dispatch.borrow_mut())(SettingsAction::SaveHarnessForm);
    });
    let footer = overlay_kit::modal_footer(app, cancel, save);
    overlay_kit::modal_shell(
        app,
        body,
        footer,
        std::rc::Rc::clone(&settings.sheet_scroll),
    )
}

// ---------------------------------------------------------------------------
// Add/Edit model overlay
// ---------------------------------------------------------------------------

/// The Add/Edit model form as a centred modal. The fields are the same
/// `ModelForm` fields and draft ids the side sheet used; only the casing
/// changes (scrim + rounded card, Cancel / Add footer) so the Models list
/// behind it never shifts.
pub fn render_model_modal(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let Some(super::super::state::SettingsForm::Model(form)) = settings.form.as_ref() else {
        return goble_ui::elements::Empty::new().finish();
    };
    if form.confirm_discard {
        return render_discard_confirm(app, actions);
    }
    if form.fetch.as_ref().is_some_and(|fetch| fetch.picker_open) {
        return render_fetch_picker(app, settings, form, actions);
    }
    render_provider_form(app, settings, form, actions)
}

fn modal_title(
    app: &goble_ui::elements::AppContext,
    title: &str,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(
            Text::new(title.to_string())
                .with_font_size(18.0)
                .with_line_height(1.2)
                .with_weight(FontWeight::SemiBold)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            goble_ui::elements::IconButton::new(
                goble_ui::elements::Icon::new("x")
                    .with_size(13.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_size(goble_ui::geometry::vec2f(26.0, 26.0))
            .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::RequestCloseModel))
            .finish(),
        )
        .finish()
}

fn field_label(app: &goble_ui::elements::AppContext, label: &str) -> Box<dyn Element> {
    Text::new(label.to_string())
        .with_font_size(13.0)
        .with_weight(FontWeight::SemiBold)
        .with_color(app.theme.color(ColorToken::Text))
        .finish()
}

fn hint_line(app: &goble_ui::elements::AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(ColorToken::Muted))
        .finish()
}

/// The mode switch's own hint is a single line: the copy is clipped rather than
/// allowed to push the form down.
fn one_line_hint(app: &goble_ui::elements::AppContext, text: &str) -> Box<dyn Element> {
    // Wraps on a compact sheet instead of clipping the sentence; the body
    // scroll absorbs any extra line on a narrow window.
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(ColorToken::Muted))
        .finish()
}

fn error_line(app: &goble_ui::elements::AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_color(app.theme.color(ColorToken::Error))
        .finish()
}

fn model_field_block(
    app: &goble_ui::elements::AppContext,
    label: &str,
    field: Box<dyn Element>,
    hint: Option<String>,
    error: Option<String>,
) -> Box<dyn Element> {
    let mut column = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(6.0)
        .with_child(field_label(app, label))
        .with_child(field);
    if let Some(error) = error {
        column = column.with_child(error_line(app, &error));
    } else if let Some(hint) = hint {
        column = column.with_child(hint_line(app, &hint));
    }
    column.finish()
}

fn model_text_field(
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
    field: super::super::state::ModelFormField,
    value: &str,
    placeholder: &str,
    disabled: bool,
) -> Box<dyn Element> {
    let id = field.id();
    let focused = settings.focused_field.as_deref() == Some(id);
    let change_dispatch = actions.dispatch.clone();
    let focus_dispatch = actions.dispatch.clone();
    goble_ui::elements::settings::SettingsTextField::new()
        .with_value(value.to_string())
        .with_placeholder(placeholder.to_string())
        .with_focused(focused)
        .with_disabled(disabled)
        .with_on_change(move |value| {
            (change_dispatch.borrow_mut())(SettingsAction::ModelFormText { field, value });
        })
        .with_on_focus_change(move |focused| {
            (focus_dispatch.borrow_mut())(SettingsAction::ModelFormFocus(if focused {
                Some(field)
            } else {
                None
            }))
        })
        .finish()
}

fn row_text_field(
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
    index: usize,
    field: super::super::state::ModelRowField,
    value: &str,
    placeholder: &str,
    disabled: bool,
) -> Box<dyn Element> {
    let id = field.key(index);
    let focused = settings.focused_field.as_deref() == Some(id.as_str());
    let change_dispatch = actions.dispatch.clone();
    let focus_dispatch = actions.dispatch.clone();
    goble_ui::elements::settings::SettingsTextField::new()
        .with_value(value.to_string())
        .with_placeholder(placeholder.to_string())
        .with_focused(focused)
        .with_disabled(disabled)
        .with_on_change(move |value| {
            (change_dispatch.borrow_mut())(SettingsAction::ModelRowText {
                index,
                field,
                value,
            });
        })
        .with_on_focus_change(move |focused| {
            (focus_dispatch.borrow_mut())(SettingsAction::FocusField(if focused {
                Some(field.key(index))
            } else {
                None
            }))
        })
        .finish()
}

fn model_secret_field(
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
    value: &str,
    disabled: bool,
) -> Box<dyn Element> {
    let id = super::super::state::ModelFormField::ApiKey.id();
    let focused = settings.focused_field.as_deref() == Some(id);
    let dispatch = actions.dispatch.clone();
    let focus_dispatch = actions.dispatch.clone();
    goble_ui::elements::settings::SettingsTextField::new()
        .with_value(value.to_string())
        .write_only()
        .with_placeholder("Enter your API key")
        .with_focused(focused)
        .with_disabled(disabled)
        .with_on_change(move |value| {
            (dispatch.borrow_mut())(SettingsAction::ModelFormText {
                field: super::super::state::ModelFormField::ApiKey,
                value,
            });
        })
        .with_on_focus_change(move |focused| {
            (focus_dispatch.borrow_mut())(SettingsAction::ModelFormFocus(if focused {
                Some(super::super::state::ModelFormField::ApiKey)
            } else {
                None
            }))
        })
        .finish()
}

fn model_toggle_row(
    app: &goble_ui::elements::AppContext,
    actions: &super::super::state::SettingsActions,
    label: &str,
    hint: &str,
    field: super::super::state::ModelFormToggle,
    value: bool,
    disabled: bool,
) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    let toggle = goble_ui::elements::settings::SettingsToggle::new(value)
        .with_disabled(disabled)
        .with_on_change(move || {
            (dispatch.borrow_mut())(SettingsAction::ModelFormToggle {
                field,
                value: !value,
            });
        })
        .finish();
    let labels = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(3.0)
        .with_child(
            Text::new(label.to_string())
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            Text::new(hint.to_string())
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(labels)
        .with_child(toggle)
        .finish()
}

fn render_provider_form(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    form: &super::super::state::ModelForm,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    use super::super::state::{
        ModelAddMode, ModelFormField, ModelFormToggle, ModelProtocol, INSTALLED_PROVIDERS,
    };

    let editing = form.editing.is_some();
    let title = if editing {
        let name = if form.display_name.trim().is_empty() {
            form.provider_route()
        } else {
            form.display_name.clone()
        };
        format!("Edit model provider · {name}")
    } else {
        "Add model provider".to_string()
    };
    let busy = form.busy;
    let mut children: Vec<Box<dyn Element>> = vec![
        modal_title(app, &title, actions),
        gap(10.0),
        hint_line(app, "Connect a provider and choose the models it offers."),
        gap(18.0),
    ];
    // The mode switch. Each mode's own draft is kept in app state, so a switch
    // never discards the other form. It locks while a save or discovery runs.
    let catalog_block = form.mode_disabled_reason(ModelAddMode::Catalog);
    let custom_block = form.mode_disabled_reason(ModelAddMode::Custom);
    let mode_dispatch = actions.dispatch.clone();
    let mode_switch = goble_ui::elements::settings::SettingsSegmented::new([
        "Third-party model provider",
        "Custom model API",
    ])
    .with_selected(form.mode.index())
    .with_disabled(busy)
    .with_disabled_options([
        busy || catalog_block.is_some(),
        busy || custom_block.is_some(),
    ])
    .with_fill_width(true)
    .with_on_change(move |index| {
        (mode_dispatch.borrow_mut())(SettingsAction::ModelSetMode(index));
    })
    .finish();
    children.push(mode_switch);
    children.push(gap(8.0));
    children.push(one_line_hint(
        app,
        match form.mode {
            ModelAddMode::Catalog => "Pick an installed provider and enter its API key.",
            ModelAddMode::Custom => {
                "Connect any OpenAI-, Anthropic- or Gemini-compatible endpoint by its base URL."
            }
        },
    ));
    if let Some(reason) = match form.mode {
        ModelAddMode::Catalog => custom_block,
        ModelAddMode::Custom => catalog_block,
    } {
        children.push(gap(4.0));
        children.push(hint_line(
            app,
            &format!("The other mode is unavailable: {reason}"),
        ));
    }
    children.push(gap(18.0));

    // Which provider this is.
    match form.mode {
        ModelAddMode::Catalog => {
            let labels: Vec<String> = INSTALLED_PROVIDERS
                .iter()
                .map(|provider| provider.label.to_string())
                .collect();
            let selected = INSTALLED_PROVIDERS
                .iter()
                .position(|provider| provider.id == form.catalog_provider)
                .unwrap_or(0);
            let dispatch = actions.dispatch.clone();
            let select = goble_ui::elements::settings::SettingsSelect::new(labels)
                .with_selected(selected)
                .with_disabled(busy || editing)
                .with_fill_width(true)
                .with_on_change(move |index| {
                    if let Some(provider) = INSTALLED_PROVIDERS.get(index) {
                        (dispatch.borrow_mut())(SettingsAction::ModelSetCatalogProvider(
                            provider.id.to_string(),
                        ));
                    }
                })
                .finish();
            children.push(model_field_block(
                app,
                "Provider",
                select,
                Some("The installed catalog this provider comes from.".to_string()),
                None,
            ));
        }
        ModelAddMode::Custom => {
            let error = form.errors.get("provider_id").cloned();
            children.push(model_field_block(
                app,
                "Provider ID",
                model_text_field(
                    settings,
                    actions,
                    ModelFormField::ProviderId,
                    &form.provider_id,
                    "acme-gateway",
                    busy || editing,
                ),
                Some(
                    "Lowercase identifier, starting with a letter, that uniquely names this provider."
                        .to_string(),
                ),
                error,
            ));
        }
    }
    // Custom display name, endpoint and protocol.
    if form.mode == ModelAddMode::Custom {
        children.push(gap(14.0));
        children.push(model_field_block(
            app,
            "Display name",
            model_text_field(
                settings,
                actions,
                ModelFormField::DisplayName,
                &form.display_name,
                "Acme Gateway",
                busy,
            ),
            None,
            None,
        ));
    }
    children.push(gap(14.0));
    let base_error = form.errors.get("base_url").cloned();
    let base_placeholder = if form.mode == ModelAddMode::Custom {
        form.protocol().placeholder()
    } else {
        "https://api.openai.com/v1"
    };
    children.push(model_field_block(
        app,
        "Base URL",
        model_text_field(
            settings,
            actions,
            ModelFormField::BaseUrl,
            &form.base_url,
            base_placeholder,
            busy,
        ),
        Some("HTTP or HTTPS, including localhost, IP literals and custom ports.".to_string()),
        base_error,
    ));
    children.push(gap(14.0));
    if form.mode == ModelAddMode::Custom {
        let selected = form.protocol().index();
        let dispatch = actions.dispatch.clone();
        let select = goble_ui::elements::settings::SettingsSelect::new(
            ModelProtocol::ALL
                .iter()
                .map(|protocol| protocol.label().to_string()),
        )
        .with_selected(selected)
        .with_disabled(busy)
        .with_fill_width(true)
        .with_on_change(move |index| {
            (dispatch.borrow_mut())(SettingsAction::ModelSetProtocol(index));
        })
        .finish();
        children.push(model_field_block(
            app,
            "API protocol",
            select,
            Some("The wire format this endpoint speaks.".to_string()),
            None,
        ));
        children.push(gap(14.0));
    }

    // The API key, with the saved/env fallback line underneath.
    let key_error = form.errors.get("api_key").cloned();
    let configured = form.editing.is_some() && !form.remove_key;
    let key_hint = form.key_hint();
    let key_block = model_field_block(
        app,
        "API key",
        model_secret_field(settings, actions, &form.api_key, busy),
        key_hint,
        key_error,
    );
    children.push(key_block);
    if form.editing.is_some() {
        children.push(gap(8.0));
        children.push(model_toggle_row(
            app,
            actions,
            "Remove saved API key",
            "The key is kept unless this is checked.",
            ModelFormToggle::RemoveKey,
            form.remove_key,
            busy,
        ));
    }
    if configured {
        children.push(gap(6.0));
        children.push(hint_line(app, "A saved API key is configured."));
    }

    // The provider's model list.
    children.push(gap(22.0));
    children.push(render_model_rows(app, settings, form, actions));
    // Discovery.
    children.push(gap(12.0));
    let blocker = form.discovery_blocker();
    let fetch_dispatch = actions.dispatch.clone();
    let fetch_label = if busy {
        "Asking the provider…"
    } else {
        "Fetch available models"
    };
    let fetch = goble_ui::elements::settings::SettingsButton::new(fetch_label)
        .with_height(32.0)
        .with_disabled(busy || blocker.is_some())
        .with_on_click(move || {
            (fetch_dispatch.borrow_mut())(SettingsAction::ModelFetchModels);
        })
        .finish();
    children.push(fetch);
    if let Some(reason) = blocker {
        children.push(gap(4.0));
        children.push(hint_line(app, &reason));
    }
    // Form-level status.
    if let Some((kind, text)) = form.status.as_ref() {
        children.push(gap(10.0));
        let token = match kind {
            StatusKind::Success => ColorToken::Success,
            StatusKind::Error => ColorToken::Error,
            StatusKind::Warning => ColorToken::Warning,
            _ => ColorToken::Muted,
        };
        children.push(
            Text::new(text.clone())
                .with_font_size(12.0)
                .with_line_height(1.4)
                .with_color(app.theme.color(token))
                .finish(),
        );
    }
    children.push(gap(18.0));
    // The options below the rows belong to the provider as a whole.
    children.push(model_toggle_row(
        app,
        actions,
        "Make default",
        "New sessions start on this provider's first model.",
        ModelFormToggle::SetDefault,
        form.set_default,
        busy,
    ));
    children.push(gap(8.0));
    children.push(model_toggle_row(
        app,
        actions,
        "Hidden",
        "Keep these entries out of the model picker.",
        ModelFormToggle::Hidden,
        form.hidden,
        busy,
    ));

    // Content keeps its own 24 pt inset inside the scroll child, so the
    // scrollbar itself can run flush against the overlay casing instead of
    // being pushed in by the panel's padding.
    let body = Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_children(children)
            .finish(),
    )
    .with_padding(EdgeInsets::uniform(24.0))
    .finish();
    let footer = Container::new(model_footer(app, actions, editing, busy))
        .with_padding(EdgeInsets::new(24.0, 0.0, 24.0, 24.0))
        .finish();
    overlay_kit::modal_shell(
        app,
        body,
        footer,
        std::rc::Rc::clone(&settings.sheet_scroll),
    )
}

fn render_model_rows(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    form: &super::super::state::ModelForm,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    use super::super::state::ModelRowField;
    let busy = form.busy;
    let mut children: Vec<Box<dyn Element>> = Vec::new();
    children.push(
        Container::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_child(field_label(app, "Models"))
                .with_child(
                    Text::new(if form.models.len() == 1 {
                        "1 model".to_string()
                    } else {
                        format!("{} models", form.models.len())
                    })
                    .with_font_size(12.0)
                    .with_color(app.theme.color(ColorToken::Muted))
                    .finish(),
                )
                .finish(),
        )
        .with_padding(EdgeInsets::new(0.0, 0.0, 12.0, 0.0))
        .finish(),
    );
    children.push(gap(8.0));
    children.push(hint_line(
        app,
        "One row per model; IDs must be unique. The picker lists them in this order.",
    ));
    children.push(gap(10.0));
    for (index, row) in form.models.iter().enumerate() {
        let mut top = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Text::new(format!("Model {}", index + 1))
                    .with_font_size(12.0)
                    .with_weight(FontWeight::Medium)
                    .with_color(app.theme.color(ColorToken::Muted))
                    .finish(),
            );
        let dispatch = actions.dispatch.clone();
        top = top.with_child(
            goble_ui::elements::IconButton::new(
                goble_ui::elements::Icon::new("trash-02")
                    .with_size(13.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_size(goble_ui::geometry::vec2f(26.0, 26.0))
            .with_disabled(busy)
            .with_on_click(move || {
                (dispatch.borrow_mut())(SettingsAction::ModelRowDelete(index));
            })
            .finish(),
        );
        let id_error = form.errors.get(&ModelRowField::Id.key(index)).cloned();
        let context_error = form
            .errors
            .get(&ModelRowField::ContextWindow.key(index))
            .cloned();
        let max_error = form
            .errors
            .get(&ModelRowField::MaxOutputTokens.key(index))
            .cloned();
        let id_block = model_field_block(
            app,
            "Model ID",
            row_text_field(
                settings,
                actions,
                index,
                ModelRowField::Id,
                &row.id,
                "gpt-4o",
                busy,
            ),
            None,
            id_error,
        );
        let name_block = model_field_block(
            app,
            "Display name",
            row_text_field(
                settings,
                actions,
                index,
                ModelRowField::Name,
                &row.name,
                "Uses the model ID when empty",
                busy,
            ),
            None,
            None,
        );
        let context_block = model_field_block(
            app,
            "Context window",
            row_text_field(
                settings,
                actions,
                index,
                ModelRowField::ContextWindow,
                &row.context_window,
                "Uses the provider default",
                busy,
            ),
            None,
            context_error,
        );
        let max_block = model_field_block(
            app,
            "Max output tokens",
            row_text_field(
                settings,
                actions,
                index,
                ModelRowField::MaxOutputTokens,
                &row.max_output_tokens,
                "Uses the provider default",
                busy,
            ),
            None,
            max_error,
        );
        let mut inputs = Flex::row()
            .with_spacing(16.0)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Text::new("Input types")
                    .with_font_size(12.0)
                    .with_weight(FontWeight::Medium)
                    .with_color(app.theme.color(ColorToken::Text))
                    .finish(),
            );
        for (input, label) in [("text", "Text"), ("image", "Image")] {
            let dispatch = actions.dispatch.clone();
            let checked = row.has_input(input);
            inputs = inputs.with_child(
                Checkbox::new()
                    .with_checked(checked)
                    .with_disabled(busy)
                    .with_box_size(goble_ui::geometry::vec2f(15.0, 15.0))
                    .with_label(
                        Text::new(label)
                            .with_font_size(12.0)
                            .with_color(app.theme.color(ColorToken::Text))
                            .finish(),
                    )
                    .with_on_change(move |value| {
                        (dispatch.borrow_mut())(SettingsAction::ModelRowInput {
                            index,
                            input: input.to_string(),
                            value,
                        });
                    })
                    .finish(),
            );
        }
        let row_body = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(10.0)
            .with_child(top.finish())
            .with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_spacing(12.0)
                    .with_cross_axis_alignment(CrossAxisAlignment::Start)
                    .with_child(Expanded::new(id_block).finish())
                    .with_child(Expanded::new(name_block).finish())
                    .finish(),
            )
            .with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_spacing(12.0)
                    .with_cross_axis_alignment(CrossAxisAlignment::Start)
                    .with_child(Expanded::new(context_block).finish())
                    .with_child(Expanded::new(max_block).finish())
                    .finish(),
            )
            .with_child(inputs.finish())
            .finish();
        children.push(
            Container::new(row_body)
                .with_padding(EdgeInsets::uniform(12.0))
                .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
                .with_border(
                    Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)),
                )
                .with_corner_radius(10.0)
                .finish(),
        );
        children.push(gap(10.0));
    }
    if form.models.is_empty() {
        children.push(hint_line(
            app,
            "No models yet. Add one by hand or fetch the provider's list.",
        ));
    }
    if let Some(error) = form.errors.get("models") {
        children.push(gap(4.0));
        children.push(error_line(app, error));
    }
    let dispatch = actions.dispatch.clone();
    let add = goble_ui::elements::settings::SettingsButton::new("Add model")
        .with_icon("plus")
        .with_height(30.0)
        .with_disabled(busy)
        .with_on_click(move || {
            (dispatch.borrow_mut())(SettingsAction::ModelRowAdd);
        })
        .finish();
    children.push(add);
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

fn render_fetch_picker(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    form: &super::super::state::ModelForm,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    use super::super::state::ModelFormField;
    let Some(fetch) = form.fetch.as_ref() else {
        return goble_ui::elements::Empty::new().finish();
    };
    let mut children: Vec<Box<dyn Element>> = vec![
        modal_title(app, "Choose models", actions),
        gap(8.0),
        hint_line(
            app,
            "These are the models this provider has available. Checked models make up the list.",
        ),
        gap(14.0),
    ];
    let search_dispatch = actions.dispatch.clone();
    let search = goble_ui::elements::SearchInput::new()
        .with_value(fetch.search.clone())
        .with_placeholder("Search models")
        .with_on_change(move |value| {
            (search_dispatch.borrow_mut())(SettingsAction::ModelFetchSearch(value));
        })
        .finish();
    children.push(search);
    let visible = fetch.visible();
    let all_visible_picked = !visible.is_empty()
        && visible
            .iter()
            .all(|candidate| fetch.picked.contains(&candidate.id));
    let toggle_dispatch = actions.dispatch.clone();
    let toggle = goble_ui::elements::settings::SettingsButton::new(if all_visible_picked {
        "Deselect all"
    } else {
        "Select all"
    })
    .with_height(28.0)
    .with_disabled(visible.is_empty())
    .with_on_click(move || {
        (toggle_dispatch.borrow_mut())(if all_visible_picked {
            SettingsAction::ModelFetchDeselectAll
        } else {
            SettingsAction::ModelFetchSelectAll
        });
    })
    .finish();
    children.push(gap(8.0));
    children.push(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Text::new(format!(
                    "{} model(s) · {} selected",
                    fetch.candidates.len(),
                    fetch.picked.len()
                ))
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
            )
            .with_child(toggle)
            .finish(),
    );
    children.push(gap(8.0));
    let mut list = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0);
    if visible.is_empty() {
        list = list.with_child(hint_line(app, "No matching models."));
    } else {
        for candidate in &visible {
            let dispatch = actions.dispatch.clone();
            let id = candidate.id.clone();
            let checked = fetch.picked.contains(&id);
            let label = Text::new(candidate.id.clone())
                .with_font_size(12.0)
                .with_font_family(FontFamily::Mono)
                .with_color(app.theme.color(ColorToken::Text))
                .finish();
            list = list.with_child(
                Container::new(
                    Checkbox::new()
                        .with_checked(checked)
                        .with_box_size(goble_ui::geometry::vec2f(16.0, 16.0))
                        .with_label(label)
                        .with_on_change(move |_| {
                            (dispatch.borrow_mut())(SettingsAction::ModelFetchToggle(id.clone()));
                        })
                        .finish(),
                )
                .with_padding(EdgeInsets::new(8.0, 6.0, 8.0, 6.0))
                .with_corner_radius(6.0)
                .finish(),
            );
        }
    }
    let list = Scrollable::new(list.finish(), Axis::Vertical)
        .with_state(std::rc::Rc::clone(&settings.sheet_scroll))
        .with_scrollbar(true)
        .finish();
    children.push(ConstrainedBox::new(list).with_max_height(320.0).finish());
    let configured = !form.models.is_empty();
    let kept = form
        .models
        .iter()
        .filter(|row| {
            let id = row.id.trim();
            id.is_empty()
                || !fetch.candidates.iter().any(|candidate| candidate.id == id)
                || fetch.picked.contains(id)
        })
        .count();
    let added = fetch
        .candidates
        .iter()
        .filter(|candidate| {
            fetch.picked.contains(&candidate.id)
                && !form.models.iter().any(|row| row.id.trim() == candidate.id)
        })
        .count();
    let empties = configured && kept == 0 && added == 0;
    if empties {
        children.push(gap(6.0));
        children.push(error_line(app, "Keep at least one model checked."));
    }
    let cancel_dispatch = actions.dispatch.clone();
    let cancel = goble_ui::elements::settings::SettingsButton::new("Cancel")
        .with_height(32.0)
        .with_on_click(move || {
            (cancel_dispatch.borrow_mut())(SettingsAction::ModelFetchClose);
        })
        .finish();
    let apply_dispatch = actions.dispatch.clone();
    let apply = goble_ui::elements::settings::SettingsButton::new("Update list")
        .primary()
        .with_height(32.0)
        .with_disabled(empties)
        .with_on_click(move || {
            (apply_dispatch.borrow_mut())(SettingsAction::ModelFetchApply);
        })
        .finish();
    let _ = ModelFormField::ApiKey;
    let body = overlay_kit::modal_body(children);
    let footer = overlay_kit::modal_footer(app, cancel, apply);
    overlay_kit::modal_shell(
        app,
        body,
        footer,
        std::rc::Rc::clone(&settings.sheet_scroll),
    )
}

fn model_footer(
    app: &goble_ui::elements::AppContext,
    actions: &super::super::state::SettingsActions,
    editing: bool,
    busy: bool,
) -> Box<dyn Element> {
    let cancel_dispatch = actions.dispatch.clone();
    let save_dispatch = actions.dispatch.clone();
    let cancel = goble_ui::elements::settings::SettingsButton::new("Cancel")
        .with_height(32.0)
        .with_on_click(move || (cancel_dispatch.borrow_mut())(SettingsAction::RequestCloseModel))
        .finish();
    let save = goble_ui::elements::settings::SettingsButton::new(if editing {
        "Save changes"
    } else {
        "Create provider"
    })
    .primary()
    .with_height(32.0)
    .with_fill(app.theme.color(ColorToken::Accent))
    .with_ink(goble_ui::color::ColorU::new(0xff, 0xff, 0xff, 0xff))
    .with_disabled(busy)
    .with_on_click(move || (save_dispatch.borrow_mut())(SettingsAction::SaveModelForm))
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

fn render_discard_confirm(
    app: &goble_ui::elements::AppContext,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let keep_dispatch = actions.dispatch.clone();
    let discard_dispatch = actions.dispatch.clone();
    let keep = goble_ui::elements::settings::SettingsButton::new("Keep editing")
        .with_height(32.0)
        .with_on_click(move || (keep_dispatch.borrow_mut())(SettingsAction::RequestCloseModel))
        .finish();
    let discard = goble_ui::elements::settings::SettingsButton::new("Discard")
        .primary()
        .with_height(32.0)
        .with_fill(goble_ui::color::ColorU::new(0xde, 0x55, 0x55, 0xff))
        .with_ink(goble_ui::color::ColorU::new(0xff, 0xff, 0xff, 0xff))
        .with_on_click(move || (discard_dispatch.borrow_mut())(SettingsAction::CancelForm))
        .finish();
    Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(
                Text::new("Discard changes?")
                    .with_font_size(18.0)
                    .with_weight(FontWeight::SemiBold)
                    .with_color(app.theme.color(ColorToken::Text))
                    .finish(),
            )
            .with_child(gap(16.0))
            .with_child(
                Text::new("Your edits to this model have not been saved.")
                    .with_font_size(14.0)
                    .with_line_height(1.45)
                    .with_color(app.theme.color(ColorToken::Muted))
                    .finish(),
            )
            .with_child(gap(24.0))
            .with_child(
                Flex::row()
                    .with_main_axis_size(goble_ui::elements::MainAxisSize::Max)
                    .with_main_axis_alignment(MainAxisAlignment::End)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(10.0)
                    .with_child(keep)
                    .with_child(discard)
                    .finish(),
            )
            .finish(),
    )
    .with_padding(goble_ui::elements::EdgeInsets::uniform(24.0))
    .with_background(goble_ui::elements::Fill::Solid(
        app.theme.color(ColorToken::Surface),
    ))
    .with_border(
        goble_ui::elements::Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)),
    )
    .with_corner_radius(16.0)
    .finish()
}
