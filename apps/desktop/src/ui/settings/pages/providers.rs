//! Settings → Providers: the provider accounts this build can really reach.
//!
//! Three layers, all file-backed:
//!
//! - **Models** — the `[model.<slug>]` tables and the `[models] default` pick;
//! - **Accounts** — one row per configured provider (the API-key/base-URL
//!   account) plus the local agent CLIs the service detects on `PATH`. The
//!   subscription sign-ins and the ACP registry stay visible, disabled and
//!   honest ("not available in this build");
//! - **Agent CLIs** — one foldable group per catalog harness, with its real
//!   detection status, launch command and the `[harness.<id>]` override form.
//!
//! The Add/Edit forms are side sheets (`state.form`); see `pages::form_section`.
//! Every write goes through the same revision-fenced document editor.

use goble_core::config::{ConfigFile, HarnessView, ModelView};
use goble_core::harness::HarnessStatus;

use goble_ui::elements::{
    provider_icon, Axis, Border, Checkbox, ConstrainedBox, Container, CrossAxisAlignment,
    Divider, EdgeInsets, Element, Expanded, Fill, Flex, MainAxisAlignment, MainAxisSize,
    Scrollable, Text,
};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;
use goble_ui::theme::FontFamily;

use super::super::fields;
use super::super::model::{ActionModel, PageBody, PageModel, RowModel, SectionModel};
use super::super::state::{HarnessForm, SettingsAction, SettingsUiState, StatusKind};
use super::environment::{
    action_button, action_row_with_icon, card, empty_card, gap, icon_button, muted_line,
    section_header,
};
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

    // [model.*] — one row per configured model.
    let mut model_rows: Vec<RowModel> = Vec::new();
    for model in models {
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
    sections.push(
        SectionModel::new("models", "Models")
            .with_description("One config table per provider.")
            .with_header_action(add_action("Add model", SettingsAction::NewModel))
            .with_rows(model_rows),
    );

    sections.push(accounts_section(state));
    // The agent CLIs are a stack of folds: one heading per CLI, its rows only
    // while the fold is open (the open state lives in `settings.folds`).
    sections.push(
        SectionModel::new("harnesses", "Integrations")
            .with_description("Catalogued agent CLIs and their overrides."),
    );
    sections.extend(agent_cli_folds(state));

    sections.push(
        SectionModel::new("files", "This file").with_row(super::open_file_row(
            ConfigFile::Config,
            "config.toml",
            &state.file_line(),
        )),
    );
    PageModel::new(sections).with_body(PageBody::Models)
}

/// The Models list, drawn with the Environment page's own list primitives:
/// the same heading row with the count badge and blue action, the same muted
/// explanation line and the same one-casing card with hover rows and trailing
/// icon actions. The generic `PageModel` still owns the keyboard order.
pub fn render_models_section(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let models = settings.models();
    let action = action_button(app, "+ Add model", SettingsAction::NewModel, actions);
    let mut children: Vec<Box<dyn Element>> = vec![
        section_header(app, "Models", models.len(), action),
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
        for (index, model) in models.iter().enumerate() {
            if index > 0 {
                rows.push(Divider::horizontal().finish());
            }
            rows.push(model_row_env(app, settings, model, actions));
        }
        children.push(super::environment::full_width(card(app, rows)));
    }
    children.push(gap(36.0));
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish()
}

fn model_row_env(
    app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    model: &ModelView,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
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
    if let Some((_, text)) = settings.test_results.get(&format!("model.{}", model.slug)) {
        detail.push_str(" · ");
        detail.push_str(text);
    }
    let mut buttons: Vec<Box<dyn Element>> = Vec::new();
    let dispatch = actions.dispatch.clone();
    let slug = model.slug.clone();
    buttons.push(icon_button(app, "plug", move || {
        (dispatch.borrow_mut())(SettingsAction::TestModel(slug.clone()))
    }));
    let dispatch = actions.dispatch.clone();
    let slug = model.slug.clone();
    buttons.push(icon_button(app, "edit", move || {
        (dispatch.borrow_mut())(SettingsAction::EditModel(slug.clone()))
    }));
    if !model.is_default {
        let dispatch = actions.dispatch.clone();
        let slug = model.slug.clone();
        buttons.push(icon_button(app, "check", move || {
            (dispatch.borrow_mut())(SettingsAction::SetDefaultModel(slug.clone()))
        }));
    }
    let dispatch = actions.dispatch.clone();
    let slug = model.slug.clone();
    buttons.push(icon_button(app, "trash-02", move || {
        (dispatch.borrow_mut())(SettingsAction::DeleteModel(slug.clone()))
    }));
    action_row_with_icon(
        app,
        Some(provider_icon(&model_provider_key(model))),
        &model.name.clone().unwrap_or_else(|| model.slug.clone()),
        &detail,
        buttons,
    )
}

/// The provider/harness key a `[model.<slug>]` table belongs to: its explicit
/// `provider` when set, otherwise the endpoint host, otherwise the slug.
fn model_provider_key(model: &ModelView) -> String {
    if let Some(provider) = model
        .provider
        .as_deref()
        .map(str::trim)
        .filter(|provider| !provider.is_empty())
    {
        return provider.to_string();
    }
    let base = model.base_url.as_deref().unwrap_or_default().to_ascii_lowercase();
    let provider = if base.contains("anthropic") {
        "anthropic"
    } else if base.contains("deepseek") {
        "deepseek"
    } else if base.contains("x.ai") {
        "xai"
    } else if base.contains("googleapis") || base.contains("generativelanguage") {
        "google"
    } else if base.contains("openrouter") {
        "openrouter"
    } else if base.contains("11434") || base.contains("ollama") {
        "ollama"
    } else if base.contains("openai") {
        "openai"
    } else if base.contains("moonshot") || base.contains("kimi") {
        "kimi"
    } else if base.contains("mistral") {
        "mistral"
    } else {
        return model.slug.clone();
    };
    provider.to_string()
}

// ---------------------------------------------------------------------------
// Accounts
// ---------------------------------------------------------------------------

/// The connected accounts: a provider account per `[model.*]` table (the API
/// key / base URL route this build has) and a detection row per local agent
/// CLI. Subscription sign-ins are the honest disabled rows at the bottom.
fn accounts_section(state: &SettingsUiState) -> SectionModel {
    let mut section = SectionModel::new("accounts", "Accounts")
        .with_description("Providers and local agent CLIs.");
    let models = state.models();
    if models.is_empty() {
        section = section.with_row(
            RowModel::new(
                "account.none",
                "No provider accounts",
                "Add a provider table below.",
            )
            .with_status(StatusKind::Muted, "Nothing connected yet."),
        );
    }
    for model in models {
        section = section.with_row(account_row(state, model));
    }

    if state.harnesses.is_empty() {
        section = section.with_row(
            RowModel::new(
                "account.harnesses",
                "Local agent CLIs",
                "Scan PATH to find local CLIs.",
            )
            .buttons(vec![ActionModel::new(
                "Scan PATH",
                SettingsAction::RefreshHarnesses,
            )
            .with_icon("refresh")])
            .with_status(
                StatusKind::Muted,
                "Scan PATH to list the harnesses this machine has installed.",
            ),
        );
    } else {
        // The connected local CLIs are the ones this machine can actually run:
        // installed on PATH, or given a configured override. The rest of the
        // catalog is one honest summary row rather than thirty-nine rows of
        // "not found".
        let connected: Vec<&HarnessStatus> = state
            .harnesses
            .iter()
            .filter(|harness| harness.installed || harness.configured)
            .collect();
        for harness in &connected {
            section = section.with_row(account_harness_row(state, harness));
        }
        let missing = state.harnesses.len().saturating_sub(connected.len());
        if connected.is_empty() {
            section = section.with_row(
                RowModel::new(
                    "account.harnesses.none",
                    "No local agent CLIs detected",
                    "None of the catalog's CLIs were found.",
                )
                .buttons(vec![ActionModel::new(
                    "Scan PATH",
                    SettingsAction::RefreshHarnesses,
                )
                .with_icon("refresh")])
                .with_status(
                    StatusKind::Warning,
                    "No harness installed. Install one or point [harness] command at it.",
                ),
            );
        } else if missing > 0 {
            section = section.with_row(
                RowModel::new(
                    "account.harnesses.missing",
                    format!("{missing} more agent CLIs"),
                    "Not installed or configured yet.",
                )
                .read_only(format!("{missing} not detected")),
            );
        }
    }

    // What this build cannot do: the hosted accounts.
    section = section
        .with_row(super::unavailable_row(
            "oauth-codex",
            "Sign in with Codex",
            "Use a ChatGPT subscription instead.",
            "no OAuth sign-in",
        ))
        .with_row(super::unavailable_row(
            "oauth-claude",
            "Sign in with Claude",
            "Use a Claude subscription instead.",
            "no OAuth sign-in",
        ))
        .with_row(super::unavailable_row(
            "oauth-copilot",
            "Sign in with GitHub Copilot",
            "Use a Copilot subscription instead.",
            "no OAuth sign-in",
        ))
        .with_row(super::unavailable_row(
            "acp-registry",
            "Browse the ACP provider registry",
            "Download an agent CLI here.",
            "no provider download or ACP registry",
        ));
    section
}

fn account_row(state: &SettingsUiState, model: &ModelView) -> RowModel {
    let mut hint = format!(
        "{} · {}",
        model.model_id,
        model
            .base_url
            .as_deref()
            .unwrap_or("provider default endpoint")
    );
    if model.is_default {
        hint.push_str(" · default");
    }
    let (kind, status) = match model.api_key_source {
        goble_core::config::ApiKeySource::Inline => (
            StatusKind::Success,
            "Connected · API key stored in config.toml".to_string(),
        ),
        goble_core::config::ApiKeySource::Env => (
            StatusKind::Info,
            format!(
                "Connected · API key from environment: {}",
                model.api_key_env.clone().unwrap_or_default()
            ),
        ),
        goble_core::config::ApiKeySource::Missing => (
            StatusKind::Warning,
            "Not connected · no API key configured (Edit to add one)".to_string(),
        ),
    };
    let mut buttons = vec![
        ActionModel::new("Test", SettingsAction::TestModel(model.slug.clone())).with_icon("plug"),
        ActionModel::new("Edit", SettingsAction::EditModel(model.slug.clone())).with_icon("edit"),
    ];
    if !model.is_default {
        buttons.push(
            ActionModel::new(
                "Make default",
                SettingsAction::SetDefaultModel(model.slug.clone()),
            )
            .with_icon("check"),
        );
    }
    buttons.push(
        ActionModel::new("Delete", SettingsAction::DeleteModel(model.slug.clone()))
            .with_icon("trash-02")
            .destructive(),
    );
    let mut row = RowModel::new(
        format!("account.model.{}", model.slug),
        model.name.clone().unwrap_or_else(|| model.slug.clone()),
        hint,
    )
    .buttons(buttons)
    .with_leading_icon(provider_icon(&model_provider_key(model)))
    .with_status(kind, status);
    if let Some((kind, text)) = state
        .test_results
        .get(&format!("account.model.{}", model.slug))
        .or_else(|| state.test_results.get(&format!("model.{}", model.slug)))
    {
        row = row.with_status(*kind, text.clone());
    }
    row.with_swatch(model_colour(model))
}

/// A provider row's chip: the key state, in the status palette (green when a
/// key is configured, amber when it is missing). Painted as a 14px swatch so
/// the Accounts list scans like T3's provider instance cards.
fn model_colour(model: &ModelView) -> goble_ui::color::ColorU {
    let scheme = goble_ui::theme::ThemePreset::GobleNight.colors();
    match model.api_key_source {
        goble_core::config::ApiKeySource::Inline => scheme.success,
        goble_core::config::ApiKeySource::Env => scheme.focus,
        goble_core::config::ApiKeySource::Missing => scheme.warning,
    }
}

fn account_harness_row(state: &SettingsUiState, harness: &HarnessStatus) -> RowModel {
    let (button, want) = if harness.enabled {
        ("Disable", false)
    } else {
        ("Enable", true)
    };
    let buttons = vec![
        ActionModel::new("Test", SettingsAction::TestHarness(harness.id.clone())).with_icon("plug"),
        ActionModel::new("Configure", SettingsAction::EditHarness(harness.id.clone()))
            .with_icon("edit"),
        ActionModel::new(
            button,
            SettingsAction::SetToggle {
                path: format!("harness.{}.enabled", harness.id),
                value: want,
            },
        ),
    ];
    let mut row = RowModel::new(
        format!("account.harness.{}", harness.id),
        harness.name.clone(),
        harness_command(harness),
    )
    .buttons(buttons)
    .with_status(harness_status_kind(harness), harness_status_line(harness));
    if let Some((kind, text)) = state.test_results.get(&format!("harness.{}", harness.id)) {
        row = row.with_status(*kind, text.clone());
    }
    let scheme = goble_ui::theme::ThemePreset::GobleNight.colors();
    let colour = if !harness.enabled {
        scheme.muted
    } else if harness.installed {
        scheme.success
    } else {
        scheme.warning
    };
    row.with_swatch(colour)
}

fn harness_status_kind(harness: &HarnessStatus) -> StatusKind {
    if !harness.enabled {
        StatusKind::Muted
    } else if let Some(error) = harness.error.as_ref() {
        if !error.is_empty() {
            StatusKind::Error
        } else if harness.installed {
            StatusKind::Success
        } else {
            StatusKind::Warning
        }
    } else if harness.installed {
        StatusKind::Success
    } else {
        StatusKind::Warning
    }
}

fn harness_status_line(harness: &HarnessStatus) -> String {
    if !harness.enabled {
        return "Disabled · [harness] enabled = false".to_string();
    }
    if let Some(error) = harness.error.as_ref() {
        if !error.is_empty() {
            return error.clone();
        }
    }
    if harness.installed {
        match harness.path.as_deref() {
            Some(path) if !path.is_empty() => format!("Installed · {path}"),
            _ => "Installed on PATH".to_string(),
        }
    } else {
        format!("Not found on PATH · {}", harness.command)
    }
}

fn harness_command(harness: &HarnessStatus) -> String {
    if harness.args.is_empty() {
        harness.command.clone()
    } else {
        format!("{} {}", harness.command, harness.args.join(" "))
    }
}

// ---------------------------------------------------------------------------
// Agent CLIs (one fold per harness)
// ---------------------------------------------------------------------------

/// One foldable group per agent CLI: heading = name + detection summary, body =
/// the launch command, the enabled switch and the override/test actions.
fn agent_cli_folds(state: &SettingsUiState) -> Vec<SectionModel> {
    if state.harnesses.is_empty() {
        let fallback: Vec<HarnessView> = state
            .config
            .as_ref()
            .map(|view| view.sections.harnesses.clone())
            .unwrap_or_default();
        if fallback.is_empty() {
            return vec![
                SectionModel::new("harnesses-empty", "No agent CLIs").with_row(
                    RowModel::new(
                        "harnesses-empty.scan",
                        "Detection has not run",
                        "Scan PATH for the catalog CLIs.",
                    )
                    .buttons(vec![ActionModel::new(
                        "Scan PATH",
                        SettingsAction::RefreshHarnesses,
                    )
                    .with_icon("refresh")])
                    .with_status(
                        StatusKind::Muted,
                        "The scan resolves each CLI on PATH; it installs nothing.",
                    ),
                ),
            ];
        }
        return fallback
            .iter()
            .map(|harness| harness_fold_from_config(state, harness))
            .collect();
    }
    // 530: connected/installed integrations first; the rest of the catalog is
    // one collapsed "More integrations" fold whose open state persists in
    // `settings.folds`.
    let mut connected = Vec::new();
    let mut missing = Vec::new();
    for harness in &state.harnesses {
        let fold = harness_fold(state, harness);
        if harness.installed || harness.configured {
            connected.push(fold);
        } else {
            missing.push(fold);
        }
    }
    if missing.is_empty() {
        return connected;
    }
    let more_id = "harnesses.more";
    let open = state.folds.contains(more_id);
    connected.push(
        SectionModel::new(more_id, "More integrations")
            .with_description(format!(
                "{} catalog integrations are not installed.",
                missing.len()
            ))
            .with_fold(open, SettingsAction::ToggleFold(more_id.to_string())),
    );
    if open {
        connected.extend(missing);
    }
    connected
}

fn harness_fold(state: &SettingsUiState, harness: &HarnessStatus) -> SectionModel {
    let fold_id = format!("harness.{}", harness.id);
    let summary = format!("{} · {}", harness_status_label(harness), harness.command);
    let mut section = cli_section(
        state,
        &fold_id,
        &harness.name,
        &summary,
        &harness.command,
        &harness.args,
        harness.installed,
        harness.path.clone(),
        harness.enabled,
        harness.configured,
        &format!("harness.{}", harness.id),
        &harness.id,
    );
    // 465: the Agent CLIs fold is the T3 integration card: detection,
    // auth/connect, real model list and config path, all from the adapter
    // snapshot rather than a second hand-written state.
    if let Some(integration) = state
        .integrations
        .iter()
        .find(|integration| integration.id == harness.id)
    {
        let status = match integration.health {
            goble_core::integration::IntegrationHealth::Connected => StatusKind::Success,
            goble_core::integration::IntegrationHealth::Installed => StatusKind::Info,
            goble_core::integration::IntegrationHealth::NotAuthenticated => StatusKind::Warning,
            goble_core::integration::IntegrationHealth::NotFound => StatusKind::Error,
            goble_core::integration::IntegrationHealth::Disabled => StatusKind::Muted,
        };
        section = section
            .with_row(
                RowModel::new(
                    format!("harness.{}.identity", harness.id),
                    harness.name.clone(),
                    integration.detail.clone(),
                )
                .with_leading_icon(
                    goble_core::harness::harness_by_id(&harness.id)
                        .map(|spec| spec.icon)
                        .unwrap_or("plug"),
                )
                .with_status(status, integration.health.label()),
            )
            .with_row(
                RowModel::new(
                    format!("harness.{}.auth", harness.id),
                    "Authentication",
                    "How this integration signs in.",
                )
                .read_only(integration.auth.clone())
                .buttons(vec![ActionModel::new(
                    if matches!(
                        integration.health,
                        goble_core::integration::IntegrationHealth::Connected
                    ) {
                        "Reconnect"
                    } else {
                        "Connect"
                    },
                    SettingsAction::IntegrationConnect(integration.id.clone()),
                )
                .with_icon("plug")]),
            )
            .with_row(
                RowModel::new(
                    format!("harness.{}.models", harness.id),
                    "Models",
                    "Models the integration reports at runtime.",
                )
                .read_only(if integration.models.is_empty() {
                    "No models reported".to_string()
                } else {
                    integration.model_names().join(", ")
                }),
            )
            .with_row(
                RowModel::new(
                    format!("harness.{}.config", harness.id),
                    "Config",
                    "Where this integration stores config.",
                )
                .read_only(
                    integration
                        .config_path
                        .clone()
                        .unwrap_or_else(|| "Not found".to_string()),
                ),
            )
            .with_row(
                RowModel::new(
                    format!("harness.{}.refresh", harness.id),
                    "Refresh integration",
                    "Re-read install, sign-in and models.",
                )
                .buttons(vec![ActionModel::new(
                    "Refresh",
                    SettingsAction::RefreshIntegrations,
                )
                .with_icon("refresh")]),
            );
    }
    if let Some(error) = harness.error.clone() {
        if !error.is_empty() {
            section = section.with_row(
                RowModel::new(
                    format!("harness.{}.error", harness.id),
                    "Probe",
                    "The last detection error from probing.",
                )
                .read_only(error.clone())
                .with_status(StatusKind::Error, error),
            );
        }
    }
    // Put the integration identity/status/model card ahead of the launch
    // controls, matching T3's provider card order.
    let rank = |row: &RowModel| -> usize {
        let suffix = row.id.rsplit('.').next().unwrap_or_default();
        match suffix {
            "identity" => 0,
            "status" => 1,
            "auth" => 2,
            "models" => 3,
            "config" => 4,
            "refresh" => 5,
            _ => 6,
        }
    };
    section.rows.sort_by_key(rank);
    section
}

fn harness_fold_from_config(state: &SettingsUiState, harness: &HarnessView) -> SectionModel {
    let fold_id = format!("harness.{}", harness.id);
    let summary = format!(
        "{} · {}",
        if harness.enabled {
            "not scanned"
        } else {
            "disabled"
        },
        harness
            .command
            .clone()
            .unwrap_or_else(|| harness.name.clone())
    );
    cli_section(
        state,
        &fold_id,
        &harness.name,
        &summary,
        harness.command.as_deref().unwrap_or(&harness.name),
        &harness.args,
        false,
        None,
        harness.enabled,
        harness.configured,
        &format!("harness.{}", harness.id),
        &harness.id,
    )
}

fn harness_status_label(harness: &HarnessStatus) -> &'static str {
    if !harness.enabled {
        "disabled"
    } else if harness.installed {
        "installed"
    } else {
        "not found"
    }
}

#[allow(clippy::too_many_arguments)]
fn cli_section(
    state: &SettingsUiState,
    fold_id: &str,
    name: &str,
    summary: &str,
    command: &str,
    args: &[String],
    installed: bool,
    path: Option<String>,
    enabled: bool,
    configured: bool,
    row_prefix: &str,
    harness_id: &str,
) -> SectionModel {
    let open = state.folds.contains(fold_id);
    let launch = if args.is_empty() {
        command.to_string()
    } else {
        format!("{command} {}", args.join(" "))
    };
    let section = SectionModel::new(fold_id, name)
        .with_description(summary)
        .with_fold(open, SettingsAction::ToggleFold(fold_id.to_string()));
    if !open {
        return section;
    }
    let path_line = match path.as_deref() {
        Some(path) if !path.is_empty() => format!("{path} · {launch}"),
        _ => format!("catalog command · {launch}"),
    };
    let section_rows = vec![
        RowModel::new(
            format!("{row_prefix}.command"),
            "Launch command",
            if configured {
                "Override from the config file."
            } else {
                "From the built-in catalog."
            },
        )
        .read_only(launch.clone())
        .with_status(StatusKind::Muted, path_line),
        RowModel::new(
            format!("{row_prefix}.enabled"),
            "Enabled",
            "Offer this CLI in the picker.",
        )
        .toggle(format!("{row_prefix}.enabled"), enabled),
        RowModel::new(
            format!("{row_prefix}.actions"),
            "Actions",
            "Test runs the version probe.",
        )
        .buttons(vec![
            ActionModel::new("Test", SettingsAction::TestHarness(harness_id.to_string()))
                .with_icon("plug"),
            ActionModel::new(
                "Configure",
                SettingsAction::EditHarness(harness_id.to_string()),
            )
            .with_icon("edit"),
            ActionModel::new(
                "Open config.toml",
                SettingsAction::OpenFile(ConfigFile::Config),
            )
            .with_icon("file"),
        ])
        .with_status(
            if installed {
                StatusKind::Success
            } else {
                StatusKind::Muted
            },
            if installed {
                "Detected on PATH."
            } else {
                "Not detected: install it or point [harness] command at it."
            },
        ),
    ];
    section.with_rows(section_rows)
}

// ---------------------------------------------------------------------------
// Rows and side-sheet sections
// ---------------------------------------------------------------------------

fn model_row(state: &SettingsUiState, model: &ModelView) -> RowModel {
    let mut hint = format!(
        "{} · {}",
        model.model_id,
        model
            .base_url
            .as_deref()
            .unwrap_or("no base URL (provider default)")
    );
    if model.is_default {
        hint.push_str(" · default");
    }
    if model.hidden {
        hint.push_str(" · hidden from the picker");
    }
    let key_state = match model.api_key_source {
        goble_core::config::ApiKeySource::Inline => "key in config.toml".to_string(),
        goble_core::config::ApiKeySource::Env => {
            format!("key from {}", model.api_key_env.clone().unwrap_or_default())
        }
        goble_core::config::ApiKeySource::Missing => "no API key".to_string(),
    };
    hint.push_str(" · ");
    hint.push_str(&key_state);
    let mut buttons = vec![
        ActionModel::new("Test", SettingsAction::TestModel(model.slug.clone())).with_icon("plug"),
        ActionModel::new("Edit", SettingsAction::EditModel(model.slug.clone())).with_icon("edit"),
    ];
    if !model.is_default {
        buttons.push(
            ActionModel::new(
                "Make default",
                SettingsAction::SetDefaultModel(model.slug.clone()),
            )
            .with_icon("check"),
        );
    }
    buttons.push(
        ActionModel::new("Delete", SettingsAction::DeleteModel(model.slug.clone()))
            .with_icon("trash-02")
            .destructive(),
    );
    let mut row = RowModel::new(
        format!("model.{}", model.slug),
        model.name.clone().unwrap_or_else(|| model.slug.clone()),
        hint,
    )
    .buttons(buttons)
    .with_leading_icon(provider_icon(&model_provider_key(model)));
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
    Text::new(text.to_string())
        .with_font_size(12.0)
        .with_line_height(1.4)
        .with_max_lines(1)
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
    .with_width(660.0)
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
                .with_width(660.0)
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
        .with_width(660.0)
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
    .with_padding(EdgeInsets::new(24.0, 24.0, 24.0, 24.0))
    .finish();
    let scroll = Scrollable::new(body, Axis::Vertical)
        .with_state(std::rc::Rc::clone(&settings.sheet_scroll))
        .with_scrollbar(true)
        .finish();
    let footer = Container::new(model_footer(app, actions, editing, busy))
        .with_padding(EdgeInsets::new(24.0, 0.0, 24.0, 24.0))
        .finish();
    let mut panel = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    panel = panel.with_child(Expanded::new(scroll).finish());
    panel = panel.with_child(footer);
    Container::new(panel.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(16.0)
        .finish()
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
    children.push(gap(14.0));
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
    children.push(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::End)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(cancel)
            .with_child(apply)
            .finish(),
    );
    let _ = ModelFormField::ApiKey;
    let body = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish();
    Container::new(body)
        .with_padding(EdgeInsets::uniform(24.0))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(16.0)
        .finish()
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
