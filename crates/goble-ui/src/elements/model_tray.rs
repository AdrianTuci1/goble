//! The composer's model selector: one app-standard popover anchored to the
//! model chip in the input's footer.
//!
//! The menu is a plain [`PopupMenu`] built with [`PopupMenuStyle::popover`] —
//! the same rounded 12 casing, hairline border, soft shadow, hover band,
//! section labels and 14/12 type scale as the approval-mode popover. Models are
//! grouped under the provider that owns them (one section heading per provider,
//! carrying the provider glyph), the model in force carries the popover's
//! trailing check, and the selected model's thinking levels follow under an
//! **Effort** heading. There are no bespoke colours and no second rendering
//! path: the standard popover draws every row.
//!
//! The tree is rebuilt every frame, so the open flag lives with the app
//! ([`ComposerModelTray::open`]). The popover keeps its own hover and keyboard
//! state in the usual way; a taken model is reported to the host as its flat
//! index in the catalogue the app handed over (the same order the app resolves
//! ids in), and a taken level as the harness's own level id.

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

/// The pane the old nested selector could be in. The flat popover no longer
/// nests, but hosts keep the app-owned value; it is unused by this renderer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelTrayPane {
    #[default]
    Root,
    Model,
    Effort,
}

/// The app-owned selection the old nested card carried. The flat popover keeps
/// its own hover and keyboard state, so only the shape hosts referenced
/// survives; the selection itself is published through
/// [`ComposerModelTray::with_current`].
#[derive(Clone, Debug, Default)]
pub struct ModelTrayState {
    pub pane: ModelTrayPane,
    pub cell: usize,
    pub cell_active: bool,
    pub row: usize,
    pub provider: usize,
    pub provider_offset: f32,
    pub model_offset: f32,
    pub effort_offset: f32,
    pub search: String,
    pub teamwork: bool,
    pub level: usize,
    pub seeded: bool,
}

impl ModelTrayState {
    pub fn pane(&self) -> ModelTrayPane {
        self.pane
    }

    /// Keep hosts that seeded the old card compiling: the flat popover has no
    /// per-pane highlight to seed.
    pub fn seed(&mut self, _harnesses: &[ModelTrayHarness], _model: &str, _level: &str) {
        self.seeded = true;
    }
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
    Model(usize),
    Level(String),
}

/// The composer-level key router for the flat popover. The composer's editor
/// sits before the footer in the event tree, so an open popover has to take its
/// keys before the editor sees them (the same seat the old model card had).
/// The router and the rendered [`PopupMenu`] share the open flag and the
/// highlight row, so the keyboard and the painted panel cannot disagree.
#[derive(Clone)]
struct ModelKeyRouter {
    items: Rc<Vec<PopupMenuItem>>,
    actions: Rc<Vec<Option<RowAction>>>,
    open: Rc<RefCell<bool>>,
    keys_enabled: bool,
    highlight: Rc<RefCell<Option<usize>>>,
    on_select_model: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_select_level: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
}

impl ModelKeyRouter {
    fn first_selectable(&self) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item.selected && item.is_selectable())
            .or_else(|| self.items.iter().position(PopupMenuItem::is_selectable))
    }

    fn take(&self, index: usize) {
        *self.open.borrow_mut() = false;
        match self.actions.get(index).and_then(|action| action.as_ref()) {
            Some(RowAction::Model(row)) => {
                if let Some(cb) = self.on_select_model.as_ref() {
                    (cb.borrow_mut())(*row);
                }
            }
            Some(RowAction::Level(level)) => {
                if let Some(cb) = self.on_select_level.as_ref() {
                    (cb.borrow_mut())(level.clone());
                }
            }
            None => {}
        }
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
                *self.open.borrow_mut() = false;
                true
            }
            _ => false,
        }
    }
}

/// Build the popover's rows and their actions from the catalogue. The two
/// vectors share an index, so the standard menu's row index maps straight to
/// the action the app wired.
fn popover_rows(
    harnesses: &[ModelTrayHarness],
    current_model: &str,
    current_level: &str,
) -> (Vec<PopupMenuItem>, Vec<Option<RowAction>>) {
    let mut items = Vec::new();
    let mut actions = Vec::new();
    let mut flat = 0usize;

    // The catalogue is grouped by provider; a group with no models is not a
    // choice and is skipped rather than drawn as an empty heading.
    let groups: Vec<&ModelTrayHarness> = harnesses
        .iter()
        .filter(|group| !group.models.is_empty())
        .collect();
    if groups.is_empty() {
        items.push(PopupMenuItem::new("No models configured").as_header());
        actions.push(None);
        return (items, actions);
    }

    items.push(PopupMenuItem::new("Models").as_header());
    actions.push(None);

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

    // The current model's real thinking levels. A model that declares none gets
    // no effort section rather than invented rows.
    let levels: Vec<String> = harnesses
        .iter()
        .flat_map(|group| group.models.iter())
        .find(|model| model.id == current_model)
        .map(|model| model.thinking.clone())
        .unwrap_or_default();
    if !levels.is_empty() {
        items.push(
            PopupMenuItem::new("Effort")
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

/// What a pane hands a composer: the catalogue, the current selection, the
/// open flag the chip toggles, and the callbacks a taken row reports to.
///
/// The chip and the popover are rebuilt every frame, so the open flag lives
/// with the app and the popover is rebuilt from this handle each frame.
#[derive(Clone)]
pub struct ComposerModelTray {
    pub harnesses: Rc<Vec<ModelTrayHarness>>,
    /// Legacy app-owned selection scratch. The flat popover does not read it.
    pub state: Rc<RefCell<ModelTrayState>>,
    /// Whether the popover is open. The model control toggles it.
    pub open: Rc<RefCell<bool>>,
    /// The model the pane runs and the thinking level in force, so the popover
    /// opens with both marked.
    pub model: String,
    pub level: String,
    pub credential_source: Option<String>,
    /// Legacy: the footer owns the teamwork switch now. Kept so hosts that
    /// still set it compile; the popover draws no second switch.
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

    /// Show where the key came from in the old detail column. Kept for hosts
    /// that set it; the flat popover does not draw a credential line.
    pub fn with_credential_source(mut self, source: Option<String>) -> Self {
        self.credential_source = source;
        self
    }

    /// Legacy: the footer owns the teamwork switch now.
    pub fn with_teamwork(mut self, teamwork: bool) -> Self {
        self.teamwork = teamwork;
        self
    }

    /// Legacy: the footer owns the teamwork callback now.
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

    /// The popover with the keyboard gate the composer's focus state sets and
    /// an optional action the trigger runs when it opens (focusing the pane).
    pub fn popup_with_keys(
        &self,
        trigger: Box<dyn Element>,
        keys_enabled: bool,
        on_open: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    ) -> Box<dyn Element> {
        let (items, actions) = popover_rows(&self.harnesses, &self.model, &self.level);
        let on_select_model = self.on_select_model.clone();
        let on_select_level = self.on_select_level.clone();
        let highlight: Rc<RefCell<Option<usize>>> = Rc::new(RefCell::new(None));
        let items = Rc::new(items);
        let actions = Rc::new(actions);
        let on_select_for_router_model = on_select_model.clone();
        let on_select_for_router_level = on_select_level.clone();
        *self.key_router.borrow_mut() = Some(ModelKeyRouter {
            items: Rc::clone(&items),
            actions: Rc::clone(&actions),
            open: Rc::clone(&self.open),
            keys_enabled,
            highlight: Rc::clone(&highlight),
            on_select_model: on_select_for_router_model,
            on_select_level: on_select_for_router_level,
        });
        let on_select_model = self.on_select_model.clone();
        let on_select_level = self.on_select_level.clone();
        let actions_for_menu = Rc::clone(&actions);
        let mut menu = PopupMenu::new(trigger, (*items).clone())
            .with_menu_id(MODEL_TRAY_MENU_ID)
            .with_style(PopupMenuStyle::popover())
            .with_position(PopupMenuPosition::AboveEnd)
            .with_max_width(popover::WIDTH)
            .with_max_height(self.max_height)
            .with_keyboard_enabled(keys_enabled)
            .with_highlight_index(Rc::clone(&highlight))
            .with_open(Rc::clone(&self.open))
            .with_on_select(move |index| {
                match actions_for_menu
                    .get(index)
                    .and_then(|action| action.as_ref())
                {
                    Some(RowAction::Model(row)) => {
                        if let Some(cb) = on_select_model.as_ref() {
                            (cb.borrow_mut())(*row);
                        }
                    }
                    Some(RowAction::Level(level)) => {
                        if let Some(cb) = on_select_level.as_ref() {
                            (cb.borrow_mut())(level.clone());
                        }
                    }
                    None => {}
                }
            });
        if let Some(on_open) = on_open {
            menu = menu.with_on_trigger(move || (on_open.borrow_mut())());
        }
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
    use crate::elements::{AppContext, Element, LayoutContext, SizeConstraint};
    use crate::geometry::vec2f;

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

    #[test]
    fn the_popover_is_the_standard_popover_with_sections_and_a_check() {
        let (items, actions) = popover_rows(&harnesses(), "deepseek-flash", "on");
        assert_eq!(items[0].label, "Models", "the first section label");
        assert!(items[0].header && !items[0].is_selectable());
        assert_eq!(items[1].label, "DeepSeek", "the provider section label");
        assert!(items[1].header && items[1].icon.is_some());
        assert!(items[2].selected, "the model in force carries the check");
        assert_eq!(
            items[2].icon,
            Some("sparkle"),
            "the row carries its provider glyph"
        );
        assert_eq!(actions[2], Some(RowAction::Model(0)));
        assert_eq!(items[3].label, "DeepSeek Pro");
        assert_eq!(actions[3], Some(RowAction::Model(1)));
        assert_eq!(items[4].label, "Anthropic");
        assert_eq!(items[5].label, "Claude Sonnet");
        assert_eq!(actions[5], Some(RowAction::Model(2)));
        assert_eq!(items[6].label, "Effort");
        assert!(items[6].separator_before, "effort is its own section");
        assert_eq!(items[7].label, "Off");
        assert!(!items[7].selected);
        assert_eq!(items[8].label, "On");
        assert!(items[8].selected, "the level in force carries the check");
        assert_eq!(actions[8], Some(RowAction::Level("on".to_string())));
    }

    #[test]
    fn a_model_with_no_levels_has_no_effort_section() {
        let (items, actions) = popover_rows(&harnesses(), "deepseek-pro", "");
        assert!(
            !items.iter().any(|item| item.label == "Effort"),
            "no invented effort section: {items:?}"
        );
        assert!(actions
            .iter()
            .all(|action| !matches!(action, Some(RowAction::Level(_)))));
        assert!(items[3].selected, "the prose model is the current one");
    }

    #[test]
    fn an_empty_catalogue_says_so_inside_the_same_popover() {
        let (items, actions) = popover_rows(&[], "", "");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "No models configured");
        assert!(items[0].header);
        assert_eq!(actions, vec![None]);
    }

    #[test]
    fn the_popover_opens_above_the_chip_and_inside_the_window() {
        let app = AppContext::default();
        app.set_window_size(vec2f(500.0, 900.0));
        let open = Rc::new(RefCell::new(true));
        let tray = ComposerModelTray::new(
            harnesses(),
            Rc::new(RefCell::new(ModelTrayState::default())),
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
        let mut ctx = crate::elements::PaintContext::new(crate::render::Renderer::new());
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
        assert_eq!(app.open_menus.id(), Some(MODEL_TRAY_MENU_ID));
    }
}
