//! Settings → Appearance, in the reference's two-card shape.
//!
//! The first card is the appearance switches: a monitor/sun/moon theme
//! segment (System/Light/Dark), the Default/Strong contrast segment, the
//! bundled-font select, the 12/14/16px size select and the seasonal-touches
//! switch. The second card is the dark palette: the preset select with its
//! reset back-arrow, the three channel swatches (Background/Foreground/Accent)
//! that open the colour popover, and a Code Preview disclosure.
//!
//! Every row is the ordinary settings model, so the renderer, keyboard and
//! writes stay on the same path as the rest of the pages. The colour rows use
//! the `Text` control shape only because the popover is anchored where the hex
//! value is drawn; the renderer paints them as the reference's swatch+hex pill
//! and keeps the actual hex editing inside the popover.

use goble_core::config::ConfigFile;
use goble_ui::theme::ThemePreset;

use super::super::fields;
use super::super::model::{ControlModel, PageModel, RowModel, SectionModel};
use super::super::render::color_palette;
use super::super::state::{SettingsAction, SettingsUiState, StatusKind};
use super::{problem_section, toggle_row};

/// The appearance page's size choices, in pixels. 14 is the default.
pub const FONT_SIZES: [u32; 3] = [12, 14, 16];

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
        .with_segment_icons(["monitor", "sun", "moon"]);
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

    appearance = appearance.with_row(toggle_row(
        state,
        "app.seasonal_touches",
        "Seasonal touches",
        "Small holiday details through Jan 1",
        false,
    ));
    sections.push(appearance);

    // The dark palette card. The preset row always offers its reset
    // back-arrow, exactly as the reference draws it; the reset restores the
    // Default base and clears the channel overrides.
    let mut dark = SectionModel::new("dark-theme", "Dark Theme");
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
    dark = dark.with_row(preset);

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
        dark = dark.with_row(row);
    }

    dark = dark.with_row(
        RowModel::new("theme.code_preview", "Code Preview", "")
            .disclosure(state.code_preview_open),
    );
    sections.push(dark);

    PageModel::new(sections)
}

/// The appearance page's theme presets, exposed for the page's structure tests
/// and for the popover's swatch lookup.
pub fn preset_swatch(state: &SettingsUiState, index: usize) -> Option<goble_ui::color::ColorU> {
    let options = fields::palette_options(state);
    if let Some(Some(value)) = options.get(index).map(|(_, value)| value.as_deref()) {
        if let Some(preset) = ThemePreset::from_key(value) {
            return Some(preset.accent());
        }
    }
    Some(color_palette::channel_color(state, "accent"))
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn the_reference_rows_are_on_the_page_in_order() {
        let state = SettingsUiState::default();
        let model = page(&state);
        assert_eq!(
            model
                .sections
                .iter()
                .map(|section| section.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Appearance", "Dark Theme"]
        );
        assert!(model.sections[0].hide_title);
        assert_eq!(
            model.sections[0]
                .rows
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Theme",
                "Contrast",
                "Font",
                "Font size",
                "Seasonal touches"
            ]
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
    }

    #[test]
    fn theme_and_contrast_are_icon_and_text_segments() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let theme = row(&model, "appearance.theme");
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
        assert!(contrast.segment_icons.is_empty());
        assert!(matches!(
            &contrast.control,
            ControlModel::Segmented { path, .. } if path == "theme.contrast"
        ));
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
    fn seasonal_touches_is_a_toggle_with_the_reference_hint() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let seasonal = row(&model, "app.seasonal_touches");
        assert_eq!(seasonal.hint, "Small holiday details through Jan 1");
        assert!(matches!(
            seasonal.control,
            ControlModel::Toggle { ref path, .. } if path == "app.seasonal_touches"
        ));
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
