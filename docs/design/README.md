# Goble × Penpot design source

This folder holds the Penpot-ready design source for Goble.

## Files

- `goble-tokens.json` — DTCG design tokens (colors, spacing, radius, typography, density, shadows). Import it into Penpot via the **Tokens** panel.
- `component-catalog.md` — image contact sheets of the real components with
  spacing/alignment guides, plus the token names and sizes each sheet uses.
  PNGs live in `docs/design/catalog/`.
- `side-panels.md` — dark/light sheets for each side-panel surface (Overview,
  Review, File, Terminal and the general topbar), rendered at the panel's real
  width from the real app tree. Clean and measured variants live in
  `docs/design/side-panels/`.

## Workflow

1. Import `goble-tokens.json` into a new Penpot file.
2. Build / adjust components and layouts visually in Penpot using those tokens.
3. Export the final token set or share the Penpot link so the code can be updated to match.

## Current source of truth (code)

Tokens mirror:

- `crates/goble-ui/src/theme.rs` (Rust native UI theme — current source of
  truth for the wgpu native app)

## Status

Penpot MCP server is configured in `~/.grok/config.toml`. The Penpot UI/plugin
side must also be open and connected to a file for MCP write operations to
work.

Ready-to-use scripts for this project are in `docs/design/scripts/`:

- `upload-tokens.js` — uploads `goble-tokens.json` into a Penpot token set.
- `create-layout.js` — builds the `Goble Native App` main page (topbar,
  agent sidebar overlay, chat content, composer). The + button in the sidebar
  creates a new agent. Chat messages are formatted like an agentic TUI: the
  user's prompt is echoed with a `❯` prefix and the agent's reply is plain
  text — no avatar, author name, timestamp or bubble. The chat-history panel
  open state is created as a separate component (`History panel open`), and
  the routines sidebar is created as a separate component
  (`Chat sidebar open`), so neither is embedded in the layout.
- `create-settings-view.js` — builds the `Goble Settings` page. The LLM page
  shows a header with an "Add model" button and a list of model cards.
  The "Add model" overlay and the catalog of settings row types are created
  as separate components on the same page.
- `create-threads-view.js` — builds the `Goble Threads` page. The layout
  matches `threads_container.rs`: a topbar, a collapsible `ThreadSidebar`
  on the left (Channels, Direct messages, Chats), a vertical divider, and
  a `ThreadView` on the right. The thread header is a full-width flat bar
  (surface background, not a floating card) and the composer spans the full
  thread width; messages keep the Slack-style grouped format (avatar +
  author + timestamp).
- `create-chat-custom-renders.js` — adds the custom conversation renders as
  separate components on the `Goble Native App` page (outside the shell, at
  x=1500): `AskUserCard` (agent question + quick replies + credential fields),
  `TerminalBlock`, `ToolCall card`, `Queued prompt card`, and a
  `Credential composer` variant.

Run them via `penpot__execute_code` once Penpot is connected. The generic
`penpot` skill describes the Penpot workflow without project-specific code.

## Design tokens & icons sheet

The native app's visual language is defined once in
`crates/goble-ui/src/theme.rs` (the Rust source of truth) and mirrored as DTCG
tokens in `goble-tokens.json`. This is the contract the Settings overlay, the
topbar/chrome and the diff reviewer compose from — no page invents its own
values.

### Colour tokens

Sixteen semantic slots, resolved per theme (`dark`, `light`, `midnight`). Code
uses the slot (`ColorToken::Surface`), never a literal, so a preset swap
repaints every surface.

| Token | Purpose |
| --- | --- |
| `Bg` | Window/app background behind the panes |
| `Surface` | Cards, panes, the topbar strip, the Settings sheet |
| `SurfaceRaised` | Popovers, menus, floating panels, side sheets |
| `Border` | 1 pt casing around panes/cards/popovers |
| `Text` | Primary labels and transcript text |
| `Muted` | Secondary text, hints, timestamps, placeholders |
| `Hover` | Row/control hover band |
| `Selected` | Selected row/tab/toggle fill |
| `Focus` | Text-field caret and focus ring |
| `Accent` | Primary action fill, active state, slider fill |
| `Selection` | Text-selection band (accent mixed toward the surface) |
| `Success` / `Warning` / `Error` | Status dots, validation, destructive actions |
| `Path` | File paths in tool rows (warm orange) |
| `Command` | Shell commands in tool rows (yellow) |
| `Badge` | Numeric badge fill |
| `DiffInsertBg` / `DiffDeleteBg` | Added/removed change bands in diffs |

Token values mirror the JSON: dark `bg #0e0e0e`, `surface #161616`, `border
#262626`, `text #e8e8e8`, `muted #8e8e8e`; light `bg #f5f5f5`, `surface
#ffffff`, `border #e0e0e0`, `text #1f1f1f`, `muted #6f6f6f`. Accent presets
(`blue`, `green`, `purple`, `orange`) come from `Accent`, with status colours
kept separate (`status.success/warning/error/badge`).

### Typography

System UI + mono, four weights, six sizes. The app pairs 14.5 pt medium for the
panel title with 12–13 pt body/row text and 11 pt hints/key chips.

| Role | Size / weight |
| --- | --- |
| `xs` | 11 pt regular — hints, key chips, metadata |
| `sm` | 12 pt regular/medium — row labels, menu items, chips |
| `base` | 14 pt regular — body, transcript |
| `md` | 15 pt medium — panel title, page title |
| `lg` | 18 pt semibold — page headings |
| `xl` | 24 pt semibold — empty-state headings |

Weights: regular 400, medium 500, semibold 600, bold 700. Families: system
(`-apple-system`, `Segoe UI`, `Roboto`), mono (`ui-monospace`, `SFMono`,
`Menlo`, `Consolas`), serif reserved for prose. Native chrome uses the system
family; terminals, diff bodies and code blocks use mono.

### Spacing

A 4 pt base scale: `xs 4`, `sm 8`, `md 12`, `lg 16`, `xl 24`. Component
rhythm in the app: 2 pt control gaps inside a cluster, 8 pt between controls,
12 pt card padding, 16 pt main-section inset, 20–28 pt page gutters. Density
multipliers: compact 0.85, default 1.0, spacious 1.15.

### Radii

`sharp 0`, `default 8`, `rounded 14`. In practice: 6 pt key chips and small
controls, 8 pt buttons/segmented segments/inputs, 10–12 pt cards and popovers,
14 pt the Settings sheet and floating file panel, full pill (height/2) for tab
chips, the composer and every Settings selector trigger (`SettingsSelect`, the
theme preset trigger and the colour-picker triggers; Settings inputs and
segmented controls keep their own 8 px register).

### Elevation

`sm 0 1px 2px rgba(0,0,0,.15)`, `md 0 4px 12px rgba(0,0,0,.25)`. Elevation is
used only for floating surfaces (menus, popovers, the floating file window);
panes and the Settings sheet rely on their `Border` casing instead.

### Controls sheet

All Settings pages are composed from the `goble-ui` settings primitives, never
ad-hoc widgets:

| Primitive | Used for |
| --- | --- |
| `SettingsSection` / `SettingsCard` | Section heading + grouped card |
| `SettingsRow` | Label, hint, status, reset and trailing control |
| `SettingsToggle` | Boolean switches (with disabled/focus states) |
| `SettingsSelect` | App-owned dropdown; full-pill trigger, open flag keyed by settings path |
| `SettingsSegmented` | Queue / Send Immediately, two-or-more-way writes |
| `SettingsSlider` | Numeric ranges (volume, font size) |
| `SettingsTextField` | Text/hex entry, per-field drafts |
| `SettingsSecretField` | Write-only secrets with configured placeholder |
| `SettingsButton` / `SettingsKeyChip` | Row actions, shortcut key caps |
| `SettingsNotice` | Inline info/warning/error band |
| `ReviewTab` | Diff reviewer header: file selector, +A/−D, split/unified, wrap, tools |
| `FileDiffView` | Unified/split diff body, wrapped or clipped, change bands |
| `PopupMenu` | More/Overview/tab menus, painted in the app's top layer |

Icons are 24×24 vector glyphs from `crates/goble-ui/assets/icons`, drawn at
14 pt in the topbar (30 pt hit box), 16 pt in rows, 13–14 pt inline in text
and key chips. Stroke weight is constant across sizes; the icon name is the
semantic id used by code (`ellipsis`, `flat-list`, `terminal`, `files`,
`search`, `plus`, `fullscreen-enter`, `panel-left-outline`,
`panel-right-outline`, …). The general topbar's More control uses the Lucide
`ellipsis-vertical` asset (r=1 circles at cy 5/12/19 in a 24-unit box, stroke 2)
in muted ink at 13.2 pt, centred in its 30 pt button; the old `ellipsis` and
`dots-vertical` assets keep their other uses. Overview sits beside it in the
same 13.2 pt slot with a 16-unit rounded outer frame and 1.2 stroke matching
`panel-left-outline`/`panel-right-outline`. The running-work marks are
`status-terminal-running`, `status-terminal-finished`, `timer` and `robot`;
the active-thinking mark is the shared spinner ring, not an icon. There is no
failed/error mark in the shared status set: a non-zero exit is an ordinary
finished run. The current plan step is the plan card's own two-vertical-bar
circle, not a shared status mark.

### Previews

Every side-panel tab owns a content topbar under the general bar: Terminal
(`zsh` + rail toggle), Task Output (`Background Task Output` + copy/rail
toggle), Side Question (`New side question`), Files (path), Agent and Overview;
Terminal and Task Output share the inner Terminals/Background Tasks rail with a
full-height 1 px separator. The rail lists the panel's one attached terminal
(`zsh`) and the Background Tasks that have run on the same minimal card
anatomy: status icon + one-line command/title, with no `running`/`finished`
word and no elapsed clock. Both rail headings use the same muted section-header
component and count chip on one left edge and card rhythm (`Terminals` matches
`Background Tasks` in size, weight, colour, padding and header height). It
deliberately carries no Artifacts or other Overview content; a task row opens
that run's TASK DETAIL — no PTY or input, a
pinned command/status header over a 1 px rule, the captured log scrolling
beneath it, and a muted `Empty log` when the run produced nothing. The general
topbar itself gives every opened background task its own tab (named by its
command/name; closing the tab only forgets the tab and never stops the task)
and carries the conversation title plus those task tabs only: a terminal never
gets a chip there. The terminal lives in the SIDE-PANEL topbar instead: its
`Terminal` tab is added when a shell opens and removed when the last one
closes (the inner rail keeps the live terminal and Background Tasks cards).
The floating file panel is movable by its titlebar, resizes from the
bottom-right grip, raises on click, and keeps its dock toggle.
Previews: `side-terminal-*`, `side-task-output-*`,
`terminal-side-{tasks,empty}-{dark,light}` (one terminal, no Artifacts, one
completed + one running task, empty state, minimal cards),
`task-detail-{output,empty,long}-{dark,light}` (exact command + output, a timer
with `Empty log`, and a long log scrolled under the pinned header),
`legacy-terminal-restored-{dark,light}` (a legacy persisted `"Terminal"` pane
restores as the home/agent conversation view with the rest of the workspace
intact; the main-work-area terminal panel and its composer are removed and the
interactive terminal lives only in the side-panel Terminal tab),
`topbar-task-tabs{,-no-terminal}-{dark,light}` (two general task tabs with a
live shell in the side panel's Terminal tab, then the same task tabs with every
shell closed; the Terminal chip is in the side-panel topbar and disappears with
the last shell, while the general topbar never carries a Terminals chip),
`side-question-*`, `side-origin-*`, `side-insert-chip-*`, `floating-file-*`,
`floating-file-small-*`.
The dedicated measured side-panel sheets are linked from `side-panels.md`.
The FULLSCREEN side panel's floating composer is captured in the whole
real `RootView` window at the production 1280x800 size
(`mini-composer-{rest,extended,idle,focused,wide}-{dark,light}`): the side panel
takes the whole content area (a real file in its Files tab), and the floating
card is the main composer itself — the same editor, footer, model chip and
spacing at rest, after a sent question and while focused, never a bespoke
pill. The extended evidence runs a real tool on the side conversation and the
strip above the card names only that executing tool (no
project/branch/environment/directory chips); the idle evidence keeps the same
conversation with no tool in flight, so the strip is absent and the card
geometry does not change. The wide control shows the equal split where the MAIN
composer is the normal card — proving the floating composer belongs to the
panel, not the main chat. The generator is
`apps/desktop/examples/mini_composer_preview.rs`; it seeds the production
`UiState` and renders the real sidebar, topbar, transcript, side panel and
composer rather than a cropped panel scene.

`docs/design/previews/` holds the headless-rendered screenshots used to check
parity with the reference photos in `.refs/t3-new/`: the no-project home
workspace (`home-workspace-{files,breadcrumbs,terminal,project}-{dark,light}`,
the Files tree root `~`, breadcrumbs rooted at `~`, the terminal cwd `~` and a
chosen project overriding them), shell (wide/narrow, dark
and light), an expanded stored workspace with no sessions (`sidebar-empty-workspace-*`),
one remote conversation row carrying exactly one cloud immediately after its
title (the timer stays right-aligned without one) while a local row carries
none, over the restored normal project/folder name colour
(`sidebar-remote-cloud-*`, `sidebar-local-cloud-none-*`; rendered from the real
`RootView`/sidebar, not a synthetic scene), and the no-project conversation
grouping: a conversation created from **No project** sits flush under the plain
**Conversations** heading, no project/default-workspace or generic **General**
group is drawn, and the same row moves under its project once one is chosen
(`sidebar-noproject-conversations-*` and `sidebar-noproject-moved-*`; generator
`apps/desktop/examples/sidebar_no_project_preview.rs`, real `RootView` and
persisted `chats.working_dir`), the conversation card's vertical ellipsis in the
pin's old right-hand hover slot and its ellipsis popover with Pin session and
Delete conversation in normal ink and the usual row hover
(`sidebar-conversation-ellipsis-*`, `sidebar-conversation-ellipsis-menu-*`;
generator `apps/desktop/examples/sidebar_ellipsis_preview.rs`, real `RootView`),
the compact conversation-card ellipsis/archive cluster and the Command-held
shortcut chips — `New conversation` carries the Command icon + `N`, each
conversation card replaces its time with the Command icon + digit `1`..`9` in
visible order, and a hovered card hides its archive/ellipsis actions instead of
overlapping the chip (`sidebar-command-hold-*`, `sidebar-command-hold-hover-*`;
same generator, real `RootView`),
topbar with More open (plain, Split flyout, Copy flyout) and
Overview open, the topbar More/Overview/side-panel icons at normal and narrow
widths (`topbar-more-overview-{normal,narrow}-{dark,light}` plus the 4x
`-zoom` crops, generated by `apps/desktop/examples/topbar_icons_preview.rs`),
the empty side panel's Start surface with its `+`, the Terminal
tab, the Side Question conversation, multiple tabs with `+` beside them and a
reordered strip, the tight-width overflow strip, the split mid-resize state
with the 1 pt inter-panel hairline, a stacked split's gutter band and close X,
the file explorer opened from Files, the terminal shell (an interactive
`user@host ~ %` prompt), the composer's Pie-style context row (environment, folder and
branch chips over the editor, plus the branch dropdown; dark and light; a pane
with no project reads **No Project** rather than `~` while keeping home as its
real workspace), the Conversations
heading with its new-chat "+" and shared project menu, the Automations panel
(tasks and empty, switch on/off), the no-model announcement and the turn-driven
scroll rail hover, the terminal rail with prev/next and per-window close, the
square+hue colour control, the composer's name-only model chip (same muted
chrome ink as the approval label beside it) and its one list-first model popover
(every configured usable model first, provider rows with the real DeepSeek
logo at the same size/alignment as Anthropic/OpenAI/Google, direct API models
with their declared real `Thinking effort` levels in a nested flyout anchored
right of the hovered model row (no Agent teamwork duplicate there); external harness models
such as Antigravity list each thinking variant inline in the same list with
their icon and variant label and no extra Thinking effort submenu, selected
like a model and reflected in the composer; the selected model row's trailing
check and disclosure chevron share one slot — the check shows at rest, hovering
the row (or keeping its nested submenu open) swaps that same slot to the
chevron with no shift and never both, while non-selected reasoning rows keep
their chevron; the footer below a divider keeps
`Agent teamwork` above `Add model` — the Agent teamwork row opens a nested side
popover matching the reference, with a title row `Enable agent teamwork` and
the On/Off switch at the top right above the wrapped explanation `Coordinate
work and progress across agents with a shared task board for better results on
complex tasks, with correspondingly higher token costs.`; toggling persists
the setting immediately and stays open, with no extra title or duplicate, and
Agent teamwork is never duplicated in the per-model Thinking effort submenus,
while `Add model` stays the last row and opens the Add model overlay directly —
no `Manage models` / View Usage row; the whole model chain is the compact
popover scale only: label/description/icon type 2 pt smaller, tightened
row/header/padding geometry (about 30% shorter than the earlier compact card),
and the MAIN model popover is capped another ~20% shorter than the previous
pass (~287pt at the 1000pt preview window vs ~361pt) with internal list
scrolling and nested flyouts/side panes still clamped inside the window; the chain
paints on the window's highest layer
above the sidebar, side panel, composer overlays, queued card and other
popovers/toasts: `composer-model-chip-*`, `composer-model-open-*`,
`composer-model-first-*`, `composer-model-nested-*`,
`composer-model-deepseek-*`, `composer-model-anthropic-*`,
`composer-model-non-reasoning-*`, `composer-model-teamwork-*`,
`composer-model-teamwork-off-*`, `composer-model-harness-*` (Antigravity's
default Medium selection and the picker/chip updated to High) and
`composer-model-harness-high-*`, `composer-model-compact-normal-*`,
`composer-model-compact-narrow-*`, `composer-model-many-*`,
`composer-model-add-overlay-*`, `composer-model-zorder-*`,
`popover-scale-model-*`), plus the Antigravity harness proof previews `antigravity-turn-*` (a turn whose reply proves the Antigravity harness ran `gemini-4-hydrogen` at `high` rather than an API fallback) and `antigravity-error-*` (a clear install/login failure block in the transcript); the ported-provider proof set covers every t3code harness (`harness-{antigravity,claude,codex,cursor,grok,kiro,fx,opencode,pi,acp-registry}-models-*` showing the model picker with inline variants and the current `· High` label, `-turn-*` showing a successful turn whose reply proves the selected harness/model/variant ran rather than an API fallback, `-error-*` showing the clear install/sign-in error block in the transcript, and `harness-muse-error-*` for the platform-blocked Muse MSP SDK path, all dark + light); the Settings Agent CLIs list and overlay previews (`models-agent-clis-list-*` shows the initial four-row view with its `Load more` row and full-catalog badge, `models-agent-clis-expanded-*` shows all remaining rows revealed by one click with the `Load more` row gone, `models-agent-clis-lower-*`, `models-agent-cli-overlay-*`, `models-agent-cli-claude-overlay-*`) show real integration health/auth/model summaries for installed and missing providers — and the permission tray, Settings
(with an open select above later rows, General including the Execution section's
full-pill Queued Messages and Send message Enter/Cmd+Enter segments
(`settings-wide-*`, `settings-execution-*`), Application with the Notifications
card and pill Open System Preferences button, the single Enable Remote Control
toggle, Version/app version and the collapsible Advanced Settings automatic
update check (`settings-application-*`), About with its short muted workspace
description (`settings-about-empty-*`), Appearance in System/Light/Dark modes
with the circular theme triple and mode-named palette section (plus the Lucide
theme-icon close-ups `settings-theme-icons-*` in dark/light, custom accent,
hover and narrow settings widths), the Appearance
continuation with Code Preview open and the Chat Layout/Accessibility cards,
Appearance with the colour palette open, Shortcuts, narrow; no general topbar,
the muted "Settings" heading inside the one grey rail column, each page's title
with a short muted description directly under it, and a floating close x over
the sheet's top-right corner; Settings → Environment is also captured empty, with
both add overlays, the delete confirmation and saved masked rows, dark and
light — `environment-{empty,add-secret,add-variable,delete-secret,delete-variable,saved}-{dark,light}.png`;
Settings lists use matching top/bottom and left/right insets with kept row
spacing and section headers (`models-*`, `environment-*`, Hosts/Plugins previews,
dark and light);
SELECTOR PILLS: every selector trigger and segmented control across the
Settings pages is a full pill in dark and light — General (`settings-wide-*`,
`settings-select-open-*`), Application (`settings-application-*`), Appearance
(`settings-wide-appearance-*`, including the preset trigger and colour pickers),
Models (`models-*`, including the provider and API-protocol selects in the
Add/Edit overlay), Browser (`settings-browser-*`), Environment
(`environment-add-secret-*` Auth format select), Notifications
(`settings-notifications-*`), Shortcuts, Hosts / About / project pages, and
Plugins (`plugins-cua-*` and `plugins-search-*` selectors)), the diff
reviewer, the floating file window (also over the sidebar and side panel, with
no tiled duplicate) and the changed-files card. Next to them: the DSH-style right-aligned user bubble and
inline image message (`chat-parity-*`), the `/` and `@` suggestion popovers
sharing the composer card's exact width above an unchanged composer — few
results, a many-row list scrolling inside its capped card, and a narrow pane
(`slash-menu-*`, `mention-menu-*`). The same last-painted overlay carries the
queued-messages card (`queued-messages-*`): it hangs above the composer at the
composer's exact width and covers the transcript without taking a row, so the
composer stays put while prompts are queued. The preview example also measures
the composer card closed, open and closed again and asserts the three rects are
identical. The
Review tab (all changed files in one scroller, not one expanded file) beside the main chat
(`split-review-*`), the file viewer with Review beside it
(`split-file-viewer-*`) and the narrow split (`split-review-narrow-*`). The
review surface has no inner header band: directly under the one general topbar
its file column sits on the left as a flat list (per-extension letter badge,
bold filename, muted tail-truncated path, counts, fold chevron, thin row
dividers and inline stacked diff; no per-row outer border) and the "Files
Changed" flat rail on the right at about 40% of the panel width (no per-row
border), resized by dragging its 1 px left rule. The rail clamps to 160–520 pt
so it can shrink into a compact list below 220 pt: the directory drops out and
a long basename ends in an ellipsis while the type icon and status letter keep
their slots. Double-click resets the 40% share;
`review-rail-{default,min,dragged-narrow,dragged-wide,hover,persisted,reset}-{dark,light}.png`
capture the live panel at the default, the compact floor, two real drags, the
resize cursor band, a tab switch that keeps the width and the reset. The general topbar ends in the tab chips plus maximize and the side-panel
toggle; the review's own 1 px-separated row below it carries the kebab, search
and round menu. The
chat's changed-files card is the simpler T3 model: one collapsible bordered
card on the chat background, "N files changed" + counts + chevron and a
Review button, expanding to full-path rows with counts flush right; on narrow
widths only the path shrinks, with a leading ellipsis.

The transcript closes a reply that still has work in flight with its plain
running-work summary (`running-summary-*`): one muted line just above the
fork/usage row in the exact forms `1 task running`, `2 tasks and 3 subagents
running`, `1 task and 1 subagent running` and `1 subagent running`, with no row
when nothing runs. The summary has no leading mark, no commands, no names and
no clock — only the count grammar. Clicking it opens the popover above, whose
muted `Background tasks` title sits over exactly one row per live task or
subagent: the shared mark and the title, vertically centred, with no status
word after a dot, no terminal clock, no trailing chevron and no box around the
row. Only a stopwatch timer keeps its reading. Hover draws a 1 px bordered row
at the standard row radius/inset and never a fill band
(`running-work-popover-hover-1-*`, `running-work-popover-hover-many-*`). The
set covers tasks only, subagents only and the mixed list, dark and light.

The summary is the newest item only while the main thread is idle. A running
turn hides it, and a prompt that arrives later hides it until that prompt is
answered and the pane is idle again; the tasks themselves keep running and stay
reachable from the terminal rail and history. `running-summary-visible-idle-*`
shows it at the new end, `running-summary-hidden-working-*` and
`running-summary-hidden-later-message-*` show the two hidden states, dark and
light.

Transcript chronology (`transcript-message-during-chain-*`,
`transcript-queued-autosend-order-*`, `tool-chain-ordering-*`,
`tool-chain-new-turn-tool-*`): a new turn's live tool and thinking rows land
below the newest user prompt, never on the previous turn's assistant row above
that prompt and never above the message itself. Queued prompts append after the
run they waited on, in send order, with each answer between its prompt and the
next one.

Context ring (`context-indicator-*`, `context-popover-*`): the composer ring
follows real usage and opens its usage popover on a primary press in both the
main and fullscreen-panel composers; an empty/new conversation draws no ring
until it has content (`context-indicator-empty-main-*`,
`context-indicator-empty-panel-*`, `context-popover-press-main-*`,
`context-popover-press-panel-*`).

The shared status-mark vocabulary (`status-marks-*`) is the real icon set used
by the popover, the side-panel subagent strip and the Overview menu: a running
terminal and a distinct finished terminal, the stopwatch for timers and the
robot for a subagent. There is no failed/error mark, no eye for "seen" and no
pause glyph; a non-zero exit is an ordinary finished run. The current plan step
draws its own two vertical bars inside a circle. Only actively-thinking work
paints the spinner ring, the same `RunningIndicator` element the turn footer
uses.

Tool rows never draw an error/failed state: no red icon, red chevron, red text,
failed mark or `· N failed` sentence. A command that exits non-zero is still a
normal tool row and its expanded log may show the output; its footer reads
`status: done` with a neutral exit code. The only adornment a tool row carries
is a muted shield icon immediately after the action text (same baseline, before
the disclosure chevron, not at the row end and never replacing the row icon)
when a sensitive command was auto-approved and ran without asking the user; its
tooltip/accessible label says `Auto-ran a sensitive command without asking`.
Ordinary commands carry no shield. Previews:
`tool-chain-failed-normal-{dark,light}`, `tool-chain-sensitive-shield-{dark,light}`
and `tool-chain-normal-no-shield-{dark,light}`.

The transcript also carries the expandable 1 px-border cards (`chat-questions-*`,
`chat-steps-*`, `chat-command-*`): the questions card has an "N questions"
header with the side-question glyph, bold questions and muted recommended
answers separated by 1 px rules; the terminal command card keeps the command in
its header and its monospace output in a scrollable body; the work thread is
the "Worked for X › n/m steps" row opening onto the done/active/pending
checklist. `chat-*-compare-*` places the supplied target and the Goble render
side by side at the same scale with the score. Markdown and CSV tables
(`chat-table-fit-*`, `chat-table-wide-*`, `chat-table-narrow-*`,
`markdown-table-preview-*`) are one standard-radius card: the border, raised
header fill, body and horizontal scroll viewport are clipped to the same
rounded corners, and the corners hold while the columns scroll. A table that
fits fills the lane; a wider one gets one horizontal viewport with a visible
track/thumb and edge fades, while the transcript itself never scrolls
sideways.

Inline code and file/command tags (`chat-inline-chips-*`) are chips on the
text's own line box: readable ink over a heavily desaturated accent tint mixed
against the message surface, the same inset on both sides, and a rounded fill
that never drops below the line. Links keep the accent ink and no chip. The
chat highlight and the inline chip share one **live Appearance accent**
(`accent-highlight-*`, `accent-chip-*`): the highlight is that accent mixed
toward the background and the chip is the same accent mixed much further toward
the surface — a custom accent from Settings → Appearance repaints both. The
sidebar's active project row (`accent-folder-*`) keeps its previous Focus-blue
folder glyph and the normal `Text` label: the project/folder NAME is never the
accent (a custom accent does not repaint it either), and selected/hover state
is expressed by the row band. The
end-of-turn artifact card (`chat-artifact-card-*`, `chat-artifact-cards-*`,
`chat-artifact-none-*`) sits directly above "N files changed": a 1 px-border
rounded card with the document mark, the bold title and the Markdown-stripped
opening clamped to three lines; several artifacts stack newest first, and a
turn that wrote no `.goble` document draws no card at all. Artifact ownership
is scoped to one project workspace, one conversation, and the turn that wrote
the document (`artifacts-scope-alpha-*`, `artifacts-scope-beta-*`,
`artifacts-scope-turn-*`): switching projects switches the list instead of
showing the home directory's or a sibling conversation's documents, and a
turn's card names only that turn's file (`artifacts-scope-plan-*` now shows a
written `plan-delivery.md`). A multi-step plan checklist (`update_plan` / todo
list) stays in the chat tool flow and never creates an artifact or a synthetic
`plan:<id>` row (`plan-tool-no-artifact-*`); only a real detailed plan `.md`
file the model writes becomes the turn's artifact card and project artifact
(`plan-doc-artifact-*`). Background Tasks follow the DSH harness classification:
only a detached shell/terminal/workflow started with `run_in_background: true`
(or a foreground shell promoted to a background job on timeout) is listed;
foreground commands, timers, lookups and plan calls are not
(`background-foreground-only-*`, `background-true-task-*`).

The topbar Search opens the centered spotlight (`spotlight-*`): scope pill,
query field, sort/filter menu and real conversation rows. `spotlight-compare-*`
puts the supplied reference and the Goble render side by side at the same full
window scale. Files open in the right panel's file tab (`side-files-*`), not a
main pane; the left sidebar carries Projects/Conversations only and no file
tree (`sidebar-no-files-*`). Opening a file from the chat transcript replaces
any generic Files tab with that file's own tab and names the chip after the
file (`chat-file-tab-*`); a second file from chat updates that file tab
(`chat-file-tab-second-*`). The generic Files/Open File surface still opens
explicitly from Overview. A file tab draws the workspace tree beside the
file under the tab's one topbar (`side-file-tree-*`): the tree is opened from
the Review rail/diff, from the tree itself and from a link, its divider is
dragged to resize the column, and the topbar's panel control folds it away.
The viewer fills that tab flush to its edges (`side-file-tab-flush-*`): a code
body keeps only its own line-number gutter, Markdown keeps its one documented
5–7 px text inset (`side-file-tab-markdown-*`), and an image is fitted and
centred (`side-file-tab-image-*`). The file scrolls under a fixed topbar and
tree with the wheel/trackpad — vertically to the end of the file
(`side-file-tab-scroll-middle-*`, `side-file-tab-scroll-end-*`) and
horizontally for a long line — under a thin 3 px scrollbar; the tree scrolls
independently.
The side panel's "Open File" action opens the recent-file spotlight
(`file-spotlight-*`), not a tree surface: the real workspace files, newest
first, the first four rows and a muted "Show N more…" row that expands to the
whole list, and a query field that filters them. `file-spotlight-expanded-*`
is the expanded list. Choosing a row opens that file in a file tab with the
tree beside it and closes the spotlight; an empty workspace says so. The
review surface follows `review_target.webp`:
flush, square, full-width file rows with no card fill, border, radius, gutter
or outer inset. Each header carries the real per-extension file icon (Rust,
Python, TypeScript/JavaScript, JSON, Markdown, SVG, TOML, shell, ...), bold
name, left-truncated path, counts and a trailing chevron. Selection paints no
persistent band; only the pointer's hover band marks the filename row. The
expanded file shows its inline diff directly under that row, flush to the list
edges, with one right-aligned line-number gutter (new-file numbering, removed
lines keeping their old number in the same column), full-width add/del bands
and syntax colours; a fixed 260 pt Files Changed rail sits on the right with
the same flat rows and typed icons. The review topbar ends in the More kebab
and the round panel menu, and a 1 px rule separates panel 1 from panel 2; tabs
and title centre on the 44 pt bar. `review-compare-*` is the same-scale
side-by-side; `filediff-card-collapsed-*` and `filediff-card-expanded-*` show
the flush list and the one gutter surviving the file row's collapse and expand.
The diff rows carry no `+`/`-` sign column (JA): the full-width add/del band and
the muted, right-aligned gutter number are the only change signals, and the
gutter is measured from the widest digit run plus a small 4/6 px pad. The code
column begins at the gutter edge, so removing the signs leaves no gap.
`filediff-no-signs-single-hunk-*` and `filediff-no-signs-multi-hunk-*` pin the
one-digit and three-digit gutters, context/added/removed rows, hunk headers and
the multi-hunk gap in dark and light.
The syntax previews (`syntax-diff-{rust,typescript,python}-{dark,light}` and
`syntax-chat-code-{dark,light}`) pin the one highlighter path: function names
keep the theme's Function Definition colour on context, added and removed rows
while the add/del bands stay behind the text, and a chat fenced block wears the
same runs. `syntax-review-{typescript,rust}-{dark,light}` is the same
highlighting in the real Review side panel: a close-up of a multi-hunk changed
file with a function declaration and calls, keyword, type, string, number and
comment each in its own theme foreground, the add/del bands behind the code,
and the gutter numbers outside the token palette. They are rendered by
`apps/desktop/examples/syntax_colours_preview.rs` and
`apps/desktop/examples/review_syntax_preview.rs`; the diff scenes are the
product `FileDiffView`, the review scenes are the real `RootView` side panel,
and the chat scene is the production `ChatView` transcript with its shipped
code-card builder.
The side panel
launcher follows
`side_panel_launcher_target.webp`: capsule search with a blue focus ring,
hover-card rows (Review/Open File/Terminal/Browser/Side Question/Plugins), a
Background Tasks count pill with four rows and See all;
`launcher-compare-*` is the same-scale comparison. The tab-strip
evidence shows multiple chips, a hovered chip with its radial close-X patch
and the pinned `+` menu (`side-tabs-hover-*`, `side-tabs-add-*`). The close X
reserves no width: `side-tabs-rest-*` and `side-tabs-hover-*` are the same
chips at rest and under the pointer, with Side Question selected in the rest
frame so its resting pill can be measured against the hover chip, and
`side-tabs-icons-*` shows every kind's leading glyph (Side Question, Files,
Terminal, Task output, Review, Browser) inside pill chips. `side-tabs-long-*`
and `side-tabs-narrow-*` (dark and light) pin long titles: the label is
ellipsized and hard-clipped to its one-line box inside the chip (never past
the pill or over a neighbour/`+`), the inner chip keeps a selected or hover
fill, and the hovered chip's close X sits on a radial dissolve centred under
the button, using that pill's own fill (`Selected` or `Hover`). The radial
patch is clipped to the label box inside the pill, so it dissolves the
trailing glyphs into the fill without touching the pill edge (no hard seam on
the selected pill) or the leading icon; its solid core matches the close
circle, so the fade starts at the X and runs out over the trailing label
instead of hard-clipping at the button. The tight high-scale close-ups
`side-tabs-closeup-selected-long-*`, `side-tabs-closeup-hover-long-*`,
`side-tabs-closeup-normal-*` and `side-tabs-closeup-short-*` (dark and light)
isolate the selected long-title dissolve, the hovered long title, a normal
resting pill and a short title. The normal hover scene is the leftmost long
chip and `side-tabs-long-right-hover-*` is the rightmost, with the narrow
scenes covering the minimum-width panel and the overflowing strip. The Side
Question's origin and insert pass adds `side-origin-*`: the muted branch header
(`Started during “…”` + Show) on the side bubble and the
`Insert into main conversation` footer action; `side-insert-chip-*` shows the
tinted blue queued chip (side-question glyph, blue title, muted continuation,
dismiss) above the MAIN composer with the footer unchanged. The shell material
(topbar, sidebar) is the grey `Surface`; the content
material (`ContentBg`, the shell Bg pushed toward black) is shared by the
panes, cards, workspace sheet, chat lane, spotlight and settings sheet. There
is no border, rounded casing, shadow or 4 px band around content; the only
separation is the full-height 1 px main/side hairline. The topbar's two panel
toggles use DSH's own `panel-left-outline` glyph and its mirrored right-hand
twin. The active conversation title is a rounded pill that turns into an inline
editor with a selected value and caret on click; Enter commits through the
durable rename path, Escape cancels, and a hover tooltip reads "Edit
Conversation Title". Narrow Settings keeps page navigation in one floating
hamburger instead of the rail. The Settings sheet uses a full-height
secondary rail (small muted heading, primary-text menu labels, no search field,
no user footer, no row/section rules) and long 120 pt Interface Layout tiles
with an 8 pt gap.

## GQ: Customizations → Plugins surface

The Customizations page opens with one large **Customizations** heading (no
tagline) and hosts the real Plugins inventory: section headers with count
badges and `+ Create`, a single-column plugin list, and the grouped Skills &
Rules, Custom Agents and MCP Servers lists. The inventory has two plugin cards, Subagent and Remote Execution,
followed by four settings rows: Search mode, Agent loop, Shell limits and
Subagent limits. Each configurable surface has exactly one entry — the former
Web Search and fetch, Agent Loop and Shell cards were folded into those rows,
so no label appears twice. Every row carries a DSH icon and the icon mapping
table (with the swap path) lives in [`plugins.md`](plugins.md).

Every card and row is flat at rest — no card fill, border, divider or shared
group panel — and becomes the sidebar conversation row's 12 pt `Hover` card
only under the pointer, one row at a time, without moving the row. Skills &
Rules rows draw only the slash command, the Built In badge and the description
(no leading icon). The kebab, create menus, counts, collapse chevrons and empty
states are live. Title, rest, per-row hover, narrow and MCP chip sheets are in
[`plugins-title-*`, `plugins-page-*`, `plugins-hover-plugin-*`,
`plugins-hover-skill-*`, `plugins-hover-agent-*`, `plugins-hover-mcp-*`,
`plugins-mcp-expanded-*`, `plugins-mcp-chips-*`, `plugins-mcp-chip-hover-*`,
`plugins-mcp-chips-narrow-*` and `plugins-narrow-*`](previews/),
dark and light, generated by `apps/desktop/examples/plugins_preview.rs`. MCP
tools are mono pills in a wrapping flow, not a checked vertical list. The
generator mounts the real `RootView`; the page is
`customizations::build_customizations_page`, and the Blender server is preview
data inserted into that live model, never a preview-only row or chip builder.

### Plugins → Subagent limits

The Plugins inventory ends with a **Subagent limits** row (sliders glyph,
Built In badge, and the stored pair such as `1 depth · 8 parallel`). Clicking it
pushes a full settings-style surface over the still-mounted Plugins page, with a
**Back** control at the top and `Escape` as the same action; both preserve the
page's scroll position, hover/selection and any uncommitted draft. The surface
has the page title and description, one bordered card with **Maximum recursion
depth** (default **1**, whole number 0–8) and **Subagent parallelism limit**
(default **8**, whole number 1–64), inline red validation for empty/non-
integer/out-of-range values, and a page action row below the card with `Reset`
and `Save` right-aligned — outside the card's border, not inside it. Values
persist as `[app] max_subagent_depth` and `[app] subagent_parallelism` through
the settings file service; the harness reads them per turn and the spawn
registry enforces the depth and live-child caps.

Previews: [`plugins-subagent-limits-entry-*`, `plugins-subagent-limits-surface-*`,
`plugins-subagent-limits-validation-*`, `plugins-subagent-limits-saved-*` and
`plugins-subagent-limits-narrow-*`](previews/), dark and light, generated by
`apps/desktop/examples/plugins_preview.rs` from the real `RootView`.

## GW: Native photo and video previews

Clicking an image or video in the Files tree, a file row or a changed-file row
opens a native preview tab in the side panel, not a text tab: the same chip
geometry, typed image/video glyph, filename label, close X, breadcrumbs/path
row, kebab and file context menu as the File tab, with one chip per path and
reactivation on a second click. The photo surface decodes in-process with the
`image` crate (PNG/JPEG/WebP/GIF/BMP/ICO; SVG through `resvg`; AVIF reports an
honest unavailable decoder), fits or draws at 1:1, zooms with the wheel and
pans by dragging, paints a neutral checkerboard behind transparency, and shows
the pixel dimensions, format and file size. The video surface decodes MJPEG in
an AVI container in-process — no webview, no OS player — and provides
poster/first frame, play/pause, seek/time, volume/mute, loop, expand, window
fullscreen and Space/arrow keys; unsupported containers keep the tab and state
the codec reason. Both decode off the UI thread and closing the tab drops the
decoder. Previews: `preview-image-{fit,zoom,transparent}-*`,
`preview-video-{paused,playing,seek,fullscreen}-*`,
`preview-multiple-tabs-*` and `preview-non-media-*`, dark and light, generated
by `apps/desktop/examples/media_preview_preview.rs`.

## Skill document front matter in the Markdown viewer

Opening a `SKILL.md` (from the Customizations skill list or the file tree) lands
in the formatted Markdown document view by default. Its leading YAML front
matter is parsed instead of drawn as Markdown/source: the viewer shows a muted
`name` label with its value and a muted `description` label with its wrapped
value in one aligned two-column metadata block, then the Markdown body without
the block. Single/double quoted and folded/literal/multiline descriptions
resolve to their text; skill UI keys (`metadata.icon`, `metadata.summary`,
`disable-slash-command`, nested mappings) never appear as document metadata.
Missing or malformed front matter falls back gracefully: no metadata rows and
no raw YAML block in the formatted view. Previews:
`skill-frontmatter-{mcp-app-development,quoted-folded,missing-frontmatter}-{dark,light}`
from `apps/desktop/examples/skill_frontmatter_preview.rs`.

## Composer caret stays on the glyph boundary (device scale)

The composer editor rasterizes its run at `font_size * render_scale`, and
fontdue rounds every glyph advance up to a whole device pixel. Measuring the
caret at the logical size therefore summed a different pen and walked up to
half a point per character away from the text end on a 2x display. `TextArea`
now measures its caret, selection, click boundaries and folded rows at the
frame's device scale and divides back, and `Text` can reserve the rows the
physical run really takes; the window publishes the frame scale through
`AppContext::render_scale` (the headless rasterizer publishes its own scale
too). This is the production measurement, not a per-frame offset. Regression
tests in `goble_ui::elements::text_area` assert the caret origin against the
physical pen for every prefix of a long typed draft with double/trailing
spaces, a folded row, a selection edge, an unwrapped line past its visible
edge, and a multi-line mono row, all at scale 2. The screenshots are
`composer-caret-{mid,end}-{dark,light}` (a real `ChatComposer` with the caret
between two words and after the final character), generated by
`cargo run -p goble-ui --example composer_preview -- --scene
composer-caret-mid --theme dark --scale 2`.

## Agent CLIs list: four rows first, then `Load more`

Settings → Providers → Agent CLIs shows at most the first four rows in catalog
order on first view (configured/detected CLIs first, then the catalog, keeping
catalog order inside each group). The header badge always counts every CLI in
the full catalog, not just the visible slice. When the catalog has more than
four rows a full-width `Load more` row sits at the bottom of the same card;
clicking it reveals **all remaining rows in one click** (not another four-row
batch), removes the `Load more` row, and keeps the expanded state in app state
(`SettingsUiState::agent_clis_expanded`) so it survives per-frame rebuilds and
fold-state changes. With four or fewer rows there is no `Load more` row, and
Models/Agent CLIs tabs and row click → configuration overlay behavior are
unchanged. Tests cover 0/1/4/5/12 rows and expansion; previews:
`models-agent-clis-list-*` (first view with `Load more`) and
`models-agent-clis-expanded-*` (after `Load more`), dark and light.

## Model lists: iconless rows keep an empty icon slot

In every model list (composer model popover, Settings → Models, and the
Agent CLIs list), a provider heading or model row whose provider/harness has
no known icon reserves the exact same leading icon slot width and leaves it
empty: no generic fallback glyph (no `plug`/`harness-goble` substitution), no
left shift, so labels stay aligned with iconed rows. The empty slot is kept in
selected, hover/active and disabled states too (composer rows and Settings
list rows). The Models previews mix DeepSeek's iconed rows with the iconless
Local provider, the Agent CLIs previews mix Codex/Claude/Aider with the
iconless Acme CLI, and the composer previews mix the iconed catalog providers
with the iconless `Acme (custom)` group — dark and light:
`composer-model-open-*`, `composer-model-many-*`, `popover-scale-model-open-*`,
`models-list-*`, `models-add-closed-*`, `models-agent-clis-list-*`,
`models-agent-clis-expanded-*`, `models-agent-cli-return-*`. Regression tests live in
`goble_ui::elements::model_tray`, `goble_ui::elements::popup_menu` and
`goble_app::ui::settings_category_tests`.

## SSH workspace window

Connecting a workspace over SSH opens a separate Goble window with its own
session/state; the local window stays on This Computer. Connecting never adds a
project row to either sidebar: the local window's Projects stay exactly as they
were, and the remote window's Projects come only from its own isolated store
(empty until remote projects exist). Remote projects are ordinary project
folders (folder icon, nested conversations, add menu/select), never tagged or
filtered as SSH/synthetic entries; local and remote project lists never mix in
either direction. The remote window probes the host and picks the runtime: in
development (or whenever the local runtime is newer by version/timestamp) it
uploads the local `goblin` runtime with SCP; a release/bundled runtime or an
already-current remote install is kept and only its server is started — an
install completed in the same session is not repeated. The log records the
chosen runtime and reason. While connecting the remote window shows only a
simple notice (`Connecting to <host>`, no step/progress checklist card) and a
failed attempt shows the error plus a clear `Retry` button that opens a fresh
connection. The single interchangeable connection status line lives in the
main window's centered `Open SSH Host` overlay: a small spinner plus
`Preparing SSH connection…` → `Installing Goble to remote host…` → `Starting
Goble server on remote…` → `Connected` (or the error), replacing the previous
line in place; the overlay lays out its heading, description, input + Connect
button, SSH config row and host list as one centered coherent block. The SSH
window is always ONE pane: the notice fills the single workspace sheet (no
split or extra empty pane) and the connected workspace is the normal single
agent view; the local window also stays single-pane. Directly above Settings
the workspace selector shows the terminal glyph, `SSH: <host>` and a chevron;
the popover shows `Connected to <host>` with a check, separator, `Switch To` /
`This Computer`, separator, and `Stop SSH Server...`. Stop kills only the remote
Goble server process (never sshd/host), closes the SSH tunnel and closes the
remote window; the local window stays open and reconnecting opens a fresh
window/connection. Only the remote window's sidebar/topbar chrome takes the
slightly tinted secondary surface (derived from the running theme tokens);
content surfaces match the local window in dark and light. Previews:
`ssh-window-local-*`, `ssh-window-remote-connected-*`,
`ssh-window-remote-projects-empty-*`, `ssh-window-remote-popover-*`,
`ssh-window-remote-preparing-*`, `ssh-window-remote-installing-*`,
`ssh-window-remote-starting-*` and `ssh-window-remote-error-*`, plus the
centered overlay and its one-line status `ssh-host-overlay-normal-*`,
`ssh-host-overlay-narrow-*` and
`ssh-host-overlay-status-{preparing,installing,starting,error}-*`, dark and
light, generated by `apps/desktop/examples/ssh_window_preview.rs` and
`apps/desktop/examples/workspace_ssh_preview.rs` from the real `RootView`.

## Bottom-right announcement / toast stack

Turn-finished and turn-failed reports from the global Inbox and the sidebar's
session notices share one bottom-right stack anchored low to the window corner
(16 pt side and 20 pt bottom margins, clamped on narrow windows; on chat it
sits over the composer, which is acceptable for transient notices). Cards are
340 pt wide with 15 pt vertical padding — slightly narrower and a bit taller
than the earlier 380 pt card. One card sits fully visible; the collapsed stack
caps at four cards total (front plus three behind), with older live cards held
back from the stack. Each card behind is progressively smaller — 94%, 88% and
82% of the front card's width and height — and right-edge anchored, peeking
upward by a small step so the stack recedes compactly above the front card
instead of fanning out to the left. The shrunk back cards are casing-only (no
text or controls). Hovering or focusing the stack expands every live card into
a vertical list of full-size cards (oldest at the top, newest at the bottom,
each with its own close ✕); leaving collapses it back. Each card is
natural-language text plus the close ✕ only — no status glyphs, titles or
inline actions — with a subtle success/error tint on the neutral raised
surface and wrapped long text. Announcements keep a 6-second base lifetime
and, when stacked, expire one at a time oldest-first with a 2-second stagger so
each remaining card stays readable as the stack shrinks with no gap. Previews:
`toast-single-*`, `toast-failure-*`, `toast-stack2-*`, `toast-stack-*`,
`toast-stack5-*`, `toast-sequential-*`, `toast-list-*`, `toast-narrow-*` and
`toast-narrow-stack-*`, dark and light, generated by
`apps/desktop/examples/toast_stack_preview.rs` from the real `RootView`.
Regression tests live in `ui::toast_stack` and `state::ui_state::inbox`.

## Preview provenance

The committed previews in this audit are product renders, not hand-built
lookalikes: the side-panel topbar sheets (`docs/design/side-panels/topbar-*`)
and the side-panel terminal/file sheets mount the real `RootView`; the
Customizations/Plugins sheets go through the real `RootView` and
`build_customizations_page`; the chat code sheets use the shipped
`ChatView`/`FileDiffView`; and the native photo and video previews
(`preview-image-*`, `preview-video-*`, `preview-multiple-tabs-*`,
`preview-non-media-*`) plus the file-tab image (`side-file-tab-image-*`) open
their tabs through the app's production state and draw inside the real
`RootView`. The mini-composer sheets (`mini-composer-*`) are the same real
window with the side panel genuinely fullscreen and the production
`ChatComposer` floating over its content; the main pane's own composer is never
the mini and keeps its normal card in the wide control. The old synthetic
goble-ui example was removed. The
hand-built plugins icon-map card sheet and the duplicate chat-code example were
removed rather than kept as preview-only components. New preview scenes should
seed app state and render the product builder that ships, not assemble a
private copy of the surface.

## Design sheets PDF

[`goble-design-sheets.pdf`](goble-design-sheets.pdf) collects every current
sheet at full resolution, one image per page: the component catalog
(`catalog/`), the side-panel surfaces (`side-panels/`) and the latest product
previews (`previews/`). It is regenerated from those PNGs; the images remain the
source files.
