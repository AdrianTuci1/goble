//! Settings → Shortcuts: the chords this build answers.
//!
//! Remapping is not in this build, and the page says so in the same breath as it
//! lists the bindings rather than hiding the section: a user who came here to
//! change a key should learn that the feature is absent, not that the page is.
//!
//! The page is searchable by label, hint and key. The query is app-owned
//! (`SettingsUiState::shortcuts_search`) so a rebuild each frame does not drop
//! it. Each row puts its chord in one grouped key-chip pill and a trailing
//! trash action; the action is honest — it reports that remapping is absent
//! instead of silently deleting the binding.

use super::super::model::{
    ActionModel, ActionStyle, PageModel, PageSearch, RowModel, SectionModel,
};
use super::super::state::{SettingsAction, SettingsUiState, StatusKind};
use super::unavailable_row;
use goble_ui::shortcut_platform::ShortcutPlatform;

/// The sentence the trash affordance reports. It is one constant so the page,
/// the dispatch and the tests say exactly the same thing.
pub const REMAP_UNAVAILABLE: &str = "Remapping is not available in this build.";

/// One chord, with the key caps the row's control draws.
struct Binding {
    keys: &'static [&'static str],
    label: &'static str,
    hint: &'static str,
}

/// The bindings the app answers today. This is a report, not a source of truth:
/// the root view owns the actual dispatch; the list is kept beside the pages so
/// it is checked when a chord changes.
const BINDINGS: &[Binding] = &[
    Binding {
        keys: &["⌘", "K"],
        label: "Keyboard shortcuts",
        hint: "Show every keyboard shortcut.",
    },
    Binding {
        keys: &["⌘", "⇧", "E"],
        label: "Expand / collapse file tree",
        hint: "Fold or unfold the whole Files tree.",
    },
    Binding {
        keys: &["⌘", "Space"],
        label: "Split right",
        hint: "Split the active pane to the right.",
    },
    Binding {
        keys: &["⌘", "⇧", "D"],
        label: "Split down",
        hint: "Split the active pane downward.",
    },
    Binding {
        keys: &["⌘", "W"],
        label: "Close pane",
        hint: "Close the active pane.",
    },
    Binding {
        keys: &["⌘", "⇧", "W"],
        label: "Workflow runs",
        hint: "Show or hide the workflow runs view in this pane.",
    },
    Binding {
        keys: &["⌘", "N"],
        label: "New conversation",
        hint: "Start a conversation in the active pane.",
    },
    Binding {
        keys: &["⌘", "⇧", "N"],
        label: "Open SSH host",
        hint: "Open the saved-host picker.",
    },
    Binding {
        keys: &["⌘", "⇧", "L"],
        label: "Window layout",
        hint: "Cycle BSP, stack, floating and carousel.",
    },
    Binding {
        keys: &["⌘", ","],
        label: "Settings",
        hint: "Open the Settings sheet here.",
    },
    Binding {
        keys: &["⌘", "Enter"],
        label: "Agent view",
        hint: "Toggle the agent view or shell.",
    },
    Binding {
        keys: &["⌘", "⇧", "Enter"],
        label: "Queue prompt",
        hint: "Queue a prompt for the running turn.",
    },
    Binding {
        keys: &["Esc"],
        label: "Back",
        hint: "Step back one level in this page.",
    },
];

impl Binding {
    /// The chord caps this platform draws: `⌘ K` / `⌘ ⇧ D` on macOS,
    /// `Ctrl K` / `Ctrl Shift D` on Linux and Windows.
    fn display_keys(&self, platform: ShortcutPlatform) -> Vec<String> {
        platform.keys(self.keys)
    }
}

/// The names a user is likely to type for a key, after the glyph itself
/// (`cmd`, `shift`, `enter`). Both platforms' words map to the same aliases so
/// a search works whichever spelling the user knows.
fn key_names(key: &str) -> &'static [&'static str] {
    match key {
        "⌘" | "Ctrl" => &["cmd", "command", "ctrl", "control"],
        "⇧" | "Shift" => &["shift"],
        "⌥" | "Alt" => &["option", "alt"],
        "⌃" => &["control", "ctrl"],
        "Enter" | "↵" => &["enter", "return"],
        "Esc" => &["escape"],
        _ => &[],
    }
}

/// Every contiguous spelling of a chord: the glyphs, and the combinations that
/// replace any key with one of its names (`⌘ ⇧ N`, `cmd shift n`, ...).
fn chord_spellings(keys: &[&str]) -> Vec<String> {
    let mut spellings = vec![String::new()];
    for key in keys {
        let mut next = Vec::new();
        for prefix in &spellings {
            for spelling in std::iter::once(*key).chain(key_names(key).iter().copied()) {
                if prefix.is_empty() {
                    next.push(spelling.to_string());
                } else {
                    next.push(format!("{prefix} {spelling}"));
                }
            }
        }
        spellings = next;
    }
    spellings
}

/// Whether a binding matches the page's query. The query is checked against the
/// label, the hint and every spelling of the chord — canonical glyphs and the
/// platform's own wording — case-insensitively; an empty query matches every
/// binding.
fn binding_matches(query: &str, binding: &Binding, platform: ShortcutPlatform) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let display = binding.display_keys(platform);
    let display_refs: Vec<&str> = display.iter().map(String::as_str).collect();
    let mut haystacks = vec![
        binding.label.to_lowercase(),
        binding.hint.to_lowercase(),
        binding.keys.join(" ").to_lowercase(),
        binding.keys.join("+").to_lowercase(),
        binding.keys.join("").to_lowercase(),
        display.join(" ").to_lowercase(),
        display.join("+").to_lowercase(),
        display.join("").to_lowercase(),
    ];
    haystacks.extend(
        chord_spellings(binding.keys)
            .into_iter()
            .chain(chord_spellings(&display_refs))
            .map(|spelling| spelling.to_lowercase()),
    );
    haystacks.iter().any(|haystack| haystack.contains(&query))
}

/// The row that says no binding matched, so a search never renders as a blank
/// page under its heading.
fn empty_row(query: &str) -> RowModel {
    RowModel::new(
        "shortcuts-empty",
        format!("No shortcuts match “{}”", query.trim()),
        "Search checks labels, descriptions and chords.",
    )
    .with_status(StatusKind::Muted, "Clear the search to see every binding.")
}

pub fn page(state: &SettingsUiState) -> PageModel {
    page_for(state, ShortcutPlatform::CURRENT)
}

/// The page rendered with an explicit shortcut platform, so tests can prove
/// both the macOS and the non-macOS labels on any build host.
pub(crate) fn page_for(state: &SettingsUiState, platform: ShortcutPlatform) -> PageModel {
    let query = state.shortcuts_search.trim().to_string();
    let mut section = SectionModel::new("bindings", "Keyboard");
    let mut matched = 0usize;
    for binding in BINDINGS {
        if !binding_matches(&query, binding, platform) {
            continue;
        }
        matched += 1;
        let keys = state
            .shortcuts
            .get(binding.label)
            .cloned()
            .unwrap_or_else(|| binding.display_keys(platform));
        let remap = ActionModel::new(
            "Remove this custom chord.",
            SettingsAction::ShortcutRemap(format!("shortcut.{}", binding.label)),
        )
        .with_icon("trash")
        .with_ghost();
        let add = ActionModel::new(
            "Add a shortcut",
            SettingsAction::ShortcutAdd(format!("shortcut.{}", binding.label)),
        )
        .with_icon("plus")
        .with_ghost();
        if state.shortcuts_recording.as_deref() == Some(binding.label) {
            // Recording happens in the row's own control: the same segment
            // shows the pressed chord and a cancel, not a second row.
            let cancel = ActionModel::new("Cancel recording", SettingsAction::ShortcutCancel)
                .with_icon("x")
                .with_ghost();
            let recorded = if state.shortcuts_recorded.is_empty() {
                vec!["Press a chord…".to_string()]
            } else {
                state.shortcuts_recorded.clone()
            };
            section = section.with_row(
                RowModel::new(format!("shortcut.{}", binding.label), binding.label, "")
                    .key_chips(recorded, Some(cancel)),
            );
        } else {
            section = section.with_row(
                RowModel::new(format!("shortcut.{}", binding.label), binding.label, "")
                    .key_chips_with_add(keys, Some(remap), Some(add)),
            );
        }
    }
    if matched == 0 {
        section = section.with_row(empty_row(&query));
    }
    PageModel::new(vec![
        section,
        SectionModel::new("shortcuts-unavailable", "Not in this build")
            .with_row(unavailable_row(
                "remap",
                "Remap a shortcut",
                "Choose a new chord for an action.",
                "keybinding remapping is not available",
            ))
            .with_row(unavailable_row(
                "shortcut-conflicts",
                "Resolve a conflict",
                "See which action wins on a chord.",
                "remapping is not available",
            )),
    ])
    .with_search(PageSearch::shortcuts(
        state.shortcuts_search.clone(),
        state.shortcuts_search_focused,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::settings::model::ControlModel;
    use crate::ui::settings::render;
    use crate::ui::settings::state::SettingsActions;
    use goble_ui::elements::{AppContext, Element};
    use goble_ui::geometry::vec2f;
    use goble_ui::test_util::render_element;

    fn binding_rows(model: &PageModel) -> Vec<&RowModel> {
        model
            .sections
            .iter()
            .find(|section| section.id == "bindings")
            .expect("the bindings section")
            .rows
            .iter()
            .collect()
    }

    fn drawn_text(model: &PageModel) -> Vec<String> {
        let state = SettingsUiState::default();
        let actions = SettingsActions::new(|_| {});
        let app = AppContext::default();
        let mut page: Box<dyn Element> = render::render_page(&app, model, &state, &actions);
        render_element(&mut page, vec2f(900.0, 2400.0), &app)
            .into_iter()
            .filter_map(|command| match command {
                goble_ui::render::RenderCommand::DrawText { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn search_filters_the_binding_rows_by_label_hint_and_key() {
        let mut state = SettingsUiState::default();

        state.shortcuts_search = "file tree".to_string();
        let model = page(&state);
        let labels: Vec<&str> = binding_rows(&model)
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(
            labels,
            vec!["Expand / collapse file tree"],
            "the query is app-owned and filters"
        );

        // The hint is searchable too.
        state.shortcuts_search = "active pane".to_string();
        let model = page(&state);
        let labels: Vec<&str> = binding_rows(&model)
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert!(labels.contains(&"Split right"), "labels: {labels:?}");
        assert!(labels.contains(&"Close pane"), "labels: {labels:?}");

        // So is the chord, in glyphs and in the user's own spelling.
        state.shortcuts_search = "⌘ ⇧ W".to_string();
        let model = page(&state);
        let labels: Vec<&str> = binding_rows(&model)
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(labels, vec!["Workflow runs"]);
        state.shortcuts_search = "cmd shift n".to_string();
        let model = page(&state);
        let labels: Vec<&str> = binding_rows(&model)
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(labels, vec!["Open SSH host"]);

        // No match still draws the heading and says why the card is empty.
        state.shortcuts_search = "no such shortcut".to_string();
        let model = page(&state);
        assert_eq!(binding_rows(&model).len(), 1);
        assert_eq!(binding_rows(&model)[0].id, "shortcuts-empty");
        assert!(drawn_text(&model)
            .iter()
            .any(|text| text.contains("No shortcuts match")));

        // The search field itself is part of the page model and survives the
        // per-frame rebuild with the query intact.
        let search = model.search.as_ref().expect("the page has a search");
        assert_eq!(search.value, "no such shortcut");
        assert_eq!(search.placeholder, "Search shortcuts...");
    }

    #[test]
    fn platform_labels_map_command_to_ctrl_off_macos_and_keep_glyphs_on_macos() {
        let state = SettingsUiState::default();
        let keys_of = |platform: ShortcutPlatform, id: &str| -> Vec<String> {
            let model = page_for(&state, platform);
            let row = binding_rows(&model)
                .into_iter()
                .find(|row| row.id == id)
                .unwrap_or_else(|| panic!("{id:?} row"));
            match &row.control {
                ControlModel::KeyChips { keys, .. } => keys.clone(),
                other => panic!("{id:?} is key chips, got {other:?}"),
            }
        };

        for (id, mac, other) in [
            (
                "shortcut.Keyboard shortcuts",
                vec!["⌘", "K"],
                vec!["Ctrl", "K"],
            ),
            (
                "shortcut.Split down",
                vec!["⌘", "⇧", "D"],
                vec!["Ctrl", "Shift", "D"],
            ),
            (
                "shortcut.Split right",
                vec!["⌘", "Space"],
                vec!["Ctrl", "Space"],
            ),
            (
                "shortcut.New conversation",
                vec!["⌘", "N"],
                vec!["Ctrl", "N"],
            ),
            ("shortcut.Settings", vec!["⌘", ","], vec!["Ctrl", ","]),
            (
                "shortcut.Agent view",
                vec!["⌘", "Enter"],
                vec!["Ctrl", "Enter"],
            ),
        ] {
            assert_eq!(
                keys_of(ShortcutPlatform::MacOs, id),
                mac.into_iter().map(str::to_string).collect::<Vec<_>>(),
                "macOS keeps the Command glyph for {id:?}"
            );
            assert_eq!(
                keys_of(ShortcutPlatform::Other, id),
                other.into_iter().map(str::to_string).collect::<Vec<_>>(),
                "non-macOS spells the modifier Ctrl for {id:?}"
            );
        }

        // Search understands both the glyph spelling and the non-mac wording on
        // either platform.
        for (platform, query) in [
            (ShortcutPlatform::MacOs, "⌘ ⇧ W"),
            (ShortcutPlatform::MacOs, "ctrl shift w"),
            (ShortcutPlatform::Other, "⌘ ⇧ W"),
            (ShortcutPlatform::Other, "ctrl shift w"),
        ] {
            let mut state = SettingsUiState::default();
            state.shortcuts_search = query.to_string();
            let model = page_for(&state, platform);
            let labels: Vec<&str> = binding_rows(&model)
                .iter()
                .map(|row| row.label.as_str())
                .collect();
            assert_eq!(
                labels,
                vec!["Workflow runs"],
                "{platform:?} search {query:?}"
            );
        }
    }

    #[test]
    fn a_binding_row_groups_its_keys_and_carries_the_honest_trash_action() {
        let state = SettingsUiState::default();
        let model = page(&state);
        let row = binding_rows(&model)
            .into_iter()
            .find(|row| row.id == "shortcut.Keyboard shortcuts")
            .expect("the keyboard-shortcuts row");
        match &row.control {
            ControlModel::KeyChips { keys, action, .. } => {
                assert_eq!(
                    keys,
                    &ShortcutPlatform::CURRENT.keys(&["⌘", "K"]),
                    "the row draws this platform's chord"
                );
                let action = action.as_ref().expect("the trailing trash action");
                assert_eq!(action.icon, Some("trash"));
                assert_eq!(action.style, ActionStyle::Ghost);
                assert_eq!(
                    action.action,
                    SettingsAction::ShortcutRemap("shortcut.Keyboard shortcuts".to_string())
                );
            }
            other => panic!("a binding row is a key-chip control, got {other:?}"),
        }

        // The chips are drawn as one grouped chord, and the trash icon with it.
        let commands = {
            let actions = SettingsActions::new(|_| {});
            let app = AppContext::default();
            let mut page: Box<dyn Element> = render::render_page(&app, &model, &state, &actions);
            render_element(&mut page, vec2f(900.0, 2400.0), &app)
        };
        let expected_chips = ShortcutPlatform::CURRENT.chips(&["⌘", "K"]);
        assert!(commands.iter().any(|command| matches!(
            command,
            goble_ui::render::RenderCommand::DrawText { text, .. } if *text == expected_chips
        )));
        assert!(commands.iter().any(|command| matches!(
            command,
            goble_ui::render::RenderCommand::DrawIcon { name, .. } if name == "trash-02"
        )));
    }

    /// Recording happens in the binding's own control, not a second row.
    #[test]
    fn the_shortcut_recorder_is_inline_with_its_binding() {
        let mut state = SettingsUiState::default();
        state.shortcuts_recording = Some("Keyboard shortcuts".to_string());
        let mut recorded = ShortcutPlatform::CURRENT.keys(&["⌘"]);
        recorded.push("K".to_string());
        state.shortcuts_recorded = recorded;
        let model = page(&state);
        let rows = binding_rows(&model);
        let first = rows.first().expect("a binding row");
        assert_eq!(first.label, "Keyboard shortcuts");
        match &first.control {
            ControlModel::KeyChips {
                keys,
                action,
                add_action,
            } => {
                assert_eq!(keys, &ShortcutPlatform::CURRENT.keys(&["⌘", "K"]));
                assert!(action.is_some(), "the cancel x is in the same segment");
                assert!(add_action.is_none(), "no add action while recording");
            }
            other => panic!("the row is not key chips: {other:?}"),
        }
        assert_eq!(rows.len(), BINDINGS.len(), "no separate recording row");
    }
}
