//! Settings → Browser: the built-in browser's defaults and the browser
//! subagent's URL rules.
//!
//! The page is the reference composition: a "Built-in Browser" card with the
//! default link target, the download folder and the browsing-history clear, and
//! a "Browser Subagent" card whose Edit button opens the allowed/denied URL
//! editor in the settings side sheet. The controls are live: the segmented
//! choice is app state, Change runs the platform directory picker, Clear empties
//! the app's real visit/autocomplete lists, and Edit/Save round-trips the rules.

use super::super::model::{ActionModel, PageModel, RowModel, SectionModel};
use super::super::state::{BrowserRulesForm, SettingsAction, SettingsUiState};

pub fn page(state: &SettingsUiState) -> PageModel {
    let builtin = SectionModel::new("builtin-browser", "Built-in Browser")
        .with_transparent_card()
        .with_row_separators()
        .with_row(
            RowModel::new(
                "browser.open_links",
                "Open links in",
                "Choose where links open by default when clicked.",
            )
            .segmented(
                "browser.open_links",
                vec![
                    "External Browser".to_string(),
                    "Built-in Browser".to_string(),
                ],
                state.browser_open_links.min(1),
            ),
        )
        .with_row({
            let mut row = RowModel::new(
                "browser.download_location",
                "Download location",
                "Folder where files downloaded in the built-in browser are saved.",
            )
            .with_detail(state.browser_download_dir.clone())
            .buttons(vec![ActionModel::new(
                "Change…",
                SettingsAction::BrowserChangeDownloadDir,
            )]);
            if let Some((kind, text)) = state.browser_download_status.as_ref() {
                row = row.with_status(*kind, text.clone());
            }
            row
        })
        .with_row({
            let mut row = RowModel::new(
                "browser.browsing_history",
                "Browsing history",
                "Clear visited URLs and autocomplete suggestions from the built-in browser.",
            )
            .buttons(vec![ActionModel::new(
                "Clear",
                SettingsAction::BrowserClearHistory,
            )]);
            if let Some((kind, text)) = state.browser_history_status.as_ref() {
                row = row.with_status(*kind, text.clone());
            }
            row
        });

    let subagent = SectionModel::new("browser-subagent", "Browser Subagent")
        .with_transparent_card()
        .with_row({
            let mut row = RowModel::new(
                "browser.actuation_rules",
                "Browser actuation rules",
                "Configure allowed and denied URLs for the browser subagent. It runs in the built-in browser, so no separate browser install is needed.",
            )
            .buttons(vec![ActionModel::new(
                "Edit",
                SettingsAction::BrowserEditRules,
            )]);
            if let Some((kind, text)) = state.browser_rules_status.as_ref() {
                row = row.with_status(*kind, text.clone());
            }
            row
        });

    PageModel::new(vec![builtin, subagent])
}

/// The browser subagent's allowed/denied URL editor, in the settings side
/// sheet. One rule per line; Save validates and stores the lists, Cancel closes
/// without changing them.
pub(super) fn rules_form_section(state: &SettingsUiState, form: &BrowserRulesForm) -> SectionModel {
    let field = |id: &str, fallback: &str| state.draft(id, fallback).to_string();
    SectionModel::new("browser-rules-form", "Browser actuation rules")
        .with_description("One URL or URL prefix per line. Deny rules win over allow rules.")
        .with_header_action(ActionModel::new("Cancel", SettingsAction::CancelForm))
        .with_row(
            RowModel::new(
                "browser-rules.allowed",
                "Allowed URLs",
                "Pages the browser subagent may visit.",
            )
            .text(
                "browser-rules.allowed",
                field("browser-rules.allowed", &form.allowed),
                "https://example.com",
            ),
        )
        .with_row(
            RowModel::new(
                "browser-rules.denied",
                "Denied URLs",
                "Pages the browser subagent must never visit.",
            )
            .text(
                "browser-rules.denied",
                field("browser-rules.denied", &form.denied),
                "https://example.com/private",
            ),
        )
        .with_row(
            RowModel::new(
                "browser-rules.actions",
                "Save",
                "Rules apply to the next browser subagent run.",
            )
            .buttons(vec![
                ActionModel::new("Save rules", SettingsAction::BrowserSaveRules).primary(),
                ActionModel::new("Cancel", SettingsAction::CancelForm),
            ]),
        )
}
