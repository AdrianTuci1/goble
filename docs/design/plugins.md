# Customizations → Plugins

The Customizations page hosts the Plugins inventory. It is built by
`apps/desktop/src/ui/customizations.rs` and mounted by the real `RootView`
behind the sidebar's **Customizations** row, so the previews show the product
page (and the product sidebar), not a web mock.

Generator: `apps/desktop/examples/plugins_preview.rs`
Run: `cargo run -p goble-app --example plugins_preview`

## Layout

| Part | Value |
| --- | --- |
| Page inset (`PLUGINS_PAGE_PADDING`) | **32** |
| Page content cap (`PLUGINS_PAGE_MAX_WIDTH`) | **1040** |
| Two-column threshold (`PLUGINS_TWO_COLUMN_MIN`) | **800** content points; below it the cards stack |
| Section gap (`PLUGINS_SECTION_GAP`) | **30** |
| Card gap (`PLUGINS_CARD_GAP`) | **12** |
| Card / group radius (`PLUGINS_RADIUS`) | **12** (the app's standard card radius) |
| Card content inset (`PLUGINS_CARD_PADDING`) | **14** |
| Group inner gutter (`PLUGINS_GROUP_PADDING`) | **4** (keeps each row's hover band inside the card radius) |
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
kebab`. The kebab opens the shared popover menu: **Duplicate** (creates an
editable custom card) and **Remove** (enabled only for custom cards; Built In
cards keep the row disabled with the reason). `+ Create` → **New plugin** adds
a custom card and the count follows.

## Grouped lists

- **Skills & Rules** rows: leading icon, slash-name (`/commit`, `/review`,
  `/simplify`), an optional badge, then the one-line description.
- **Custom Agents** rows: leading icon, agent name, badge, description.
- **MCP Servers** rows: a status dot (green when enabled, muted otherwise),
  the server name, and `N tools enabled` at the trailing edge.

Each group's header count is its row count. Every group has `+ Create`
(`New skill` / `New rule`, `New custom agent`, `New MCP server`) and an honest
empty state when it has no rows.

## Hover and selection

Plugin cards and grouped rows do not invent a hover treatment. They reuse the
sidebar conversation row's rule exactly:

- pointer band: `ColorToken::Hover` (same full-row/card band as a conversation);
- selected/current: `ColorToken::Selected`, which wins over the pointer band;
- ink: the title stays primary `Text`; the muted secondary line brightens from
  `Muted` to `Text` under the pointer/selection (the row's one-frame hover cell
  is shared with the app, exactly like the sidebar rows);
- the kebab opens with the card held in its selected band.

## Previews

All sheets are dark + light and rendered at 2× from the real tree.

| Scene | Dark | Light |
| --- | --- | --- |
| Full Plugins page (5 cards, all groups) | [`plugins-page-dark.png`](previews/plugins-page-dark.png) | [`plugins-page-light.png`](previews/plugins-page-light.png) |
| Hover on the Subagent card (band + brightened description) | [`plugins-hover-dark.png`](previews/plugins-hover-dark.png) | [`plugins-hover-light.png`](previews/plugins-hover-light.png) |
| Hover on a grouped row, selected card (both states in one frame) | [`plugins-row-hover-dark.png`](previews/plugins-row-hover-dark.png) | [`plugins-row-hover-light.png`](previews/plugins-row-hover-light.png) |
| Narrow width: one-column cards, full groups | [`plugins-narrow-dark.png`](previews/plugins-narrow-dark.png) | [`plugins-narrow-light.png`](previews/plugins-narrow-light.png) |
| Icon mapping sheet | [`plugins-icon-map-dark.png`](previews/plugins-icon-map-dark.png) | [`plugins-icon-map-light.png`](previews/plugins-icon-map-light.png) |

The full/page and narrow shots show the long Subagent/Web Search descriptions
clipped to one line inside their card; the card's measured height is unchanged
by description length. The hover shot is the same page with the pointer over
Subagent, so the band and brightened meta line can be compared with the
conversation rows in the same frame's sidebar.
