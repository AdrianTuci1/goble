//! The composer's model selector: one app-standard popover anchored to the
//! model chip in the input's footer.
//!
//! The popover is a [`PopupMenu`] in [`PopupMenuStyle::popover`] — the same
//! rounded 12 casing, hairline border, soft shadow, hover band, section labels
//! and 14/12 type scale as the approval-mode popover. The composer chip shows
//! only the model name; every other choice lives in this one casing:
//!
//! - **Root**: the first stage is the small three-row menu — **Model** and
//!   **Reasoning level** (each with its current value and a chevron) and the
//!   **Teamwork** row with the shared round switch. The switch toggles in
//!   place, so it never opens a stage of its own.
//! - **Model**: the providers the pane can run, each heading followed by its
//!   models, with a Back row returning to the root. The model in force carries
//!   the trailing check.
//! - **Reasoning level**: the selected model's thinking levels under a
//!   **Reasoning level** heading, the level in force checked, and a Back row
//!   returning to the root.
//!
//! The tree is rebuilt every frame, so the stage, the selection and the
//! keyboard highlight live in the app-owned [`ModelTrayState`]. A taken model is
//! reported to the host as its flat index in the catalogue the app handed over
//! (the same order the app resolves ids in), and a taken level as the harness's
//! own level id. The Teamwork switch reports the new value to the host, which
//! persists it and hands the same value back on the next frame.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::{
    popover, Element, PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuStyle,
};

/// The label the composer's model popover registers under in the window's
/// shared open-menu state.
pub const MODEL_TRAY_MENU_ID: &str = "composer.model";

/// The old model list cap, kept as a public constant for hosts that referenced
/// it. The standard popover scrolls by the window height, not a fixed row count.
pub const MODEL_TRAY_ROWS: usize = 8;

/// The first-stage menu is a small settings-style card (the reference's 240pt
/// root menu widened just enough for the Teamwork description); the model list
/// keeps the standard popover width. Both use the same casing, radius and type.
const MODEL_MENU_ROOT_WIDTH: f32 = 280.0;

/// One provider a pane can run, as the popover recognises it: the name its
/// section heading shows and the models that provider runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelTrayHarness {
    /// The provider/harness id the models belong to (`deepseek`, `anthropic`,
    /// `goble`, …).
    pub harness: String,
    pub label: String,
    pub models: Vec<ModelTrayModel>,
}

impl ModelTrayHarness {
    pub fn new(harness: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            harness: harness.into(),
            label: label.into(),
            models: Vec::new(),
        }
    }

    pub fn with_models(mut self, models: Vec<ModelTrayModel>) -> Self {
        self.models = models;
        self
    }
}

/// One model in a provider's group: the id a turn runs on, the label the row
/// shows, and the thinking levels the model accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelTrayModel {
    pub id: String,
    pub name: String,
    pub thinking: Vec<String>,
}

impl ModelTrayModel {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            thinking: Vec::new(),
        }
    }

    pub fn with_thinking(mut self, levels: Vec<String>) -> Self {
        self.thinking = levels;
        self
    }

    /// The level the popover falls back to: the first one the model offers, so
    /// a pick is always one the harness runs.
    pub fn default_level(&self) -> String {
        self.thinking.first().cloned().unwrap_or_default()
    }
}

/// What a thinking level is called in the popover. The harness reports the ids
/// it runs; the row spells them the way a person reads them.
pub fn level_label(level: &str) -> String {
    match level {
        "off" => "Off".to_string(),
        "on" => "On".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}

/// Which stage of the one casing is showing. `Root` is the first-stage menu
/// (Model, Reasoning level, Teamwork); `Model` is the provider/model selector;
/// `Effort` is the reasoning-level chooser. The old enum names are kept so
/// every host and preview that sets a pane keeps compiling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelTrayPane {
    #[default]
    Root,
    Model,
    Effort,
}

impl ModelTrayPane {
    /// Whether this stage drills down from the root menu (both destinations
    /// carry a Back row; the root does not).
    fn is_drilled(self) -> bool {
        self != Self::Root
    }
}

/// The app-owned selection and stage the popover and its key router share.
#[derive(Clone, Debug, Default)]
pub struct ModelTrayState {
    /// The stage in force. A root cell opens `Model` or `Effort`; Back (or
    /// Escape in a drilled stage) returns to the root menu.
    pub pane: ModelTrayPane,
    /// Legacy scratch kept for hosts that seeded the old card.
    pub cell: usize,
    pub cell_active: bool,
    /// The flat index of the model the pointer/keyboard last landed on.
    pub row: usize,
    pub provider: usize,
    pub provider_offset: f32,
    pub model_offset: f32,
    pub effort_offset: f32,
    /// Legacy filter scratch kept for hosts that referenced it.
    pub search: String,
    /// The app-owned Teamwork value the row draws.
    pub teamwork: bool,
    /// The index of the thinking level the pointer/keyboard last landed on.
    pub level: usize,
    /// Whether the card has been placed on the pane's own model yet.
    pub seeded: bool,
    /// The highlighted row, shared across the per-frame rebuild so Up/Down
    /// keeps moving from where the previous key left it.
    pub highlight: Rc<RefCell<Option<usize>>>,
}

impl ModelTrayState {
    pub fn pane(&self) -> ModelTrayPane {
        self.pane
    }

    /// Place the card on the root menu, on the pane's model and level. Called
    /// once per open, so every open starts on the first stage again.
    pub fn seed(&mut self, harnesses: &[ModelTrayHarness], model: &str, level: &str) {
        let flat = flat_models(harnesses);
        self.pane = ModelTrayPane::Root;
        self.cell = 0;
        self.cell_active = false;
        self.search.clear();
        self.model_offset = 0.0;
        self.effort_offset = 0.0;
        self.row = flat
            .iter()
            .position(|candidate| candidate.id == model)
            .unwrap_or(0);
        self.provider = flat
            .get(self.row)
            .and_then(|candidate| {
                harnesses
                    .iter()
                    .position(|group| group.harness == candidate.harness)
            })
            .unwrap_or(0);
        self.level = flat
            .iter()
            .find(|candidate| candidate.id == model)
            .and_then(|candidate| candidate.thinking.iter().position(|one| one == level))
            .unwrap_or(0);
        self.seeded = true;
        *self.highlight.borrow_mut() = None;
    }

    /// Keep the selected indices inside the catalogue, which can change
    /// between frames.
    pub fn clamp(&mut self, harnesses: &[ModelTrayHarness], model: &str) {
        let flat = flat_models(harnesses);
        self.row = self.row.min(flat.len().saturating_sub(1));
        self.provider = self.provider.min(harnesses.len().saturating_sub(1));
        let levels = model_by_id(harnesses, model)
            .map(|model| model.thinking.len())
            .unwrap_or(0);
        self.level = self.level.min(levels.saturating_sub(1));
        if levels == 0 {
            self.level = 0;
        }
    }

    /// How many thinking levels the current model offers.
    pub fn level_count(&self, harnesses: &[ModelTrayHarness]) -> usize {
        flat_models(harnesses)
            .get(self.row)
            .map(|model| model.thinking.len())
            .unwrap_or(0)
    }

    /// The model the selection is on, when the list still holds it.
    pub fn model_at<'a>(&self, harnesses: &'a [ModelTrayHarness]) -> Option<&'a ModelTrayModel> {
        let flat = flat_models(harnesses);
        let id = flat.get(self.row)?.id.as_str();
        model_by_id(harnesses, id)
    }

    /// The thinking level the selection is on, named by the id the harness
    /// reports. Empty when the model offers none — a row that takes nothing.
    pub fn level_at(&self, harnesses: &[ModelTrayHarness]) -> String {
        self.model_at(harnesses)
            .and_then(|model| model.thinking.get(self.level))
            .cloned()
            .unwrap_or_default()
    }
}

/// A model in the catalogue flattened across providers, in the order the
/// popover lists and the host resolves them.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FlatModel {
    id: String,
    name: String,
    thinking: Vec<String>,
    harness: String,
    label: String,
}

fn flat_models(harnesses: &[ModelTrayHarness]) -> Vec<FlatModel> {
    harnesses
        .iter()
        .flat_map(|group| {
            group.models.iter().map(move |model| FlatModel {
                id: model.id.clone(),
                name: model.name.clone(),
                thinking: model.thinking.clone(),
                harness: group.harness.clone(),
                label: group.label.clone(),
            })
        })
        .collect()
}

fn model_by_id<'a>(harnesses: &'a [ModelTrayHarness], id: &str) -> Option<&'a ModelTrayModel> {
    harnesses
        .iter()
        .flat_map(|group| group.models.iter())
        .find(|model| model.id == id)
}

/// The provider glyph a group/model row carries, where the app knows one.
fn provider_icon(harness: &str) -> &'static str {
    match harness {
        "antigravity" => "harness-antigravity",
        "anthropic" | "claude" => "harness-claude",
        "openai" | "codex" => "harness-codex",
        "google" | "gemini" => "harness-gemini",
        "deepseek" => "sparkle",
        "goble" => "harness-goble",
        _ => "plug",
    }
}

/// What a popover row does when taken. Section headings carry no action.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RowAction {
    /// Open the provider/model selector from the root menu.
    OpenModel,
    /// Open the reasoning-level chooser from the root menu.
    OpenLevel,
    /// Pick a model by flat catalogue index; the chip updates and the popover
    /// closes.
    Model(usize),
    /// Pick a thinking level, named by the harness id; the popover closes.
    Level(String),
    /// Return from a drilled stage to the root menu.
    Back,
    /// Flip the app-owned Teamwork mode in place.
    Teamwork,
}

/// The callback bundle both the pointer (menu `on_select`) and the keyboard
/// (the composer's key router) run, so the two input paths cannot disagree.
#[derive(Clone)]
struct TrayActions {
    open: Rc<RefCell<bool>>,
    state: Rc<RefCell<ModelTrayState>>,
    highlight: Rc<RefCell<Option<usize>>>,
    on_select_model: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_select_level: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_toggle_teamwork: Option<Rc<RefCell<dyn FnMut(bool) + 'static>>>,
}

impl TrayActions {
    /// Run one row and leave the menu in the state that action means. A root
    /// cell drills in, Back returns to the root, Teamwork stays put, and a model
    /// or level pick updates the chip and puts the popover away. Returns `true`
    /// when the panel stays up.
    fn take(&self, action: Option<&RowAction>) -> bool {
        match action {
            Some(RowAction::OpenModel) => {
                self.state.borrow_mut().pane = ModelTrayPane::Model;
                *self.highlight.borrow_mut() = None;
                true
            }
            Some(RowAction::OpenLevel) => {
                self.state.borrow_mut().pane = ModelTrayPane::Effort;
                *self.highlight.borrow_mut() = None;
                true
            }
            Some(RowAction::Model(row)) => {
                {
                    let mut state = self.state.borrow_mut();
                    state.row = *row;
                    state.level = 0;
                    state.pane = ModelTrayPane::Root;
                }
                *self.highlight.borrow_mut() = None;
                if let Some(cb) = self.on_select_model.as_ref() {
                    (cb.borrow_mut())(*row);
                }
                *self.open.borrow_mut() = false;
                false
            }
            Some(RowAction::Level(level)) => {
                if let Some(cb) = self.on_select_level.as_ref() {
                    (cb.borrow_mut())(level.clone());
                }
                self.state.borrow_mut().pane = ModelTrayPane::Root;
                *self.open.borrow_mut() = false;
                *self.highlight.borrow_mut() = None;
                false
            }
            Some(RowAction::Back) => {
                self.state.borrow_mut().pane = ModelTrayPane::Root;
                *self.highlight.borrow_mut() = None;
                true
            }
            Some(RowAction::Teamwork) => {
                let checked = {
                    let mut state = self.state.borrow_mut();
                    state.teamwork = !state.teamwork;
                    state.teamwork
                };
                if let Some(cb) = self.on_toggle_teamwork.as_ref() {
                    (cb.borrow_mut())(checked);
                }
                true
            }
            None => true,
        }
    }
}

/// Build the popover's rows and their actions from the catalogue and stage.
/// The two vectors share an index, so the standard menu's row index maps
/// straight to the action the app wired.
fn popover_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
    pane: ModelTrayPane,
    teamwork: bool,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    match pane {
        ModelTrayPane::Root => root_rows(harnesses, current_model, current_level, teamwork),
        ModelTrayPane::Model => model_rows(harnesses, current_model),
        ModelTrayPane::Effort => level_rows(harnesses, current_model, current_level),
    }
}

/// The model's display name, falling back to the host id while the catalogue
/// does not hold it.
fn current_model_name(harnesses: &[ModelTrayHarness], current_model: &str) -> String {
    model_by_id(harnesses, current_model)
        .map(|model| model.name.clone())
        .unwrap_or_else(|| current_model.to_string())
}

/// The current level's display value on the root cell. A model that offers no
/// levels says so honestly instead of inventing an effort.
fn current_level_value(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
) -> String {
    let Some(model) = model_by_id(harnesses, current_model) else {
        return "Default".to_string();
    };
    if model.thinking.is_empty() {
        return "None".to_string();
    }
    if current_level.trim().is_empty() {
        return "Default".to_string();
    }
    if model.thinking.iter().any(|level| level == current_level) {
        level_label(current_level)
    } else {
        "Default".to_string()
    }
}

/// Stage one: the small menu that routes to Model, Reasoning level, or flips
/// Teamwork in place. The two destination cells carry their current values and
/// a trailing chevron, the way the reference's root menu does.
fn root_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
    teamwork: bool,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    let mut items = Vec::new();
    let mut actions = Vec::new();

    items.push(
        PopupMenuItem::new("Model")
            .with_trailing(current_model_name(harnesses, current_model))
            .with_chevron()
            .with_keep_open(),
    );
    actions.push(Some(RowAction::OpenModel));

    items.push(
        PopupMenuItem::new("Reasoning level")
            .with_trailing(current_level_value(harnesses, current_model, current_level))
            .with_chevron()
            .with_keep_open(),
    );
    actions.push(Some(RowAction::OpenLevel));

    items.push(
        PopupMenuItem::new("Teamwork")
            .with_description("Let agents coordinate on shared tasks")
            .with_trailing(if teamwork { "On" } else { "Off" })
            .with_switch(teamwork)
            .with_keep_open(),
    );
    actions.push(Some(RowAction::Teamwork));

    (items, actions)
}

/// Stage two: Back and the providers/models the pane can run.
fn model_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    let mut items = Vec::new();
    let mut actions = Vec::new();
    items.push(
        PopupMenuItem::new("Back")
            .with_icon("chevron-left")
            .with_keep_open(),
    );
    actions.push(Some(RowAction::Back));

    let groups: Vec<&ModelTrayHarness> = harnesses
        .iter()
        .filter(|group| !group.models.is_empty())
        .collect();
    if groups.is_empty() {
        items.push(
            PopupMenuItem::new("No models configured")
                .with_separator_before()
                .as_header(),
        );
        actions.push(None);
        return (items, actions);
    }

    items.push(
        PopupMenuItem::new("Models")
            .with_separator_before()
            .as_header(),
    );
    actions.push(None);
    let mut flat = 0usize;
    for group in groups {
        // A provider heading with its glyph is the popover's section label.
        items.push(
            PopupMenuItem::new(group.label.clone())
                .with_icon(provider_icon(&group.harness))
                .as_header(),
        );
        actions.push(None);
        for model in &group.models {
            items.push(
                PopupMenuItem::new(model.name.clone())
                    .with_icon(provider_icon(&group.harness))
                    .selected_if(model.id == current_model),
            );
            actions.push(Some(RowAction::Model(flat)));
            flat += 1;
        }
    }
    (items, actions)
}

/// Stage two: Back and the current model's reasoning levels.
fn level_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    let mut items = Vec::new();
    let mut actions = Vec::new();

    items.push(
        PopupMenuItem::new("Back")
            .with_icon("chevron-left")
            .with_keep_open(),
    );
    actions.push(Some(RowAction::Back));

    let levels: Vec<String> = model_by_id(harnesses, current_model)
        .map(|model| model.thinking.clone())
        .unwrap_or_default();
    if levels.is_empty() {
        items.push(
            PopupMenuItem::new("No reasoning levels for this model")
                .with_separator_before()
                .as_header(),
        );
        actions.push(None);
    } else {
        items.push(
            PopupMenuItem::new("Reasoning level")
                .with_separator_before()
                .as_header(),
        );
        actions.push(None);
        for level in levels {
            items.push(PopupMenuItem::new(level_label(&level)).selected_if(level == current_level));
            actions.push(Some(RowAction::Level(level)));
        }
    }
    (items, actions)
}

/// The composer-level key router for the popover. The composer's editor sits
/// before the footer in the event tree, so an open popover has to take its keys
/// before the editor sees them.
#[derive(Clone)]
struct ModelKeyRouter {
    items: Rc<Vec<PopupMenuItem>>,
    actions: Rc<Vec<Option<RowAction>>>,
    open: Rc<RefCell<bool>>,
    keys_enabled: bool,
    highlight: Rc<RefCell<Option<usize>>>,
    state: Rc<RefCell<ModelTrayState>>,
    tray: TrayActions,
}

impl ModelKeyRouter {
    fn first_selectable(&self) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item.selected && item.is_selectable())
            .or_else(|| self.items.iter().position(PopupMenuItem::is_selectable))
    }

    fn take(&self, index: usize) {
        let action = self
            .actions
            .get(index)
            .and_then(|action| action.as_ref())
            .cloned();
        let _ = self.tray.take(action.as_ref());
    }

    fn handle_key(&self, event: &crate::event::DispatchedEvent) -> bool {
        if !self.keys_enabled || !*self.open.borrow() {
            return false;
        }
        let crate::event::DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        let len = self.items.len();
        match key.as_str() {
            "ArrowDown" | "ArrowUp" => {
                if len == 0 {
                    return true;
                }
                let current = self
                    .highlight
                    .borrow()
                    .or_else(|| self.first_selectable())
                    .unwrap_or(0)
                    .min(len - 1);
                let delta = if key == "ArrowDown" { 1 } else { -1 };
                let mut index = current;
                for _ in 0..len {
                    index = (index as isize + delta).rem_euclid(len as isize) as usize;
                    if self.items[index].is_selectable() {
                        *self.highlight.borrow_mut() = Some(index);
                        break;
                    }
                }
                true
            }
            "Home" | "End" => {
                if len == 0 {
                    return true;
                }
                let range: Vec<usize> = if key == "Home" {
                    (0..len).collect()
                } else {
                    (0..len).rev().collect()
                };
                if let Some(index) = range
                    .into_iter()
                    .find(|index| self.items[*index].is_selectable())
                {
                    *self.highlight.borrow_mut() = Some(index);
                }
                true
            }
            "Enter" => {
                let index = self.highlight.borrow().or_else(|| self.first_selectable());
                if let Some(index) = index {
                    if self
                        .items
                        .get(index)
                        .is_some_and(PopupMenuItem::is_selectable)
                    {
                        self.take(index);
                    }
                }
                true
            }
            "Escape" => {
                // A drilled stage backs out to the root menu first; another
                // Escape (or Escape on the root) puts the popover away.
                let mut state = self.state.borrow_mut();
                if state.pane.is_drilled() {
                    state.pane = ModelTrayPane::Root;
                    *self.highlight.borrow_mut() = None;
                } else {
                    *self.open.borrow_mut() = false;
                }
                true
            }
            _ => false,
        }
    }
}

/// What a pane hands a composer: the catalogue, the current selection, the
/// open flag the chip toggles, and the callbacks a taken row reports to.
///
/// The chip and the popover are rebuilt every frame, so the open flag lives
/// with the app and the popover is rebuilt from this handle each frame.
#[derive(Clone)]
pub struct ComposerModelTray {
    pub harnesses: Rc<Vec<ModelTrayHarness>>,
    /// The app-owned stage, selection and highlight scratch.
    pub state: Rc<RefCell<ModelTrayState>>,
    /// Whether the popover is open. The model control toggles it.
    pub open: Rc<RefCell<bool>>,
    /// The model the pane runs and the thinking level in force, so the popover
    /// opens with both marked.
    pub model: String,
    pub level: String,
    pub credential_source: Option<String>,
    /// The app's persisted Teamwork mode and the callback the row reports.
    pub teamwork: bool,
    pub on_toggle_teamwork: Option<Rc<RefCell<dyn FnMut(bool) + 'static>>>,
    /// The Overview height cap for the host window.
    pub max_height: f32,
    /// A taken model: its flat index in the catalogue.
    pub on_select_model: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// A taken thinking level, named by the id its harness reports.
    pub on_select_level: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    /// The shared keyboard router the composer asks before its editor sees a
    /// key. It is wired when the popover is built.
    key_router: Rc<RefCell<Option<ModelKeyRouter>>>,
}

impl ComposerModelTray {
    pub fn new(
        harnesses: Vec<ModelTrayHarness>,
        state: Rc<RefCell<ModelTrayState>>,
        open: Rc<RefCell<bool>>,
    ) -> Self {
        Self {
            harnesses: Rc::new(harnesses),
            state,
            open,
            model: String::new(),
            level: String::new(),
            credential_source: None,
            teamwork: false,
            on_toggle_teamwork: None,
            max_height: popover::MAX_HEIGHT,
            on_select_model: None,
            on_select_level: None,
            key_router: Rc::new(RefCell::new(None)),
        }
    }

    pub fn with_current(mut self, model: impl Into<String>, level: impl Into<String>) -> Self {
        self.model = model.into();
        self.level = level.into();
        self
    }

    /// The model catalogue this tray draws, in selection order.
    pub fn harnesses(&self) -> &[ModelTrayHarness] {
        &self.harnesses
    }

    /// Kept for hosts that still publish the credential source.
    pub fn with_credential_source(mut self, source: Option<String>) -> Self {
        self.credential_source = source;
        self
    }

    /// Seed the Teamwork row from the app's persisted mode.
    pub fn with_teamwork(mut self, teamwork: bool) -> Self {
        self.teamwork = teamwork;
        self
    }

    /// Report a Teamwork toggle to the host, which persists it and hands the
    /// same value back on the next frame.
    pub fn with_on_toggle_teamwork<F: FnMut(bool) + 'static>(mut self, callback: F) -> Self {
        self.on_toggle_teamwork = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Cap the popover at the host window's Overview max height.
    pub fn with_max_height(mut self, height: f32) -> Self {
        self.max_height = height.max(popover::MIN_MAX_HEIGHT);
        self
    }

    pub fn with_on_select_model<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_select_model = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_select_level<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_select_level = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The chip wrapped in the standard popover it opens: one app popover,
    /// anchored above the chip, clamped inside the window.
    pub fn popup(&self, trigger: Box<dyn Element>) -> Box<dyn Element> {
        self.popup_with_keys(trigger, true, None)
    }

    fn actions(&self) -> TrayActions {
        let highlight = self.state.borrow().highlight.clone();
        TrayActions {
            open: Rc::clone(&self.open),
            state: Rc::clone(&self.state),
            highlight,
            on_select_model: self.on_select_model.clone(),
            on_select_level: self.on_select_level.clone(),
            on_toggle_teamwork: self.on_toggle_teamwork.clone(),
        }
    }

    /// The popover with the keyboard gate the composer's focus state sets and
    /// an optional action the trigger runs when it opens (focusing the pane).
    pub fn popup_with_keys(
        &self,
        trigger: Box<dyn Element>,
        keys_enabled: bool,
        on_open: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    ) -> Box<dyn Element> {
        // A host that opens the state itself (a preview or a test) still gets a
        // seeded first frame; the trigger opens through `on_trigger` below and
        // resets to stage one each time.
        {
            let mut state = self.state.borrow_mut();
            if !state.seeded {
                state.seed(&self.harnesses, &self.model, &self.level);
                state.teamwork = self.teamwork;
            }
            state.clamp(&self.harnesses, &self.model);
        }
        let pane = self.state.borrow().pane;
        let teamwork = self.state.borrow().teamwork;
        let (items, actions) =
            popover_rows(&self.harnesses, &self.model, &self.level, pane, teamwork);
        let actions = Rc::new(actions);
        let items = Rc::new(items);
        let highlight = self.state.borrow().highlight.clone();
        let tray = self.actions();
        let tray_for_router = tray.clone();
        *self.key_router.borrow_mut() = Some(ModelKeyRouter {
            items: Rc::clone(&items),
            actions: Rc::clone(&actions),
            open: Rc::clone(&self.open),
            keys_enabled,
            highlight: Rc::clone(&highlight),
            state: Rc::clone(&self.state),
            tray: tray_for_router,
        });
        let actions_for_menu = Rc::clone(&actions);
        let tray_for_menu = tray;
        // The first stage and the level chooser are the small settings-style
        // card; only the provider/model list takes the standard popover width.
        let max_width = match pane {
            ModelTrayPane::Model => popover::WIDTH,
            ModelTrayPane::Root | ModelTrayPane::Effort => MODEL_MENU_ROOT_WIDTH,
        };
        let mut menu = PopupMenu::new(trigger, (*items).clone())
            .with_menu_id(MODEL_TRAY_MENU_ID)
            .with_style(PopupMenuStyle::popover())
            .with_position(PopupMenuPosition::AboveEnd)
            .with_max_width(max_width)
            .with_max_height(self.max_height)
            .with_keyboard_enabled(keys_enabled)
            .with_highlight_index(Rc::clone(&highlight))
            .with_open(Rc::clone(&self.open))
            .with_on_select(move |index| {
                let action = actions_for_menu
                    .get(index)
                    .and_then(|action| action.as_ref())
                    .cloned();
                let _ = tray_for_menu.take(action.as_ref());
            });
        // Every open starts on the root menu with the app's persisted Teamwork
        // value, then runs the host's own open action (focusing the composer).
        let state_for_open = Rc::clone(&self.state);
        let harnesses = Rc::clone(&self.harnesses);
        let model = self.model.clone();
        let level = self.level.clone();
        let teamwork = self.teamwork;
        menu = menu.with_on_trigger(move || {
            {
                let mut state = state_for_open.borrow_mut();
                state.seed(&harnesses, &model, &level);
                state.teamwork = teamwork;
            }
            if let Some(on_open) = on_open.as_ref() {
                (on_open.borrow_mut())();
            }
        });
        menu.finish()
    }

    /// Route a key to the open popover before the editor sees it. The composer
    /// calls this from its own dispatch; the popover itself also handles keys
    /// when an event reaches it directly.
    pub fn handle_key(&self, event: &crate::event::DispatchedEvent) -> bool {
        let router = self.key_router.borrow().clone();
        router.is_some_and(|router| router.handle_key(event))
    }

    /// Kept for the view's old in-flow band slot. The model menu is a popover
    /// anchored to the chip inside the composer, not a sibling band, so the
    /// slot draws nothing.
    pub fn band(&self) -> Option<Box<dyn Element>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::theme::ColorToken;

    fn harnesses() -> Vec<ModelTrayHarness> {
        vec![
            ModelTrayHarness::new("deepseek", "DeepSeek").with_models(vec![
                ModelTrayModel::new("deepseek-flash", "DeepSeek Flash")
                    .with_thinking(vec!["off".to_string(), "on".to_string()]),
                ModelTrayModel::new("deepseek-pro", "DeepSeek Pro"),
            ]),
            ModelTrayHarness::new("anthropic", "Anthropic").with_models(vec![ModelTrayModel::new(
                "claude",
                "Claude Sonnet",
            )
            .with_thinking(vec!["low".to_string(), "high".to_string()])]),
        ]
    }

    fn paint_tray(
        pane: ModelTrayPane,
        teamwork: bool,
        custom_accent: Option<u32>,
    ) -> Vec<RenderCommand> {
        let app = AppContext {
            theme: crate::theme::Theme::dark(),
            ..AppContext::default()
        };
        let mut app = app;
        app.set_window_size(vec2f(500.0, 900.0));
        if let Some(accent) = custom_accent {
            app.theme.custom_accent = Some(crate::color::ColorU::hex(accent));
        }
        let state = Rc::new(RefCell::new(ModelTrayState {
            pane,
            seeded: true,
            teamwork,
            ..ModelTrayState::default()
        }));
        let tray = ComposerModelTray::new(harnesses(), state, Rc::new(RefCell::new(true)))
            .with_current("deepseek-flash", "on")
            .with_teamwork(teamwork);
        let mut menu = tray.popup(Box::new(
            crate::elements::Empty::new().with_size(vec2f(80.0, 24.0)),
        ));
        menu.layout(
            SizeConstraint::loose(vec2f(500.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(vec2f(420.0, 700.0), &mut ctx, &app);
        app.open_menus.end_paint();
        ctx.renderer
            .take()
            .map(|r| r.commands().to_vec())
            .unwrap_or_default()
    }

    fn item(rows: &(Vec<PopupMenuItem>, Vec<Option<RowAction>>), label: &str) -> PopupMenuItem {
        rows.0
            .iter()
            .find(|item| item.label == label)
            .unwrap_or_else(|| panic!("no row {label:?}: {:?}", rows.0))
            .clone()
    }

    #[test]
    fn the_root_menu_routes_to_model_reasoning_and_teamwork() {
        let rows = popover_rows(
            &harnesses(),
            "deepseek-flash",
            "on",
            ModelTrayPane::Root,
            false,
        );
        assert_eq!(
            rows.0
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Model", "Reasoning level", "Teamwork"],
            "the first stage is the small three-row menu"
        );
        let model = item(&rows, "Model");
        assert_eq!(model.trailing.as_deref(), Some("DeepSeek Flash"));
        assert!(model.chevron && model.keep_open);
        let level = item(&rows, "Reasoning level");
        assert_eq!(level.trailing.as_deref(), Some("On"));
        assert!(level.chevron && level.keep_open);
        let teamwork = item(&rows, "Teamwork");
        assert_eq!(teamwork.switch, Some(false));
        assert_eq!(teamwork.trailing.as_deref(), Some("Off"));
        assert!(teamwork.keep_open);
        assert_eq!(
            rows.1,
            vec![
                Some(RowAction::OpenModel),
                Some(RowAction::OpenLevel),
                Some(RowAction::Teamwork),
            ]
        );
        assert!(
            !rows.0.iter().any(|row| row.label == "DeepSeek"),
            "the provider list lives in the Model stage, not the root menu"
        );
    }

    #[test]
    fn the_model_destination_opens_the_provider_list_and_back_returns_root() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on");
        let actions = tray.actions();
        assert!(actions.take(Some(&RowAction::OpenModel)));
        assert_eq!(state.borrow().pane(), ModelTrayPane::Model);
        assert!(*open.borrow(), "the destination opens in the same casing");

        let rows = popover_rows(
            &harnesses(),
            "deepseek-flash",
            "on",
            state.borrow().pane(),
            false,
        );
        assert_eq!(rows.0[0].label, "Back");
        assert_eq!(rows.0[1].label, "Models");
        assert!(rows.0[1].header);
        let flash = item(&rows, "DeepSeek Flash");
        assert!(flash.selected, "the model in force carries the check");
        assert!(!flash.chevron, "a model is a pick, not another stage");
        assert_eq!(rows.1[3], Some(RowAction::Model(0)));
        assert_eq!(rows.1[4], Some(RowAction::Model(1)));
        assert_eq!(rows.1[6], Some(RowAction::Model(2)));

        assert!(actions.take(Some(&RowAction::Back)));
        assert_eq!(state.borrow().pane(), ModelTrayPane::Root);
        assert!(*open.borrow(), "Back keeps the popover up on the root menu");
    }

    #[test]
    fn the_reasoning_destination_opens_the_level_list_with_the_current_check() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on");
        let actions = tray.actions();
        assert!(actions.take(Some(&RowAction::OpenLevel)));
        assert_eq!(state.borrow().pane(), ModelTrayPane::Effort);
        assert!(*open.borrow());

        let rows = popover_rows(
            &harnesses(),
            "deepseek-flash",
            "on",
            state.borrow().pane(),
            false,
        );
        assert_eq!(rows.0[0].label, "Back");
        assert_eq!(rows.0[1].label, "Reasoning level");
        assert!(rows.0[1].header);
        assert!(item(&rows, "On").selected);
        assert!(!item(&rows, "Off").selected);
        assert_eq!(rows.1[2], Some(RowAction::Level("off".to_string())));
        assert_eq!(rows.1[3], Some(RowAction::Level("on".to_string())));
        assert!(
            !rows.0.iter().any(|row| row.label == "Teamwork"),
            "Teamwork stays on the root menu"
        );

        assert!(actions.take(Some(&RowAction::Back)));
        assert_eq!(state.borrow().pane(), ModelTrayPane::Root);
        assert!(*open.borrow());
    }

    #[test]
    fn picking_a_model_reports_it_and_closes() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            pane: ModelTrayPane::Model,
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let picked = Rc::new(RefCell::new(None));
        let log = picked.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_on_select_model(move |row| *log.borrow_mut() = Some(row));
        let actions = tray.actions();
        assert!(!actions.take(Some(&RowAction::Model(1))));
        assert_eq!(*picked.borrow(), Some(1));
        assert_eq!(state.borrow().pane(), ModelTrayPane::Root);
        assert!(
            !*open.borrow(),
            "the model pick updates the chip and puts the popover away"
        );
    }

    #[test]
    fn the_teamwork_row_draws_off_and_on_and_toggles_in_place() {
        let off = popover_rows(
            &harnesses(),
            "deepseek-flash",
            "on",
            ModelTrayPane::Root,
            false,
        );
        let row = item(&off, "Teamwork");
        assert_eq!(row.switch, Some(false));
        assert_eq!(row.trailing.as_deref(), Some("Off"));
        assert_eq!(
            row.description.as_deref(),
            Some("Let agents coordinate on shared tasks")
        );
        assert!(row.keep_open);

        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let reported = Rc::new(RefCell::new(None));
        let log = reported.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_teamwork(false)
            .with_on_toggle_teamwork(move |value| *log.borrow_mut() = Some(value));
        let actions = tray.actions();
        assert!(actions.take(Some(&RowAction::Teamwork)));
        assert_eq!(*reported.borrow(), Some(true));
        assert!(state.borrow().teamwork);
        assert_eq!(
            state.borrow().pane(),
            ModelTrayPane::Root,
            "the switch never opens an extra stage"
        );
        assert!(
            *open.borrow(),
            "the switch stays on screen while it toggles"
        );

        let on = popover_rows(
            &harnesses(),
            "deepseek-flash",
            "on",
            ModelTrayPane::Root,
            true,
        );
        let row = item(&on, "Teamwork");
        assert_eq!(row.switch, Some(true));
        assert_eq!(row.trailing.as_deref(), Some("On"));
    }

    #[test]
    fn an_effort_pick_reports_the_level_and_closes() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            pane: ModelTrayPane::Effort,
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let level = Rc::new(RefCell::new(None));
        let log = level.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "off")
            .with_on_select_level(move |value| *log.borrow_mut() = Some(value));
        let actions = tray.actions();
        assert!(!actions.take(Some(&RowAction::Level("high".to_string()))));
        assert_eq!(*level.borrow(), Some("high".to_string()));
        assert!(!*open.borrow());
    }

    #[test]
    fn keyboard_enter_opens_a_destination_and_down_reaches_teamwork_in_place() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let reported = Rc::new(RefCell::new(None));
        let log = reported.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_teamwork(false)
            .with_on_toggle_teamwork(move |value| *log.borrow_mut() = Some(value));
        let mut composer = crate::elements::ChatComposer::new()
            .with_model_label("DeepSeek Flash")
            .with_model_tray(tray)
            .with_focused(true);
        let app = AppContext::default();
        let _ = composer.layout(
            SizeConstraint::loose(vec2f(600.0, 500.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = crate::elements::EventContext::default();
        let key = |name: &str| crate::event::DispatchedEvent::KeyDown {
            key: name.to_string(),
            modifiers: crate::event::ModifiersState::none(),
        };
        // The root menu focuses its first cell; Enter opens the Model stage.
        assert!(composer.dispatch_event(&key("Enter"), &mut ctx, &app));
        assert_eq!(state.borrow().pane(), ModelTrayPane::Model);
        // Escape backs out to the root menu without closing.
        assert!(composer.dispatch_event(&key("Escape"), &mut ctx, &app));
        assert_eq!(state.borrow().pane(), ModelTrayPane::Root);
        assert!(*open.borrow());
        // The host rebuilds after the stage change; two Downs reach Teamwork.
        let _ = composer.layout(
            SizeConstraint::loose(vec2f(600.0, 500.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(composer.dispatch_event(&key("ArrowDown"), &mut ctx, &app));
        assert!(composer.dispatch_event(&key("ArrowDown"), &mut ctx, &app));
        assert!(composer.dispatch_event(&key("Enter"), &mut ctx, &app));
        assert_eq!(*reported.borrow(), Some(true));
        assert!(state.borrow().teamwork);
        assert_eq!(state.borrow().pane(), ModelTrayPane::Root);
        assert!(*open.borrow(), "Enter on Teamwork keeps the row focusable");
    }

    #[test]
    fn escape_backs_out_of_a_drilled_stage_before_closing() {
        for pane in [ModelTrayPane::Model, ModelTrayPane::Effort] {
            let state = Rc::new(RefCell::new(ModelTrayState {
                pane,
                seeded: true,
                ..ModelTrayState::default()
            }));
            let open = Rc::new(RefCell::new(true));
            let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
                .with_current("deepseek-flash", "on");
            let mut composer = crate::elements::ChatComposer::new()
                .with_model_label("DeepSeek Flash")
                .with_model_tray(tray)
                .with_focused(true);
            let app = AppContext::default();
            let _ = composer.layout(
                SizeConstraint::loose(vec2f(600.0, 500.0)),
                &mut LayoutContext::default(),
                &app,
            );
            let mut ctx = crate::elements::EventContext::default();
            let escape = crate::event::DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: crate::event::ModifiersState::none(),
            };
            assert!(composer.dispatch_event(&escape, &mut ctx, &app));
            assert_eq!(state.borrow().pane(), ModelTrayPane::Root);
            assert!(
                *open.borrow(),
                "{pane:?}: the first Escape only leaves the drilled stage"
            );
            assert!(composer.dispatch_event(&escape, &mut ctx, &app));
            assert!(!*open.borrow(), "the second Escape closes the popover");
        }
    }

    #[test]
    fn the_switch_track_uses_the_live_accent_and_a_circular_track() {
        let commands = paint_tray(ModelTrayPane::Root, true, Some(0xff8800));
        let accent = crate::color::ColorU::hex(0xff8800);
        let track = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if (rect.height() - 18.0).abs() < 0.01 && (rect.width() - 32.0).abs() < 0.01 => {
                    Some((*rect, *color, *corner_radius))
                }
                _ => None,
            })
            .expect("the root Teamwork row paints the shared switch track");
        assert_eq!(track.2, 9.0, "track radius is 50% of the 18pt height");
        assert_eq!(track.1, accent, "on fills with the live Appearance accent");
        let text = commands.iter().filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        });
        let texts: Vec<&str> = text.collect();
        for label in ["Model", "Reasoning level", "Teamwork", "On"] {
            assert!(
                texts.contains(&label),
                "the first stage draws {label:?}: {texts:?}"
            );
        }
        let off = paint_tray(ModelTrayPane::Root, false, None);
        let off_track = off
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if (rect.height() - 18.0).abs() < 0.01 && (rect.width() - 32.0).abs() < 0.01 => {
                    Some((*color, *corner_radius))
                }
                _ => None,
            })
            .expect("off also paints the track");
        assert_eq!(off_track.1, 9.0);
        assert_ne!(off_track.0, accent, "off keeps the muted track");
        let app = AppContext::default();
        let border = app.theme.color(ColorToken::Border);
        let hovered = border.mix(&app.theme.color(ColorToken::Hover), 0.7);
        assert!(
            off_track.0 == border || off_track.0 == hovered,
            "off uses the shared muted track token: {:?}",
            off_track.0
        );
    }

    #[test]
    fn the_popover_opens_above_the_chip_and_inside_the_window() {
        let app = AppContext::default();
        app.set_window_size(vec2f(500.0, 900.0));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(
            harnesses(),
            Rc::new(RefCell::new(ModelTrayState {
                seeded: true,
                ..ModelTrayState::default()
            })),
            Rc::clone(&open),
        )
        .with_current("deepseek-flash", "on");
        let mut menu = tray.popup(Box::new(
            crate::elements::Empty::new().with_size(vec2f(80.0, 24.0)),
        ));
        menu.layout(
            SizeConstraint::loose(vec2f(500.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(vec2f(420.0, 700.0), &mut ctx, &app);
        app.open_menus.end_paint();
        let surfaces = app.open_menus.surfaces();
        assert_eq!(surfaces.len(), 1, "the standard popover owns one surface");
        let panel = surfaces[0];
        assert!(
            panel.max_y() <= 700.0 - popover::GAP + 0.01,
            "above the chip: {panel:?}"
        );
        assert!(panel.min_x() >= popover::EDGE_MARGIN - 0.01);
        assert!(panel.max_x() <= 500.0 - popover::EDGE_MARGIN + 0.01);
        assert!(
            (panel.width() - MODEL_MENU_ROOT_WIDTH).abs() < 0.5,
            "the first stage is the small root card: {panel:?}"
        );
        assert_eq!(app.open_menus.id(), Some(MODEL_TRAY_MENU_ID));
    }
}
