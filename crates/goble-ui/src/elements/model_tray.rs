//! The composer's model selector: one app-standard popover anchored to the
//! model chip in the input's footer, plus the chip's hover flyouts.
//!
//! The click popover is a [`PopupMenu`] in [`PopupMenuStyle::popover`] — the
//! same rounded 12 casing, hairline border, soft shadow, hover band and 14/12
//! type scale as the approval-mode popover. Opening it lists every configured
//! usable model first (provider headings over their rows, the model in force
//! checked), followed by the manage/add-model actions. Models that are not
//! usable (unconfigured placeholders, or models the host marked unusable) never
//! appear in the pick list.
//!
//! Hovering the chip exposes two separate flyout panels adjacent to it: the
//! selected model's reasoning levels (when the model carries reasoning info,
//! the level in force checked) and the **Agent teamwork** toggle. They are
//! driven by the frame's pointer, never register over the click popover, and
//! close on Escape, an outside press, or leaving the chip/panels.
//!
//! The tree is rebuilt every frame, so the stage, the selection, the hover
//! state and the keyboard highlight live in the app-owned [`ModelTrayState`]. A
//! taken model is reported to the host as its flat index in the catalogue the
//! app handed over (the same order the app resolves ids in), and a taken level
//! as the harness's own level id. The Teamwork switch reports the new value to
//! the host, which persists it and hands the same value back on the next frame.

use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::interactive::contains;
use crate::elements::switch_visual::{paint_round_switch, progress_for};
use crate::elements::{
    popover, AppContext, Element, EventContext, LayoutContext, MenuPointer, PaintContext, Point,
    PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuStyle, SizeConstraint,
};
use crate::event::{DispatchedEvent, BUTTON_PRIMARY};
use crate::geometry::{rectf, vec2f, PointF, RectF, Size2F, Vector2F};
use crate::platform::text_atlas::{
    advance_width, measure_text_family, FontWeight,
};
use crate::theme::{ColorToken, FontFamily};

/// The label the composer's model popover registers under in the window's
/// shared open-menu state.
pub const MODEL_TRAY_MENU_ID: &str = "composer.model";

/// The hover flyouts register under their own id, so a pointer over them owns
/// the window while the click list stays closed; opening the click list
/// replaces them cleanly.
pub const MODEL_TRAY_HOVER_MENU_ID: &str = "composer.model.hover";

/// The hover flyout scale: the same popover casing and 14/12 type as the click
/// list, sized to its short contents.
const HOVER_PANEL_PADDING: f32 = 8.0;
const HOVER_PANEL_GAP: f32 = 6.0;
const HOVER_ROW_GAP: f32 = 2.0;
const HOVER_ROW_RADIUS: f32 = 8.0;
const HOVER_TITLE_HEIGHT: f32 = 18.0;
const HOVER_TITLE_GAP: f32 = 4.0;
const HOVER_LABEL_SIZE: f32 = 14.0;
const HOVER_TITLE_SIZE: f32 = 12.0;
const HOVER_DESCRIPTION_SIZE: f32 = 12.0;
const HOVER_ROW_PADDING_X: f32 = 8.0;
const HOVER_SWITCH_WIDTH: f32 = 32.0;
const HOVER_SWITCH_HEIGHT: f32 = 18.0;
const HOVER_CHECK_SIZE: f32 = 14.0;
const HOVER_REASONING_WIDTH: f32 = 190.0;
const HOVER_TEAMWORK_WIDTH: f32 = 280.0;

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
    /// Whether the picker may offer this model. The default is usable; a host
    /// marks a runtime entry unusable when it exists in the catalog but cannot
    /// run a turn right now.
    pub usable: bool,
}

impl ModelTrayModel {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            thinking: Vec::new(),
            usable: true,
        }
    }

    pub fn with_thinking(mut self, levels: Vec<String>) -> Self {
        self.thinking = levels;
        self
    }

    /// Mark the model usable or unusable in the pick list. Unusable rows are
    /// omitted from the click popover and the hover reasoning menu.
    pub fn with_usable(mut self, usable: bool) -> Self {
        self.usable = usable;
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
    /// Whether the chip's hover flyouts are visible this frame (or were at the
    /// last paint). Driven by the pointer; the key router reads it.
    pub hover: bool,
    /// A dismissed hover menu stays put away until the pointer leaves the chip
    /// and its flyouts (Escape/outside press).
    pub hover_suppressed: bool,
    /// The keyboard highlight over the hover flyout's selectable rows, in the
    /// same order the actions vector uses.
    pub hover_highlight: Option<usize>,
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

/// Whether a catalogue row is a real model the picker may offer. The host marks
/// runtime-unusable entries unusable; the legacy `__configure__:` placeholder
/// that used to stand in for an unconfigured provider is Settings-only now, so
/// it never appears as a model pick.
fn is_usable_model(model: &ModelTrayModel) -> bool {
    model.usable
        && !model.id.trim().is_empty()
        && !model.id.starts_with("__configure__:")
}

fn flat_models(harnesses: &[ModelTrayHarness]) -> Vec<FlatModel> {
    harnesses
        .iter()
        .flat_map(|group| {
            group
                .models
                .iter()
                .filter(|model| is_usable_model(model))
                .map(move |model| FlatModel {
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
        .find(|model| model.id == id && is_usable_model(model))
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

/// What a popover or hover row does when taken. Section headings carry no
/// action.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RowAction {
    /// Pick a model by flat catalogue index; the chip updates and the popover
    /// closes.
    Model(usize),
    /// Pick a thinking level, named by the harness id; the popover closes.
    Level(String),
    /// Return from the legacy reasoning-level stage to the root menu.
    Back,
    /// Flip the app-owned Agent teamwork mode in place.
    Teamwork,
    /// Open Settings on the Models page.
    ManageModels,
    /// Open the Add model form.
    AddModel,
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
    on_manage_models: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_add_model: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
}

impl TrayActions {
    /// Run one row and leave the menu in the state that action means. Teamwork
    /// and the legacy reasoning-level stage stay put; a model or level pick
    /// updates the chip and puts the popover away; the settings rows open the
    /// host's Models flow and close the popover. Returns `true` when the panel
    /// stays up.
    fn take(&self, action: Option<&RowAction>) -> bool {
        match action {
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
            Some(RowAction::ManageModels) => {
                if let Some(cb) = self.on_manage_models.as_ref() {
                    (cb.borrow_mut())();
                }
                *self.open.borrow_mut() = false;
                false
            }
            Some(RowAction::AddModel) => {
                if let Some(cb) = self.on_add_model.as_ref() {
                    (cb.borrow_mut())();
                } else if let Some(cb) = self.on_manage_models.as_ref() {
                    (cb.borrow_mut())();
                }
                *self.open.borrow_mut() = false;
                false
            }
            None => true,
        }
    }

    /// Run one row of a hover flyout. A reasoning pick reports the level and
    /// dismisses the hover until the pointer leaves; the Agent teamwork row
    /// toggles in place so the switch reads the new state at once.
    fn take_hover(&self, action: &RowAction) -> bool {
        match action {
            RowAction::Level(level) => {
                if let Some(cb) = self.on_select_level.as_ref() {
                    (cb.borrow_mut())(level.clone());
                }
                {
                    let mut state = self.state.borrow_mut();
                    state.hover = false;
                    state.hover_suppressed = true;
                    state.hover_highlight = None;
                }
                false
            }
            RowAction::Teamwork => {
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
            _ => true,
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
    _teamwork: bool,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    match pane {
        // Opening the model popover lists the models first, then the manage
        // and add actions; the legacy `Model` pane is the same list.
        ModelTrayPane::Root | ModelTrayPane::Model => selector_rows(harnesses, current_model),
        ModelTrayPane::Effort => level_rows(harnesses, current_model, current_level),
    }
}

/// The click popover's list: every configured usable model first, grouped
/// under its provider heading, the model in force checked; then the manage and
/// add-model actions after the list.
fn selector_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    let mut items = Vec::new();
    let mut actions = Vec::new();
    let groups: Vec<&ModelTrayHarness> = harnesses
        .iter()
        .filter(|group| group.models.iter().any(is_usable_model))
        .collect();
    if groups.is_empty() {
        items.push(
            PopupMenuItem::new("No models configured")
                .with_separator_before()
                .as_header(),
        );
        actions.push(None);
    }
    let mut flat = 0usize;
    for group in groups {
        // A provider heading with its glyph is the list's section label.
        items.push(
            PopupMenuItem::new(group.label.clone())
                .with_icon(provider_icon(&group.harness))
                .as_header(),
        );
        actions.push(None);
        for model in group.models.iter().filter(|model| is_usable_model(model)) {
            items.push(
                PopupMenuItem::new(model.name.clone())
                    .with_icon(provider_icon(&group.harness))
                    .selected_if(model.id == current_model),
            );
            actions.push(Some(RowAction::Model(flat)));
            flat += 1;
        }
    }
    items.push(
        PopupMenuItem::new("Manage models")
            .with_icon("sliders")
            .with_separator_before(),
    );
    actions.push(Some(RowAction::ManageModels));
    items.push(PopupMenuItem::new("Add model").with_icon("plus"));
    actions.push(Some(RowAction::AddModel));
    (items, actions)
}

/// One row the hover flyouts draw.
#[derive(Clone, Debug, PartialEq)]
struct HoverRowSpec {
    label: String,
    description: Option<String>,
    selected: bool,
    switch: Option<bool>,
    action: Option<RowAction>,
    /// The row's index in the combined hover action vector (for keyboard
    /// highlight), when the row is selectable.
    key_index: Option<usize>,
    height: f32,
}

/// One separate hover flyout panel: the reasoning levels, or the Agent
/// teamwork toggle.
#[derive(Clone, Debug, PartialEq)]
struct HoverPanelSpec {
    title: Option<String>,
    rows: Vec<HoverRowSpec>,
    width: f32,
}

/// Build the chip's hover flyouts: the selected model's reasoning levels when
/// it carries reasoning information, and the Agent teamwork toggle. The action
/// vector is the combined keyboard order over both panels.
fn hover_panels(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
    teamwork: bool,
) -> (Vec<HoverPanelSpec>, Vec<RowAction>) {
    let mut panels = Vec::new();
    let mut actions = Vec::new();
    if let Some(model) = model_by_id(harnesses, current_model) {
        if !model.thinking.is_empty() {
            let mut rows = Vec::new();
            for level in &model.thinking {
                let key_index = actions.len();
                let action = RowAction::Level(level.clone());
                actions.push(action.clone());
                rows.push(HoverRowSpec {
                    label: level_label(level),
                    description: None,
                    selected: level == current_level,
                    switch: None,
                    action: Some(action),
                    key_index: Some(key_index),
                    height: 30.0,
                });
            }
            panels.push(HoverPanelSpec {
                title: Some("Reasoning level".to_string()),
                rows,
                width: HOVER_REASONING_WIDTH,
            });
        }
    }
    let key_index = actions.len();
    let action = RowAction::Teamwork;
    actions.push(action.clone());
    panels.push(HoverPanelSpec {
        title: None,
        rows: vec![HoverRowSpec {
            label: "Agent teamwork".to_string(),
            description: Some("Let agents coordinate on shared tasks".to_string()),
            selected: false,
            switch: Some(teamwork),
            action: Some(action),
            key_index: Some(key_index),
            height: 44.0,
        }],
        width: HOVER_TEAMWORK_WIDTH,
    });
    (panels, actions)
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

/// One hover panel's measured geometry, in window points. The hit test and the
/// paint pass share it.
#[derive(Clone)]
struct HoverPanelGeo {
    rect: RectF,
    title_rect: Option<RectF>,
    row_rects: Vec<RectF>,
}

fn hover_panel_height(spec: &HoverPanelSpec) -> f32 {
    let title = if spec.title.is_some() {
        HOVER_TITLE_HEIGHT + HOVER_TITLE_GAP
    } else {
        0.0
    };
    let rows: f32 = spec.rows.iter().map(|row| row.height).sum();
    let gaps = HOVER_ROW_GAP * spec.rows.len().saturating_sub(1) as f32;
    HOVER_PANEL_PADDING * 2.0 + title + rows + gaps
}

fn union_rect(a: RectF, b: RectF) -> RectF {
    let min_x = a.min_x().min(b.min_x());
    let min_y = a.min_y().min(b.min_y());
    let max_x = a.max_x().max(b.max_x());
    let max_y = a.max_y().max(b.max_y());
    rectf(min_x, min_y, max_x - min_x, max_y - min_y)
}

/// Measure and place the hover flyouts beside the chip. Above the chip with
/// the panel group's trailing edge on the chip's is the preferred placement
/// (the same side the click list opens on); narrow windows stack the panels
/// instead of clipping them. Both flips keep the whole group inside the window.
fn place_hover_panels(
    chip_rect: RectF,
    specs: &[HoverPanelSpec],
    window: Option<Vector2F>,
) -> Vec<HoverPanelGeo> {
    if specs.is_empty() {
        return Vec::new();
    }
    let fallback = vec2f(
        (chip_rect.max_x() + 720.0).max(900.0),
        (chip_rect.max_y() + 420.0).max(700.0),
    );
    let (win_w, win_h) = window
        .map(|w| (w.x.max(1.0), w.y.max(1.0)))
        .unwrap_or((fallback.x, fallback.y));
    let margin = popover::EDGE_MARGIN;
    let max_w = (win_w - margin * 2.0).max(120.0);
    let gap = popover::GAP;
    let sizes: Vec<Vector2F> = specs
        .iter()
        .map(|spec| vec2f(spec.width.min(max_w).max(120.0), hover_panel_height(spec)))
        .collect();
    let count = sizes.len();
    let total_w = sizes.iter().map(|s| s.x).sum::<f32>() + gap * (count.saturating_sub(1) as f32);
    let max_h = sizes.iter().map(|s| s.y).fold(0.0_f32, f32::max);
    let fits_horizontal = total_w <= win_w - margin * 2.0;

    let mut placements: Vec<(RectF, Vector2F)> = Vec::with_capacity(count);
    if fits_horizontal {
        let x0 = (chip_rect.max_x() - total_w)
            .clamp(margin, (win_w - total_w - margin).max(margin));
        let above_bottom = chip_rect.min_y() - gap;
        let place_above = above_bottom - max_h >= margin;
        let top_floor = margin;
        let below_top = (chip_rect.max_y() + gap).min((win_h - max_h - margin).max(top_floor));
        let mut x = x0;
        for size in &sizes {
            let y = if place_above {
                above_bottom - size.y
            } else {
                below_top
            };
            placements.push((rectf(x, y, size.x, size.y), *size));
            x += size.x + gap;
        }
    } else {
        let total_h =
            sizes.iter().map(|s| s.y).sum::<f32>() + gap * (count.saturating_sub(1) as f32);
        let above_top = chip_rect.min_y() - gap - total_h;
        let place_above = above_top >= margin;
        let mut y = if place_above {
            above_top
        } else {
            (chip_rect.max_y() + gap).min((win_h - total_h - margin).max(margin))
        };
        for size in &sizes {
            let x = (chip_rect.max_x() - size.x)
                .clamp(margin, (win_w - size.x - margin).max(margin));
            placements.push((rectf(x, y, size.x, size.y), *size));
            y += size.y + gap;
        }
    }

    placements
        .into_iter()
        .zip(specs.iter())
        .map(|((rect, _size), spec)| {
            let inner_x = rect.min_x() + HOVER_PANEL_PADDING;
            let inner_w = (rect.width() - HOVER_PANEL_PADDING * 2.0).max(0.0);
            let mut y = rect.min_y() + HOVER_PANEL_PADDING;
            let title_rect = spec.title.as_ref().map(|_| {
                let title = rectf(inner_x, y, inner_w, HOVER_TITLE_HEIGHT);
                y += HOVER_TITLE_HEIGHT + HOVER_TITLE_GAP;
                title
            });
            let mut row_rects = Vec::with_capacity(spec.rows.len());
            for (index, row) in spec.rows.iter().enumerate() {
                row_rects.push(rectf(inner_x, y, inner_w, row.height));
                y += row.height;
                if index + 1 < spec.rows.len() {
                    y += HOVER_ROW_GAP;
                }
            }
            HoverPanelGeo {
                rect,
                title_rect,
                row_rects,
            }
        })
        .collect()
}

/// The rectangles that keep the hover flyouts open while the pointer crosses
/// from the chip to a panel (or between the two panels): the chip, each panel,
/// their bounding box (the gap between the two panels) and the bridge from the
/// chip to the panel group.
fn hover_surface_rects(chip_rect: RectF, geos: &[HoverPanelGeo]) -> Vec<RectF> {
    let mut rects = vec![chip_rect];
    if geos.is_empty() {
        return rects;
    }
    let mut bbox = geos[0].rect;
    for geo in geos.iter().skip(1) {
        bbox = union_rect(bbox, geo.rect);
    }
    rects.push(bbox);
    for geo in geos {
        rects.push(geo.rect);
    }
    let bridge_min_x = bbox.min_x().max(chip_rect.min_x());
    let bridge_max_x = bbox.max_x().min(chip_rect.max_x());
    if bridge_max_x > bridge_min_x {
        let bridge_min_y = bbox.max_y().min(chip_rect.min_y());
        let bridge_max_y = bbox.max_y().max(chip_rect.min_y());
        if bridge_max_y > bridge_min_y {
            rects.push(rectf(
                bridge_min_x,
                bridge_min_y,
                bridge_max_x - bridge_min_x,
                bridge_max_y - bridge_min_y,
            ));
        }
    }
    rects
}

/// Cut one hover row's text to `max_width` on one line with an ellipsis.
fn fit_hover_text(text: &str, font_size: f32, weight: FontWeight, max_width: f32) -> String {
    if !max_width.is_finite() || max_width <= 0.0 {
        return String::new();
    }
    let natural = measure_text_family(
        text,
        font_size,
        1.2,
        f32::INFINITY,
        weight,
        FontFamily::System,
        false,
    );
    if natural.x <= max_width {
        return text.to_string();
    }
    let ellipsis = advance_width("…", font_size, weight, FontFamily::System, false);
    let mut out = String::new();
    let mut width = 0.0;
    for ch in text.chars() {
        let mut buffer = [0u8; 4];
        let advance = advance_width(
            ch.encode_utf8(&mut buffer),
            font_size,
            weight,
            FontFamily::System,
            false,
        );
        if width + advance + ellipsis > max_width {
            out.push('…');
            return out;
        }
        out.push(ch);
        width += advance;
    }
    out
}

/// Paint one hover panel on the frame's top layer: the same popover casing,
/// shadow, hover band, trailing check and round switch as the click menu.
fn paint_hover_panel(
    spec: &HoverPanelSpec,
    geo: &HoverPanelGeo,
    pointer: Option<Vector2F>,
    highlight: Option<usize>,
    ctx: &mut PaintContext,
    app: &AppContext,
) {
    let Some(renderer) = ctx.renderer.as_mut() else {
        return;
    };
    let rect = geo.rect;
    for (expand, alpha) in [(6.0_f32, 24u8), (3.5, 38), (1.5, 52)] {
        let shadow = RectF::new(
            PointF::new(rect.min_x() - expand, rect.min_y() - expand + 2.0),
            Size2F::new(
                rect.width() + expand * 2.0,
                rect.height() + expand * 2.0 + 2.0,
            ),
        );
        renderer.fill_rounded_rect(
            shadow,
            ColorU::new(0, 0, 0, alpha),
            popover::RADIUS + expand,
        );
    }
    renderer.fill_rounded_rect(
        rect,
        app.theme.color(ColorToken::Surface),
        popover::RADIUS,
    );
    renderer.stroke_rect(
        rect,
        app.theme.color(ColorToken::Border),
        popover::BORDER,
        popover::RADIUS,
    );
    if let (Some(title), Some(title_rect)) = (spec.title.as_ref(), geo.title_rect.as_ref()) {
        let fitted = fit_hover_text(
            title,
            HOVER_TITLE_SIZE,
            FontWeight::Medium,
            title_rect.width(),
        );
        renderer.draw_text_with_font(
            vec2f(title_rect.min_x(), title_rect.min_y() + 1.0),
            fitted,
            HOVER_TITLE_SIZE,
            app.theme.color(ColorToken::Muted),
            title_rect.width(),
            1.2,
            FontWeight::Medium,
            FontFamily::System,
            false,
        );
    }
    for (row, row_rect) in spec.rows.iter().zip(geo.row_rects.iter()) {
        let hovered = pointer.is_some_and(|point| contains(*row_rect, point));
        let keyboard = row.key_index.is_some() && row.key_index == highlight;
        let selectable = row.action.is_some();
        if selectable && (hovered || keyboard) {
            renderer.fill_rounded_rect(
                *row_rect,
                app.theme.color(ColorToken::SurfaceRaised),
                HOVER_ROW_RADIUS,
            );
        }
        let trailing = if row.switch.is_some() {
            HOVER_SWITCH_WIDTH + 8.0
        } else if row.selected {
            HOVER_CHECK_SIZE + 8.0
        } else {
            0.0
        };
        let text_width = (row_rect.width() - HOVER_ROW_PADDING_X * 2.0 - trailing).max(0.0);
        let label_y = if row.description.is_some() {
            row_rect.min_y() + 7.0
        } else {
            row_rect.min_y() + (row_rect.height() - HOVER_LABEL_SIZE * 1.2) / 2.0
        };
        let label = fit_hover_text(
            &row.label,
            HOVER_LABEL_SIZE,
            FontWeight::Regular,
            text_width,
        );
        renderer.draw_text_with_font(
            vec2f(row_rect.min_x() + HOVER_ROW_PADDING_X, label_y),
            label,
            HOVER_LABEL_SIZE,
            app.theme.color(ColorToken::Text),
            text_width,
            1.2,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        if let Some(description) = row.description.as_ref() {
            let description_y = label_y + HOVER_LABEL_SIZE * 1.2 + 1.0;
            let fitted = fit_hover_text(
                description,
                HOVER_DESCRIPTION_SIZE,
                FontWeight::Regular,
                text_width,
            );
            renderer.draw_text_with_font(
                vec2f(row_rect.min_x() + HOVER_ROW_PADDING_X, description_y),
                fitted,
                HOVER_DESCRIPTION_SIZE,
                app.theme.color(ColorToken::Muted),
                text_width,
                1.2,
                FontWeight::Regular,
                FontFamily::System,
                false,
            );
        }
        if let Some(checked) = row.switch {
            let track = rectf(
                row_rect.max_x() - HOVER_ROW_PADDING_X - HOVER_SWITCH_WIDTH,
                row_rect.min_y() + (row_rect.height() - HOVER_SWITCH_HEIGHT) / 2.0,
                HOVER_SWITCH_WIDTH,
                HOVER_SWITCH_HEIGHT,
            );
            let progress = progress_for(vec2f(track.min_x(), track.min_y()), checked, false);
            paint_round_switch(renderer, app, track, checked, progress, hovered, false);
        }
        if row.selected {
            renderer.draw_icon(
                vec2f(
                    row_rect.max_x() - HOVER_ROW_PADDING_X - HOVER_CHECK_SIZE,
                    row_rect.min_y() + (row_rect.height() - HOVER_CHECK_SIZE) / 2.0,
                ),
                "check",
                HOVER_CHECK_SIZE,
                app.theme.color(ColorToken::Text),
            );
        }
    }
}

/// The composer model control wrapped in its click popover plus the chip's
/// hover flyouts. The click popover keeps its own open flag and menu id; the
/// hover flyouts show only while the pointer is on the chip (or their panels)
/// and the click list is closed, so neither can fight the other.
struct ModelTrayRoot {
    inner: Box<dyn Element>,
    state: Rc<RefCell<ModelTrayState>>,
    open: Rc<RefCell<bool>>,
    tray: TrayActions,
    panels: Vec<HoverPanelSpec>,
    geos: Vec<HoverPanelGeo>,
    chip_size: Option<Vector2F>,
    available_width: Option<f32>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ModelTrayRoot {
    fn new(
        inner: Box<dyn Element>,
        state: Rc<RefCell<ModelTrayState>>,
        open: Rc<RefCell<bool>>,
        tray: TrayActions,
        panels: Vec<HoverPanelSpec>,
    ) -> Self {
        Self {
            inner,
            state,
            open,
            tray,
            panels,
            geos: Vec::new(),
            chip_size: None,
            available_width: None,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn close_hover(&self) {
        let mut state = self.state.borrow_mut();
        state.hover = false;
        state.hover_suppressed = true;
        state.hover_highlight = None;
    }

    fn hover_hit(&self, position: Vector2F) -> Option<RowAction> {
        if !self.state.borrow().hover {
            return None;
        }
        for (spec, geo) in self.panels.iter().zip(self.geos.iter()) {
            for (row, rect) in spec.rows.iter().zip(geo.row_rects.iter()) {
                if row.action.is_some() && contains(*rect, position) {
                    return row.action.clone();
                }
            }
        }
        None
    }

    fn inside_hover_surface(&self, position: Vector2F, chip_rect: RectF) -> bool {
        if contains(chip_rect, position) {
            return true;
        }
        hover_surface_rects(chip_rect, &self.geos)
            .iter()
            .any(|rect| contains(*rect, position))
    }
}

impl Element for ModelTrayRoot {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.layout(constraint, ctx, app);
        self.chip_size = Some(size);
        self.available_width = constraint.max.x.is_finite().then_some(constraint.max.x);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.inner.paint(origin, ctx, app);
        let chip_size = self.chip_size.unwrap_or(Vector2F::zero());
        let chip_rect = rectf(origin.x, origin.y, chip_size.x, chip_size.y);
        let window = app.window_size().or_else(|| {
            self.available_width.map(|width| vec2f(width, 900.0))
        });
        let geos = place_hover_panels(chip_rect, &self.panels, window);
        let surfaces = hover_surface_rects(chip_rect, &geos);
        let pointer = ctx.cursor_inside.then_some(ctx.cursor_position);
        let click_open = *self.open.borrow();
        let over = pointer.is_some_and(|point| surfaces.iter().any(|rect| contains(*rect, point)));
        if !over && !click_open {
            let mut state = self.state.borrow_mut();
            state.hover_suppressed = false;
            state.hover_highlight = None;
        }
        let suppressed = self.state.borrow().hover_suppressed;
        let hover_visible = !click_open && over && !suppressed;
        let highlight = self.state.borrow().hover_highlight;
        {
            let mut state = self.state.borrow_mut();
            state.hover = hover_visible;
            if !hover_visible && !over {
                state.hover_highlight = None;
            }
        }
        if hover_visible {
            for (spec, geo) in self.panels.iter().zip(geos.iter()) {
                paint_hover_panel(spec, geo, pointer, highlight, ctx, app);
            }
            let state = Rc::clone(&self.state);
            let close: crate::elements::MenuClose = Rc::new(RefCell::new(move || {
                let mut state = state.borrow_mut();
                state.hover = false;
                state.hover_suppressed = true;
                state.hover_highlight = None;
            }));
            app.open_menus.report(
                MODEL_TRAY_HOVER_MENU_ID,
                close,
                surfaces.clone(),
                MenuPointer::Paint,
            );
            app.open_menus
                .report_anchor(MODEL_TRAY_HOVER_MENU_ID, chip_rect);
        }
        self.geos = geos;
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        if self.inner.dispatch_event(event, ctx, app) {
            // The chip's click opened or closed the click list; never leave the
            // hover flyouts up beside it.
            let mut state = self.state.borrow_mut();
            state.hover = false;
            state.hover_highlight = None;
            return true;
        }
        let Some(bounds) = self.origin.and_then(|origin| {
            self.chip_size
                .map(|size| rectf(origin.x(), origin.y(), size.x, size.y))
        }) else {
            return false;
        };
        match event {
            DispatchedEvent::MouseDown {
                position,
                button: BUTTON_PRIMARY,
            } => {
                if let Some(action) = self.hover_hit(*position) {
                    let keep_open = self.tray.take_hover(&action);
                    if keep_open {
                        let mut state = self.state.borrow_mut();
                        state.hover = true;
                        state.hover_suppressed = false;
                    }
                    return true;
                }
                if self.inside_hover_surface(*position, bounds)
                    && self.state.borrow().hover
                {
                    return true;
                }
                if self.state.borrow().hover || self.state.borrow().hover_suppressed {
                    self.close_hover();
                }
                false
            }
            DispatchedEvent::MouseUp { position, .. } => {
                if self.state.borrow().hover
                    && (self.hover_hit(*position).is_some()
                        || self.inside_hover_surface(*position, bounds))
                {
                    return true;
                }
                false
            }
            _ => false,
        }
    }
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
    hover_actions: Rc<Vec<RowAction>>,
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

    fn handle_hover_key(&self, key: &str) -> bool {
        if key == "Escape" {
            self.state.borrow_mut().hover = false;
            {
                let mut state = self.state.borrow_mut();
                state.hover_suppressed = true;
                state.hover_highlight = None;
            }
            return true;
        }
        let len = self.hover_actions.len();
        if len == 0 {
            return false;
        }
        match key {
            "ArrowDown" | "ArrowUp" | "Home" | "End" => {
                let current = self.state.borrow().hover_highlight;
                let start = || {
                    let state = self.state.borrow();
                    // The selected reasoning level is the natural first stop;
                    // it is the model's current level index in the action list.
                    if state.level < len {
                        state.level
                    } else {
                        0
                    }
                };
                let index = match key {
                    "ArrowDown" => {
                        let from = current.unwrap_or_else(|| start().saturating_sub(1));
                        (0..len)
                            .map(|step| (from + 1 + step).rem_euclid(len))
                            .find(|candidate| *candidate < len)
                            .unwrap_or(0)
                    }
                    "ArrowUp" => {
                        let from = current.unwrap_or_else(|| start() + 1);
                        (0..len)
                            .map(|step| (from + len - 1 - step) % len)
                            .next()
                            .unwrap_or(0)
                    }
                    "Home" => 0,
                    _ => len - 1,
                };
                self.state.borrow_mut().hover_highlight = Some(index.min(len - 1));
                true
            }
            "Enter" | " " => {
                let index = self
                    .state
                    .borrow()
                    .hover_highlight
                    .unwrap_or_else(|| {
                        let state = self.state.borrow();
                        if state.level < len { state.level } else { 0 }
                    })
                    .min(len - 1);
                let action = self.hover_actions[index].clone();
                let keep_open = self.tray.take_hover(&action);
                if keep_open {
                    let mut state = self.state.borrow_mut();
                    state.hover = true;
                    state.hover_suppressed = false;
                }
                true
            }
            _ => false,
        }
    }

    fn handle_key(&self, event: &crate::event::DispatchedEvent) -> bool {
        if !self.keys_enabled {
            return false;
        }
        let click_open = *self.open.borrow();
        let crate::event::DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        if !click_open {
            let hover_visible = {
                let state = self.state.borrow();
                state.hover && !state.hover_suppressed
            };
            if hover_visible {
                return self.handle_hover_key(key);
            }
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
    /// The manage/add-model rows' callbacks: Settings' Models page and form.
    pub on_manage_models: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    pub on_add_model: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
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
            on_manage_models: None,
            on_add_model: None,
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

    /// Open Settings on the Models page (the popover's Manage models row).
    pub fn with_on_manage_models<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_manage_models = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Open the Add model form (the popover's Add model row).
    pub fn with_on_add_model<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_add_model = Some(Rc::new(RefCell::new(callback)));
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
            on_manage_models: self.on_manage_models.clone(),
            on_add_model: self.on_add_model.clone(),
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
        let (panels, hover_actions) =
            hover_panels(&self.harnesses, &self.model, &self.level, teamwork);
        let actions = Rc::new(actions);
        let items = Rc::new(items);
        let hover_actions = Rc::new(hover_actions);
        let highlight = self.state.borrow().highlight.clone();
        let tray = self.actions();
        let tray_for_router = tray.clone();
        *self.key_router.borrow_mut() = Some(ModelKeyRouter {
            items: Rc::clone(&items),
            actions: Rc::clone(&actions),
            open: Rc::clone(&self.open),
            keys_enabled,
            highlight: Rc::clone(&highlight),
            hover_actions: Rc::clone(&hover_actions),
            state: Rc::clone(&self.state),
            tray: tray_for_router,
        });
        let actions_for_menu = Rc::clone(&actions);
        let tray_for_menu = tray.clone();
        // The model list takes the standard popover width; the legacy
        // reasoning-level stage keeps the small settings-style card.
        let max_width = match pane {
            ModelTrayPane::Root | ModelTrayPane::Model => popover::WIDTH,
            ModelTrayPane::Effort => MODEL_MENU_ROOT_WIDTH,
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
        // Every open starts on the model list with the app's persisted Teamwork
        // value (and puts any hover flyout away), then runs the host's own open
        // action (focusing the composer).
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
                state.hover = false;
                state.hover_highlight = None;
            }
            if let Some(on_open) = on_open.as_ref() {
                (on_open.borrow_mut())();
            }
        });
        let click_popover = menu.finish();
        ModelTrayRoot::new(
            click_popover,
            Rc::clone(&self.state),
            Rc::clone(&self.open),
            tray,
            panels,
        )
        .finish()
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
    fn opening_the_popover_lists_usable_models_first_then_the_extra_options() {
        let rows = popover_rows(
            &harnesses(),
            "deepseek-flash",
            "on",
            ModelTrayPane::Root,
            false,
        );
        let labels: Vec<&str> = rows.0.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "DeepSeek",
                "DeepSeek Flash",
                "DeepSeek Pro",
                "Anthropic",
                "Claude Sonnet",
                "Manage models",
                "Add model",
            ],
            "the model list comes first, the manage/add actions after"
        );
        assert!(!labels.contains(&"Back"), "the list is no longer a drilled stage");
        let flash = item(&rows, "DeepSeek Flash");
        assert!(flash.selected, "the model in force carries the check");
        assert!(!flash.chevron, "a model is a pick");
        assert_eq!(rows.1[1], Some(RowAction::Model(0)));
        assert_eq!(rows.1[2], Some(RowAction::Model(1)));
        assert_eq!(rows.1[4], Some(RowAction::Model(2)));
        assert_eq!(rows.1[5], Some(RowAction::ManageModels));
        assert_eq!(rows.1[6], Some(RowAction::AddModel));
        assert!(item(&rows, "Manage models").separator_before);
        // The legacy Model pane draws the same one-level list.
        let legacy = popover_rows(
            &harnesses(),
            "deepseek-flash",
            "on",
            ModelTrayPane::Model,
            false,
        );
        assert_eq!(
            legacy
                .0
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            labels
        );
    }

    #[test]
    fn unusable_models_and_configure_placeholders_are_not_listed() {
        let catalogue = vec![
            ModelTrayHarness::new("anthropic", "Anthropic").with_models(vec![
                ModelTrayModel::new("__configure__:anthropic", "Not configured · Configure"),
                ModelTrayModel::new("claude", "Claude Sonnet"),
            ]),
            ModelTrayHarness::new("openai", "OpenAI").with_models(vec![
                ModelTrayModel::new("gpt-5", "GPT-5").with_usable(false),
                ModelTrayModel::new("gpt-5-mini", "GPT-5 mini"),
            ]),
        ];
        let rows = popover_rows(&catalogue, "gpt-5-mini", "", ModelTrayPane::Root, false);
        let labels: Vec<&str> = rows.0.iter().map(|row| row.label.as_str()).collect();
        assert!(!labels.contains(&"Not configured · Configure"));
        assert!(!labels.contains(&"GPT-5"), "an unusable model is skipped: {labels:?}");
        assert!(labels.contains(&"Claude Sonnet"));
        assert!(labels.contains(&"GPT-5 mini"));
        assert_eq!(rows.1[1], Some(RowAction::Model(0)));
        assert_eq!(rows.1[3], Some(RowAction::Model(1)));
        // The flat index follows the usable list too.
        let mut state = ModelTrayState::default();
        state.seed(&catalogue, "gpt-5-mini", "");
        assert_eq!(state.row, 1);
        let flat = flat_models(&catalogue);
        assert_eq!(
            flat.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(),
            vec!["claude", "gpt-5-mini"]
        );
    }

    #[test]
    fn picking_a_model_reports_it_and_closes() {
        let state = Rc::new(RefCell::new(ModelTrayState {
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
        assert!(
            !*open.borrow(),
            "the model pick updates the chip and puts the popover away"
        );
    }

    #[test]
    fn manage_and_add_model_rows_call_the_host_and_close() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let managed = Rc::new(RefCell::new(0usize));
        let added = Rc::new(RefCell::new(0usize));
        let manage_log = managed.clone();
        let add_log = added.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_on_manage_models(move || *manage_log.borrow_mut() += 1)
            .with_on_add_model(move || *add_log.borrow_mut() += 1);
        let actions = tray.actions();
        assert!(!actions.take(Some(&RowAction::ManageModels)));
        assert_eq!(*managed.borrow(), 1);
        assert_eq!(*added.borrow(), 0);
        assert!(!*open.borrow());
        *open.borrow_mut() = true;
        assert!(!actions.take(Some(&RowAction::AddModel)));
        assert_eq!(*added.borrow(), 1);
        assert!(!*open.borrow());
    }

    #[test]
    fn the_reasoning_hover_panel_lists_the_models_levels_with_the_current_check() {
        let (panels, actions) = hover_panels(&harnesses(), "deepseek-flash", "on", false);
        assert_eq!(panels.len(), 2, "reasoning and teamwork are separate panels");
        let reasoning = &panels[0];
        assert_eq!(reasoning.title.as_deref(), Some("Reasoning level"));
        let labels: Vec<&str> = reasoning.rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, vec!["Off", "On"]);
        assert!(reasoning.rows[1].selected, "the level in force is checked");
        assert!(!reasoning.rows[0].selected);
        assert_eq!(
            actions,
            vec![
                RowAction::Level("off".to_string()),
                RowAction::Level("on".to_string()),
                RowAction::Teamwork,
            ]
        );
        // A model with no reasoning information exposes only the teamwork menu.
        let claude = vec![ModelTrayHarness::new("anthropic", "Anthropic").with_models(vec![
            ModelTrayModel::new("claude", "Claude Sonnet"),
        ])];
        let (panels, actions) = hover_panels(&claude, "claude", "", false);
        assert_eq!(panels.len(), 1);
        assert_eq!(panels[0].rows[0].label, "Agent teamwork");
        assert_eq!(actions, vec![RowAction::Teamwork]);
    }

    #[test]
    fn the_teamwork_hover_panel_reflects_and_toggles_the_setting() {
        let (panels, _) = hover_panels(&harnesses(), "deepseek-flash", "on", false);
        let teamwork = &panels[1];
        assert_eq!(teamwork.rows[0].label, "Agent teamwork");
        assert_eq!(teamwork.rows[0].switch, Some(false));
        assert_eq!(
            teamwork.rows[0].description.as_deref(),
            Some("Let agents coordinate on shared tasks")
        );
        let (panels, _) = hover_panels(&harnesses(), "deepseek-flash", "on", true);
        assert_eq!(panels[1].rows[0].switch, Some(true));

        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(false));
        let reported = Rc::new(RefCell::new(None));
        let log = reported.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_teamwork(false)
            .with_on_toggle_teamwork(move |value| *log.borrow_mut() = Some(value));
        let actions = tray.actions();
        assert!(actions.take_hover(&RowAction::Teamwork));
        assert_eq!(*reported.borrow(), Some(true));
        assert!(state.borrow().teamwork);
        assert!(!*open.borrow(), "hover controls never open the click popover");
    }

    #[test]
    fn a_hover_reasoning_pick_reports_the_level_and_dismisses_the_hover() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(false));
        let level = Rc::new(RefCell::new(None));
        let log = level.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_on_select_level(move |value| *log.borrow_mut() = Some(value));
        let actions = tray.actions();
        assert!(!actions.take_hover(&RowAction::Level("high".to_string())));
        assert_eq!(*level.borrow(), Some("high".to_string()));
        assert!(!state.borrow().hover);
        assert!(state.borrow().hover_suppressed);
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
    fn escape_backs_out_of_a_drilled_stage_before_closing() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            pane: ModelTrayPane::Effort,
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
        assert!(*open.borrow(), "the first Escape only leaves the drilled stage");
        assert!(composer.dispatch_event(&escape, &mut ctx, &app));
        assert!(!*open.borrow(), "the second Escape closes the popover");
    }

    fn chip_rect(origin: Vector2F) -> RectF {
        rectf(origin.x, origin.y, 80.0, 24.0)
    }

    fn hover_geometry(origin: Vector2F, window: Vector2F) -> (Vec<HoverPanelSpec>, Vec<HoverPanelGeo>) {
        let (panels, _) = hover_panels(&harnesses(), "deepseek-flash", "on", false);
        let geos = place_hover_panels(chip_rect(origin), &panels, Some(window));
        (panels, geos)
    }

    #[test]
    fn hovering_the_chip_paints_the_reasoning_menu_and_teamwork_toggle_in_the_top_layer() {
        let app = AppContext {
            theme: crate::theme::Theme::dark(),
            ..AppContext::default()
        };
        app.set_window_size(vec2f(900.0, 900.0));
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            teamwork: false,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(false));
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open)
            .with_current("deepseek-flash", "on")
            .with_teamwork(false)
            .with_on_select_level(|_| {})
            .with_on_toggle_teamwork(|_| {});
        let mut menu = tray.popup(Box::new(
            crate::elements::Empty::new().with_size(vec2f(80.0, 24.0)),
        ));
        menu.layout(
            SizeConstraint::loose(vec2f(900.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(460.0, 712.0);
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(vec2f(420.0, 700.0), &mut ctx, &app);
        app.open_menus.end_paint();
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for label in ["Reasoning level", "Off", "On", "Agent teamwork"] {
            assert!(texts.contains(&label), "the hover menu draws {label:?}: {texts:?}");
        }
        assert!(state.borrow().hover, "the hover state is live");
        // The selected level carries the check; the switch draws its 32x18 track.
        assert!(commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "check"
        )));
        assert!(commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, .. }
                if (rect.height() - 18.0).abs() < 0.01 && (rect.width() - 32.0).abs() < 0.01
        )));
        // Teamwork off by default: no switch accent yet.
        let accent = app.theme.color(ColorToken::Accent);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == accent
            )),
            "off keeps the muted track"
        );
        assert_eq!(app.open_menus.id(), Some(MODEL_TRAY_HOVER_MENU_ID));
    }

    #[test]
    fn clicking_the_hover_panels_updates_the_level_and_teamwork() {
        let app = AppContext {
            theme: crate::theme::Theme::dark(),
            ..AppContext::default()
        };
        app.set_window_size(vec2f(900.0, 900.0));
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(false));
        let chosen_level = Rc::new(RefCell::new(None));
        let chosen_teamwork = Rc::new(RefCell::new(None));
        let level_log = chosen_level.clone();
        let teamwork_log = chosen_teamwork.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open)
            .with_current("deepseek-flash", "on")
            .with_teamwork(false)
            .with_on_select_level(move |level| *level_log.borrow_mut() = Some(level))
            .with_on_toggle_teamwork(move |on| *teamwork_log.borrow_mut() = Some(on));
        let mut menu = tray.popup(Box::new(
            crate::elements::Empty::new().with_size(vec2f(80.0, 24.0)),
        ));
        menu.layout(
            SizeConstraint::loose(vec2f(900.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let origin = vec2f(420.0, 700.0);
        let window = vec2f(900.0, 900.0);
        let mut paint = |menu: &mut Box<dyn Element>, cursor: Vector2F| {
            let mut ctx = PaintContext::new(Renderer::new());
            ctx.cursor_inside = true;
            ctx.cursor_position = cursor;
            ctx.open_menu_surfaces = app.open_menus.surfaces();
            app.open_menus.begin_paint();
            menu.paint(origin, &mut ctx, &app);
            app.open_menus.end_paint();
        };
        // Hover the chip so the flyouts are up.
        paint(&mut menu, vec2f(460.0, 712.0));
        let (_, geos) = hover_geometry(origin, window);
        let reasoning_off = geos[0].row_rects[0];
        let off_point = vec2f(
            reasoning_off.min_x() + reasoning_off.width() / 2.0,
            reasoning_off.min_y() + reasoning_off.height() / 2.0,
        );
        // Move onto the reasoning row and click it.
        paint(&mut menu, off_point);
        let mut ctx = EventContext::default();
        let down = DispatchedEvent::MouseDown {
            position: off_point,
            button: 0,
        };
        let up = DispatchedEvent::MouseUp {
            position: off_point,
            button: 0,
        };
        assert!(menu.dispatch_event(&down, &mut ctx, &app));
        let _ = menu.dispatch_event(&up, &mut ctx, &app);
        assert_eq!(*chosen_level.borrow(), Some("off".to_string()));
        assert!(state.borrow().hover_suppressed, "the hover dismisses after a pick");

        // Reset the hover state and toggle Agent teamwork from its panel.
        {
            let mut state = state.borrow_mut();
            state.hover_suppressed = false;
        }
        paint(&mut menu, vec2f(460.0, 712.0));
        let teamwork_row = geos[1].row_rects[0];
        let teamwork_point = vec2f(
            teamwork_row.min_x() + 40.0,
            teamwork_row.min_y() + teamwork_row.height() / 2.0,
        );
        paint(&mut menu, teamwork_point);
        assert!(menu.dispatch_event(&down, &mut ctx, &app));
        assert_eq!(*chosen_teamwork.borrow(), Some(true));
        assert!(state.borrow().teamwork);
        assert!(state.borrow().hover, "the switch stays on screen while toggling");
    }

    #[test]
    fn the_click_popover_suppresses_the_hover_menus() {
        let app = AppContext {
            theme: crate::theme::Theme::dark(),
            ..AppContext::default()
        };
        app.set_window_size(vec2f(900.0, 900.0));
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open)
            .with_current("deepseek-flash", "on")
            .with_on_select_model(|_| {});
        let mut menu = tray.popup(Box::new(
            crate::elements::Empty::new().with_size(vec2f(80.0, 24.0)),
        ));
        menu.layout(
            SizeConstraint::loose(vec2f(900.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(460.0, 712.0);
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(vec2f(420.0, 700.0), &mut ctx, &app);
        app.open_menus.end_paint();
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            !texts.iter().any(|text| *text == "Agent teamwork"),
            "the hover flyout stays down while the click list is open: {texts:?}"
        );
        assert!(!state.borrow().hover);
        assert_eq!(app.open_menus.id(), Some(MODEL_TRAY_MENU_ID));
    }

    #[test]
    fn hover_escape_and_outside_press_dismiss_until_the_pointer_leaves() {
        let app = AppContext {
            theme: crate::theme::Theme::dark(),
            ..AppContext::default()
        };
        app.set_window_size(vec2f(900.0, 900.0));
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(false));
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open)
            .with_current("deepseek-flash", "on")
            .with_on_select_level(|_| {})
            .with_on_toggle_teamwork(|_| {});
        let mut composer = crate::elements::ChatComposer::new()
            .with_model_label("DeepSeek Flash")
            .with_focused(true)
            .with_model_tray(tray);
        let _ = composer.layout(
            SizeConstraint::loose(vec2f(900.0, 500.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let key = |name: &str| DispatchedEvent::KeyDown {
            key: name.to_string(),
            modifiers: crate::event::ModifiersState::none(),
        };
        // Seed the hover state as the paint pass would, then Escape closes it.
        {
            let mut state = state.borrow_mut();
            state.hover = true;
            state.hover_suppressed = false;
        }
        let mut ctx = EventContext::default();
        assert!(composer.dispatch_event(&key("Escape"), &mut ctx, &app));
        assert!(!state.borrow().hover);
        assert!(state.borrow().hover_suppressed);
    }

    #[test]
    fn hover_keyboard_moves_between_the_reasoning_levels_and_teamwork() {
        let app = AppContext::default();
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(false));
        let chosen_level = Rc::new(RefCell::new(None));
        let chosen_teamwork = Rc::new(RefCell::new(None));
        let level_log = chosen_level.clone();
        let teamwork_log = chosen_teamwork.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open)
            .with_current("deepseek-flash", "on")
            .with_teamwork(false)
            .with_on_select_level(move |level| *level_log.borrow_mut() = Some(level))
            .with_on_toggle_teamwork(move |on| *teamwork_log.borrow_mut() = Some(on));
        let mut composer = crate::elements::ChatComposer::new()
            .with_model_label("DeepSeek Flash")
            .with_focused(true)
            .with_model_tray(tray);
        let _ = composer.layout(
            SizeConstraint::loose(vec2f(900.0, 500.0)),
            &mut LayoutContext::default(),
            &app,
        );
        {
            let mut state = state.borrow_mut();
            state.hover = true;
            state.hover_suppressed = false;
        }
        let key = |name: &str| DispatchedEvent::KeyDown {
            key: name.to_string(),
            modifiers: crate::event::ModifiersState::none(),
        };
        let mut ctx = EventContext::default();
        // Starts on the selected level (On, index 1); Up reaches Off, Enter picks it.
        assert!(composer.dispatch_event(&key("ArrowUp"), &mut ctx, &app));
        assert!(composer.dispatch_event(&key("Enter"), &mut ctx, &app));
        assert_eq!(*chosen_level.borrow(), Some("off".to_string()));
        // Re-arm hover; Down from the selected level reaches Agent teamwork.
        {
            let mut state = state.borrow_mut();
            state.hover = true;
            state.hover_suppressed = false;
            state.hover_highlight = None;
        }
        assert!(composer.dispatch_event(&key("ArrowDown"), &mut ctx, &app));
        assert!(composer.dispatch_event(&key("Enter"), &mut ctx, &app));
        assert_eq!(*chosen_teamwork.borrow(), Some(true));
        assert!(state.borrow().hover, "the teamwork toggle stays up");
    }

    #[test]
    fn the_switch_track_uses_the_live_accent_and_a_circular_track() {
        let app = AppContext {
            theme: crate::theme::Theme::dark(),
            ..AppContext::default()
        };
        let mut app = app;
        app.set_window_size(vec2f(900.0, 900.0));
        app.theme.custom_accent = Some(ColorU::hex(0xff8800));
        let (panels, _) = hover_panels(&harnesses(), "deepseek-flash", "on", true);
        let specs = panels;
        let geos = place_hover_panels(chip_rect(vec2f(420.0, 700.0)), &specs, Some(vec2f(900.0, 900.0)));
        let mut ctx = PaintContext::new(Renderer::new());
        paint_hover_panel(&specs[1], &geos[1], None, None, &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let accent = ColorU::hex(0xff8800);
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
            .expect("the Agent teamwork row paints the shared switch track");
        assert_eq!(track.2, 9.0, "track radius is 50% of the 18pt height");
        assert_eq!(track.1, accent, "on fills with the live Appearance accent");
        let mut ctx = PaintContext::new(Renderer::new());
        let (off_panels, _) = hover_panels(&harnesses(), "deepseek-flash", "on", false);
        paint_hover_panel(&off_panels[1], &geos[1], None, None, &mut ctx, &app);
        let off_commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let off_track = off_commands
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
            (panel.width() - popover::WIDTH).abs() < 0.5,
            "the model list takes the standard popover width: {panel:?}"
        );
        assert_eq!(app.open_menus.id(), Some(MODEL_TRAY_MENU_ID));
    }

}
