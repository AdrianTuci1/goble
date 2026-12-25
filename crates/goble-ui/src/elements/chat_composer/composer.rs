use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::band::BandCard;
use crate::elements::context_ring::ContextPopoverHit;
use super::hints_row::ComposerHintsRow;
use super::proposal::CommandProposalUi;
use super::proposal::DecisionOutcome;
use crate::elements::conversation_list_item::truncate_with_ellipsis;
use crate::elements::photo_attachment::{
    composer_photo_tile, is_photo_attachment, COMPOSER_PHOTO_GAP,
};
use crate::elements::{
    harness_bar_mark, popover, AppContext, ApprovalMode, Border, ComposerButton, ComposerModelTray,
    ConstrainedBox, Container, ContextPill, ContextRing, ContextRingPopover, ContextUsage,
    CrossAxisAlignment, DiffSummary, EdgeInsets, Element,
    Empty, EventContext, Expanded, Fill, Flex, Icon, LayoutContext, MainAxisAlignment,
    MainAxisSize, Padding, PaintContext, PanelScroll, PillTraySide, Point, PopupMenu,
    PopupMenuItem, PopupMenuPosition, PopupMenuStyle, ShortcutHint, SizeConstraint, SlashMenuItem,
    Spacer, Text, TextArea, Tooltip, TooltipPosition, Wrap, COMPOSER_CONTROL_RADIUS,
    CONTEXT_PILL_HEIGHT, CONTEXT_PILL_LABEL_SIZE,
};
use crate::event::{DispatchedEvent, ModifiersState};
use crate::geometry::{vec2f, PointF, Vector2F};
use crate::theme::{ColorToken, SpacingToken};
use crate::vim::{Clipboard, VimMode, VimState};
/// What the model control reads when the pane has no model configured: the
/// turn would run on nothing, so naming a model there would be a claim nobody
/// made. The host's own resolved label says the same thing (its model value is
/// empty until a model is configured), and this covers the label it passes.
pub const MODEL_NOT_CONFIGURED: &str = "not configured";

/// The placeholder an agent/chat surface shows: the input asks for a prompt.
/// A terminal surface takes [`TERMINAL_COMPOSER_PLACEHOLDER`] through the
/// builder instead (the app says which surface the shared input is on).
pub const AGENT_COMPOSER_PLACEHOLDER: &str = "Ask anything...";

/// The placeholder a plain shell's rich input shows: the line runs a command in
/// the pane's own PTY, so it asks for a command instead of a prompt. Only the
/// terminal surface gets it; agent surfaces (chat, agent view, worker,
/// sub-agent) keep [`AGENT_COMPOSER_PLACEHOLDER`].
pub const TERMINAL_COMPOSER_PLACEHOLDER: &str = "Run any command";

/// The rich input's controls share one label size and one side inset, so every
/// button in the footer — the model, the attach and stop controls and the
/// environment — reads as one compact strip. The height itself is
/// [`CONTEXT_PILL_HEIGHT`], the pill's own.
const CONTROL_TEXT_SIZE: f32 = CONTEXT_PILL_LABEL_SIZE;
const CONTROL_H_PAD: f32 = 8.0;

/// The context row's height: one 24pt quiet chip per control, like Pie's
/// environment / folder / branch row over the editor.
pub const COMPOSER_CONTEXT_ROW_HEIGHT: f32 = CONTEXT_PILL_HEIGHT;
/// The air between the context row and the input segment under it.
pub const COMPOSER_CONTEXT_ROW_GAP: f32 = 6.0;
/// The horizontal inset of the context row inside the composer card. The
/// reference row starts 12pt in from the card's inner edge, not the field's
/// 16pt text inset.
pub const COMPOSER_CONTEXT_ROW_INSET: f32 = 12.0;
/// The height a context-bearing composer adds over the bare input card.
pub const COMPOSER_CONTEXT_BAND_HEIGHT: f32 =
    COMPOSER_CONTEXT_ROW_HEIGHT + COMPOSER_CONTEXT_ROW_GAP;

/// The composer card's corner radius. The card is the rounded panel every
/// surface draws — agent chat, shell bar, thread view, custom harness. The
/// reference photo's arc is far rounder than a conventional card: measured at
/// 26-30 logical, and the input segment is concentric with it.
pub const COMPOSER_CARD_RADIUS: f32 = 26.0;
/// The input segment's radius: concentric with the card one inset in (card 26
/// minus the 6pt casing inset), so the two curves read as one rounded panel
/// holding a field.
pub const COMPOSER_INPUT_RADIUS: f32 = 20.0;

/// The widest pane whose composer rests as the floating mini pill. A pane at
/// least this wide draws the normal card even when the host says the side panel
/// is at full width; a narrower pane (the main pane under a full-width side
/// panel) rests in the mini state until it is focused.
pub const MINI_COMPOSER_MAX_WIDTH: f32 = 560.0;
/// The mini pill's own width cap. The pill is centred in the pane instead of
/// spanning it, and keeps this width in both the rest and the extended state so
/// only its height changes when a sent turn adds the context strip.
pub const MINI_COMPOSER_MAX_PILL_WIDTH: f32 = 420.0;
/// The mini card's radius: a capsule that still reads as the normal card's
/// smaller sibling.
pub const MINI_COMPOSER_CARD_RADIUS: f32 = 22.0;
/// The air between the mini editor and the context strip under it.
pub const MINI_COMPOSER_CHIP_GAP: f32 = 4.0;
/// The radius of the MAIN chat composer's resting pill. It is the mini
/// capsule's sibling, not the mini itself: the main input rests this way at
/// any pane width while it is unfocused and empty, and expands to the normal
/// card on focus/blur.
pub const COMPACT_COMPOSER_CARD_RADIUS: f32 = 22.0;
/// The widest the main composer's resting pill grows before it is centred in
/// the pane. It is deliberately narrower than the normal card: the resting
/// input is a compact prompt, not a pane-wide control surface.
pub const COMPACT_COMPOSER_MAX_PILL_WIDTH: f32 = 420.0;
/// The main resting pill's inner padding: one input line with the same 15pt
/// text as the normal editor, without the footer/context bands.
pub const COMPACT_COMPOSER_PAD_X: f32 = 14.0;
pub const COMPACT_COMPOSER_PAD_Y: f32 = 8.0;
/// How far the mini editor's text sits from the pill's sides and its one line
/// above and below. Kept small so the rest state is one compact pill.
pub const MINI_COMPOSER_PAD_X: f32 = 14.0;
pub const MINI_COMPOSER_PAD_Y: f32 = 9.0;
/// How far the input segment is inset from the card's sides and bottom.
pub const COMPOSER_CARD_INSET: f32 = 6.0;
/// The card's horizontal gutter from the surface it is drawn on, and the margin
/// it keeps under itself. Every surface draws the same card, so the shell bar
/// and the agent input sit the same distance from the pane's edges.
pub const COMPOSER_CARD_GUTTER: f32 = 12.0;
/// The empty space the floating card keeps under itself on an agent surface.
/// The owner asked the main composer to sit a few pixels lower, so the chat
/// view asks for this tighter bottom gutter while the shell band keeps the
/// card's own height contract. It is 5 pt smaller than
/// [`COMPOSER_CARD_GUTTER`].
pub const AGENT_COMPOSER_BOTTOM_GUTTER: f32 = 7.0;
/// The terminal band's bottom casing: the card's own 6pt inset plus the 12pt
/// gutter the floating card kept under itself, folded into the band when the
/// card stretches to the pane's bottom edge. The folded gutter is what keeps the
/// band the same height as the floating card (and the inner input exactly where
/// it was relative to the pane's bottom); the band's top and sides use
/// [`COMPOSER_CARD_INSET`] alone, since the band itself reaches the pane's
/// edges.
pub const COMPOSER_BAND_BOTTOM_INSET: f32 = COMPOSER_CARD_INSET + COMPOSER_CARD_GUTTER;
/// The footer row's height. The row reserves it so the card's layout is the
/// same whether or not a control sits at its right end: the send circle was
/// removed, and only the stop circle (and the optional trailing action) use the
/// row now.
pub const COMPOSER_FOOTER_HEIGHT: f32 = 32.0;
/// The diameter of the stop circle. It used to size the send circle too; the
/// owner removed the send button, and the stop control keeps the round slot.
pub const COMPOSER_SEND_SIZE: f32 = 32.0;
/// The gap between the editor and the footer row under it.
pub const COMPOSER_FOOTER_GAP: f32 = 10.0;
/// The editor's resting height: one 14pt line (line height 1.4) and the room
/// the field keeps around it.
pub const COMPOSER_EDITOR_MIN_HEIGHT: f32 = 24.0;
/// The tallest the editor grows with a draft before it scrolls.
pub const COMPOSER_EDITOR_MAX_HEIGHT: f32 = 160.0;
/// The input segment's height at rest, with one line of draft and no
/// attachments or hints: 14 above + the editor + the footer gap + the footer +
/// 8 below. (The card and the segment are filled, not stroked, so no outline
/// adds to the height.) A host that reserves the bar's height uses this.
pub const COMPOSER_INPUT_MIN_HEIGHT: f32 =
    14.0 + COMPOSER_EDITOR_MIN_HEIGHT + COMPOSER_FOOTER_GAP + COMPOSER_FOOTER_HEIGHT + 8.0;
/// The instruction strip's own height: the capped key's box, whose 11pt label
/// is a 13.2pt line (11 x 1.2). The row is a **fixed row under the card**, not
/// a child of it, so a hint appearing, disappearing or being re-worded never
/// moves the card, the editor or a shell pane's reserved bar height. The
/// terminal and agent composers therefore have identical card heights.
pub const COMPOSER_HINTS_ROW_HEIGHT: f32 = 13.2;
/// The air between the card's bottom edge and the right-aligned instruction row
/// under it. The row is part of the composer's own height but outside the card,
/// so the card keeps its measured height whatever the hints say.
pub const COMPOSER_HINTS_GAP: f32 = 6.0;
/// The height of the floating composer card without instructions or a context
/// row: the 12pt surface gutter under the card, the card's own 6pt casing, the
/// input segment and the other 6pt casing. A composer that draws the Pie-style
/// context row adds [`COMPOSER_CONTEXT_BAND_HEIGHT`] over this.
pub const COMPOSER_CARD_RESERVED_HEIGHT: f32 =
    COMPOSER_CARD_GUTTER + COMPOSER_CARD_INSET * 2.0 + COMPOSER_INPUT_MIN_HEIGHT;
/// The height a host reserves for the whole rich input: the card plus the fixed
/// instruction row under it. The shell pane tells its pty this, so the rows the
/// program paints are the rows the user can see. It must equal the height the
/// element lays out; the composer test
/// `the_reserved_bar_height_is_the_cards_own_height` pins the two together. The
/// band form lays out the same height (the folded gutter becomes
/// [`COMPOSER_BAND_BOTTOM_INSET`], which pays for the same row), so a terminal
/// bar and an agent input are identical in height.
pub const COMPOSER_BAR_RESERVED_HEIGHT: f32 = COMPOSER_CARD_RESERVED_HEIGHT
    + COMPOSER_CONTEXT_BAND_HEIGHT
    + COMPOSER_HINTS_GAP
    + COMPOSER_HINTS_ROW_HEIGHT;
/// The environment menu is wider than the other dropdowns: its rows carry a
/// description line under the label ("Runs in a cloud environment"), and the
/// reference shows it on one line rather than wrapped inside the row.
const ENVIRONMENT_MENU_WIDTH: f32 = 300.0;
/// The SSH flyout's reference casing is wider than the environment menu: the
/// search field, the two group headings and the host rows share one column.
const SSH_MENU_WIDTH: f32 = 286.0;
/// The project tray is a short list of project rows.
const PROJECT_MENU_WIDTH: f32 = 262.0;
/// The branch tray carries the project header, the branch rows and the
/// two-line "Work in a New Worktree" action.
const BRANCH_MENU_WIDTH: f32 = 300.0;
/// The gap between two context chips, and between two wrapped runs of them.
/// The reference keeps the chips tight so all three fit at the minimum width.
pub const CONTEXT_CHIP_GAP: f32 = 4.0;
pub const CONTEXT_CHIP_ROW_GAP: f32 = 2.0;
/// The widest a single chip's label may grow before it ellipsizes. One long
/// name never pushes a chip (or the row) past the pane.
const CONTEXT_ENVIRONMENT_LABEL_MAX: f32 = 150.0;
const CONTEXT_PROJECT_LABEL_MAX: f32 = 160.0;
const CONTEXT_BRANCH_LABEL_MAX: f32 = 116.0;

/// DSH's trigger cap (`.trigger { max-width: 360px }`): the chip never grows
/// past it. A longer model name ellipsizes, but the chip is only ever the model
/// name — the reasoning level is reachable from the popover, never captioned
/// here.
const MODEL_CHIP_MAX_WIDTH: f32 = 360.0;
/// The chip's fixed chrome inside that cap: the 8pt inset on both sides, the
/// 6pt gap before the chevron, and the 12pt chevron.
const MODEL_CHIP_CHROME: f32 = 8.0 * 2.0 + 6.0 + 12.0;
/// What the chip's own row leaves outside it: the card inset (6 a side) and the
/// input segment's 16/8 padding. A chip longer than that would paint out of the
/// card, so the cap shrinks with a narrow pane instead of only stopping at
/// DSH's 360pt design cap.
const MODEL_CHIP_FOOTER_INSET: f32 = 6.0 * 2.0 + 16.0 + 8.0;

/// Fit the chip's model name into DSH's 360pt cap. The chip is one line, so the
/// fit happens in the builder rather than letting a long run wrap over the
/// footer.
fn fit_model_chip(name: String, max_width: f32) -> String {
    let max = max_width.max(MODEL_CHIP_FOOTER_INSET + 24.0);
    fit_model_chip_name(&name, max)
}

/// Ellipsize the model name into whatever the chip's cap leaves for it.
fn fit_model_chip_name(name: &str, max_width: f32) -> String {
    let name_max = (max_width - MODEL_CHIP_CHROME).max(0.0);
    truncate_with_ellipsis(name, CONTROL_TEXT_SIZE, 1.2, name_max)
}

/// One row of the default attach (`+`) menu: the host callback it fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttachAction {
    Files,
    Image,
    Link,
    Code,
    Voice,
}

/// A queued insertion from a Side Question, drawn as a tinted blue chip over
/// the MAIN conversation's composer. The chip is information plus a dismiss:
/// the prompt itself is carried by the host and merged into the next send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedInsertChip {
    /// The short side-question title, drawn in the accent blue.
    pub title: String,
    /// The muted continuation or truncation under it.
    pub detail: String,
}

impl QueuedInsertChip {
    pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
        }
    }
}

pub struct ChatComposer {
    pub(super) value: Rc<RefCell<String>>,
    /// Where the editor's insertion beam sits (a character index into `value`).
    /// App-owned, like the draft itself: the composer element is rebuilt every
    /// frame, so an index kept inside it would reset on every one of them.
    caret: Rc<RefCell<usize>>,
    placeholder: String,
    attachments: Vec<String>,
    /// A queued Side Question insertion over the editor: the tinted blue chip
    /// the MAIN composer shows until it is sent or dismissed.
    queued_insert: Option<QueuedInsertChip>,
    /// Fires when the queued insertion's own dismiss is pressed.
    on_dismiss_queued_insert: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    model_label: Option<String>,
    /// The CLI harness the draft goes to, when this pane runs a custom harness:
    /// the footer draws its mark in place of the model and approval controls,
    /// which are the native agent's own. `None` on the native surface.
    agent_harness: Option<&'static str>,
    pub(super) focused: bool,
    /// Whether the input is waiting on something outside itself — a command
    /// approval, whose card owns the keyboard until the user decides. A
    /// disabled input draws its waiting placeholder and takes no keys or
    /// presses, so typing cannot land in a draft the turn will not read.
    disabled: bool,
    /// Whether a command approval is holding the turn. The input stays
    /// writable — a follow-up can be queued while the decision waits — but its
    /// placeholder says what the turn is waiting for, and Enter keeps deciding
    /// the proposal until the user types or a prompt is already queued.
    waiting: bool,
    /// Whether a prompt is already queued for this turn. A second Enter then
    /// means "send now": Enter must fall through to the submit path instead of
    /// approving the waiting command.
    pub(super) queued_prompt_present: bool,
    /// Whether a press outside the editor blurs it. Off for a host that makes
    /// this composer the only typing surface of its pane (the terminal pane):
    /// clicking the output above the bar must leave the caret where it was.
    blur_on_outside_click: bool,
    /// The instructions drawn in one fixed row **under** the composer card,
    /// aligned to the card's trailing edge. An empty list draws nothing but the
    /// row still reserves its height, so the composer never moves when a hint
    /// appears, disappears or is re-worded.
    hints: Vec<ShortcutHint>,
    /// Whether the host opts into the instruction row. A surface that ships
    /// hints reserves the row's height (`COMPOSER_HINTS_ROW_HEIGHT`) even while
    /// the list is empty; a surface that never asks for hints pays nothing.
    hints_enabled: bool,
    /// The slash-command menu: the commands the draft can run, drawn above the
    /// editor while the draft starts with `/`. `slash_enabled` records that the
    /// host offers one at all, so a query that matches nothing still shows the
    /// menu (with its own empty state) instead of silently closing it.
    slash_enabled: bool,
    slash_items: Rc<Vec<SlashMenuItem>>,
    slash_index: Rc<RefCell<usize>>,
    /// Whether Escape has put the menu away for the draft as it stands. Shared
    /// with the host so the dismissal survives the per-frame rebuild.
    slash_dismissed: Rc<RefCell<bool>>,
    on_slash_move: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_slash_accept: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_slash_dismiss: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    stop_visible: bool,
    /// The environment the draft's turn will run on, drawn as the icon-only
    /// footer control (owner: the environment may move into the footer now that
    /// the top context band is gone). `None` draws no control.
    harness_label: Option<String>,
    /// The glyph beside the environment label: T3 Code's computer for a local
    /// environment and its cloud for a worker. The host names it, so the pill
    /// says where the work runs as well as what it is called; the default is
    /// the local environment's mark.
    harness_icon: &'static str,
    harness_menu_items: Vec<PopupMenuItem>,
    harness_menu_open: Rc<RefCell<bool>>,
    /// The open environment flyout's parent row, its keyboard row and whether
    /// it was opened from the keyboard. App-owned so the SSH submenu survives
    /// the per-frame rebuild.
    harness_submenu_index: Option<Rc<RefCell<Option<usize>>>>,
    harness_submenu_highlight: Option<Rc<RefCell<usize>>>,
    harness_submenu_keyboard: Option<Rc<Cell<bool>>>,
    on_select_harness_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// Whether the Pie-style context row over the editor is drawn. Hosts that
    /// still call `with_context_above_editor(true)` opt in; the row appears
    /// only when the host wired a label or a menu for at least one chip.
    context_row: bool,
    /// The folder chip: the working directory's display name and the tray that
    /// moves the pane to another folder. The same app-owned plumbing the old
    /// folder band used, now drawn as one quiet chip.
    dir_label: String,
    dir_menu_items: Vec<PopupMenuItem>,
    dir_menu_open: Rc<RefCell<bool>>,
    dir_menu_highlight: Rc<RefCell<Option<usize>>>,
    on_select_dir_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The branch chip: the current git branch and its tray. Empty outside a
    /// repository, which hides the chip (the folder still shows).
    branch_label: String,
    branch_menu_items: Vec<PopupMenuItem>,
    branch_menu_open: Rc<RefCell<bool>>,
    branch_menu_highlight: Rc<RefCell<Option<usize>>>,
    on_select_branch_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The command the harness is waiting on an approval for (A6). The approval
    /// card itself is drawn by the transcript at the end of the agent's output;
    /// the composer keeps the proposal so its keys answer the decision.
    pub(super) proposal: Option<CommandProposalUi>,
    /// Which candidate is selected. App-owned, like the footer menus' `open`
    /// flags, because the composer element is rebuilt every frame.
    pub(super) proposal_selected: Rc<RefCell<usize>>,
    pub(super) on_decision: Option<Rc<RefCell<dyn FnMut(DecisionOutcome) + 'static>>>,
    /// The pane's approval mode, when the host draws its control here. `None`
    /// on a surface that has no agent turn to police (the shell bar).
    approval_mode: Option<ApprovalMode>,
    /// The mode menu's open flag and the callback a picked or cycled mode goes
    /// through. Host-owned, like the model menu's, so both survive the rebuild.
    approval_menu_open: Rc<RefCell<bool>>,
    /// The mode menu's keyboard highlight, app-owned like its open flag.
    approval_menu_highlight: Rc<RefCell<Option<usize>>>,
    on_select_approval_mode: Option<Rc<RefCell<dyn FnMut(ApprovalMode) + 'static>>>,
    /// Settings → Appearance → Chat Layout: the context-window ring drawn
    /// immediately after the access-mode control. `Some(progress)` enables it
    /// with the real `0..=1` usage fraction; `None` leaves the composer with no
    /// indicator and no reserved gap.
    context_progress: Option<f32>,
    /// The full context reading behind the ring: when present the ring opens
    /// the usage popover anchored above it.
    context_usage: Option<ContextUsage>,
    /// Whether that popover is open; app-owned so it survives the per-frame
    /// rebuild, like every other menu flag.
    context_menu_open: Rc<RefCell<bool>>,
    /// The ring/popover hit rectangles painted this frame, shared with the
    /// popover so the composer can route presses before the editor blurs.
    context_hit: Rc<RefCell<ContextPopoverHit>>,
    pub(super) on_change: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_send: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    /// Whether plain Enter submits the draft. False when the Send message
    /// preference is Cmd+Enter: Enter inserts a newline and Cmd+Enter sends
    /// through the normal `on_send` path.
    enter_submits: bool,
    /// Cmd/Ctrl+Enter submit: start a NEW agent conversation (warp-new). The
    /// host decides what "new conversation" means; the composer only reports
    /// the keybinding.
    on_cmd_enter: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    /// Cmd/Ctrl+Alt+Enter submit: hand the draft to the cloud agent
    /// (warp-new's `⌘⌥⏎`). The host owns what "cloud" means — the routing
    /// choice and the transport — so the composer only reports the chord.
    on_send_to_cloud: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_attach: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_select_model: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_select_key: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_select_variant: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_voice: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_image: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// A photo attachment's X close control names the attachment by its index
    /// in the host-owned list, so the host removes exactly that one.
    on_remove_attachment: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// Which photo close button currently holds keyboard focus (Tab cycles,
    /// Enter/Space removes), app-owned so it survives the per-frame rebuild.
    photo_focus: Rc<RefCell<Option<usize>>>,
    on_code: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_link: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_stop: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_focus_change: Option<Rc<RefCell<dyn FnMut(bool) + 'static>>>,
    /// The documented trailing seat on the footer row, where an optional host
    /// control (the live-speech button the owner will enable from Settings) can
    /// sit. The rich input draws no send control, so `None` leaves the row's
    /// right end empty and nothing replaces the removed circle. A factory, not
    /// an element: the composer rebuilds its tree every frame, so the seat has
    /// to produce a fresh element for each one.
    footer_action: Option<Rc<RefCell<dyn FnMut() -> Box<dyn Element> + 'static>>>,
    model_menu_items: Vec<PopupMenuItem>,
    model_menu_open: Rc<RefCell<bool>>,
    on_select_model_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The column tray the model control opens, when the host wired one: the
    /// harnesses a pane can run on, the models inside each and their thinking
    /// levels. The band itself is the host's, drawn in the slot over the input;
    /// the control toggles its open flag and the composer routes its keys.
    model_tray: Option<ComposerModelTray>,
    /// The attach (`+`) menu's app-owned open flag and keyboard highlight. The
    /// menu is a DSH-style card anchored above the `+`, not an immediate
    /// picker: the host owns both cells so the card survives the per-frame
    /// rebuild.
    attach_menu_open: Rc<RefCell<bool>>,
    attach_menu_highlight: Rc<RefCell<Option<usize>>>,
    /// The rows the expandable attach menu lists. The default set is derived
    /// from the callbacks the host wired (files, image, link, code, voice), so
    /// a host that wires only `with_on_attach` still gets a working card with
    /// its one row.
    attach_menu_items: Vec<PopupMenuItem>,
    /// A taken row of a host-supplied attach menu, by index. `None` on the
    /// default set, whose rows dispatch straight to the host's callbacks.
    on_select_attach_item: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    /// The panel radius the card's bottom band carries, when the host draws the
    /// card as the pane's own bottom band instead of a floating card (the
    /// terminal surface). `None` keeps the floating card: the surface gutter on
    /// every side and the card's own radius on all four corners.
    band_bottom_radius: Option<f32>,
    /// The empty space under the floating card. The chat view tightens this
    /// from [`COMPOSER_CARD_GUTTER`] so the main input sits a few pixels lower;
    /// the bottom band ignores it, since it is already flush with the pane.
    bottom_gutter: f32,
    /// The card's width from the last layout pass, so a value built before the
    /// layout (the model chip) can cap itself to the row it will sit in. The
    /// element is rebuilt inside `layout`, so the current pass's width is the
    /// one the chip is built with.
    layout_width: Option<f32>,
    /// Whether this pane is eligible for the floating mini composer: the host
    /// sets it while the side panel is at full width and the main pane is the
    /// narrow half. The composer still draws the normal card while it is
    /// focused or while its pane is wide enough for one; the flag only says the
    /// pane belongs to the mini state.
    mini_composer: bool,
    /// Whether this is the MAIN chat input and it may rest as the compact
    /// unfocused pill. The side panel's floating mini is a separate state
    /// (`mini_composer`); the two never replace the normal card while it is
    /// focused.
    compact_rest: bool,
    /// Whether the resting mini shows its compact extended strip. The view sets
    /// it once the conversation has a message: a sent turn leaves the not-
    /// focused mini expanded with the context/tool chips visible.
    mini_extended: bool,
    /// Whether the mini's extended strip may draw the host's context chips
    /// (environment / project / branch). They are the same values the normal
    /// context row uses; the extended mini brings them back after the first
    /// message has retired that row.
    mini_context: bool,
    /// The row the model band has chosen, host-owned like the open flag: the
    /// composer is rebuilt every frame, so an index kept inside it would reset
    /// on every one of them. Shared with the model menu when the host wires
    /// one, so the highlight survives between frames.
    model_index: Rc<RefCell<usize>>,
    /// Modal (vim) editing for the editor, when the host turned it on. The
    /// state lives with the host (the element is rebuilt every frame) and the
    /// footer draws the mode badge from it.
    vim: Option<Rc<RefCell<VimState>>>,
    /// The system clipboard the engine's `"+`/`"*` registers reach, and the
    /// one a copy, a cut and a paste use.
    clipboard: Option<Rc<RefCell<dyn Clipboard>>>,
    /// Where the editor's selection began, when the host shares it: a copy and
    /// a cut take what is between the anchor and the beam, and a selection has
    /// to survive the per-frame rebuild like the beam does.
    anchor: Option<Rc<RefCell<Option<usize>>>>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

/// 401: the approval card (and its trigger) is queued on the frame's last
/// paint layer while open, so it sits above every other composer menu.
struct DeferredApprovalCard {
    inner: Rc<RefCell<Box<dyn Element>>>,
    open: Rc<RefCell<bool>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl DeferredApprovalCard {
    fn new(inner: Box<dyn Element>, open: Rc<RefCell<bool>>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(inner)),
            open,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for DeferredApprovalCard {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.inner.borrow_mut().paint(origin, ctx, app);
        if *self.open.borrow() {
            app.hover_chips
                .borrow_mut()
                .push_shared(origin, Rc::clone(&self.inner));
        }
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
        ctx: &mut crate::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
    }
}

impl ChatComposer {
    pub fn new() -> Self {
        Self {
            value: Rc::new(RefCell::new(String::new())),
            caret: Rc::new(RefCell::new(0)),
            placeholder: String::from(AGENT_COMPOSER_PLACEHOLDER),
            attachments: Vec::new(),
            queued_insert: None,
            on_dismiss_queued_insert: None,
            model_label: None,
            agent_harness: None,
            focused: false,
            disabled: false,
            waiting: false,
            queued_prompt_present: false,
            blur_on_outside_click: true,
            hints: Vec::new(),
            hints_enabled: false,
            slash_enabled: false,
            slash_items: Rc::new(Vec::new()),
            slash_index: Rc::new(RefCell::new(0)),
            slash_dismissed: Rc::new(RefCell::new(false)),
            on_slash_move: None,
            on_slash_accept: None,
            on_slash_dismiss: None,
            stop_visible: false,
            on_change: None,
            on_send: None,
            enter_submits: true,
            on_cmd_enter: None,
            on_send_to_cloud: None,
            on_attach: None,
            on_select_model: None,
            on_select_key: None,
            on_select_variant: None,
            on_voice: None,
            on_image: None,
            on_remove_attachment: None,
            photo_focus: Rc::new(RefCell::new(None)),
            on_code: None,
            on_link: None,
            on_stop: None,
            on_focus_change: None,
            footer_action: None,
            model_menu_items: Vec::new(),
            model_menu_open: Rc::new(RefCell::new(false)),
            on_select_model_item: None,
            model_tray: None,
            attach_menu_open: Rc::new(RefCell::new(false)),
            attach_menu_highlight: Rc::new(RefCell::new(None)),
            attach_menu_items: Vec::new(),
            on_select_attach_item: None,
            band_bottom_radius: None,
            bottom_gutter: COMPOSER_CARD_GUTTER,
            layout_width: None,
            compact_rest: false,
            mini_composer: false,
            mini_extended: false,
            mini_context: false,
            model_index: Rc::new(RefCell::new(0)),
            vim: None,
            clipboard: None,
            anchor: None,
            harness_label: None,
            harness_icon: "environment-computer",
            harness_menu_items: Vec::new(),
            harness_menu_open: Rc::new(RefCell::new(false)),
            harness_submenu_index: None,
            harness_submenu_highlight: None,
            harness_submenu_keyboard: None,
            on_select_harness_item: None,
            context_row: false,
            dir_label: String::new(),
            dir_menu_items: Vec::new(),
            dir_menu_open: Rc::new(RefCell::new(false)),
            dir_menu_highlight: Rc::new(RefCell::new(None)),
            on_select_dir_item: None,
            branch_label: String::new(),
            branch_menu_items: Vec::new(),
            branch_menu_open: Rc::new(RefCell::new(false)),
            branch_menu_highlight: Rc::new(RefCell::new(None)),
            on_select_branch_item: None,
            proposal: None,
            proposal_selected: Rc::new(RefCell::new(0)),
            on_decision: None,
            approval_mode: None,
            approval_menu_open: Rc::new(RefCell::new(false)),
            approval_menu_highlight: Rc::new(RefCell::new(None)),
            on_select_approval_mode: None,
            context_progress: None,
            context_usage: None,
            context_menu_open: Rc::new(RefCell::new(false)),
            context_hit: Rc::new(RefCell::new(ContextPopoverHit::default())),
            root: None,
            size: None,
            origin: None,
        }
    }

    pub fn with_value(self, value: impl Into<String>) -> Self {
        *self.value.borrow_mut() = value.into();
        self
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn with_attachments(mut self, attachments: Vec<String>) -> Self {
        self.attachments = attachments;
        self
    }

    /// Queue a Side Question insertion above the editor. The chip is the
    /// MAIN conversation's own reminder that the next send carries the side
    /// question; the footer below stays untouched.
    pub fn with_queued_insert(mut self, chip: Option<QueuedInsertChip>) -> Self {
        self.queued_insert = chip;
        self
    }

    /// Dismiss the queued insertion without sending it.
    pub fn with_on_dismiss_queued_insert<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_dismiss_queued_insert = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Name the CLI harness this pane's draft goes to. A custom harness owns
    /// its own model and approval policy, so its mark is the footer's only
    /// agent control; the model and approval switchers are the native agent's
    /// and stay off that surface.
    pub fn with_agent_harness(mut self, harness: &'static str) -> Self {
        self.agent_harness = Some(harness);
        self
    }

    pub fn with_model_label(mut self, label: impl Into<String>) -> Self {
        self.model_label = Some(label.into());
        self
    }

    /// The folder chip's label: the working directory's display name, drawn
    /// quiet and muted over the editor. The old folder band's label, now a
    /// single chip in the unified context row.
    pub fn with_dir_label(mut self, label: impl Into<String>) -> Self {
        self.dir_label = label.into();
        self
    }

    /// Alias for [`Self::with_dir_label`], kept for the shell bar's call site.
    pub fn with_path_label(self, path: impl Into<String>) -> Self {
        self.with_dir_label(path)
    }

    /// Retired with [`Self::with_path_label`]: the single composer names no
    /// bound SSH session over its editor. The argument is accepted and ignored.
    #[doc(hidden)]
    pub fn with_ssh_session(self, _session: Option<goble_core::ssh_command::SshSession>) -> Self {
        self
    }

    /// Label for the environment (medium) control in the composer's footer: the
    /// environment the draft's turn will run on. The host draws it only where
    /// the environment is the user's to choose — a conversation running on a
    /// worker — so a host that passes no label draws no control.
    pub fn with_harness_label(mut self, label: impl Into<String>) -> Self {
        self.harness_label = Some(label.into());
        self
    }

    /// The glyph that names the environment beside its label (see
    /// [`Self::with_harness_label`]): T3 Code's computer (`environment-computer`)
    /// for a local environment and its cloud (`environment-cloud`) for a worker.
    /// The host knows which; the composer only draws it.
    pub fn with_harness_icon(mut self, icon: &'static str) -> Self {
        self.harness_icon = icon;
        self
    }

    /// Set the environment (medium) dropdown: items, the app-owned `open` flag,
    /// and a select callback (same contract as `with_model_menu`).
    pub fn with_harness_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        callback: F,
    ) -> Self {
        self.harness_menu_items = items;
        self.harness_menu_open = open;
        self.on_select_harness_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the environment tray's flyout state with the app, so the SSH Host
    /// submenu stays open across the per-frame rebuild and the keyboard can
    /// walk into it.
    pub fn with_harness_submenu_state(
        mut self,
        index: Rc<RefCell<Option<usize>>>,
        highlight: Rc<RefCell<usize>>,
        keyboard: Rc<Cell<bool>>,
    ) -> Self {
        self.harness_submenu_index = Some(index);
        self.harness_submenu_highlight = Some(highlight);
        self.harness_submenu_keyboard = Some(keyboard);
        self
    }

    /// The folder chip's dropdown: the rows the host read from the machine and
    /// the callback a picked row goes through. The composer only draws the tray;
    /// moving the pane is the app's action.
    pub fn with_dir_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        callback: F,
    ) -> Self {
        self.dir_menu_items = items;
        self.dir_menu_open = open;
        self.on_select_dir_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the folder tray's scroll offset with the host.
    #[doc(hidden)]
    pub fn with_dir_menu_scroll(self, _scroll: PanelScroll) -> Self {
        self
    }

    /// Share the folder tray's keyboard highlight with the host.
    pub fn with_dir_menu_highlight(mut self, highlight: Rc<RefCell<Option<usize>>>) -> Self {
        self.dir_menu_highlight = highlight;
        self
    }

    /// The branch chip's label. An empty label hides the chip entirely, which
    /// is what a folder outside a git repository passes.
    pub fn with_branch_label(mut self, label: impl Into<String>) -> Self {
        self.branch_label = label.into();
        self
    }

    /// The branch chip's dropdown: the repository's branches and the callback a
    /// picked row goes through.
    pub fn with_branch_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        callback: F,
    ) -> Self {
        self.branch_menu_items = items;
        self.branch_menu_open = open;
        self.on_select_branch_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the branch tray's keyboard highlight with the host.
    pub fn with_branch_menu_highlight(mut self, highlight: Rc<RefCell<Option<usize>>>) -> Self {
        self.branch_menu_highlight = highlight;
        self
    }

    /// Kept only so the hosts that still pass the working tree's changed-file
    /// summary (the chat view and the desktop app) keep compiling. The rich
    /// input no longer draws a diff control: the owner moved "Open changes" to
    /// the app topbar, so the summary is accepted and ignored here. Remove this
    /// shim once those call sites stop passing it.
    #[doc(hidden)]
    pub fn with_diff_menu(self, _summary: DiffSummary, _open: Rc<RefCell<bool>>) -> Self {
        self
    }

    /// Kept for the same call sites as [`Self::with_diff_menu`]: there is no
    /// diff menu left to scroll, so the offset is accepted and ignored.
    #[doc(hidden)]
    pub fn with_diff_menu_scroll(self, _scroll: PanelScroll) -> Self {
        self
    }

    /// Kept for the same call sites as [`Self::with_diff_menu`]: no diff menu
    /// row is drawn, so the review-panel callback is accepted and ignored.
    #[doc(hidden)]
    pub fn with_diff_open<F: FnMut(Option<String>) + 'static>(self, _callback: F) -> Self {
        self
    }

    /// Show the slash-command menu above the editor while the draft starts
    /// with `/`. `items` are the commands the host offers for the current
    /// draft, `index` is the chosen row (host-owned, like every other menu's
    /// open flag), `dismissed` is the host's Escape flag, and the callbacks are
    /// the host's: move the selection, run it, put the menu away.
    pub fn with_slash_menu(
        mut self,
        items: impl Into<Rc<Vec<SlashMenuItem>>>,
        index: Rc<RefCell<usize>>,
        dismissed: Rc<RefCell<bool>>,
    ) -> Self {
        self.slash_enabled = true;
        self.slash_items = items.into();
        self.slash_index = index;
        self.slash_dismissed = dismissed;
        self
    }

    /// Fired when the selection moves (arrow keys, or the pointer onto a row).
    pub fn with_on_slash_move<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_slash_move = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired when a row is run: Enter, Tab, or a click on it.
    pub fn with_on_slash_accept<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_slash_accept = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Fired on Escape: the menu closes and the draft stays as typed.
    pub fn with_on_slash_dismiss<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_slash_dismiss = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Whether the draft's own command list is the band the input shows: the
    /// draft is a command and Escape has not put its list away. Both bands are
    /// the host's to draw in that one slot, and both the host and this composer
    /// read this predicate, so the two can never be up together (see `rebuild`).
    fn slash_band_open(&self) -> bool {
        self.slash_enabled
            && crate::elements::slash_menu_open(
                &self.value.borrow(),
                *self.slash_dismissed.borrow(),
            )
    }

    /// The keys that pick from the models, taken before the editor sees them:
    /// Up/Down move the selection, Enter or Tab runs it, Escape puts the list
    /// away. The list itself is the host's, drawn in the slot the command list
    /// takes over the input; what the composer keeps of it is the key routing,
    /// because the editor owns the keyboard.
    ///
    /// The command list takes the keys while it is up: the two bands share one
    /// slot over the input, and the draft's own list is the one that holds it.
    fn handle_model_key(&mut self, event: &DispatchedEvent) -> bool {
        // Only the composer whose pane is active holds the keyboard: a band
        // left open in a background pane must not take the keys of the pane the
        // user is typing in.
        if !self.focused
            || !*self.model_menu_open.borrow()
            || self.on_select_model_item.is_none()
            || self.slash_band_open()
        {
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        match key.as_str() {
            "ArrowDown" | "ArrowUp" => {
                let len = self.model_menu_items.len();
                if len == 0 {
                    return true;
                }
                let selected = (*self.model_index.borrow()).min(len - 1);
                let target = if key == "ArrowDown" {
                    (selected + 1).min(len - 1)
                } else {
                    selected.saturating_sub(1)
                };
                *self.model_index.borrow_mut() = target;
                true
            }
            "Home" | "End" => {
                let len = self.model_menu_items.len();
                if len == 0 {
                    return true;
                }
                *self.model_index.borrow_mut() = if key == "Home" { 0 } else { len - 1 };
                true
            }
            // Cmd/Ctrl+Enter is the host's own gesture (a new conversation), so
            // it falls through to the editor even with the band up.
            "Enter" | "Tab" if !modifiers.command && !modifiers.ctrl && !modifiers.shift => {
                let len = self.model_menu_items.len();
                let selected = if len == 0 {
                    0
                } else {
                    (*self.model_index.borrow()).min(len - 1)
                };
                let Some(cb) = self.on_select_model_item.clone() else {
                    return false;
                };
                *self.model_menu_open.borrow_mut() = false;
                (cb.borrow_mut())(selected);
                true
            }
            "Escape" => {
                *self.model_menu_open.borrow_mut() = false;
                true
            }
            _ => false,
        }
    }

    /// The keys that pick from the slash menu, taken before the editor sees
    /// them: Up/Down move the selection, Enter or Tab runs it, Escape puts the
    /// menu away. Every other key belongs to the editor, because what it types
    /// is the menu's query — which is why the menu is not a modal.
    fn handle_slash_key(&mut self, event: &DispatchedEvent) -> bool {
        // The draft's command list answers the keys of the pane that owns the
        // caret, not of a background pane whose draft happens to be a command.
        if !self.focused {
            return false;
        }
        if !self.slash_enabled
            || !crate::elements::slash_menu_open(
                &self.value.borrow(),
                *self.slash_dismissed.borrow(),
            )
        {
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        match key.as_str() {
            "ArrowDown" | "ArrowUp" => {
                let len = self.slash_items.len();
                if len == 0 {
                    return true;
                }
                let selected = (*self.slash_index.borrow()).min(len - 1);
                let target = if key == "ArrowDown" {
                    (selected + 1).min(len - 1)
                } else {
                    selected.saturating_sub(1)
                };
                *self.slash_index.borrow_mut() = target;
                if let Some(cb) = self.on_slash_move.clone() {
                    (cb.borrow_mut())(target);
                }
                true
            }
            "Home" | "End" => {
                let len = self.slash_items.len();
                if len == 0 {
                    return true;
                }
                let target = if key == "Home" { 0 } else { len - 1 };
                *self.slash_index.borrow_mut() = target;
                if let Some(cb) = self.on_slash_move.clone() {
                    (cb.borrow_mut())(target);
                }
                true
            }
            // Cmd/Ctrl+Enter is the host's own gesture (a new conversation),
            // so it falls through to the editor even with the menu up.
            "Enter" | "Tab" if !modifiers.command && !modifiers.ctrl && !modifiers.shift => {
                let len = self.slash_items.len();
                let selected = if len == 0 {
                    0
                } else {
                    (*self.slash_index.borrow()).min(len - 1)
                };
                if let Some(cb) = self.on_slash_accept.clone() {
                    (cb.borrow_mut())(selected);
                }
                true
            }
            "Escape" => {
                if let Some(cb) = self.on_slash_dismiss.clone() {
                    (cb.borrow_mut())();
                }
                true
            }
            _ => false,
        }
    }

    /// Keyboard access to the photo close controls: Tab / Shift+Tab cycles
    /// the close buttons, Enter/Space removes the focused photo, Escape
    /// clears the focus without touching the draft or the editor.
    fn handle_photo_key(&mut self, event: &DispatchedEvent) -> bool {
        if self.disabled {
            return false;
        }
        let photos: Vec<usize> = self
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, path)| is_photo_attachment(path))
            .map(|(index, _)| index)
            .collect();
        if photos.is_empty() {
            *self.photo_focus.borrow_mut() = None;
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        match key.as_str() {
            "Tab"
                if self.focused
                    && !modifiers.ctrl
                    && !modifiers.command
                    && !modifiers.alt =>
            {
                let current = *self.photo_focus.borrow();
                let position = current.and_then(|index| photos.iter().position(|&i| i == index));
                let next = match position {
                    Some(position) if modifiers.shift => {
                        (position + photos.len() - 1) % photos.len()
                    }
                    Some(position) => (position + 1) % photos.len(),
                    None if modifiers.shift => photos.len() - 1,
                    None => 0,
                };
                *self.photo_focus.borrow_mut() = Some(photos[next]);
                true
            }
            "Enter" | " " | "Space" => {
                let focused = *self.photo_focus.borrow();
                let Some(index) = focused.filter(|index| photos.contains(index)) else {
                    return false;
                };
                *self.photo_focus.borrow_mut() = None;
                if let Some(cb) = self.on_remove_attachment.as_ref() {
                    (cb.borrow_mut())(index);
                }
                true
            }
            "Escape" => {
                if self.photo_focus.borrow().is_some() {
                    *self.photo_focus.borrow_mut() = None;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    /// Cmd/Ctrl+Alt+Enter submits the draft to the cloud agent (warp-new's
    /// `⌘⌥⏎`). Taken before the editor sees it, like the menu's keys: the chord
    /// belongs to the host, which owns the routing the cloud means. Shift is
    /// not part of the gesture, and a host that wired no callback keeps the key.
    fn handle_send_to_cloud_key(&mut self, event: &DispatchedEvent) -> bool {
        // The chord belongs to the pane that holds the caret: a background
        // composer must not route its stale draft to the cloud under the keys
        // meant for the active pane.
        if !self.focused {
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if key != "Enter"
            || modifiers.shift
            || !modifiers.alt
            || !(modifiers.command || modifiers.ctrl)
        {
            return false;
        }
        let Some(cb) = self.on_send_to_cloud.clone() else {
            return false;
        };
        let text = self.value.borrow().clone();
        (cb.borrow_mut())(text);
        *self.value.borrow_mut() = String::new();
        true
    }

    pub fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Make this composer eligible for the floating mini state: while the pane
    /// is narrower than [`MINI_COMPOSER_MAX_WIDTH`] and the input is not
    /// focused, it rests as the compact "Ask anything" pill instead of the
    /// normal card. Focusing it (or blurring it back) is the only transition:
    /// the host owns the focus flag, as it does for every other composer state.
    pub fn with_mini_composer(mut self, enabled: bool) -> Self {
        self.mini_composer = enabled;
        self
    }

    /// Let the MAIN chat input rest as a compact unfocused pill with just its
    /// placeholder. It applies only while the input is unfocused, empty and
    /// not waiting on a decision; focus or a draft hands back the normal card.
    /// This is separate from the side panel's fullscreen mini composer.
    pub fn with_compact_rest(mut self, enabled: bool) -> Self {
        self.compact_rest = enabled;
        self
    }

    /// Whether this frame draws the main resting pill rather than the normal
    /// card. Focus, a draft, an attachment, a queued insertion or a waiting
    /// decision all keep the normal card.
    pub fn compact_rest_active(&self) -> bool {
        self.compact_rest
            && !self.focused
            && !self.disabled
            && !self.waiting
            && self.value.borrow().is_empty()
            && self.attachments.is_empty()
            && self.queued_insert.is_none()
    }

    /// Show the compact extended strip under the mini editor. The chat view
    /// sets it once the conversation has a message, so a sent turn leaves the
    /// not-focused mini expanded with its context/tool chips visible.
    pub fn with_mini_extended(mut self, extended: bool) -> Self {
        self.mini_extended = extended;
        self
    }

    /// Let the extended mini draw the host's context chips even after the
    /// transcript's first message retired the normal context row.
    pub fn with_mini_context(mut self, enabled: bool) -> Self {
        self.mini_context = enabled;
        self
    }

    /// Whether this frame draws the mini rather than the normal card.
    pub fn mini_active(&self) -> bool {
        self.mini_eligible() && !self.focused && self.attachments.is_empty()
    }

    /// Whether this pane belongs to the mini state at all, focused or not. The
    /// focused composer expands to the normal card, but a submit still knows it
    /// is the narrow pane's mini and drops focus for the next frame.
    fn mini_eligible(&self) -> bool {
        self.mini_composer
            && !self.disabled
            && self
                .layout_width
                .is_none_or(|width| width < MINI_COMPOSER_MAX_WIDTH)
    }

    /// Wait on a decision taken outside the input: the editor is not focused,
    /// its placeholder says what the bar is waiting for, and the input takes no
    /// keys or presses. A command approval is the only caller — its card owns
    /// the keyboard until the user decides.
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Mark the turn as waiting on a command decision. The input keeps its
    /// keys (a follow-up may be queued while the card waits), but its
    /// placeholder names the decision the turn is suspended on.
    pub fn with_waiting(mut self, waiting: bool) -> Self {
        self.waiting = waiting;
        self
    }

    /// Tell the proposal key path that a prompt is already queued: Enter then
    /// belongs to the editor's submit (the "send now" gesture), not to the
    /// approval.
    pub fn with_queued_prompt_present(mut self, queued: bool) -> Self {
        self.queued_prompt_present = queued;
        self
    }

    /// Whether a press outside the editor blurs it (the default). A host whose
    /// pane types only here turns it off, so a click on what the pane shows
    /// above the bar does not take the keyboard away from the editor.
    pub fn with_blur_on_outside_click(mut self, blur: bool) -> Self {
        self.blur_on_outside_click = blur;
        self
    }

    /// Draw the Pie-style context row over the editor: environment, folder and
    /// branch as three quiet dropdown chips. The row is only painted when the
    /// host both opts in here and wired at least one chip, so a bare composer
    /// stays one input card; a host that turns the row off keeps every label
    /// and tray wired but draws no row (the chat view retires it once the
    /// transcript has its first message).
    pub fn with_context_above_editor(mut self, above: bool) -> Self {
        self.context_row = above;
        self
    }

    /// Kept for hosts that still pass it: the unified composer card always
    /// keeps the same gutter from the surface it is drawn on, so the flag
    /// changes nothing.
    pub fn with_edge_to_edge(self, _edge_to_edge: bool) -> Self {
        self
    }

    /// Draw the card as the pane's own bottom band instead of a floating card.
    ///
    /// The terminal surface asks for this (owner: the shell bar must not float
    /// as an inset card). The outer card then runs the full width of the surface
    /// it is mounted in — flush with the pane's sides and bottom, with no
    /// surface gutter — its top corners are square against the transcript above
    /// it, and only its bottom corners carry the panel's own radius,
    /// `panel_radius` (the pane card's radius). The inner input segment keeps
    /// its radius and its 6pt casing, so it stretches with the outer box and
    /// still reads as a rounded field inside the band.
    ///
    /// The band lays out the same height as the floating card: the gutter the
    /// floating card kept under itself becomes the band's bottom casing
    /// ([`COMPOSER_BAND_BOTTOM_INSET`]), so a terminal bar and an agent input
    /// stay identical in height (`COMPOSER_BAR_RESERVED_HEIGHT`) and the shell
    /// pane's pty reservation does not change. A host that leaves this off keeps
    /// the floating card, which is what every agent surface draws.
    pub fn with_bottom_band(mut self, panel_radius: f32) -> Self {
        self.band_bottom_radius = Some(panel_radius.max(0.0));
        self
    }

    /// Keep less empty space under the floating card, so the input sits lower
    /// in its pane. The chat view asks for
    /// [`AGENT_COMPOSER_BOTTOM_GUTTER`]; standalone hosts keep the standard
    /// [`COMPOSER_CARD_GUTTER`]. The bottom band owns its own casing and
    /// ignores this value.
    pub fn with_bottom_gutter(mut self, gutter: f32) -> Self {
        self.bottom_gutter = gutter.max(0.0);
        self
    }

    /// The instructions to draw in the input's own bottom row, under the editor
    /// and the action row. The strip that belongs over the input is the host's;
    /// this is the one entry the host keeps inside the input.
    pub fn with_hints(mut self, hints: Vec<ShortcutHint>) -> Self {
        self.hints = hints;
        // The row is reserved from the first time a surface ships hints, even
        // if the current list is empty: its height is the card's contract.
        self.hints_enabled = true;
        self
    }

    /// Share the editor's insertion point with the host, so the beam survives
    /// the per-frame rebuild.
    pub fn with_caret(mut self, caret: Rc<RefCell<usize>>) -> Self {
        self.caret = caret;
        self
    }

    /// Turn on modal (vim) editing for the editor. The mode badge in the
    /// composer's footer reads the same state, so the surface says which mode
    /// the next key belongs to.
    pub fn with_vim(mut self, vim: Rc<RefCell<VimState>>) -> Self {
        self.vim = Some(vim);
        self
    }

    /// The system clipboard the `"+`/`"*` registers read and write, and the one
    /// a copy, a cut and a paste use.
    pub fn with_clipboard(mut self, clipboard: Rc<RefCell<dyn Clipboard>>) -> Self {
        self.clipboard = Some(clipboard);
        self
    }

    /// Share the editor's selection anchor with the host, so a shift-selection
    /// survives the per-frame rebuild.
    pub fn with_anchor(mut self, anchor: Rc<RefCell<Option<usize>>>) -> Self {
        self.anchor = Some(anchor);
        self
    }

    pub fn with_stop_visible(mut self, visible: bool) -> Self {
        self.stop_visible = visible;
        self
    }

    pub fn with_on_change<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_send<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_send = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Choose which key sends: true keeps Enter as the send key; false makes
    /// Enter insert a newline and Cmd/Ctrl+Enter the send gesture.
    pub fn with_enter_submits(mut self, enter_submits: bool) -> Self {
        self.enter_submits = enter_submits;
        self
    }

    /// Cmd/Ctrl+Enter submits the draft as a NEW agent conversation (warp-new).
    pub fn with_on_cmd_enter<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_cmd_enter = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Cmd/Ctrl+Alt+Enter submits the draft to the cloud agent (warp-new's
    /// `⌘⌥⏎`). The host routes the conversation and runs the turn.
    pub fn with_on_send_to_cloud<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_send_to_cloud = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_attach<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_attach = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the attach (`+`) menu's open flag with the app. The composer is
    /// rebuilt every frame, so the card stays up only while this cell says so;
    /// a host that never passes one gets a composer that opens the rows in its
    /// own session only (fine for tests and one-shot previews).
    pub fn with_attach_menu_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.attach_menu_open = open;
        self
    }

    /// Share the attach menu's keyboard highlight with the app, so Up/Down and
    /// Enter keep working across the per-frame rebuild the way the model card's
    /// highlight does.
    pub fn with_attach_menu_highlight(mut self, highlight: Rc<RefCell<Option<usize>>>) -> Self {
        self.attach_menu_highlight = highlight;
        self
    }

    /// Replace the attach menu's rows. The default set is derived from the
    /// callbacks the host wired — files, image, link, code, voice — so a host
    /// with a custom set (a shorter, product-specific card) can name its own.
    pub fn with_attach_menu_items(mut self, items: Vec<PopupMenuItem>) -> Self {
        self.attach_menu_items = items;
        self
    }

    /// The callback a row of a host-supplied attach menu reports through. The
    /// default menu (built from `on_attach`/`on_image`/`on_link`/`on_code`/
    /// `on_voice`) does not need it: each row already routes to its own host
    /// callback.
    pub fn with_on_select_attach_item<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_select_attach_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_select_model<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_select_model = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_select_key<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_select_key = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_select_variant<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_select_variant = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_voice<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_voice = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_image<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_image = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The photo attachment's close control: receives the attachment's index
    /// in the host-owned attachment list and removes only that one.
    pub fn with_on_remove_attachment<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_remove_attachment = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the composer photo close-button focus cell with the host so a
    /// keyboard focus survives the per-frame rebuild.
    pub fn with_photo_focus(mut self, focus: Rc<RefCell<Option<usize>>>) -> Self {
        self.photo_focus = focus;
        self
    }

    pub fn with_on_code<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_code = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_link<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_link = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_stop<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_stop = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Seat an optional host control at the footer's trailing edge: the
    /// documented place for the live-speech button the owner will enable from
    /// Settings (its design is owned by a separate change). The rich input never
    /// draws a send control, so this seat is the only trailing affordance and
    /// stays empty unless a host fills it. The builder runs once per frame, the
    /// way every other child of the composer's rebuilt tree is produced, and the
    /// card's footer still reserves [`COMPOSER_FOOTER_HEIGHT`] either way.
    pub fn with_footer_action<F>(mut self, build: F) -> Self
    where
        F: FnMut() -> Box<dyn Element> + 'static,
    {
        self.footer_action = Some(Rc::new(RefCell::new(build)));
        self
    }

    /// Draw the pane's approval mode beside the model select: the control opens
    /// the four-mode menu, and Shift+Tab cycles them from the keyboard.
    pub fn with_approval_mode(mut self, mode: ApprovalMode) -> Self {
        self.approval_mode = Some(mode);
        self
    }

    /// The mode menu's app-owned open flag, so it survives the per-frame
    /// rebuild the way the model menu's does.
    pub fn with_approval_menu_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.approval_menu_open = open;
        self
    }

    /// The mode menu's app-owned keyboard highlight, like its open flag.
    pub fn with_approval_menu_highlight(mut self, highlight: Rc<RefCell<Option<usize>>>) -> Self {
        self.approval_menu_highlight = highlight;
        self
    }

    /// Report the mode the user picked (or cycled to). The host stores it on
    /// the pane and hands it back on the next frame.
    pub fn with_on_select_approval_mode<F: FnMut(ApprovalMode) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_select_approval_mode = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Show the Chat Layout context indicator in the footer, immediately after
    /// the access-mode control: an empty ring with a progress arc at `progress`
    /// (`0..=1`), no text and no label. Not calling this leaves the control
    /// absent, so the footer's controls close up.
    pub fn with_context_indicator(mut self, progress: f32) -> Self {
        self.context_progress = Some(progress.clamp(0.0, 1.0));
        self
    }

    /// The full context reading behind the indicator: the ring renders its
    /// usage fraction and clicking it opens the popover with the percentage,
    /// used/window figures and the three-colour breakdown.
    pub fn with_context_usage(mut self, usage: ContextUsage) -> Self {
        self.context_progress = Some(usage.fraction());
        self.context_usage = Some(usage);
        self
    }

    /// Share the context popover's open state with the host, so it survives the
    /// per-frame rebuild.
    pub fn with_context_menu_open(mut self, open: Rc<RefCell<bool>>) -> Self {
        self.context_menu_open = open;
        self
    }

    /// Alias matching the Appearance setting's key (`context_quota_indicator`).
    pub fn with_context_quota_indicator(self, progress: f32) -> Self {
        self.with_context_indicator(progress)
    }

    pub fn with_on_focus_change<F: FnMut(bool) + 'static>(mut self, callback: F) -> Self {
        self.on_focus_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the model menu: `items` to show, the app-owned `open` flag (so
    /// open state survives the per-frame rebuild), and a select callback.
    ///
    /// The host draws the models as it draws the slash-command list: one
    /// full-width band over the input, in the same slot, opened by the control
    /// here and taken with Up/Down, Enter or Tab, Escape or a click on a row.
    pub fn with_model_menu<F: FnMut(usize) + 'static>(
        mut self,
        items: Vec<PopupMenuItem>,
        open: Rc<RefCell<bool>>,
        callback: F,
    ) -> Self {
        self.model_menu_items = items;
        self.model_menu_open = open;
        self.on_select_model_item = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Share the model list's chosen row with the host, so the highlight
    /// survives the per-frame rebuild the way the open flag does. A host that
    /// wires no cell keeps the selection inside the composer, which shows the
    /// row the pointer is on but cannot hold the keyboard's own move.
    pub fn with_model_menu_index(mut self, index: Rc<RefCell<usize>>) -> Self {
        self.model_index = index;
        self
    }

    /// Attach the column tray the model control opens. Setting one replaces the
    /// flat model list as what the control opens: the same press toggles the
    /// tray, and the keys the arrows send go to its columns.
    pub fn with_model_tray(mut self, tray: ComposerModelTray) -> Self {
        self.model_tray = Some(tray);
        self
    }

    pub fn value(&self) -> String {
        self.value.borrow().clone()
    }

    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }

    pub fn attachments(&self) -> &[String] {
        &self.attachments
    }

    /// The instruction row: one fixed-height line of shortcut hints, drawn
    /// **under** the composer card and aligned to its trailing edge (owner:
    /// "Enter send, Cmd+Enter send to cloud, tasks…" belong below the card, to
    /// the right). A spacer takes the leading space so the row never paints
    /// over the card and never changes the card's measured height.
    ///
    /// The element is [`ComposerHintsRow`], which is exactly
    /// [`COMPOSER_HINTS_ROW_HEIGHT`] tall whether it holds one entry, three or
    /// none; the card under it therefore has one height for every draft.
    fn instructions_row(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        if !self.hints_enabled {
            return None;
        }
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(Spacer::new().finish())
            .with_child(ComposerHintsRow::new(self.hints.clone()).finish())
            .finish();
        let _ = app;
        Some(
            ConstrainedBox::new(row)
                .with_min_height(COMPOSER_HINTS_ROW_HEIGHT)
                .finish(),
        )
    }

    /// The footer row under the editor: the borderless controls on the left
    /// (attach, the model chip, the approval mode, the modal badge), the stop
    /// circle while a turn streams, and the documented trailing-action seat
    /// where the optional live-speech control will sit. The row keeps
    /// [`COMPOSER_FOOTER_HEIGHT`] so the card's layout is the same whether or
    /// not anything sits at its right end; the left group wraps on a narrow
    /// pane instead of running past the input's edge.
    ///
    /// **There is no send control.** The owner removed the circular send button:
    /// a draft is sent with Enter, Cmd/Ctrl+Enter or Cmd/Ctrl+Alt+Enter (the
    /// keyboard paths below and in the editor), never with a press on the bar.
    fn footer_row(&mut self, app: &AppContext) -> Option<Box<dyn Element>> {
        let left = self.action_children(app);
        let right = self.stop_control(app);
        // A submit surface keeps the footer row even when every control in it is
        // absent: the row is what reserves [`COMPOSER_FOOTER_HEIGHT`] inside the
        // card, and the hosts size their panes from that height (the shell pane's
        // pty rows, `COMPOSER_BAR_RESERVED_HEIGHT`). Removing the send circle
        // must not shrink the card.
        let submits = self.on_send.is_some() || self.on_cmd_enter.is_some();
        if left.is_empty()
            && right.is_none()
            && self.footer_action.is_none()
            && !submits
            && !self.hints_enabled
        {
            return None;
        }
        let sm = app.theme.spacing_px(SpacingToken::Sm);
        // The row reserves its height even when it holds no control at all: the
        // footer's 32pt is what keeps the card — and the height a shell pane
        // reserves for its pty bar — stable now that the send circle is gone.
        // The invisible zero-width strut is the tallest child of the row's wrap,
        // so it is the row's cross-axis height.
        let mut left = left;
        left.push(
            Empty::new()
                .with_size(vec2f(0.0, COMPOSER_FOOTER_HEIGHT))
                .finish(),
        );
        // 439: one line, never a wrapped second row. The model truncates and
        // the approval control drops to its icon before anything wraps.
        let left_row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(sm)
            .with_children(left)
            .finish();
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(sm)
            .with_child(Expanded::new(left_row).finish());
        if let Some(right) = right {
            row = row.with_child(right);
        }
        // The optional trailing control's seat: the live-speech button will sit
        // here, at the footer's right end, when the owner enables it from
        // Settings. Nothing is wired today, so the seat is empty.
        if let Some(build) = self.footer_action.clone() {
            row = row.with_child((build.borrow_mut())());
        }
        Some(
            ConstrainedBox::new(row.finish())
                .with_min_height(COMPOSER_FOOTER_HEIGHT)
                .finish(),
        )
    }

    /// The stop circle at the footer's right end, while a turn streams. A
    /// surface with no stop keeps the footer text-only. The error-red circle is
    /// the only round control left in the bar: the send circle it used to swap
    /// with was removed by the owner.
    fn stop_control(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        if !self.stop_visible {
            return None;
        }
        let on_stop = self.on_stop.clone()?;
        let circle = ComposerButton::new(
            Icon::new("stop")
                .with_size(14.0)
                .with_theme_color(ColorToken::Bg, app)
                .finish(),
        )
        .with_height(COMPOSER_SEND_SIZE)
        .with_h_pad((COMPOSER_SEND_SIZE - 14.0) / 2.0)
        .with_radius(COMPOSER_SEND_SIZE / 2.0)
        .with_fill(ColorToken::Error)
        .with_fill_alpha(0.9)
        .with_on_click(move || (on_stop.borrow_mut())())
        .finish();
        Some(
            Tooltip::new(circle, "Stop")
                .with_position(TooltipPosition::Above)
                .finish(),
        )
    }

    /// The Pie-style context row over the editor: where the turn runs, which
    /// folder it runs in and (inside a repository) which branch. Each control is
    /// one quiet [`ContextPill`]: muted 13pt label, 14pt leading glyph, a 6pt
    /// gap and a 12pt chevron, with no border or fill at rest and a hover band.
    ///
    /// The row is left-aligned with an even gap, the reference's three chips.
    /// The host owns every value and every tray; an empty folder or branch
    /// simply leaves that chip out, so a no-git folder shows two chips and a
    /// pane with no host context shows none.
    /// The files the attach control picked, one quiet chip each. The same row
    /// rides over the normal editor and over the extended mini's strip, so an
    /// attachment stays visible in both states.
    fn attachment_row(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        let files: Vec<(usize, &String)> = self
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, attachment)| !is_photo_attachment(attachment))
            .collect();
        if files.is_empty() {
            return None;
        }
        let mut attachment_row = Wrap::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_run_spacing(6.0);
        for (_, attachment) in files {
            // A chip is one more rounded control: 24pt tall, its own 1px
            // outline, the raised fill, so it reads as part of the field it
            // belongs to rather than as a loose label.
            let chip = Container::new(
                Text::new(attachment.clone())
                    .with_theme_color(ColorToken::Text, app)
                    .with_font_size(CONTROL_TEXT_SIZE)
                    .with_max_lines(1)
                    .finish(),
            )
            .with_background(Fill::Solid(app.theme.color(ColorToken::Hover)))
            .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .with_corner_radius(COMPOSER_CONTROL_RADIUS)
            .with_padding(EdgeInsets::new(8.0, 3.0, 8.0, 3.0))
            .finish();
            attachment_row = attachment_row.with_child(chip);
        }
        Some(attachment_row.finish())
    }

    /// The photo strip over the editor: one fixed rounded thumbnail per image
    /// attachment, each with its own top-right X close control. Multiple
    /// photos wrap onto another run; non-image attachments stay in the file
    /// chip row. The index passed to the remove callback is the attachment's
    /// position in the host-owned list so only that photo is removed.
    fn photo_strip(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        let photos: Vec<(usize, &String)> = self
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, attachment)| is_photo_attachment(attachment))
            .collect();
        if photos.is_empty() {
            return None;
        }
        let focused = *self.photo_focus.borrow();
        let on_remove = self.on_remove_attachment.clone();
        let focus_cell = self.photo_focus.clone();
        let mut strip = Wrap::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(COMPOSER_PHOTO_GAP)
            .with_run_spacing(COMPOSER_PHOTO_GAP);
        for (index, path) in photos {
            let callback = {
                let on_remove = on_remove.clone();
                let focus_cell = focus_cell.clone();
                Rc::new(RefCell::new(move |removed: usize| {
                    *focus_cell.borrow_mut() = None;
                    if let Some(cb) = on_remove.as_ref() {
                        (cb.borrow_mut())(removed);
                    }
                })) as Rc<RefCell<dyn FnMut(usize)>>
            };
            strip = strip.with_child(composer_photo_tile(
                path,
                index,
                focused == Some(index),
                Some(callback),
            ));
        }
        let _ = app;
        Some(strip.finish())
    }

    /// The quiet project/branch chips (and, for the normal row, the
    /// environment chip), built from the host's labels and trays. Both the
    /// normal context row and the extended mini's strip use this one list, so
    /// the two surfaces can never show different context.
    fn context_chips(
        &self,
        app: &AppContext,
        include_harness: bool,
        compact: bool,
    ) -> Vec<Box<dyn Element>> {
        // The row is the card's inner width less the row's own 12pt inset on
        // each side. A single label may use all of it; three chips that no
        // longer fit wrap onto another line, and a name too long even for a
        // line of its own is cut with an ellipsis instead of pushing the card
        // out of the pane.
        let available = self
            .layout_width
            .map(|width| {
                (width - COMPOSER_CARD_INSET * 2.0 - COMPOSER_CONTEXT_ROW_INSET * 2.0).max(0.0)
            })
            .filter(|width| width.is_finite());
        let label_cap = available.map(|width| {
            let cap = (width - 52.0).max(36.0);
            // The extended mini has to hold its context chips on one 420pt
            // strip; a tighter label cap keeps them to one compact run.
            if compact {
                cap.min(110.0)
            } else {
                cap
            }
        });
        let mut chips: Vec<Box<dyn Element>> = Vec::new();
        // The Pie popovers' own measured scale: 14pt labels, 12pt descriptions,
        // a darker `Surface` casing and the reference's `SurfaceRaised` hover
        // band. The `…` names in the chip stay one line.
        let menu_style = PopupMenuStyle {
            submenu_width: Some(SSH_MENU_WIDTH),
            ..PopupMenuStyle::popover()
        };
        if include_harness {
            if let Some(label) = self
                .harness_label
                .clone()
                .filter(|label| !label.trim().is_empty())
            {
                let mut chip = ContextPill::new(self.harness_icon, label)
                    .with_tooltip("Where this turn runs")
                    .with_max_label_width(label_cap.unwrap_or(CONTEXT_ENVIRONMENT_LABEL_MAX));
                if let Some(cb) = self.on_select_harness_item.clone() {
                    chip = chip
                        .with_menu(
                            self.harness_menu_items.clone(),
                            self.harness_menu_open.clone(),
                            move |idx| (cb.borrow_mut())(idx),
                        )
                        .with_tray_side(PillTraySide::Above)
                        .with_menu_style(menu_style)
                        .with_menu_max_width(ENVIRONMENT_MENU_WIDTH);
                    if let (Some(index), Some(highlight), Some(keyboard)) = (
                        self.harness_submenu_index.clone(),
                        self.harness_submenu_highlight.clone(),
                        self.harness_submenu_keyboard.clone(),
                    ) {
                        chip = chip.with_submenu_state(index, highlight, keyboard);
                    }
                }
                chips.push(chip.finish(app));
            }
        }
        // The project chip is always one of the three: when no project is
        // bound it says "No Project" rather than inviting a folder choice.
        if self.on_select_dir_item.is_some() || !self.dir_label.trim().is_empty() {
            let label = if self.dir_label.trim().is_empty() {
                "No Project".to_string()
            } else {
                self.dir_label.clone()
            };
            let mut chip = ContextPill::new("folder", label.clone())
                .with_tooltip("Project")
                .with_max_label_width(label_cap.unwrap_or(CONTEXT_PROJECT_LABEL_MAX));
            if label == "No Project" {
                chip = chip.without_icon();
            }
            if let Some(cb) = self.on_select_dir_item.clone() {
                chip = chip
                    .with_menu(
                        self.dir_menu_items.clone(),
                        self.dir_menu_open.clone(),
                        move |idx| (cb.borrow_mut())(idx),
                    )
                    .with_highlight_index(self.dir_menu_highlight.clone())
                    .with_tray_side(PillTraySide::Above)
                    .with_menu_style(menu_style)
                    // 1571: the bound project is marked by the tick and the
                    // hover band; its name stays normal label ink instead of
                    // turning accent blue in the project tray.
                    .with_menu_selected_color(ColorToken::Text)
                    .with_menu_max_width(PROJECT_MENU_WIDTH);
            }
            chips.push(chip.finish(app));
        }
        let has_project = !self.dir_label.trim().is_empty();
        if has_project && !self.branch_label.trim().is_empty() {
            let mut chip = ContextPill::new("branch", self.branch_label.clone())
                .with_tooltip("Git branch")
                .with_max_label_width(label_cap.unwrap_or(CONTEXT_BRANCH_LABEL_MAX));
            if let Some(cb) = self.on_select_branch_item.clone() {
                chip = chip
                    .with_menu(
                        self.branch_menu_items.clone(),
                        self.branch_menu_open.clone(),
                        move |idx| (cb.borrow_mut())(idx),
                    )
                    .with_highlight_index(self.branch_menu_highlight.clone())
                    .with_tray_side(PillTraySide::Above)
                    .with_menu_style(menu_style)
                    .with_menu_max_width(BRANCH_MENU_WIDTH);
            }
            chips.push(chip.finish(app));
        }
        chips
    }

    /// The normal context row over the editor, when the host opted into it.
    fn context_row(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        // The host decides whether this surface introduces a conversation with
        // the row at all; a host that turned it off keeps every label and menu
        // wired but draws none of them. (The chat view retires the row once the
        // transcript has its first message, so the same rich composer stays.)
        if !self.context_row {
            return None;
        }
        self.context_row_from_chips(self.context_chips(app, true, false))
    }

    /// Wrap a set of context/tool chips in the row the composer already uses:
    /// tight spacing, a 12pt inset a side, wrapping when the pane is narrow,
    /// and the frame's last layer while one of the chips' trays is open.
    fn context_row_from_chips(&self, chips: Vec<Box<dyn Element>>) -> Option<Box<dyn Element>> {
        if chips.is_empty() {
            return None;
        }
        let row = Wrap::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(CONTEXT_CHIP_GAP)
            .with_run_spacing(CONTEXT_CHIP_ROW_GAP)
            .with_children(chips)
            .finish();
        let row = Padding::new(
            row,
            EdgeInsets::new(
                COMPOSER_CONTEXT_ROW_INSET,
                0.0,
                COMPOSER_CONTEXT_ROW_INSET,
                0.0,
            ),
        )
        .finish();
        // The chips' trays are popovers, not in-flow children: while one is
        // open the whole row rides the frame's last-painted layer so the input
        // segment below cannot cover the tray (the SSH flyout is taller than the
        // composer). The element still lays out and dispatches where it sits.
        Some(
            DeferredContextRow::new(
                row,
                vec![
                    self.harness_menu_open.clone(),
                    self.dir_menu_open.clone(),
                    self.branch_menu_open.clone(),
                    self.attach_menu_open.clone(),
                    self.model_menu_open.clone(),
                    self.approval_menu_open.clone(),
                ],
            )
            .finish(),
        )
    }

    /// The extended mini's compact tool strip: the same attach/model/approval
    /// controls the normal footer carries, on one 24pt row. It is deliberately
    /// **not** the normal footer: it sits under the mini editor and never adds
    /// the editor or the 32pt footer height, so the extended mini still reads
    /// as a small strip rather than the full composer.
    fn mini_tools_row(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        self.context_row_from_chips(self.action_children(app))
    }

    /// The model control: the model the draft runs on, which opens the
    /// app-standard model popover anchored above it (see `elements::model_tray`).
    ///
    /// The chip is the same quiet control as the context pills: 24pt tall, an
    /// 8pt inset, the 13pt model name (and only the name — no reasoning-level
    /// caption), the reference's 6pt gap and a 12pt chevron, the shared 6pt
    /// control radius, and the standard hover band. Its label keeps the same
    /// muted chrome ink as the approval-mode label beside it, open or closed.
    /// A pane with no model configured reads [`MODEL_NOT_CONFIGURED`] rather
    /// than a model name.
    fn model_control(&self, app: &AppContext, label: String) -> Box<dyn Element> {
        // The catalogue's own display name, with the host label as the fallback
        // when the catalogue no longer holds the model. A harness-backed model
        // also carries its selected inline variant in the chip.
        let catalogue_label = self.model_tray.as_ref().and_then(|tray| {
            tray.current_label()
                .filter(|name| !name.trim().is_empty())
        });
        let text = match catalogue_label {
            Some(name) => name,
            None if label.trim().is_empty() => MODEL_NOT_CONFIGURED.to_string(),
            None => label,
        };
        // The chip never grows past DSH's 360pt cap or the footer it sits in: a
        // long name ellipsizes. The chip is one compact line and names only the
        // model; the reasoning level lives in the popover, not beside the name.
        let chip_cap = self
            .layout_width
            .map(|width| {
                (width - MODEL_CHIP_FOOTER_INSET)
                    .min(MODEL_CHIP_MAX_WIDTH)
                    .max(MODEL_CHIP_CHROME + 24.0)
            })
            .unwrap_or(MODEL_CHIP_MAX_WIDTH);
        let text = fit_model_chip(text, chip_cap);

        // The standard chip geometry: a 13pt label, an 8pt inset on both sides,
        // a 6pt gap and a 12pt chevron.
        let row = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Text::new(text)
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_size(CONTEXT_PILL_LABEL_SIZE)
                    .with_max_lines(1)
                    .finish(),
            )
            .with_child(
                Icon::new("chevron-down")
                    .with_size(CONTEXT_PILL_LABEL_SIZE * 0.75)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        let button = ComposerButton::new(row.finish())
            .with_height(CONTEXT_PILL_HEIGHT)
            .with_h_pad(8.0)
            .with_radius(COMPOSER_CONTROL_RADIUS)
            .with_outline(false)
            .with_hover_fill(ColorToken::ContentBg);
        // Opening the popover makes this composer the keyboard's owner as well
        // as the pointer's.
        let focus_on_open = self.on_focus_change.clone();
        let button = if self.model_tray.is_some() {
            // The standard popover's trigger owns the open/close toggle; this
            // press puts away the command list and focuses the pane so the
            // popover's keys belong to the composer that opened it.
            let dismissed = self.slash_dismissed.clone();
            let focus = focus_on_open.clone();
            button
                .with_on_click(move || {
                    *dismissed.borrow_mut() = true;
                    if let Some(cb) = focus.as_ref() {
                        (cb.borrow_mut())(true);
                    }
                })
                .finish()
        } else {
            match self.on_select_model_item.clone() {
                // The list is the host's, drawn over the whole input block; the
                // control opens and closes it.
                Some(_) => {
                    let open = self.model_menu_open.clone();
                    let index = self.model_index.clone();
                    let dismissed = self.slash_dismissed.clone();
                    let selected = self
                        .model_menu_items
                        .iter()
                        .position(|item| item.selected)
                        .unwrap_or(0);
                    let focus = focus_on_open.clone();
                    button
                        .with_on_click(move || {
                            let mut open = open.borrow_mut();
                            if !*open {
                                *index.borrow_mut() = selected;
                                *dismissed.borrow_mut() = true;
                                if let Some(cb) = focus.as_ref() {
                                    (cb.borrow_mut())(true);
                                }
                            }
                            *open = !*open;
                        })
                        .finish()
                }
                None => match self.on_select_model.clone() {
                    Some(cb) => button.with_on_click(move || (cb.borrow_mut())()).finish(),
                    None => button.finish(),
                },
            }
        };
        // A tray-backed chip owns hover for its reasoning/Agent teamwork
        // flyouts, so it carries no competing tooltip above the chip.
        let trigger = if self.model_tray.is_some() {
            button
        } else {
            Tooltip::new(button, "Select model")
                .with_position(TooltipPosition::Above)
                .finish()
        };
        // The standard popover is anchored to this chip and clamps into the
        // window above the composer.
        match self.model_tray.as_ref() {
            Some(tray) => {
                let on_open = self.on_focus_change.clone().map(|cb| {
                    Rc::new(RefCell::new(move || (cb.borrow_mut())(true)))
                        as Rc<RefCell<dyn FnMut() + 'static>>
                });
                tray.popup_with_keys(trigger, self.focused, on_open)
            }
            None => trigger,
        }
    }

    /// The approval-mode control: the mode the pane runs under, next to the
    /// model it runs on. The control opens the four-mode menu; Shift+Tab cycles
    /// them without opening it. The label is the mode's own word, so the pane
    /// never has to open the menu to say what policy is in force.
    fn approval_control(&self, app: &AppContext, mode: ApprovalMode) -> Box<dyn Element> {
        // 394: one neutral control, the mode's icon and label in primary ink.
        // 439: on a narrow footer the label drops and only the icon + tooltip
        // stay, so the row never wraps.
        let compact = self.layout_width.is_some_and(|width| width < 460.0);
        let mut pill =
            ContextPill::new(mode.icon(), if compact { "" } else { mode.display_label() })
                // The same muted chrome ink as the model chip beside it.
                .with_label_color(ColorToken::Muted)
                .with_hover_fill(ColorToken::ContentBg)
                .with_tooltip(format!(
                    "Approval mode · {} · shift+tab to cycle",
                    mode.display_description()
                ))
                .with_tray_side(PillTraySide::Above)
                .with_menu_style(PopupMenuStyle::popover())
                .with_menu_max_width(popover::WIDTH);
        if let Some(cb) = self.on_select_approval_mode.clone() {
            let items = ApprovalMode::DISPLAY_ORDER
                .iter()
                .map(|option| {
                    let mut item = PopupMenuItem::new(option.display_label())
                        .with_icon(option.icon())
                        .with_description(option.display_description());
                    if *option == mode {
                        item = item.selected();
                    }
                    item
                })
                .collect();
            pill = pill
                .with_menu(items, self.approval_menu_open.clone(), move |index| {
                    let chosen = ApprovalMode::DISPLAY_ORDER
                        .get(index)
                        .copied()
                        .unwrap_or(ApprovalMode::Manual);
                    (cb.borrow_mut())(chosen)
                })
                .with_highlight_index(self.approval_menu_highlight.clone());
        }
        DeferredApprovalCard::new(pill.finish(app), self.approval_menu_open.clone()).finish()
    }

    /// Shift+Tab cycles the pane's approval mode. Taken before the editor sees
    /// the key, and only when the host wired the control and the callback.
    fn handle_approval_mode_key(&mut self, event: &DispatchedEvent) -> bool {
        if !self.focused {
            return false;
        }
        let (Some(mode), Some(cb)) = (self.approval_mode, self.on_select_approval_mode.clone())
        else {
            return false;
        };
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if key != "Tab" || !modifiers.shift || modifiers.command || modifiers.ctrl || modifiers.alt
        {
            return false;
        }
        (cb.borrow_mut())(mode.next());
        true
    }

    /// The rows and actions of the attach (`+`) card. The default set is
    /// derived from the callbacks the host wired; a host that supplied its own
    /// rows gets a `custom` flag and no built-in actions (its select callback
    /// is the only route).
    fn attach_menu_rows(&self) -> (Vec<PopupMenuItem>, Vec<AttachAction>, bool) {
        let mut actions: Vec<AttachAction> = Vec::new();
        let mut items = self.attach_menu_items.clone();
        let custom = !items.is_empty();
        if !custom {
            if self.on_attach.is_some() {
                items.push(PopupMenuItem::new("Add files").with_icon("folder"));
                actions.push(AttachAction::Files);
            }
            if self.on_image.is_some() {
                items.push(PopupMenuItem::new("Add image").with_icon("image"));
                actions.push(AttachAction::Image);
            }
            if self.on_link.is_some() {
                items.push(PopupMenuItem::new("Add link").with_icon("link"));
                actions.push(AttachAction::Link);
            }
            if self.on_code.is_some() {
                items.push(PopupMenuItem::new("Add code").with_icon("code"));
                actions.push(AttachAction::Code);
            }
            if self.on_voice.is_some() {
                items.push(PopupMenuItem::new("Voice input").with_icon("mic"));
                actions.push(AttachAction::Voice);
            }
        }
        (items, actions, custom)
    }

    /// Fire the host callback a taken attach row names. The card reports a row
    /// index; a default row maps to one of the host's gestures, a custom row to
    /// the host's own select callback.
    fn fire_attach_row(&self, actions: &[AttachAction], custom: bool, index: usize) {
        if custom {
            if let Some(cb) = self.on_select_attach_item.as_ref() {
                (cb.borrow_mut())(index);
            }
            return;
        }
        let Some(action) = actions.get(index).copied() else {
            return;
        };
        let callback = match action {
            AttachAction::Files => self.on_attach.clone(),
            AttachAction::Image => self.on_image.clone(),
            AttachAction::Link => self.on_link.clone(),
            AttachAction::Code => self.on_code.clone(),
            AttachAction::Voice => self.on_voice.clone(),
        };
        if let Some(cb) = callback {
            (cb.borrow_mut())();
        }
    }

    /// Keys the open attach card takes before the editor sees them: Up/Down move
    /// the highlight, Enter/Tab take the row, Escape puts the card away. The
    /// popup draws the highlight from the app-owned cell, so the two never
    /// disagree across the per-frame rebuild.
    fn handle_attach_menu_key(&mut self, event: &DispatchedEvent) -> bool {
        if !self.focused || !*self.attach_menu_open.borrow() {
            return false;
        }
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        let (items, actions, custom) = self.attach_menu_rows();
        if items.is_empty() {
            return false;
        }
        match key.as_str() {
            "ArrowDown" | "ArrowUp" => {
                let len = items.len();
                let down = key == "ArrowDown";
                let next = match *self.attach_menu_highlight.borrow() {
                    Some(current) => {
                        let current = current.min(len - 1);
                        if down {
                            (current + 1) % len
                        } else {
                            (current + len - 1) % len
                        }
                    }
                    // Opening the card highlights nothing: the first Down
                    // starts at the top, the first Up at the bottom.
                    None if down => 0,
                    None => len - 1,
                };
                *self.attach_menu_highlight.borrow_mut() = Some(next);
                true
            }
            "Enter" | "Tab" if !modifiers.shift => {
                // Nothing is highlighted on open; take no row until the
                // pointer or a key has highlighted one.
                let Some(index) = *self.attach_menu_highlight.borrow() else {
                    return true;
                };
                let index = index.min(items.len() - 1);
                *self.attach_menu_open.borrow_mut() = false;
                self.fire_attach_row(&actions, custom, index);
                true
            }
            "Escape" => {
                *self.attach_menu_open.borrow_mut() = false;
                true
            }
            _ => false,
        }
    }

    /// The attach (`+`) control: the footer's leading glyph, which opens a
    /// DeepSeek-Harness-style card above itself instead of firing a picker
    /// straight away. The rows are the host's real gestures — files, an image,
    /// a link, a code block, voice input — and each one routes to the callback
    /// the host wired, so a card never offers a row that does nothing.
    ///
    /// The card is a [`PopupMenu`], the same surface the environment and the
    /// directory trays use before their retirement: anchored above the `+`,
    /// rounded, one 32pt row per action, a highlight the keyboard and the
    /// pointer share, and an outside press that puts it away.
    fn attach_control(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        let (items, actions, custom) = self.attach_menu_rows();
        if items.is_empty() {
            return None;
        }
        let attach = ComposerButton::new(
            Icon::new("plus")
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_height(CONTEXT_PILL_HEIGHT)
        // No side inset: the `+` is the footer's left edge, the reference's
        // first glyph on the row.
        .with_h_pad(0.0)
        .with_radius(COMPOSER_CONTROL_RADIUS)
        .with_outline(false)
        .with_hover_fill(ColorToken::Selected)
        .finish();
        let trigger = Tooltip::new(attach, "Add context")
            .with_position(TooltipPosition::Above)
            .finish();
        // The click path and the key path both end in the same host callback,
        // so a row taken with Enter and a row taken with the pointer agree.
        let actions_for_click = actions;
        let custom_for_click = custom;
        let on_select_attach = self.on_select_attach_item.clone();
        let on_attach = self.on_attach.clone();
        let on_image = self.on_image.clone();
        let on_link = self.on_link.clone();
        let on_code = self.on_code.clone();
        let on_voice = self.on_voice.clone();
        let open = self.attach_menu_open.clone();
        Some(
            PopupMenu::new(trigger, items)
                .with_open(self.attach_menu_open.clone())
                .with_highlight_index(self.attach_menu_highlight.clone())
                .with_position(PopupMenuPosition::Above)
                .with_max_height(popover::MAX_HEIGHT)
                .with_on_select(move |index| {
                    *open.borrow_mut() = false;
                    if custom_for_click {
                        if let Some(cb) = on_select_attach.as_ref() {
                            (cb.borrow_mut())(index);
                        }
                        return;
                    }
                    let callback = match actions_for_click.get(index).copied() {
                        Some(AttachAction::Files) => on_attach.clone(),
                        Some(AttachAction::Image) => on_image.clone(),
                        Some(AttachAction::Link) => on_link.clone(),
                        Some(AttachAction::Code) => on_code.clone(),
                        Some(AttachAction::Voice) => on_voice.clone(),
                        None => None,
                    };
                    if let Some(cb) = callback {
                        (cb.borrow_mut())();
                    }
                })
                .finish(),
        )
    }

    /// The footer's left group, left to right: the attach control, the model
    /// chip or the custom harness's own mark, the approval mode and the modal
    /// badge. A plain shell command runs no model, so a terminal composer
    /// contributes only what its host wired. A custom harness owns its own model
    /// and approvals, so its mark stands alone where those two controls would
    /// be. The stop circle (and the optional trailing action) is not in this
    /// group: it is the footer's right end (see `stop_control`); the send
    /// circle was removed from the rich input entirely.
    fn action_children(&self, app: &AppContext) -> Vec<Box<dyn Element>> {
        let mut children: Vec<Box<dyn Element>> = Vec::new();
        let badge = self.vim.as_ref().map(|vim| self.mode_badge(app, vim));
        if let Some(attach) = self.attach_control(app) {
            children.push(attach);
        }
        if let Some(harness) = self.agent_harness {
            let name = goble_core::harness::harness_for(harness)
                .map(|spec| spec.name)
                .unwrap_or(harness);
            let mark = Container::new(harness_bar_mark(harness, 16.0, app))
                .with_padding(EdgeInsets::new(CONTROL_H_PAD, 0.0, CONTROL_H_PAD, 0.0))
                .finish();
            children.push(
                Tooltip::new(mark, format!("{name} harness"))
                    .with_position(TooltipPosition::Above)
                    .finish(),
            );
        } else {
            if let Some(label) = self.model_label.clone() {
                children.push(self.model_control(app, label));
            }
            if let Some(mode) = self.approval_mode {
                children.push(self.approval_control(app, mode));
                if let Some(progress) = self.context_progress {
                    // Immediately after the access-mode control, centred in the
                    // same row. Ring only: no tooltip, label or percentage; a
                    // click opens the context usage popover when the host wired
                    // the full reading behind it.
                    let ring = ContextRing::new(progress).finish();
                    if let Some(usage) = self.context_usage {
                        children.push(
                            ContextRingPopover::new(ring, usage, self.context_menu_open.clone())
                                .with_hit_state(self.context_hit.clone())
                                .finish(),
                        );
                    } else {
                        children.push(ring);
                    }
                }
            }
        }
        if let Some(badge) = badge {
            children.push(badge);
        }
        children
    }

    /// The modal-editing badge, the last control of the footer: the half-typed
    /// command while one is pending, otherwise the mode the next key belongs
    /// to.
    fn mode_badge(&self, app: &AppContext, vim: &Rc<RefCell<VimState>>) -> Box<dyn Element> {
        let vim = vim.borrow();
        let showcmd = vim.showcmd();
        let mode = vim.mode();
        let text = if showcmd.is_empty() {
            mode.label().to_string()
        } else {
            showcmd
        };
        // Insert mode is the ordinary state, so it reads as a quiet hint; the
        // command modes carry the accent.
        let color = if mode == VimMode::Insert {
            ColorToken::Muted
        } else {
            ColorToken::Accent
        };
        let tooltip = if mode == VimMode::Insert {
            "Vim: insert mode (Esc for normal mode)"
        } else {
            "Vim mode"
        };
        Tooltip::new(
            Text::new(text)
                .with_theme_color(color, app)
                .with_font_size(CONTROL_TEXT_SIZE)
                .finish(),
            tooltip,
        )
        .with_position(TooltipPosition::Above)
        .finish()
    }

    /// The queued Side Question insertion: a tinted blue rounded chip with
    /// the side-question glyph, the short title in the accent ink, the muted
    /// continuation under it, and its own dismiss. It sits over the editor and
    /// leaves the composer's footer exactly as it was.
    fn queued_insert_row(&self, chip: &QueuedInsertChip, app: &AppContext) -> Box<dyn Element> {
        let accent = app.theme.color(ColorToken::Accent);
        let muted = app.theme.color(ColorToken::Muted);
        // A tint of the accent, never a second surface: the chip reads as
        // "queued context", not as another field.
        let tint = app.theme.color(ColorToken::ContentBg).mix(&accent, 0.18);
        let mut row = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Icon::new("side-question")
                    .with_size(14.0)
                    .with_color(accent)
                    .finish(),
            )
            .with_child(
                ConstrainedBox::new(
                    Flex::column()
                        .with_main_axis_size(MainAxisSize::Min)
                        .with_cross_axis_alignment(CrossAxisAlignment::Start)
                        .with_child(
                            Text::new(chip.title.clone())
                                .with_color(accent)
                                .with_font_size(CONTROL_TEXT_SIZE)
                                .with_max_lines(1)
                                .finish(),
                        )
                        .with_child(
                            Text::new(chip.detail.clone())
                                .with_color(muted)
                                .with_font_size(CONTROL_TEXT_SIZE)
                                .with_max_lines(1)
                                .finish(),
                        )
                        .finish(),
                )
                .with_max_width(360.0)
                .finish(),
            );
        if let Some(callback) = self.on_dismiss_queued_insert.clone() {
            row = row.with_child(
                ComposerButton::new(
                    Icon::new("x-close")
                        .with_size(12.0)
                        .with_color(muted)
                        .finish(),
                )
                .with_height(18.0)
                .with_h_pad(3.0)
                .with_radius(9.0)
                .with_on_click(move || (callback.borrow_mut())())
                .finish(),
            );
        }
        Container::new(row.finish())
            .with_background(Fill::Solid(tint))
            .with_corner_radius(COMPOSER_CONTROL_RADIUS)
            .with_padding(EdgeInsets::new(8.0, 5.0, 8.0, 5.0))
            .finish()
    }

    /// The submit closure the editor's Enter path calls. The submit carries the
    /// Enter key's modifiers so the host can route a plain Enter (a terminal
    /// command) vs Cmd/Ctrl+Enter (a NEW agent conversation). The rich input
    /// draws no send control — the keyboard is the whole send gesture — so this
    /// closure is reached from the editor alone.
    fn submit_callback(&self) -> Rc<RefCell<dyn FnMut(ModifiersState)>> {
        let value_for_send = self.value.clone();
        let on_send = self.on_send.clone();
        let on_cmd_enter = self.on_cmd_enter.clone();
        let enter_submits = self.enter_submits;
        // A narrow pane's mini composer has no send control either: Enter is
        // still the gesture, and while the mini is eligible the submit also
        // drops the composer's focus so the sent turn lands on the not-focused
        // extended strip instead of leaving a full card over a narrow pane.
        let blur_after_send = self.mini_eligible().then(|| self.on_focus_change.clone());
        Rc::new(RefCell::new(move |modifiers: ModifiersState| {
            let text = value_for_send.borrow().clone();
            let agent_submit = (modifiers.command || modifiers.ctrl) && !modifiers.shift;
            if agent_submit && enter_submits {
                // Cmd/Ctrl+Enter is the way into the agent, not only a submit:
                // the host opens the pane's agent view even with an empty draft
                // (warp-new's gesture), so the callback fires either way. An
                // empty draft is the host's own no-op.
                if let Some(cb) = on_cmd_enter.as_ref() {
                    (cb.borrow_mut())(text.clone());
                }
                *value_for_send.borrow_mut() = String::new();
            } else {
                // An empty submit is the host's own gesture: while a prompt is
                // queued it is the second Enter that sends it now, and every
                // other host treats it as a no-op. When Cmd+Enter is the send
                // shortcut it goes through this same normal send path.
                if let Some(cb) = on_send.as_ref() {
                    (cb.borrow_mut())(text.clone());
                }
                *value_for_send.borrow_mut() = String::new();
            }
            if let Some(Some(cb)) = blur_after_send.as_ref() {
                (cb.borrow_mut())(false);
            }
        }))
    }

    /// Rebuild the rich-input tree.
    ///
    /// One card, two segments, whichever surface this is: the **context band**
    /// on top (the schema/SSH chip, directory, branch, and the environment
    /// control at the right end) and the **input segment** under it
    /// (the editor, the footer row with the attach/model/approval controls and
    /// the circular send, and the host's instruction strip when it has one).
    /// The terminal bar, the agent input, the thread input and the custom
    /// harness's composer all draw this same card — only the set of controls
    /// differs — so switching a pane between its shell and its agent view moves
    /// nothing but the text in the editor.
    fn rebuild(&mut self, app: &AppContext) {
        let send = self.submit_callback();
        let slash_open = self.slash_band_open();

        if self.compact_rest_active() {
            // The main resting pill is not a typing surface yet: every host
            // band it could have opened belongs to the normal card.
            *self.model_menu_open.borrow_mut() = false;
            *self.approval_menu_open.borrow_mut() = false;
            *self.attach_menu_open.borrow_mut() = false;
            *self.context_menu_open.borrow_mut() = false;
            if let Some(tray) = self.model_tray.as_ref() {
                *tray.open.borrow_mut() = false;
            }
            self.rebuild_compact_rest(app, send);
            return;
        }

        if self.mini_active() {
            // The not-focused mini is no typing surface: every host band it
            // could have opened belongs to the normal card.
            *self.model_menu_open.borrow_mut() = false;
            *self.approval_menu_open.borrow_mut() = false;
            *self.attach_menu_open.borrow_mut() = false;
            *self.context_menu_open.borrow_mut() = false;
            if let Some(tray) = self.model_tray.as_ref() {
                *tray.open.borrow_mut() = false;
            }
            self.rebuild_mini(app, send);
            return;
        }

        // The input segment's own column: the draft's attachments, the editor
        // and the footer row. The instruction row is **not** in here any more:
        // the owner moved it under the card, where it cannot change the card's
        // height.
        let mut input = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_main_axis_size(MainAxisSize::Min)
            .with_spacing(COMPOSER_FOOTER_GAP);
        if let Some(chip) = &self.queued_insert {
            input = input.with_child(self.queued_insert_row(chip, app));
        }
        if let Some(photos) = self.photo_strip(app) {
            input = input.with_child(photos);
        }
        if let Some(attachments) = self.attachment_row(app) {
            input = input.with_child(attachments);
        }

        // Neither host band is drawn here: the slash-command list and the model
        // list are the host's, drawn over the whole input block above it. What
        // the composer keeps of them is the key routing — see `handle_slash_key`
        // and `handle_model_key`.
        let value = self.value.clone();
        let on_change = self.on_change.clone();
        let on_focus_change = self.on_focus_change.clone();
        let send_for_submit = send.clone();
        // A disabled bar draws no draft: the preserved text is the app's,
        // handed back once the decision lands, but showing it here would read
        // as an editor that still takes keys. The bar says what it waits for
        // instead. A bar that only *waits* keeps its draft and its keys: the
        // follow-up is exactly what the input is for.
        let textarea = TextArea::new()
            .with_value(if self.disabled {
                String::new()
            } else {
                self.value.borrow().clone()
            })
            .with_placeholder(if self.disabled {
                "Waiting for your decision…".to_string()
            } else if self.waiting {
                // The decision still owns Enter; typing is a follow-up that
                // waits its turn, so the bar says what the input is for.
                "Message the agent while it waits…".to_string()
            } else {
                self.placeholder.clone()
            })
            .with_min_height(COMPOSER_EDITOR_MIN_HEIGHT)
            // The composer's draft is the rich input's body text: 15pt at 1.4
            // line height, the reference's editor size.
            .with_font_size(15.0)
            .with_line_height(1.4)
            .with_focused(self.focused && !self.disabled)
            .with_blur_on_outside_click(self.blur_on_outside_click)
            // The editor owns its whole line: a press to the right of the text
            // is a press in the editor and puts the beam at the end.
            .with_full_width(true)
            // A long draft folds inside the field: the editor stays one text
            // field, and its caret follows the row the index lands in instead
            // of running past the field's edge.
            .with_wrapping(true)
            .with_caret(self.caret.clone())
            .with_vim_opt(self.vim.clone())
            .with_clipboard_opt(self.clipboard.clone())
            .with_anchor_opt(self.anchor.clone())
            .with_enter_submits(self.enter_submits)
            .with_on_change(move |text| {
                *value.borrow_mut() = text.clone();
                // The draft is the menu's query: the host re-filters the
                // commands from it, and the menu opens and closes with the
                // leading `/` itself (see `slash_menu_open`).
                if let Some(cb) = on_change.as_ref() {
                    (cb.borrow_mut())(text);
                }
            })
            .with_on_focus_change(move |focused| {
                if let Some(cb) = on_focus_change.as_ref() {
                    (cb.borrow_mut())(focused);
                }
            })
            .with_on_submit(move |mods| (send_for_submit.borrow_mut())(mods))
            .finish();
        input = input.with_child(
            ConstrainedBox::new(textarea)
                .with_min_height(COMPOSER_EDITOR_MIN_HEIGHT)
                .with_max_height(COMPOSER_EDITOR_MAX_HEIGHT)
                .finish(),
        );

        // The footer row: the borderless controls on the left and the stop
        // circle on the right, both inside the input segment.
        if let Some(footer) = self.footer_row(app) {
            input = input.with_child(footer);
        }

        // The segment is borderless (owner feedback: the rich input and its
        // outer ring read cleaner without one). It is a flat `SurfaceRaised`
        // card over the `Surface` card, separated by tone and its radius alone.
        let input_segment = Container::new(input.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_corner_radius(COMPOSER_INPUT_RADIUS)
            // 16 on the text side, 8 on the trailing side: the footer's
            // controls keep the reference's inset from the segment's edge.
            .with_padding(EdgeInsets::new(16.0, 14.0, 8.0, 8.0))
            .finish();

        // One composer, one card, one fixed instruction row under it. The card
        // holds the Pie-style context row over the input segment; the row is
        // right-aligned under the card, outside its painted surface, so no
        // draft, hint or wrap can change the card's height.
        let context = self.context_row(app);
        let card: Box<dyn Element> = match self.band_bottom_radius {
            Some(panel_radius) => {
                let mut inner = Flex::column()
                    .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .with_main_axis_size(MainAxisSize::Min);
                if let Some(context) = context {
                    inner = inner
                        .with_spacing(COMPOSER_CONTEXT_ROW_GAP)
                        .with_child(context);
                }
                inner = inner.with_child(input_segment);
                if let Some(hints) = self.instructions_row(app) {
                    inner = inner.with_spacing(COMPOSER_HINTS_GAP).with_child(
                        // The band's own casing is 6; six more points put the
                        // row's trailing edge on the input segment's edge.
                        Padding::new(hints, EdgeInsets::new(0.0, 0.0, 6.0, 0.0)).finish(),
                    );
                }
                self.into_band(inner.finish(), app, panel_radius)
            }
            None => {
                let body = match context {
                    Some(context) => Flex::column()
                        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .with_main_axis_size(MainAxisSize::Min)
                        .with_spacing(COMPOSER_CONTEXT_ROW_GAP)
                        .with_child(context)
                        .with_child(input_segment)
                        .finish(),
                    None => input_segment,
                };
                let card = self.into_card(body, app);
                match self.instructions_row(app) {
                    Some(hints) => Flex::column()
                        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                        .with_main_axis_size(MainAxisSize::Min)
                        .with_child(card)
                        .with_child(
                            Padding::new(
                                hints,
                                EdgeInsets::new(
                                    COMPOSER_CARD_GUTTER,
                                    COMPOSER_HINTS_GAP,
                                    COMPOSER_CARD_GUTTER,
                                    self.bottom_gutter,
                                ),
                            )
                            .finish(),
                        )
                        .finish(),
                    None => card,
                }
            }
        };
        // The two bands share one slot over the input, and both are the host's
        // to draw (the command list and the model list, in that order): while
        // the draft is a command that list holds the slot, so the model card is
        // put away rather than drawn beside it — and does not come back when the
        // draft stops being one, because the user never opened it again.
        if slash_open {
            *self.model_menu_open.borrow_mut() = false;
            if let Some(tray) = self.model_tray.as_ref() {
                *tray.open.borrow_mut() = false;
            }
        }
        // A waiting decision puts both bands away: the card above the input is
        // the surface the next key belongs to.
        if self.disabled {
            *self.model_menu_open.borrow_mut() = false;
            *self.approval_menu_open.borrow_mut() = false;
            *self.context_menu_open.borrow_mut() = false;
            if let Some(tray) = self.model_tray.as_ref() {
                *tray.open.borrow_mut() = false;
            }
        }
        self.root = Some(card);
    }

    /// The MAIN chat composer's not-focused resting state: one small centred
    /// pill with just the placeholder. It carries no footer, model, send,
    /// attach or context control; pressing it focuses the editor, the host
    /// flips `focused`, and the next frame draws the normal card. Blurring an
    /// empty draft returns here.
    fn rebuild_compact_rest(
        &mut self,
        app: &AppContext,
        send: Rc<RefCell<dyn FnMut(ModifiersState)>>,
    ) {
        let value = self.value.clone();
        let on_change = self.on_change.clone();
        let on_focus_change = self.on_focus_change.clone();
        let editor = TextArea::new()
            .with_value(String::new())
            .with_placeholder(self.placeholder.clone())
            .with_min_height(COMPOSER_EDITOR_MIN_HEIGHT)
            .with_font_size(15.0)
            .with_line_height(1.4)
            .with_focused(false)
            .with_blur_on_outside_click(self.blur_on_outside_click)
            .with_full_width(true)
            .with_wrapping(true)
            .with_caret(self.caret.clone())
            .with_vim_opt(self.vim.clone())
            .with_clipboard_opt(self.clipboard.clone())
            .with_anchor_opt(self.anchor.clone())
            .with_enter_submits(self.enter_submits)
            .with_on_change(move |text| {
                *value.borrow_mut() = text.clone();
                if let Some(cb) = on_change.as_ref() {
                    (cb.borrow_mut())(text);
                }
            })
            .with_on_focus_change(move |focused| {
                if let Some(cb) = on_focus_change.as_ref() {
                    (cb.borrow_mut())(focused);
                }
            })
            .with_on_submit(move |mods| (send.borrow_mut())(mods))
            .finish();
        let editor = ConstrainedBox::new(editor)
            .with_min_height(COMPOSER_EDITOR_MIN_HEIGHT)
            .with_max_height(COMPOSER_EDITOR_MAX_HEIGHT)
            .finish();
        let card = Container::new(editor)
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_corner_radius(COMPACT_COMPOSER_CARD_RADIUS)
            .with_padding(EdgeInsets::new(
                COMPACT_COMPOSER_PAD_X,
                COMPACT_COMPOSER_PAD_Y,
                COMPACT_COMPOSER_PAD_X,
                COMPACT_COMPOSER_PAD_Y,
            ))
            .finish();
        let width = self
            .layout_width
            .unwrap_or(COMPACT_COMPOSER_MAX_PILL_WIDTH)
            .min(COMPACT_COMPOSER_MAX_PILL_WIDTH)
            .max(0.0);
        let card = ConstrainedBox::new(card).with_width(width).finish();
        let centered = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::Center)
            .with_child(card)
            .finish();
        self.root = Some(
            Padding::new(centered, EdgeInsets::new(0.0, 0.0, 0.0, self.bottom_gutter)).finish(),
        );
    }

    /// The not-focused floating mini: one centred capsule carrying the same
    /// editor (so a press focuses it and the host expands the normal card) and,
    /// once a turn has been sent, a compact strip under it with the conversation
    /// context and the composer's tool controls. It floats above the pane's
    /// bottom gutter, never spans the pane like the normal card, and draws no
    /// microphone.
    fn rebuild_mini(&mut self, app: &AppContext, send: Rc<RefCell<dyn FnMut(ModifiersState)>>) {
        let value = self.value.clone();
        let on_change = self.on_change.clone();
        let on_focus_change = self.on_focus_change.clone();
        let send_for_submit = send;
        let editor = TextArea::new()
            .with_value(self.value.borrow().clone())
            .with_placeholder(self.placeholder.clone())
            .with_min_height(COMPOSER_EDITOR_MIN_HEIGHT)
            .with_font_size(15.0)
            .with_line_height(1.4)
            // The mini only exists while the pane is not focused; pressing it
            // focuses the editor and the host hands back the normal card.
            .with_focused(false)
            .with_blur_on_outside_click(self.blur_on_outside_click)
            .with_full_width(true)
            .with_wrapping(true)
            .with_caret(self.caret.clone())
            .with_vim_opt(self.vim.clone())
            .with_clipboard_opt(self.clipboard.clone())
            .with_anchor_opt(self.anchor.clone())
            .with_enter_submits(self.enter_submits)
            .with_on_change(move |text| {
                *value.borrow_mut() = text.clone();
                if let Some(cb) = on_change.as_ref() {
                    (cb.borrow_mut())(text);
                }
            })
            .with_on_focus_change(move |focused| {
                if let Some(cb) = on_focus_change.as_ref() {
                    (cb.borrow_mut())(focused);
                }
            })
            .with_on_submit(move |mods| (send_for_submit.borrow_mut())(mods))
            .finish();
        let editor = ConstrainedBox::new(editor)
            .with_min_height(COMPOSER_EDITOR_MIN_HEIGHT)
            .with_max_height(COMPOSER_EDITOR_MAX_HEIGHT)
            .finish();
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(Expanded::new(editor).finish());
        // The only trailing control the mini can carry is the same stop circle
        // the normal footer shows while a turn streams; it never adds a mic or
        // a send button of its own.
        if let Some(stop) = self.stop_control(app) {
            row = row.with_child(stop);
        }
        let mut body = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_main_axis_size(MainAxisSize::Min);
        body = body.with_child(row.finish());
        if self.mini_extended {
            if let Some(attachments) = self.attachment_row(app) {
                body = body
                    .with_spacing(MINI_COMPOSER_CHIP_GAP)
                    .with_child(attachments);
            }
            if self.mini_context {
                if let Some(chips) =
                    self.context_row_from_chips(self.context_chips(app, false, true))
                {
                    body = body.with_spacing(MINI_COMPOSER_CHIP_GAP).with_child(chips);
                }
            }
            if let Some(tools) = self.mini_tools_row(app) {
                body = body.with_spacing(MINI_COMPOSER_CHIP_GAP).with_child(tools);
            }
        }
        let card = Container::new(body.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_corner_radius(MINI_COMPOSER_CARD_RADIUS)
            .with_padding(EdgeInsets::new(
                MINI_COMPOSER_PAD_X,
                MINI_COMPOSER_PAD_Y,
                MINI_COMPOSER_PAD_X,
                MINI_COMPOSER_PAD_Y,
            ))
            .finish();
        // One width for both the rest and the extended state: sending a turn
        // changes only the pill's height, never its horizontal geometry.
        let width = self
            .layout_width
            .unwrap_or(MINI_COMPOSER_MAX_PILL_WIDTH)
            .min(MINI_COMPOSER_MAX_PILL_WIDTH)
            .max(0.0);
        let card = ConstrainedBox::new(card).with_width(width).finish();
        let centered = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::Center)
            .with_child(card)
            .finish();
        self.root = Some(
            Padding::new(centered, EdgeInsets::new(0.0, 0.0, 0.0, self.bottom_gutter)).finish(),
        );
    }

    /// Wrap the input segment in the composer's card: radius 26, the `Surface`
    /// fill, no outline (owner feedback: the rich input's outer ring reads
    /// cleaner without a border), and a 6pt casing that holds the input
    /// segment. The card and its segment are flat surfaces separated by tone
    /// alone. There is no context band any more: the card is just the input,
    /// which is the owner's "un singur composer".
    ///
    /// The card sits in the surface's own gutter ([`COMPOSER_CARD_GUTTER`]) on
    /// every host, so the shell bar, the agent input and the thread input are
    /// the same object in the same place. The chat view may ask for a tighter
    /// bottom gutter ([`Self::with_bottom_gutter`]) so its input sits lower;
    /// the sides never change. When the host ships the instruction row, the
    /// bottom gutter moves into that row's padding, so the whole element has
    /// one height and the card itself never changes.
    fn into_card(&self, content: Box<dyn Element>, app: &AppContext) -> Box<dyn Element> {
        let card = Container::new(content)
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_corner_radius(COMPOSER_CARD_RADIUS)
            .with_padding(EdgeInsets::new(
                COMPOSER_CARD_INSET,
                COMPOSER_CARD_INSET,
                COMPOSER_CARD_INSET,
                COMPOSER_CARD_INSET,
            ))
            .finish();
        // The row under the card owns the bottom gutter when it is present, so
        // the card sits flush over it and the row is the element's last line.
        let bottom = if self.hints_enabled {
            0.0
        } else {
            self.bottom_gutter
        };
        Padding::new(
            card,
            EdgeInsets::new(COMPOSER_CARD_GUTTER, 0.0, COMPOSER_CARD_GUTTER, bottom),
        )
        .finish()
    }

    /// Wrap the input segment (and the instruction row under it) in the card's
    /// bottom-band shape instead of the floating card: the `Surface` fill runs
    /// the surface's full width, square on top, with the panel's radius
    /// ([`ChatComposer::with_bottom_band`]) on its bottom corners, and the inner
    /// input segment keeps its casing ([`COMPOSER_CARD_INSET`]) on the sides and
    /// its rounded shape. The band's bottom casing is
    /// [`COMPOSER_BAND_BOTTOM_INSET`]: the folded gutter keeps the whole element
    /// the same height as the floating card plus its instruction row, so a
    /// terminal bar and an agent input stay identical and the shell pane's
    /// reserved bar height does not move.
    fn into_band(
        &self,
        content: Box<dyn Element>,
        app: &AppContext,
        panel_radius: f32,
    ) -> Box<dyn Element> {
        BandCard::new(content)
            .with_background(app.theme.color(ColorToken::Surface))
            .with_bottom_radius(panel_radius)
            .with_padding(EdgeInsets::new(
                COMPOSER_CARD_INSET,
                COMPOSER_CARD_INSET,
                COMPOSER_CARD_INSET,
                COMPOSER_BAND_BOTTOM_INSET,
            ))
            .finish()
    }
}

impl Default for ChatComposer {
    fn default() -> Self {
        Self::new()
    }
}

impl Element for ChatComposer {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // The card's width is known before the tree is built, so the controls
        // that must cap themselves to the row (the model chip's 360pt value) and
        // the card that clamps to this surface both see this pass's width. A
        // floating card sits in the surface gutter; the bottom band runs the
        // whole surface, so it claims the constraint's full width.
        let card_width = if constraint.max.x.is_finite() {
            let gutter = if self.band_bottom_radius.is_some() {
                0.0
            } else {
                COMPOSER_CARD_GUTTER
            };
            (constraint.max.x - gutter * 2.0).max(0.0)
        } else {
            f32::INFINITY
        };
        self.layout_width = Some(card_width);
        self.rebuild(app);
        // DSH sizes its card against `min(..., 100vw - 24px)`: publish the
        // composer card's width less the two 12pt viewport insets.
        let size = self.root.as_mut().unwrap().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.root.as_mut().unwrap().paint(origin, ctx, app);
        // The card draws no focus ring: the owner asked for no blue border or
        // margin around the rich input, so the caret is the only focus signal.
        // The card is borderless too (owner: cleaner flat look), so it paints
        // nothing around itself whether it is focused or not;
        // `the_card_draws_no_focus_ring_when_focused` pins the removal.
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
        ctx: &mut crate::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        // A disabled input is not a typing surface: the approval card that is
        // waiting owns both the keys and the presses, so nothing here is
        // allowed to take focus, open a menu or submit a draft.
        if self.disabled {
            return false;
        }
        // The context ring is a press target of its own: route it before the
        // editor sees the event, so clicking the ring or its open panel does
        // not blur the composer and collapse it before the popover opens.
        if self.context_usage.is_some() {
            let hit = Rc::clone(&self.context_hit);
            match event {
                DispatchedEvent::MouseDown { position, button } => {
                    if hit.borrow().trigger_contains(*position) {
                        // Toggle on the press, not the release: the composer is
                        // rebuilt every frame, so a press state kept on the
                        // element would vanish before MouseUp arrives. The hit
                        // rectangle already includes the ring's 6 pt pad.
                        if *button == crate::event::BUTTON_PRIMARY {
                            let now_open = !*self.context_menu_open.borrow();
                            *self.context_menu_open.borrow_mut() = now_open;
                            return true;
                        }
                        return false;
                    }
                    if hit.borrow().panel_contains(*position) {
                        return true;
                    }
                }
                DispatchedEvent::MouseUp { position, button } => {
                    if hit.borrow().trigger_contains(*position) {
                        // The press already toggled; consume its release so it
                        // never reaches the editor underneath.
                        return *button == crate::event::BUTTON_PRIMARY;
                    }
                    if hit.borrow().panel_contains(*position) {
                        return true;
                    }
                }
                DispatchedEvent::MouseMove { position } if hit.borrow().panel_contains(*position) => {
                    return true;
                }
                _ => {}
            }
        }
        if self.handle_photo_key(event) {
            return true;
        }
        if self.handle_send_to_cloud_key(event) {
            return true;
        }
        if self.handle_approval_mode_key(event) {
            return true;
        }
        if self.handle_proposal_key(event) {
            return true;
        }
        // The attach card owns the keys that take a row from it while it is
        // up, before the editor can use them for the draft.
        if self.handle_attach_menu_key(event) {
            return true;
        }
        // The model popover sits in the footer, after the editor in the event
        // tree. It takes its keys here, before the editor can read Enter as a
        // newline, exactly like the old model band.
        if let Some(tray) = self.model_tray.as_ref() {
            if tray.handle_key(event) {
                return true;
            }
        }
        if self.handle_model_key(event) {
            return true;
        }
        // While the menu is up it owns the keys that pick from it: the editor
        // keeps every other key, because what it types is the menu's query.
        if self.handle_slash_key(event) {
            return true;
        }
        let handled = self
            .root
            .as_mut()
            .map(|root| root.dispatch_event(event, ctx, app))
            .unwrap_or(false);
        if handled {
            return true;
        }
        // A press anywhere in the rich input that no child consumed (the card's
        // gutters, the pill rows, the empty tail of the column) is still a press
        // on the input: focus the editor so the surface becomes writable and the
        // beam shows. Children that do consume the press — the pills, the menus,
        // the editor itself — keep their own behaviour.
        if let DispatchedEvent::MouseDown { position, .. } = event {
            if !self.focused {
                if let Some(bounds) = self.bounds() {
                    if bounds.contains(PointF::new(position.x, position.y)) {
                        if let Some(cb) = self.on_focus_change.as_ref() {
                            (cb.borrow_mut())(true);
                        }
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// A context row whose open popover must paint above the composer's input
/// segment. It lays out and dispatches in place; while any tray is open it is
/// queued on [`AppContext::hover_chips`] (the frame's last layer) instead of
/// painting in child order.
struct DeferredContextRow {
    inner: Rc<RefCell<Box<dyn Element>>>,
    open: Vec<Rc<RefCell<bool>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl DeferredContextRow {
    fn new(inner: Box<dyn Element>, open: Vec<Rc<RefCell<bool>>>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(inner)),
            open,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn is_open(&self) -> bool {
        self.open.iter().any(|flag| *flag.borrow())
    }
}

impl Element for DeferredContextRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if self.is_open() {
            app.hover_chips
                .borrow_mut()
                .push_shared(origin, Rc::clone(&self.inner));
        } else {
            self.inner.borrow_mut().paint(origin, ctx, app);
        }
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
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
    }
}
