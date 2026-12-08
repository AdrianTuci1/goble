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
    Container, CrossAxisAlignment, Divider, Element, Flex, MainAxisAlignment, Text,
};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::super::fields;
use super::super::model::{ActionModel, PageBody, PageModel, RowModel, SectionModel};
use super::super::state::{HarnessForm, SettingsAction, SettingsUiState, StatusKind};
use super::environment::{
    action_button, action_row, card, empty_card, gap, icon_button, muted_line, section_header,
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
    action_row(
        app,
        &model.name.clone().unwrap_or_else(|| model.slug.clone()),
        &detail,
        buttons,
    )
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
    .buttons(buttons);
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
        Some(slug) => format!("Edit model · {slug}"),
        None => "Add model".to_string(),
    };
    let section = SectionModel::new("model-form", title)
        .with_description("Saved as one model table.")
        .with_header_action(ActionModel::new("Cancel", SettingsAction::CancelForm));
    let field = |id: &str, fallback: &str| state.draft(id, fallback).to_string();
    let mut rows = vec![
        form_text(
            "model-form.slug",
            "Slug",
            "The table name for this model.",
            &field("model-form.slug", &form.slug),
            "deepseek",
            form.editing.is_some(),
        ),
        form_text(
            "model-form.model_id",
            "Model id",
            "The id sent to the API.",
            &field("model-form.model_id", &form.model_id),
            "deepseek-flash",
            false,
        ),
        form_text(
            "model-form.name",
            "Display name",
            "The label shown in the picker.",
            &field("model-form.name", &form.name),
            "DeepSeek V4 Flash",
            false,
        ),
        form_text(
            "model-form.base_url",
            "Base URL",
            "The provider HTTP endpoint.",
            &field("model-form.base_url", &form.base_url),
            "https://api.deepseek.com",
            false,
        ),
    ];
    rows.push(
        RowModel::new(
            "model-form.api_key",
            "API key",
            "Write-only; empty keeps the stored key.",
        )
        .secret("model-form.api_key", field("model-form.api_key", ""), false),
    );
    rows.push(form_text(
        "model-form.api_key_env",
        "API key environment variable",
        "Read the key from this variable.",
        &field("model-form.api_key_env", &form.api_key_env),
        "DEEPSEEK_API_KEY",
        false,
    ));
    rows.push(form_text(
        "model-form.max_tokens",
        "Max completion tokens",
        "The response cap.",
        &field("model-form.max_tokens", &form.max_completion_tokens),
        "16384",
        false,
    ));
    rows.push(form_text(
        "model-form.context_window",
        "Context window",
        "The total context size in tokens.",
        &field("model-form.context_window", &form.context_window),
        "256000",
        false,
    ));
    rows.push(
        RowModel::new(
            "model-form.hidden",
            "Hidden",
            "Keep the entry out of the picker.",
        )
        .toggle("model-form.hidden", form.hidden),
    );
    rows.push(
        RowModel::new(
            "model-form.set_default",
            "Make default",
            "Also write [models] default = this slug.",
        )
        .toggle("model-form.set_default", form.set_default),
    );
    if let Some((kind, text)) = form.probe.clone() {
        rows.push(
            RowModel::new(
                "model-form.probe",
                "Connection test",
                "The last connection test result.",
            )
            .read_only(if text.is_empty() {
                "—"
            } else {
                text.as_str()
            })
            .with_status(kind, text),
        );
    }
    rows.push(
        RowModel::new(
            "model-form.actions",
            "Save",
            "Test probes the endpoint before saving.",
        )
        .buttons(vec![
            ActionModel::new("Test connection", SettingsAction::TestModelDraft).with_icon("plug"),
            ActionModel::new("Save model", SettingsAction::SaveModelForm).primary(),
            ActionModel::new("Cancel", SettingsAction::CancelForm),
        ]),
    );
    section.with_rows(rows)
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
    let editing = form.editing.is_some();
    let title = if let Some(slug) = form.editing.as_ref() {
        format!("Edit model · {slug}")
    } else {
        "Add model".to_string()
    };
    let field = |id: &str, fallback: &str| settings.draft(id, fallback).to_string();

    let mut children: Vec<Box<dyn Element>> = vec![
        model_modal_title(app, &title, actions),
        gap(12.0),
        muted_line(app, "Saved as one model table in config.toml."),
    ];
    if let Some((StatusKind::Error, text)) = settings.status.as_ref() {
        children.push(gap(10.0));
        children.push(
            Text::new(text.clone())
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Error))
                .finish(),
        );
    }
    children.extend([
        gap(18.0),
        model_field_block(
            app,
            "Slug",
            model_text_field(
                app,
                settings,
                actions,
                super::super::state::ModelFormField::Slug,
                &field("model-form.slug", &form.slug),
                "deepseek",
                editing,
            ),
        ),
        gap(14.0),
        model_field_block(
            app,
            "Model id",
            model_text_field(
                app,
                settings,
                actions,
                super::super::state::ModelFormField::ModelId,
                &field("model-form.model_id", &form.model_id),
                "deepseek-flash",
                false,
            ),
        ),
        gap(14.0),
        model_field_block(
            app,
            "Display name",
            model_text_field(
                app,
                settings,
                actions,
                super::super::state::ModelFormField::Name,
                &field("model-form.name", &form.name),
                "DeepSeek V4 Flash",
                false,
            ),
        ),
        gap(14.0),
        model_field_block(
            app,
            "Base URL",
            model_text_field(
                app,
                settings,
                actions,
                super::super::state::ModelFormField::BaseUrl,
                &field("model-form.base_url", &form.base_url),
                "https://api.deepseek.com",
                false,
            ),
        ),
        gap(14.0),
        model_field_block(
            app,
            "API key",
            model_secret_field(app, settings, actions, &field("model-form.api_key", "")),
        ),
        gap(14.0),
        model_field_block(
            app,
            "API key environment variable",
            model_text_field(
                app,
                settings,
                actions,
                super::super::state::ModelFormField::ApiKeyEnv,
                &field("model-form.api_key_env", &form.api_key_env),
                "DEEPSEEK_API_KEY",
                false,
            ),
        ),
        gap(14.0),
        model_field_block(
            app,
            "Max completion tokens",
            model_text_field(
                app,
                settings,
                actions,
                super::super::state::ModelFormField::MaxCompletionTokens,
                &field("model-form.max_tokens", &form.max_completion_tokens),
                "16384",
                false,
            ),
        ),
        gap(14.0),
        model_field_block(
            app,
            "Context window",
            model_text_field(
                app,
                settings,
                actions,
                super::super::state::ModelFormField::ContextWindow,
                &field("model-form.context_window", &form.context_window),
                "256000",
                false,
            ),
        ),
        gap(14.0),
        model_toggle_row(
            app,
            actions,
            "Hidden",
            "Keep the entry out of the picker.",
            super::super::state::ModelFormToggle::Hidden,
            form.hidden,
        ),
        gap(8.0),
        model_toggle_row(
            app,
            actions,
            "Make default",
            "Also write [models] default = this slug.",
            super::super::state::ModelFormToggle::SetDefault,
            form.set_default,
        ),
    ]);
    if let Some((kind, text)) = form.probe.as_ref() {
        children.push(gap(10.0));
        let token = match kind {
            StatusKind::Success => ColorToken::Success,
            StatusKind::Error => ColorToken::Error,
            _ => ColorToken::Muted,
        };
        children.push(
            Text::new(text.clone())
                .with_font_size(12.0)
                .with_color(app.theme.color(token))
                .finish(),
        );
    }
    children.push(gap(22.0));
    children.push(model_footer(app, actions, editing));
    Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_children(children)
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

fn model_modal_title(
    app: &goble_ui::elements::AppContext,
    title: &str,
    actions: &super::super::state::SettingsActions,
) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    Flex::row()
        .with_main_axis_size(goble_ui::elements::MainAxisSize::Max)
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

fn model_field_block(
    app: &goble_ui::elements::AppContext,
    label: &str,
    field: Box<dyn Element>,
) -> Box<dyn Element> {
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(6.0)
        .with_child(
            Text::new(label)
                .with_font_size(13.0)
                .with_weight(FontWeight::SemiBold)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(field)
        .finish()
}

fn model_text_field(
    _app: &goble_ui::elements::AppContext,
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

fn model_secret_field(
    _app: &goble_ui::elements::AppContext,
    settings: &SettingsUiState,
    actions: &super::super::state::SettingsActions,
    value: &str,
) -> Box<dyn Element> {
    let id = super::super::state::ModelFormField::ApiKey.id();
    let focused = settings.focused_field.as_deref() == Some(id);
    let dispatch = actions.dispatch.clone();
    let configured = settings
        .form
        .as_ref()
        .and_then(|form| match form {
            super::super::state::SettingsForm::Model(form) => Some(form.editing.is_some()),
            _ => None,
        })
        .unwrap_or(false);
    goble_ui::elements::settings::SettingsSecretField::new()
        .with_configured(configured)
        .with_draft(value.to_string())
        .with_focused(focused)
        .with_on_change(move |value| {
            (dispatch.borrow_mut())(SettingsAction::ModelFormText {
                field: super::super::state::ModelFormField::ApiKey,
                value,
            });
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
) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    let toggle = goble_ui::elements::settings::SettingsToggle::new(value)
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
            Text::new(label)
                .with_font_size(14.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            Text::new(hint)
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    Flex::row()
        .with_main_axis_size(goble_ui::elements::MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(labels)
        .with_child(toggle)
        .finish()
}

fn model_footer(
    app: &goble_ui::elements::AppContext,
    actions: &super::super::state::SettingsActions,
    editing: bool,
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
        "Add model"
    })
    .primary()
    .with_height(32.0)
    .with_fill(app.theme.color(ColorToken::Accent))
    .with_ink(goble_ui::color::ColorU::new(0xff, 0xff, 0xff, 0xff))
    .with_on_click(move || (save_dispatch.borrow_mut())(SettingsAction::SaveModelForm))
    .finish();
    Flex::row()
        .with_main_axis_size(goble_ui::elements::MainAxisSize::Max)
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
