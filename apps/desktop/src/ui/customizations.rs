//! The sidebar's Customizations page: the Plugins surface.
//!
//! Customizations is its own full content page (not a Settings category), and
//! it hosts the Plugins inventory in the reference's layout: section headers
//! with count badges and a trailing `+ Create`, the two-column plugin card
//! grid, then the grouped Skills & Rules, Custom Agents and MCP Servers lists.
//!
//! The page uses the app's own sheet/card/row geometry and colour tokens. In
//! particular, a plugin card or a grouped row answers the pointer with the same
//! band, selected fill and text brightening as a sidebar conversation row; no
//! hover treatment is invented here.
//!
//! There is no plugin-management backend yet. The five built-in plugin cards
//! are the product's own entries, the grouped rows are built-in reference
//! data, and the local page state (create/duplicate/remove, collapse, hover,
//! selection) is real and survives the per-frame element rebuild because the
//! app owns it in [`UiState`](crate::state::UiState). A future host seam can
//! replace the builders' data source without redesigning the page.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use goble_ui::elements::interactive::{handle_mouse_event, InteractiveState};
use goble_ui::elements::text::measure_text;
use goble_ui::elements::{
    AppContext, Border, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element,
    EventContext, Fill, Flex, HoverRow, Icon, LayoutContext, MainAxisAlignment, MainAxisSize,
    PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuStyle, Rect,
    ScrollState, Scrollable, SizeConstraint, Spacer, Text, TopbarButton,
};
use goble_ui::event::DispatchedEvent;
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
/// The gap between the two card columns / the stacked cards.
pub const PLUGINS_CARD_GAP: f32 = 12.0;
/// The card and group-card corner radius: the app's standard 12.
pub const PLUGINS_RADIUS: f32 = 12.0;
/// The plugin card's content inset.
pub const PLUGINS_CARD_PADDING: f32 = 14.0;
/// A grouped row's content inset.
pub const PLUGINS_ROW_PADDING_X: f32 = 12.0;
pub const PLUGINS_ROW_PADDING_Y: f32 = 10.0;
/// The grouped card's inner gutter around its rows, so a row's rounded hover
/// band stays inside the card's own radius.
pub const PLUGINS_GROUP_PADDING: f32 = 4.0;
/// The icon tile on a plugin card.
pub const PLUGINS_ICON_TILE: f32 = 34.0;
/// The single-line description size and line box.
pub const PLUGINS_META_SIZE: f32 = 12.0;
pub const PLUGINS_META_LINE: f32 = 1.5;
/// The width below which the grid drops to one column.
pub const PLUGINS_TWO_COLUMN_MIN: f32 = 800.0;

/// The muted subtitle under the page title.
pub const PLUGINS_SUBTITLE: &str =
    "Manage the plugins, skills, agents and MCP servers available to your workspaces.";

/// One plugin card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginCardEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The DSH icon name this card draws. The icon mapping table lives in
    /// `docs/design/plugins.md`; every entry has one, so no card is iconless.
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
    pub icon: &'static str,
    pub description: String,
}

/// One MCP server row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginMcpEntry {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub tools_enabled: usize,
}

/// App-owned state for the Plugins page, shared by the per-frame builder.
///
/// The vectors are the page's live data. The `Rc` cells are the interaction
/// state the tree cannot own because it is rebuilt every frame: the menu open
/// flags (keyed by trigger), the hover cell (the row styling lags paint by one
/// frame exactly like the sidebar's rows), the selected row, the collapsed
/// sections and the scroll offset.
#[derive(Clone, Debug)]
pub struct PluginsPageState {
    pub cards: Vec<PluginCardEntry>,
    pub skills: Vec<PluginListEntry>,
    pub agents: Vec<PluginListEntry>,
    pub mcps: Vec<PluginMcpEntry>,
    pub selected: Rc<RefCell<Option<String>>>,
    pub hover: Rc<RefCell<Option<String>>>,
    pub collapsed: Rc<RefCell<HashSet<String>>>,
    pub scroll: Rc<RefCell<ScrollState>>,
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
            scroll: Rc::new(RefCell::new(ScrollState::default())),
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
            icon: if rule { "shield-lock" } else { "sparkle" },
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
            icon: "robot",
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
            tools_enabled: 0,
        });
        *self.status.borrow_mut() = Some("Created an MCP server entry.".into());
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
            icon: "sparkle",
            description: "Create a clean commit from the current changes.".into(),
        },
        PluginListEntry {
            id: "skill-review".into(),
            name: "/review".into(),
            badge: Some("Built In".into()),
            icon: "review-file",
            description: "Review the working tree for correctness and regressions.".into(),
        },
        PluginListEntry {
            id: "skill-simplify".into(),
            name: "/simplify".into(),
            badge: Some("Built In".into()),
            icon: "edit",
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
            icon: "search",
            description: "Read-only agent that searches the workspace and reports what it finds."
                .into(),
        },
        PluginListEntry {
            id: "agent-review".into(),
            name: "Review".into(),
            badge: Some("Built In".into()),
            icon: "shield-lock",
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
            tools_enabled: 12,
        },
        PluginMcpEntry {
            id: "mcp-filesystem".into(),
            name: "Filesystem".into(),
            enabled: true,
            tools_enabled: 8,
        },
    ]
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
    // like the Automations page; the grid collapses to one column before the
    // cards would have to squeeze their descriptions.
    let sidebar_width = if state.responsive.sidebar_shown(state.sidebar_visible) {
        state.sidebar_width * state.sidebar_fraction
    } else {
        0.0
    };
    let available =
        (state.window_size.x - sidebar_width - 2.0 * PLUGINS_PAGE_PADDING - WORKSPACE_MARGIN)
            .max(0.0);
    let content_width = available.clamp(PLUGINS_PAGE_MIN_WIDTH, PLUGINS_PAGE_MAX_WIDTH);
    let two_columns = content_width >= PLUGINS_TWO_COLUMN_MIN;

    let mut section = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(PLUGINS_SECTION_GAP);

    // The eyebrow names the surface the sidebar row opened; the title names
    // the inventory inside it.
    section = section.with_child(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(5.0)
            .with_child(
                Text::new("Customizations")
                    .with_font_size(11.0)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Text::new("Plugins")
                    .with_font_size(24.0)
                    .with_weight(FontWeight::Bold)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                ConstrainedBox::new(
                    Text::new(PLUGINS_SUBTITLE)
                        .with_font_size(13.0)
                        .with_line_height(1.5)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_max_width(620.0)
                .finish(),
            )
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
    let plugin_create = create_menu(
        app,
        &page,
        "plugins",
        vec![PopupMenuItem::new("New plugin")
            .with_icon("plus")
            .with_description("Add a custom plugin to this page")],
    );
    section = section.with_child(section_header(
        section_title(app, "Plugins", view.cards.len()),
        Some(plugin_create),
    ));
    section = section.with_child(plugin_grid(app, &page, &view, two_columns));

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
    // The content column is the grid's budget: the padding is outside the
    // ConstrainedBox, so the two-column decision above and the layout agree.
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

/// The two-column plugin card grid. A narrow column stacks the cards.
fn plugin_grid(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    two_columns: bool,
) -> Box<dyn Element> {
    if view.cards.is_empty() {
        return empty_panel(app, "No plugins yet. Use + Create to add one.");
    }

    let mut rows = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(PLUGINS_CARD_GAP);
    if two_columns {
        for pair in view.cards.chunks(2) {
            let mut row = Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(PLUGINS_CARD_GAP);
            for card in pair {
                row = row.with_child(
                    goble_ui::elements::Expanded::new(plugin_card(app, page, view, card)).finish(),
                );
            }
            if pair.len() == 1 {
                row = row.with_child(
                    goble_ui::elements::Expanded::new(goble_ui::elements::Empty::new().finish())
                        .finish(),
                );
            }
            rows = rows.with_child(row.finish());
        }
    } else {
        for card in &view.cards {
            rows = rows.with_child(plugin_card(app, page, view, card));
        }
    }
    rows.finish()
}

/// One plugin card: icon tile, name + badge, one clipped muted description and
/// a kebab menu. The card paints its own fill/border so hover and selection can
/// use the app's two band tokens without a second casing.
fn plugin_card(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    card: &PluginCardEntry,
) -> Box<dyn Element> {
    let key = format!("plugin:{}", card.id);
    let selected = view.is_selected(&key);
    let hovered = view.is_hovered(&key);
    let bright = selected || hovered;
    let menu_flag = page.borrow().flag(format!("card-menu:{}", card.id));
    let menu_open = *menu_flag.borrow();

    let icon = Container::new(
        Icon::new(card.icon)
            .with_size(18.0)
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
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_corner_radius(10.0)
    .with_padding(EdgeInsets::uniform(8.0))
    .finish();

    let name = Text::new(card.name.clone())
        .with_font_size(14.0)
        .with_weight(FontWeight::Medium)
        .with_theme_color(ColorToken::Text, app)
        .with_max_lines(1)
        .finish();
    let mut name_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(name);
    if card.built_in {
        name_row = name_row.with_child(name_badge(app, "Built In"));
    }

    // The description is one line by contract: it is measured against infinity
    // and clipped to the text column, so a long sentence never wraps or grows
    // the card.
    let description = SingleLineText {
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
    .finish();

    let text = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(3.0)
        .with_child(name_row.finish())
        .with_child(description)
        .finish();

    let dots = TopbarButton::new(
        Icon::new("dots-horizontal")
            .with_size(16.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(24.0)
    .with_corner_radius(6.0)
    .finish();

    let duplicate = {
        let page = Rc::clone(page);
        let id = card.id.clone();
        PopupMenuItem::new("Duplicate")
            .with_icon("copy")
            .with_description("Create an editable copy")
            .with_on_select(move || page.borrow_mut().duplicate_plugin(&id))
    };
    let remove = if card.built_in {
        PopupMenuItem::new("Remove")
            .with_icon("trash-02")
            .disabled()
            .with_description("Built In plugins cannot be removed")
    } else {
        let page = Rc::clone(page);
        let id = card.id.clone();
        PopupMenuItem::new("Remove")
            .with_icon("trash-02")
            .with_on_select(move || page.borrow_mut().remove_plugin(&id))
    };
    let menu = PopupMenu::new(dots, vec![duplicate, remove])
        .with_open(menu_flag)
        .with_position(PopupMenuPosition::BelowEnd)
        .with_style(PopupMenuStyle::popover())
        .finish();

    let content = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(12.0)
            .with_child(icon)
            .with_child(goble_ui::elements::Expanded::new(text).finish())
            .with_child(menu)
            .finish(),
    )
    .with_padding(EdgeInsets::uniform(PLUGINS_CARD_PADDING))
    .finish();

    let state = Rc::clone(page);
    let id = key.clone();
    PluginCard {
        hover_key: Some((view.hover.clone(), key)),
        content,
        selected,
        menu_open,
        on_click: Rc::new(RefCell::new(move || state.borrow().select(&id))),
        state: InteractiveState::default(),
        size: None,
        origin: None,
    }
    .finish()
}

enum GroupKind {
    Skills,
    Agents,
    Mcp,
}

/// One grouped list section. The header carries the chevron, title, count and
/// `+ Create`; the rows sit in a standard bordered group card.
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
    let collapsed = view.is_collapsed(key);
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
    let header = section_header(leading, Some(create));

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(10.0)
        .with_child(header);
    if collapsed {
        return column.finish();
    }

    let mut rows = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(0.0);
    let mut painted = 0usize;
    match kind {
        GroupKind::Skills => {
            for entry in &view.skills {
                if painted > 0 {
                    rows = rows.with_child(row_rule(app));
                }
                rows = rows.with_child(list_row(app, page, view, entry));
                painted += 1;
            }
        }
        GroupKind::Agents => {
            for entry in &view.agents {
                if painted > 0 {
                    rows = rows.with_child(row_rule(app));
                }
                rows = rows.with_child(list_row(app, page, view, entry));
                painted += 1;
            }
        }
        GroupKind::Mcp => {
            for entry in &view.mcps {
                if painted > 0 {
                    rows = rows.with_child(row_rule(app));
                }
                rows = rows.with_child(mcp_row(app, page, view, entry));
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

    let card = Container::new(rows.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(PLUGINS_RADIUS)
        .with_padding(EdgeInsets::uniform(PLUGINS_GROUP_PADDING))
        .finish();
    column = column.with_child(card);
    column.finish()
}

fn empty_panel(app: &AppContext, copy: &str) -> Box<dyn Element> {
    Container::new(
        Text::new(copy.to_string())
            .with_font_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(PLUGINS_RADIUS)
    .with_padding(EdgeInsets::uniform(16.0))
    .finish()
}

fn row_rule(app: &AppContext) -> Box<dyn Element> {
    Container::new(Rect::new().with_size(vec2f(1.0, 1.0)).finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Border)))
        .finish()
}

/// A Skills & Rules / Custom Agents row. Its hover band and selected fill use
/// exactly the sidebar conversation row's `Hover` / `Selected` tokens, and the
/// muted description brightens to the primary ink under the pointer.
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

    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Icon::new(entry.icon)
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
            Text::new(entry.name.clone())
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        );
    let mut row = row;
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
        .with_corner_radius(10.0)
        .with_selected(selected)
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || state.borrow().select(&id))
        .finish()
}

/// An MCP server row: status dot, name and the enabled-tool count.
fn mcp_row(
    app: &AppContext,
    page: &Rc<RefCell<PluginsPageState>>,
    view: &PluginsPageState,
    entry: &PluginMcpEntry,
) -> Box<dyn Element> {
    let key = format!("mcp:{}", entry.id);
    let selected = view.is_selected(&key);
    let hovered = view.is_hovered(&key);
    let _ = selected || hovered;
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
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
        .with_child(Spacer::new().finish())
        .with_child(
            Text::new(format!("{} tools enabled", entry.tools_enabled))
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();

    let state = Rc::clone(page);
    let id = key.clone();
    HoverRow::new(row)
        .with_padding(EdgeInsets::new(
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
            PLUGINS_ROW_PADDING_X,
            PLUGINS_ROW_PADDING_Y,
        ))
        .with_corner_radius(10.0)
        .with_selected(selected)
        .with_hover_key(view.hover.clone(), key)
        .with_on_click(move || state.borrow().select(&id))
        .finish()
}

/// A plugin card element: paints the card casing, then the app's hover or
/// selected band, then its content. The band and the selected fill are the same
/// tokens the sidebar conversation rows use.
struct PluginCard {
    hover_key: Option<(Rc<RefCell<Option<String>>>, String)>,
    content: Box<dyn Element>,
    selected: bool,
    menu_open: bool,
    on_click: Rc<RefCell<dyn FnMut()>>,
    state: InteractiveState,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for PluginCard {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.content.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(bounds);
        if let Some((cell, key)) = &self.hover_key {
            let mut cell = cell.borrow_mut();
            if hovered {
                *cell = Some(key.clone());
            } else if cell.as_deref() == Some(key.as_str()) {
                *cell = None;
            }
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            let fill = if self.selected || self.menu_open {
                app.theme.color(ColorToken::Selected)
            } else if hovered {
                app.theme.color(ColorToken::Hover)
            } else {
                app.theme.color(ColorToken::Surface)
            };
            renderer.fill_rounded_rect(bounds, fill, PLUGINS_RADIUS);
            renderer.stroke_rect(
                bounds,
                app.theme.color(ColorToken::Border),
                1.0,
                PLUGINS_RADIUS,
            );
        }
        self.content.paint(origin, ctx, app);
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
        if self.content.dispatch_event(event, ctx, app) {
            return true;
        }
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let callback = Rc::clone(&self.on_click);
        let mut run = move || (callback.borrow_mut())();
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut run)
    }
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
    fn a_long_description_does_not_grow_the_card() {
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
        let mut short_card = plugin_card(&app, &page, &view, &short);
        let mut long_card = plugin_card(&app, &page, &view, &long);
        let short_size = layout_size(&mut short_card, 300.0, &app);
        let long_size = layout_size(&mut long_card, 300.0, &app);
        assert_eq!(short_size.x, long_size.x);
        assert_eq!(
            short_size.y, long_size.y,
            "the one-line description is clipped, not wrapped"
        );
        assert!(short_size.y < 100.0, "the card keeps its compact height");
    }
}
