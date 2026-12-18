//! The sidebar's Customizations page: the Plugins surface.
//!
//! Customizations is its own full content page (not a Settings category), and
//! it hosts the Plugins inventory in the reference's layout: collapsible
//! section headers with count badges and a trailing `+ Create`, then the
//! Plugins, Skills & Rules, Custom Agents and MCP Servers lists. Every entry is
//! a list row with the same height, inset and spacing; there is no plugin grid.
//!
//! The page uses the app's own sheet/row geometry and colour tokens. In
//! particular, a plugin, skill, agent or MCP row is flat at rest and answers
//! the pointer with the same band and text brightening as a sidebar
//! conversation row; no group casing or persistent card is invented here.
//!
//! The two built-in plugin cards (Subagent and Remote Execution) are the
//! product's own set, followed by four configurable surfaces (Search mode,
//! Agent loop, Shell limits and Subagent limits) as list rows of their own.
//! Each surface appears once: the old Web Search and fetch, Agent Loop and
//! Shell cards were folded into those four entries. The Skills &
//! Rules section is not page data: it lists the sixteen skills embedded under
//! `crates/goble-core/assets/bundled/skills`, the same catalog the harness
//! materializes into `~/.goble/bundled/skills` on first run. The local page
//! state (create/remove, collapse/expand, tool toggles, hover, selection) is
//! real and survives the per-frame element rebuild because the app owns it in
//! [`UiState`](crate::state::UiState).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use goble_ui::elements::interactive::{handle_mouse_event, InteractiveState};
use goble_ui::elements::settings::{
    SettingsButton, SettingsRow, SettingsRowStatus, SettingsRowStatusKind, SettingsSection,
    SettingsSelect, SettingsTextField,
};
use goble_ui::elements::text::measure_text;
use goble_ui::elements::{
    AppContext, Border, Button, ButtonVariant, ConstrainedBox, Container, CrossAxisAlignment,
    EdgeInsets, Element, EventContext, Fill, Flex, HoverRow, Icon, KeyHandler, LayoutContext,
    MainAxisAlignment, MainAxisSize, PaintContext, Point, PopupMenu, PopupMenuItem,
    PopupMenuPosition, PopupMenuStyle, Rect, ScrollState, Scrollable, SizeConstraint, Spacer, Text,
    TopbarButton, Wrap,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::{measure_text_family, FontWeight};
use goble_ui::theme::{ColorToken, FontFamily};

use super::shell::{WORKSPACE_MARGIN, WORKSPACE_RADIUS};
use super::snapshot::UiSnapshot;
use super::UiActions;
use crate::ui::settings::SettingsAction;

use goble_core::harness::{
    WebSearchMode, DEFAULT_PARALLEL_TOOL_CALLS, DEFAULT_SHELL_OUTPUT_CAP_BYTES,
    DEFAULT_SHELL_TIMEOUT_MS, MAX_PARALLEL_TOOL_CALLS, MAX_SHELL_OUTPUT_CAP_BYTES,
    MAX_SHELL_TIMEOUT_MS, MIN_PARALLEL_TOOL_CALLS, MIN_SHELL_OUTPUT_CAP_BYTES,
    MIN_SHELL_TIMEOUT_MS,
};
use goble_core::subagent::{
    DEFAULT_SUBAGENT_MAX_DEPTH, DEFAULT_SUBAGENT_PARALLELISM, MAX_SUBAGENT_DEPTH,
    MAX_SUBAGENT_PARALLELISM,
};

/// The page's own inset from the sheet edge.
pub const PLUGINS_PAGE_PADDING: f32 = 32.0;
/// The widest the page's content column grows.
pub const PLUGINS_PAGE_MAX_WIDTH: f32 = 1040.0;
/// The narrowest the centred content column shrinks to before the sheet's own
/// padding takes over.
pub const PLUGINS_PAGE_MIN_WIDTH: f32 = 360.0;
/// The vertical gap between two page sections.
pub const PLUGINS_SECTION_GAP: f32 = 30.0;
/// The row and hover-card corner radius: the app's standard 12.
pub const PLUGINS_RADIUS: f32 = 12.0;
/// A row's content inset.
pub const PLUGINS_ROW_PADDING_X: f32 = 12.0;
pub const PLUGINS_ROW_PADDING_Y: f32 = 10.0;
/// The grouped rows' gutter around their independent hover cards. The rows are
/// flat at rest, so this is the only space between them.
pub const PLUGINS_ROW_GAP: f32 = 2.0;
/// The single-line description size and line box.
pub const PLUGINS_META_SIZE: f32 = 12.0;
pub const PLUGINS_META_LINE: f32 = 1.5;
/// The expanded server's chip flow: a rounded pill per tool, wrapped across the
/// card's full width. The height is fixed so every pill in the flow matches;
/// the radius is half the height, which is what makes it a pill rather than a
/// rounded row.
pub const PLUGINS_MCP_CHIP_HEIGHT: f32 = 26.0;
pub const PLUGINS_MCP_CHIP_PADDING_X: f32 = 10.0;
pub const PLUGINS_MCP_CHIP_GAP: f32 = 8.0;
/// A pill never grows wider than this, however long the tool name is: past the
/// cap the mono label is ellipsized inside the pill.
pub const PLUGINS_MCP_CHIP_MAX_WIDTH: f32 = 280.0;
/// The expanded flow's left inset: the chips line up under the server name,
/// then use the card's full remaining width.
pub const PLUGINS_MCP_TOOLS_INSET_LEFT: f32 = 28.0;
pub const PLUGINS_MCP_TOOLS_INSET_TOP: f32 = 4.0;
pub const PLUGINS_MCP_TOOLS_INSET_BOTTOM: f32 = 8.0;
/// The chip label: mono, the same 12pt body size as the other rows.
const PLUGINS_MCP_CHIP_FONT_SIZE: f32 = 12.0;
const PLUGINS_MCP_CHIP_LINE_HEIGHT: f32 = 1.4;

/// One plugin list row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginCardEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The DSH icon name this row draws. The icon mapping table lives in
    /// `docs/design/plugins.md`; every entry has one, so no row is iconless.
    pub icon: &'static str,
    pub built_in: bool,
}

/// One row in a grouped list section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginListEntry {
    pub id: String,
    /// The visible name: a slash-name for Skills & Rules
    /// (`/octomus-guide`), a plain agent name for Custom Agents.
    pub name: String,
    pub badge: Option<String>,
    pub description: String,
}

/// One tool exposed by an MCP server. The expanded server lists these and a
/// click flips one between enabled and disabled without removing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginMcpTool {
    pub name: String,
    pub enabled: bool,
}

/// One MCP server row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginMcpEntry {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub tools: Vec<PluginMcpTool>,
}

impl PluginMcpEntry {
    pub fn tools_enabled(&self) -> usize {
        self.tools.iter().filter(|tool| tool.enabled).count()
    }

    pub fn tools_disabled(&self) -> usize {
        self.tools.iter().filter(|tool| !tool.enabled).count()
    }

    /// The one-line count drawn immediately after the server name. A server
    /// that is off reports every tool as disabled; an on server counts the
    /// tools still enabled.
    pub fn summary(&self) -> String {
        if self.enabled {
            let n = self.tools_enabled();
            format!("{n} {} enabled", tool_word(n))
        } else {
            let n = self.tools.len();
            format!("{n} {} disabled", tool_word(n))
        }
    }
}

fn tool_word(n: usize) -> &'static str {
    if n == 1 {
        "tool"
    } else {
        "tools"
    }
}

/// One Plugins overlay surface's app-owned state: its open flag, its numeric
/// (or select) drafts, which input holds the caret, whether an edit happened,
/// the last save/reset sentence and its scroll position. The tree is rebuilt
/// every frame, so none of this can live in the elements themselves.
#[derive(Clone, Debug)]
pub struct PluginSurfaceState {
    open: Rc<RefCell<bool>>,
    drafts: Rc<RefCell<Vec<String>>>,
    focus: Rc<RefCell<Option<u8>>>,
    dirty: Rc<RefCell<bool>>,
    status: Rc<RefCell<Option<(bool, String)>>>,
    scroll: Rc<RefCell<ScrollState>>,
    /// The select's open flag, shared so the menu survives a rebuild.
    menu_open: Rc<RefCell<bool>>,
}

impl Default for PluginSurfaceState {
    fn default() -> Self {
        Self::new(&[""])
    }
}

impl PluginSurfaceState {
    fn new(defaults: &[&str]) -> Self {
        Self {
            open: Rc::new(RefCell::new(false)),
            drafts: Rc::new(RefCell::new(
                defaults.iter().map(|value| value.to_string()).collect(),
            )),
            focus: Rc::new(RefCell::new(None)),
            dirty: Rc::new(RefCell::new(false)),
            status: Rc::new(RefCell::new(None)),
            scroll: Rc::new(RefCell::new(ScrollState::default())),
            menu_open: Rc::new(RefCell::new(false)),
        }
    }

    pub fn is_open(&self) -> bool {
        *self.open.borrow()
    }

    /// Stack this surface. A clean surface adopts the stored values; a dirty
    /// one keeps the draft Back/Escape left behind.
    fn open(&self, stored: &[String]) {
        if !*self.dirty.borrow() {
            *self.drafts.borrow_mut() = stored.to_vec();
        }
        *self.focus.borrow_mut() = None;
        *self.status.borrow_mut() = None;
        *self.menu_open.borrow_mut() = false;
        *self.open.borrow_mut() = true;
    }

    /// Back/Escape: hide the surface and leave every draft untouched.
    fn close(&self) {
        *self.open.borrow_mut() = false;
        *self.focus.borrow_mut() = None;
        *self.menu_open.borrow_mut() = false;
    }

    pub fn draft(&self, index: usize) -> String {
        self.drafts.borrow().get(index).cloned().unwrap_or_default()
    }

    pub fn set_draft(&self, index: usize, value: String) {
        let mut drafts = self.drafts.borrow_mut();
        if drafts.len() <= index {
            drafts.resize(index + 1, String::new());
        }
        drafts[index] = value;
        drop(drafts);
        *self.dirty.borrow_mut() = true;
        *self.status.borrow_mut() = None;
    }

    pub fn set_focus(&self, input: u8, focused: bool) {
        if focused {
            *self.focus.borrow_mut() = Some(input);
        } else if *self.focus.borrow() == Some(input) {
            *self.focus.borrow_mut() = None;
        }
    }

    pub fn focus(&self) -> Option<u8> {
        *self.focus.borrow()
    }

    pub fn mark_saved(&self, values: &[String], message: String) {
        *self.drafts.borrow_mut() = values.to_vec();
        *self.dirty.borrow_mut() = false;
        *self.status.borrow_mut() = Some((true, message));
    }

    pub fn mark_reset(&self, defaults: &[String], message: String) {
        *self.drafts.borrow_mut() = defaults.to_vec();
        *self.dirty.borrow_mut() = false;
        *self.status.borrow_mut() = Some((true, message));
    }

    pub fn set_error(&self, message: String) {
        *self.status.borrow_mut() = Some((false, message));
    }

    pub fn status(&self) -> Option<(bool, String)> {
        self.status.borrow().clone()
    }

    pub fn scroll(&self) -> Rc<RefCell<ScrollState>> {
        Rc::clone(&self.scroll)
    }

    pub fn menu_open(&self) -> Rc<RefCell<bool>> {
        Rc::clone(&self.menu_open)
    }
}

/// App-owned state for the Plugins page, shared by the per-frame builder.
///
/// The vectors are the page's live data. The `Rc` cells are the interaction
/// state the tree cannot own because it is rebuilt every frame: the menu open
/// flags (keyed by trigger), the hover cell (the row styling lags paint by one
/// frame exactly like the sidebar's rows), the selected row, the collapsed
/// sections and the page's scroll offset.
#[derive(Clone, Debug)]
pub struct PluginsPageState {
    pub cards: Vec<PluginCardEntry>,
    pub skills: Vec<PluginListEntry>,
    pub agents: Vec<PluginListEntry>,
    pub mcps: Vec<PluginMcpEntry>,
    pub selected: Rc<RefCell<Option<String>>>,
    pub hover: Rc<RefCell<Option<String>>>,
    pub collapsed: Rc<RefCell<HashSet<String>>>,
    /// The servers whose tool lists are expanded. Collapsed by default.
    pub expanded: Rc<RefCell<HashSet<String>>>,
    pub scroll: Rc<RefCell<ScrollState>>,
    /// The server whose Delete is waiting for its confirmation.
    pub delete_confirm: Rc<RefCell<Option<String>>>,
    /// Whether the Plugins → Subagent limits surface is stacked over the page.
    pub limits_open: Rc<RefCell<bool>>,
    /// The two numeric inputs' uncommitted text. Kept here so Back/Escape and
    /// the per-frame rebuild never lose what the user typed.
    pub limits_depth_draft: Rc<RefCell<String>>,
    pub limits_parallel_draft: Rc<RefCell<String>>,
    /// Which input holds the caret (0 depth, 1 parallelism).
    pub limits_focus: Rc<RefCell<Option<u8>>>,
    /// Whether an input was edited since the surface adopted the stored value.
    /// A clean surface re-reads the file when it opens; a dirty one keeps the
    /// draft across Back/Escape.
    pub limits_dirty: Rc<RefCell<bool>>,
    /// The last save/reset outcome: `(success, sentence)`.
    pub limits_status: Rc<RefCell<Option<(bool, String)>>>,
    pub limits_scroll: Rc<RefCell<ScrollState>>,
    /// Plugins → Search: a select whose draft is the mode's stable key.
    pub search: PluginSurfaceState,
    /// Plugins → Agent Loop: one numeric draft.
    pub agent_loop: PluginSurfaceState,
    /// Plugins → Shell: timeout and output-cap drafts, in that order.
    pub shell: PluginSurfaceState,
    /// Plugins → Computer use: enabled, allow system input, consent mode drafts.
    pub cua: PluginSurfaceState,
    status: Rc<RefCell<Option<String>>>,
    flags: Rc<RefCell<HashMap<String, Rc<RefCell<bool>>>>>,
    next_id: u64,
}

impl Default for PluginsPageState {
    fn default() -> Self {
        Self {
            cards: built_in_plugins(),
            skills: built_in_skills(),
            agents: built_in_agents(),
            mcps: built_in_mcps(),
            selected: Rc::new(RefCell::new(None)),
            hover: Rc::new(RefCell::new(None)),
            collapsed: Rc::new(RefCell::new(HashSet::new())),
            expanded: Rc::new(RefCell::new(HashSet::new())),
            scroll: Rc::new(RefCell::new(ScrollState::default())),
            delete_confirm: Rc::new(RefCell::new(None)),
            limits_open: Rc::new(RefCell::new(false)),
            limits_depth_draft: Rc::new(RefCell::new(DEFAULT_SUBAGENT_MAX_DEPTH.to_string())),
            limits_parallel_draft: Rc::new(RefCell::new(DEFAULT_SUBAGENT_PARALLELISM.to_string())),
            limits_focus: Rc::new(RefCell::new(None)),
            limits_dirty: Rc::new(RefCell::new(false)),
            limits_status: Rc::new(RefCell::new(None)),
            limits_scroll: Rc::new(RefCell::new(ScrollState::default())),
            search: PluginSurfaceState::new(&["automatic"]),
            agent_loop: PluginSurfaceState::new(&["10"]),
            shell: PluginSurfaceState::new(&["60000", "64000"]),
            cua: PluginSurfaceState::new(&["false", "false", "ask"]),
            status: Rc::new(RefCell::new(None)),
            flags: Rc::new(RefCell::new(HashMap::new())),
            next_id: 1,
        }
    }
}

impl PluginsPageState {
    /// The two built-in plugin cards, exactly the product's own set. The four
    /// configurable surfaces are separate rows rendered by the page, so no
    /// surface is represented twice (no "Agent Loop" card next to an
    /// "Agent loop" entry).
    pub fn built_in_cards() -> Vec<PluginCardEntry> {
        built_in_plugins()
    }

    /// The open flag for one menu trigger. App-owned so a menu survives the
    /// frame rebuild; created on first use.
    pub fn flag(&self, key: impl Into<String>) -> Rc<RefCell<bool>> {
        let key = key.into();
        self.flags
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| Rc::new(RefCell::new(false)))
            .clone()
    }

    pub fn status(&self) -> Option<String> {
        self.status.borrow().clone()
    }

    // ---- Plugins → Subagent limits -------------------------------------

    pub fn limits_open(&self) -> bool {
        *self.limits_open.borrow()
    }

    /// Stack the limits surface over the Plugins page. A clean surface adopts
    /// the values in the file; a dirty one keeps the draft Back/Escape left.
    pub fn open_limits(&self, stored_depth: u32, stored_parallel: u32) {
        self.hide_overlay_surfaces();
        if !*self.limits_dirty.borrow() {
            *self.limits_depth_draft.borrow_mut() = stored_depth.to_string();
            *self.limits_parallel_draft.borrow_mut() = stored_parallel.to_string();
        }
        *self.limits_focus.borrow_mut() = None;
        *self.limits_status.borrow_mut() = None;
        *self.limits_open.borrow_mut() = true;
    }

    /// Back/Escape: hide the surface, leaving the Plugins page and any
    /// uncommitted draft exactly as they were.
    pub fn close_limits(&self) {
        *self.limits_open.borrow_mut() = false;
        *self.limits_focus.borrow_mut() = None;
    }

    pub fn limits_depth_draft(&self) -> String {
        self.limits_depth_draft.borrow().clone()
    }

    pub fn limits_parallel_draft(&self) -> String {
        self.limits_parallel_draft.borrow().clone()
    }

    pub fn set_limits_depth_draft(&self, value: String) {
        *self.limits_depth_draft.borrow_mut() = value;
        *self.limits_dirty.borrow_mut() = true;
        *self.limits_status.borrow_mut() = None;
    }

    pub fn set_limits_parallel_draft(&self, value: String) {
        *self.limits_parallel_draft.borrow_mut() = value;
        *self.limits_dirty.borrow_mut() = true;
        *self.limits_status.borrow_mut() = None;
    }

    pub fn set_limits_focus(&self, input: u8, focused: bool) {
        if focused {
            *self.limits_focus.borrow_mut() = Some(input);
        } else if *self.limits_focus.borrow() == Some(input) {
            *self.limits_focus.borrow_mut() = None;
        }
    }

    pub fn limits_focus(&self) -> Option<u8> {
        *self.limits_focus.borrow()
    }

    /// Adopt the values a successful save wrote. The draft becomes the stored
    /// pair, so a second Save writes exactly what the page shows.
    pub fn mark_limits_saved(&self, depth: u32, parallel: u32, message: String) {
        *self.limits_depth_draft.borrow_mut() = depth.to_string();
        *self.limits_parallel_draft.borrow_mut() = parallel.to_string();
        *self.limits_dirty.borrow_mut() = false;
        *self.limits_status.borrow_mut() = Some((true, message));
    }

    /// Reset writes the schema defaults back through the settings service and
    /// shows them in the two inputs.
    pub fn mark_limits_reset(&self, message: String) {
        *self.limits_depth_draft.borrow_mut() = DEFAULT_SUBAGENT_MAX_DEPTH.to_string();
        *self.limits_parallel_draft.borrow_mut() = DEFAULT_SUBAGENT_PARALLELISM.to_string();
        *self.limits_dirty.borrow_mut() = false;
        *self.limits_status.borrow_mut() = Some((true, message));
    }

    pub fn set_limits_error(&self, message: String) {
        *self.limits_status.borrow_mut() = Some((false, message));
    }

    pub fn limits_status(&self) -> Option<(bool, String)> {
        self.limits_status.borrow().clone()
    }

    /// Hide every overlay surface, so opening one never leaves another stacked
    /// under it. The Plugins page itself is untouched.
    fn hide_overlay_surfaces(&self) {
        *self.limits_open.borrow_mut() = false;
        *self.limits_focus.borrow_mut() = None;
        self.search.close();
        self.agent_loop.close();
        self.shell.close();
        self.cua.close();
    }

    /// Whether any settings surface is stacked over the Plugins page.
    pub fn surface_open(&self) -> bool {
        self.limits_open()
            || self.search_open()
            || self.agent_loop_open()
            || self.shell_open()
            || self.cua_open()
    }

    /// Escape/Back from the top: close the one open surface and leave the page.
    pub fn close_surface(&self) {
        if self.limits_open() {
            self.close_limits();
        } else if self.search_open() {
            self.close_search();
        } else if self.agent_loop_open() {
            self.close_agent_loop();
        } else if self.shell_open() {
            self.close_shell();
        } else if self.cua_open() {
            self.close_cua();
        }
    }

    // ---- Plugins → Search ----------------------------------------------

    pub fn search_open(&self) -> bool {
        self.search.is_open()
    }

    pub fn open_search(&self, stored: WebSearchMode) {
        self.hide_overlay_surfaces();
        self.search.open(&[stored.as_str().to_string()]);
    }

    pub fn close_search(&self) {
        self.search.close();
    }

    pub fn search_mode(&self) -> WebSearchMode {
        self.search
            .draft(0)
            .parse()
            .unwrap_or(WebSearchMode::Automatic)
    }

    pub fn set_search_mode(&self, mode: WebSearchMode) {
        self.search.set_draft(0, mode.as_str().to_string());
    }

    pub fn mark_search_saved(&self, mode: &str, message: String) {
        let mode = mode.parse().unwrap_or(WebSearchMode::Automatic);
        self.search
            .mark_saved(&[mode.as_str().to_string()], message);
    }

    pub fn mark_search_reset(&self, message: String) {
        self.search
            .mark_reset(&[WebSearchMode::Automatic.as_str().to_string()], message);
    }

    pub fn set_search_error(&self, message: String) {
        self.search.set_error(message);
    }

    // ---- Plugins → Agent Loop ------------------------------------------

    pub fn agent_loop_open(&self) -> bool {
        self.agent_loop.is_open()
    }

    pub fn open_agent_loop(&self, stored: u32) {
        self.hide_overlay_surfaces();
        self.agent_loop.open(&[stored.to_string()]);
    }

    pub fn close_agent_loop(&self) {
        self.agent_loop.close();
    }

    pub fn mark_agent_loop_saved(&self, max_parallel: u32, message: String) {
        self.agent_loop
            .mark_saved(&[max_parallel.to_string()], message);
    }

    pub fn mark_agent_loop_reset(&self, message: String) {
        self.agent_loop
            .mark_reset(&[DEFAULT_PARALLEL_TOOL_CALLS.to_string()], message);
    }

    pub fn set_agent_loop_error(&self, message: String) {
        self.agent_loop.set_error(message);
    }

    // ---- Plugins → Shell -----------------------------------------------

    pub fn shell_open(&self) -> bool {
        self.shell.is_open()
    }

    pub fn open_shell(&self, timeout_ms: u32, output_cap_bytes: u32) {
        self.hide_overlay_surfaces();
        self.shell
            .open(&[timeout_ms.to_string(), output_cap_bytes.to_string()]);
    }

    pub fn close_shell(&self) {
        self.shell.close();
    }

    pub fn mark_shell_saved(&self, timeout_ms: u32, output_cap_bytes: u32, message: String) {
        self.shell.mark_saved(
            &[timeout_ms.to_string(), output_cap_bytes.to_string()],
            message,
        );
    }

    pub fn mark_shell_reset(&self, message: String) {
        self.shell.mark_reset(
            &[
                DEFAULT_SHELL_TIMEOUT_MS.to_string(),
                DEFAULT_SHELL_OUTPUT_CAP_BYTES.to_string(),
            ],
            message,
        );
    }

    pub fn set_shell_error(&self, message: String) {
        self.shell.set_error(message);
    }

    // ---- Plugins → Computer use ----------------------------------------

    pub fn cua_open(&self) -> bool {
        self.cua.is_open()
    }

    pub fn open_cua(&self, enabled: bool, allow_system_input: bool, consent: &str) {
        self.hide_overlay_surfaces();
        self.cua.open(&[
            enabled.to_string(),
            allow_system_input.to_string(),
            consent.to_string(),
        ]);
    }

    pub fn close_cua(&self) {
        self.cua.close();
    }

    pub fn cua_enabled_draft(&self) -> bool {
        self.cua.draft(0) == "true"
    }

    pub fn cua_allow_system_input_draft(&self) -> bool {
        self.cua.draft(1) == "true"
    }

    pub fn cua_consent_draft(&self) -> String {
        let value = self.cua.draft(2);
        if value.is_empty() {
            "ask".to_string()
        } else {
            value
        }
    }

    pub fn set_cua_enabled(&self, enabled: bool) {
        self.cua.set_draft(0, enabled.to_string());
    }

    pub fn set_cua_allow_system_input(&self, allowed: bool) {
        self.cua.set_draft(1, allowed.to_string());
    }

    pub fn set_cua_consent(&self, consent: &str) {
        self.cua.set_draft(2, consent.to_string());
    }

    pub fn mark_cua_saved(
        &self,
        enabled: bool,
        allow_system_input: bool,
        consent: &str,
        message: String,
    ) {
        self.cua.mark_saved(
            &[
                enabled.to_string(),
                allow_system_input.to_string(),
                consent.to_string(),
            ],
            message,
        );
    }

    pub fn mark_cua_reset(&self, message: String) {
        self.cua.mark_reset(
            &["false".to_string(), "false".to_string(), "ask".to_string()],
            message,
        );
    }

    pub fn set_cua_error(&self, message: String) {
        self.cua.set_error(message);
    }

    /// Add a custom plugin card (the Plugins section's `+ Create`).
    pub fn create_plugin(&mut self) {
        let n = self.next_id;
        self.next_id += 1;
        self.cards.push(PluginCardEntry {
            id: format!("custom-plugin-{n}"),
            name: format!("Untitled plugin {n}"),
            description: "A custom plugin you created. Configure it to choose what it runs.".into(),
            icon: "plug",
            built_in: false,
        });
        *self.status.borrow_mut() = Some("Created a custom plugin.".into());
    }

    /// Duplicate a card as an editable custom entry.
    pub fn duplicate_plugin(&mut self, id: &str) {
        let Some(source) = self.cards.iter().find(|card| card.id == id).cloned() else {
            return;
        };
        let n = self.next_id;
        self.next_id += 1;
        self.cards.push(PluginCardEntry {
            id: format!("custom-plugin-{n}"),
            name: format!("{} copy", source.name),
            description: source.description,
            icon: source.icon,
            built_in: false,
        });
        *self.status.borrow_mut() = Some(format!("Duplicated {}.", source.name));
    }

    /// Remove one custom card. Built-in entries are never removable.
    pub fn remove_plugin(&mut self, id: &str) {
        let Some(card) = self.cards.iter().find(|card| card.id == id).cloned() else {
            return;
        };
        if card.built_in {
            return;
        }
        self.cards.retain(|card| card.id != id);
        if self.selected.borrow().as_deref() == Some(id) {
            *self.selected.borrow_mut() = None;
        }
        *self.status.borrow_mut() = Some(format!("Removed {}.", card.name));
    }

    pub fn create_skill(&mut self, rule: bool) {
        let n = self.next_id;
        self.next_id += 1;
        let name = if rule {
            format!("/new-rule-{n}")
        } else {
            format!("/new-skill-{n}")
        };
        self.skills.push(PluginListEntry {
            id: format!("custom-skill-{n}"),
            name,
            badge: Some("Custom".into()),
            description: if rule {
                "A custom rule that always applies to the agent's work.".into()
            } else {
                "A custom skill the agent can load when the task needs it.".into()
            },
        });
        *self.status.borrow_mut() = Some(if rule {
            "Created a custom rule.".into()
        } else {
            "Created a custom skill.".into()
        });
    }

    pub fn create_agent(&mut self) {
        let n = self.next_id;
        self.next_id += 1;
        self.agents.push(PluginListEntry {
            id: format!("custom-agent-{n}"),
            name: format!("Custom agent {n}"),
            badge: Some("Custom".into()),
            description: "A custom agent you can route work to from the composer.".into(),
        });
        *self.status.borrow_mut() = Some("Created a custom agent.".into());
    }

    pub fn create_mcp(&mut self) {
        let n = self.next_id;
        self.next_id += 1;
        self.mcps.push(PluginMcpEntry {
            id: format!("custom-mcp-{n}"),
            name: format!("MCP server {n}"),
            enabled: false,
            tools: Vec::new(),
        });
        *self.status.borrow_mut() = Some("Created an MCP server entry.".into());
    }

    /// Expand or collapse one server's tool list.
    pub fn toggle_mcp_expanded(&self, id: &str) {
        let mut expanded = self.expanded.borrow_mut();
        if !expanded.remove(id) {
            expanded.insert(id.to_string());
        }
    }

    pub fn is_mcp_expanded(&self, id: &str) -> bool {
        self.expanded.borrow().contains(id)
    }

    /// Flip one tool between enabled and disabled. The server row's summary
    /// follows the tools' live state.
    pub fn toggle_mcp_tool(&mut self, mcp_id: &str, tool_name: &str) {
        let Some(server) = self.mcps.iter_mut().find(|server| server.id == mcp_id) else {
            return;
        };
        let Some(tool) = server.tools.iter_mut().find(|tool| tool.name == tool_name) else {
            return;
        };
        tool.enabled = !tool.enabled;
        let state = if tool.enabled { "Enabled" } else { "Disabled" };
        *self.status.borrow_mut() = Some(format!("{state} {} on {}.", tool.name, server.name));
    }

    /// Turn a whole server on or off without touching its individual tools.
    pub fn set_mcp_enabled(&mut self, id: &str, enabled: bool) {
        let Some(server) = self.mcps.iter_mut().find(|server| server.id == id) else {
            return;
        };
        server.enabled = enabled;
        let state = if enabled { "Enabled" } else { "Disabled" };
        *self.status.borrow_mut() = Some(format!("{state} {}.", server.name));
    }

    /// Ask for the confirmation before removing a server.
    pub fn request_delete_mcp(&self, id: &str) {
        *self.delete_confirm.borrow_mut() = Some(id.to_string());
    }

    pub fn cancel_delete_mcp(&self) {
        *self.delete_confirm.borrow_mut() = None;
    }

    /// Remove the server the confirmation was for. The row and its tools leave
    /// the page together.
    pub fn confirm_delete_mcp(&mut self) {
        let Some(id) = self.delete_confirm.borrow_mut().take() else {
            return;
        };
        let Some(server) = self.mcps.iter().find(|server| server.id == id).cloned() else {
            return;
        };
        self.mcps.retain(|server| server.id != id);
        self.expanded.borrow_mut().remove(&id);
        *self.status.borrow_mut() = Some(format!("Deleted {}.", server.name));
    }

    /// Restart is a status acknowledgement until a host process seam exists.
    pub fn restart_mcp(&self, id: &str) {
        let Some(server) = self.mcps.iter().find(|server| server.id == id) else {
            return;
        };
        *self.status.borrow_mut() = Some(format!("Restarted {}.", server.name));
    }

    pub fn toggle_section(&self, key: &str) {
        let mut collapsed = self.collapsed.borrow_mut();
        if !collapsed.remove(key) {
            collapsed.insert(key.to_string());
        }
    }

    pub fn is_collapsed(&self, key: &str) -> bool {
        self.collapsed.borrow().contains(key)
    }

    pub fn select(&self, id: &str) {
        *self.selected.borrow_mut() = Some(id.to_string());
    }

    pub fn is_selected(&self, id: &str) -> bool {
        self.selected.borrow().as_deref() == Some(id)
    }

    pub fn is_hovered(&self, key: &str) -> bool {
        self.hover.borrow().as_deref() == Some(key)
    }
}

fn built_in_plugins() -> Vec<PluginCardEntry> {
    vec![
        PluginCardEntry {
            id: "subagent".into(),
            name: "Subagent".into(),
            description: "Delegate focused work to child agents that run with their own context and tool set.".into(),
            icon: "agentmode",
            built_in: true,
        },
        PluginCardEntry {
            id: "remote-execution".into(),
            name: "Remote Execution".into(),
            description: "Run agent work on a connected remote host or sandbox.".into(),
            icon: "cloud",
            built_in: true,
        },
    ]
}

/// The Skills & Rules inventory is the bundled skill catalog, not a page
/// fixture: the sixteen entries come from the same embedded assets the harness
/// materializes into `~/.goble/bundled/skills` on first run.
fn built_in_skills() -> Vec<PluginListEntry> {
    goble_core::bundled_skills::all()
        .iter()
        .map(|skill| PluginListEntry {
            id: format!("skill-{}", skill.name),
            name: format!("/{}", skill.name),
            badge: Some("Built In".into()),
            description: skill.summary.to_string(),
        })
        .collect()
}

fn built_in_agents() -> Vec<PluginListEntry> {
    vec![
        PluginListEntry {
            id: "agent-explore".into(),
            name: "Explore".into(),
            badge: Some("Built In".into()),
            description: "Read-only agent that searches the workspace and reports what it finds."
                .into(),
        },
        PluginListEntry {
            id: "agent-review".into(),
            name: "Review".into(),
            badge: Some("Built In".into()),
            description: "Independent reviewer focused on bugs, regressions and missing tests."
                .into(),
        },
    ]
}

fn built_in_mcps() -> Vec<PluginMcpEntry> {
    vec![
        PluginMcpEntry {
            id: "mcp-browser".into(),
            name: "Browser".into(),
            enabled: true,
            tools: vec![
                mcp_tool("navigate", true),
                mcp_tool("click", true),
                mcp_tool("type", true),
                mcp_tool("evaluate", false),
                mcp_tool("screenshot", true),
                mcp_tool("scroll", true),
                mcp_tool("hover", true),
                mcp_tool("select-option", true),
                mcp_tool("press-key", true),
                mcp_tool("wait-for", true),
                mcp_tool("new-tab", false),
                mcp_tool("close-tab", false),
            ],
        },
        PluginMcpEntry {
            id: "mcp-filesystem".into(),
            name: "Filesystem".into(),
            enabled: true,
            tools: vec![
                mcp_tool("read-file", true),
                mcp_tool("write-file", true),
                mcp_tool("delete", false),
                mcp_tool("list-directory", true),
                mcp_tool("create-directory", true),
                mcp_tool("move", true),
                mcp_tool("copy", true),
                mcp_tool("search", false),
            ],
        },
    ]
}

fn mcp_tool(name: &str, enabled: bool) -> PluginMcpTool {
    PluginMcpTool {
        name: name.into(),
        enabled,
    }
}

// ---------------------------------------------------------------------------
// Plugins → Subagent limits
// ---------------------------------------------------------------------------

/// The widest the limits surface's content column grows.
pub const SUBAGENT_LIMITS_MAX_WIDTH: f32 = 720.0;
/// The depth input's schema bounds.
pub const SUBAGENT_DEPTH_MIN: i64 = 0;
pub const SUBAGENT_DEPTH_MAX: i64 = MAX_SUBAGENT_DEPTH as i64;
/// The parallelism input's schema bounds.
pub const SUBAGENT_PARALLEL_MIN: i64 = 1;
pub const SUBAGENT_PARALLEL_MAX: i64 = MAX_SUBAGENT_PARALLELISM as i64;

/// Parse one numeric input against its schema range. Empty, non-integer and
/// out-of-range values each get their own inline sentence.
pub fn parse_subagent_limit(raw: &str, min: i64, max: i64) -> Result<u32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a value.".to_string());
    }
    let value = trimmed
        .parse::<i64>()
        .map_err(|_| "Use digits only, with no sign or decimal point.".to_string())?;
    if value < min || value > max {
        return Err(format!("Enter a whole number from {min} to {max}."));
    }
    Ok(value as u32)
}

/// Both inputs' validation, in surface order.
pub fn validate_subagent_limits(
    depth: &str,
    parallel: &str,
) -> (Result<u32, String>, Result<u32, String>) {
    (
        parse_subagent_limit(depth, SUBAGENT_DEPTH_MIN, SUBAGENT_DEPTH_MAX),
        parse_subagent_limit(parallel, SUBAGENT_PARALLEL_MIN, SUBAGENT_PARALLEL_MAX),
    )
}

/// The values in the file, or the product defaults when the keys are absent.
pub fn stored_subagent_limits(state: &UiSnapshot) -> (u32, u32) {
    let app = state
        .settings
        .config
        .as_ref()
        .map(|view| view.sections.app.clone())
        .unwrap_or_default();
    let depth = app
        .max_subagent_depth
        .map(|value| value.clamp(SUBAGENT_DEPTH_MIN, SUBAGENT_DEPTH_MAX) as u32)
        .unwrap_or(DEFAULT_SUBAGENT_MAX_DEPTH);
    let parallel = app
        .subagent_parallelism
        .map(|value| value.clamp(SUBAGENT_PARALLEL_MIN, SUBAGENT_PARALLEL_MAX) as u32)
        .unwrap_or(DEFAULT_SUBAGENT_PARALLELISM);
    (depth, parallel)
}

/// The stored Plugins → Search mode, defaulting to Automatic.
pub fn stored_search_mode(state: &UiSnapshot) -> WebSearchMode {
    state
        .settings
        .config
        .as_ref()
        .and_then(|view| view.sections.app.web_search_mode.as_deref())
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

/// Parse the Agent Loop parallel cap against its schema range.
pub fn parse_parallel_tool_calls(raw: &str) -> Result<u32, String> {
    parse_subagent_limit(
        raw,
        i64::from(MIN_PARALLEL_TOOL_CALLS),
        i64::from(MAX_PARALLEL_TOOL_CALLS),
    )
}

/// The stored Agent Loop cap, clamped as the config reader does.
pub fn stored_parallel_tool_calls(state: &UiSnapshot) -> u32 {
    let app = state
        .settings
        .config
        .as_ref()
        .map(|view| view.sections.app.clone())
        .unwrap_or_default();
    app.parallel_tool_calls
        .map(|value| {
            value.clamp(
                i64::from(MIN_PARALLEL_TOOL_CALLS),
                i64::from(MAX_PARALLEL_TOOL_CALLS),
            ) as u32
        })
        .unwrap_or(DEFAULT_PARALLEL_TOOL_CALLS)
}

/// Both Shell inputs' validation, in surface order.
pub fn validate_shell_limits(
    timeout_ms: &str,
    output_cap_bytes: &str,
) -> (Result<u32, String>, Result<u32, String>) {
    (
        parse_subagent_limit(
            timeout_ms,
            MIN_SHELL_TIMEOUT_MS as i64,
            MAX_SHELL_TIMEOUT_MS as i64,
        ),
        parse_subagent_limit(
            output_cap_bytes,
            MIN_SHELL_OUTPUT_CAP_BYTES as i64,
            MAX_SHELL_OUTPUT_CAP_BYTES as i64,
        ),
    )
}

/// The stored Shell pair, clamped as the config reader does.
pub fn stored_shell_limits(state: &UiSnapshot) -> (u32, u32) {
    let app = state
        .settings
        .config
        .as_ref()
        .map(|view| view.sections.app.clone())
        .unwrap_or_default();
    let timeout = app
        .shell_command_timeout_ms
        .map(|value| value.clamp(MIN_SHELL_TIMEOUT_MS as i64, MAX_SHELL_TIMEOUT_MS as i64) as u32)
        .unwrap_or(DEFAULT_SHELL_TIMEOUT_MS as u32);
    let cap = app
        .shell_output_cap_bytes
        .map(|value| {
            value.clamp(
                MIN_SHELL_OUTPUT_CAP_BYTES as i64,
                MAX_SHELL_OUTPUT_CAP_BYTES as i64,
            ) as u32
        })
        .unwrap_or(DEFAULT_SHELL_OUTPUT_CAP_BYTES as u32);
    (timeout, cap)
}

/// The stored Plugins → Computer use settings, defaulting to disabled,
/// background-only input and ask consent.
pub fn stored_cua_config(state: &UiSnapshot) -> (bool, bool, String) {
    let cua = state
        .settings
        .config
        .as_ref()
        .map(|view| view.sections.cua.clone())
        .unwrap_or_default();
    (
        cua.enabled.unwrap_or(false),
        cua.allow_system_input.unwrap_or(false),
        cua.consent.unwrap_or_else(|| "ask".to_string()),
    )
}

/// The Plugins entry row for one overlay surface: same geometry as a plugin
/// row, a leading icon, the name and Built In badge, a one-line description,
/// the current stored value and a trailing chevron.
fn settings_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    key: &'static str,
    icon: &'static str,
    name: &'static str,
    description: &'static str,
    value: String,
    open: impl Fn(&PluginsPageState) + 'static,
) -> Box<dyn Element> {
    let hovered = view.is_hovered(key);
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Icon::new(icon)
                .with_size(16.0)
                .with_theme_color(
                    if hovered {
                        ColorToken::Text
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .finish(),
        )
        .with_child(
            Text::new(name)
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(name_badge(app, "Built In"))
        .with_child(
            goble_ui::elements::Expanded::new(
                SingleLineText {
                    text: description.into(),
                    font_size: PLUGINS_META_SIZE,
                    line_height: PLUGINS_META_LINE,
                    color: app.theme.color(if hovered {
                        ColorToken::Text
                    } else {
                        ColorToken::Muted
                    }),
                    weight: FontWeight::Regular,
                    size: None,
                    origin: None,
                }
                .finish(),
            )
            .finish(),
        )
        .with_child(
            Text::new(value)
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            Icon::new("chevron-right")
                .with_size(13.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );

    let state = Rc::clone(page);
    HoverRow::new(row.finish())
        .with_padding(EdgeInsets::new(
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
        ))
        .with_corner_radius(PLUGINS_RADIUS)
        .with_fill_width()
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || open(&state.borrow()))
        .finish()
}

fn search_mode_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    stored: WebSearchMode,
) -> Box<dyn Element> {
    settings_entry(
        app,
        page,
        view,
        "plugin:search-mode",
        "globe",
        "Search mode",
        "Automatic, API, or Model server-side search.",
        stored.label().to_string(),
        move |page| page.open_search(stored),
    )
}

fn agent_loop_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    stored: u32,
) -> Box<dyn Element> {
    settings_entry(
        app,
        page,
        view,
        "plugin:agent-loop",
        "refresh",
        "Agent loop",
        "How many parallel-safe tool calls one step may run.",
        format!("{stored} parallel"),
        move |page| page.open_agent_loop(stored),
    )
}

fn shell_limits_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    stored: (u32, u32),
) -> Box<dyn Element> {
    settings_entry(
        app,
        page,
        view,
        "plugin:shell-limits",
        "terminal-square",
        "Shell limits",
        "Command timeout and per-stream output cap.",
        format!("{} ms · {} bytes", stored.0, stored.1),
        move |page| page.open_shell(stored.0, stored.1),
    )
}

fn cua_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    stored: (bool, bool, String),
) -> Box<dyn Element> {
    let summary = if stored.0 {
        format!(
            "On · {} · consent {}",
            if stored.1 {
                "system input"
            } else {
                "background"
            },
            stored.2
        )
    } else {
        "Off".to_string()
    };
    settings_entry(
        app,
        page,
        view,
        "plugin:computer-use",
        "monitor",
        "Computer use",
        "Observe and control native applications through the helper (background-first, four disruption levels).",
        summary,
        move |page| page.open_cua(stored.0, stored.1, &stored.2),
    )
}

/// The Plugins entry row that pushes the limits surface. It sits directly
/// under the built-in Subagent plugin and carries the currently stored pair,
/// so the defaults (1/8) are visible without opening the surface.
fn subagent_limits_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    stored: (u32, u32),
) -> Box<dyn Element> {
    let key = "plugin:subagent-limits";
    let hovered = view.is_hovered(key);
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Icon::new("sliders")
                .with_size(16.0)
                .with_theme_color(
                    if hovered {
                        ColorToken::Text
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .finish(),
        )
        .with_child(
            Text::new("Subagent limits")
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(name_badge(app, "Built In"))
        .with_child(
            goble_ui::elements::Expanded::new(
                SingleLineText {
                    text: "Maximum recursion depth and running sub-agent count.".into(),
                    font_size: PLUGINS_META_SIZE,
                    line_height: PLUGINS_META_LINE,
                    color: app.theme.color(if hovered {
                        ColorToken::Text
                    } else {
                        ColorToken::Muted
                    }),
                    weight: FontWeight::Regular,
                    size: None,
                    origin: None,
                }
                .finish(),
            )
            .finish(),
        )
        .with_child(
            Text::new(format!("{} depth · {} parallel", stored.0, stored.1))
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            Icon::new("chevron-right")
                .with_size(13.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );

    // Keep the row's builder side-effect free: the click only opens the
    // surface; the drafts adopt the stored pair inside `open_limits`.
    let state = Rc::clone(page);
    let stored = stored;
    row = row.with_child(Spacer::new().finish());
    HoverRow::new(row.finish())
        .with_padding(EdgeInsets::new(
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
        ))
        .with_corner_radius(PLUGINS_RADIUS)
        .with_fill_width()
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || state.borrow().open_limits(stored.0, stored.1))
        .finish()
}

/// One numeric input row. The invalid case puts the sentence inline under the
/// row's hint (the settings row's own status line) and leaves Save disabled.
fn subagent_limit_input(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    label: &str,
    hint: &str,
    value: String,
    focused: bool,
    error: Option<String>,
    input: u8,
) -> Box<dyn Element> {
    let change_page = Rc::clone(page);
    let focus_page = Rc::clone(page);
    let field = SettingsTextField::new()
        .with_value(value)
        .with_focused(focused)
        .with_width(160.0)
        .with_on_change(move |value| match input {
            0 => change_page.borrow().set_limits_depth_draft(value),
            _ => change_page.borrow().set_limits_parallel_draft(value),
        })
        .with_on_focus_change(move |focused| focus_page.borrow().set_limits_focus(input, focused));
    let mut row = SettingsRow::new(app, label, hint).with_control(field.finish());
    if let Some(error) = error {
        row = row.with_status(SettingsRowStatus::new(error, SettingsRowStatusKind::Error));
    }
    row.finish()
}

/// The limits surface pushed over the Plugins page. It uses the settings
/// surface's own row/card controls, a Back control at the top, and a sticky
/// surface fill behind a scrolling body so it fits every window height.
fn build_subagent_limits_surface(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    actions: &UiActions,
    area_width: f32,
) -> Box<dyn Element> {
    let model = page.borrow();
    let depth_text = model.limits_depth_draft();
    let parallel_text = model.limits_parallel_draft();
    let (depth, parallel) = validate_subagent_limits(&depth_text, &parallel_text);
    let focus = model.limits_focus();
    let status = model.limits_status();
    drop(model);

    let back_page = Rc::clone(page);
    let back = SettingsButton::new("Back")
        .with_icon("arrow-left")
        .with_on_click(move || back_page.borrow().close_limits())
        .finish();
    let header = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(back)
            .with_child(Spacer::new().finish())
            .with_child(
                Text::new("Plugins / Subagent limits")
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish(),
    )
    .with_padding(EdgeInsets::new(24.0, 16.0, 24.0, 4.0))
    .finish();

    let title = Text::new("Subagent limits")
        .with_font_size(24.0)
        .with_line_height(1.2)
        .with_weight(FontWeight::Bold)
        .with_theme_color(ColorToken::Text, app)
        .finish();
    let description =
        Text::new("Bound how deep sub-agents may recurse and how many may run at the same time.")
            .with_font_size(13.0)
            .with_line_height(1.35)
            .with_max_lines(2)
            .with_theme_color(ColorToken::Muted, app)
            .finish();

    let depth_error = depth.as_ref().err().cloned();
    let parallel_error = parallel.as_ref().err().cloned();
    let depth_row = subagent_limit_input(
        app,
        page,
        "Maximum recursion depth",
        "Levels below the main agent. 0 stops spawning; 1 allows one level.",
        depth_text,
        focus == Some(0),
        depth_error,
        0,
    );
    let parallel_row = subagent_limit_input(
        app,
        page,
        "Subagent parallelism limit",
        "How many sub-agents may run at once.",
        parallel_text,
        focus == Some(1),
        parallel_error,
        1,
    );

    let valid = depth.is_ok() && parallel.is_ok();
    let reset_page = Rc::clone(page);
    let reset_dispatch = actions.settings.clone();
    let reset = SettingsButton::new("Reset").with_on_click(move || {
        reset_page.borrow().set_limits_focus(0, false);
        reset_page.borrow().set_limits_focus(1, false);
        reset_dispatch.dispatch(SettingsAction::ResetSubagentLimits);
    });
    let save_page = Rc::clone(page);
    let save_dispatch = actions.settings.clone();
    let save = SettingsButton::new("Save")
        .primary()
        .with_disabled(!valid)
        .with_on_click(move || {
            let (depth, parallel) = {
                let model = save_page.borrow();
                validate_subagent_limits(
                    &model.limits_depth_draft(),
                    &model.limits_parallel_draft(),
                )
            };
            if let (Ok(depth), Ok(parallel)) = (depth, parallel) {
                save_dispatch.dispatch(SettingsAction::SaveSubagentLimits {
                    max_depth: depth,
                    parallelism: parallel,
                });
            }
        });
    let footer = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(reset.finish())
        .with_child(save.finish())
        .finish();

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(14.0)
        .with_child(title)
        .with_child(description);
    if let Some((success, text)) = status {
        column = column.with_child(
            Text::new(text)
                .with_font_size(12.0)
                .with_theme_color(
                    if success {
                        ColorToken::Success
                    } else {
                        ColorToken::Error
                    },
                    app,
                )
                .finish(),
        );
    }
    column = column.with_child(
        SettingsSection::new("Subagent spawning")
            .with_row(depth_row)
            .with_row(parallel_row)
            .finish(),
    );
    // The page actions sit below the card, right-aligned: the bordered casing
    // groups only the inputs, so Save/Reset are not framed with them.
    column = column.with_child(footer);
    let body = Container::new(column.finish())
        .with_padding(EdgeInsets::new(24.0, 12.0, 24.0, 32.0))
        .finish();
    let sized = ConstrainedBox::new(body)
        .with_width(area_width.clamp(360.0, SUBAGENT_LIMITS_MAX_WIDTH + 48.0))
        .finish();
    let centered = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_child(sized)
        .finish();
    let scroll = Scrollable::new(centered, goble_ui::elements::Axis::Vertical)
        .with_state(page.borrow().limits_scroll.clone())
        .with_scrollbar(false)
        .finish();
    let close_page = Rc::clone(page);
    let surface = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(header)
        .with_child(goble_ui::elements::Expanded::new(scroll).finish())
        .finish();
    let surface = Container::new(surface)
        .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
        .with_corner_radius(WORKSPACE_RADIUS)
        .finish();
    // The surface keeps the same right/bottom shell margin and rounded casing
    // as the Plugins page it covers, so Back reveals the page in the same
    // place rather than a sheet that swallowed the frame.
    let surface = Container::new(surface)
        .with_padding(EdgeInsets::new(
            0.0,
            0.0,
            WORKSPACE_MARGIN,
            WORKSPACE_MARGIN,
        ))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .finish();
    KeyHandler::new(surface, move |key, _modifiers| {
        if key == "Escape" {
            close_page.borrow().close_limits();
            true
        } else {
            false
        }
    })
    .finish()
}

/// The three search modes in select order. Automatic is the default and is
/// checked when the key is absent.
pub const SEARCH_MODES: [WebSearchMode; 3] = [
    WebSearchMode::Automatic,
    WebSearchMode::Api,
    WebSearchMode::Model,
];

fn search_mode_index(mode: WebSearchMode) -> usize {
    SEARCH_MODES
        .iter()
        .position(|candidate| *candidate == mode)
        .unwrap_or(0)
}

/// The shared overlay chrome for every Plugins settings surface: a Back control
/// and breadcrumb at the top, then the surface title, description and the
/// page's own body inside the same rounded sheet the Plugins page uses.
fn plugins_overlay_surface(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    area_width: f32,
    breadcrumb: String,
    title: &str,
    description: &str,
    body: Box<dyn Element>,
    scroll: Rc<RefCell<ScrollState>>,
    close: fn(&PluginsPageState),
) -> Box<dyn Element> {
    let back_page = Rc::clone(page);
    let back = SettingsButton::new("Back")
        .with_icon("arrow-left")
        .with_on_click(move || close(&back_page.borrow()))
        .finish();
    let header = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(back)
            .with_child(Spacer::new().finish())
            .with_child(
                Text::new(breadcrumb)
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish(),
    )
    .with_padding(EdgeInsets::new(24.0, 16.0, 24.0, 4.0))
    .finish();

    let title = Text::new(title.to_string())
        .with_font_size(24.0)
        .with_line_height(1.2)
        .with_weight(FontWeight::Bold)
        .with_theme_color(ColorToken::Text, app)
        .finish();
    let description = Text::new(description.to_string())
        .with_font_size(13.0)
        .with_line_height(1.35)
        .with_max_lines(3)
        .with_theme_color(ColorToken::Muted, app)
        .finish();

    let column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(14.0)
        .with_child(title)
        .with_child(description)
        .with_child(body)
        .finish();
    let body = Container::new(column)
        .with_padding(EdgeInsets::new(24.0, 12.0, 24.0, 32.0))
        .finish();
    let sized = ConstrainedBox::new(body)
        .with_width(area_width.clamp(360.0, SUBAGENT_LIMITS_MAX_WIDTH + 48.0))
        .finish();
    let centered = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_child(sized)
        .finish();
    let scroll = Scrollable::new(centered, goble_ui::elements::Axis::Vertical)
        .with_state(scroll)
        .with_scrollbar(false)
        .finish();
    let close_page = Rc::clone(page);
    let surface = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(header)
        .with_child(goble_ui::elements::Expanded::new(scroll).finish())
        .finish();
    let surface = Container::new(surface)
        .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
        .with_corner_radius(WORKSPACE_RADIUS)
        .finish();
    let surface = Container::new(surface)
        .with_padding(EdgeInsets::new(
            0.0,
            0.0,
            WORKSPACE_MARGIN,
            WORKSPACE_MARGIN,
        ))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .finish();
    KeyHandler::new(surface, move |key, _modifiers| {
        if key == "Escape" {
            close(&close_page.borrow());
            true
        } else {
            false
        }
    })
    .finish()
}

/// One numeric input row on a Plugins settings surface, backed by the shared
/// [`PluginSurfaceState`] drafts.
fn plugin_number_input(
    app: &AppContext,
    surface: &PluginSurfaceState,
    label: &str,
    hint: &str,
    value: String,
    focused: bool,
    error: Option<String>,
    input: u8,
) -> Box<dyn Element> {
    let change = surface.clone();
    let focus = surface.clone();
    let field = SettingsTextField::new()
        .with_value(value)
        .with_focused(focused)
        .with_width(160.0)
        .with_on_change(move |value| change.set_draft(input as usize, value))
        .with_on_focus_change(move |focused| focus.set_focus(input, focused));
    let mut row = SettingsRow::new(app, label, hint).with_control(field.finish());
    if let Some(error) = error {
        row = row.with_status(SettingsRowStatus::new(error, SettingsRowStatusKind::Error));
    }
    row.finish()
}

/// The Plugins → Search surface: one select over the three search modes. The
/// selected mode is written immediately; Save re-applies it and Reset restores
/// Automatic.
fn build_search_surface(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    actions: &UiActions,
    area_width: f32,
) -> Box<dyn Element> {
    let model = page.borrow();
    let mode = model.search_mode();
    let status = model.search.status();
    let menu_open = model.search.menu_open();
    let scroll = model.search.scroll();
    drop(model);

    let select_page = Rc::clone(page);
    let select_dispatch = actions.settings.clone();
    let select = SettingsSelect::new(
        SEARCH_MODES
            .iter()
            .map(|mode| mode.label().to_string())
            .collect::<Vec<_>>(),
    )
    .with_selected(search_mode_index(mode))
    .with_width(240.0)
    .with_open(menu_open)
    .with_on_change(move |index| {
        let mode = SEARCH_MODES.get(index).copied().unwrap_or_default();
        select_page.borrow().set_search_mode(mode);
        select_dispatch.dispatch(SettingsAction::SaveWebSearchMode {
            mode: mode.as_str().to_string(),
        });
    })
    .finish();
    let row = SettingsRow::new(app, "Search mode", mode.description())
        .with_control(select)
        .finish();
    let section = SettingsSection::new("Web search").with_row(row).finish();

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(14.0);
    if let Some((success, text)) = status {
        column = column.with_child(
            Text::new(text)
                .with_font_size(12.0)
                .with_theme_color(
                    if success {
                        ColorToken::Success
                    } else {
                        ColorToken::Error
                    },
                    app,
                )
                .finish(),
        );
    }
    column = column.with_child(section);
    column = column.with_child(
        Text::new(format!("Active mode: {}", mode.description()))
            .with_font_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    );

    let reset_page = Rc::clone(page);
    let reset_dispatch = actions.settings.clone();
    let reset = SettingsButton::new("Reset").with_on_click(move || {
        reset_page.borrow().search.set_focus(0, false);
        reset_dispatch.dispatch(SettingsAction::ResetWebSearchMode);
    });
    let save_page = Rc::clone(page);
    let save_dispatch = actions.settings.clone();
    let save = SettingsButton::new("Save")
        .primary()
        .with_on_click(move || {
            let mode = save_page.borrow().search_mode();
            save_dispatch.dispatch(SettingsAction::SaveWebSearchMode {
                mode: mode.as_str().to_string(),
            });
        });
    let footer = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(reset.finish())
        .with_child(save.finish())
        .finish();
    column = column.with_child(footer);

    plugins_overlay_surface(
        app,
        page,
        area_width,
        "Plugins / Search".to_string(),
        "Search",
        "Choose how web search runs. Selecting a mode saves it immediately.",
        column.finish(),
        scroll,
        PluginsPageState::close_search,
    )
}

/// The Plugins → Computer use surface: enablement, system-input approval and
/// per-application consent mode for the goble-cua helper.
fn build_cua_surface(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    actions: &UiActions,
    area_width: f32,
) -> Box<dyn Element> {
    let (enabled, allow_system_input, consent, status, scroll) = {
        let model = page.borrow();
        (
            model.cua_enabled_draft(),
            model.cua_allow_system_input_draft(),
            model.cua_consent_draft(),
            model.cua.status(),
            model.cua.scroll(),
        )
    };
    let enabled_menu = page.borrow().flag("cua-enabled-menu");
    let system_menu = page.borrow().flag("cua-system-input-menu");
    let consent_menu = page.borrow().flag("cua-consent-menu");

    let enabled_page = Rc::clone(page);
    let enabled_select = SettingsSelect::new(["Off", "On"])
        .with_selected(usize::from(enabled))
        .with_width(200.0)
        .with_open(enabled_menu)
        .with_on_change(move |index| enabled_page.borrow().set_cua_enabled(index == 1))
        .finish();
    let enabled_row = SettingsRow::new(
        app,
        "Computer use",
        "Expose the computer_use tool and allow the native helper to run.",
    )
    .with_control(enabled_select)
    .finish();

    let system_page = Rc::clone(page);
    let system_select = SettingsSelect::new(["Disabled", "Allowed"])
        .with_selected(usize::from(allow_system_input))
        .with_width(200.0)
        .with_open(system_menu)
        .with_on_change(move |index| system_page.borrow().set_cua_allow_system_input(index == 1))
        .finish();
    let system_row = SettingsRow::new(
        app,
        "Allow system input",
        "Level 1 physical pointer/keyboard input stays disabled unless allowed; background AX/window input is always the default.",
    )
    .with_control(system_select)
    .finish();

    let consent_options = ["Ask", "Always", "Deny"];
    let consent_index = match consent.as_str() {
        "always" => 1,
        "deny" => 2,
        _ => 0,
    };
    let consent_page = Rc::clone(page);
    let consent_select = SettingsSelect::new(consent_options)
        .with_selected(consent_index)
        .with_width(200.0)
        .with_open(consent_menu)
        .with_on_change(move |index| {
            consent_page
                .borrow()
                .set_cua_consent(consent_options[index.min(2)]);
        })
        .finish();
    let consent_row = SettingsRow::new(
        app,
        "Application consent",
        "Ask requires a saved per-app grant (getApp), Always grants on selection, Deny refuses all applications.",
    )
    .with_control(consent_select)
    .finish();

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(14.0);
    if let Some((success, text)) = status {
        column = column.with_child(
            Text::new(text)
                .with_font_size(12.0)
                .with_theme_color(
                    if success {
                        ColorToken::Success
                    } else {
                        ColorToken::Error
                    },
                    app,
                )
                .finish(),
        );
    }
    column = column.with_child(
        SettingsSection::new("Computer use")
            .with_row(enabled_row)
            .with_row(system_row)
            .with_row(consent_row)
            .finish(),
    );
    column = column.with_child(
        Text::new(
            "Disruption levels: 4 background (AX invoke/window-directed input, no cursor) · 3 window restore · 2 foreground activation · 1 system input (explicit approval). Linux X11 is available now; macOS and Windows backends are declared and pending in the same helper protocol.",
        )
        .with_font_size(12.0)
        .with_line_height(1.35)
        .with_theme_color(ColorToken::Muted, app)
        .finish(),
    );

    let reset_page = Rc::clone(page);
    let reset_dispatch = actions.settings.clone();
    let reset = SettingsButton::new("Reset").with_on_click(move || {
        reset_dispatch.dispatch(SettingsAction::ResetCuaConfig);
        let _ = reset_page;
    });
    let save_page = Rc::clone(page);
    let save_dispatch = actions.settings.clone();
    let save = SettingsButton::new("Save")
        .primary()
        .with_on_click(move || {
            let (enabled, allow, consent) = {
                let model = save_page.borrow();
                (
                    model.cua_enabled_draft(),
                    model.cua_allow_system_input_draft(),
                    model.cua_consent_draft(),
                )
            };
            save_dispatch.dispatch(SettingsAction::SaveCuaConfig {
                enabled,
                allow_system_input: allow,
                consent,
            });
        });
    let footer = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(reset.finish())
        .with_child(save.finish())
        .finish();
    column = column.with_child(footer);

    plugins_overlay_surface(
        app,
        page,
        area_width,
        "Plugins / Computer use".to_string(),
        "Computer use",
        "Control native applications through goble-cua-helper. Background-first: level 4 AX/window input moves no cursor; activation and system input are explicit and policy-gated.",
        column.finish(),
        scroll,
        PluginsPageState::close_cua,
    )
}

/// The Plugins → Agent Loop surface: one numeric parallel tool-call cap.
fn build_agent_loop_surface(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    actions: &UiActions,
    area_width: f32,
) -> Box<dyn Element> {
    let model = page.borrow();
    let draft = model.agent_loop.draft(0);
    let focus = model.agent_loop.focus();
    let status = model.agent_loop.status();
    let scroll = model.agent_loop.scroll();
    let surface = model.agent_loop.clone();
    drop(model);

    let parsed = parse_parallel_tool_calls(&draft);
    let error = parsed.as_ref().err().cloned();
    let row = plugin_number_input(
        app,
        &surface,
        "Parallel tool calls",
        "How many independent tool calls the loop may run at once. 1 runs them one at a time.",
        draft,
        focus == Some(0),
        error,
        0,
    );
    let valid = parsed.is_ok();

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(14.0);
    if let Some((success, text)) = status {
        column = column.with_child(
            Text::new(text)
                .with_font_size(12.0)
                .with_theme_color(
                    if success {
                        ColorToken::Success
                    } else {
                        ColorToken::Error
                    },
                    app,
                )
                .finish(),
        );
    }
    column = column.with_child(
        SettingsSection::new("Tool execution")
            .with_row(row)
            .finish(),
    );

    let reset_page = Rc::clone(page);
    let reset_dispatch = actions.settings.clone();
    let reset = SettingsButton::new("Reset").with_on_click(move || {
        reset_page.borrow().agent_loop.set_focus(0, false);
        reset_dispatch.dispatch(SettingsAction::ResetParallelToolCalls);
    });
    let save_page = Rc::clone(page);
    let save_dispatch = actions.settings.clone();
    let save = SettingsButton::new("Save")
        .primary()
        .with_disabled(!valid)
        .with_on_click(move || {
            let value = parse_parallel_tool_calls(&save_page.borrow().agent_loop.draft(0));
            if let Ok(max_parallel) = value {
                save_dispatch.dispatch(SettingsAction::SaveParallelToolCalls { max_parallel });
            }
        });
    let footer = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(reset.finish())
        .with_child(save.finish())
        .finish();
    column = column.with_child(footer);

    plugins_overlay_surface(
        app,
        page,
        area_width,
        "Plugins / Agent loop".to_string(),
        "Agent loop",
        "Bound how many independent tool calls one model step may run at once.",
        column.finish(),
        scroll,
        PluginsPageState::close_agent_loop,
    )
}

/// The Plugins → Shell surface: the command timeout and per-stream output cap.
fn build_shell_surface(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    actions: &UiActions,
    area_width: f32,
) -> Box<dyn Element> {
    let model = page.borrow();
    let timeout_text = model.shell.draft(0);
    let cap_text = model.shell.draft(1);
    let focus = model.shell.focus();
    let status = model.shell.status();
    let scroll = model.shell.scroll();
    let surface = model.shell.clone();
    drop(model);

    let (timeout, cap) = validate_shell_limits(&timeout_text, &cap_text);
    let timeout_error = timeout.as_ref().err().cloned();
    let cap_error = cap.as_ref().err().cloned();
    let timeout_row = plugin_number_input(
        app,
        &surface,
        "Command timeout (ms)",
        "How long one command may run before it is terminated.",
        timeout_text,
        focus == Some(0),
        timeout_error,
        0,
    );
    let cap_row = plugin_number_input(
        app,
        &surface,
        "Output cap per stream (bytes)",
        "How many bytes of stdout and stderr are kept; output beyond this is cut.",
        cap_text,
        focus == Some(1),
        cap_error,
        1,
    );
    let valid = timeout.is_ok() && cap.is_ok();

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(14.0);
    if let Some((success, text)) = status {
        column = column.with_child(
            Text::new(text)
                .with_font_size(12.0)
                .with_theme_color(
                    if success {
                        ColorToken::Success
                    } else {
                        ColorToken::Error
                    },
                    app,
                )
                .finish(),
        );
    }
    column = column.with_child(
        SettingsSection::new("Command execution")
            .with_row(timeout_row)
            .with_row(cap_row)
            .finish(),
    );

    let reset_page = Rc::clone(page);
    let reset_dispatch = actions.settings.clone();
    let reset = SettingsButton::new("Reset").with_on_click(move || {
        reset_page.borrow().shell.set_focus(0, false);
        reset_page.borrow().shell.set_focus(1, false);
        reset_dispatch.dispatch(SettingsAction::ResetShellLimits);
    });
    let save_page = Rc::clone(page);
    let save_dispatch = actions.settings.clone();
    let save = SettingsButton::new("Save")
        .primary()
        .with_disabled(!valid)
        .with_on_click(move || {
            let (timeout, cap) = {
                let model = save_page.borrow();
                validate_shell_limits(&model.shell.draft(0), &model.shell.draft(1))
            };
            if let (Ok(timeout_ms), Ok(output_cap_bytes)) = (timeout, cap) {
                save_dispatch.dispatch(SettingsAction::SaveShellLimits {
                    timeout_ms,
                    output_cap_bytes,
                });
            }
        });
    let footer = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(reset.finish())
        .with_child(save.finish())
        .finish();
    column = column.with_child(footer);

    plugins_overlay_surface(
        app,
        page,
        area_width,
        "Plugins / Shell".to_string(),
        "Shell",
        "Bound how long a command runs and how much of each output stream is kept.",
        column.finish(),
        scroll,
        PluginsPageState::close_shell,
    )
}

/// Draws the Plugins page first and the limits surface over it (when open),
/// routing pointer events to the surface before the page. The page stays
/// mounted behind the surface, so Back returns to the exact scroll/hover/
/// selection state it had.
struct PluginsPageStack {
    page: Box<dyn Element>,
    surface: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for PluginsPageStack {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.page.layout(constraint, ctx, app);
        if let Some(surface) = self.surface.as_mut() {
            let _ = surface.layout(SizeConstraint::new(size, size), ctx, app);
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.page.paint(origin, ctx, app);
        if let Some(surface) = self.surface.as_mut() {
            surface.paint(origin, ctx, app);
        }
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
        if let Some(surface) = self.surface.as_mut() {
            let handled = surface.dispatch_event(event, ctx, app);
            // The surface covers the whole page: no pointer event reaches the
            // Plugins tree behind it, whether or not a child wanted it.
            if matches!(
                event,
                DispatchedEvent::MouseDown { .. }
                    | DispatchedEvent::MouseUp { .. }
                    | DispatchedEvent::MouseMove { .. }
                    | DispatchedEvent::Scroll { .. }
            ) {
                return true;
            }
            if handled {
                return true;
            }
        }
        self.page.dispatch_event(event, ctx, app)
    }
}

/// Build the Customizations page with the Plugins surface.
pub fn build_customizations_page(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let page = state.plugins_page.clone();
    let view = page.borrow().clone();
    let sheet_fill = app.theme.color(ColorToken::ContentBg);

    // The available content width follows the window and the sidebar exactly
    // like the Automations page. Every section is one list column at any width.
    let sidebar_width = if state.responsive.sidebar_shown(state.sidebar_visible) {
        state.sidebar_width * state.sidebar_fraction
    } else {
        0.0
    };
    let available =
        (state.window_size.x - sidebar_width - 2.0 * PLUGINS_PAGE_PADDING - WORKSPACE_MARGIN)
            .max(0.0);
    let content_width = available.clamp(PLUGINS_PAGE_MIN_WIDTH, PLUGINS_PAGE_MAX_WIDTH);
    let stored_limits = stored_subagent_limits(state);
    let stored_search = stored_search_mode(state);
    let stored_parallel = stored_parallel_tool_calls(state);
    let stored_shell = stored_shell_limits(state);
    let stored_cua = stored_cua_config(state);
    let surface_area = available + 2.0 * PLUGINS_PAGE_PADDING;

    let mut section = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(PLUGINS_SECTION_GAP);

    // The page has one large heading and no subtitle: the sidebar row already
    // names the surface, and the inventory sections follow immediately below.
    section = section.with_child(
        Text::new("Customizations")
            .with_font_size(24.0)
            .with_line_height(1.25)
            .with_weight(FontWeight::Bold)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
    );

    if let Some(status) = view.status() {
        section = section.with_child(
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(6.0)
                .with_child(
                    Icon::new("check")
                        .with_size(12.0)
                        .with_theme_color(ColorToken::Success, app)
                        .finish(),
                )
                .with_child(
                    Text::new(status)
                        .with_font_size(12.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .finish(),
        );
    }

    // ---- Plugins ---------------------------------------------------------
    // The section counts every inventory row: the plugin cards plus the four
    // configurable surfaces. An empty card list (only reachable by clearing
    // the model) keeps the section's empty state.
    let plugin_count = if view.cards.is_empty() {
        0
    } else {
        view.cards.len() + 5
    };
    section = section.with_child(group_section(
        app,
        actions,
        &page,
        &view,
        GroupKind::Plugins,
        "Plugins",
        "plugins",
        plugin_count,
        "No plugins yet. Use + Create to add one.",
        content_width,
        stored_limits,
        stored_search,
        stored_parallel,
        stored_shell,
        stored_cua.clone(),
        create_menu(
            app,
            &page,
            "plugins",
            vec![PopupMenuItem::new("New plugin")
                .with_icon("plus")
                .with_description("Add a custom plugin to this page")],
        ),
    ));

    // ---- Skills & Rules --------------------------------------------------
    section = section.with_child(group_section(
        app,
        actions,
        &page,
        &view,
        GroupKind::Skills,
        "Skills & Rules",
        "skills",
        view.skills.len(),
        "No skills or rules yet.",
        content_width,
        stored_limits,
        stored_search,
        stored_parallel,
        stored_shell,
        stored_cua.clone(),
        create_menu(
            app,
            &page,
            "skills",
            vec![
                PopupMenuItem::new("New skill")
                    .with_icon("sparkle")
                    .with_description("Add a skill agents can load"),
                PopupMenuItem::new("New rule")
                    .with_icon("shield-lock")
                    .with_description("Add a rule that always applies"),
            ],
        ),
    ));

    // ---- Custom Agents ---------------------------------------------------
    section = section.with_child(group_section(
        app,
        actions,
        &page,
        &view,
        GroupKind::Agents,
        "Custom Agents",
        "agents",
        view.agents.len(),
        "No custom agents yet.",
        content_width,
        stored_limits,
        stored_search,
        stored_parallel,
        stored_shell,
        stored_cua.clone(),
        create_menu(
            app,
            &page,
            "agents",
            vec![PopupMenuItem::new("New custom agent")
                .with_icon("robot")
                .with_description("Create an agent you can route work to")],
        ),
    ));

    // ---- MCP Servers -----------------------------------------------------
    section = section.with_child(group_section(
        app,
        actions,
        &page,
        &view,
        GroupKind::Mcp,
        "MCP Servers",
        "mcps",
        view.mcps.len(),
        "No MCP servers yet.",
        content_width,
        stored_limits,
        stored_search,
        stored_parallel,
        stored_shell,
        stored_cua.clone(),
        create_menu(
            app,
            &page,
            "mcps",
            vec![PopupMenuItem::new("New MCP server")
                .with_icon("plug")
                .with_description("Add a local or remote MCP server")],
        ),
    ));

    let body = Container::new(section.finish())
        .with_padding(EdgeInsets::new(
            PLUGINS_PAGE_PADDING,
            PLUGINS_PAGE_PADDING,
            PLUGINS_PAGE_PADDING,
            PLUGINS_PAGE_PADDING + 12.0,
        ))
        .finish();
    // The content column is the list's budget: the padding is outside the
    // ConstrainedBox, so the measured width above and the layout agree.
    let sized = ConstrainedBox::new(body)
        .with_width(content_width + 2.0 * PLUGINS_PAGE_PADDING)
        .finish();
    let centered = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_child(sized)
        .finish();
    let scroll = Scrollable::new(centered, goble_ui::elements::Axis::Vertical)
        .with_state(view.scroll.clone())
        .with_scrollbar(false)
        .finish();

    let sheet = Container::new(scroll)
        .with_background(Fill::Solid(sheet_fill))
        .with_corner_radius(WORKSPACE_RADIUS)
        .finish();

    // The workspace inset: flush to the sidebar and the topbar band, with the
    // same right/bottom margin the content sheet keeps.
    let page = Container::new(sheet)
        .with_padding(EdgeInsets::new(
            0.0,
            0.0,
            WORKSPACE_MARGIN,
            WORKSPACE_MARGIN,
        ))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .finish();
    // A settings surface is a second page stacked over Plugins, not a dialog:
    // it fills the content sheet, and Back/Escape returns to the page (and its
    // scroll position) still mounted underneath. Only one is ever open.
    let (limits_open, search_open, agent_loop_open, shell_open, cua_open) = {
        let page = state.plugins_page.borrow();
        (
            page.limits_open(),
            page.search_open(),
            page.agent_loop_open(),
            page.shell_open(),
            page.cua_open(),
        )
    };
    let surface = if limits_open {
        Some(build_subagent_limits_surface(
            app,
            &state.plugins_page,
            actions,
            surface_area,
        ))
    } else if search_open {
        Some(build_search_surface(
            app,
            &state.plugins_page,
            actions,
            surface_area,
        ))
    } else if agent_loop_open {
        Some(build_agent_loop_surface(
            app,
            &state.plugins_page,
            actions,
            surface_area,
        ))
    } else if shell_open {
        Some(build_shell_surface(
            app,
            &state.plugins_page,
            actions,
            surface_area,
        ))
    } else if cua_open {
        Some(build_cua_surface(
            app,
            &state.plugins_page,
            actions,
            surface_area,
        ))
    } else {
        None
    };
    PluginsPageStack {
        page,
        surface,
        size: None,
        origin: None,
    }
    .finish()
}

/// A section header: its leading content (title/count or a clickable disclosure)
/// and an optional trailing menu.
fn section_header(
    leading: Box<dyn Element>,
    trailing: Option<Box<dyn Element>>,
) -> Box<dyn Element> {
    let mut header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(leading)
        .with_child(Spacer::new().finish());
    if let Some(trailing) = trailing {
        header = header.with_child(trailing);
    }
    header.finish()
}

/// A section title with its count badge.
fn section_title(app: &AppContext, title: &str, count: usize) -> Box<dyn Element> {
    Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Text::new(title.to_string())
                .with_font_size(16.0)
                .with_weight(FontWeight::SemiBold)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(count_badge(app, count))
        .finish()
}

/// The small numeric count next to a section title.
fn count_badge(app: &AppContext, count: usize) -> Box<dyn Element> {
    Container::new(
        Text::new(count.to_string())
            .with_font_size(11.0)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Hover)))
    .with_corner_radius(8.0)
    .with_padding(EdgeInsets::new(6.0, 1.0, 6.0, 1.0))
    .finish()
}

/// A small "Built In" / "Custom" badge.
fn name_badge(app: &AppContext, label: &str) -> Box<dyn Element> {
    Container::new(
        Text::new(label.to_string())
            .with_font_size(10.0)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Hover)))
    .with_corner_radius(6.0)
    .with_padding(EdgeInsets::new(6.0, 1.0, 6.0, 1.0))
    .finish()
}

/// The trailing `+ Create` menu trigger.
fn create_menu(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    key: &str,
    mut items: Vec<PopupMenuItem>,
) -> Box<dyn Element> {
    let state = Rc::clone(page);
    let key = key.to_string();
    let flag = page.borrow().flag(format!("create:{key}"));
    for item in items.iter_mut() {
        let label = item.label.clone();
        let state = Rc::clone(&state);
        let key = key.clone();
        item.on_select = Some(Rc::new(RefCell::new(move || {
            let mut page = state.borrow_mut();
            match (key.as_str(), label.as_str()) {
                ("plugins", "New plugin") => page.create_plugin(),
                ("skills", "New skill") => page.create_skill(false),
                ("skills", "New rule") => page.create_skill(true),
                ("agents", "New custom agent") => page.create_agent(),
                ("mcps", "New MCP server") => page.create_mcp(),
                _ => {}
            }
        })));
    }
    let trigger = HoverRow::new(
        Text::new("+ Create")
            .with_font_size(12.0)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
    )
    .with_padding(EdgeInsets::new(8.0, 4.0, 8.0, 4.0))
    .with_corner_radius(8.0)
    .finish();
    PopupMenu::new(trigger, items)
        .with_open(flag)
        .with_position(PopupMenuPosition::BelowEnd)
        .with_style(PopupMenuStyle::popover())
        .finish()
}

/// One plugin list row: its icon, name + Built In badge and the one-line muted
/// description. Plugins use the same row geometry as every other section and
/// carry no kebab; clicking the row selects it and the pointer paints the same
/// independent sidebar-style card.
fn plugin_list_row(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    card: &PluginCardEntry,
) -> Box<dyn Element> {
    let key = format!("plugin:{}", card.id);
    let selected = view.is_selected(&key);
    let hovered = view.is_hovered(&key);
    let bright = selected || hovered;

    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Icon::new(card.icon)
                .with_size(16.0)
                .with_theme_color(
                    if bright {
                        ColorToken::Text
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .finish(),
        )
        .with_child(
            Text::new(card.name.clone())
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        );
    if card.built_in {
        row = row.with_child(name_badge(app, "Built In"));
    }
    row = row.with_child(
        goble_ui::elements::Expanded::new(
            SingleLineText {
                text: card.description.clone(),
                font_size: PLUGINS_META_SIZE,
                line_height: PLUGINS_META_LINE,
                color: app.theme.color(if bright {
                    ColorToken::Text
                } else {
                    ColorToken::Muted
                }),
                weight: FontWeight::Regular,
                size: None,
                origin: None,
            }
            .finish(),
        )
        .finish(),
    );

    let state = Rc::clone(page);
    let id = key.clone();
    HoverRow::new(row.finish())
        .with_padding(EdgeInsets::new(
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
        ))
        .with_corner_radius(PLUGINS_RADIUS)
        .with_fill_width()
        .with_selected(selected)
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || state.borrow().select(&id))
        .finish()
}

#[derive(Clone, Copy)]
enum GroupKind {
    Plugins,
    Skills,
    Agents,
    Mcp,
}

/// The disclosure header shared by every section: chevron, title, count and the
/// trailing `+ Create`. Clicking the chevron/title/count folds the section.
fn collapsible_header(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    key: &str,
    title: &str,
    count: usize,
    create: Box<dyn Element>,
) -> Box<dyn Element> {
    let collapsed = page.borrow().is_collapsed(key);
    let toggle_page = Rc::clone(page);
    let toggle_key = key.to_string();
    let inner = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Icon::new(if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            })
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        )
        .with_child(section_title(app, title, count))
        .finish();
    let leading = HoverRow::new(inner)
        .with_padding(EdgeInsets::new(0.0, 0.0, 0.0, 0.0))
        .with_quiet_hover()
        .with_on_click(move || toggle_page.borrow().toggle_section(&toggle_key))
        .finish();
    section_header(leading, Some(create))
}

/// One grouped list section. The header carries the chevron, title, count and
/// `+ Create`; every row below it is its own flat, hover-only card.
#[allow(clippy::too_many_arguments)]
fn group_section(
    app: &AppContext,
    actions: &UiActions,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    kind: GroupKind,
    title: &str,
    key: &str,
    count: usize,
    empty_text: &str,
    content_width: f32,
    stored_limits: (u32, u32),
    stored_search: WebSearchMode,
    stored_parallel: u32,
    stored_shell: (u32, u32),
    stored_cua: (bool, bool, String),
    create: Box<dyn Element>,
) -> Box<dyn Element> {
    let header = collapsible_header(app, page, key, title, count, create);
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(10.0)
        .with_child(header);
    if view.is_collapsed(key) {
        return column.finish();
    }

    // Each row is its own card: there is no group casing, border, divider or
    // shared background, only the small gutter between the independent rows.
    let mut rows = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(PLUGINS_ROW_GAP);
    let mut painted = 0usize;
    match kind {
        GroupKind::Plugins => {
            for card in &view.cards {
                rows = rows.with_child(plugin_list_row(app, page, view, card));
                painted += 1;
            }
            // The four configurable surfaces are inventory rows of their own,
            // in a stable order, after the plugin cards. Each concept has
            // exactly one row: there is no separate Web Search and fetch,
            // Agent Loop or Shell card behind these entries.
            if !view.cards.is_empty() {
                rows = rows.with_child(search_mode_entry(app, page, view, stored_search));
                rows = rows.with_child(agent_loop_entry(app, page, view, stored_parallel));
                rows = rows.with_child(shell_limits_entry(app, page, view, stored_shell));
                rows = rows.with_child(subagent_limits_entry(app, page, view, stored_limits));
                rows = rows.with_child(cua_entry(app, page, view, stored_cua));
                painted += 5;
            }
        }
        GroupKind::Skills => {
            for entry in &view.skills {
                rows = rows.with_child(list_row(
                    app,
                    page,
                    view,
                    entry,
                    Some(actions.on_open_skill.clone()),
                ));
                painted += 1;
            }
        }
        GroupKind::Agents => {
            for entry in &view.agents {
                rows = rows.with_child(list_row(app, page, view, entry, None));
                painted += 1;
            }
        }
        GroupKind::Mcp => {
            for entry in &view.mcps {
                rows = rows.with_child(mcp_entry(app, page, view, entry, content_width));
                painted += 1;
            }
        }
    }
    if painted == 0 {
        rows = rows.with_child(
            Container::new(
                Text::new(empty_text.to_string())
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(
                PLUGINS_ROW_PADDING_X + 4.0,
                14.0,
                PLUGINS_ROW_PADDING_X + 4.0,
                14.0,
            ))
            .finish(),
        );
    }

    column = column.with_child(rows.finish());
    column.finish()
}

/// A Skills & Rules / Custom Agents row. At rest it draws no casing at all;
/// under the pointer it is the sidebar conversation row's 12pt `Hover` card,
/// and its muted description brightens to the primary ink. Neither a skill nor
/// a custom agent draws a leading icon: the slash-name (or agent name) starts
/// at the row's content gutter, aligned with the other iconless sections.
fn list_row(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginListEntry,
    open_skill: Option<Rc<RefCell<dyn FnMut(String)>>>,
) -> Box<dyn Element> {
    let key = format!("row:{}", entry.id);
    let selected = view.is_selected(&key);
    let hovered = view.is_hovered(&key);
    let bright = selected || hovered;

    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Text::new(entry.name.clone())
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        );
    if let Some(badge) = &entry.badge {
        row = row.with_child(name_badge(app, badge));
    }
    row = row.with_child(
        goble_ui::elements::Expanded::new(
            SingleLineText {
                text: entry.description.clone(),
                font_size: PLUGINS_META_SIZE,
                line_height: PLUGINS_META_LINE,
                color: app.theme.color(if bright {
                    ColorToken::Text
                } else {
                    ColorToken::Muted
                }),
                weight: FontWeight::Regular,
                size: None,
                origin: None,
            }
            .finish(),
        )
        .finish(),
    );

    let state = Rc::clone(page);
    let id = key.clone();
    let skill_name = entry.name.trim_start_matches('/').to_string();
    HoverRow::new(row.finish())
        .with_padding(EdgeInsets::new(
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
        ))
        .with_corner_radius(PLUGINS_RADIUS)
        .with_fill_width()
        .with_selected(selected)
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || {
            state.borrow().select(&id);
            if let Some(open) = &open_skill {
                (open.borrow_mut())(skill_name.clone());
            }
        })
        .finish()
}

/// One MCP server: its header row, its confirmation when Delete is armed, and
/// its expanded tool list. The header alone is the hover card; the tool rows
/// below it are independent cards of their own.
fn mcp_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginMcpEntry,
    content_width: f32,
) -> Box<dyn Element> {
    let confirming = view.delete_confirm.borrow().as_deref() == Some(entry.id.as_str());
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0);
    if confirming {
        column = column.with_child(mcp_confirm_row(app, page, entry));
        return column.finish();
    }
    column = column.with_child(mcp_header(app, page, view, entry));
    if view.is_mcp_expanded(&entry.id) && !entry.tools.is_empty() {
        column = column.with_child(mcp_tools(app, page, entry, content_width));
    }
    column.finish()
}

/// The server's header row: status dot, name, the tool count immediately after
/// the name, a status chip and disclosure chevron, then the hover-only kebab at
/// the card's trailing end.
fn mcp_header(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginMcpEntry,
) -> Box<dyn Element> {
    let key = format!("mcp:{}", entry.id);
    let hovered = view.is_hovered(&key);
    let expanded = view.is_mcp_expanded(&entry.id);
    let menu_flag = page.borrow().flag(format!("mcp-menu:{}", entry.id));
    // The kebab exists only while the pointer is over the row. An open menu
    // keeps its trigger built so the panel survives the pointer moving into it.
    let show_kebab = hovered || *menu_flag.borrow();

    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Container::new(Rect::new().with_size(vec2f(8.0, 8.0)).finish())
                .with_background(Fill::Solid(app.theme.color(if entry.enabled {
                    ColorToken::Success
                } else {
                    ColorToken::Muted
                })))
                .with_corner_radius(4.0)
                .finish(),
        )
        .with_child(
            Text::new(entry.name.clone())
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        // The count follows the name immediately; it is never pinned to the
        // row's trailing edge.
        .with_child(
            Text::new(entry.summary())
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(name_badge(
            app,
            if entry.enabled { "Enabled" } else { "Disabled" },
        ))
        .with_child(
            Icon::new(if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .with_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        )
        .with_child(Spacer::new().finish());

    if show_kebab {
        row = row.with_child(mcp_kebab(app, page, entry, menu_flag));
    } else {
        // Keep the trailing slot's width so the row does not resize when the
        // pointer arrives and the kebab appears.
        row = row.with_child(
            goble_ui::elements::Empty::new()
                .with_size(vec2f(24.0, 24.0))
                .finish(),
        );
    }
    let content = row.finish();

    let state = Rc::clone(page);
    let id = entry.id.clone();
    HoverRow::new(content)
        .with_padding(EdgeInsets::new(
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
        ))
        .with_corner_radius(PLUGINS_RADIUS)
        .with_fill_width()
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || state.borrow().toggle_mcp_expanded(&id))
        .finish()
}

/// The server's three-vertical-dots menu: Restart, Enable/Disable and Delete.
fn mcp_kebab(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    entry: &PluginMcpEntry,
    menu_flag: Rc<RefCell<bool>>,
) -> Box<dyn Element> {
    let restart = {
        let page = Rc::clone(page);
        let id = entry.id.clone();
        PopupMenuItem::new("Restart")
            .with_icon("refresh")
            .with_on_select(move || page.borrow().restart_mcp(&id))
    };
    let toggle_label = if entry.enabled { "Disable" } else { "Enable" };
    let toggle_icon = if entry.enabled { "x-circle" } else { "check" };
    let toggle = {
        let page = Rc::clone(page);
        let id = entry.id.clone();
        let enabled = !entry.enabled;
        PopupMenuItem::new(toggle_label)
            .with_icon(toggle_icon)
            .with_on_select(move || page.borrow_mut().set_mcp_enabled(&id, enabled))
    };
    let delete = {
        let page = Rc::clone(page);
        let id = entry.id.clone();
        PopupMenuItem::new("Delete")
            .with_icon("trash-02")
            .with_on_select(move || page.borrow().request_delete_mcp(&id))
    };
    let trigger = TopbarButton::new(
        Icon::new("dots-vertical")
            .with_size(16.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(24.0)
    .with_corner_radius(6.0)
    .finish();
    PopupMenu::new(trigger, vec![restart, toggle, delete])
        .with_open(menu_flag)
        .with_position(PopupMenuPosition::BelowEnd)
        .with_style(PopupMenuStyle::popover())
        .finish()
}

/// The inline confirmation the kebab's Delete opens. Nothing is removed until
/// its destructive action is pressed.
fn mcp_confirm_row(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    entry: &PluginMcpEntry,
) -> Box<dyn Element> {
    let cancel_page = Rc::clone(page);
    let confirm_page = Rc::clone(page);
    let cancel = Button::new(
        Text::new("Cancel")
            .with_font_size(12.0)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
    )
    .with_variant(ButtonVariant::Ghost)
    .with_on_click(move || cancel_page.borrow().cancel_delete_mcp())
    .finish();
    let confirm = Button::new(
        Text::new("Delete")
            .with_font_size(12.0)
            .with_theme_color(ColorToken::Error, app)
            .finish(),
    )
    .with_variant(ButtonVariant::Outline)
    .with_border_color(app.theme.color(ColorToken::Error))
    .with_on_click(move || confirm_page.borrow_mut().confirm_delete_mcp())
    .finish();
    Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                Text::new(format!("Delete “{}”?", entry.name))
                    .with_font_size(13.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(Spacer::new().finish())
            .with_child(cancel)
            .with_child(confirm)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(PLUGINS_RADIUS)
    .with_padding(EdgeInsets::new(
        PLUGINS_ROW_PADDING_X,
        PLUGINS_ROW_PADDING_Y,
        PLUGINS_ROW_PADDING_X,
        PLUGINS_ROW_PADDING_Y,
    ))
    .finish()
}

/// The expanded server's tools: rounded mono chips in a wrapping flow across
/// the card's full width, not a vertical list and with no status column. The
/// flow grows downwards with as many runs as the tools need; there is no cap
/// and no inner scroll, so a long server grows the card rather than hiding its
/// tools behind a scrollbar.
fn mcp_tools(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    entry: &PluginMcpEntry,
    content_width: f32,
) -> Box<dyn Element> {
    let available = (content_width - PLUGINS_MCP_TOOLS_INSET_LEFT - PLUGINS_ROW_PADDING_X).max(0.0);
    let max_chip_width = available
        .min(PLUGINS_MCP_CHIP_MAX_WIDTH)
        .max(PLUGINS_MCP_CHIP_PADDING_X * 2.0 + 24.0);
    let mut flow = Wrap::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(PLUGINS_MCP_CHIP_GAP)
        .with_run_spacing(PLUGINS_MCP_CHIP_GAP);
    for tool in &entry.tools {
        flow = flow.with_child(mcp_tool_chip(app, page, entry, tool, max_chip_width));
    }
    Container::new(flow.finish())
        .with_padding(EdgeInsets::new(
            PLUGINS_MCP_TOOLS_INSET_LEFT,
            PLUGINS_MCP_TOOLS_INSET_TOP,
            PLUGINS_ROW_PADDING_X,
            PLUGINS_MCP_TOOLS_INSET_BOTTOM,
        ))
        .finish()
}

/// One tool in an expanded server as a rounded pill: dark/raised fill, a 1pt
/// border, the tool name in mono, and no icon column. Clicking anywhere on the
/// pill flips the tool; a disabled pill is muted with a horizontal strike.
fn mcp_tool_chip(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    entry: &PluginMcpEntry,
    tool: &PluginMcpTool,
    max_width: f32,
) -> Box<dyn Element> {
    let state = Rc::clone(page);
    let mcp_id = entry.id.clone();
    let tool_name = tool.name.clone();
    McpToolChip {
        text: tool.name.clone(),
        display: tool.name.clone(),
        enabled: tool.enabled,
        max_width,
        text_width: 0.0,
        ink: app.theme.color(if tool.enabled {
            ColorToken::Text
        } else {
            ColorToken::Muted
        }),
        fill: app.theme.color(ColorToken::SurfaceRaised),
        hover_fill: app.theme.color(ColorToken::Selected),
        border: app.theme.color(ColorToken::Border),
        hover_border: app
            .theme
            .color(ColorToken::Border)
            .mix(&app.theme.color(ColorToken::Text), 0.35),
        on_click: Some(Rc::new(RefCell::new(move || {
            state.borrow_mut().toggle_mcp_tool(&mcp_id, &tool_name);
        }))),
        state: InteractiveState::default(),
        size: None,
        origin: None,
    }
    .finish()
}

/// The mono label that fits `width`, ending in an ellipsis when the full name
/// does not. A name that fits is returned untouched.
fn ellipsize_mono(text: &str, width: f32) -> String {
    if measure_mono(text, f32::INFINITY).x <= width {
        return text.to_string();
    }
    let ellipsis = "\u{2026}";
    if measure_mono(ellipsis, f32::INFINITY).x > width {
        return ellipsis.to_string();
    }
    let mut kept = String::new();
    for ch in text.chars() {
        let mut candidate = kept.clone();
        candidate.push(ch);
        candidate.push_str(ellipsis);
        if measure_mono(&candidate, f32::INFINITY).x > width {
            break;
        }
        kept.push(ch);
    }
    kept.push_str(ellipsis);
    kept
}

/// The width of a single-line mono tool name.
fn measure_mono(text: &str, max_width: f32) -> Vector2F {
    measure_text_family(
        text,
        PLUGINS_MCP_CHIP_FONT_SIZE,
        PLUGINS_MCP_CHIP_LINE_HEIGHT,
        max_width,
        FontWeight::Regular,
        FontFamily::Mono,
        false,
    )
}

/// A single-line run measured against no wrap width and clipped to the width
/// its parent gives it. The plugin cards use it for their one-line muted
/// description contract; a long sentence is cut, never wrapped.
struct SingleLineText {
    text: String,
    font_size: f32,
    line_height: f32,
    color: goble_ui::ColorU,
    weight: FontWeight,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for SingleLineText {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let measured = measure_text(&self.text, self.font_size, self.line_height, f32::INFINITY);
        let max_x = if constraint.max.x.is_finite() {
            constraint.max.x
        } else {
            measured.x
        };
        let size = vec2f(
            max_x.max(constraint.min.x),
            self.font_size * self.line_height,
        );
        self.size = Some(size);
        let _ = app;
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.clip_rect(rectf(origin.x, origin.y, size.x, size.y));
            renderer.draw_text_with_font(
                origin,
                self.text.clone(),
                self.font_size,
                self.color,
                f32::INFINITY,
                self.line_height,
                self.weight,
                FontFamily::System,
                false,
            );
            renderer.pop_clip();
        }
        let _ = app;
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// A tool pill. It paints its own fill and 1pt border (the standard `Chip` has
/// no background), decides its hover while painting so it highlights on the
/// same frame as the pointer, clips/ellipsizes the mono label inside the pill,
/// and draws the disabled strike across the label alone.
struct McpToolChip {
    text: String,
    /// The label actually drawn, shortened to fit the pill.
    display: String,
    enabled: bool,
    max_width: f32,
    text_width: f32,
    ink: goble_ui::ColorU,
    fill: goble_ui::ColorU,
    hover_fill: goble_ui::ColorU,
    border: goble_ui::ColorU,
    hover_border: goble_ui::ColorU,
    on_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    state: InteractiveState,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for McpToolChip {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let max_width = self.max_width.max(PLUGINS_MCP_CHIP_PADDING_X * 2.0 + 1.0);
        let inner_max = (max_width - PLUGINS_MCP_CHIP_PADDING_X * 2.0).max(0.0);
        let full = measure_mono(&self.text, f32::INFINITY);
        self.display = if full.x <= inner_max {
            self.text.clone()
        } else {
            ellipsize_mono(&self.text, inner_max)
        };
        self.text_width = measure_mono(&self.display, f32::INFINITY).x.min(inner_max);
        let size = vec2f(
            (self.text_width + PLUGINS_MCP_CHIP_PADDING_X * 2.0).min(max_width),
            PLUGINS_MCP_CHIP_HEIGHT,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(bounds);
        let radius = size.y * 0.5;
        let fill = if hovered { self.hover_fill } else { self.fill };
        let border = if hovered {
            self.hover_border
        } else {
            self.border
        };
        let ink = self.ink;
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(bounds, fill, radius);
            renderer.stroke_rect(bounds, border, 1.0, radius);
            let text_top = origin.y
                + (size.y - PLUGINS_MCP_CHIP_FONT_SIZE * PLUGINS_MCP_CHIP_LINE_HEIGHT).max(0.0)
                    * 0.5;
            let text_origin = vec2f(origin.x + PLUGINS_MCP_CHIP_PADDING_X, text_top);
            // Clip to the pill's inner box: an overlong name is already
            // ellipsized, and the clip is the second guard that keeps any
            // glyph inside the rounded shape at any width.
            let inner = rectf(
                origin.x + PLUGINS_MCP_CHIP_PADDING_X,
                origin.y + 1.0,
                (size.x - PLUGINS_MCP_CHIP_PADDING_X * 2.0).max(0.0),
                (size.y - 2.0).max(0.0),
            );
            renderer.clip_rect(inner);
            renderer.draw_text_with_font(
                text_origin,
                self.display.clone(),
                PLUGINS_MCP_CHIP_FONT_SIZE,
                ink,
                self.text_width,
                PLUGINS_MCP_CHIP_LINE_HEIGHT,
                FontWeight::Regular,
                FontFamily::Mono,
                false,
            );
            renderer.pop_clip();
            if !self.enabled && self.text_width > 0.0 {
                let y = text_top + PLUGINS_MCP_CHIP_FONT_SIZE * PLUGINS_MCP_CHIP_LINE_HEIGHT * 0.52;
                renderer.fill_rect(
                    rectf(
                        origin.x + PLUGINS_MCP_CHIP_PADDING_X,
                        y,
                        self.text_width,
                        1.0,
                    ),
                    ink,
                );
            }
        }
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
        _app: &AppContext,
    ) -> bool {
        let bounds = match self.bounds() {
            Some(bounds) => bounds,
            None => return false,
        };
        let cb = self.on_click.clone();
        let mut on_click = move || {
            if let Some(cb) = cb.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut on_click)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_ui::elements::{Element, LayoutContext, SizeConstraint};
    use goble_ui::render::RenderCommand;
    use goble_ui::theme::Theme;

    fn layout_size(element: &mut Box<dyn Element>, width: f32, app: &AppContext) -> Vector2F {
        element.layout(
            SizeConstraint::loose(vec2f(width, 200.0)),
            &mut LayoutContext::default(),
            app,
        )
    }

    #[test]
    fn the_built_in_set_is_exactly_the_two_product_plugins() {
        let cards = PluginsPageState::built_in_cards();
        let names: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
        assert_eq!(names, vec!["Subagent", "Remote Execution"]);
        assert!(cards.iter().all(|card| card.built_in));
        assert!(cards.iter().all(|card| !card.icon.is_empty()));
    }

    #[test]
    fn create_duplicate_and_remove_change_the_live_counts() {
        let mut page = PluginsPageState::default();
        assert_eq!(page.cards.len(), 2);
        page.create_plugin();
        assert_eq!(page.cards.len(), 3);
        let id = page.cards.last().unwrap().id.clone();
        page.duplicate_plugin(&id);
        assert_eq!(page.cards.len(), 4);
        page.remove_plugin(&id);
        assert_eq!(page.cards.len(), 3);
        // A built-in cannot be removed.
        page.remove_plugin("subagent");
        assert_eq!(page.cards.len(), 3);
    }

    #[test]
    fn a_long_description_does_not_grow_the_row() {
        let app = AppContext::default();
        let short = PluginCardEntry {
            id: "short".into(),
            name: "Short".into(),
            description: "Short.".into(),
            icon: "plug",
            built_in: false,
        };
        let long = PluginCardEntry {
            id: "long".into(),
            name: "Long".into(),
            description: "A very long plugin description that is deliberately far wider than the card it has to fit inside, so it must clip on one line instead of wrapping onto a second line or growing the card's measured height at all.".into(),
            icon: "plug",
            built_in: false,
        };
        let page = Rc::new(RefCell::new(PluginsPageState::default()));
        let view = page.borrow().clone();
        let mut short_card = plugin_list_row(&app, &page, &view, &short);
        let mut long_card = plugin_list_row(&app, &page, &view, &long);
        let short_size = layout_size(&mut short_card, 300.0, &app);
        let long_size = layout_size(&mut long_card, 300.0, &app);
        assert_eq!(short_size.x, long_size.x);
        assert_eq!(
            short_size.y, long_size.y,
            "the one-line description is clipped, not wrapped"
        );
        assert!(short_size.y < 100.0, "the row keeps its compact height");
    }

    #[test]
    fn mcp_summary_and_tool_toggles_follow_the_live_state() {
        let mut page = PluginsPageState::default();
        let browser = page
            .mcps
            .iter()
            .find(|mcp| mcp.id == "mcp-browser")
            .unwrap();
        assert_eq!(browser.summary(), "9 tools enabled");
        assert_eq!(browser.tools_disabled(), 3);

        page.toggle_mcp_tool("mcp-browser", "evaluate");
        let browser = page
            .mcps
            .iter()
            .find(|mcp| mcp.id == "mcp-browser")
            .unwrap();
        assert_eq!(browser.summary(), "10 tools enabled");
        assert_eq!(browser.tools_disabled(), 2);

        page.set_mcp_enabled("mcp-browser", false);
        let browser = page
            .mcps
            .iter()
            .find(|mcp| mcp.id == "mcp-browser")
            .unwrap();
        assert!(!browser.enabled);
        assert_eq!(browser.summary(), "12 tools disabled");
    }

    #[test]
    fn expanded_mcp_entries_are_collapsed_by_default_and_round_trip() {
        let page = PluginsPageState::default();
        assert!(!page.is_mcp_expanded("mcp-browser"));
        page.toggle_mcp_expanded("mcp-browser");
        assert!(page.is_mcp_expanded("mcp-browser"));
        page.toggle_mcp_expanded("mcp-browser");
        assert!(!page.is_mcp_expanded("mcp-browser"));
    }

    #[test]
    fn delete_confirms_before_removing_the_server() {
        let mut page = PluginsPageState::default();
        page.request_delete_mcp("mcp-browser");
        assert_eq!(page.mcps.len(), 2, "requesting Delete removes nothing");
        page.cancel_delete_mcp();
        assert_eq!(page.mcps.len(), 2, "Cancel leaves the server in place");
        page.request_delete_mcp("mcp-browser");
        page.confirm_delete_mcp();
        assert_eq!(page.mcps.len(), 1);
        assert_eq!(page.mcps[0].name, "Filesystem");
    }

    fn page_with_mcp_tools(id: &str, tools: Vec<PluginMcpTool>) -> Rc<RefCell<PluginsPageState>> {
        let mut page = PluginsPageState::default();
        page.mcps = vec![PluginMcpEntry {
            id: id.into(),
            name: "Blender".into(),
            enabled: true,
            tools,
        }];
        page.expanded.borrow_mut().insert(id.into());
        Rc::new(RefCell::new(page))
    }

    fn blender_tools() -> Vec<PluginMcpTool> {
        [
            "create_scene",
            "delete_object",
            "get_scene_info",
            "get_object_info",
            "execute_blender_code",
            "add_cube",
            "add_sphere",
            "add_cylinder",
            "add_plane",
            "add_light",
            "add_camera",
            "set_camera_view",
            "render_frame",
            "render_animation",
            "export_scene",
            "import_model",
            "apply_material",
            "create_material",
            "select_object",
            "transform_object",
            "duplicate_object",
            "join_objects",
            "subdivide_mesh",
            "bevel_mesh",
            "smooth_shading",
            "bake_textures",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, name)| PluginMcpTool {
            name: name.into(),
            enabled: i % 5 != 3,
        })
        .collect()
    }

    fn render_with_cursor(
        element: &mut Box<dyn Element>,
        size: Vector2F,
        app: &AppContext,
        cursor: Option<Vector2F>,
    ) -> Vec<RenderCommand> {
        let _ = element.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(goble_ui::render::Renderer::new());
        ctx.cursor_inside = cursor.is_some();
        if let Some(cursor) = cursor {
            ctx.cursor_position = cursor;
        }
        element.paint(Vector2F::zero(), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    fn chip_fills(
        commands: &[RenderCommand],
    ) -> Vec<(goble_ui::geometry::RectF, goble_ui::ColorU)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if (*corner_radius - PLUGINS_MCP_CHIP_HEIGHT * 0.5).abs() < 0.01
                    && (rect.height() - PLUGINS_MCP_CHIP_HEIGHT).abs() < 0.01 =>
                {
                    Some((*rect, *color))
                }
                _ => None,
            })
            .collect()
    }

    fn chip_borders(commands: &[RenderCommand]) -> Vec<goble_ui::geometry::RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    width,
                    corner_radius,
                    ..
                } if (*width - 1.0).abs() < 0.01
                    && (*corner_radius - PLUGINS_MCP_CHIP_HEIGHT * 0.5).abs() < 0.01
                    && (rect.height() - PLUGINS_MCP_CHIP_HEIGHT).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect()
    }

    fn rows_of(rects: &[goble_ui::geometry::RectF]) -> Vec<Vec<goble_ui::geometry::RectF>> {
        let mut sorted = rects.to_vec();
        sorted.sort_by(|a, b| {
            a.min_y()
                .partial_cmp(&b.min_y())
                .unwrap()
                .then(a.min_x().partial_cmp(&b.min_x()).unwrap())
        });
        let mut rows: Vec<Vec<goble_ui::geometry::RectF>> = Vec::new();
        for rect in sorted {
            match rows.last_mut() {
                Some(row) if (row[0].min_y() - rect.min_y()).abs() < 0.5 => {
                    row.push(rect);
                }
                _ => rows.push(vec![rect]),
            }
        }
        rows
    }

    #[test]
    fn expanded_mcp_tools_are_pills_in_a_wrapping_flow_not_a_checked_list() {
        let app = AppContext::default();
        let page = page_with_mcp_tools("mcp-blender", blender_tools());
        let view = page.borrow().clone();
        let mut tools = mcp_tools(&app, &page, &view.mcps[0], 620.0);
        let commands = render_with_cursor(&mut tools, vec2f(620.0, 900.0), &app, None);

        let chips = chip_fills(&commands);
        assert_eq!(chips.len(), 26, "one pill per tool");
        assert_eq!(
            chip_borders(&commands).len(),
            26,
            "each pill has a 1pt border"
        );
        assert!(
            commands.iter().all(|command| !matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "check" || name == "x-circle"
            )),
            "the chips draw no checkmark/status column"
        );

        let mono: Vec<&String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text, font_family, ..
                } if *font_family == FontFamily::Mono => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(mono.len(), 26, "every chip label is mono");
        assert!(
            mono.iter()
                .any(|text| text.as_str() == "execute_blender_code"),
            "the tool names are the labels: {mono:?}"
        );

        let rects: Vec<_> = chips.iter().map(|(rect, _)| *rect).collect();
        let rows = rows_of(&rects);
        assert!(
            rows.len() >= 4,
            "26 pills wrap across several runs at 620pt: {rows:?}"
        );
        assert!(
            rows.iter().any(|row| row.len() >= 3),
            "multiple pills sit on one run, not one per row: {rows:?}"
        );
        for row in &rows {
            for pair in row.windows(2) {
                let gap = pair[1].min_x() - pair[0].max_x();
                assert!(
                    (gap - PLUGINS_MCP_CHIP_GAP).abs() < 0.01,
                    "consistent horizontal gap, got {gap}"
                );
            }
        }
        for pair in rows.windows(2) {
            let gap = pair[1][0].min_y() - pair[0][0].max_y();
            assert!(
                (gap - PLUGINS_MCP_CHIP_GAP).abs() < 0.01,
                "consistent vertical gap, got {gap}"
            );
        }
    }

    #[test]
    fn long_mcp_tool_names_are_ellipsized_inside_the_pill() {
        let app = AppContext::default();
        let long = "bpy.ops.object.modifier_add_with_an_extremely_long_operator_name_that_must_not_break_the_pill";
        let page = page_with_mcp_tools(
            "mcp-long",
            vec![PluginMcpTool {
                name: long.into(),
                enabled: true,
            }],
        );
        let view = page.borrow().clone();
        let mut tools = mcp_tools(&app, &page, &view.mcps[0], 400.0);
        let commands = render_with_cursor(&mut tools, vec2f(400.0, 200.0), &app, None);
        let chips = chip_fills(&commands);
        assert_eq!(chips.len(), 1);
        assert!(
            chips[0].0.width() <= PLUGINS_MCP_CHIP_MAX_WIDTH,
            "the pill stops at its cap: {:?}",
            chips[0]
        );
        assert!(
            (chips[0].0.height() - PLUGINS_MCP_CHIP_HEIGHT).abs() < 0.01,
            "the long name does not grow the pill"
        );
        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    max_width,
                    font_family,
                    ..
                } if *font_family == FontFamily::Mono => Some((text, *max_width)),
                _ => None,
            })
            .expect("the chip label");
        assert!(
            label.0.ends_with('\u{2026}'),
            "the long name is ellipsized: {label:?}"
        );
        assert!(
            label.1 <= PLUGINS_MCP_CHIP_MAX_WIDTH - PLUGINS_MCP_CHIP_PADDING_X * 2.0,
            "the label is clipped to the pill's inner width: {label:?}"
        );
    }

    #[test]
    fn clicking_a_chip_toggles_its_tool() {
        let app = AppContext::default();
        let page = page_with_mcp_tools(
            "mcp-clicks",
            vec![
                PluginMcpTool {
                    name: "evaluate".into(),
                    enabled: true,
                },
                PluginMcpTool {
                    name: "delete".into(),
                    enabled: false,
                },
            ],
        );
        let view = page.borrow().clone();
        let mut tools = mcp_tools(&app, &page, &view.mcps[0], 500.0);
        let commands = render_with_cursor(&mut tools, vec2f(500.0, 200.0), &app, None);
        let first = chip_fills(&commands)[0].0;
        let point = vec2f(first.min_x() + 4.0, first.min_y() + first.height() * 0.5);
        let mut ctx = EventContext::default();
        assert!(tools.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: point,
                button: 0,
            },
            &mut ctx,
            &app
        ));
        assert!(tools.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: point,
                button: 0,
            },
            &mut ctx,
            &app
        ));
        let view = page.borrow();
        assert!(
            !view.mcps[0].tools[0].enabled,
            "the clicked enabled chip is now disabled"
        );
        assert!(!view.mcps[0].tools[1].enabled, "other tools untouched");
    }

    #[test]
    fn disabled_chips_are_muted_struck_and_hover_is_distinct_in_both_themes() {
        for theme in [Theme::dark(), Theme::light()] {
            let label = theme.name;
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let page = page_with_mcp_tools(
                "mcp-states",
                vec![
                    PluginMcpTool {
                        name: "evaluate".into(),
                        enabled: true,
                    },
                    PluginMcpTool {
                        name: "delete".into(),
                        enabled: false,
                    },
                ],
            );
            let view = page.borrow().clone();
            let mut tools = mcp_tools(&app, &page, &view.mcps[0], 500.0);
            let rest = render_with_cursor(&mut tools, vec2f(500.0, 200.0), &app, None);
            let rest_chips = chip_fills(&rest);
            assert_eq!(rest_chips.len(), 2);
            let base = app.theme.color(ColorToken::SurfaceRaised);
            let hover = app.theme.color(ColorToken::Selected);
            assert!(
                rest_chips.iter().all(|(_, color)| *color == base),
                "{label}: the resting pills share the raised fill"
            );

            let texts: Vec<(&String, goble_ui::ColorU)> = rest
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        color,
                        font_family,
                        ..
                    } if *font_family == FontFamily::Mono => Some((text, *color)),
                    _ => None,
                })
                .collect();
            assert_eq!(texts.len(), 2);
            assert!(
                texts.iter().any(|(text, color)| text.as_str() == "evaluate"
                    && *color == app.theme.color(ColorToken::Text)),
                "{label}: the enabled label keeps the primary ink"
            );
            assert!(
                texts.iter().any(|(text, color)| text.as_str() == "delete"
                    && *color == app.theme.color(ColorToken::Muted)),
                "{label}: the disabled label is muted"
            );

            let strike = rest.iter().filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect { rect, color, .. }
                        if (rect.height() - 1.0).abs() < 0.01
                            && *color == app.theme.color(ColorToken::Muted)
                )
            });
            assert_eq!(
                strike.count(),
                1,
                "{label}: only the disabled chip draws the horizontal strike"
            );

            let first = rest_chips[0].0;
            let point = vec2f(first.min_x() + 4.0, first.min_y() + first.height() * 0.5);
            let over = render_with_cursor(&mut tools, vec2f(500.0, 200.0), &app, Some(point));
            let over_chips = chip_fills(&over);
            assert_eq!(
                over_chips[0].1, hover,
                "{label}: hovering the pill uses the distinct hover fill"
            );
            assert_eq!(
                over_chips[1].1, base,
                "{label}: the other pill stays at rest"
            );
        }
    }

    #[test]
    fn narrow_width_keeps_the_chip_flow_inside_the_card() {
        let app = AppContext::default();
        let page = page_with_mcp_tools("mcp-narrow", blender_tools());
        let view = page.borrow().clone();
        let mut tools = mcp_tools(&app, &page, &view.mcps[0], 300.0);
        let commands = render_with_cursor(&mut tools, vec2f(300.0, 1400.0), &app, None);
        let chips = chip_fills(&commands);
        assert_eq!(chips.len(), 26);
        assert!(
            chips.iter().all(|(rect, _)| rect.max_x() <= 300.0),
            "no pill paints past the narrow card: {chips:?}"
        );
        let rects: Vec<_> = chips.iter().map(|(rect, _)| *rect).collect();
        assert!(
            rows_of(&rects).len() >= 8,
            "the flow wraps further at a narrow width"
        );
    }

    #[test]
    fn the_expanded_card_grows_with_its_chips() {
        let app = AppContext::default();
        let short_page = page_with_mcp_tools("mcp-short", blender_tools()[..2].to_vec());
        let short_view = short_page.borrow().clone();
        let mut short = mcp_entry(&app, &short_page, &short_view, &short_view.mcps[0], 600.0);
        let short_size = render_with_cursor(&mut short, vec2f(600.0, 900.0), &app, None);
        let short_chips = chip_fills(&short_size).len();

        let long_page = page_with_mcp_tools("mcp-long", blender_tools());
        let long_view = long_page.borrow().clone();
        let mut long = mcp_entry(&app, &long_page, &long_view, &long_view.mcps[0], 600.0);
        let long_commands = render_with_cursor(&mut long, vec2f(600.0, 900.0), &app, None);
        let long_size = long.size().expect("the expanded entry's size");
        let short_rect = short.size().expect("the short entry's size");
        assert_eq!(short_chips, 2);
        assert_eq!(chip_fills(&long_commands).len(), 26);
        assert!(
            long_size.y > short_rect.y + PLUGINS_MCP_CHIP_HEIGHT * 2.0,
            "the card grows by whole chip runs: {long_size:?} vs {short_rect:?}"
        );
    }
}
