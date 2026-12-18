# Goble chat component catalog

A measured catalog of the components the chat transcript draws, rendered from
the real builders rather than from a mock. Every page is one component/state
in one theme, with a clean specimen, the same state annotated with measurement
guides, and a table of the values printed in points.

- **PDF:** [chat-components-catalog.pdf](chat-components-catalog.pdf) — 42 pages
  (21 states × dark and light), one component/state per page.
- **Source pages:** [chat-components/](chat-components/) —
  `<slug>-<theme>.png`, rendered at 2× (2000 px wide, 1000 pt logical).
- **Generator:** `cargo run -p goble-app --example component_catalog -- chat`
  (optional family filter: `-- chat terminal`). The example also assembles the
  PDF in the same run, so the PNGs and the PDF cannot drift apart.
- **No app behaviour changed:** the only non-example file is a `flate2`
  dev-dependency used to embed the page images in the PDF.

## How a page is measured

Each page has two copies of the same real element tree:

1. **Clean** — the component as drawn by its production builder.
2. **Annotated** — the same state with guides painted on the laid-out bounds:
   `W`/`H` overall dimensions, the horizontal and vertical insets, the corner
   radius, the type size/weight, and the left/right alignment edges. The guide
   colour is `Focus` mixed toward `Bg`; labels are `Text`/`Focus`.
3. **Measured values** — the exact token or constant behind each number,
   printed beside the component.

The source PNGs are 2× (2 device pixels per logical point). The PDF places
each 2000 px page on a 680 pt-wide page with proportional height, so the PDF
carries about 2.94 source pixels per point and stays crisp at print size.

Bubble-based specimens are measured across the transcript **lane** (760 pt).
Their `ChatMessageBubble` band inset is `BAND_PADDING_X 16` /
`BAND_PADDING_Y 10`, so the real row/card is **728 pt** wide
(760 − 2 × 16). The direct cards (plan, changes) are measured at their own
760 pt card width. This distinction is printed on every affected page.

## Themes and tokens

Both themes use the same geometry; only the theme slots change. Colours come
from `ColorToken` in `crates/goble-ui/src/theme.rs`: `Bg`, `SurfaceRaised`,
`Border`, `Text`, `Muted`, `Accent`, `Success`, `Error` (and `Focus` only for
the catalog guides). Radii come from `Radius` (`Default = 8`) plus the
component's own extra: chat body card **16**, plan/changes card **12**,
work-thread casing **10**, hover band **6**, Review pill **7**.

## Index

| Pages (dark / light) | Component · state | What it shows | Source PNG | Logical size (pt) |
| --- | --- | --- | --- | --- |
| 01 / 22 | **Tool run — preparing** | Pending call; the parent reads `Running N commands`. | [dark](chat-components/tool-run-preparing-dark.png) · [light](chat-components/tool-run-preparing-light.png) | 1000 × 652 |
| 02 / 23 | **Tool run — running** | Live parent; the member row shimmers in the animated frame. | [dark](chat-components/tool-run-running-dark.png) · [light](chat-components/tool-run-running-light.png) | 1000 × 652 |
| 03 / 24 | **Tool run — done (anatomy)** | Completed run; the full guide set is on this page. | [dark](chat-components/tool-run-done-dark.png) · [light](chat-components/tool-run-done-light.png) | 1000 × 652 |
| 04 / 25 | **Tool run — non-zero exit** | Ordinary neutral row; no failed suffix or error token. | [dark](chat-components/tool-run-error-dark.png) · [light](chat-components/tool-run-error-light.png) | 1000 × 652 |
| 05 / 26 | **Tool run — stopped** | User stop recorded as Error; no separate stopped token. | [dark](chat-components/tool-run-stopped-dark.png) · [light](chat-components/tool-run-stopped-light.png) | 1000 × 652 |
| 06 / 27 | **Tool run — expanded** | Parent opened to the real member row at the 22 pt indent. | [dark](chat-components/tool-run-expanded-dark.png) · [light](chat-components/tool-run-expanded-light.png) | 1000 × 704 |
| 07 / 28 | **Tool call — standalone** | Spawn row that ends a run: verb, name, chevron. | [dark](chat-components/tool-call-generic-dark.png) · [light](chat-components/tool-call-generic-light.png) | 1000 × 652 |
| 08 / 29 | **Tool call — expanded body** | Standalone row over the bordered result card. | [dark](chat-components/tool-call-expanded-dark.png) · [light](chat-components/tool-call-expanded-light.png) | 1000 × 1016 |
| 09 / 30 | **Tool call — file row** | Verb-only ACTION; full path, content and counts live in the expanded detail. | [dark](chat-components/tool-call-file-dark.png) · [light](chat-components/tool-call-file-light.png) | 1000 × 1172 |
| 10 / 31 | **Terminal command — running** | Prompt + cwd, `❯` command, output, hover copy/filter. | [dark](chat-components/terminal-command-running-dark.png) · [light](chat-components/terminal-command-running-light.png) | 1000 × 871 |
| 11 / 32 | **Terminal command — done** | Same block after success; the running pole is gone. | [dark](chat-components/terminal-command-done-dark.png) · [light](chat-components/terminal-command-done-light.png) | 1000 × 851 |
| 12 / 33 | **Terminal command — error** | Error wash at alpha 22 and the 3 pt Error pole. | [dark](chat-components/terminal-command-failed-dark.png) · [light](chat-components/terminal-command-failed-light.png) | 1000 × 831 |
| 13 / 34 | **Terminal command — prompt** | A shell prompt replaces the plain working-directory label. | [dark](chat-components/terminal-command-prompt-dark.png) · [light](chat-components/terminal-command-prompt-light.png) | 1000 × 831 |
| 14 / 35 | **Bash output — multi-line** | One-line command header, stdout below it, done/exit footer. | [dark](chat-components/bash-output-multiline-dark.png) · [light](chat-components/bash-output-multiline-light.png) | 1000 × 1090 |
| 15 / 36 | **Bash output — wrapping** | One over-wide stdout line wraps in the output block. | [dark](chat-components/bash-output-wrapping-dark.png) · [light](chat-components/bash-output-wrapping-light.png) | 1000 × 1038 |
| 16 / 37 | **Bash output — stderr** | stdout + stderr in one block, failed/exit footer. | [dark](chat-components/bash-output-stderr-dark.png) · [light](chat-components/bash-output-stderr-light.png) | 1000 × 1018 |
| 17 / 38 | **Plan — chain header** | Elapsed, disclosure chevron, two-bar progress mark and `done / total steps` on the tool-chain header. | [dark](previews/plan-3of4-collapsed-dark.png) · [light](previews/plan-3of4-collapsed-light.png) | 920 × 680 |
| 18 / 39 | **Plan — steps expanded** | Headerless step rows (muted grey done checks, two-bar active progress mark, empty pending ring), no title, description or rules. | [dark](previews/plan-3of4-expanded-dark.png) · [light](previews/plan-3of4-expanded-light.png) | 920 × 680 |
| 19 / 40 | **Plan — narrow chat** | The same card shrinks to the pane instead of spanning it. | [dark](previews/plan-4of4-expanded-narrow-dark.png) · [light](previews/plan-4of4-expanded-narrow-light.png) | 460 × 760 |
| 20 / 41 | **Changes — collapsed** | `N files changed`, +/− counts, Review action. | [dark](chat-components/changes-card-collapsed-dark.png) · [light](chat-components/changes-card-collapsed-light.png) | 1000 × 672 |
| 21 / 42 | **Changes — expanded** | One real file row per changed file, both counts. | [dark](chat-components/changes-card-expanded-dark.png) · [light](chat-components/changes-card-expanded-light.png) | 1000 × 890 |

## 1. Tool call / run row

Source: `crates/goble-ui/src/elements/chat_message_bubble/tool_call.rs`,
`tool_body.rs`, `crates/goble-ui/src/elements/chat_typography.rs`,
`crates/goble-core/src/harness/presentation.rs`.

A run of execute calls collapses to one real parent row. The parent's verb is
the status: `Running N commands` for Pending/Running and `Ran N commands` once
settled. Tool rows have no error/failed visual state: a non-zero exit or an
`Error` status still draws an ordinary row, with no red icon, chevron, text,
failed mark or `· N failed` suffix. The only adornment a call row may carry is
a muted shield icon immediately after the action text — same baseline, before
the chevron, not at the row end and never replacing the row icon — shown when a
sensitive command was auto-approved and ran without asking the user; its
tooltip/accessible label explains that. Ordinary commands carry no shield. A
user stop is stored as `ToolCallStatus::Error` with the stop result; Goble has
no fifth status value, so there is no separate stopped glyph or colour.

| Measurement | Value | Source |
| --- | --- | --- |
| Row type | **14 pt / 400**, line **24** | `chat_typography::BODY_SIZE 14`, `BODY_LH 24/14` |
| Disclosure chevron | **14 pt** (the row font size), **6 pt** after the visible text; tight SVG, no paint nudge | `DISCLOSURE_CHEVRON_SIZE` / `disclosure_chevron` |
| Parent ↔ member gap | **2 pt** | run block spacing |
| Member indent | **22 pt** | `chat_typography::BODY_INDENT` |
| Transcript band inset | **16 pt** horizontal, **10 pt** vertical | `BAND_PADDING_X/Y` |
| Row / lane width | **728 pt** inside a **760 pt** lane | `760 − 2 × 16` |
| Hover band | inset **6 / 4**, radius **6** | `tool_row_hover_inset`, `HoverRow` |
| Body gap | **4 pt** | `single_call_column` spacing |
| Body card | border **1 pt**, radius **16 pt** | `tool_body_card`, `chat_typography::card_radius` |
| Body padding | **12 / 12 / 16 / 12** | `chat_typography::CARD_PADDING` |
| Body type | **11 pt mono**, line **16** | `CODE_SIZE 11`, `CODE_SMALL_LH 16/11` |
| Body viewport cap | **236 pt** inner | `CARD_MAX_INNER_HEIGHT` |
| File row icon | **14 pt** coloured type icon in the label's **24 pt** line box | `FileTypeIcon` |
| File row chips | **11 pt mono**, fill `Selected`, radius **6**, padding **5 / 1**, on the row baseline | `compact_chip` |
| File diffstat | `+` = `Success`, `−` = `Error` | `changed_chip` |

States: [preparing](chat-components/tool-run-preparing-dark.png),
[running](chat-components/tool-run-running-dark.png),
[done / anatomy](chat-components/tool-run-done-dark.png),
[error](chat-components/tool-run-error-dark.png),
[stopped](chat-components/tool-run-stopped-dark.png),
[expanded run](chat-components/tool-run-expanded-dark.png),
[standalone call](chat-components/tool-call-generic-dark.png),
[expanded body](chat-components/tool-call-expanded-dark.png),
[file row](chat-components/tool-call-file-dark.png). Light variants use the
same slugs with `-light`.
Close-ups of the typed file rows: [rest](previews/file-tool-rows-closeup-dark.png),
[hover](previews/file-tool-rows-hover-closeup-dark.png); the light variants
are `file-tool-rows-closeup-light.png` and
`file-tool-rows-hover-closeup-light.png`.

### ACTION line contract

Every tool call draws one **ACTION** line with a fixed **24 pt** row height:

- a short verb — present tense while running, past tense once settled;
- at most one short subject, separated from the verb by a space (no `·` dot);
- a **file family** (`read_file`, `write_file`, `edit_file`, `delete_file`)
  names the file with its **coloured file-type icon and basename** after the
  verb (`Read file  lib.rs`); the full path, diff and content stay out of chat.
  The icon takes the label's whole 24 pt line box and its visible ink sits on
  the text's optical centre (the cap-height band's middle), not the line box's
  centre; every extension uses the same rule, and the asset's intrinsic SVG
  padding is normalised away so one file type cannot sit off the others. A file
  row **cannot expand**: it draws **no chevron and no inline body**, and
  a click opens that file in the side panel's real file tab;
- an **inspect** row (`read_file`) reveals a trailing **`#first–last`**
  line-range chip under the pointer (the rows its result addresses, e.g.
  `#12–48`); no addressable range means no chip. The chip reserves its slot, so
  the row does not move on hover;
- a **modified** row (`write_file`, `edit_file`, `delete_file`) carries a
  separate **`+A −D`** chip immediately beside the name, the same counts the
  changed-files card totals. The range and diffstat chips share the row text's
  baseline and keep their fill under the glyphs, so hover and selection never
  move the row;
- `list_dir` and a skill read are not file rows: they keep their subject-less
  verb (`Listed`, `Read skill`) and their fold chevron;
- no tool-type glyph leads any row;
- the line is laid out on one line and **clipped on the right** inside the
  hover chip. There is no wrap, no second line, no ellipsis at the clip edge and
  no spill past the chip. Hover and the expanded state never change the ACTION's
  height; non-file families keep the **14 pt chevron immediately after the
  visible text**, not at the far right of the row.
- the chevron's tight SVG geometry makes its ink fill the icon square and
  centre on the line's vertical middle at every size; there is no per-usage
  paint offset.
- a non-file subject is one **host or first token**, never a full path, command
  line, JSON payload or result. A command keeps its program and first plain
  argument (`cargo test`); everything else is measured/scrollable detail.
- a non-file action's click toggles the detail.

`crates/goble-ui/src/elements/chat_message_bubble/tool_call.rs` is the single
implementation (`tool_action`, `ActionClip`, `TOOL_ACTION_HEIGHT`).

| Family | Running verb | Settled verb | Compact subject | Expanded detail blocks |
| --- | --- | --- | --- | --- |
| `read_file` / `read` | `Reading file` | `Read file` | basename; hover `#first–last` | opens the side-panel file tab; no inline body |
| `write_file` / `write` | `Editing file` | `Edited file` | basename; `+A −D` chip | opens the side-panel file tab; no inline body |
| `edit_file` / `edit` | `Editing file` | `Edited file` | basename; `+A −D` chip | opens the side-panel file tab; no inline body |
| `delete_file` | `Deleting file` | `Deleted file` | basename; `+A −D` chip | opens the side-panel file tab; no inline body |
| `run_command` / `bash` | `Running command` | `Ran command` | program + first token | command header · output · status/exit footer |
| `grep` / `search` | `Searching` | `Searched` | first token of the pattern | Query · Matches · Status |
| `web_search` | `Searching web` | `Searched web` | first query token | Query · Matches · Status |
| `web_fetch` / `fetch` | `Fetching` | `Fetched` | URL host | URL · Result · Status |
| `list_dir` / `ls` | `Listing` | `Listed` | — | Path · Result · Status |
| `skill` (a `SKILL.md` read) | `Reading skill` | `Read skill` | — | Path (incl. skill name) · File content · Status |
| `memory_search` | `Searching memory` | `Searched memory` | first query token | Query · Matches · Status |
| `search_tool` | `Searching tools` | `Searched tools` | first query token | Query · Result · Status |
| `use_tool` | `Calling tool` | `Called tool` | tool name | Arguments · Result · Status |
| `ask_user` | `Asking` | `Asked` | first question token | Question · Answer · Status |
| `create_agent` / `run_agent` | `Agent` | `Agent` | first description token | Agent/result · Status |
| unclaimed tool (`list_entities`, …) | display name | display name | first string argument token | Arguments · Result · Status |
| plan tool (`update_plan`, `todo_write`, …) | `Plan` | `Plan` | — | the plan card is the detail |

### EXPANDED detail contract

File rows have **no inline detail** in chat: they open the file in the side
panel. For every other family the detail is a **separate card under the
ACTION**, never part of the action chip. Most families compose blocks with
their own caption and capped scroll region (`DETAIL_BLOCK_HEIGHT = 128 pt`):

1. **Request** — the full path, arguments, URL or query, wrapped inside the
   card. Never the shortened ACTION subject.
2. **Content** — `Diff` for a mutation, `File content` for a read,
   `Matches`/`Result`/`Answer` for the others. A structured result's `stdout`
   is used when present.
3. **Stderr** — only when the result carries a separate stderr field.
4. **Status** — `status: running|done` (a non-zero exit is still `done`), the
   exit code when the result states one (neutral when non-zero), the timing
   when present, and the `+A/−D` diffstat for a mutation.

**Run-command is the exception and draws no captions.** Its card is the command
line as a **one-line mono header** (GB clipping: fixed height, right-clipped,
never wrapped; the copy control and, while running, stop sit at the trailing
edge), then the **output block directly beneath it** — stdout and any stderr in
one scrollable, wrapping body — and finally the **status/exit-code footer**. The
`Command`, `Output` and `Stderr` section labels are not drawn. The same
command-over-output shape is used by the in-chat terminal command card.

Long blocks scroll vertically; long lines wrap inside the card. Neither ever
widens or grows the ACTION row above. Command copy/stop controls live in the
command header.

**Preview evidence:** `docs/design/previews/file-tool-rows-read-edit-{dark,light}.png`
(the inspect and modified file rows: icon + basename, no chevron, the modified
row's `+3 −1` chip), `file-tool-rows-hover-{dark,light}.png` (the inspect row's
hover-only `#12–48` chip), `file-tool-rows-open-panel-{dark,light}.png` (the
real side-panel file tab the row's click opens),
`chevron-geometry-normal-compact-{dark,light}.png` (the disclosure chevron in a
normal control and a compact composer chip),
`tool-action-detail-{dark,light}.png` (command header, output, exit code and
status footer with no section captions) and
`compact-chain-chevrons-{dark,light}.png` (L1 + L2 rows, the chevron following
each expanded label).

## 2. Terminal command

Source: `crates/goble-ui/src/elements/terminal_block/{block,data,filter}.rs`,
composed in the transcript through `ChatMessageBubble::terminal_plumbing`.

The chat's terminal section carries one mono prompt row (working directory or
the shell's own prompt, branch, duration), then the real `❯` command line and
its output. The section is command-plus-output only: no `Command`/`Output`
caption is drawn between them. The in-chat terminal command card follows the
same rule, with its command header clipped to one mono line. Copy and filter are
hover-only controls; the catalog specimens paint the real hover state so the
controls are visible. A running block stands a 3 pt accent pole on the left
edge; a failed block washes the whole section in `Error` at alpha 22 and stands
the pole in the Error token.

| Measurement | Value | Source |
| --- | --- | --- |
| Block type | **13 pt mono**, line-height **1.4** → **18.2 pt** | `TerminalTextStyle::default` |
| Prompt row | **Muted**, cap **420 pt** | `PROMPT_MAX_WIDTH` |
| Header spacing | **8 pt** | `HEADER_SPACING` |
| Copy / filter control | **24 × 24 pt**, icon **14 pt** | `BUTTON_SIZE` |
| Command prefix | `❯ ` in `Accent` | `PROMPT_PREFIX` |
| Flag pole | **3 pt** | `FLAG_POLE_WIDTH` |
| Failure wash | `Error` at **alpha 22** | `FAILURE_WASH_ALPHA` |
| Block width in lane | **728 pt** | lane 760 − 2 × 16 |

States: [running](chat-components/terminal-command-running-dark.png),
[done](chat-components/terminal-command-done-dark.png),
[error](chat-components/terminal-command-failed-dark.png),
[shell prompt](chat-components/terminal-command-prompt-dark.png).

## 3. Bash output in chat

Source: `crates/goble-ui/src/elements/chat_message_bubble/{tool_body,tool_call}.rs`
(the expanded execute card), with output lines from `terminal_block/{data,line}.rs`.

The card draws the command line as a **one-line, right-clipped mono header**
(GB: fixed height, copy and, while running, stop controls at the trailing edge),
then the captured **stdout and stderr in one 11 pt mono viewport directly
beneath it**, then the **status/exit-code footer**. It draws no `Command`,
`Output` or `Stderr` captions. Output lines wrap inside the card's content width
and the viewport scrolls after 128 pt; the header itself never wraps or spills.

| Measurement | Value | Source |
| --- | --- | --- |
| Header spacing | **8 pt** between command and controls | `command_detail_card` |
| Copy/stop control | **20 pt** button, **13 pt** icon | `command_control` |
| Command type | **11 pt mono**, line **16** | `CODE_SIZE` / `CODE_SMALL_LH` |
| Command → output | **6 pt** | `command_detail_card` |
| Divider above footer | **1 pt**, **8 pt** above | `Divider::horizontal` |
| Footer top padding | **8 pt** | `command_detail_card` |
| Body type | **11 pt mono**, line **16** | `tool_body_span_row` |
| Card border / radius | **1 pt** / **16 pt** | `chat_typography::card_radius` |
| Viewport cap | **128 pt** | `DETAIL_BLOCK_HEIGHT` |
| Card padding | **12 / 12 / 16 / 12 pt** | `chat_typography::CARD_PADDING` |
| Card content | **700 pt** | 728 − 12 − 16 padding |

States: [multi-line stdout](chat-components/bash-output-multiline-dark.png),
[long-line wrapping](chat-components/bash-output-wrapping-dark.png),
[stderr + exit code](chat-components/bash-output-stderr-dark.png).

## 4. Plan

Sources: `crates/goble-ui/src/elements/chat_message_bubble/plan_card.rs`,
`bubble.rs`, `crates/goble-ui/src/elements/chat_content/{plan,cards}.rs`.

The plan is the first content of the tool chain. Its progress lives on the
chain header, so it stays readable when the run is folded:
`Working for 9m 00s › ◐ 3/4 steps`. The harness `update_plan` tool writes the
list the header and card render; opening the header reveals only the step rows
(done circled check, active spinner, pending empty circle) with no title,
description, status word or separator of its own.

| Measurement | Value | Source |
| --- | --- | --- |
| Card width | content-fit, max **560 pt** | `PLAN_MAX_WIDTH` |
| Card radius / border | **10 pt** / **1 pt Border** | `plan_card.rs` |
| Card padding | **12 × 4 pt** | `CARD_PAD_X` / `CARD_PAD_Y` |
| Chain label / progress | **14 pt / 400** / **14 pt / 500** | `tool_call.rs` |
| Chain mark / chevron | **16 pt** / **12 pt** | `plan_card.rs`, `tool_call.rs` |
| Step row | padding **3 pt** vertical, **22 pt** line | `build_step_row` |
| Step text | **14 pt / 400** (active **500**) | `STEP_SIZE` / `STEP_LINE` |
| Step mark / gap | **16 pt** / **10 pt**; done = muted grey ring + muted check, active = accent ring + two 2 × 6 pt bars, pending = muted empty ring | `MARK_SIZE` / `MARK_GAP` / `PlanMark` |
| Step rules | **none** — the rows are contiguous | `build_plan_rows` |

States: [chain header](previews/plan-3of4-collapsed-dark.png),
[steps expanded](previews/plan-3of4-expanded-dark.png),
[narrow chat](previews/plan-4of4-expanded-narrow-dark.png),
[completion](previews/plan-complete-4of4-expanded-dark.png).

## 5. Changes card

Source: `crates/goble-ui/src/views/chat_view/changed_files_card.rs`.

The compact end-of-turn card: the header states `N files changed`, the
`+added` / `−removed` totals, a disclosure chevron and the Review pill.
Expanding draws one row per changed file with the file-type icon, bold
filename, tail-ellipsized directory and the per-file counts flush right.

| Measurement | Value | Source |
| --- | --- | --- |
| Card radius / border | **12 pt** / **1 pt** | `CARD_RADIUS` / `HAIRLINE` |
| Header padding | **16 / 7 pt** | `ROW_PAD_X` / `HEADER_PAD_Y` |
| Title | **14 pt / 500**, line **20** | `TITLE_SIZE` |
| File row padding | **16 / 6 pt** | `ROW_PAD_X` / `ROW_PAD_Y` |
| Row type | **13 pt**, line **20** | `ROW_SIZE` / `ROW_LINE` |
| File icon / gap | **15 pt** / **8 pt** | `file_row` |
| Filename | **13 pt / 600** | `file_row` |
| Directory | **13 pt / 400 Muted**, tail ellipsis | `TailPathText` |
| Counts | **13 pt**, **6 pt** between + and − | `counts` |
| Review pill | **12 pt** text, **13 pt** icon, pad **3 / 6**, radius **7**, **1 pt** casing | `review_button` |
| Row rules | **1 pt** | `Divider` |

States: [collapsed](chat-components/changes-card-collapsed-dark.png),
[expanded](chat-components/changes-card-expanded-dark.png).

## Honest gaps in the current components

These are observations from the real builders, not catalog omissions:

- A collapsed tool call is drawn as the aggregate parent (`Ran N commands`),
  not as a per-call status card. Goble's `ToolCallStatus` has four values
  (`Pending`, `Running`, `Finished`, `Error`); "preparing" is Pending and
  "stopped" is Error with a stop result.
- Tool rows carry no tool icon. A file row is verb-only, its path and content
  live in the expanded detail; the disclosure chevron is the only glyph, and
  the sensitive auto-run shield is the one permitted inline adornment. Status
  is worded in the parent verb; there is no failed suffix or error colour.
- The terminal prompt renders the product's `❯` prefix (shown as `>` by the
  bundled mono face); the docs keep the source glyph.
- Bash output has no dedicated exit-code footer; the exit code is part of the
  captured output.
