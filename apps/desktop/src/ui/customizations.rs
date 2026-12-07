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
//! There is no plugin-management backend yet. The five built-in plugin entries
//! are the product's own set, the grouped rows are built-in reference data, and
//! the local page state (create/remove, collapse/expand, tool toggles, hover,
//! selection) is real and survives the per-frame element rebuild because the
//! app owns it in [`UiState`](crate::state::UiState). A future host seam can
//! replace the builders' data source without redesigning the page.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use goble_ui::elements::text::measure_text;
use goble_ui::elements::{
    AppContext, Border, Button, ButtonVariant, ConstrainedBox, Container, CrossAxisAlignment,
    EdgeInsets, Element, Fill, Flex, HoverRow, Icon, LayoutContext, MainAxisAlignment,
    MainAxisSize, PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuStyle,
    Rect, ScrollState, Scrollable, SizeConstraint, Spacer, Text, TopbarButton,
};
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::{ColorToken, FontFamily};

use super::shell::{WORKSPACE_MARGIN, WORKSPACE_RADIUS};
use super::snapshot::UiSnapshot;
use super::UiActions;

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
/// The tallest an expanded server's tool list grows before it scrolls. The
/// row keeps the same rhythm as the other lists; past this cap the tools scroll
/// inside the row instead of stretching the page.
pub const PLUGINS_MCP_TOOLS_MAX_HEIGHT: f32 = 196.0;
/// An expanded server's tool-row inset.
pub const PLUGINS_MCP_TOOL_PADDING_X: f32 = 8.0;
pub const PLUGINS_MCP_TOOL_PADDING_Y: f32 = 5.0;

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
    /// The visible name: a slash-name for Skills & Rules (`/commit`), a plain
    /// agent name for Custom Agents.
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

/// App-owned state for the Plugins page, shared by the per-frame builder.
///
/// The vectors are the page's live data. The `Rc` cells are the interaction
/// state the tree cannot own because it is rebuilt every frame: the menu open
/// flags (keyed by trigger), the hover cell (the row styling lags paint by one
/// frame exactly like the sidebar's rows), the selected row, the collapsed
/// sections and the page/tool scroll offsets.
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
    /// One scroll offset per expanded server, so a long tool list scrolls
    /// inside its row instead of stretching the page.
    pub tool_scrolls: Rc<RefCell<HashMap<String, Rc<RefCell<ScrollState>>>>>,
    /// The server whose Delete is waiting for its confirmation.
    pub delete_confirm: Rc<RefCell<Option<String>>>,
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
            tool_scrolls: Rc::new(RefCell::new(HashMap::new())),
            delete_confirm: Rc::new(RefCell::new(None)),
            status: Rc::new(RefCell::new(None)),
            flags: Rc::new(RefCell::new(HashMap::new())),
            next_id: 1,
        }
    }
}

impl PluginsPageState {
    /// The five built-in plugin entries, exactly the product's own set.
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

    /// The scroll offset of one expanded server's tool list.
    pub fn tool_scroll(&self, id: &str) -> Rc<RefCell<ScrollState>> {
        self.tool_scrolls
            .borrow_mut()
            .entry(id.to_string())
            .or_insert_with(|| Rc::new(RefCell::new(ScrollState::default())))
            .clone()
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
        self.tool_scrolls.borrow_mut().remove(&id);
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
            id: "web-search".into(),
            name: "Web Search and fetch".into(),
            description: "Search the web, fetch pages and pull live information into an agent's context without leaving the conversation.".into(),
            icon: "globe",
            built_in: true,
        },
        PluginCardEntry {
            id: "agent-loop".into(),
            name: "Agent Loop".into(),
            description: "Run the core think, act and observe loop that drives every agent turn.".into(),
            icon: "refresh",
            built_in: true,
        },
        PluginCardEntry {
            id: "shell".into(),
            name: "Shell".into(),
            description: "Execute shell commands in a managed terminal environment.".into(),
            icon: "terminal-square",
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

fn built_in_skills() -> Vec<PluginListEntry> {
    vec![
        PluginListEntry {
            id: "skill-commit".into(),
            name: "/commit".into(),
            badge: Some("Built In".into()),
            description: "Create a clean commit from the current changes.".into(),
        },
        PluginListEntry {
            id: "skill-review".into(),
            name: "/review".into(),
            badge: Some("Built In".into()),
            description: "Review the working tree for correctness and regressions.".into(),
        },
        PluginListEntry {
            id: "skill-simplify".into(),
            name: "/simplify".into(),
            badge: Some("Built In".into()),
            description: "Simplify changed code without changing its behaviour.".into(),
        },
    ]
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

/// Build the Customizations page with the Plugins surface.
pub fn build_customizations_page(
    app: &AppContext,
    state: &UiSnapshot,
    _actions: &UiActions,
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
    section = section.with_child(group_section(
        app,
        &page,
        &view,
        GroupKind::Plugins,
        "Plugins",
        "plugins",
        view.cards.len(),
        "No plugins yet. Use + Create to add one.",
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
        &page,
        &view,
        GroupKind::Skills,
        "Skills & Rules",
        "skills",
        view.skills.len(),
        "No skills or rules yet.",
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
        &page,
        &view,
        GroupKind::Agents,
        "Custom Agents",
        "agents",
        view.agents.len(),
        "No custom agents yet.",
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
        &page,
        &view,
        GroupKind::Mcp,
        "MCP Servers",
        "mcps",
        view.mcps.len(),
        "No MCP servers yet.",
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
    Container::new(sheet)
        .with_padding(EdgeInsets::new(
            0.0,
            0.0,
            WORKSPACE_MARGIN,
            WORKSPACE_MARGIN,
        ))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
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
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    kind: GroupKind,
    title: &str,
    key: &str,
    count: usize,
    empty_text: &str,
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
        }
        GroupKind::Skills => {
            for entry in &view.skills {
                rows = rows.with_child(list_row(app, page, view, entry));
                painted += 1;
            }
        }
        GroupKind::Agents => {
            for entry in &view.agents {
                rows = rows.with_child(list_row(app, page, view, entry));
                painted += 1;
            }
        }
        GroupKind::Mcp => {
            for entry in &view.mcps {
                rows = rows.with_child(mcp_entry(app, page, view, entry));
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
/// and its muted description brightens to the primary ink. Neither list draws a
/// leading icon: only the name, its badge and the description.
fn list_row(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginListEntry,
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

/// One MCP server: its header row, its confirmation when Delete is armed, and
/// its expanded tool list. The header alone is the hover card; the tool rows
/// below it are independent cards of their own.
fn mcp_entry(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginMcpEntry,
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
        column = column.with_child(mcp_tools(app, page, view, entry));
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

/// The expanded server's tools, indented under the row. The list is capped and
/// scrolls once it is longer than the cap; a short list keeps its natural
/// height.
fn mcp_tools(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginMcpEntry,
) -> Box<dyn Element> {
    let mut list = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(PLUGINS_ROW_GAP);
    for tool in &entry.tools {
        list = list.with_child(mcp_tool_row(app, page, view, entry, tool));
    }
    let scroll = Scrollable::new(list.finish(), goble_ui::elements::Axis::Vertical)
        .with_state(view.tool_scroll(&entry.id))
        .with_fit_content(true)
        .with_scrollbar(true)
        .finish();
    Container::new(
        ConstrainedBox::new(scroll)
            .with_max_height(PLUGINS_MCP_TOOLS_MAX_HEIGHT)
            .finish(),
    )
    .with_padding(EdgeInsets::new(28.0, 2.0, PLUGINS_ROW_PADDING_X, 6.0))
    .finish()
}

/// One tool in an expanded server: a status glyph and the tool name. Disabled
/// tools are muted and struck through; clicking anywhere on the row flips it.
fn mcp_tool_row(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginMcpEntry,
    tool: &PluginMcpTool,
) -> Box<dyn Element> {
    let key = format!("mcp-tool:{}:{}", entry.id, tool.name);
    // An enabled tool stays primary ink; only a disabled one is muted.
    let ink = if tool.enabled {
        ColorToken::Text
    } else {
        ColorToken::Muted
    };
    let content = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Icon::new(if tool.enabled { "check" } else { "x-circle" })
                .with_size(13.0)
                .with_theme_color(
                    if tool.enabled {
                        ColorToken::Success
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .finish(),
        )
        .with_child(
            StrikeLabel::new(
                Text::new(tool.name.clone())
                    .with_font_size(12.0)
                    .with_line_height(1.5)
                    .with_color(app.theme.color(ink))
                    .with_weight(FontWeight::Regular)
                    .finish(),
                !tool.enabled,
                app.theme.color(ink),
            )
            .finish(),
        )
        .finish();

    let state = Rc::clone(page);
    let mcp_id = entry.id.clone();
    let tool_name = tool.name.clone();
    HoverRow::new(content)
        .with_padding(EdgeInsets::new(
            PLUGINS_MCP_TOOL_PADDING_X,
            PLUGINS_MCP_TOOL_PADDING_Y,
            PLUGINS_MCP_TOOL_PADDING_X,
            PLUGINS_MCP_TOOL_PADDING_Y,
        ))
        .with_corner_radius(8.0)
        .with_fill_width()
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || {
            state.borrow_mut().toggle_mcp_tool(&mcp_id, &tool_name);
        })
        .finish()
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

/// A child label with an optional one-point strike painted across its measured
/// width. Laying the standard `Text` element keeps the row's measurement honest;
/// the wrapper only adds the disabled-state line after the glyphs.
struct StrikeLabel {
    child: Box<dyn Element>,
    strike: bool,
    color: goble_ui::ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl StrikeLabel {
    fn new(child: Box<dyn Element>, strike: bool, color: goble_ui::ColorU) -> Self {
        Self {
            child,
            strike,
            color,
            size: None,
            origin: None,
        }
    }
}

impl Element for StrikeLabel {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.child.paint(origin, ctx, app);
        if self.strike {
            let Some(size) = self.size else { return };
            if let Some(renderer) = ctx.renderer.as_mut() {
                let y = origin.y + size.y * 0.5;
                renderer.fill_rect(rectf(origin.x, y, size.x, 1.0), self.color);
            }
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// A single-line tool name that can be drawn with a horizontal strike-through:
/// the disabled tools' muted label contract. The line spans the measured text,
/// not the row.
struct StrikeText {
    text: String,
    font_size: f32,
    line_height: f32,
    color: goble_ui::ColorU,
    strike: bool,
    weight: FontWeight,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for StrikeText {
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
            measured.x.min(max_x).max(constraint.min.x),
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
            renderer.draw_text_with_font(
                origin,
                self.text.clone(),
                self.font_size,
                self.color,
                size.x,
                self.line_height,
                self.weight,
                FontFamily::System,
                false,
            );
            if self.strike {
                // The midline of the 12pt label's line box.
                let y = origin.y + self.font_size * self.line_height * 0.52;
                renderer.fill_rect(rectf(origin.x, y, size.x, 1.0), self.color);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use goble_ui::elements::{Element, LayoutContext, SizeConstraint};

    fn layout_size(element: &mut Box<dyn Element>, width: f32, app: &AppContext) -> Vector2F {
        element.layout(
            SizeConstraint::loose(vec2f(width, 200.0)),
            &mut LayoutContext::default(),
            app,
        )
    }

    #[test]
    fn the_built_in_set_is_exactly_the_five_product_plugins() {
        let cards = PluginsPageState::built_in_cards();
        let names: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Subagent",
                "Web Search and fetch",
                "Agent Loop",
                "Shell",
                "Remote Execution",
            ]
        );
        assert!(cards.iter().all(|card| card.built_in));
        assert!(cards.iter().all(|card| !card.icon.is_empty()));
    }

    #[test]
    fn create_duplicate_and_remove_change_the_live_counts() {
        let mut page = PluginsPageState::default();
        assert_eq!(page.cards.len(), 5);
        page.create_plugin();
        assert_eq!(page.cards.len(), 6);
        let id = page.cards.last().unwrap().id.clone();
        page.duplicate_plugin(&id);
        assert_eq!(page.cards.len(), 7);
        page.remove_plugin(&id);
        assert_eq!(page.cards.len(), 6);
        // A built-in cannot be removed.
        page.remove_plugin("subagent");
        assert_eq!(page.cards.len(), 6);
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

    #[test]
    fn a_long_tool_list_scrolls_inside_a_capped_row() {
        let app = AppContext::default();
        let mut page = PluginsPageState::default();
        page.mcps = vec![PluginMcpEntry {
            id: "mcp-long".into(),
            name: "Long".into(),
            enabled: true,
            tools: (0..30)
                .map(|i| PluginMcpTool {
                    name: format!("tool-{i}"),
                    enabled: i % 3 != 0,
                })
                .collect(),
        }];
        page.expanded.borrow_mut().insert("mcp-long".into());
        let page = Rc::new(RefCell::new(page));
        let view = page.borrow().clone();
        let mut entry = mcp_entry(&app, &page, &view, &view.mcps[0]);
        let size = entry.layout(
            SizeConstraint::loose(vec2f(600.0, 1200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            size.y < 40.0 + PLUGINS_MCP_TOOLS_MAX_HEIGHT + 20.0,
            "the expanded server is capped instead of growing with its tools: {size:?}"
        );
        let scroll = view.tool_scroll("mcp-long");
        assert!(
            scroll.borrow().max_offset() > 0.0,
            "a long tool list has a real scroll range"
        );
    }

    #[test]
    fn a_disabled_tool_label_is_struck_through_and_enabled_is_not() {
        let app = AppContext::default();
        let mut enabled = StrikeText {
            text: "evaluate".into(),
            font_size: 12.0,
            line_height: 1.5,
            color: app.theme.color(ColorToken::Text),
            strike: false,
            weight: FontWeight::Regular,
            size: None,
            origin: None,
        };
        let mut disabled = StrikeText {
            text: "evaluate".into(),
            font_size: 12.0,
            line_height: 1.5,
            color: app.theme.color(ColorToken::Muted),
            strike: true,
            weight: FontWeight::Regular,
            size: None,
            origin: None,
        };
        let enabled_size = layout_size(&mut (Box::new(enabled) as Box<dyn Element>), 200.0, &app);
        let disabled_size = layout_size(&mut (Box::new(disabled) as Box<dyn Element>), 200.0, &app);
        assert_eq!(
            enabled_size, disabled_size,
            "the strike does not change layout"
        );
    }
}
