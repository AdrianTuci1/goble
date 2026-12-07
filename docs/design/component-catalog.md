# Goble component catalog

Image contact sheets for every component family, rendered from the real
components on the app background. Each sheet carries measurement guides painted
around the component's measured layout bounds: overall width/height, horizontal
and vertical padding, gaps, radius, type size/weight, and alignment edges. All
dimensions are in points (pt), at 1× logical size (the PNGs are rasterized at
2×). `catalog/` holds dark and light sheets for each family.

Generator: `apps/desktop/examples/component_catalog.rs`
Run: `cargo run -p goble-app --example component_catalog` (or append a family
name: `buttons`, `controls`, `inputs`, `menus`, `cards`, `tabs`).

## Sheets

| Family | Dark | Light | What is drawn |
| --- | --- | --- | --- |
| Buttons | [`catalog/buttons-dark.png`](catalog/buttons-dark.png) | [`catalog/buttons-light.png`](catalog/buttons-light.png) | Settings button registers (primary/large/secondary/ghost/destructive/disabled/hover/focus/icon), generic `Button`, real Automations **New** and Review **Commit** split controls. |
| Controls | [`catalog/controls-dark.png`](catalog/controls-dark.png) | [`catalog/controls-light.png`](catalog/controls-light.png) | `SettingsToggle` off/on/hover/focus/disabled; `TeamworkSwitch` off/on; `SettingsSegmented`; key chips; `ContextPill` environment/project/branch/no-project; model chip; approval chip. |
| Inputs | [`catalog/inputs-dark.png`](catalog/inputs-dark.png) | [`catalog/inputs-light.png`](catalog/inputs-light.png) | Settings text field rest/focus/error (field + error notice), `SearchInput` default/sidebar, caret, inline title editor, real `ChatComposer`. |
| Menus | [`catalog/menus-dark.png`](catalog/menus-dark.png) | [`catalog/menus-light.png`](catalog/menus-light.png) | Popup menu row states (header/rest/hover/selected/disabled/separator/shortcut), hover submenu, model popover (Model/Reasoning level/Teamwork root, provider list, level list), approval-mode popover. |
| Cards | [`catalog/cards-dark.png`](catalog/cards-dark.png) | [`catalog/cards-light.png`](catalog/cards-light.png) | Settings section + rows, empty state, changed-files card (expanded), artifact card, plan card, running/completed tool run row. |
| Tabs | [`catalog/tabs-dark.png`](catalog/tabs-dark.png) | [`catalog/tabs-light.png`](catalog/tabs-light.png) | Side-panel chip rest/selected/hover+close/agent, add-tab `+`, full strip, generic `TabBar`, sidebar conversation/project rows, Settings rail. |

## Values used (real tokens/constants)

Theme source of truth: `crates/goble-ui/src/theme.rs`. Colour slots resolve per
theme (`Bg`, `Surface`, `SurfaceRaised`, `Border`, `Text`, `Muted`, `Hover`,
`Selected`, `Focus`, `Accent`, `Selection`, `Success`, `Warning`, `Error`,
`Path`, `Command`, `Badge`, diff bands). Radii: `Radius::Sharp 0`,
`Radius::Default 8`, `Radius::Rounded 14`; spacing `xs 4 / sm 8 / md 12 /
lg 16 / xl 24`.

### Buttons and split controls
- `SettingsButton`: height **28** (`SETTINGS_BUTTON_HEIGHT`) or **32**
  (`SETTINGS_BUTTON_HEIGHT_LARGE`), radius **8**, horizontal inset **10**,
  label **13 pt / 500**, icon **12 + 5 gap**.
- Generic `Button`: theme radius **8**, horizontal padding `spacing.md 12`,
  vertical padding `spacing.sm 8`; the sample label is 12 pt.
- Automations **New** split: casing **28** tall, radius **7** (outer casing 8
  through `split_segment`), primary label **12.5 pt / 500**, primary inset
  **12**, chevron inset **9**, divider **1**.
- Review **Commit** split: same geometry as New (height **28**, segment radius
  **7**, casing radius **8**, label **12.5 / 500**), filled with the live
  Appearance accent (custom accent, else `#2f71e3`).

### Switches, segmented, chips
- `SettingsToggle`: track **32 × 18**, radius **9**, thumb **14**, inset **2**;
  on = live Appearance accent; focus ring **2** with **2** gap.
- `TeamworkSwitch`: track **28 × 16**, radius **8**, knob **12**, inset **2**;
  control height **24**, label **13**, label gap **6**, side padding **4**.
- `SettingsSegmented`: height **32**, casing radius **10**, segment radius **8**,
  inner padding **2**, segment gap **2**, label **13**, icon **15**.
- `ContextPill`: height **24** (`CONTEXT_PILL_HEIGHT`), label **13**
  (`CONTEXT_PILL_LABEL_SIZE`), icon **14**, icon→label **8**, label→chevron
  **4**, side inset **8**, radius **6** (`COMPOSER_CONTROL_RADIUS`).
- Model chip: same 24/13/8/6 geometry; model name only (no effort caption),
  chevron **12**, width cap **360**.
- Approval chip: `ContextPill` with `Text` label and the mode's icon; 24/13/8/6.
- `ShortcutHint` key cap: one pill per key, **2** between caps, **4** to the
  label, label **11**.
- `SettingsKeyChip`: the module documents a **24** pt pill with **12** pt text,
  and `SETTINGS_KEY_CHIP_HEIGHT` is 24 — but the current `build()` draws plain
  muted 12 pt text, so the sheet shows a ~15 pt text line, not a 24 pt pill.

### Inputs
- `SettingsTextField`: **32** high, radius **8**, horizontal inset **10**, value
  **13**; focus uses the `Focus` border. There is no error border on this
  component; validation is a `SettingsNotice` (shown under the field with the
  `Error` token). Error sheet uses that real pairing.
- `SearchInput` default: compact **32**, square box, magnifier; sidebar variant
  **13** text, theme radius **8**, extra height **4.2**, no glyph.
- Caret: `CARET_WIDTH 1`, `CARET_HEIGHT 16`, `Focus` token.
- Inline title editor: one line, **14.5 / 400**, side inset **10**, box height
  **26**; selection only on entry, arrows scroll the single line.
- `ChatComposer`: card radius **26**, input radius **20**, card inset **6**,
  footer height **32**, editor min height **24**, input min height **86**.

### Menus/popovers
- Shared popover: width **344** (`popover::WIDTH`), min **220**, inset **8**,
  radius **12**, border **1**, gap **6**, row height **25**, row gap **2**, row
  radius **6**, row inset **6 × 5**, label **12.5**, section title **13**,
  section label **11**, meta **10.5**.
- `PopupMenuStyle::popover` (composer/sidebar menus): label **14**,
  description **12**, row **30**, description row **44**, row radius **8**,
  `Surface` casing, `SurfaceRaised` hover, shadow. The model and approval
  popovers use this style.
- Model popover: the first stage is the small **Model / Reasoning level /
  Teamwork** card (**280** wide, standard casing); Model drills into provider
  sections + models, Reasoning level drills into the model’s levels, each with
  Back and a check on the current row; Teamwork toggles in place. The provider
  list keeps the standard **344** width; every stage caps at
  `popover::MAX_HEIGHT`.
- Approval popover: four rows, each icon + label + description, check on the
  current mode.

### Cards/rows
- Settings section: heading **16 / 600** in a **28** line, header→card gap
  **10**, card radius **12**, card border **1**; row padding **16 × 12**,
  label **14 / 500**, hint **12** (line **18**), label/control gap **32**,
  row rule **1**.
- Changed files: card radius **12**, header padding **16 × 7**, file row
  **16 × 6**, title **14 / 500**, row **13 / 20**, counts right-aligned, Review
  action at the trailing edge.
- Artifact card: radius **12**, padding **14 × 12**, title **14 / 500** (20
  line), preview **13 / 20** clamped to 3 lines, icon **16**, icon gap **8**,
  title→preview gap **5**.
- Plan card: radius **12**, padding **14 × 12**, title **15 / 700** (20 line),
  body **14** at line-height **1.5**, icon **16**, icon gap **8**, title→body
  gap **6**; title and body share one text column.
- Tool run row: body **14** on a **24** line; a running turn shows the live
  parent ("Running N commands"), a completed turn collapses to "Ran N
  commands". The sheet shows both parent states because that is the real
  visible row.

### Tabs/strips/sidebar
- `SideTabChip`: icon **14**, label **12.5 / 500**, side padding **8**,
  icon→label gap **6**, close **14** overlaying the trailing label, pill radius
  `height / 2`, strip gap **4**. Its measured layout height is **25**
  (`max(label line 15, icon 14, close 14) + 2 × 5`), even though the chrome
  scroller reserves `TAB_STRIP_CHIP_HEIGHT = 30`; the sheet prints the measured
  25.
- Add tab `+`: **28 × 28**, radius **7**, glyph **14**.
- Sidebar conversation row: content inset **12**, harness mark **16**, mark gap
  **6**, status badge **8**, title **14**; side bar row gap **2**, group gap
  **4**, section top inset **8**.
- Settings rail: width **200**, padding **8**, row **32**, row inset **10**,
  radius **8**, label **14**, row gap **2**; selected row uses `Selected`.

## Code value vs the visual grid (noted, not "fixed")

1. **`SettingsKeyChip`**: documented/constant 24 pt pill, current code draws a
   plain muted 12 pt text run. The sheet shows the real text, and the note says
   so.
2. **Side-tab chip height**: measured **25** from `SideTabChip::layout`;
   `TAB_STRIP_CHIP_HEIGHT` is **30** in the chrome scroller. The sheet / guide
   shows the real component height (25) and this note records the 30 grid.
3. **Settings primary button ink**: `SettingsButton::primary` draws its label in
   `Bg` (black in dark, white in light), while the built-in `Accent` is neutral
   grey. The live `#2f71e3` Appearance accent is used by switches, Update,
   Review Commit and the sidebar done dot, not by every primary Settings
   button. Sheets show both real behaviours.
4. **`SettingsTextField` error**: no error border state exists; the error sheet
   uses the real `SettingsNotice` validation surface.
5. **Empty state**: no shared `EmptyState` primitive; the sheet composes the
   page's existing `Text` + `Icon` pattern and labels it as such.
6. **Split controls**: `split_segment` uses a 28 pt segment inside an outer
   1 pt casing (`Container` padding 1, casing radius 8), so the painted split
   is **30** tall while each segment is 28. Both numbers are stated.

## Verification

The example is deterministic: hover states are painted by moving the headless
pointer inside the child, and popovers are opened through their real shared
open flags. No app behaviour is changed by this catalog; the only library
change is exporting the existing plan/artifact/changed-files preview builders
and the side-tab chip preview constructor so the sheets draw the production
widgets instead of copies.

## 1455–1462: sidebar accent dot and running-command shimmer

The sidebar conversation's done state is one 6 pt dot in the **live Appearance
accent** — the same value the Update pill and the Teamwork track fill with, not
the neutral built-in `Accent` (`#9a9a9a`) and not the success green. With no
custom accent the dot resolves to the Appearance default **`#2f71e3`**; a
Settings → Appearance accent overrides it (the custom preview below uses
**`#8b5cf6`**). The row's elapsed time is replaced by the dot, and rows with no
status keep their time.

| Scene | Dark | Light |
| --- | --- | --- |
| Sidebar rows · default accent (`#2f71e3`) | [`sidebar-accent-dot-default-dark.png`](previews/sidebar-accent-dot-default-dark.png) | [`sidebar-accent-dot-default-light.png`](previews/sidebar-accent-dot-default-light.png) |
| Sidebar rows · custom accent (`#8b5cf6`) | [`sidebar-accent-dot-custom-dark.png`](previews/sidebar-accent-dot-custom-dark.png) | [`sidebar-accent-dot-custom-light.png`](previews/sidebar-accent-dot-custom-light.png) |
| Running command close-up (glyph sweep frozen at phase 0.38) | [`compact-chain-running-shimmer-dark.png`](previews/compact-chain-running-shimmer-dark.png) | [`compact-chain-running-shimmer-light.png`](previews/compact-chain-running-shimmer-light.png) |
| Hero's live command close-up | [`hero-running-shimmer-dark.png`](previews/hero-running-shimmer-dark.png) | [`hero-running-shimmer-light.png`](previews/hero-running-shimmer-light.png) |

The running command keeps the glyph-only sweep: the child's text runs are
re-drawn under a moving clip, so no translucent band or rectangle is painted
over the row. The still previews seed the phase mid-sweep (`0.38`) because a
headless frame has no clock; the live app advances the same phase from the
pane's work clock, and reduced motion draws one static run with no highlight.

Generators: `apps/desktop/examples/sidebar_accent_preview.rs`,
`crates/goble-ui/examples/compact_chain_preview.rs`, and
`apps/desktop/examples/hero_preview.rs`.

## GN (TODO 1482–1485): accent-family chat highlight, chip and sidebar folder

The chat highlight, the inline chip and the sidebar's active project folder are
one hue family with three treatments, and every one reads the **live Appearance
accent**: `Theme::live_accent()` resolves the custom accent from Settings →
Appearance when set, otherwise the page's default **`#2f71e3`** (not the neutral
built-in `Accent` `#9a9a9a`).

- **Chat highlight** — the accent mixed toward the background at **0.55**
  (`HIGHLIGHT_BG_MIX`). The selected glyphs are repainted in the theme side
  (text or background) that stays further from the band, so a custom accent
  never leaves the selection unreadable.
- **Inline chip** — the same accent mixed heavily toward the message surface at
  **0.86** (`CODE_CHIP_BG_MIX`): low-chroma fill, hue kept. The chip's ink starts
  at the live accent and is mixed toward `Text` only as far as needed to reach
  WCAG AA **4.5:1** on that fill (`readable_accent`).
- **Sidebar folder** — the active project's folder icon *and* label use the
  same readable accent on the sidebar `Surface`; inactive projects keep the
  muted folder and primary label. The old fixed `Focus` blue is gone.

Resolved values from the default and custom scenes:

| Scene | Accent | Highlight band | Chip fill | Chip ink | Folder ink |
| --- | --- | --- | --- | --- | --- |
| Dark · default | `#2f71e3` | `#1d3b6e` | `#131c2c` | `#4b83e4` | `#427de4` |
| Light · default | `#2f71e3` | `#a1bff2` | `#e2ebfb` | `#2d65c6` | `#2d69cf` |
| Dark · custom | `#8b5cf6` | `#463176` | `#20192e` | `#946af5` | `#9063f5` |
| Light · custom | `#8b5cf6` | `#cbb6fb` | `#efe8fe` | `#7550cb` | `#7b53d6` |

| Scene | Dark | Light |
| --- | --- | --- |
| Chat highlight over a paragraph carrying a chip · default | [`accent-highlight-default-dark.png`](previews/accent-highlight-default-dark.png) | [`accent-highlight-default-light.png`](previews/accent-highlight-default-light.png) |
| Chat highlight over a paragraph carrying a chip · custom | [`accent-highlight-custom-dark.png`](previews/accent-highlight-custom-dark.png) | [`accent-highlight-custom-light.png`](previews/accent-highlight-custom-light.png) |
| Inline chip close-up · default | [`accent-chip-default-dark.png`](previews/accent-chip-default-dark.png) | [`accent-chip-default-light.png`](previews/accent-chip-default-light.png) |
| Inline chip close-up · custom | [`accent-chip-custom-dark.png`](previews/accent-chip-custom-dark.png) | [`accent-chip-custom-light.png`](previews/accent-chip-custom-light.png) |
| Sidebar folder (active + inactive) · default | [`accent-folder-default-dark.png`](previews/accent-folder-default-dark.png) | [`accent-folder-default-light.png`](previews/accent-folder-default-light.png) |
| Sidebar folder (active + inactive) · custom | [`accent-folder-custom-dark.png`](previews/accent-folder-custom-dark.png) | [`accent-folder-custom-light.png`](previews/accent-folder-custom-light.png) |

Generator: `apps/desktop/examples/accent_family_preview.rs` (run
`cargo run -p goble-app --example accent_family_preview`). The scenes use the
real `ChatView` drag-selection path and the real `SidebarGroupRow`, not copies.
