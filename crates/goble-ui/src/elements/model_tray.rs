//! The composer's model selector: one app-standard popover anchored to the
//! model chip in the input's footer.
//!
//! Opening the chip lists every configured usable model first (provider
//! headings over their rows, the model in force checked). A model that carries
//! reasoning information owns a nested **Thinking effort** submenu: hovering
//! the model row (or opening it with the keyboard/click) draws a flyout from
//! the first popover, anchored to the right of that row, with the level in
//! force checked. The first popover stays visible behind it while the nested
//! submenu is open.
//!
//! Under the list, below a divider, sits the Goble-specific footer: the
//! **Agent teamwork** switch (showing and updating the app-owned mode in place)
//! and **Add model**, which opens the Add model overlay directly. The footer is
//! part of the same first popover and never replaces or covers the model list.
//!
//! The tree is rebuilt every frame, so the open flag, the keyboard highlight
//! and the nested submenu cells live in the app-owned [`ModelTrayState`]. A
//! taken model is reported to the host as its flat index in the catalogue the
//! app handed over (the same order the app resolves ids in), and a taken level
//! as the harness's own level id. The Teamwork switch reports the new value to
//! the host, which persists it and hands the same value back on the next frame.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::elements::{
    popover, AppContext, Element, EventContext, LayoutContext, PaintContext, Point, PopupMenu,
    PopupMenuItem, PopupMenuPosition, PopupMenuStyle, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::Vector2F;

/// The label the composer's model popover registers under in the window's
/// shared open-menu state.
pub const MODEL_TRAY_MENU_ID: &str = "composer.model";

/// The old model list cap, kept as a public constant for hosts that referenced
/// it. The standard popover scrolls by the window height, not a fixed row count.
pub const MODEL_TRAY_ROWS: usize = 8;

/// The width of the nested Thinking effort flyout: the standard popover's row
/// scale, narrow enough for the level labels.
const THINKING_SUBMENU_WIDTH: f32 = 190.0;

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
    /// omitted from the click popover and the nesting effort menu.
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

/// Which stage of the legacy card is showing. Normal opening always uses
/// `Root`, which is the one first popover (model list + footer); the old names
/// stay so existing hosts and previews that set a pane keep compiling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelTrayPane {
    #[default]
    Root,
    Model,
    Effort,
}

/// The app-owned selection and stage the popover and its key router share.
#[derive(Clone, Debug, Default)]
pub struct ModelTrayState {
    /// The stage in force. Normal opening is always `Root` (the model list).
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
    /// The app-owned Teamwork value the footer switch draws.
    pub teamwork: bool,
    /// The index of the thinking level the legacy effort pane last landed on.
    pub level: usize,
    /// Whether the card has been placed on the pane's own model yet.
    pub seeded: bool,
    /// Legacy hover-flyout state kept for hosts that referenced it. The new
    /// submenu is driven by the shared cells below.
    pub hover: bool,
    pub hover_suppressed: bool,
    pub hover_highlight: Option<usize>,
    /// The highlighted row, shared across the per-frame rebuild so Up/Down
    /// keeps moving from where the previous key left it.
    pub highlight: Rc<RefCell<Option<usize>>>,
    /// The row the pointer is over in the first popover, shared with
    /// [`PopupMenu`] so the nested flyout survives the per-frame rebuild.
    pub hover_index: Rc<RefCell<Option<usize>>>,
    /// The parent row whose nested Thinking effort flyout is open.
    pub submenu_index: Rc<RefCell<Option<usize>>>,
    /// The row inside the nested flyout.
    pub submenu_highlight: Rc<RefCell<usize>>,
    /// Whether the nested flyout was opened by the keyboard/click (sticky until
    /// Left/Escape/selection) rather than by hover.
    pub submenu_keyboard: Rc<Cell<bool>>,
}

impl ModelTrayState {
    pub fn pane(&self) -> ModelTrayPane {
        self.pane
    }

    /// Place the card on the first popover, on the pane's model and level.
    /// Called once per open, so every open starts on the model list again.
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
        self.hover = false;
        self.hover_suppressed = false;
        self.hover_highlight = None;
        *self.highlight.borrow_mut() = None;
        *self.hover_index.borrow_mut() = None;
        *self.submenu_index.borrow_mut() = None;
        *self.submenu_highlight.borrow_mut() = 0;
        self.submenu_keyboard.set(false);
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

/// What a popover row does when taken. Section headings carry no action.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RowAction {
    /// Pick a model by flat catalogue index; the chip updates and the popover
    /// closes.
    Model(usize),
    /// Pick a thinking level, named by the harness id; the popover closes.
    Level(String),
    /// Return from the legacy reasoning-level stage to the first popover.
    Back,
    /// Flip the app-owned Agent teamwork mode in place.
    Teamwork,
    /// Legacy Manage models callback, kept for hosts that still wire it.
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
    /// updates the chip and puts the popover away; the Add model row opens the
    /// host's overlay directly and closes the popover. Returns `true` when the
    /// panel stays up.
    fn take(&self, action: Option<&RowAction>) -> bool {
        match action {
            Some(RowAction::Model(row)) => {
                self.select_model_keep_open(*row);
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

    /// Pick a model row while keeping the first popover open, so a row with a
    /// nested Thinking effort flyout can select its model and leave the
    /// submenu up beside it.
    fn select_model_keep_open(&self, row: usize) {
        {
            let mut state = self.state.borrow_mut();
            state.row = row;
            state.level = 0;
            state.pane = ModelTrayPane::Root;
        }
        if let Some(cb) = self.on_select_model.as_ref() {
            (cb.borrow_mut())(row);
        }
    }

    /// Pick a thinking level from the nested flyout of `model_row`. If the
    /// flyout belongs to a model other than the one in force, select that model
    /// first so the level lands on the model the row names, then report the
    /// level and close the whole chain.
    fn take_level_for(&self, model_row: usize, level: &str) {
        if self.state.borrow().row != model_row {
            self.select_model_keep_open(model_row);
        }
        if let Some(cb) = self.on_select_level.as_ref() {
            (cb.borrow_mut())(level.to_string());
        }
        let mut state = self.state.borrow_mut();
        state.pane = ModelTrayPane::Root;
        drop(state);
        *self.highlight.borrow_mut() = None;
        *self.open.borrow_mut() = false;
    }

    fn teamwork(&self) -> bool {
        self.state.borrow().teamwork
    }
}

/// Build the first popover's rows and their actions from the catalogue.
/// The two vectors share an index, so the standard menu's row index maps
/// straight to the action the app wired. A model with thinking carries a
/// `Thinking effort` flyout whose rows run their own callbacks; the footer
/// below a divider carries Agent teamwork and Add model.
fn popover_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
    pane: ModelTrayPane,
    teamwork: bool,
    tray: &TrayActions,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    match pane {
        ModelTrayPane::Effort => level_rows(harnesses, current_model, current_level, tray),
        ModelTrayPane::Root | ModelTrayPane::Model => {
            selector_rows(harnesses, current_model, current_level, teamwork, tray)
        }
    }
}

/// The click popover's list: every configured usable model first, grouped
/// under its provider heading, the model in force checked. A model with
/// reasoning information owns a nested Thinking effort flyout anchored to its
/// row. Below the list and a divider sits the Goble footer: Agent teamwork and
/// Add model.
fn selector_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
    teamwork: bool,
    tray: &TrayActions,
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
            let mut item = PopupMenuItem::new(model.name.clone())
                .with_icon(provider_icon(&group.harness))
                .selected_if(model.id == current_model);
            if !model.thinking.is_empty() {
                let mut children = vec![PopupMenuItem::new("Thinking effort").as_header()];
                for level in &model.thinking {
                    let level_id = level.clone();
                    let level_tray = tray.clone();
                    children.push(
                        PopupMenuItem::new(level_label(level))
                            .selected_if(model.id == current_model && level == current_level)
                            .with_on_select(move || {
                                level_tray.take_level_for(flat, &level_id);
                            }),
                    );
                }
                let parent_tray = tray.clone();
                item = item.with_children(children).with_on_select(move || {
                    parent_tray.select_model_keep_open(flat);
                });
            }
            items.push(item);
            actions.push(Some(RowAction::Model(flat)));
            flat += 1;
        }
    }
    // Footer under the model list, below a divider: the Goble-specific Agent
    // teamwork toggle (current state visible on the row's switch) and Add model
    // opening the Add model overlay directly.
    items.push(
        PopupMenuItem::new("Agent teamwork")
            .with_description("Let agents coordinate on shared tasks")
            .with_trailing(if teamwork { "On" } else { "Off" })
            .with_switch(teamwork)
            .with_separator_before()
            .with_keep_open(),
    );
    actions.push(Some(RowAction::Teamwork));
    items.push(PopupMenuItem::new("Add model").with_icon("plus"));
    actions.push(Some(RowAction::AddModel));
    (items, actions)
}

/// Stage two for the legacy drilled `Effort` pane: Back and the current
/// model's thinking levels.
fn level_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
    _tray: &TrayActions,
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
            PopupMenuItem::new("No thinking levels for this model")
                .with_separator_before()
                .as_header(),
        );
        actions.push(None);
    } else {
        items.push(
            PopupMenuItem::new("Thinking effort")
                .with_separator_before()
                .as_header(),
        );
        actions.push(None);
        for level in levels {
            items.push(
                PopupMenuItem::new(level_label(&level)).selected_if(level == current_level),
            );
            actions.push(Some(RowAction::Level(level)));
        }
    }
    (items, actions)
}

/// The composer-level key router for the popover. The composer's editor sits
/// before the footer in the event tree, so an open popover has to take its keys
/// before the editor sees them. It mirrors PopupMenu's model-list and nested
/// submenu navigation while keeping the shared highlight/submenu cells in step
/// with the painted menu.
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

    fn first_selectable_child(&self, parent: usize) -> usize {
        self.items
            .get(parent)
            .and_then(|item| {
                item.children
                    .iter()
                    .position(|child| child.selected && child.is_selectable())
                    .or_else(|| item.children.iter().position(PopupMenuItem::is_selectable))
            })
            .unwrap_or(0)
    }

    fn take(&self, index: usize) {
        let action = self
            .actions
            .get(index)
            .and_then(|action| action.as_ref())
            .cloned();
        let _ = self.tray.take(action.as_ref());
    }

    fn open_submenu(&self, parent: usize) {
        if let Some(item) = self.items.get(parent) {
            if let Some(action) = item.on_select.as_ref() {
                (action.borrow_mut())();
            }
        }
        let mut state = self.state.borrow_mut();
        *state.submenu_index.borrow_mut() = Some(parent);
        *state.submenu_highlight.borrow_mut() = self.first_selectable_child(parent);
        state.submenu_keyboard.set(true);
        *state.hover_index.borrow_mut() = Some(parent);
    }

    fn close_submenu(&self) {
        let mut state = self.state.borrow_mut();
        *state.submenu_index.borrow_mut() = None;
        state.submenu_keyboard.set(false);
        *state.hover_index.borrow_mut() = None;
    }

    fn handle_submenu_key(&self, parent: usize, key: &str) -> bool {
        let item = self.items.get(parent);
        let children = item.map(|item| item.children.as_slice()).unwrap_or(&[]);
        let len = children.len();
        match key {
            "ArrowDown" | "ArrowUp" | "Home" | "End" => {
                if len == 0 {
                    return true;
                }
                let current = (*self.state.borrow().submenu_highlight.borrow()).min(len - 1);
                let mut current = if children
                    .get(current)
                    .is_some_and(PopupMenuItem::is_selectable)
                {
                    current
                } else {
                    (0..len)
                        .find(|index| children[*index].is_selectable())
                        .unwrap_or(0)
                };
                match key {
                    "ArrowDown" | "ArrowUp" => {
                        let delta = if key == "ArrowDown" { 1 } else { -1 };
                        for _ in 0..len {
                            current =
                                (current as isize + delta).rem_euclid(len as isize) as usize;
                            if children[current].is_selectable() {
                                break;
                            }
                        }
                    }
                    "Home" => {
                        current = (0..len)
                            .find(|index| children[*index].is_selectable())
                            .unwrap_or(0);
                    }
                    _ => {
                        current = (0..len)
                            .rev()
                            .find(|index| children[*index].is_selectable())
                            .unwrap_or(len.saturating_sub(1));
                    }
                }
                *self.state.borrow().submenu_highlight.borrow_mut() = current;
                true
            }
            "Enter" | " " => {
                if len > 0 {
                    let mut current =
                        (*self.state.borrow().submenu_highlight.borrow()).min(len - 1);
                    if !children
                        .get(current)
                        .is_some_and(PopupMenuItem::is_selectable)
                    {
                        current = (0..len)
                            .find(|index| children[*index].is_selectable())
                            .unwrap_or(current);
                    }
                    if let Some(child) = children.get(current) {
                        if child.is_selectable() {
                            if let Some(action) = child.on_select.as_ref() {
                                (action.borrow_mut())();
                            }
                            *self.open.borrow_mut() = false;
                            self.close_submenu();
                        }
                    }
                }
                true
            }
            "ArrowLeft" | "Escape" => {
                self.close_submenu();
                true
            }
            "ArrowRight" => true,
            _ => false,
        }
    }

    fn handle_key(&self, event: &crate::event::DispatchedEvent) -> bool {
        if !self.keys_enabled {
            return false;
        }
        let crate::event::DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        if !*self.open.borrow() {
            return false;
        }
        let open_submenu = *self.state.borrow().submenu_index.borrow();
        if let Some(parent) = open_submenu {
            return self.handle_submenu_key(parent, key);
        }
        let len = self.items.len();
        match key.as_str() {
            "ArrowDown" | "ArrowUp" | "Home" | "End" => {
                if len == 0 {
                    return true;
                }
                let current = *self.highlight.borrow();
                let Some(current) = current else {
                    let start = if key == "ArrowDown" || key == "Home" {
                        (0..len).find(|index| self.items[*index].is_selectable())
                    } else {
                        (0..len)
                            .rev()
                            .find(|index| self.items[*index].is_selectable())
                    };
                    *self.highlight.borrow_mut() = start;
                    return true;
                };
                let mut index = current.min(len - 1);
                match key.as_str() {
                    "ArrowDown" | "ArrowUp" => {
                        let delta = if key == "ArrowDown" { 1 } else { -1 };
                        for _ in 0..len {
                            index = (index as isize + delta).rem_euclid(len as isize) as usize;
                            if self.items[index].is_selectable() {
                                *self.highlight.borrow_mut() = Some(index);
                                break;
                            }
                        }
                    }
                    "Home" | "End" => {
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
                    }
                    _ => {}
                }
                true
            }
            "Enter" | " " => {
                let index = self.highlight.borrow().or_else(|| self.first_selectable());
                let Some(index) = index else {
                    return true;
                };
                let Some(item) = self.items.get(index) else {
                    return true;
                };
                if !item.is_selectable() {
                    return true;
                }
                if item.has_children() {
                    self.open_submenu(index);
                    return true;
                }
                if let Some(action) = item.on_select.as_ref() {
                    (action.borrow_mut())();
                } else {
                    self.take(index);
                }
                true
            }
            "ArrowRight" => {
                let Some(index) = self.highlight.borrow().or_else(|| self.first_selectable())
                else {
                    return true;
                };
                let Some(item) = self.items.get(index) else {
                    return true;
                };
                if item.is_selectable() && item.has_children() {
                    self.open_submenu(index);
                    return true;
                }
                false
            }
            "ArrowLeft" => false,
            "Escape" => {
                if self.state.borrow().pane == ModelTrayPane::Effort {
                    // The legacy drilled stage backs out to the model list
                    // first; a second Escape closes the popover.
                    self.state.borrow_mut().pane = ModelTrayPane::Root;
                    *self.highlight.borrow_mut() = None;
                    return true;
                }
                *self.open.borrow_mut() = false;
                self.close_submenu();
                *self.highlight.borrow_mut() = None;
                true
            }
            _ => false,
        }
    }
}

/// The model popover wrapper shared with the window's open-menu registry. The
/// menu paints its panel chain on the frame's highest layer; this handle lets
/// the root route presses on that surface straight to the menu even when the
/// chain overlaps the queued card, side panel, sidebar or another popover.
struct SharedModelPopup {
    inner: Rc<RefCell<Box<dyn Element>>>,
    open: Rc<RefCell<bool>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for SharedModelPopup {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.inner.borrow_mut().paint(origin, ctx, app);
        if *self.open.borrow() {
            app.open_menus
                .report_pointer_target(MODEL_TRAY_MENU_ID, Rc::clone(&self.inner));
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn wants_animation(&self) -> bool {
        self.inner.borrow().wants_animation()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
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
    /// Paint the open panel chain on the frame's highest layer (the app sets
    /// this; standalone composer previews/tests can paint directly).
    last_layer: bool,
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
            last_layer: false,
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

    /// Open Settings on the Models page (kept for hosts that still wire it).
    pub fn with_on_manage_models<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_manage_models = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Open the Add model form (the footer's Add model row).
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

    /// Paint the open popover chain on the frame's highest layer so no sidebar,
    /// pane, composer overlay, other popover or toast can cover it. The chip
    /// trigger itself still paints in the composer tree.
    pub fn with_last_layer(mut self, enabled: bool) -> Self {
        self.last_layer = enabled;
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
        // resets to the model list each time.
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
        let tray = self.actions();
        let (items, actions) =
            popover_rows(&self.harnesses, &self.model, &self.level, pane, teamwork, &tray);
        // The Goble footer (Agent teamwork + Add model) is pinned below the
        // scrolling model list, under its divider, so a long catalogue never
        // pushes it out of the first popover.
        let footer_start = match pane {
            ModelTrayPane::Root | ModelTrayPane::Model if items.len() >= 2 => {
                Some(items.len() - 2)
            }
            _ => None,
        };
        let actions = Rc::new(actions);
        let items = Rc::new(items);
        let highlight = self.state.borrow().highlight.clone();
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
        let tray_for_menu = tray.clone();
        let mut style = PopupMenuStyle::popover();
        style.submenu_width = Some(THINKING_SUBMENU_WIDTH);
        let max_width = match pane {
            ModelTrayPane::Root | ModelTrayPane::Model => popover::WIDTH,
            ModelTrayPane::Effort => popover::WIDTH,
        };
        let mut menu = PopupMenu::new(trigger, (*items).clone())
            .with_menu_id(MODEL_TRAY_MENU_ID)
            .with_pinned_footer(footer_start)
            .with_style(style)
            .with_position(PopupMenuPosition::AboveEnd)
            .with_max_width(max_width)
            .with_max_height(self.max_height)
            .with_keyboard_enabled(keys_enabled)
            .with_highlight_index(Rc::clone(&highlight))
            .with_hover_index(self.state.borrow().hover_index.clone())
            .with_submenu_state(
                self.state.borrow().submenu_index.clone(),
                self.state.borrow().submenu_highlight.clone(),
                self.state.borrow().submenu_keyboard.clone(),
            )
            .with_last_layer_panel(self.last_layer)
            .with_open(Rc::clone(&self.open))
            .with_on_select(move |index| {
                let action = actions_for_menu
                    .get(index)
                    .and_then(|action| action.as_ref())
                    .cloned();
                let _ = tray_for_menu.take(action.as_ref());
            });
        // Every open starts on the model list with the app's persisted Teamwork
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
        SharedModelPopup {
            inner: Rc::new(RefCell::new(menu.finish())),
            open: Rc::clone(&self.open),
            size: None,
            origin: None,
        }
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
    use crate::elements::{
        AppContext, ChatComposer, Empty, HoverChipLayer, LayoutContext, PaintContext, SizeConstraint,
    };
    use crate::geometry::{vec2f, Vector2F};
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

    fn paint_menu(
        tray: &ComposerModelTray,
        origin: Vector2F,
        window: Vector2F,
        cursor: Option<Vector2F>,
    ) -> (Vec<RenderCommand>, AppContext) {
        let app = AppContext {
            theme: crate::theme::Theme::dark(),
            ..AppContext::default()
        };
        app.set_window_size(window);
        let mut menu = tray.popup(Empty::new().with_size(vec2f(80.0, 24.0)).finish());
        menu.layout(
            SizeConstraint::loose(window),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(position) = cursor {
            ctx.cursor_inside = true;
            ctx.cursor_position = position;
        }
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(origin, &mut ctx, &app);
        app.open_menus.end_paint();
        let commands = ctx
            .renderer
            .take()
            .map(|r| r.commands().to_vec())
            .unwrap_or_default();
        (commands, app)
    }

    fn item<'a>(items: &'a [PopupMenuItem], label: &str) -> &'a PopupMenuItem {
        items
            .iter()
            .find(|item| item.label == label)
            .unwrap_or_else(|| panic!("no row {label:?}: {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>()))
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn opening_the_popover_lists_usable_models_first_then_the_gole_footer() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            teamwork: false,
            ..ModelTrayState::default()
        }));
        let tray = ComposerModelTray::new(harnesses(), state, Rc::new(RefCell::new(true)))
            .with_current("deepseek-flash", "on")
            .with_teamwork(false);
        let actions = tray.actions();
        let (items, actions_vec) =
            selector_rows(&harnesses(), "deepseek-flash", "on", false, &actions);
        let labels: Vec<&str> = items.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "DeepSeek",
                "DeepSeek Flash",
                "DeepSeek Pro",
                "Anthropic",
                "Claude Sonnet",
                "Agent teamwork",
                "Add model",
            ],
            "the usable model list is first, the Goble footer after it"
        );
        assert!(!labels.contains(&"Back"), "the list is not a drilled stage");
        assert!(!labels.contains(&"Manage models"));
        let flash = item(&items, "DeepSeek Flash");
        assert!(flash.selected, "the model in force carries the check");
        assert_eq!(actions_vec[1], Some(RowAction::Model(0)));
        assert_eq!(actions_vec[2], Some(RowAction::Model(1)));
        assert_eq!(actions_vec[4], Some(RowAction::Model(2)));
        assert_eq!(actions_vec[5], Some(RowAction::Teamwork));
        assert_eq!(actions_vec[6], Some(RowAction::AddModel));
        let teamwork = item(&items, "Agent teamwork");
        assert!(teamwork.separator_before, "the footer sits below a divider");
        assert_eq!(teamwork.switch, Some(false));
        assert_eq!(teamwork.trailing.as_deref(), Some("Off"));
        assert!(teamwork.keep_open, "the Teamwork switch stays open in place");
        assert!(
            flash.children.iter().any(|child| child.label == "Thinking effort"),
            "a model with reasoning owns the nested Thinking effort submenu"
        );
        assert!(
            !item(&items, "DeepSeek Pro").children.iter().any(|child| child.label == "Thinking effort"),
            "a model without reasoning has no Thinking effort submenu"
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
        let state = Rc::new(RefCell::new(ModelTrayState::default()));
        let tray = ComposerModelTray::new(catalogue.clone(), state, Rc::new(RefCell::new(true)))
            .with_current("gpt-5-mini", "");
        let actions = tray.actions();
        let (items, actions_vec) = selector_rows(&catalogue, "gpt-5-mini", "", false, &actions);
        let labels: Vec<&str> = items.iter().map(|row| row.label.as_str()).collect();
        assert!(!labels.contains(&"Not configured · Configure"));
        assert!(!labels.contains(&"GPT-5"), "an unusable model is skipped: {labels:?}");
        assert!(labels.contains(&"Claude Sonnet"));
        assert!(labels.contains(&"GPT-5 mini"));
        assert_eq!(actions_vec[1], Some(RowAction::Model(0)));
        assert_eq!(actions_vec[3], Some(RowAction::Model(1)));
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
    fn the_footer_add_model_calls_the_overlay_and_closes_and_teamwork_stays_open() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let added = Rc::new(RefCell::new(0usize));
        let toggled = Rc::new(RefCell::new(None));
        let add_log = added.clone();
        let toggle_log = toggled.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_teamwork(false)
            .with_on_toggle_teamwork(move |on| *toggle_log.borrow_mut() = Some(on))
            .with_on_add_model(move || *add_log.borrow_mut() += 1);
        let actions = tray.actions();
        assert!(actions.take(Some(&RowAction::Teamwork)));
        assert_eq!(*toggled.borrow(), Some(true));
        assert!(state.borrow().teamwork);
        assert!(*open.borrow(), "the footer Teamwork toggle stays in the popover");
        assert!(!actions.take(Some(&RowAction::AddModel)));
        assert_eq!(*added.borrow(), 1);
        assert!(!*open.borrow(), "Add model opens the overlay and puts the list away");
    }

    #[test]
    fn the_nested_thinking_effort_submenu_lists_the_hovered_models_levels() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(harnesses(), state, open)
            .with_current("deepseek-flash", "on");
        let actions = tray.actions();
        let (items, _) = selector_rows(&harnesses(), "deepseek-flash", "on", false, &actions);
        let flash = item(&items, "DeepSeek Flash");
        let labels: Vec<&str> = flash.children.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, vec!["Thinking effort", "Off", "On"]);
        assert!(flash.children[2].selected, "the level in force is checked");
        assert!(!flash.children[1].selected);
        let claude = item(&items, "Claude Sonnet");
        assert_eq!(
            claude.children.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            vec!["Thinking effort", "Low", "High"]
        );
    }

    #[test]
    fn clicking_a_hovered_model_row_selects_it_and_clicking_a_level_updates_and_closes() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let chosen_model = Rc::new(RefCell::new(None));
        let chosen_level = Rc::new(RefCell::new(None));
        let model_log = chosen_model.clone();
        let level_log = chosen_level.clone();
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on")
            .with_on_select_model(move |row| *model_log.borrow_mut() = Some(row))
            .with_on_select_level(move |level| *level_log.borrow_mut() = Some(level));
        let actions = tray.actions();
        actions.select_model_keep_open(2);
        assert_eq!(*chosen_model.borrow(), Some(2));
        assert!(*open.borrow(), "selecting a reasoning model leaves its submenu up");
        actions.take_level_for(2, "high");
        assert_eq!(*chosen_level.borrow(), Some("high".to_string()));
        assert!(!*open.borrow(), "picking a level closes the chain");
    }

    #[test]
    fn escape_backs_out_of_the_legacy_drilled_stage_before_closing() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            pane: ModelTrayPane::Effort,
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(harnesses(), state.clone(), open.clone())
            .with_current("deepseek-flash", "on");
        let mut composer = ChatComposer::new()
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
        let escape = DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: crate::event::ModifiersState::none(),
        };
        assert!(composer.dispatch_event(&escape, &mut ctx, &app));
        assert!(*open.borrow(), "the first Escape only leaves the legacy drilled stage");
        assert!(composer.dispatch_event(&escape, &mut ctx, &app));
        assert!(!*open.borrow(), "the second Escape closes the popover");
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
        let mut menu = tray.popup(Empty::new().with_size(vec2f(80.0, 24.0)).finish());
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

    #[test]
    fn the_last_layer_popover_paints_above_a_covering_sibling() {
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
        let tray = ComposerModelTray::new(harnesses(), state, open)
            .with_current("deepseek-flash", "on")
            .with_last_layer(true);
        let popup = tray.popup(Empty::new().with_size(vec2f(80.0, 24.0)).finish());
        let cover = crate::elements::Container::new(
            Empty::new().with_size(vec2f(900.0, 900.0)).finish(),
        )
        .with_background(crate::elements::Fill::Solid(crate::color::ColorU::new(
            9, 9, 9, 255,
        )))
        .finish();
        let mut root = crate::elements::Stack::new()
            .with_children(vec![popup, cover, HoverChipLayer::new().finish()])
            .finish();
        let _ = root.layout(
            SizeConstraint::loose(vec2f(900.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        root.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|r| r.commands().to_vec())
            .unwrap_or_default();
        let cover_index = commands
            .iter()
            .position(|c| matches!(c, RenderCommand::FillRect { color, .. } if *color == crate::color::ColorU::new(9, 9, 9, 255)))
            .expect("cover paints");
        let menu_index = commands
            .iter()
            .position(|c| matches!(c, RenderCommand::DrawText { text, .. } if text == "Agent teamwork"))
            .expect("menu paints");
        assert!(
            menu_index > cover_index,
            "the model popover chain is replayed after the covering sibling"
        );
    }
}
