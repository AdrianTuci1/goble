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
//! **Agent teamwork** row (showing the current state and opening a nested
//! side popover whose title row pairs `Enable agent teamwork` with the On/Off
//! switch above the reference description paragraph) above **Add model**,
//! which opens the Add model overlay directly. The footer is part of the same
//! first popover and never replaces or covers the model list.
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

/// The composer MODEL popover chain's compact card scale (the shared popover
/// chain is the only place 2123-2125 shrink text/icons by 2pt and derive row,
/// padding, gap, separator, footer, width and radius dimensions from them).
pub const MODEL_MENU_WIDTH: f32 = 296.0;
pub const MODEL_MENU_RADIUS: f32 = 10.0;
pub const MODEL_MENU_ICON_SIZE: f32 = 12.0;
/// The composer model popover chain's height cap. At the 1000pt preview window
/// this caps the main picker at ~287pt, about 20% shorter than the previous
/// pass's ~361pt rendered picker (and well below the previous 0.56 cap), while
/// the list still scrolls and the nested flyouts stay clamped inside the window.
pub const MODEL_MENU_MAX_HEIGHT_FACTOR: f32 = 0.41;

/// The Agent teamwork side popover's width: wide enough for the reference
/// explanation to wrap into a short paragraph beside the On/Off switch.
pub const TEAMWORK_PANE_WIDTH: f32 = 240.0;

/// The reference copy under the Agent teamwork switch.
pub const TEAMWORK_PANE_DESCRIPTION: &str = "Coordinate work and progress across agents with a shared task board for better results on complex tasks, with correspondingly higher token costs.";

/// One provider a pane can run, as the popover recognises it: the name its
/// section heading shows and the models that provider runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelTrayHarness {
    /// The provider/harness id the models belong to (`deepseek`, `anthropic`,
    /// `goble`, …).
    pub harness: String,
    pub label: String,
    pub models: Vec<ModelTrayModel>,
    /// An optional configured provider icon; `None` uses the known provider
    /// mark or, for an unknown provider, leaves the icon slot empty.
    pub icon: Option<&'static str>,
    /// Whether this whole group is imported from an external harness. This is
    /// metadata, not a provider-name check: individual models may also carry
    /// the flag.
    pub harness_backed: bool,
}

impl ModelTrayHarness {
    pub fn new(harness: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            harness: harness.into(),
            label: label.into(),
            models: Vec::new(),
            icon: None,
            harness_backed: false,
        }
    }

    pub fn with_models(mut self, models: Vec<ModelTrayModel>) -> Self {
        self.models = models;
        self
    }

    /// Use a configured provider icon for this group's heading and rows.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Mark this group as imported from an external harness.
    pub fn with_harness_backed(mut self, backed: bool) -> Self {
        self.harness_backed = backed;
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
    /// Whether this model was imported from an external harness/CLI. A
    /// harness-backed model lists its thinking levels as inline model rows
    /// instead of a separate Thinking effort submenu.
    pub harness_backed: bool,
    /// Whether the model/harness supports Goble's Agent teamwork toggle.
    pub teamwork: bool,
    /// An optional configured provider icon for this model row. `None` falls
    /// back to the group/provider mark or leaves the slot empty.
    pub icon: Option<&'static str>,
}

impl ModelTrayModel {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            thinking: Vec::new(),
            usable: true,
            harness_backed: false,
            teamwork: true,
            icon: None,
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

    /// Mark this model as imported from an external harness.
    pub fn with_harness_backed(mut self, backed: bool) -> Self {
        self.harness_backed = backed;
        self
    }

    /// Declare whether the model/harness supports Agent teamwork.
    pub fn with_teamwork(mut self, supported: bool) -> Self {
        self.teamwork = supported;
        self
    }

    /// Override the row's provider icon.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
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
    match level.trim().to_ascii_lowercase().as_str() {
        "off" => "Off".to_string(),
        "on" => "On".to_string(),
        "none" => "None".to_string(),
        "minimal" => "Minimal".to_string(),
        "low" => "Low".to_string(),
        "medium" => "Medium".to_string(),
        "high" => "High".to_string(),
        "xhigh" | "x-high" | "extra-high" => "Extra High".to_string(),
        "max" | "maximum" => "Max".to_string(),
        "auto" => "Auto".to_string(),
        "ultracode" => "Ultracode".to_string(),
        "ultrathink" => "Ultrathink".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}

/// A known reasoning/variant label, normalized to its machine id.
fn reasoning_variant_id(label: &str) -> Option<String> {
    let normalized = label
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_'], "-");
    let id = match normalized.as_str() {
        "off" => "off",
        "none" => "none",
        "minimal" => "minimal",
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "extra-high" | "xhigh" | "x-high" => "xhigh",
        "max" | "maximum" => "max",
        "on" => "on",
        "auto" => "auto",
        "ultracode" => "ultracode",
        "ultrathink" => "ultrathink",
        _ => return None,
    };
    Some(id.to_string())
}

/// The display name a model row shows: a stale reasoning parenthetical the
/// integration may have baked into the name (for example `Gemini 4 Hydrogen
/// (Medium)`) is removed, because the row reports the current variant through
/// its own trailing label and selection state instead.
fn clean_model_name(name: &str, thinking: &[String]) -> String {
    let trimmed = name.trim();
    if let Some(open) = trimmed.rfind('(') {
        if trimmed.ends_with(')') && open + 1 < trimmed.len() {
            let inner = &trimmed[open + 1..trimmed.len() - 1];
            let is_variant = reasoning_variant_id(inner).is_some_and(|variant| {
                thinking.is_empty()
                    || thinking
                        .iter()
                        .any(|level| level.eq_ignore_ascii_case(&variant))
            });
            if is_variant {
                let base = trimmed[..open].trim_end();
                if !base.is_empty() {
                    return base.to_string();
                }
            }
        }
    }
    trimmed.to_string()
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
        self.row = selected_flat_index(&flat, model, level).unwrap_or(0);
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
        if let Some(flat) = flat_models(harnesses).get(self.row) {
            if let Some(variant) = flat.variant.as_ref() {
                return variant.clone();
            }
        }
        self.model_at(harnesses)
            .and_then(|model| model.thinking.get(self.level))
            .cloned()
            .unwrap_or_default()
    }
}

/// One selectable entry the composer's model tray reports to its host: the
/// runtime model id plus, for an external harness row, the variant level that
/// is part of that selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelTraySelection {
    pub model_id: String,
    pub variant: Option<String>,
}

/// Every selectable row of the model catalogue in the popover's flat order. A
/// harness-backed model with thinking variants expands to one selection per
/// level (the same order the popover lists them), so a host resolving a row
/// index can persist both the model id and its variant.
pub fn model_tray_selections(harnesses: &[ModelTrayHarness]) -> Vec<ModelTraySelection> {
    flat_models(harnesses)
        .into_iter()
        .map(|flat| ModelTraySelection {
            model_id: flat.id,
            variant: flat.variant,
        })
        .collect()
}

/// The display name of the current model selection: the catalogue's model
/// name, with the selected inline variant appended when the model is
/// harness-backed and has variants.
pub fn model_tray_display_label(
    harnesses: &[ModelTrayHarness],
    model: &str,
    level: &str,
) -> Option<String> {
    let base = model_by_id(harnesses, model)?;
    let group_backed = harnesses
        .iter()
        .find(|group| group.models.iter().any(|candidate| candidate.id == base.id))
        .is_some_and(|group| group.harness_backed);
    let base_name = clean_model_name(&base.name, &base.thinking);
    if (base.harness_backed || group_backed) && !base.thinking.is_empty() {
        let level = if base.thinking.iter().any(|candidate| candidate == level) {
            level.to_string()
        } else {
            base.default_level()
        };
        let label = level_label(&level);
        if label.is_empty() {
            Some(base_name)
        } else {
            Some(format!("{} · {}", base_name, label))
        }
    } else {
        Some(base_name)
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
    /// The inline variant for a harness-backed row; `None` for an ordinary
    /// model row.
    variant: Option<String>,
    harness_backed: bool,
    icon: Option<&'static str>,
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

fn model_rows_for_group(group: &ModelTrayHarness, model: &ModelTrayModel) -> Vec<FlatModel> {
    if !is_usable_model(model) {
        return Vec::new();
    }
    let harness_backed = group.harness_backed || model.harness_backed;
    let icon = model
        .icon
        .or(group.icon)
        .or_else(|| provider_icon(&group.harness));
    let clean_name = clean_model_name(&model.name, &model.thinking);
    let base = |variant: Option<String>| FlatModel {
        id: model.id.clone(),
        name: clean_name.clone(),
        thinking: model.thinking.clone(),
        harness: group.harness.clone(),
        label: group.label.clone(),
        variant,
        harness_backed,
        icon,
    };
    if harness_backed && !model.thinking.is_empty() {
        model
            .thinking
            .iter()
            .map(|level| base(Some(level.clone())))
            .collect()
    } else {
        vec![base(None)]
    }
}

fn flat_models(harnesses: &[ModelTrayHarness]) -> Vec<FlatModel> {
    let mut out = Vec::new();
    for group in harnesses {
        for model in &group.models {
            out.extend(model_rows_for_group(group, model));
        }
    }
    out
}

fn selected_flat_index(flat: &[FlatModel], model: &str, level: &str) -> Option<usize> {
    let mut fallback = None;
    for (index, candidate) in flat.iter().enumerate() {
        if candidate.id != model {
            continue;
        }
        if candidate.variant.is_none() {
            return Some(index);
        }
        if candidate.variant.as_deref() == Some(level) {
            return Some(index);
        }
        if fallback.is_none() {
            fallback = Some(index);
        }
    }
    fallback
}

fn flat_model_selected(flat: &FlatModel, model: &str, level: &str) -> bool {
    if flat.id != model {
        return false;
    }
    if !flat.harness_backed || flat.thinking.is_empty() {
        return true;
    }
    let effective = if flat.thinking.iter().any(|candidate| candidate == level) {
        level
    } else {
        flat.thinking.first().map(String::as_str).unwrap_or("")
    };
    flat.variant.as_deref() == Some(effective)
}

fn effective_level<'a>(flat: &'a FlatModel, level: &'a str) -> &'a str {
    if flat.thinking.iter().any(|candidate| candidate == level) {
        level
    } else {
        flat.thinking.first().map(String::as_str).unwrap_or("")
    }
}

fn model_by_id<'a>(harnesses: &'a [ModelTrayHarness], id: &str) -> Option<&'a ModelTrayModel> {
    harnesses
        .iter()
        .flat_map(|group| group.models.iter())
        .find(|model| model.id == id && is_usable_model(model))
}

/// The provider glyph a group/model row carries, where the app knows one. The
/// DeepSeek mark is its own asset, matching the Anthropic/OpenAI/Google rows.
/// `None` means the provider has no icon: callers reserve an empty icon slot
/// instead of substituting a generic glyph.
pub fn provider_icon(harness: &str) -> Option<&'static str> {
    match harness.trim().to_ascii_lowercase().as_str() {
        "antigravity" => Some("harness-antigravity"),
        "anthropic" | "claude" => Some("harness-claude"),
        "openai" | "codex" => Some("harness-codex"),
        "google" | "gemini" => Some("harness-gemini"),
        "deepseek" | "octomus" => Some("harness-deepseek"),
        "xai" | "x-ai" | "grok" => Some("harness-grok"),
        "kimi" | "moonshot" => Some("harness-kimi"),
        "mistral" => Some("harness-mistral-vibe"),
        "qwen" | "alibaba" => Some("harness-qwen-code"),
        "goble" => Some("harness-goble"),
        _ => goble_core::harness::harness_for(harness).map(|spec| spec.icon),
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
/// straight to the action the app wired. A direct reasoning model carries a
/// nested `Thinking effort` flyout; a harness model lists its variants inline.
/// The footer below a divider carries Agent teamwork (a row that opens its
/// On/Off switch flyout) above Add model.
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
/// under its provider heading, the model in force checked. A direct API model
/// whose provider configuration exposes runtime reasoning levels owns a nested
/// Thinking effort flyout anchored to its row; Agent teamwork is never
/// duplicated in a model row's submenu. A model imported from an external
/// harness lists each thinking variant as its own row in the same list, with
/// no separate Thinking effort submenu. Below the list and a divider sits the
/// Goble footer: Agent teamwork (whose own nested popover carries the On/Off
/// switch) above Add model, which stays the last row.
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
    let mut flat_index = 0usize;
    for group in groups {
        // A provider heading keeps the icon slot even when the provider has no
        // icon, so every heading's label starts on the same pen.
        let group_icon = group.icon.or_else(|| provider_icon(&group.harness));
        let mut heading = PopupMenuItem::new(group.label.clone()).with_icon_slot();
        if let Some(icon) = group_icon {
            heading = heading.with_icon(icon);
        }
        items.push(heading.as_header());
        actions.push(None);
        for model in group.models.iter().filter(|model| is_usable_model(model)) {
            for flat in model_rows_for_group(group, model) {
                let selected = flat_model_selected(&flat, current_model, current_level);
                let mut item = PopupMenuItem::new(flat.name.clone())
                    .with_icon_slot()
                    .selected_if(selected);
                if let Some(icon) = flat.icon {
                    item = item.with_icon(icon);
                }
                if let Some(variant) = flat.variant.as_ref() {
                    let label = level_label(variant);
                    if !label.is_empty() {
                        item = item.with_trailing(label);
                    }
                }
                let mut children = Vec::new();
                if !flat.harness_backed && !flat.thinking.is_empty() {
                    children.push(PopupMenuItem::new("Thinking effort").as_header());
                    let level_now = effective_level(&flat, current_level).to_string();
                    for level in &flat.thinking {
                        let level_id = level.clone();
                        let level_tray = tray.clone();
                        children.push(
                            PopupMenuItem::new(level_label(level))
                                .selected_if(flat.id == current_model && *level == level_now)
                                .with_on_select(move || {
                                    level_tray.take_level_for(flat_index, &level_id);
                                }),
                        );
                    }
                }
                if !children.is_empty() {
                    let parent_tray = tray.clone();
                    item = item.with_children(children).with_on_select(move || {
                        parent_tray.select_model_keep_open(flat_index);
                    });
                }
                items.push(item);
                actions.push(Some(RowAction::Model(flat_index)));
                flat_index += 1;
            }
        }
    }
    // Footer under the model list, below a divider: Agent teamwork above
    // Add model. The Agent teamwork row opens a nested side popover matching
    // the reference: a title row `Enable agent teamwork` with the On/Off
    // switch at the top right and the wrapped explanation below it. There is
    // no extra title or duplicate row. Add model stays the last row and opens
    // the overlay directly; Agent teamwork is a global setting, never a
    // per-model submenu row.
    let state_label = if teamwork { "On" } else { "Off" };
    let switch_tray = tray.clone();
    let switch_row = PopupMenuItem::new("Enable agent teamwork")
        .with_wrapped_description(TEAMWORK_PANE_DESCRIPTION)
        .with_switch(teamwork)
        .with_keep_open()
        .with_on_select(move || {
            switch_tray.take(Some(&RowAction::Teamwork));
        });
    let teamwork_row = PopupMenuItem::new("Agent teamwork")
        .with_icon_slot()
        .with_trailing(state_label)
        .with_separator_before()
        .with_submenu_width(TEAMWORK_PANE_WIDTH)
        .with_children(vec![switch_row]);
    items.push(teamwork_row);
    actions.push(None);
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
                            if !child.keep_open {
                                *self.open.borrow_mut() = false;
                                self.close_submenu();
                            }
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

    /// The label the composer chip shows for the current selection: the
    /// catalogue display name, plus the inline variant label when a
    /// harness-backed model is selected.
    pub fn current_label(&self) -> Option<String> {
        model_tray_display_label(&self.harnesses, &self.model, &self.level)
    }

    /// The current model + variant selection, if the catalogue still holds it.
    pub fn current_selection(&self) -> Option<ModelTraySelection> {
        let flat = flat_models(&self.harnesses);
        let index = selected_flat_index(&flat, &self.model, &self.level)?;
        let flat = flat.get(index)?;
        Some(ModelTraySelection {
            model_id: flat.id.clone(),
            variant: flat.variant.clone(),
        })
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

    /// Cap the popover at the host window's Overview max height; the model
    /// chain then applies its own smaller cap (`MODEL_MENU_MAX_HEIGHT_FACTOR`).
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
        // The Goble footer (Agent teamwork above Add model) is pinned below
        // the scrolling model list, under its divider, so a long catalogue
        // never pushes it out of the first popover.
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
        let style = PopupMenuStyle::compact_model();
        let max_width = MODEL_MENU_WIDTH;
        let mut menu = PopupMenu::new(trigger, (*items).clone())
            .with_menu_id(MODEL_TRAY_MENU_ID)
            .with_pinned_footer(footer_start)
            .with_style(style)
            .with_icon_size(MODEL_MENU_ICON_SIZE)
            .with_corner_radius(MODEL_MENU_RADIUS)
            .with_position(PopupMenuPosition::AboveEnd)
            .with_max_width(max_width)
            .with_scaled_max_height(self.max_height * MODEL_MENU_MAX_HEIGHT_FACTOR)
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
                    .with_thinking(vec!["low".to_string(), "high".to_string()]),
                ModelTrayModel::new("deepseek-pro", "DeepSeek Pro").with_teamwork(false),
            ]),
            ModelTrayHarness::new("anthropic", "Anthropic").with_models(vec![ModelTrayModel::new(
                "claude",
                "Claude Sonnet",
            )
            .with_thinking(vec![
                "low".to_string(),
                "medium".to_string(),
                "high".to_string(),
            ])]),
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
            .unwrap_or_else(|| {
                panic!(
                    "no row {label:?}: {:?}",
                    items.iter().map(|i| &i.label).collect::<Vec<_>>()
                )
            })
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

    fn text_origin(commands: &[RenderCommand], label: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("row {label:?} paints"))
    }

    #[test]
    fn deepseek_rows_carry_the_deepseek_logo_at_the_shared_icon_size() {
        assert_eq!(provider_icon("deepseek"), Some("harness-deepseek"));
        assert_eq!(provider_icon("DeepSeek"), Some("harness-deepseek"));
        assert_ne!(provider_icon("deepseek"), Some("sparkle"));
        assert_eq!(provider_icon("acme"), None, "unknown providers have no generic fallback");

        let catalogue = harnesses();
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let tray = ComposerModelTray::new(catalogue, state, Rc::new(RefCell::new(true)))
            .with_current("deepseek-flash", "high")
            .with_teamwork(false);
        let actions = tray.actions();
        let (items, _) = selector_rows(&harnesses(), "deepseek-flash", "high", false, &actions);
        assert_eq!(item(&items, "DeepSeek").icon, Some("harness-deepseek"));
        assert_eq!(item(&items, "DeepSeek Flash").icon, Some("harness-deepseek"));
        assert_eq!(item(&items, "Anthropic").icon, Some("harness-claude"));
        assert_eq!(item(&items, "Claude Sonnet").icon, Some("harness-claude"));

        let (commands, _) = paint_menu(&tray, vec2f(20.0, 700.0), vec2f(900.0, 900.0), None);
        let deepseek_icons: Vec<(Vector2F, f32)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if *name == "harness-deepseek" => Some((*origin, *size)),
                _ => None,
            })
            .collect();
        let claude_icons: Vec<(Vector2F, f32)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if *name == "harness-claude" => Some((*origin, *size)),
                _ => None,
            })
            .collect();
        assert!(deepseek_icons.len() >= 3, "heading + two model rows draw DeepSeek's mark");
        assert!(!texts(&commands).iter().any(|text| text == "sparkle"));
        let size = deepseek_icons[0].1;
        assert!(
            claude_icons.iter().all(|(_, other)| (*other - size).abs() < 0.01),
            "DeepSeek rows use the same 12pt codex/claude row icon size"
        );
        let row_icon_x = deepseek_icons[2].0.x;
        assert!(
            claude_icons.last().is_some_and(|(origin, _)| (origin.x - row_icon_x).abs() < 0.01),
            "provider row icons share the same leading alignment"
        );
        assert_eq!(size, MODEL_MENU_ICON_SIZE);
    }

    #[test]
    fn iconless_providers_and_models_keep_the_same_empty_icon_slot_and_aligned_labels() {
        let catalogue = vec![
            ModelTrayHarness::new("deepseek", "DeepSeek").with_models(vec![
                ModelTrayModel::new("deepseek-flash", "DeepSeek Flash").with_teamwork(false),
            ]),
            ModelTrayHarness::new("acme", "Acme (custom)").with_models(vec![
                ModelTrayModel::new("acme-1", "Acme-1").with_teamwork(false),
                ModelTrayModel::new("acme-2", "Acme-2").with_teamwork(false),
            ]),
        ];
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let tray = ComposerModelTray::new(
            catalogue.clone(),
            state,
            Rc::new(RefCell::new(true)),
        )
        .with_current("acme-1", "")
        .with_teamwork(false);
        let actions = tray.actions();
        let (items, _) = selector_rows(&catalogue, "acme-1", "", false, &actions);
        assert_eq!(item(&items, "DeepSeek").icon, Some("harness-deepseek"));
        assert_eq!(item(&items, "DeepSeek Flash").icon, Some("harness-deepseek"));
        let acme_heading = item(&items, "Acme (custom)");
        assert_eq!(acme_heading.icon, None, "an unknown provider has no fallback icon");
        assert!(acme_heading.reserve_icon_slot, "its heading keeps the icon slot");
        let selected_iconless = item(&items, "Acme-1");
        assert_eq!(selected_iconless.icon, None);
        assert!(selected_iconless.reserve_icon_slot);
        assert!(selected_iconless.selected);
        let other_iconless = item(&items, "Acme-2");
        assert_eq!(other_iconless.icon, None);
        assert!(other_iconless.reserve_icon_slot);

        let (commands, _) = paint_menu(&tray, vec2f(20.0, 700.0), vec2f(900.0, 900.0), None);
        let heading_x = text_origin(&commands, "DeepSeek").x;
        assert!(
            (text_origin(&commands, "Acme (custom)").x - heading_x).abs() < 0.01,
            "iconless provider headings align with iconed headings"
        );
        let model_x = text_origin(&commands, "DeepSeek Flash").x;
        let selected_x = text_origin(&commands, "Acme-1").x;
        assert!(
            (selected_x - model_x).abs() < 0.01,
            "a selected iconless model keeps the iconed row's label pen"
        );
        assert!(
            (text_origin(&commands, "Acme-2").x - model_x).abs() < 0.01,
            "an unselected iconless model keeps the iconed row's label pen"
        );
        for fallback in ["plug", "harness-goble"] {
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, .. } if *name == fallback
                )),
                "no generic fallback glyph {fallback} is drawn"
            );
        }

        // Hovering the selected iconless row keeps the same empty slot.
        let hover = text_origin(&commands, "Acme-1") + vec2f(20.0, 4.0);
        let (hovered, _) =
            paint_menu(&tray, vec2f(20.0, 700.0), vec2f(900.0, 900.0), Some(hover));
        assert!(
            (text_origin(&hovered, "Acme-1").x - selected_x).abs() < 0.01,
            "hover/active state keeps the reserved icon slot"
        );
    }

    #[test]
    fn opening_the_popover_lists_real_reasoning_levels_and_footer_teamwork_above_add_model() {
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            teamwork: false,
            ..ModelTrayState::default()
        }));
        let tray = ComposerModelTray::new(harnesses(), state, Rc::new(RefCell::new(true)))
            .with_current("deepseek-flash", "high")
            .with_teamwork(false);
        let actions = tray.actions();
        let (items, actions_vec) =
            selector_rows(&harnesses(), "deepseek-flash", "high", false, &actions);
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
            "the model list is followed by the Agent teamwork row and then Add model"
        );
        assert!(!labels.contains(&"Back"));
        assert!(!labels.contains(&"Manage models"));
        let flash = item(&items, "DeepSeek Flash");
        assert!(flash.selected, "the model in force carries the check");
        assert_eq!(actions_vec[1], Some(RowAction::Model(0)));
        assert_eq!(actions_vec[2], Some(RowAction::Model(1)));
        assert_eq!(actions_vec[4], Some(RowAction::Model(2)));
        assert_eq!(actions_vec[5], None);
        assert_eq!(actions_vec[6], Some(RowAction::AddModel));
        let teamwork = item(&items, "Agent teamwork");
        assert!(teamwork.separator_before, "the footer sits below a divider");
        assert_eq!(teamwork.trailing.as_deref(), Some("Off"));
        assert_eq!(
            teamwork.submenu_width,
            Some(TEAMWORK_PANE_WIDTH),
            "the teamwork side pane is wide enough to wrap the explanation"
        );
        assert_eq!(teamwork.children.len(), 1, "the footer row opens its side popover");
        let switch = &teamwork.children[0];
        assert_eq!(switch.label, "Enable agent teamwork");
        assert_eq!(switch.switch, Some(false));
        assert_eq!(switch.trailing, None, "the switch is the only state control, no duplicate On/Off text");
        assert!(switch.description_wrap, "the explanation wraps below the title row");
        assert_eq!(
            switch.description.as_deref(),
            Some(TEAMWORK_PANE_DESCRIPTION)
        );
        assert!(switch.keep_open, "the switch stays open when toggled");
        let add = item(&items, "Add model");
        assert!(
            !add.separator_before,
            "Add model is the last footer row under Agent teamwork"
        );
        assert!(
            labels.iter().position(|label| *label == "Agent teamwork")
                < labels.iter().position(|label| *label == "Add model"),
            "Agent teamwork sits above Add model"
        );

        let flash_children: Vec<&str> = flash.children.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            flash_children,
            vec!["Thinking effort", "Low", "High"],
            "DeepSeek's declared levels appear, not a generic off/on list, and no teamwork duplication"
        );
        assert!(flash.children[2].selected, "High is in force");
        assert!(!flash.children[1].selected);
        assert!(
            item(&items, "DeepSeek Pro").children.is_empty(),
            "a non-reasoning model has no submenu"
        );
        assert_eq!(
            item(&items, "Claude Sonnet")
                .children
                .iter()
                .map(|r| r.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Thinking effort", "Low", "Medium", "High"]
        );
        assert!(
            !item(&items, "Claude Sonnet")
                .children
                .iter()
                .any(|child| child.label == "Off" || child.label == "On"),
            "no hardcoded demo level list is shown"
        );
        assert!(
            !labels.contains(&"Back"),
            "no legacy drilled stage row is shown"
        );
    }

    #[test]
    fn a_model_without_reasoning_has_no_thinking_effort_submenu() {
        let catalogue = vec![ModelTrayHarness::new("openai", "OpenAI")
            .with_models(vec![ModelTrayModel::new("gpt-4o", "GPT-4o").with_teamwork(false)])];
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let tray =
            ComposerModelTray::new(catalogue.clone(), state, Rc::new(RefCell::new(true)))
                .with_current("gpt-4o", "");
        let actions = tray.actions();
        let (items, _) = selector_rows(&catalogue, "gpt-4o", "", false, &actions);
        let row = item(&items, "GPT-4o");
        assert!(
            !row.children.iter().any(|child| child.label == "Thinking effort"),
            "a non-reasoning model has no Thinking effort submenu: {:?}",
            row.children.iter().map(|c| &c.label).collect::<Vec<_>>()
        );
        assert!(row.children.is_empty());
    }

    #[test]
    fn harness_variant_label_tracks_default_and_updated_selection_without_stale_parentheses() {
        let catalogue = vec![ModelTrayHarness::new("antigravity", "Antigravity")
            .with_harness_backed(true)
            .with_models(vec![ModelTrayModel::new(
                "gemini-4-hydrogen",
                "Gemini 4 Hydrogen (Medium)",
            )
            .with_thinking(vec!["medium".to_string(), "high".to_string()])])];
        let state = Rc::new(RefCell::new(ModelTrayState::default()));
        let open = Rc::new(RefCell::new(true));
        let tray_default = ComposerModelTray::new(catalogue.clone(), state.clone(), open.clone())
            .with_current("gemini-4-hydrogen", "");
        assert_eq!(
            tray_default.current_label().as_deref(),
            Some("Gemini 4 Hydrogen · Medium"),
            "an unset level resolves to the model's default variant"
        );
        let actions = tray_default.actions();
        let (items, _) = selector_rows(&catalogue, "gemini-4-hydrogen", "", false, &actions);
        let rows: Vec<&PopupMenuItem> = items
            .iter()
            .filter(|row| row.label == "Gemini 4 Hydrogen")
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].trailing.as_deref(), Some("Medium"));
        assert_eq!(rows[1].trailing.as_deref(), Some("High"));
        assert!(rows[0].selected, "the default variant is the current entry");
        assert!(!rows[1].selected);
        assert!(
            items.iter().all(|row| !row.label.contains('(')),
            "no stale parenthetical variant label is rendered: {:?}",
            items.iter().map(|row| &row.label).collect::<Vec<_>>()
        );
        assert_eq!(
            tray_default.current_selection(),
            Some(ModelTraySelection {
                model_id: "gemini-4-hydrogen".to_string(),
                variant: Some("medium".to_string()),
            })
        );

        let tray_high = ComposerModelTray::new(
            catalogue.clone(),
            Rc::new(RefCell::new(ModelTrayState::default())),
            Rc::new(RefCell::new(true)),
        )
        .with_current("gemini-4-hydrogen", "high");
        assert_eq!(
            tray_high.current_label().as_deref(),
            Some("Gemini 4 Hydrogen · High"),
            "changing the variant updates the selected label"
        );
        let actions = tray_high.actions();
        let (items, _) = selector_rows(&catalogue, "gemini-4-hydrogen", "high", false, &actions);
        let rows: Vec<&PopupMenuItem> = items
            .iter()
            .filter(|row| row.label == "Gemini 4 Hydrogen")
            .collect();
        assert!(!rows[0].selected);
        assert!(rows[1].selected, "the picker's current entry matches the running variant");
        assert_eq!(
            tray_high.current_selection(),
            Some(ModelTraySelection {
                model_id: "gemini-4-hydrogen".to_string(),
                variant: Some("high".to_string()),
            })
        );
    }

    #[test]
    fn harness_backed_models_list_inline_variants_without_a_thinking_submenu() {
        let catalogue = vec![ModelTrayHarness::new("antigravity", "Antigravity")
            .with_harness_backed(true)
            .with_models(vec![
                ModelTrayModel::new("gemini-4-hydrogen", "Gemini 4 Hydrogen")
                    .with_thinking(vec!["medium".to_string(), "high".to_string()]),
                ModelTrayModel::new("claude-sonnet-4-5", "Claude Sonnet 4.5"),
            ])];
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(catalogue.clone(), state.clone(), open.clone())
            .with_current("gemini-4-hydrogen", "high");
        let actions = tray.actions();
        let (items, actions_vec) =
            selector_rows(&catalogue, "gemini-4-hydrogen", "high", false, &actions);
        let labels: Vec<&str> = items.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "Antigravity",
                "Gemini 4 Hydrogen",
                "Gemini 4 Hydrogen",
                "Claude Sonnet 4.5",
                "Agent teamwork",
                "Add model",
            ],
            "harness variants are separate rows in the same model list"
        );
        let variants: Vec<&PopupMenuItem> = items
            .iter()
            .filter(|row| row.label == "Gemini 4 Hydrogen")
            .collect();
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].trailing.as_deref(), Some("Medium"));
        assert_eq!(variants[1].trailing.as_deref(), Some("High"));
        assert_eq!(variants[0].icon, Some("harness-antigravity"));
        assert_eq!(variants[1].icon, Some("harness-antigravity"));
        assert!(!variants[0].selected);
        assert!(variants[1].selected, "current variant is checked");
        for variant in &variants {
            assert!(
                variant.children.is_empty(),
                "a harness variant has no extra Thinking effort/teamwork submenu"
            );
        }
        let claude = item(&items, "Claude Sonnet 4.5");
        assert!(claude.children.is_empty(), "harness models never open a submenu");
        assert_eq!(actions_vec[1], Some(RowAction::Model(0)));
        assert_eq!(actions_vec[2], Some(RowAction::Model(1)));
        assert_eq!(
            model_tray_selections(&catalogue),
            vec![
                ModelTraySelection {
                    model_id: "gemini-4-hydrogen".to_string(),
                    variant: Some("medium".to_string()),
                },
                ModelTraySelection {
                    model_id: "gemini-4-hydrogen".to_string(),
                    variant: Some("high".to_string()),
                },
                ModelTraySelection {
                    model_id: "claude-sonnet-4-5".to_string(),
                    variant: None,
                },
            ]
        );

        let mut seeded = ModelTrayState::default();
        seeded.seed(&catalogue, "gemini-4-hydrogen", "high");
        assert_eq!(seeded.row, 1, "seed lands on the variant row in force");
        assert_eq!(seeded.level_at(&catalogue), "high");
        let tray_at_high = ComposerModelTray::new(
            catalogue.clone(),
            Rc::new(RefCell::new(ModelTrayState {
                seeded: true,
                row: 1,
                ..ModelTrayState::default()
            })),
            Rc::new(RefCell::new(false)),
        )
        .with_current("gemini-4-hydrogen", "high");
        assert_eq!(
            tray_at_high.current_label().as_deref(),
            Some("Gemini 4 Hydrogen · High"),
            "the composer chip reflects the selected variant"
        );
        assert_eq!(
            tray_at_high.current_selection(),
            Some(ModelTraySelection {
                model_id: "gemini-4-hydrogen".to_string(),
                variant: Some("high".to_string()),
            })
        );
    }

    #[test]
    fn teamwork_lives_in_the_footer_side_popover_and_never_in_model_submenus() {
        let catalogue = vec![
            ModelTrayHarness::new("anthropic", "Anthropic").with_models(vec![
                ModelTrayModel::new("claude-supported", "Claude Supported")
                    .with_thinking(vec!["low".to_string(), "high".to_string()]),
                ModelTrayModel::new("claude-no-team", "Claude No Team").with_teamwork(false),
                ModelTrayModel::new("claude-team-only", "Claude Team Only").with_teamwork(true),
            ]),
            ModelTrayHarness::new("antigravity", "Antigravity")
                .with_harness_backed(true)
                .with_models(vec![ModelTrayModel::new(
                    "gemini-4-hydrogen",
                    "Gemini 4 Hydrogen",
                )
                .with_thinking(vec!["medium".to_string(), "high".to_string()])
                .with_teamwork(true)]),
        ];
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            teamwork: true,
            ..ModelTrayState::default()
        }));
        let open = Rc::new(RefCell::new(true));
        let toggled = Rc::new(RefCell::new(None));
        let toggle_log = toggled.clone();
        let tray = ComposerModelTray::new(catalogue.clone(), state.clone(), open.clone())
            .with_current("claude-supported", "high")
            .with_teamwork(true)
            .with_on_toggle_teamwork(move |on| *toggle_log.borrow_mut() = Some(on));
        let actions = tray.actions();
        let (items, _) = selector_rows(&catalogue, "claude-supported", "high", true, &actions);

        // The footer row opens a side popover whose title row pairs the
        // reference label with one On/Off switch above the wrapped explanation.
        let footer = item(&items, "Agent teamwork");
        assert_eq!(footer.trailing.as_deref(), Some("On"));
        assert_eq!(footer.children.len(), 1);
        let switch = &footer.children[0];
        assert_eq!(switch.label, "Enable agent teamwork");
        assert_eq!(switch.switch, Some(true));
        assert_eq!(switch.trailing, None);
        assert!(switch.description_wrap);
        assert_eq!(
            switch.description.as_deref(),
            Some(TEAMWORK_PANE_DESCRIPTION)
        );
        assert!(switch.keep_open, "the toggle stays open in the flyout");
        (switch.on_select.as_ref().unwrap().borrow_mut())();
        assert_eq!(*toggled.borrow(), Some(false));
        assert!(!state.borrow().teamwork);
        assert!(*open.borrow(), "toggling teamwork keeps the popover chain open");

        // Model rows only carry Thinking effort; Agent teamwork is not
        // duplicated in any model submenu (supported, unsupported or harness).
        for label in ["Claude Supported", "Claude No Team", "Claude Team Only"] {
            let row = item(&items, label);
            assert!(
                !row.children.iter().any(|child| child.label == "Agent teamwork"),
                "{label} must not duplicate the footer teamwork row in its submenu"
            );
        }
        let supported = item(&items, "Claude Supported");
        assert_eq!(
            supported
                .children
                .iter()
                .map(|child| child.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Thinking effort", "Low", "High"]
        );
        let no_team = item(&items, "Claude No Team");
        assert!(no_team.children.is_empty(), "unsupported model has no submenu");
        let team_only = item(&items, "Claude Team Only");
        assert!(team_only.children.is_empty(), "teamwork alone no longer adds a model submenu");
        let gemini = item(&items, "Gemini 4 Hydrogen");
        assert!(gemini.children.is_empty(), "harness rows do not get Goble teamwork");

        // The footer switch is global and present even when no model supports it.
        let only_no_team = vec![ModelTrayHarness::new("anthropic", "Anthropic").with_models(
            vec![ModelTrayModel::new("claude-no-team", "Claude No Team").with_teamwork(false)],
        )];
        let (items, _) = selector_rows(&only_no_team, "claude-no-team", "", false, &actions);
        let footer = item(&items, "Agent teamwork");
        assert_eq!(footer.trailing.as_deref(), Some("Off"));
        assert_eq!(footer.children[0].switch, Some(false));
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
            .with_current("deepseek-flash", "high")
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
            .with_current("deepseek-flash", "high")
            .with_teamwork(false)
            .with_on_toggle_teamwork(move |on| *toggle_log.borrow_mut() = Some(on))
            .with_on_add_model(move || *add_log.borrow_mut() += 1);
        let actions = tray.actions();
        assert!(actions.take(Some(&RowAction::Teamwork)));
        assert_eq!(*toggled.borrow(), Some(true));
        assert!(state.borrow().teamwork);
        assert!(*open.borrow(), "the nested Teamwork toggle stays in the popover");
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
            .with_current("deepseek-flash", "high");
        let actions = tray.actions();
        let (items, _) = selector_rows(&harnesses(), "deepseek-flash", "high", false, &actions);
        let flash = item(&items, "DeepSeek Flash");
        let labels: Vec<&str> = flash.children.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels, vec!["Thinking effort", "Low", "High"]);
        assert!(flash.children[2].selected, "the level in force is checked");
        assert!(!flash.children[1].selected);
        let claude = item(&items, "Claude Sonnet");
        assert_eq!(
            claude
                .children
                .iter()
                .map(|r| r.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Thinking effort", "Low", "Medium", "High"]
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
            .with_current("deepseek-flash", "high")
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
            .with_current("deepseek-flash", "high");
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
    fn compact_model_scale_is_larger_type_with_one_point_more_vertical_padding() {
        let compact = PopupMenuStyle::compact_model();
        let popover = PopupMenuStyle::popover();
        let default = PopupMenuStyle::default();
        assert_eq!(
            compact.label_size,
            13.0,
            "rows, provider headings, submenu options and footer rows are one step up from 12pt"
        );
        assert_eq!(
            compact.description_size, 11.0,
            "descriptions move up one step from 10pt with the labels"
        );
        assert_eq!(
            compact.label_size, popover.label_size - 1.0,
            "compact model type is now one step below the shared popover, not two"
        );
        assert_eq!(compact.description_size, popover.description_size - 1.0);
        assert_eq!(
            compact.indicator_size, 14.0 - 2.0,
            "check/disclosure icons keep their compact 12pt size"
        );
        assert_eq!(MODEL_MENU_ICON_SIZE, 14.0 - 2.0);
        assert_eq!(compact.row_height, Some(18.0));
        assert!(compact.row_height.unwrap() < 20.0, "rows stay compact and single-line");
        assert!(compact.header_with_icon_height < 23.0);
        assert!(compact.header_height < 20.0);
        assert!(compact.description_row_height < popover.description_row_height);
        assert_eq!(compact.panel_padding, 4.0, "horizontal card padding stays 4pt");
        assert_eq!(
            compact.panel_padding_y, 5.0,
            "card top and bottom padding grows by 1pt to 5pt"
        );
        assert_eq!(compact.panel_padding_y, compact.panel_padding + 1.0);
        assert!(compact.panel_padding < popover.panel_padding);
        assert!(compact.item_spacing < popover.item_spacing);
        assert!(compact.separator_height < popover.separator_height);
        assert!(compact.row_padding_x < popover.row_padding_x);
        assert!(compact.row_radius.unwrap() < popover.row_radius.unwrap());
        assert!(compact.submenu_width.unwrap() < 190.0);
        assert!(MODEL_MENU_WIDTH < popover::WIDTH);
        assert!(MODEL_MENU_RADIUS < popover::RADIUS);
        assert_eq!(popover.label_size, 14.0);
        assert_eq!(popover.description_size, 12.0);
        assert_eq!(popover.panel_padding_y, popover::PADDING);
        assert_eq!(default.label_size, popover::LABEL_SIZE);
        assert_eq!(default.panel_padding, popover::PADDING);
        assert_eq!(default.panel_padding_y, popover::PADDING);
        assert_eq!(default.row_radius, None);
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
        .with_current("deepseek-flash", "high");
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
            (panel.width() - MODEL_MENU_WIDTH).abs() < 0.5,
            "the compact model list takes its derived width: {panel:?}"
        );
        assert_eq!(app.open_menus.id(), Some(MODEL_TRAY_MENU_ID));

        let (commands, _) = paint_menu(&tray, vec2f(420.0, 700.0), vec2f(900.0, 900.0), None);
        let card = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    color,
                    corner_radius,
                    rect,
                } if *color == crate::theme::Theme::dark().color(ColorToken::Surface)
                    && (*corner_radius - MODEL_MENU_RADIUS).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the compact model casing paints with its derived radius");
        assert!(card.width() <= MODEL_MENU_WIDTH + 0.5);
        let row_text_sizes: Vec<f32> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text, font_size, ..
                } if text == "DeepSeek Flash" || text == "Add model" => Some(*font_size),
                _ => None,
            })
            .collect();
        assert!(row_text_sizes.len() >= 2);
        assert!(
            row_text_sizes.iter().all(|size| (*size - 13.0).abs() < 0.01),
            "model popover labels are 13pt: {row_text_sizes:?}"
        );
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
            .with_current("deepseek-flash", "high")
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
        let footer_index = commands
            .iter()
            .position(|c| matches!(c, RenderCommand::DrawText { text, .. } if text == "Add model"))
            .expect("menu footer paints");
        assert!(
            footer_index > cover_index,
            "the model popover chain is replayed after the covering sibling"
        );
    }
    #[test]
    fn the_model_popover_max_height_is_another_twenty_percent_smaller_than_the_last_pass() {
        let previous_compact_factor = 0.56_f32;
        assert!(
            MODEL_MENU_MAX_HEIGHT_FACTOR <= previous_compact_factor * 0.8 + 0.001,
            "the cap is at least another 20% below the previous 0.56 compact factor"
        );
        assert!(
            MODEL_MENU_MAX_HEIGHT_FACTOR >= 0.40,
            "the picker still leaves usable room for the scrolling list"
        );
        let many: Vec<ModelTrayModel> = (0..40)
            .map(|index| ModelTrayModel::new(format!("m{index}"), format!("Model {index:02}")))
            .collect();
        let catalogue = vec![ModelTrayHarness::new("openai", "OpenAI").with_models(many)];
        let state = Rc::new(RefCell::new(ModelTrayState {
            seeded: true,
            ..ModelTrayState::default()
        }));
        let tray = ComposerModelTray::new(
            catalogue.clone(),
            state,
            Rc::new(RefCell::new(true)),
        )
        .with_current("m0", "")
        .with_max_height(popover::max_height(900.0));
        let app = AppContext::default();
        app.set_window_size(vec2f(900.0, 900.0));
        let mut menu = tray.popup(Empty::new().with_size(vec2f(80.0, 24.0)).finish());
        menu.layout(
            SizeConstraint::loose(vec2f(900.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.open_menu_surfaces = app.open_menus.surfaces();
        app.open_menus.begin_paint();
        menu.paint(vec2f(500.0, 800.0), &mut ctx, &app);
        app.open_menus.end_paint();
        let panel = app.open_menus.surfaces()[0];
        let shared_cap = popover::max_height(900.0);
        let previous_model_cap = shared_cap * previous_compact_factor;
        let model_cap = shared_cap * MODEL_MENU_MAX_HEIGHT_FACTOR;
        assert!(
            panel.height() <= model_cap + 0.5,
            "the model panel respects its smaller cap: {panel:?} cap {model_cap}"
        );
        assert!(
            panel.height() <= previous_model_cap * 0.8 + 0.5,
            "the many-row model list is at least another 20% shorter than the previous compact cap: {panel:?} vs {previous_model_cap}"
        );
        assert!(
            panel.height() > model_cap - 12.0,
            "the many-row model list fills its smaller cap and scrolls: {panel:?}"
        );

        // A regular popover with the same many rows keeps the shared cap.
        let app2 = AppContext::default();
        app2.set_window_size(vec2f(900.0, 900.0));
        let items = (0..40)
            .map(|index| PopupMenuItem::new(format!("Row {index:02}")))
            .collect();
        let mut plain = PopupMenu::new(
            Empty::new().with_size(vec2f(80.0, 24.0)).finish(),
            items,
        )
        .with_style(PopupMenuStyle::popover())
        .with_position(PopupMenuPosition::AboveEnd)
        .with_max_width(popover::WIDTH)
        .with_max_height(shared_cap)
        .with_open(Rc::new(RefCell::new(true)));
        let _ = plain.layout(
            SizeConstraint::loose(vec2f(900.0, 900.0)),
            &mut LayoutContext::default(),
            &app2,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.open_menu_surfaces = app2.open_menus.surfaces();
        app2.open_menus.begin_paint();
        plain.paint(vec2f(500.0, 800.0), &mut ctx, &app2);
        app2.open_menus.end_paint();
        let plain_panel = app2.open_menus.surfaces()[0];
        assert!(
            plain_panel.height() > panel.height() + 40.0,
            "other popovers keep the shared height cap: model {panel:?}, plain {plain_panel:?}"
        );
        assert!(
            plain_panel.height() <= shared_cap + 0.5,
            "the plain popover still respects the shared cap: {plain_panel:?}"
        );
    }

    #[test]
    fn shorter_main_popover_scrolls_and_clamps_the_teamwork_side_pane_in_both_themes() {
        let many: Vec<ModelTrayModel> = (0..36)
            .map(|index| {
                ModelTrayModel::new(
                    format!("model-{index:02}"),
                    format!("Model {index:02}"),
                )
            })
            .collect();
        let catalogue = vec![ModelTrayHarness::new("openai", "OpenAI").with_models(many)];
        let window = vec2f(1600.0, 1000.0);
        for (label, theme) in [("dark", crate::theme::Theme::dark()), ("light", crate::theme::Theme::light())] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            app.set_window_size(window);
            let state = Rc::new(RefCell::new(ModelTrayState {
                seeded: true,
                teamwork: true,
                ..ModelTrayState::default()
            }));
            let open = Rc::new(RefCell::new(true));
            let tray = ComposerModelTray::new(
                catalogue.clone(),
                Rc::clone(&state),
                Rc::clone(&open),
            )
            .with_current("model-00", "")
            .with_teamwork(true);

            let paint = |cursor: Option<Vector2F>| -> Vec<RenderCommand> {
                let mut menu = tray.popup(Empty::new().with_size(vec2f(80.0, 24.0)).finish());
                menu.layout(
                    SizeConstraint::loose(window),
                    &mut LayoutContext::default(),
                    &app,
                );
                let mut ctx = PaintContext::new(Renderer::new());
                if let Some(point) = cursor {
                    ctx.cursor_inside = true;
                    ctx.cursor_position = point;
                }
                ctx.open_menu_surfaces = app.open_menus.surfaces();
                app.open_menus.begin_paint();
                menu.paint(vec2f(1200.0, 850.0), &mut ctx, &app);
                app.open_menus.end_paint();
                ctx.renderer
                    .take()
                    .map(|renderer| renderer.commands().to_vec())
                    .unwrap_or_default()
            };
            let rest = paint(None);
            let footer_origin = rest
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Agent teamwork" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label}: footer Agent teamwork row paints"));
            let hover_point = footer_origin + vec2f(24.0, 5.0);
            let mut side = Vec::new();
            for _ in 0..3 {
                side = paint(Some(hover_point));
            }
            let side_texts = texts(&side);
            assert!(
                side_texts.iter().any(|text| text == "Enable agent teamwork"),
                "{label}: the side pane paints its reference title: {side_texts:?}"
            );
            assert_eq!(
                side_texts
                    .iter()
                    .filter(|text| *text == TEAMWORK_PANE_DESCRIPTION)
                    .count(),
                1,
                "{label}: the wrapped description paints once: {side_texts:?}"
            );
            let description_width = side
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text, max_width, ..
                    } if text == TEAMWORK_PANE_DESCRIPTION => Some(*max_width),
                    _ => None,
                })
                .expect("the description draw command");
            assert!(
                description_width.is_finite() && description_width < 230.0,
                "{label}: the description wraps within the 240pt side pane: {description_width}"
            );
            assert_eq!(
                side_texts.iter().filter(|text| *text == "Agent teamwork").count(),
                1,
                "{label}: the footer summary is the only Agent teamwork label: {side_texts:?}"
            );

            let surfaces = app.open_menus.surfaces();
            assert!(
                surfaces.len() >= 2,
                "{label}: the main list and teamwork side pane report surfaces: {surfaces:?}"
            );
            let main = surfaces
                .iter()
                .copied()
                .max_by(|a, b| a.width().total_cmp(&b.width()))
                .expect("the main model popover surface");
            let shared_cap = popover::max_height(window.y);
            let new_cap = shared_cap * MODEL_MENU_MAX_HEIGHT_FACTOR;
            let previous_cap = shared_cap * 0.56;
            assert!(
                main.height() <= new_cap + 0.5,
                "{label}: the main picker respects the new smaller cap: {main:?} vs {new_cap}"
            );
            assert!(
                main.height() <= previous_cap * 0.8 + 0.5,
                "{label}: the main picker is at least another 20% shorter than the last pass: {main:?} vs {previous_cap}"
            );
            for surface in &surfaces {
                assert!(
                    surface.min_x() >= popover::EDGE_MARGIN - 0.01
                        && surface.max_x() <= window.x - popover::EDGE_MARGIN + 0.01
                        && surface.min_y() >= popover::EDGE_MARGIN - 0.01
                        && surface.max_y() <= window.y - popover::EDGE_MARGIN + 0.01,
                    "{label}: every nested surface stays clamped inside the window: {surface:?}"
                );
            }
        }
    }

    #[test]
    fn compact_geometry_paints_the_picker_about_thirty_percent_shorter() {
        let catalogue = harnesses();
        let app = AppContext::default();
        app.set_window_size(vec2f(900.0, 900.0));
        let model_style = PopupMenuStyle::compact_model();
        let old_style = PopupMenuStyle {
            row_height: Some(26.0),
            row_radius: Some(7.0),
            description_row_height: 38.0,
            submenu_width: Some(186.0),
            panel_padding: 7.0,
            item_spacing: 1.5,
            separator_height: 8.0,
            separator_padding_y: 3.0,
            content_inset_y: 6.0,
            header_height: 23.0,
            header_with_icon_height: 29.0,
            ..model_style
        };
        let measure = |style: PopupMenuStyle| -> f32 {
            let state = Rc::new(RefCell::new(ModelTrayState {
                seeded: true,
                ..ModelTrayState::default()
            }));
            let tray = ComposerModelTray::new(
                catalogue.clone(),
                state,
                Rc::new(RefCell::new(true)),
            )
            .with_current("deepseek-flash", "high")
            .with_teamwork(false);
            let actions = tray.actions();
            let (items, _) = selector_rows(
                &catalogue,
                "deepseek-flash",
                "high",
                false,
                &actions,
            );
            let mut menu = PopupMenu::new(
                Empty::new().with_size(vec2f(80.0, 24.0)).finish(),
                items,
            )
            .with_style(style)
            .with_icon_size(MODEL_MENU_ICON_SIZE)
            .with_corner_radius(MODEL_MENU_RADIUS)
            .with_position(PopupMenuPosition::AboveEnd)
            .with_max_width(MODEL_MENU_WIDTH)
            .with_scaled_max_height(popover::max_height(900.0) * MODEL_MENU_MAX_HEIGHT_FACTOR)
            .with_open(Rc::new(RefCell::new(true)));
            let _ = menu.layout(
                SizeConstraint::loose(vec2f(900.0, 900.0)),
                &mut LayoutContext::default(),
                &app,
            );
            let mut ctx = PaintContext::new(Renderer::new());
            ctx.open_menu_surfaces = app.open_menus.surfaces();
            app.open_menus.begin_paint();
            menu.paint(vec2f(420.0, 700.0), &mut ctx, &app);
            app.open_menus.end_paint();
            app.open_menus.surfaces()[0].height()
        };
        let old_panel = measure(old_style);
        let new_panel = measure(model_style);
        assert!(
            new_panel <= old_panel * 0.75,
            "the picker is visibly ~30% shorter than the previous compact geometry: new {new_panel}, old {old_panel}"
        );
        assert!(
            new_panel >= old_panel * 0.62,
            "the picker stays legible instead of collapsing: new {new_panel}, old {old_panel}"
        );
    }
}
