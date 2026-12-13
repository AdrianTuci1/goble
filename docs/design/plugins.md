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
| MCP chip height (`PLUGINS_MCP_CHIP_HEIGHT`) | **26**, fully rounded (radius = height / 2) |
| MCP chip horizontal inset (`PLUGINS_MCP_CHIP_PADDING_X`) | **10** |
| MCP chip gap (`PLUGINS_MCP_CHIP_GAP`) | **8**, both horizontal and vertical |
| MCP chip width cap (`PLUGINS_MCP_CHIP_MAX_WIDTH`) | **280**; longer names ellipsize inside the pill |
| MCP flow left inset (`PLUGINS_MCP_TOOLS_INSET_LEFT`) | **28**, aligning the chips under the server name |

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

- **Skills & Rules** rows: the skill's declared icon, slash-name, the
  **Built In** badge, then the one-line description. The section is not page
  data: it lists the sixteen skills compiled into
  `crates/goble-core/assets/bundled/skills/`, the same catalog the harness
  materializes into `~/.goble/bundled/skills` on first run. A user skill of the
  same name overrides the bundled procedure in the agent catalog; the shipped
  list still shows the built-in it replaces.
- **Custom Agents** rows: agent name, badge and description only — no leading
  icon.
- **MCP Servers** rows: a status dot (green when enabled, muted otherwise),
  the server name, `N tools enabled` / `N tools disabled` **immediately after
  the name**, a status chip and disclosure chevron. Clicking the row expands its
  tools. The kebab is the only trailing control and it exists only under the
  pointer; no kebab is drawn at rest.

### The sixteen bundled skills

| Name | Icon | One-line description |
| --- | --- | --- |
| `/octomus-customizations` | `sliders-two` | How skills, rules, plugins, hooks and MCP servers customize Octomus. |
| `/octomus-guide` | `info` | Guide to Octomus CLI, desktop, slash commands, keys and customizations. |
| `/automation` | `clock` | Create and manage scheduled background automations. |
| `/conversations` | `message-chat-square` | Create, list, organize and delete conversations over the local API. |
| `/document-deliverables` | `file-markdown` | Create and verify xlsx, docx, pptx and PDF deliverables. |
| `/generative-ui` | `sparkle` | Build rich HTML artifacts and inline widgets for chat. |
| `/mcp-app-development` | `plug` | Build MCP servers that render interactive UI in Octomus. |
| `/migrate-agent-settings` | `download` | Import MCP servers, skills, commands, agents and rules from other tools. |
| `/migrate-workflows` | `workflow` | Migrate legacy workflow files to Octomus skills. |
| `/permissioned-github` | `github` | Work with GitHub and request the permissions a task needs. |
| `/plugin` | `apps-add` | Manage, enable and author Octomus plugins. |
| `/run-workflow` | `layers-three-01` | Run multi-agent Rhai workflows with phases, fan-out and budgets. |
| `/swarm` | `users-02` | Coordinate a swarm of agents over a shared message board. |
| `/swarm-monitor` | `activity` | Watch a swarm for stalls and wake the member who can unstick it. |
| `/swarm-pane` | `overview` | Write the coordinator plan the Swarm Overview reads. |
| `/swarm-narrator` | `eye` | Maintain the narrator's view.json for the Swarm Overview. |

The count pill beside **Skills & Rules** is the catalog length: **16** at first
run, plus any user-created skills. The rows are flat like every other list; the
icon and text share one origin so hovering never shifts the row.

### MCP tools and kebab

An expanded server draws its tools as **rounded pill chips in a wrapping flow**
across the card's full width: multiple chips per run, never a vertical list and
never a checkmark/status column. Each chip is a dark `SurfaceRaised` pill with a
1 pt `Border` outline and the tool name in **mono**; the flow uses one 8 pt gap
horizontally and vertically. Long names are ellipsized inside the pill (the chip
also clips its label), so they never break the pill shape or grow the row. Click
a chip to toggle it: enabled chips keep the primary ink; disabled chips are
muted and carry a horizontal strike through the label. A chip under the pointer
gets a distinct `Selected` fill and a brighter border. The expanded card grows
with as many chip runs as the server needs — there is no inner scroll cap, so a
26-tool server (the Blender fixture in the preview generator) shows all of its
pills and the page scrolls instead.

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

## Plugin settings surfaces

Four settings entries sit in the Plugins inventory, after their matching plugin
row: **Search mode** (after Web Search and fetch), **Agent loop** (after Agent
Loop), **Shell limits** (after Shell) and **Subagent limits** (after the last
built-in). Each entry shows the stored value on its right and a chevron.

Clicking an entry stacks a full surface over the Plugins page, using the same
chrome as Subagent limits: **Back** and a `Plugins / <name>` breadcrumb at the
top, the surface title and description, one bordered settings card, and
`Reset` / `Save` below the card, right-aligned. Back and Escape return to the
Plugins page exactly where it was (scroll, hover, selection and unsaved drafts
are kept), and only one surface is open at a time.

| Surface | Controls | Default | Persisted keys |
| --- | --- | --- | --- |
| **Search** | One select: Automatic, API, Model server-side search. The hint and the active-mode line explain the selection. Selecting writes immediately. | Automatic | `[app] web_search_mode` |
| **Agent loop** | One integer: **Parallel tool calls**. | 10 | `[app] parallel_tool_calls` |
| **Shell** | **Command timeout (ms)** — "How long one command may run before it is terminated." — and **Output cap per stream (bytes)**. | 60000 / 64000 | `[app] shell_command_timeout_ms`, `[app] shell_output_cap_bytes` |
| **Subagent limits** | **Maximum recursion depth** and **Subagent parallelism limit**. | 1 / 8 | `[app] max_subagent_depth`, `[app] subagent_parallelism` |

All numeric inputs are integer-only, validated inline, and Save is disabled
while any value is empty or out of range. The runtime reads the same keys when
it builds a turn: the search mode chooses the web-search route, the agent-loop
cap bounds each parallel-safe tool batch, and the shell bounds are applied by
the command runner (and by the pane route) to the timeout and to each output
stream separately.

## Previews

All sheets are dark + light and rendered at 2× from the real tree.

| Scene | Dark | Light |
| --- | --- | --- |
| Title only (large heading, no tagline) | [`plugins-title-dark.png`](previews/plugins-title-dark.png) | [`plugins-title-light.png`](previews/plugins-title-light.png) |
| Full page at rest (all rows flat, no cards) | [`plugins-page-dark.png`](previews/plugins-page-dark.png) | [`plugins-page-light.png`](previews/plugins-page-light.png) |
| Full page with all sixteen bundled skills visible | [`plugins-skills-builtins-dark.png`](previews/plugins-skills-builtins-dark.png) | [`plugins-skills-builtins-light.png`](previews/plugins-skills-builtins-light.png) |
| Plugins section collapsed (chevron + count) | [`plugins-collapsed-dark.png`](previews/plugins-collapsed-dark.png) | [`plugins-collapsed-light.png`](previews/plugins-collapsed-light.png) |
| Hover on the Subagent plugin row | [`plugins-hover-plugin-dark.png`](previews/plugins-hover-plugin-dark.png) | [`plugins-hover-plugin-light.png`](previews/plugins-hover-plugin-light.png) |
| Hover on the `/octomus-guide` Skills & Rules row (bundled icon) | [`plugins-hover-skill-dark.png`](previews/plugins-hover-skill-dark.png) | [`plugins-hover-skill-light.png`](previews/plugins-hover-skill-light.png) |
| Hover on the Explore Custom Agents row (no leading icon) | [`plugins-hover-agent-dark.png`](previews/plugins-hover-agent-dark.png) | [`plugins-hover-agent-light.png`](previews/plugins-hover-agent-light.png) |
| Hover on the Browser MCP Servers row | [`plugins-hover-mcp-dark.png`](previews/plugins-hover-mcp-dark.png) | [`plugins-hover-mcp-light.png`](previews/plugins-hover-mcp-light.png) |
| Browser MCP expanded: enabled + disabled (struck) tool pills | [`plugins-mcp-expanded-dark.png`](previews/plugins-mcp-expanded-dark.png) | [`plugins-mcp-expanded-light.png`](previews/plugins-mcp-expanded-light.png) |
| 26-tool Blender server: wrapping chips, enabled/disabled mix | [`plugins-mcp-chips-dark.png`](previews/plugins-mcp-chips-dark.png) | [`plugins-mcp-chips-light.png`](previews/plugins-mcp-chips-light.png) |
| A tool chip under the pointer | [`plugins-mcp-chip-hover-dark.png`](previews/plugins-mcp-chip-hover-dark.png) | [`plugins-mcp-chip-hover-light.png`](previews/plugins-mcp-chip-hover-light.png) |
| 26-tool chip flow at a narrow width | [`plugins-mcp-chips-narrow-dark.png`](previews/plugins-mcp-chips-narrow-dark.png) | [`plugins-mcp-chips-narrow-light.png`](previews/plugins-mcp-chips-narrow-light.png) |
| Hover-only MCP kebab on the Browser row | [`plugins-mcp-kebab-dark.png`](previews/plugins-mcp-kebab-dark.png) | [`plugins-mcp-kebab-light.png`](previews/plugins-mcp-kebab-light.png) |
| MCP kebab popover: Restart, Disable, Delete | [`plugins-mcp-menu-dark.png`](previews/plugins-mcp-menu-dark.png) | [`plugins-mcp-menu-light.png`](previews/plugins-mcp-menu-light.png) |
| Narrow width: the same single-column lists | [`plugins-narrow-dark.png`](previews/plugins-narrow-dark.png) | [`plugins-narrow-light.png`](previews/plugins-narrow-light.png) |
| Search entry / surface / API / Model / Back | [`plugins-search-entry-dark.png`](previews/plugins-search-entry-dark.png), [`plugins-search-surface-dark.png`](previews/plugins-search-surface-dark.png), [`plugins-search-api-dark.png`](previews/plugins-search-api-dark.png), [`plugins-search-model-dark.png`](previews/plugins-search-model-dark.png), [`plugins-search-back-dark.png`](previews/plugins-search-back-dark.png) | [`plugins-search-entry-light.png`](previews/plugins-search-entry-light.png), [`plugins-search-surface-light.png`](previews/plugins-search-surface-light.png), [`plugins-search-api-light.png`](previews/plugins-search-api-light.png), [`plugins-search-model-light.png`](previews/plugins-search-model-light.png), [`plugins-search-back-light.png`](previews/plugins-search-back-light.png) |
| Agent loop entry / 10 / 4 / validation / Back | [`plugins-agent-loop-entry-dark.png`](previews/plugins-agent-loop-entry-dark.png), [`plugins-agent-loop-surface-dark.png`](previews/plugins-agent-loop-surface-dark.png), [`plugins-agent-loop-changed-dark.png`](previews/plugins-agent-loop-changed-dark.png), [`plugins-agent-loop-validation-dark.png`](previews/plugins-agent-loop-validation-dark.png), [`plugins-agent-loop-back-dark.png`](previews/plugins-agent-loop-back-dark.png) | [`plugins-agent-loop-entry-light.png`](previews/plugins-agent-loop-entry-light.png), [`plugins-agent-loop-surface-light.png`](previews/plugins-agent-loop-surface-light.png), [`plugins-agent-loop-changed-light.png`](previews/plugins-agent-loop-changed-light.png), [`plugins-agent-loop-validation-light.png`](previews/plugins-agent-loop-validation-light.png), [`plugins-agent-loop-back-light.png`](previews/plugins-agent-loop-back-light.png) |
| Shell entry / defaults / changed / validation / Back | [`plugins-shell-limits-entry-dark.png`](previews/plugins-shell-limits-entry-dark.png), [`plugins-shell-limits-surface-dark.png`](previews/plugins-shell-limits-surface-dark.png), [`plugins-shell-limits-changed-dark.png`](previews/plugins-shell-limits-changed-dark.png), [`plugins-shell-limits-validation-dark.png`](previews/plugins-shell-limits-validation-dark.png), [`plugins-shell-limits-back-dark.png`](previews/plugins-shell-limits-back-dark.png) | [`plugins-shell-limits-entry-light.png`](previews/plugins-shell-limits-entry-light.png), [`plugins-shell-limits-surface-light.png`](previews/plugins-shell-limits-surface-light.png), [`plugins-shell-limits-changed-light.png`](previews/plugins-shell-limits-changed-light.png), [`plugins-shell-limits-validation-light.png`](previews/plugins-shell-limits-validation-light.png), [`plugins-shell-limits-back-light.png`](previews/plugins-shell-limits-back-light.png) |

The full-page and narrow shots show the long Subagent/Web Search descriptions
clipped to one line inside their row; the row's measured height is unchanged by
description length. Each hover sheet is the same page with the pointer over one
row, so the single independent band and brightened meta line can be compared
with the conversation rows in the same frame's sidebar. The expanded MCP sheets
show mono pills wrapping across the card: the Browser sheet shows both enabled
and muted, struck-through disabled tools, while the Blender sheets exercise a
26-tool flow with the enabled/disabled mix at wide and narrow widths and a
pointer over one chip. The menu sheet shows the Restart / Enable-Disable /
Delete popover and the hover-only kebab that opened it.
