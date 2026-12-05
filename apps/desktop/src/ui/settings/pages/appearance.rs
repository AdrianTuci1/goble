//! Settings → Appearance, in the reference's two-card shape plus the advanced
//! continuation.
//!
//! The first card is the appearance switches: a circular monitor/sun/moon
//! theme triple (System/Light/Dark), the Default/Strong contrast segment, the
//! bundled-font select and the 12/14/16px size select. Seasonal touches is
//! intentionally absent. The second card is the palette for the selected mode:
//! its heading follows the mode (System Theme / Light Theme / Dark Theme), the
//! preset select follows it, and the three channel swatches
//! (Background/Foreground/Accent) open the colour popover. Code Preview expands
//! in place to a syntax-highlighted TypeScript sample.
//!
//! Under the cards, the "Advanced Settings" fold holds the continuation from
//! `settings-appearance-advanced.webp`: Chat Layout (conversation width and the
//! context/quota indicator) and Accessibility (screen reader mode).
//!
//! Every row is the ordinary settings model, so the renderer, keyboard and
//! writes stay on the same path as the rest of the pages. The colour rows use
//! the `Text` control shape only because the popover is anchored where the hex
//! value is drawn; the renderer paints them as the reference's swatch+hex pill
//! and keeps the actual hex editing inside the popover.

use goble_core::config::ConfigFile;

use super::super::fields;
use super::super::model::{ControlModel, PageModel, RowModel, SectionModel};
use super::super::render::color_palette;
use super::super::state::{SettingsAction, SettingsUiState, StatusKind};
use super::{problem_section, toggle_row};

/// The appearance page's size choices, in pixels. 14 is the default.
pub const FONT_SIZES: [u32; 3] = [12, 14, 16];

/// The fold id for the "Advanced Settings" heading. The fold set holds open
/// ids elsewhere; this heading is open by default, so its *presence* in the
/// set means the user collapsed it.
pub const ADVANCED_FOLD_ID: &str = "appearance.advanced-settings";

pub fn page(state: &SettingsUiState) -> PageModel {
    let mut sections = Vec::new();
    if let Some(problems) = problem_section(state, ConfigFile::Config) {
        sections.push(problems);
    }

    // The first card has no heading of its own: the page title above it is the
    // reference's "Appearance" label.
    let mut appearance = SectionModel::new("appearance", "Appearance").without_title();

    let mut theme_row = RowModel::new("appearance.theme", "Theme", "")
        .segmented(
            "theme.mode",
            vec![
                "System".to_string(),
                "Light".to_string(),
                "Dark".to_string(),
            ],
            fields::theme_mode_index(state),
        )
        .with_segment_icons(["monitor", "sun", "moon"])
        .with_circular_segments();
    if state.file_read_only() {
        theme_row = theme_row.disabled();
    }
    appearance = appearance.with_row(theme_row);

    let mut contrast = RowModel::new("appearance.contrast", "Contrast", "").segmented(
        "theme.contrast",
        vec!["Default".to_string(), "Strong".to_string()],
        fields::theme_contrast_index(state),
    );
    if state.file_read_only() {
        contrast = contrast.disabled();
    }
    appearance = appearance.with_row(contrast);

    let mut font = RowModel::new("appearance.font", "Font", "").select(
        "app.font_family",
        fields::font_options(),
        fields::font_index(state),
    );
    if state.file_read_only() {
        font = font.disabled();
    }
    appearance = appearance.with_row(font);

    let scale = fields::app_f64(state, "font_size", 1.0) as f32;
    let current = (scale * 14.0).round() as u32;
    let selected = FONT_SIZES
        .iter()
        .position(|size| *size == current)
        .unwrap_or(1);
    let mut font_size = RowModel::new("appearance.font_size", "Font size", "").select(
        "app.font_size",
        FONT_SIZES.iter().map(|size| format!("{size}px")).collect(),
        selected,
    );
    if state.file_read_only() {
        font_size = font_size.disabled();
    }
    appearance = appearance.with_row(font_size);
    sections.push(appearance);

    // The palette card names the mode it edits. Updating the triple changes
    // this heading on the same frame because the page model is rebuilt from the
    // config projection every render.
    let mode = fields::theme_mode_index(state);
    let heading = match mode {
        0 => "System Theme",
        1 => "Light Theme",
        _ => "Dark Theme",
    };
    let mut palette = SectionModel::new("dark-theme", heading);
    let options: Vec<String> = fields::palette_options(state)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    let selected = fields::palette_index(state);
    let mut preset = RowModel::new("theme.preset", "Preset", "")
        .select("theme.preset", options, selected)
        .with_reset(SettingsAction::ResetThemeColours);
    if state.file_read_only() {
        preset = preset.disabled();
    }
    palette = palette.with_row(preset);

    for (key, label) in [
        ("bg", "Background"),
        ("primary", "Foreground"),
        ("accent", "Accent"),
    ] {
        let path = format!("theme.{key}");
        let value = color_palette::channel_color(state, key).to_hex_string();
        let mut row = RowModel::new(path.clone(), label, "")
            .text(&path, value, "#rrggbb")
            .with_status(StatusKind::Muted, "");
        if state.file_read_only() {
            row = row.disabled();
        }
        palette = palette.with_row(row);
    }

    palette = palette.with_row(
        RowModel::new("theme.code_preview", "Code Preview", "").disclosure(state.code_preview_open),
    );
    sections.push(palette);

    // The continuation: a fold heading between the appearance cards and Chat
    // Layout. It is open by default (the reference shows Chat Layout and
    // Accessibility), and collapsing it hides both continuation sections while
    // keeping the heading in place.
    let advanced_open = !state.folds.contains(ADVANCED_FOLD_ID);
    let advanced = SectionModel::new("advanced-settings", "Advanced Settings")
        .plain()
        .with_fold(
            advanced_open,
            SettingsAction::ToggleFold(ADVANCED_FOLD_ID.to_string()),
        );
    sections.push(advanced);

    if advanced_open {
        let mut chat = SectionModel::new("chat-layout", "Chat Layout");
        let mut width = RowModel::new(
            "app.conversation_width",
            "Conversation width",
            "Configure the maximum width of the conversation panel.",
        )
        .segmented(
            "app.conversation_width",
            vec![
                "Narrow".to_string(),
                "Default".to_string(),
                "Wide".to_string(),
                "Fill".to_string(),
            ],
            fields::conversation_width_index(state),
        );
        if state.file_read_only() {
            width = width.disabled();
        }
        chat = chat.with_row(width);
        chat = chat.with_row(toggle_row(
            state,
            "app.context_quota_indicator",
            "Context and quota indicator",
            "Show how full the context window is next to the send button. Click it for a breakdown and to see your model quota.",
            false,
        ));
        sections.push(chat);

        let mut accessibility = SectionModel::new("accessibility", "Accessibility");
        accessibility = accessibility.with_row(toggle_row(
            state,
            "app.screen_reader_mode",
            "Screen reader mode",
            "Optimize the interface and terminal output for screen readers.",
            false,
        ));
        sections.push(accessibility);
    }

    PageModel::new(sections)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use goble_core::config::{ConfigRevision, ConfigView};

    use super::*;
    use crate::ui::settings::model::ControlModel;

    fn row<'a>(model: &'a PageModel, id: &str) -> &'a RowModel {
        model
            .sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("the {id} row"))
    }

    fn state_in_mode(mode: &str) -> SettingsUiState {
        let mut state = SettingsUiState::default();
        let mut view = ConfigView::empty(
            ConfigFile::Config,
            Path::new("/tmp/config.toml"),
            ConfigRevision::missing(),
        );
        view.sections.theme.mode = Some(mode.to_string());
        view.sections.theme.dark = Some(mode != "light");
        state.config = Some(view);
        state
    }

    fn titles(model: &PageModel) -> Vec<&str> {
        model
            .sections
            .iter()
            .map(|section| section.title.as_str())
            .collect()
    }

    #[test]
    fn the_reference_rows_are_on_the_page_in_order() {
        let state = SettingsUiState::default();
        let model = page(&state);
        assert_eq!(
            titles(&model),
            vec![
                "Appearance",
                "Dark Theme",
                "Advanced Settings",
                "Chat Layout",
                "Accessibility",
            ]
        );
        assert!(model.sections[0].hide_title);
        assert_eq!(
            model.sections[0]
                .rows
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Theme", "Contrast", "Font", "Font size"]
        );
        assert_eq!(
            model.sections[1]
                .rows
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Preset",
                "Background",
                "Foreground",
                "Accent",
                "Code Preview"
            ]
        );
        // Seasonal touches is removed entirely, from the model and the draw.
        assert!(model
            .sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .all(|row| row.id != "app.seasonal_touches" && row.label != "Seasonal touches"));
    }

    #[test]
    fn the_theme_triple_is_circular_and_inset() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let theme = row(&model, "appearance.theme");
        assert!(
            theme.segment_circular,
            "the theme choices are circular inner buttons, not rectangular segments"
        );
        assert_eq!(theme.segment_icons, vec!["monitor", "sun", "moon"]);
        match &theme.control {
            ControlModel::Segmented {
                path,
                options,
                selected,
                ..
            } => {
                assert_eq!(path, "theme.mode");
                assert_eq!(options, &vec!["System", "Light", "Dark"]);
                assert_eq!(*selected, 2, "the dark config selects Dark");
            }
            other => panic!("Theme is segmented: {other:?}"),
        }
        let contrast = row(&model, "appearance.contrast");
        assert!(!contrast.segment_circular);
        assert!(matches!(
            &contrast.control,
            ControlModel::Segmented { path, .. } if path == "theme.contrast"
        ));
    }

    #[test]
    fn the_second_section_heading_follows_the_selected_mode() {
        for (mode, heading, reset_label) in [
            ("system", "System Theme", "Default Dark"),
            ("light", "Light Theme", "Default Light"),
            ("dark", "Dark Theme", "Default Dark"),
        ] {
            let model = page(&state_in_mode(mode));
            assert_eq!(
                titles(&model)[1],
                heading,
                "the palette section names the {mode} mode"
            );
            match &row(&model, "theme.preset").control {
                ControlModel::Select { options, .. } => {
                    assert_eq!(options.first().map(String::as_str), Some(reset_label));
                }
                other => panic!("Preset is a select: {other:?}"),
            }
        }
    }

    #[test]
    fn font_and_size_are_selects_with_the_reference_values() {
        let state = SettingsUiState::default();
        let model = page(&state);
        match &row(&model, "appearance.font").control {
            ControlModel::Select {
                path,
                options,
                selected,
                ..
            } => {
                assert_eq!(path, "app.font_family");
                assert_eq!(selected, &0);
                assert_eq!(options.first().map(String::as_str), Some("Google Sans"));
                assert!(options.iter().any(|option| option == "Roboto"));
                assert!(options.iter().any(|option| option == "Hack"));
            }
            other => panic!("Font is a select: {other:?}"),
        }
        match &row(&model, "appearance.font_size").control {
            ControlModel::Select {
                path,
                options,
                selected,
                ..
            } => {
                assert_eq!(path, "app.font_size");
                assert_eq!(options, &vec!["12px", "14px", "16px"]);
                assert_eq!(*selected, 1);
            }
            other => panic!("Font size is a select: {other:?}"),
        }
    }

    #[test]
    fn the_dark_theme_rows_are_swatch_controls_with_default_hex_values() {
        let state = SettingsUiState::default();
        let model = page(&state);
        for (id, label) in [
            ("theme.bg", "Background"),
            ("theme.primary", "Foreground"),
            ("theme.accent", "Accent"),
        ] {
            let row = row(&model, id);
            assert_eq!(row.label, label);
            match &row.control {
                ControlModel::Text { value, .. } => {
                    assert!(value.starts_with('#'), "{id} shows hex: {value}");
                    assert_eq!(value.len(), 7);
                }
                other => panic!("{label} is a colour control: {other:?}"),
            }
        }
        assert_eq!(
            row(&model, "theme.bg")
                .control
                .text_value()
                .unwrap_or_default(),
            "#000000"
        );
        assert_eq!(
            row(&model, "theme.primary")
                .control
                .text_value()
                .unwrap_or_default(),
            "#ffffff"
        );
    }

    #[test]
    fn the_preset_row_always_has_its_reset_and_the_disclosure_starts_closed() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let preset = row(&model, "theme.preset");
        assert_eq!(
            preset.reset,
            Some(SettingsAction::ResetThemeColours),
            "the reference keeps the back-arrow even on the default preset"
        );
        assert!(matches!(
            row(&model, "theme.code_preview").control,
            ControlModel::Disclosure { open: false, .. }
        ));
    }

    #[test]
    fn code_preview_opens_inline() {
        let mut state = SettingsUiState::default();
        state.code_preview_open = true;
        let model = page(&state);
        assert!(matches!(
            row(&model, "theme.code_preview").control,
            ControlModel::Disclosure { open: true, .. }
        ));
    }

    #[test]
    fn advanced_settings_folds_the_continuation() {
        let mut state = SettingsUiState::default();
        let open = page(&state);
        assert!(
            open.sections[2].is_open(),
            "the Advanced Settings fold starts open in the reference state"
        );
        assert!(open.sections[2].plain);
        assert_eq!(titles(&open)[3], "Chat Layout");
        assert_eq!(titles(&open)[4], "Accessibility");

        state.folds.insert(ADVANCED_FOLD_ID.to_string());
        let closed = page(&state);
        assert_eq!(
            titles(&closed),
            vec!["Appearance", "Dark Theme", "Advanced Settings"],
            "collapsing the heading hides Chat Layout and Accessibility"
        );
    }

    #[test]
    fn chat_layout_has_the_reference_width_and_indicator_rows() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let width = row(&model, "app.conversation_width");
        assert_eq!(
            width.hint,
            "Configure the maximum width of the conversation panel."
        );
        match &width.control {
            ControlModel::Segmented {
                path,
                options,
                selected,
                ..
            } => {
                assert_eq!(path, "app.conversation_width");
                assert_eq!(options, &vec!["Narrow", "Default", "Wide", "Fill"]);
                assert_eq!(*selected, 1, "Default is selected");
            }
            other => panic!("Conversation width is segmented: {other:?}"),
        }
        let indicator = row(&model, "app.context_quota_indicator");
        assert_eq!(indicator.label, "Context and quota indicator");
        assert_eq!(
            indicator.hint,
            "Show how full the context window is next to the send button. Click it for a breakdown and to see your model quota."
        );
        assert!(matches!(
            indicator.control,
            ControlModel::Toggle { ref path, value: false, .. }
                if path == "app.context_quota_indicator"
        ));
    }

    #[test]
    fn accessibility_has_the_screen_reader_switch() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let row = row(&model, "app.screen_reader_mode");
        assert_eq!(row.label, "Screen reader mode");
        assert_eq!(
            row.hint,
            "Optimize the interface and terminal output for screen readers."
        );
        assert!(matches!(
            row.control,
            ControlModel::Toggle { ref path, value: false, .. }
                if path == "app.screen_reader_mode"
        ));
    }

    #[test]
    fn secondary_is_not_a_user_editable_channel() {
        let model = page(&SettingsUiState::default());
        assert!(
            !model
                .interactive_rows()
                .iter()
                .any(|row| row.id == "theme.secondary" || row.id.contains("secondary")),
            "Secondary is derived from Background and has no row"
        );
        for key in ["theme.bg", "theme.primary", "theme.accent"] {
            assert!(
                model.interactive_rows().iter().any(|row| row.id == key),
                "{key} stays editable"
            );
        }
    }
}

trait TextValue {
    fn text_value(&self) -> Option<String>;
}

impl TextValue for ControlModel {
    fn text_value(&self) -> Option<String> {
        match self {
            ControlModel::Text { value, .. } => Some(value.clone()),
            _ => None,
        }
    }
}
