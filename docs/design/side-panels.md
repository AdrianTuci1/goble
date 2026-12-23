# Side-panel surfaces

Dedicated dark/light sheets for the right side panel, rendered from the real
product tree (`RootView`) rather than a mock layout. Each panel is shown at its
real production width: the scene is a **1380 × 920** window with the **250 pt**
sidebar and the default **0.5** side split, so the panel measures
**561.0 × 912.0 pt** (the workspace keeps its 8 pt right/bottom shell margin).
The clean shots keep 80 pt of the main pane beside the boundary; the measured
shots add the mount/frames for the guides. Nothing is scaled or cropped out of
the panel horizontally — the PNGs are rasterized at 2× from the same logical
frame.

Generator: `apps/desktop/examples/side_panels.rs`
Run: `cargo run -p goble-app --example side_panels`

The run rewrites every PNG under `docs/design/side-panels/` and
[`metrics.txt`](side-panels/metrics.txt), which records the frame-measured
panel width/height, boundary x, topbar height, tab-row height and selected-chip
height for each scene/theme. The values below are the constants the builders
use; the measured variants print the frame bounds those constants produced.

## Sheets

| Panel | Clean dark | Clean light | Measured dark | Measured light |
| --- | --- | --- | --- | --- |
| Overview (main menu) | [`overview-dark.png`](side-panels/overview-dark.png) | [`overview-light.png`](side-panels/overview-light.png) | [`overview-measured-dark.png`](side-panels/overview-measured-dark.png) | [`overview-measured-light.png`](side-panels/overview-measured-light.png) |
| Review | [`review-dark.png`](side-panels/review-dark.png) | [`review-light.png`](side-panels/review-light.png) | [`review-measured-dark.png`](side-panels/review-measured-dark.png) | [`review-measured-light.png`](side-panels/review-measured-light.png) |
| File (one file open) | [`file-dark.png`](side-panels/file-dark.png) | [`file-light.png`](side-panels/file-light.png) | [`file-measured-dark.png`](side-panels/file-measured-dark.png) | [`file-measured-light.png`](side-panels/file-measured-light.png) |
| Terminal | [`terminal-dark.png`](side-panels/terminal-dark.png) | [`terminal-light.png`](side-panels/terminal-light.png) | [`terminal-measured-dark.png`](side-panels/terminal-measured-dark.png) | [`terminal-measured-light.png`](side-panels/terminal-measured-light.png) |
| General topbar | [`topbar-dark.png`](side-panels/topbar-dark.png) | [`topbar-light.png`](side-panels/topbar-light.png) | [`topbar-measured-dark.png`](side-panels/topbar-measured-dark.png) | [`topbar-measured-light.png`](side-panels/topbar-measured-light.png) |
| General topbar · full strip (`+` at 30 pt) | [`tabs-full-dark.png`](side-panels/tabs-full-dark.png) | [`tabs-full-light.png`](side-panels/tabs-full-light.png) | [`tabs-full-measured-dark.png`](side-panels/tabs-full-measured-dark.png) | [`tabs-full-measured-light.png`](side-panels/tabs-full-measured-light.png) |

## 1423/1424: section cards and their full page

The Overview section rows use the sidebar conversation card's geometry, not a
local one. The shots below put them beside the real conversation list, then open
the same rows' full page (See all → Back returns to the launcher).

| State | Dark | Light |
| --- | --- | --- |
| Section cards beside sidebar conversations | [`overview-cards-dark.png`](previews/overview-cards-dark.png) | [`overview-cards-light.png`](previews/overview-cards-light.png) |
| See all → full section page | [`overview-cards-see-all-dark.png`](previews/overview-cards-see-all-dark.png) | [`overview-cards-see-all-light.png`](previews/overview-cards-see-all-light.png) |

## 1317–1319: aligned chips, File breadcrumbs and the File topbar

Generator: `apps/desktop/examples/breadcrumbs_preview.rs`
Run: `cargo run -p goble-app --example breadcrumbs_preview`

| Scene | Dark | Light |
| --- | --- | --- |
| General topbar chips (selected, hover, agent, `+`) all 28 pt and centred | [`side-tabs-aligned-dark.png`](previews/side-tabs-aligned-dark.png) | [`side-tabs-aligned-light.png`](previews/side-tabs-aligned-light.png) |
| Close-up: selected pill, long title, radial fade under X | [`side-tabs-closeup-selected-long-dark.png`](previews/side-tabs-closeup-selected-long-dark.png) | [`side-tabs-closeup-selected-long-light.png`](previews/side-tabs-closeup-selected-long-light.png) |
| Close-up: hovered pill, long title, radial fade under X | [`side-tabs-closeup-hover-long-dark.png`](previews/side-tabs-closeup-hover-long-dark.png) | [`side-tabs-closeup-hover-long-light.png`](previews/side-tabs-closeup-hover-long-light.png) |
| Close-up: normal resting pill | [`side-tabs-closeup-normal-dark.png`](previews/side-tabs-closeup-normal-dark.png) | [`side-tabs-closeup-normal-light.png`](previews/side-tabs-closeup-normal-light.png) |
| Close-up: short-title pill | [`side-tabs-closeup-short-dark.png`](previews/side-tabs-closeup-short-dark.png) | [`side-tabs-closeup-short-light.png`](previews/side-tabs-closeup-short-light.png) |
| File topbar breadcrumbs with the `src` sibling popover open | [`file-breadcrumbs-popover-dark.png`](previews/file-breadcrumbs-popover-dark.png) | [`file-breadcrumbs-popover-light.png`](previews/file-breadcrumbs-popover-light.png) |
| File topbar actions and its one non-muted sidebar toggle | [`file-topbar-buttons-dark.png`](previews/file-topbar-buttons-dark.png) | [`file-topbar-buttons-light.png`](previews/file-topbar-buttons-light.png) |

The chip pill is a fixed **28 pt** (`TAB_CHIP_HEIGHT`) so the selected/filled
chip, a hovered chip, the agent chip and the 28 pt `+` share one centreline.
The File topbar's path is a clickable segment per root/folder/file; the open
panel lists the segment's siblings with the current entry marked. The File row
keeps one `panel-right` toggle for its tree/sidebar, in primary ink like the
find, menu, diff and reload controls.

## GP: one lateral inset, lucide `list` in the content topbars

The general side-panel tab topbar and every tab's content topbar now share one
lateral inset: `SIDE_SECTION_PADDING` and `SIDE_TAB_TOPBAR_PADDING` both resolve
to **10 pt** on the left and right (the general bar came in from 12; the File
and Terminal rows came out from 10/8 and Review from 0). Each row is symmetric,
and the measured sheets draw dashed guides on both edges of the general bar and
of the Review/File/Terminal content rows. The Review and File/Code content
topbars replace their old panel/layers glyph with the lucide **`list`** icon
(24 × 24 viewBox, stroke 2, round caps/joins: `M3 5h.01 M3 12h.01 M3 19h.01
M8 5h13 M8 12h13 M8 19h13`), at the same 14 pt glyph and 26/24 pt control as
the controls beside it. The general topbar keeps its own panel toggle, and its
control set is otherwise unchanged.

| State | Dark | Light |
| --- | --- | --- |
| General tab topbar (10 pt both sides) | [`topbar-dark.png`](side-panels/topbar-dark.png) | [`topbar-light.png`](side-panels/topbar-light.png) |
| Review content topbar (`list` + 10 pt both sides) | [`review-dark.png`](side-panels/review-dark.png) | [`review-light.png`](side-panels/review-light.png) |
| File content topbar (`list` + 10 pt both sides) | [`file-dark.png`](side-panels/file-dark.png) | [`file-light.png`](side-panels/file-light.png) |
| Terminal content topbar (10 pt both sides) | [`terminal-dark.png`](side-panels/terminal-dark.png) | [`terminal-light.png`](side-panels/terminal-light.png) |

Measured guides: [`review-measured-dark.png`](side-panels/review-measured-dark.png),
[`file-measured-dark.png`](side-panels/file-measured-dark.png),
[`terminal-measured-dark.png`](side-panels/terminal-measured-dark.png),
[`review-measured-light.png`](side-panels/review-measured-light.png),
[`file-measured-light.png`](side-panels/file-measured-light.png),
[`terminal-measured-light.png`](side-panels/terminal-measured-light.png).

## FS: file context menus and the Markdown preview toggle

Generator: `apps/desktop/examples/file_menu_preview.rs`
Run: `cargo run -p goble-app --example file_menu_preview`

| Scene | Dark | Light |
| --- | --- | --- |
| Folder row context menu (`Copy folder path` + the platform reveal) | [`file-menu-folder-dark.png`](previews/file-menu-folder-dark.png) | [`file-menu-folder-light.png`](previews/file-menu-folder-light.png) |
| File row context menu (`Open in side panel`, copy/reveal/editor) | [`file-menu-file-dark.png`](previews/file-menu-file-dark.png) | [`file-menu-file-light.png`](previews/file-menu-file-light.png) |
| Menu's Open row result: the file in the Files side tab | [`file-menu-side-tab-dark.png`](previews/file-menu-side-tab-dark.png) | [`file-menu-side-tab-light.png`](previews/file-menu-side-tab-light.png) |
| Markdown File tab in source mode (code, gutter, find control) | [`file-markdown-code-dark.png`](previews/file-markdown-code-dark.png) | [`file-markdown-code-light.png`](previews/file-markdown-code-light.png) |
| Markdown File tab in formatted preview (headings, list, code, table, link) | [`file-markdown-preview-dark.png`](previews/file-markdown-preview-dark.png) | [`file-markdown-preview-light.png`](previews/file-markdown-preview-light.png) |
| Non-Markdown file: no preview toggle in the topbar | [`file-non-markdown-dark.png`](previews/file-non-markdown-dark.png) | [`file-non-markdown-light.png`](previews/file-non-markdown-light.png) |

The menu is the shared `PopupMenu` hung from the pointer over the row: a file
keeps Open in side panel, Copy file path, the platform reveal, Revert when a
real git backend resolves it, and Open in editor; a folder keeps Copy folder
path and the reveal. Open in side panel routes the file (and a photo/video,
through its native preview) into the right side panel's existing tab strip —
it never splits the main layout or floats a pane over the chat. The reveal row
is localized like the workspace menu (`Show in Finder` on macOS, `Show in
folder` elsewhere). The same menu opens from a Files-tree row, the File tab
chip, the File tab breadcrumbs and a docked file pane's topbar.

A `.md`/`.markdown` File tab adds one topbar control: the `code` glyph while
the tab shows the source editor, the `eye` glyph while it shows the formatted
preview. Pressing it switches instantly between the two, and the chosen mode is
remembered for that document when the tab leaves and returns. Source mode is
the ordinary code view with its line-number gutter and Find; formatted mode is
the same `goble-ui` Markdown renderer the transcript uses, so headings, lists,
fenced code, links, tables and blockquotes keep the app's typography, at the
documented single 6 px inset. A non-Markdown file has no toggle at all.

## What each frame is

- **Overview** — the real `build_overview_content`: `SearchInput`, the
  section-checklist trailing control, the six action rows
  (Review / Open File / Terminal / Browser / Side Question / Plugins), and the
  live `Side Questions`, `Background Tasks` and `Artifacts` sections with their
  count badges. The preview state seeds two in-flight tool calls, three side
  questions and one artifact, so the counts come from the same readers the
  product uses. The search header is outside the scroll region: the field and
  its trailing control stay pinned while the list scrolls.
- **Review** — the real `build_review_tab` over a temporary git repository
  with three changed files (two tracked edits and one untracked document). It
  shows the Review tab's own 36 pt row (`Uncommitted` selector, `+13/−3`
  totals, the real Automations-New Commit split — label + chevron-down in one
  accent casing at a 28 pt segment height — kebab/search controls and the
  lucide `list` file-sidebar toggle), the diff
  column with an expanded `side-panels.md` card and an expanded `panels.rs`
  card, a folded `theme.rs` card, and the right-hand `Files Changed` rail
  (40% of the panel, clamped 160–520 pt, with a 1 px draggable rule on its
  left edge; measured 224 pt of rail plus its 1 pt rule here). Below 220 pt
  the rail is a compact list: the directory drops out and a long basename is
  elided while the type icon and status letter keep their slots. There is no
  separate footer component in the current Review tab: the totals live in the
  Review row and each file header, and the rail is the only secondary column.
- **File** — the real `build_side_file_surface` with the workspace tree open:
  the FileTab topbar (full path title, lucide `list` tree toggle, `⋮`, diff,
  reload and panel/sidebar controls), the 252 pt explorer column, the 1 pt divider, and
  the syntax-coloured viewer with its five-digit line-number gutter. The tab
  chip wears the file's own Rust type glyph (the Files-tree asset), the page
  and the tree paint the app `Bg`, and the tree rows draw only each entry's
  basename. The sidebar's trailing 1 px rule and resize edge are unchanged
  behind the panel.
- **Terminal** — the real `build_terminal_dock` in the panel with a real
  `TerminalSession` screen. The frame selects a shell line (drag selection) and
  opens the live right-click `Copy`/`Paste` menu through the terminal's own
  event path. The grid is flush to the panel; the 36 pt tab topbar carries the
  `zsh` label and rail toggle.
- **General topbar** — the real chip strip and window controls: rest chips,
  the selected fill, a hovered chip with its 14 pt close `×` revealed, the
  Side Question/agent chip, the `+` add control, the 30 pt maximize and
  side-panel toggle controls, and the 1 pt shared boundary with the main pane.

## Values used (real builders/constants)

Theme source of truth: `crates/goble-ui/src/theme.rs`. All sizes are logical
points at 1× (the PNGs are 2× raster).

### Shared chrome and boundary

Source: `apps/desktop/src/ui/chrome.rs`, `ui/shell/surface.rs`,
`ui/build.rs` (`SideSplitLayout`), `ui/side_tabs.rs`.

| Value | Size |
| --- | --- |
| General topbar height (`CHROME_HEIGHT`) | **44** |
| Quiet band above the strip (`CHROME_TOP_PADDING`) | **4** |
| Content band inside the topbar | **40** |
| Panel section left/right inset (`SIDE_SECTION_PADDING`) | **10** |
| Content topbar left/right inset (`SIDE_TAB_TOPBAR_PADDING`) | **10** |
| Topbar control hit box (`CONTROL_BUTTON_SIZE`) | **30 × 30** |
| Topbar control icon (`CONTROL_ICON_SIZE`) | **14** |
| Gap between strip controls (`CONTROL_SPACING`) | **2** |
| Shared boundary hairline (`SEPARATOR_WIDTH`) | **1** |
| Workspace free margin / sheet radius (`WORKSPACE_MARGIN` / `WORKSPACE_RADIUS`) | **8** / **12** |
| Tab content topbar (`SIDE_TAB_TOPBAR_HEIGHT`) | **36** |

The panel's left edge is the boundary; the main card and the panel share it, so
there is one 1 pt line and no gutter. The body starts at 44 pt; a tab that owns
a content row starts its content at **44 + 36 = 80 pt**. The tab row's scroller
reserves **30 pt** (`TAB_STRIP_CHIP_HEIGHT`), while each chip's measured height
is **25 pt** (the sheet prints the measured 25).

### Tab strip (`side_tabs.rs`)

| Value | Size |
| --- | --- |
| Chip icon (`TAB_ICON_SIZE`) | **14** |
| Chip label (`TAB_FONT_SIZE`) | **12.5 pt / 500** |
| Chip horizontal padding (`TAB_PADDING_X`) | **8** |
| Chip vertical padding (`TAB_PADDING_Y`) | **5** |
| Icon → label gap (`TAB_GAP`) | **6** |
| Gap between chips (`TAB_STRIP_SPACING`) | **4** |
| Close `×` (`TAB_CLOSE_SIZE`) | **14** (overlays the trailing label, adds no width) |
| Close radial dissolve (`TAB_CLOSE_RADIAL`) | **44** outer diameter; solid core **14** matching the close circle, fading over the trailing label, clipped to the label box inside the pill |
| Chip height (`TAB_CHIP_HEIGHT`) | **28** |
| Chip radius | height / 2 = **14** |
| Add `+` | **28 × 28**, radius **7**, glyph **14** |
| `+` → chip gap while room remains | **4** (`TAB_STRIP_ADD_GAP`) |
| `+` → trailing control group when full | **30** exactly (`TAB_STRIP_TRAILING_GAP`) |
| Maximize / close control | **30 × 30**, radius **15**, glyph **14** |

### Overview (`build_overview_content`)

| Value | Size |
| --- | --- |
| Header padding (left/top/right) | **20** (`OVERVIEW_HEADER_PADDING`) |
| Header → list gap | **8** (`OVERVIEW_HEADER_BOTTOM`) |
| List bottom padding | **12** (`OVERVIEW_LIST_BOTTOM`) |
| Launcher column max width | **530** (`OVERVIEW_MAX_WIDTH`) |
| Search field | measured **454 × 40**, stroke **1**, radius **22**; `SearchInput` text **13**, inner padding **12**, fill `ContentBg` |
| Action row | padding **6 × 4**, radius **15**, icon **15**, icon→label gap **10**, label **14 / 20** (the sidebar row label) |
| Section header / count badge | label **14 / 20**, count **12 / 16**, badge radius **6**, badge padding **5 × 1** |
| Empty/See-all line | **12 / 16** (`SIDEBAR_MUTED_SIZE`), list rows use the same 6 × 4 hit band |
| Section card (1423) | **32** high, card inset **3**, radius **12**, padding start/end **9/8**, row gap **2** — the sidebar conversation card's `SIDEBAR_*` constants, not local values |
| Section card title / meta | **14 / 20** title, **12 / 16** trailing meta (`SIDEBAR_MUTED_SIZE`), matching the sidebar's label/muted hierarchy |
| Section full page (1424) | Back control at the header; every row in one vertical scroller; empty state "No …", Back is keyboard Escape/Backspace/Left |

The trailing control in the search row is the real **Customize Sections**
checklist (sliders icon). The current builder deliberately replaced the old
kebab with that section checklist (`chrome.rs`, comment 908); the sheet draws the
real control, not a mock kebab.

### Review (`ui/diff_panel.rs`, `ui/reviewer.rs`)

| Value | Size |
| --- | --- |
| Review tab row | **36** (`SIDE_TAB_TOPBAR_HEIGHT`) |
| Source selector pill | padding **7 × 3**, radius **7**, label **12** |
| Totals | mono **11** (`+added` / `−removed`) |
| Commit split | segment **28** high, radius **7**, casing radius **8** (1 pt casing), label **12.5 / 500** |
| Review icon buttons | **26 × 26**, radius **7**, icon **14** |
| File header | **31** high (`FILE_HEADER_HEIGHT`), horizontal row inset **7** (`FILE_ROW_INSET`), vertical padding **8**, title **13 / 600**, dir **12** |
| Diff body padding | top **8** / bottom **8**, row pitch **16.2** (`DIFF_ROW_HEIGHT = 12 × 1.35`) |
| In-place editor line | **17** (`EDITOR_LINE_HEIGHT`), gutter **5 digits** |
| Files rail | **40%** default, clamped **160–520** (`REVIEW_RAIL_FRACTION`), diff keeps **280**; drag the 1 px left rule to resize, double-click resets; **< 220** is the compact band (directory hidden, basename elided); measured **224** rail + **1** rule at 561 |
| Rail row | padding **7 × 9**, file **13 / 600** elided to the row width, dir **13** muted (≥220 only), status letter mono **10** |

The expanded/collapsed file state is the real fold map: the frame sets one file
to false while the others stay open. Counts are read from the live diff, and the
rail header/rows are the shipped `files_changed_rail`.

### File tab (`ui/chrome.rs`, `ui/side_file.rs`, `ui/file_view.rs`)

| Value | Size |
| --- | --- |
| File topbar | **36** (shared tab row frame) |
| Topbar title | **12.5 / 500**, max one line, path from `display_path` |
| Topbar controls | **24 × 24**, radius **6**, icon **14**, spacing **2**, row padding **10 / 2 / 10 / 2**; the tree/sidebar toggle is lucide `list` |
| Tree column | state width **252**, clamped **150–420** (`side_file.rs`), **1 pt** divider, **6 pt** drag band |
| Viewer inset | **0** — the line-number gutter starts on the tab's content edge |
| Code text | mono **12**, line-height **1.35**, line box **17**, gutter **5 digits** |

### Terminal tab (`ui/terminal/*`)

| Value | Size |
| --- | --- |
| Terminal topbar | **36** (shared tab row frame), label **12.5 / 500** |
| Topbar trailing control | **26 × 26**, radius **13** (menu-01) |
| Grid | flush inset **0**; mono **12 pt**, line-height **1.35** → row pitch **16.2**, cell width **8.0** (`mono_advance(12)`) |
| Selection | the real `TerminalTextSelection` band, driven by the same drag handlers as the pane |
| Right-click menu | the terminal's real `PopupMenu` with enabled **Copy** / **Paste** rows |

### Code value vs the visual grid (noted, not “fixed”)

1. **Tab chip height**: the chrome's scroller reserves **30 pt** for the row,
   while each `SideTabChip` lays out at **25 pt** (label line 15, icon 14,
   close 14, plus 2 × 5 padding). The measured sheets print the real 25; the
   topbar still uses its 30 pt row.
2. **Overview kebab**: current code's search-row trailing control is the
   `Customize Sections` checklist (sliders), not the older kebab. The sheet
   renders the current control.
3. **Review footer**: there is no separate footer primitive in the Review tab;
   the totals/commit/status controls are in the Review row and the per-file
   header. The doc does not invent one.

## Reproducibility

`apps/desktop/examples/side_panels.rs` is committed with the PNGs. It builds a
fresh in-memory store, a temporary workspace/repository and the real `RootView`
for each scene, runs two warm-up frames (so the frame's own window size, pane
bounds and scroll viewports are measured), dispatches the terminal selection /
right-click events through the real event handlers, then rasterizes. It writes
the same `metrics.txt` on every run. No app behaviour is changed by the sheet;
the only library edits are `pub` re-exports of the geometry constants the
generator and this document quote.

## Full-window companion shots

The side-panel sheets crop to the panel. Two full-window shots keep the sidebar
edge in frame so the 1 px trailing rule and its drag affordance can be checked
next to the File panel, and show the full strip at rest/overflow:

- File panel + sidebar rule: [`side-polish-file-dark.png`](../previews/side-polish-file-dark.png),
  [`side-polish-file-light.png`](../previews/side-polish-file-light.png)
- Overflowing strip (`+` exactly 30 pt before the controls):
  [`side-polish-tabs-full-dark.png`](../previews/side-polish-tabs-full-dark.png),
  [`side-polish-tabs-full-light.png`](../previews/side-polish-tabs-full-light.png)
- Workspace-relative File breadcrumbs, wide (real folder segments from
  `build_file_breadcrumbs`):
  [`side-polish-breadcrumb-wide-dark.png`](../previews/side-polish-breadcrumb-wide-dark.png),
  [`side-polish-breadcrumb-wide-light.png`](../previews/side-polish-breadcrumb-wide-light.png)
- A folder segment's real sibling popover:
  [`side-polish-breadcrumb-popover-dark.png`](../previews/side-polish-breadcrumb-popover-dark.png),
  [`side-polish-breadcrumb-popover-light.png`](../previews/side-polish-breadcrumb-popover-light.png)
- Narrow breadcrumb: the same builder's left-clipped fallback keeps the file
  name on the right:
  [`side-polish-breadcrumb-left-clip-dark.png`](../previews/side-polish-breadcrumb-left-clip-dark.png),
  [`side-polish-breadcrumb-left-clip-light.png`](../previews/side-polish-breadcrumb-left-clip-light.png)

All three breadcrumb scenes open a file that lives inside the fixture
workspace root (the named `goble/` folder), through `RootView::open_file_tab`;
the row is the production `build_file_breadcrumbs` output. The wide/popover
scenes are the segmented row, and the narrow scene is that builder's
`BreadcrumbTitle` fallback (leading ellipsis, file name retained, trailing
controls untouched).

Generator: `apps/desktop/examples/side_panel_polish_preview.rs`
Run: `cargo run -p goble-app --example side_panel_polish_preview`

## GN 2468–2471: wrapped code and the four-icon File topbar

Generator: `apps/desktop/examples/code_wrap_preview.rs`
Run: `cargo run -p goble-app --example code_wrap_preview`

| Scene | Dark | Light |
| --- | --- | --- |
| Standalone file view with long code lines wrapped (gutter aligned, syntax colours preserved) | [`code-wrap-file-dark.png`](previews/code-wrap-file-dark.png) | [`code-wrap-file-light.png`](previews/code-wrap-file-light.png) |
| Narrow standalone file view with the four-icon topbar | [`code-wrap-file-narrow-dark.png`](previews/code-wrap-file-narrow-dark.png) | [`code-wrap-file-narrow-light.png`](previews/code-wrap-file-narrow-light.png) |
| Close-up: File topbar — long filename, ellipsis menu, wrap, refresh, sidebar | [`code-wrap-file-topbar-dark.png`](previews/code-wrap-file-topbar-dark.png) | [`code-wrap-file-topbar-light.png`](previews/code-wrap-file-topbar-light.png) |
| Close-up: File ellipsis menu — Copy content, Download file, Copy path, platform reveal, Find, Review | [`code-wrap-file-menu-dark.png`](previews/code-wrap-file-menu-dark.png) | [`code-wrap-file-menu-light.png`](previews/code-wrap-file-menu-light.png) |
| Diff view with long changed lines wrapped by default | [`code-wrap-diff-dark.png`](previews/code-wrap-diff-dark.png) | [`code-wrap-diff-light.png`](previews/code-wrap-diff-light.png) |

The standalone File topbar keeps exactly four icon controls in order: the
vertical-ellipsis actions menu, the word-wrap toggle (active fill visible), the
refresh control, and the file-sidebar toggle. The ellipsis menu carries the
file actions (`Copy content`, `Download file`, `Copy path`, the platform reveal
row) plus the existing Find, Markdown preview and Review paths, so no earlier
control is lost. Word wrap is one persisted app-wide choice shared by the diff
and file views, on by default; toggling it off restores horizontal scrolling
without moving the gutter or code column.
