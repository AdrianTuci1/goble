# Customizations → Plugins

The Customizations page hosts the Plugins inventory. It is built by
`apps/desktop/src/ui/customizations.rs` and mounted by the real `RootView`
behind the sidebar's **Customizations** row, so the previews show the product
page (and the product sidebar), not a web mock.

Generator: `apps/desktop/examples/plugins_preview.rs`
Run: `cargo run -p goble-app --example plugins_preview`

## Layout

The page header is a single **24 pt bold "Customizations"** heading with no
eyebrow, tagline or subtitle.

| Part | Value |
| --- | --- |
| Page inset (`PLUGINS_PAGE_PADDING`) | **32** |
| Page content cap (`PLUGINS_PAGE_MAX_WIDTH`) | **1040** |
| Section gap (`PLUGINS_SECTION_GAP`) | **30** |
| Hover card radius (`PLUGINS_RADIUS`) | **12** (the sidebar conversation row's band) |
| Row gap (`PLUGINS_ROW_GAP`) | **2** between the independent flat rows |
| Row content inset (`PLUGINS_ROW_PADDING_X` / `_Y`) | **12 × 10** |
| Description type | **12 pt**, one line, clipped (no wrap, no row growth) |
| Expanded MCP tools cap (`PLUGINS_MCP_TOOLS_MAX_HEIGHT`) | **196**; a longer list scrolls inside the row |
| MCP tool row inset (`PLUGINS_MCP_TOOL_PADDING_X` / `_Y`) | **8 × 5** |

A section header is an **16 pt semibold** title, a muted count pill, and a
trailing **`+ Create`** menu. **Every** section — Plugins included — carries a
chevron before the title; clicking anywhere on the chevron/title/count folds the
section and updates the chevron (`chevron-down` ↔ `chevron-right`).

## Plugin list rows

The plugin section is a collapsible list, not a grid: every entry is one
full-width row with the same height, inset and spacing as Skills & Rules,
Custom Agents and MCP Servers. A row is
`icon | name + Built In badge | one-line muted description`. It has no kebab.
Clicking the row selects it. The five shipped entries are exactly:

| Entry | DSH icon name | Asset | Notes |
| --- | --- | --- | --- |
| **Subagent** | `agentmode` | [`agentmode.svg`](../../crates/goble-ui/assets/icons/agentmode.svg) | Built In |
| **Web Search and fetch** | `globe` | [`globe.svg`](../../crates/goble-ui/assets/icons/globe.svg) | Built In; long description exercises clipping |
| **Agent Loop** | `refresh` | [`refresh.svg`](../../crates/goble-ui/assets/icons/refresh.svg) | Built In |
| **Shell** | `terminal-square` | [`terminal-square.svg`](../../crates/goble-ui/assets/icons/terminal-square.svg) | Built In |
| **Remote Execution** | `cloud` | [`cloud.svg`](../../crates/goble-ui/assets/icons/cloud.svg) | Built In |

These are logical `Icon` names resolved by
`crates/goble-ui/src/elements/icon.rs`; the row stores the logical name, so a
final icon can be swapped by changing the mapping/asset in one place without
touching the page layout. Every plugin row has an icon. The
reference's extra entries (Gemini API, Google Antigravity SDK, Swarm) are
deliberately **not** rendered.

A row at rest draws **no fill, border or casing**; under the pointer it becomes
the sidebar conversation row's 12 pt rounded `Hover` card. Rows are independent
flat items, never one shared panel. `+ Create` → **New plugin** appends a
custom row and the count follows.

## Grouped lists

- **Skills & Rules** rows: slash-name (`/commit`, `/review`, `/simplify`),
  the **Built In** badge, then the one-line description. There is no leading
  icon and no other element in the row.
- **Custom Agents** rows: agent name, badge and description only — no leading
  icon.
- **MCP Servers** rows: a status dot (green when enabled, muted otherwise),
  the server name, `N tools enabled` / `N tools disabled` **immediately after
  the name**, a status chip and disclosure chevron. Clicking the row expands its
  tools. The kebab is the only trailing control and it exists only under the
  pointer; no kebab is drawn at rest.

### MCP tools and kebab

An expanded server lists its tools as indented rows. Each row has a state glyph
and the tool name: enabled tools are normal ink with a check; disabled tools are
muted and drawn with a horizontal strike-through. Clicking a tool toggles it and
the header's count follows the live state. A list longer than
`PLUGINS_MCP_TOOLS_MAX_HEIGHT` scrolls inside the row instead of stretching the
page.

The three-vertical-dots kebab at the row's trailing end is built only while the
row is hovered (an open menu keeps its trigger). It opens the standard popover:
**Restart**, **Enable** / **Disable**, **Delete**. Restart reports a status line,
Enable/Disable flips the server (a disabled server reports `N tools disabled`),
and Delete first shows an inline confirmation — the server is removed only when
that confirmation's destructive action is pressed.

Each group's header count is its row count. Every group has `+ Create`
(`New skill` / `New rule`, `New custom agent`, `New MCP server`) and an honest
empty state when it has no rows. Rows are independent flat items: no group
background, border, divider or shared panel.

## Hover and selection

Plugin rows, MCP headers and grouped rows do not invent a hover treatment. They
reuse the sidebar conversation row's rule exactly:

- at rest: nothing is painted — no fill, border, divider or group panel;
- pointer band: `ColorToken::Hover`, the sidebar row's full-card 12 pt band;
- only the row under the pointer gains a card; one row at a time;
- the band is painted without changing the row geometry, so rows never shift;
- selected/current: `ColorToken::Selected`, which wins over the pointer band;
- ink: the title stays primary `Text`; the muted secondary line brightens from
  `Muted` to `Text` under the pointer/selection (the row's one-frame hover cell
  is shared with the app, exactly like the sidebar rows).

## Previews

All sheets are dark + light and rendered at 2× from the real tree.

| Scene | Dark | Light |
| --- | --- | --- |
| Title only (large heading, no tagline) | [`plugins-title-dark.png`](previews/plugins-title-dark.png) | [`plugins-title-light.png`](previews/plugins-title-light.png) |
| Full page at rest (all rows flat, no cards) | [`plugins-page-dark.png`](previews/plugins-page-dark.png) | [`plugins-page-light.png`](previews/plugins-page-light.png) |
| Plugins section collapsed (chevron + count) | [`plugins-collapsed-dark.png`](previews/plugins-collapsed-dark.png) | [`plugins-collapsed-light.png`](previews/plugins-collapsed-light.png) |
| Hover on the Subagent plugin row | [`plugins-hover-plugin-dark.png`](previews/plugins-hover-plugin-dark.png) | [`plugins-hover-plugin-light.png`](previews/plugins-hover-plugin-light.png) |
| Hover on the `/commit` Skills & Rules row (no leading icon) | [`plugins-hover-skill-dark.png`](previews/plugins-hover-skill-dark.png) | [`plugins-hover-skill-light.png`](previews/plugins-hover-skill-light.png) |
| Hover on the Explore Custom Agents row (no leading icon) | [`plugins-hover-agent-dark.png`](previews/plugins-hover-agent-dark.png) | [`plugins-hover-agent-light.png`](previews/plugins-hover-agent-light.png) |
| Hover on the Browser MCP Servers row | [`plugins-hover-mcp-dark.png`](previews/plugins-hover-mcp-dark.png) | [`plugins-hover-mcp-light.png`](previews/plugins-hover-mcp-light.png) |
| Browser MCP expanded: enabled + disabled (struck) tools | [`plugins-mcp-expanded-dark.png`](previews/plugins-mcp-expanded-dark.png) | [`plugins-mcp-expanded-light.png`](previews/plugins-mcp-expanded-light.png) |
| Hover-only MCP kebab on the Browser row | [`plugins-mcp-kebab-dark.png`](previews/plugins-mcp-kebab-dark.png) | [`plugins-mcp-kebab-light.png`](previews/plugins-mcp-kebab-light.png) |
| MCP kebab popover: Restart, Disable, Delete | [`plugins-mcp-menu-dark.png`](previews/plugins-mcp-menu-dark.png) | [`plugins-mcp-menu-light.png`](previews/plugins-mcp-menu-light.png) |
| Narrow width: the same single-column lists | [`plugins-narrow-dark.png`](previews/plugins-narrow-dark.png) | [`plugins-narrow-light.png`](previews/plugins-narrow-light.png) |
| Icon mapping sheet | [`plugins-icon-map-dark.png`](previews/plugins-icon-map-dark.png) | [`plugins-icon-map-light.png`](previews/plugins-icon-map-light.png) |

The full-page and narrow shots show the long Subagent/Web Search descriptions
clipped to one line inside their row; the row's measured height is unchanged by
description length. Each hover sheet is the same page with the pointer over one
row, so the single independent band and brightened meta line can be compared
with the conversation rows in the same frame's sidebar. The expanded MCP sheet
shows both enabled tools and muted, struck-through disabled tools inside the
scroll cap; the menu sheet shows the Restart / Enable-Disable / Delete popover
and the hover-only kebab that opened it.
