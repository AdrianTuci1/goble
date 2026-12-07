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
| Two-column threshold (`PLUGINS_TWO_COLUMN_MIN`) | **800** content points; below it the cards stack |
| Section gap (`PLUGINS_SECTION_GAP`) | **30** |
| Card gap (`PLUGINS_CARD_GAP`) | **12** |
| Hover card radius (`PLUGINS_RADIUS`) | **12** (the sidebar conversation row's band) |
| Card content inset (`PLUGINS_CARD_PADDING`) | **14** |
| Row gap (`PLUGINS_ROW_GAP`) | **2** between the independent flat rows |
| Row content inset (`PLUGINS_ROW_PADDING_X` / `_Y`) | **12 × 10** |
| Description type | **12 pt**, one line, clipped (no wrap, no card growth) |

A section header is an **16 pt semibold** title, a muted count pill, and a
trailing **`+ Create`** menu. The three list sections also carry a chevron
before the title; clicking anywhere on the chevron/title/count folds the
section and updates the chevron (`chevron-down` ↔ `chevron-right`). The plugin
section has no chevron.

## Plugin cards

The plugin section's header count is the number of cards. The five shipped
entries are exactly:

| Card | DSH icon name | Asset | Notes |
| --- | --- | --- | --- |
| **Subagent** | `agentmode` | [`agentmode.svg`](../../crates/goble-ui/assets/icons/agentmode.svg) | Built In |
| **Web Search and fetch** | `globe` | [`globe.svg`](../../crates/goble-ui/assets/icons/globe.svg) | Built In; long description exercises clipping |
| **Agent Loop** | `refresh` | [`refresh.svg`](../../crates/goble-ui/assets/icons/refresh.svg) | Built In |
| **Shell** | `terminal-square` | [`terminal-square.svg`](../../crates/goble-ui/assets/icons/terminal-square.svg) | Built In |
| **Remote Execution** | `cloud` | [`cloud.svg`](../../crates/goble-ui/assets/icons/cloud.svg) | Built In |

These are logical `Icon` names resolved by
`crates/goble-ui/src/elements/icon.rs`; the card stores the logical name, so a
final icon can be swapped by changing the mapping/asset in one place without
touching the page layout. Every card has an icon (no iconless cards). The
reference's extra entries (Gemini API, Google Antigravity SDK, Swarm) are
deliberately **not** rendered.

A card is `icon tile | name + Built In badge | one-line muted description |
kebab`. At rest the card draws **no fill, border or casing**; under the pointer
it becomes the sidebar conversation row's 12 pt rounded `Hover` card. The
two-column grid holds independent per-cell cards, never one shared panel around
several rows. The kebab opens the shared popover menu: **Duplicate** (creates
an editable custom card) and **Remove** (enabled only for custom cards; Built
In cards keep the row disabled with the reason). `+ Create` → **New plugin**
adds a custom card and the count follows.

## Grouped lists

- **Skills & Rules** rows: slash-name (`/commit`, `/review`, `/simplify`),
  the **Built In** badge, then the one-line description. There is no leading
  icon and no other element in the row.
- **Custom Agents** rows: leading icon, agent name, badge, description.
- **MCP Servers** rows: a status dot (green when enabled, muted otherwise),
  the server name, and `N tools enabled` at the trailing edge.

Each group's header count is its row count. Every group has `+ Create`
(`New skill` / `New rule`, `New custom agent`, `New MCP server`) and an honest
empty state when it has no rows. Rows are independent flat items: no group
background, border, divider or shared panel.

## Hover and selection

Plugin cards and grouped rows do not invent a hover treatment. They reuse the
sidebar conversation row's rule exactly:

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
| Hover on the Subagent plugin card | [`plugins-hover-plugin-dark.png`](previews/plugins-hover-plugin-dark.png) | [`plugins-hover-plugin-light.png`](previews/plugins-hover-plugin-light.png) |
| Hover on the `/commit` Skills & Rules row (no leading icon) | [`plugins-hover-skill-dark.png`](previews/plugins-hover-skill-dark.png) | [`plugins-hover-skill-light.png`](previews/plugins-hover-skill-light.png) |
| Hover on the Explore Custom Agents row | [`plugins-hover-agent-dark.png`](previews/plugins-hover-agent-dark.png) | [`plugins-hover-agent-light.png`](previews/plugins-hover-agent-light.png) |
| Hover on the Browser MCP Servers row | [`plugins-hover-mcp-dark.png`](previews/plugins-hover-mcp-dark.png) | [`plugins-hover-mcp-light.png`](previews/plugins-hover-mcp-light.png) |
| Narrow width: one-column cards, full groups | [`plugins-narrow-dark.png`](previews/plugins-narrow-dark.png) | [`plugins-narrow-light.png`](previews/plugins-narrow-light.png) |
| Icon mapping sheet | [`plugins-icon-map-dark.png`](previews/plugins-icon-map-dark.png) | [`plugins-icon-map-light.png`](previews/plugins-icon-map-light.png) |

The full-page and narrow shots show the long Subagent/Web Search descriptions
clipped to one line inside their card; the card's measured height is unchanged
by description length. Each hover sheet is the same page with the pointer over
one row, so the single independent band and brightened meta line can be
compared with the conversation rows in the same frame's sidebar.
