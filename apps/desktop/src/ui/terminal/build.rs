//! Building the pane's tree: the header, the sections, the bar and the cards.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use goble_terminal::blocks::BlockView;
use goble_terminal::SearchMatch;
use goble_ui::elements::terminal_block::terminal_filter_bar;
use goble_ui::elements::{
    AppContext, Axis, Container, CrossAxisAlignment, Divider, EdgeInsets, Element, Empty, Expanded,
    Fill, Flex, MainAxisAlignment, MainAxisSize, OverlayPanelState, PopupMenu, PopupMenuItem,
    Scrollable, SearchInput, SizeConstraint, Stack, TerminalBlockCursor, TerminalBlockPlumbing,
    TerminalCursorShape, TerminalFilter, TerminalTextSelection, TerminalTextStyle, Text,
    TopbarButton,
};
use goble_ui::geometry::Vector2F;
use goble_ui::theme::{ColorToken, FontFamily, SpacingToken};

use crate::terminal::{Cell, ContextMenu, FindBar, Selection, TerminalMode, TerminalRegistry};
use crate::ui::chat;

use super::blocks::{section_data, styled_section_data};
use super::cards::{build_card, card_infos, CardInfo, CardProbe};
use super::surface::{cell_width, row_pitch, CellSpan, GridSurface};
use super::TerminalView;
use super::{FONT_SIZE, LINE_HEIGHT};

/// Build the terminal pane content for `pane_id`.
///
/// The pane draws one of two surfaces, both shared with the chat workspace:
///
/// * While this pane is in agent mode — Cmd+Enter's switch is on — it draws the
///   very agent view a chat pane draws — [`chat::build_agent_chat`], the same
///   function the `PaneKind::Chat` leaf mounts — with Escape wired back to the
///   shell. There is no terminal-only agent view.
/// * Otherwise it draws the shell: the commands it ran as sections (the block
///   view — one section per command, headed by its directory and duration), with
///   the shared rich input bar pinned to the bottom of the pane. The bar is the
///   chat surface's own composer element (`chat::build_terminal_composer`), wired
///   to this pane's own session.
///
/// A full-screen program owns its own screen, so the alternate screen — and a
/// shell whose integration has not delimited a block yet — keeps the cell grid
/// instead of the sections.
///
/// Cmd+Enter opens this pane's harness and Esc (at the agent view) returns it
/// to the plain pty, so the pane keeps its own switch. The surface drawn here is
/// the pane's own decision, [`PaneControls::surface`] — the same reading
/// `UiState::pane_view` hands every caller — so the pane that paints and the
/// caller that routes a chord can never name different surfaces: a pane that is
/// not in agent mode is a shell, whatever conversation its block list happens to
/// be filtered to (a conversation card left in the terminal is clickable to
/// reopen that conversation's agent view, which switches the mode on with it).
pub fn build_terminal(
    app: &AppContext,
    state: &crate::ui::UiSnapshot,
    actions: &crate::ui::UiActions,
    pane_id: u64,
    cwd: String,
    active: bool,
) -> Box<dyn Element> {
    // Which surface this pane draws is the pane's own decision — the same one
    // every reader of `pane_view` is handed — so the pane that paints and the
    // caller that routes a chord can never name different surfaces. Out of
    // agent mode the pane is a terminal running the user's shell, whatever
    // conversation its block list happens to be filtered to.
    let agent_mode = state
        .pane_controls
        .get(&pane_id)
        .is_some_and(|controls| matches!(controls.surface(), BlockView::Agent { .. }));

    // The open harness is the shared agent view. Esc is its way back to the
    // shell: the harness closes and the bar's editor is left unfocused, so the
    // grid takes the keys.
    if agent_mode {
        let on_harness_mode = actions.on_set_pane_harness_mode.clone();
        let on_composer_focus = actions.on_composer_focus_change.clone();
        let leave: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
            (on_harness_mode.borrow_mut())(pane_id, false);
            (on_composer_focus.borrow_mut())(false);
        }));
        return chat::build_agent_chat(app, state, actions, pane_id, active, true, Some(leave));
    }

    // Out of agent mode the pane is exactly its shell, and the block list it
    // draws is the shell's own history: the `view` filter belongs to the agent
    // view, so a shell pane never inherits one.
    let view = BlockView::Terminal;

    // The shell view wears the pane's one topbar, the same bar the harness's
    // agent view draws — without the `esc`, which is only the way back *from*
    // the harness. A shell names the directory it runs in, centred.
    let header = chat::build_agent_header(
        app,
        state,
        actions,
        pane_id,
        None,
        // A shell names the CLI agent running in it, never the conversation the
        // pane happens to hold: out of agent mode this pane is the shell.
        None,
        Some(chat::PaneHeading::Path(cwd.clone())),
        // A shell pane is already the terminal; it has no dock of its own.
        false,
    );
    // Whether the pane's whole-output filter bar holds the caret (see the input
    // rule below).
    let filter_typing = state
        .terminal_global_filters
        .get(&pane_id)
        .is_some_and(|filter| *filter.focused.borrow());
    // The rich input is this pane's only typing surface: it holds the keyboard
    // whenever the pane is active and the screen still belongs to the shell. A
    // full-screen program (a TUI agent, or anything in the alternate screen)
    // takes the keys themselves, which is the native-first rule the pane
    // already follows for a claimed TUI agent.
    //
    // While the pane's filter bar is up and holding the caret, that field is the
    // typing surface instead: the composer is built unfocused, so exactly one
    // surface draws a caret, and the keys are routed into the tree, where the
    // bar sits ahead of the composer.
    let owner = state.terminal.borrow();
    let copy_or_find = owner
        .pane_ui(pane_id)
        .is_some_and(|ui| ui.copy.active || ui.find.open);
    // A program that owns the screen — a TUI agent (codex, claude, pi, grok,
    // hermes, ...) or any full-screen program in the alternate screen — draws
    // its own screen and keeps the keys. A recognised CLI agent still gets the
    // pane's rich input under its screen, the way warp-new's rich input sits
    // under a CLI agent: the bar is the agent's prompt line, and the line it
    // submits goes to the agent's own stdin. Any other full-screen program
    // keeps the whole pane, bar included.
    let owns_screen = owner.program_owns_screen(pane_id);
    // The bar is the prompt line of a CLI agent only while that agent owns the
    // screen. The pane's mode is sticky, so a harness that exited leaves the
    // mode behind and must not keep a bar that would write into a shell prompt.
    let agent = owns_screen
        .then(|| owner.pane_harness(pane_id))
        .flatten()
        .filter(|spec| spec.tui);
    // The agent owns the keys while its screen is up, so the bar stays
    // unfocused until the user clicks into it (`composer_focused`). At a plain
    // shell the bar is the only typing surface and holds the keys.
    let bar_focused = active
        && !filter_typing
        && !copy_or_find
        && (!owns_screen || (agent.is_some() && state.composer_focused));
    drop(owner);
    // A command the harness suspended on closes the shell's output, the way the
    // same card closes the agent transcript. The bar's own keys decide it, so
    // the shell shows what those keys will act on. A full-screen program owns
    // the pane's screen, so it has no output of ours to close.
    let approval = (!owns_screen)
        .then(|| chat::build_pending_approval(app, state, actions, pane_id))
        .flatten()
        .map(|approval| (approval.element, approval.height));
    // While the card waits it is the pane's only typing surface: the shell bar
    // is not drawn, so there is no rich input under the decision. It comes back
    // with the pane's draft once the command is approved or rejected.
    let bar_focused = bar_focused && approval.is_none();
    // What the bar's line asks for, by surface: a plain shell's rich input
    // runs a command in the pane's own PTY ("Run any command"), while a CLI
    // harness owns the line as its prompt ("Message <agent>…").
    let bar_placeholder = match agent {
        Some(spec) => format!("Message {}…", spec.name),
        None => goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER.to_string(),
    };
    let mut composer_overlay = None;
    let bar = if approval.is_none() && (!owns_screen || agent.is_some()) {
        let (bar, overlay) = chat::build_terminal_composer(
            state,
            actions,
            pane_id,
            bar_focused,
            agent,
            bar_placeholder,
        );
        composer_overlay = Some(overlay);
        Some(bar)
    } else {
        None
    };
    // Why the pane's last Cmd+Enter was refused, if it was. The reason is only
    // good while the state that produced it holds, so it is read while the
    // pane's shell is still running the command that refused the switch: a
    // reason is never drawn over a shell that is back at a prompt.
    let refusal = if state.terminal.borrow().running_a_command(pane_id) {
        state
            .pane_controls
            .get(&pane_id)
            .and_then(|controls| controls.harness_refusal.clone())
    } else {
        None
    };
    let shell = TerminalView::new(
        state.terminal.clone(),
        pane_id,
        cwd,
        active,
        view,
        bar_focused,
        bar,
        actions.on_pane_activate.clone(),
        actions.on_terminal_command.clone(),
        actions.on_set_pane_harness_mode.clone(),
        actions.on_open_agent_view.clone(),
        actions.on_shell_line.clone(),
        actions.on_copy_terminal.clone(),
    )
    .with_harness_refusal(refusal)
    .with_conversation_info(card_infos(state))
    .with_composer_overlay(composer_overlay)
    .with_approval(approval)
    // The pane's history scrolls on the app's own per-pane state, and each
    // section draws through the same block plumbing the transcript uses, so a
    // filter tray opened on a block survives the per-frame rebuild wherever the
    // block is shown.
    .with_scroll(
        state
            .pane_terminal_scroll
            .get(&pane_id)
            .cloned()
            .unwrap_or_else(|| Rc::new(RefCell::new(goble_ui::ScrollState::following()))),
    )
    .with_block_plumbing(TerminalBlockPlumbing::new(
        state.terminal_filters.clone(),
        state.terminal_global_filters.get(&pane_id).cloned(),
        Some(actions.on_copy_terminal.clone()),
    ))
    .finish();
    // The pane's topbar floats on its own layer above the shell, so the tray
    // the dots open hangs over the output instead of being painted over by it.
    // The column below reserves the bar's height, so the shell starts under it.
    let content = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(
            Empty::new()
                .with_size(Vector2F::new(0.0, super::super::shell::TOPBAR_HEIGHT))
                .finish(),
        )
        .with_child(Expanded::new(shell).finish())
        .finish();
    Stack::new()
        .with_children(vec![content])
        .with_overlay(header, Vector2F::zero())
        .finish()
}

/// How many lines the pane's whole-output filter keeps, and how many lines the
/// pane's blocks carry — what its bar counts. A conversation card draws no
/// lines, so it contributes nothing.
fn filter_line_counts(
    blocks: &[crate::emulator::VisibleBlock],
    filter: &TerminalFilter,
) -> (usize, usize) {
    let mut matched = 0;
    let mut total = 0;
    for block in blocks {
        let Some(data) = section_data(block) else {
            continue;
        };
        total += data.lines.len();
        matched += data
            .lines
            .iter()
            .filter(|line| filter.matches(line.kind, &line.text))
            .count();
    }
    (matched, total)
}

/// The pane's whole-output filter bar's field, named the way the transcript's
/// filter row names it.
const TERMINAL_FILTER_PLACEHOLDER: &str = "Filter terminal output";

/// The find bar over a terminal pane: a query field, a regex toggle and the
/// current/total count or the error that stopped the search.
fn find_bar(
    find: &FindBar,
    app: &AppContext,
    terminal: Rc<RefCell<TerminalRegistry>>,
    pane_id: u64,
) -> Box<dyn Element> {
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let muted = ColorToken::Muted;

    let change_terminal = Rc::clone(&terminal);
    let focus_terminal = Rc::clone(&terminal);
    let field = SearchInput::new()
        .with_value(find.query.clone())
        .with_placeholder("Find in terminal")
        .with_focused(find.focused)
        .with_compact(true)
        .with_on_change(move |value| {
            change_terminal.borrow_mut().set_find_query(pane_id, value);
        })
        .with_on_focus_change(move |focused| {
            focus_terminal
                .borrow_mut()
                .set_find_focused(pane_id, focused);
        })
        .finish();

    let toggle_terminal = Rc::clone(&terminal);
    let regex_color = if find.regex {
        ColorToken::Accent
    } else {
        muted
    };
    let regex = TopbarButton::new(
        Text::new(".*")
            .with_font_size(11.0)
            .with_font_family(FontFamily::Mono)
            .with_theme_color(regex_color, app)
            .finish(),
    )
    .with_size(24.0)
    .with_active(find.regex)
    .with_on_click(move || {
        toggle_terminal.borrow_mut().toggle_find_regex(pane_id);
    })
    .finish();

    let (label, color) = match find.error.as_deref() {
        Some(error) => (error.to_string(), ColorToken::Error),
        None => (find.count_label(), muted),
    };
    let count = Text::new(label)
        .with_theme_color(color, app)
        .with_font_size(11.0)
        .with_max_lines(1)
        .finish();

    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(sm)
        .with_child(Expanded::new(field).finish())
        .with_child(regex)
        .with_child(count)
        .finish();
    Container::new(row)
        .with_padding(EdgeInsets::uniform(sm))
        .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
        .with_corner_radius(6.0)
        .finish()
}

/// The visible part of each search match, and the index in that list that is
/// the find bar's current match.
fn search_ranges(
    matches: &[SearchMatch],
    current: Option<usize>,
    history: usize,
    display_offset: usize,
    screen_rows: usize,
    columns: usize,
) -> (Vec<CellSpan>, Option<usize>) {
    if columns == 0 {
        return (Vec::new(), None);
    }
    let top = history.saturating_sub(display_offset);
    let mut ranges = Vec::new();
    let mut active = None;
    for (index, found) in matches.iter().enumerate() {
        let Some(row) = found.line.checked_sub(top) else {
            continue;
        };
        if row >= screen_rows {
            continue;
        }
        let from = found.col.min(columns - 1);
        let to = found
            .col
            .saturating_add(found.len)
            .saturating_sub(1)
            .min(columns - 1);
        if from > to {
            continue;
        }
        if Some(index) == current {
            active = Some(ranges.len());
        }
        ranges.push(CellSpan::new((row, from), (row, to)));
    }
    (ranges, active)
}

/// The visible part of a mouse selection, one range per row.
fn selection_ranges(
    selection: Selection,
    history: usize,
    display_offset: usize,
    screen_rows: usize,
    columns: usize,
) -> Vec<CellSpan> {
    if columns == 0 {
        return Vec::new();
    }
    let (start, end) = selection.ordered();
    let top = history.saturating_sub(display_offset);
    let mut ranges = Vec::new();
    for row in 0..screen_rows {
        let line = top.saturating_add(row);
        if line < start.line {
            continue;
        }
        if line > end.line {
            break;
        }
        let from = if line == start.line {
            start.column.min(columns - 1)
        } else {
            0
        };
        let to = if line == end.line {
            end.column.min(columns - 1)
        } else {
            columns - 1
        };
        if from <= to {
            ranges.push(CellSpan::new((row, from), (row, to)));
        }
    }
    ranges
}

/// The part of a block-text selection that falls on one block, in the block's
/// own line and character coordinates. `base` is the block's first line in the
/// pane's flattened block text.
fn block_text_selection(
    selection: Selection,
    base: usize,
    line_count: usize,
) -> Option<TerminalTextSelection> {
    if line_count == 0 {
        return None;
    }
    let (start, end) = selection.ordered();
    let last = base + line_count - 1;
    if end.line < base || start.line > last {
        return None;
    }
    let start_line = start.line.max(base);
    let end_line = end.line.min(last);
    let start_column = if start.line < base { 0 } else { start.column };
    let end_column = if end.line > last {
        usize::MAX
    } else {
        end.column
    };
    Some(TerminalTextSelection::new(
        (start_line - base, start_column),
        (end_line - base, end_column),
    ))
}

/// The visible row and column of an absolute content cell.
fn visible_cell(cell: Cell, history: usize, display_offset: usize) -> Option<(usize, usize)> {
    let top = history.saturating_sub(display_offset);
    let row = cell.line.checked_sub(top)?;
    Some((row, cell.column))
}

impl TerminalView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        terminal: Rc<RefCell<TerminalRegistry>>,
        pane_id: u64,
        cwd: String,
        active: bool,
        view: BlockView,
        composer_focused: bool,
        bar: Option<Box<dyn Element>>,
        on_activate: Rc<RefCell<dyn FnMut(u64)>>,
        on_route: Rc<RefCell<dyn FnMut(u64, String)>>,
        on_harness_mode: Rc<RefCell<dyn FnMut(u64, bool)>>,
        on_open_agent_view: Rc<RefCell<dyn FnMut(u64, String)>>,
        on_shell_submit: Rc<RefCell<dyn FnMut(u64, String)>>,
        on_copy: Rc<RefCell<dyn FnMut(String)>>,
    ) -> Self {
        Self {
            terminal,
            pane_id,
            cwd,
            active,
            view,
            bar,
            composer_overlay: None,
            approval: None,
            approval_pending: false,
            harness_refusal: None,
            composer_focused,
            grid_only: false,
            on_activate,
            on_route,
            on_harness_mode,
            on_open_agent_view,
            on_shell_submit,
            on_copy,
            geometry: Rc::new(RefCell::new(None)),
            cards: Rc::new(RefCell::new(Vec::new())),
            conversation_info: HashMap::new(),
            block_geometry: Rc::new(RefCell::new(Vec::new())),
            scroll: Rc::new(RefCell::new(goble_ui::ScrollState::following())),
            plumbing: TerminalBlockPlumbing::new(Rc::new(RefCell::new(HashMap::new())), None, None)
                .with_text_style(TerminalTextStyle::new(FONT_SIZE, LINE_HEIGHT)),
            pressed: None,
            last_cell: None,
            press_position: None,
            pointer: None,
            root: None,
            size: None,
            origin: None,
        }
    }

    /// Draw only the live cell grid: the bottom dock and the side panel's
    /// Terminal tab are a full-screen terminal, not a command-block history.
    pub(super) fn with_grid_only(mut self, grid_only: bool) -> Self {
        self.grid_only = grid_only;
        self
    }

    /// Share the floating panels the bar's menus painted, so the pane routes a
    /// pointer or wheel over one of them before the block view behind it.
    pub(super) fn with_composer_overlay(
        mut self,
        overlay: Option<Rc<RefCell<OverlayPanelState>>>,
    ) -> Self {
        self.composer_overlay = overlay;
        self
    }

    /// Attach the app-owned scroll state of the pane's command sections.
    pub(super) fn with_scroll(mut self, scroll: Rc<RefCell<goble_ui::ScrollState>>) -> Self {
        self.scroll = scroll;
        self
    }

    /// Attach what the app's conversation list knows about the conversations
    /// this pane draws cards for.
    pub(super) fn with_conversation_info(mut self, info: HashMap<String, CardInfo>) -> Self {
        self.conversation_info = info;
        self
    }

    /// Attach how this pane draws a terminal block: the app-owned per-block
    /// filter map, the pane's whole-history filter and the copy handler.
    ///
    /// The blocks draw at the pane's own cell pitch. The pty sets its column
    /// count from this pane's [`FONT_SIZE`] cell, so a captured row of
    /// `columns` cells only fits the pane when the block draws at that same
    /// size; at the transcript's larger body font the last word of every full
    /// row wraps onto a second line.
    pub(super) fn with_block_plumbing(mut self, plumbing: TerminalBlockPlumbing) -> Self {
        self.plumbing = plumbing.with_text_style(TerminalTextStyle::new(FONT_SIZE, LINE_HEIGHT));
        self
    }

    /// Attach the approval card for a command this pane's harness is suspended
    /// on, so the shell view keeps the decision at the end of its output.
    pub(super) fn with_approval(mut self, approval: Option<(Box<dyn Element>, f32)>) -> Self {
        self.approval_pending = approval.is_some();
        self.approval = approval;
        self
    }

    /// Attach the reason the pane's last Cmd+Enter was refused, so the pane —
    /// which stayed on its shell — draws it there.
    pub(super) fn with_harness_refusal(mut self, reason: Option<String>) -> Self {
        self.harness_refusal = reason;
        self
    }

    /// Ensure the session exists, tell it the grid size, and (re)build the
    /// subtree for this frame.
    pub(super) fn rebuild(&mut self, app: &AppContext, constraint: SizeConstraint) {
        // The terminal palette: the app's own text, background and caret
        // colours over the standard sixteen, so a shell in a pane matches the
        // window it is in.
        let palette = app.theme.terminal_palette();
        let sm = app.theme.spacing_px(SpacingToken::Sm);
        let md = app.theme.spacing_px(SpacingToken::Md);
        let lg = app.theme.spacing_px(SpacingToken::Lg);
        let row_pitch = row_pitch();

        // One badge line per active surface, plus the shared input bar pinned to
        // the bottom. The grid takes what is left.
        let badge_lines = if matches!(
            self.terminal.borrow().mode(self.pane_id),
            TerminalMode::Agent(_)
        ) {
            1
        } else {
            0
        };
        // The find bar is one compact field row; it takes its height from the
        // grid while it is up.
        let find_open = self.terminal.borrow().find_open(self.pane_id);
        let find_chrome = if find_open { row_pitch + sm * 2.0 } else { 0.0 };
        // The bar's own minimum, the figures `ChatComposer` lays out: the
        // context band, the input segment (one line of editor, the footer row,
        // the instruction strip the shell bar carries) and the card's own
        // inset and gutter. The element owns that number, so the reserve moves
        // when the card does and the pty is always told the size the user sees.
        // A program that owns the screen has no bar, so the grid keeps its room.
        let bar_height = if self.bar.is_some() {
            goble_ui::elements::chat_composer::COMPOSER_BAR_RESERVED_HEIGHT
        } else {
            0.0
        };
        // The approval card is output, not chrome over it, but the pty is told
        // the rows it can actually paint: a suspended turn's card takes its
        // room from the grid the same way the bar does.
        let approval_height = self.approval.as_ref().map_or(0.0, |(_, height)| *height);
        let chrome = badge_lines as f32 * row_pitch + bar_height + find_chrome + approval_height;
        let rows = (((constraint.max.y - lg * 2.0 - chrome) / row_pitch).floor() as usize).max(1);
        let cols = ((constraint.max.x - lg * 2.0) / cell_width())
            .floor()
            .max(1.0) as usize;

        let mut reg = self.terminal.borrow_mut();
        // A program that owns the pane — an alternate-screen TUI or an inline
        // one like `agy` that the shell reported as its running command — draws
        // its own screen. The pane paints that screen, not the command blocks:
        // a TUI's frames are cursor-addressed redraws, and reading them as one
        // output block piles every frame up as text.
        let program_owns_screen = reg.program_owns_screen(self.pane_id);
        let mut screen = crate::terminal::TerminalViewState::empty();
        if let Some(session) = reg.sessions.get_mut(&self.pane_id) {
            session.set_palette(palette);
            session.set_size(
                rows.min(u16::MAX as usize) as u16,
                cols.min(u16::MAX as usize) as u16,
                cell_width().round() as u16,
                row_pitch.round() as u16,
            );
            // Answers to the program's questions are written from this thread,
            // so the pump runs every frame, painted or not.
            session.pump();
        }
        // A find bar's matches are recomputed when its query or the screen has
        // changed, before the viewport is cloned so an auto-scroll to the
        // current match is the frame that is painted.
        reg.refresh_find(self.pane_id);
        if let Some(session) = reg.sessions.get_mut(&self.pane_id) {
            screen = session.view();
        }
        let pane_ui = reg.pane_ui(self.pane_id).cloned().unwrap_or_default();
        drop(reg);

        // The bottom dock and the side panel's Terminal tab are one live
        // terminal surface: the alacritty viewport, painted by our own grid
        // renderer, with none of the pane's block history, cards or composer.
        // The chrome around it (dock header, tab strip) belongs to goble-ui;
        // the content does not.
        if self.grid_only {
            self.cards.borrow_mut().clear();
            self.block_geometry.borrow_mut().clear();
            let columns = screen.frame.columns;
            let selection = pane_ui
                .copy
                .selection()
                .or(pane_ui.selection)
                .map(|selection| {
                    selection_ranges(
                        selection,
                        screen.frame.history_size,
                        screen.frame.display_offset,
                        screen.frame.rows.len(),
                        columns,
                    )
                })
                .unwrap_or_default();
            let (highlights, active_highlight) = search_ranges(
                &pane_ui.find.matches,
                pane_ui.find.current,
                screen.frame.history_size,
                screen.frame.display_offset,
                screen.frame.rows.len(),
                columns,
            );
            let copy_cursor = pane_ui
                .copy
                .active
                .then(|| {
                    visible_cell(
                        pane_ui.copy.cursor,
                        screen.frame.history_size,
                        screen.frame.display_offset,
                    )
                })
                .flatten()
                .filter(|(row, _)| *row < screen.frame.rows.len());
            let surface = GridSurface::new(screen.frame)
                .with_palette(palette)
                .with_font_size(FONT_SIZE)
                .with_line_height(LINE_HEIGHT)
                // A dock terminal is a live screen, not history above a
                // composer: its rows start at the top where the program put
                // them, and its cursor says where typing goes while the pane
                // is active.
                .with_bottom_anchor(false)
                .with_cursor_visible(self.active && !pane_ui.copy.active && !pane_ui.find.open)
                .with_selection(selection)
                .with_selection_color(app.theme.color(ColorToken::Selection))
                .with_highlights(highlights, active_highlight)
                .with_copy_cursor(copy_cursor)
                .with_images(screen.images)
                .with_image_namespace(format!("pane-{}", self.pane_id))
                .with_cell_pixels(cell_width().round(), row_pitch.round())
                .with_geometry(Rc::clone(&self.geometry))
                .finish();
            let content = Container::new(surface)
                .with_padding(EdgeInsets::uniform(lg))
                .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
                .finish();
            self.root = Some(self.with_context_menu(content, pane_ui.context_menu.as_ref()));
            return;
        }

        // What the pane paints as its body: the program's live screen while it
        // owns the pane, and the command blocks otherwise.
        let live_screen = screen.alt_screen || program_owns_screen;

        // The block list, filtered by this pane's view, is what the agent view
        // draws and what its conversation cards name. The cards are reset here
        // and recorded again as they paint.
        let blocks = self
            .terminal
            .borrow()
            .visible_blocks(self.pane_id, &self.view);
        // The cells behind those blocks. A block's `output` is plain text — a
        // copy and a tool result read it — so a drawn section takes its colours
        // and attributes from the block's own screen.
        let block_cells = self
            .terminal
            .borrow()
            .block_output_lines(self.pane_id, &self.view);
        // The cursor of every block still running, so a command's own caret is
        // drawn where the command put it instead of only in a full-screen grid.
        let block_cursors = self
            .terminal
            .borrow()
            .block_output_cursors(self.pane_id, &self.view);
        self.cards.borrow_mut().clear();
        self.block_geometry.borrow_mut().clear();

        // Every row of shell output keeps the pane's inset. The conversation
        // card and the refusal band are surfaces of their own, so they run the
        // pane's whole width and hold their padding internally.
        let inset = |element: Box<dyn Element>| -> Box<dyn Element> {
            Container::new(element)
                .with_padding(EdgeInsets::new(lg, 0.0, lg, 0.0))
                .finish()
        };

        let mut column = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch);

        // The scrollback find bar (Cmd+F): the query, its regex toggle and the
        // current/total match count, scoped to this pane.
        if pane_ui.find.open {
            column = column.with_child(inset(find_bar(
                &pane_ui.find,
                app,
                Rc::clone(&self.terminal),
                self.pane_id,
            )));
        }

        // The pane's whole-output filter (Cmd+Alt+F): one bar over every block the
        // pane draws, counting what its query keeps among them. It is the same
        // surface a block's own filter bar is, so the query is typed and edited
        // the same way in both. A full-screen program owns its screen, so it has
        // no blocks to filter.
        if !live_screen {
            if let Some(filter) = self.plumbing.global_filter().filter(|f| f.is_open()) {
                let (matched, total) = filter_line_counts(&blocks, &filter);
                column = column.with_child(inset(terminal_filter_bar(
                    &filter,
                    TERMINAL_FILTER_PLACEHOLDER,
                    matched,
                    total,
                    app,
                )));
            }
        }

        // No badge sits above a program's screen: a TUI owns the whole pane it
        // paints into, and the bar already names the harness that is running.

        // The shell's own view is the block list: one section per command, with
        // the directory it ran in and how long it took on the section's top line
        // (warp-new's block view), and a card where a conversation happened and
        // the agent answered in it. The sections are drawn inside one following
        // viewport, so the newest command sits on the rich input and the history
        // scrolls above it.
        //
        // A program that owns the screen draws the live grid instead — a TUI
        // paints a layout, not a list of commands — and so does a shell whose
        // integration has not delimited a block yet.
        let mut list = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(sm);
        let mut listed = 0usize;
        if !live_screen {
            let block_geometry = Rc::clone(&self.block_geometry);
            let block_selection = pane_ui.block_selection;
            let mut line_base = 0usize;
            for block in &blocks {
                if let Some(card) = &block.card {
                    // A card stands for an exchange: a conversation the app's
                    // list has answered in, titled by its subject. One with no
                    // reply yet — or one the list does not know — draws
                    // nothing, not even its empty slot.
                    let Some(info) = self
                        .conversation_info
                        .get(&card.conversation_id)
                        .filter(|info| info.has_agent_reply)
                    else {
                        continue;
                    };
                    list = list.with_child(
                        CardProbe {
                            inner: build_card(card, Some(info)),
                            cards: Rc::clone(&self.cards),
                            conversation_id: card.conversation_id.clone(),
                            size: None,
                            origin: None,
                        }
                        .finish(),
                    );
                    listed += 1;
                    continue;
                }
                let cells = block_cells.get(&block.id);
                if let Some(data) = cells
                    .map(|cells| styled_section_data(block, cells, palette))
                    .unwrap_or_else(|| section_data(block))
                {
                    let selection = block_selection.and_then(|selection| {
                        block_text_selection(selection, line_base, data.lines.len())
                    });
                    // The section draws its command line first, so the block's
                    // own output rows sit one line below the screen's row 0.
                    let cursor = block_cursors
                        .get(&block.id)
                        .map(|cursor| TerminalBlockCursor {
                            line: cursor.line + 1,
                            column: cursor.column,
                            shape: match cursor.shape {
                                goble_terminal::CursorShape::Block => TerminalCursorShape::Block,
                                goble_terminal::CursorShape::HollowBlock => {
                                    TerminalCursorShape::HollowBlock
                                }
                                goble_terminal::CursorShape::Beam => TerminalCursorShape::Beam,
                                goble_terminal::CursorShape::Underline => {
                                    TerminalCursorShape::Underline
                                }
                                goble_terminal::CursorShape::Hidden => TerminalCursorShape::Beam,
                            },
                        });
                    list = list.with_child(inset(self.plumbing.element_with_selection_and_cursor(
                        &data,
                        selection,
                        cursor,
                        line_base,
                        Rc::clone(&block_geometry),
                    )));
                    line_base += data.lines.len();
                    listed += 1;
                }
            }
        }

        // An open harness draws the shared agent surface instead of this list,
        // so the pane's own view here is the shell's history. A session that has
        // not drawn yet reads as a terminal only if we say where it is: the
        // pane shows the shell's directory and a prompt marker until the shell
        // itself paints over it.
        // Copy mode and the find bar are about cells: they take the grid even
        // when the shell's block sections would otherwise be the body, so the
        // visual selection, the matches and the copy cursor can be drawn and
        // mapped to the pointer. An image in the viewport takes the grid too:
        // block sections are text, so the live grid is the surface that can
        // paint the image on its cell.
        let show_grid =
            live_screen || pane_ui.copy.active || pane_ui.find.open || !screen.images.is_empty();
        let history = screen.scrollback;
        let display_offset = screen.display_offset;
        let screen_rows = screen.frame.rows.len();
        let columns = screen.frame.columns;
        let selection = pane_ui
            .copy
            .selection()
            .or(pane_ui.selection)
            .map(|selection| {
                selection_ranges(selection, history, display_offset, screen_rows, columns)
            })
            .unwrap_or_default();
        let (highlights, active_highlight) = search_ranges(
            &pane_ui.find.matches,
            pane_ui.find.current,
            history,
            display_offset,
            screen_rows,
            columns,
        );
        let copy_cursor = pane_ui
            .copy
            .active
            .then(|| visible_cell(pane_ui.copy.cursor, history, display_offset))
            .flatten()
            .filter(|(row, _)| *row < screen_rows);

        let body: Box<dyn Element> = if !show_grid && (listed > 0 || screen.bootstrapped) {
            // No grid means no cell under the pointer: a section is not a
            // terminal cell, so the program hears no pointer reports from here.
            *self.geometry.borrow_mut() = None;
            if listed == 0 {
                // A bootstrapped shell with no command yet has nothing to draw
                // above the input. The live screen is not that surface: its
                // prompt row belongs in each command block's header, so it is
                // never painted as the pane's body.
                Empty::new().finish()
            } else {
                Scrollable::new(list.finish(), Axis::Vertical)
                    .with_state(Rc::clone(&self.scroll))
                    // The shell's history grows upwards from the rich input below
                    // it (warp-new), so a history shorter than the pane ends on the
                    // input instead of floating at the top. A program that owns
                    // the screen painted its own layout; its rows stay where it
                    // put them.
                    .with_bottom_anchor(!live_screen)
                    .finish()
            }
        } else if show_grid || screen.has_content {
            // The grid is the only surface that can paint an image, so an
            // image-only viewport takes it even when every cell is blank.
            let probe = GridSurface::new(screen.frame)
                // The grid is this pane's output; the pane's input is the rich
                // input bar below it, and that bar owns the caret. A cursor
                // painted in the grid too would read as a second, competing
                // insertion point.
                .with_palette(palette)
                .with_font_size(FONT_SIZE)
                .with_line_height(LINE_HEIGHT)
                // The shell's history grows upwards from the rich input below
                // it (warp-new); a program that owns the screen painted its own
                // layout, so its rows stay where it put them.
                .with_bottom_anchor(!live_screen)
                // A program that owns the screen draws its own caret as the
                // pty's cursor — its position, its shape (`DECSCUSR`) and
                // whether it asked for one (`?25l`). That is the native cursor
                // of the terminal it believes it is running in, so a TUI's
                // editing point follows the program instead of the pane. Only
                // when the pane's own input owns the caret — a plain shell,
                // copy mode, the find bar — is the grid's cursor hidden.
                .with_cursor_visible(live_screen && !pane_ui.copy.active && !pane_ui.find.open)
                .with_selection(selection)
                .with_selection_color(app.theme.color(ColorToken::Selection))
                .with_highlights(highlights, active_highlight)
                .with_copy_cursor(copy_cursor)
                .with_images(screen.images)
                .with_image_namespace(format!("pane-{}", self.pane_id))
                .with_cell_pixels(cell_width().round(), row_pitch.round())
                .with_geometry(Rc::clone(&self.geometry))
                .finish();
            inset(probe)
        } else {
            *self.geometry.borrow_mut() = None;
            // The shell's directory hugs the bottom of the body, just above the
            // rich input, so an empty pane reads as a prompt line waiting for the
            // command the user is about to type rather than as output at the top.
            let hint = Text::new(format!("{}$", crate::state::display_path(&self.cwd)))
                .with_font_size(FONT_SIZE)
                .with_line_height(LINE_HEIGHT)
                .with_font_family(FontFamily::Mono)
                .with_theme_color(ColorToken::Muted, app)
                .finish();
            inset(
                Flex::column()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_main_axis_alignment(MainAxisAlignment::End)
                    .with_child(hint)
                    .finish(),
            )
        };
        column = column.with_child(Expanded::new(body).finish());

        // The reason the last Cmd+Enter was refused: the pane's shell is running
        // a command of its own, so the switch was refused rather than made with
        // a command half-run. It is a full-width band of one row over the shell
        // the pane stayed on — the same shape the agent view's own notice draws,
        // so a refusal reads as a refusal wherever the pane shows one.
        if let Some(reason) = self.harness_refusal.take() {
            column = column.with_child(
                Container::new(
                    Container::new(
                        // The row fills the pane's width so the band does: the
                        // background runs edge to edge, and only the text keeps
                        // its side padding.
                        Flex::row()
                            .with_main_axis_size(MainAxisSize::Max)
                            .with_child(
                                Text::new(reason)
                                    .with_theme_color(ColorToken::Error, app)
                                    .with_font_size(FONT_SIZE)
                                    .with_line_height(LINE_HEIGHT)
                                    .finish(),
                            )
                            .finish(),
                    )
                    .with_padding(EdgeInsets::new(md, md, md, md))
                    .finish(),
                )
                .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
                .finish(),
            );
        }

        // The shared rich input bar, pinned to the bottom of the pane under the
        // grid and the conversation cards. It is the chat surface's own composer
        // element, taken by this frame's build (the tree is rebuilt per frame).
        // A rule separates it from the shell's output, so the input reads as its
        // own surface rather than another line of the transcript.
        // The pane's output holds only its vertical padding here: each row of
        // shell output applies the side inset itself, so the conversation card
        // and the refusal band paint edge to edge. The rich input below runs
        // edge to edge too, so the input is the pane's width rather than an
        // inset card inside it.
        let body = Container::new(column.finish())
            .with_padding(EdgeInsets::new(0.0, lg, 0.0, 0.0))
            .finish();
        let mut outer = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(Expanded::new(body).finish());
        if let Some((approval, _)) = self.approval.take() {
            outer = outer.with_child(
                Container::new(approval)
                    .with_padding(EdgeInsets::new(0.0, lg, lg, lg))
                    .finish(),
            );
        }
        if let Some(bar) = self.bar.take() {
            outer = outer.with_child(Divider::horizontal().finish());
            outer = outer.with_child(bar);
        }

        let content = Container::new(outer.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
            .finish();
        self.root = Some(self.with_context_menu(content, pane_ui.context_menu.as_ref()));
    }
}

impl TerminalView {
    /// Put the pane's right-click menu over its content, hung at the point the
    /// pointer opened it. The menu is exactly Copy and Paste: Copy is disabled
    /// when nothing is selected, Paste when the clipboard snapshot the menu was
    /// opened with is empty. It registers under the window's one open-menu id,
    /// so an outside press or Escape closes it through the shared path.
    fn with_context_menu(
        &self,
        content: Box<dyn Element>,
        menu: Option<&ContextMenu>,
    ) -> Box<dyn Element> {
        let Some(menu) = menu else {
            return content;
        };
        let pane_id = self.pane_id;
        let copy_enabled = self.terminal.borrow().has_copy_selection(pane_id);
        let paste_text = menu.paste_text().map(str::to_string);

        let copy_terminal = Rc::clone(&self.terminal);
        let copy_handler = Rc::clone(&self.on_copy);
        let mut copy_item = PopupMenuItem::new("Copy").with_on_select(move || {
            let text = copy_terminal.borrow().copy_text(pane_id);
            copy_terminal.borrow_mut().close_context_menu(pane_id);
            if let Some(text) = text {
                (copy_handler.borrow_mut())(text);
            }
        });
        if !copy_enabled {
            copy_item = copy_item.disabled();
        }

        let paste_terminal = Rc::clone(&self.terminal);
        let paste = paste_text.clone().unwrap_or_default();
        let mut paste_item = PopupMenuItem::new("Paste").with_on_select(move || {
            paste_terminal
                .borrow_mut()
                .paste_into_shell(pane_id, &paste);
            paste_terminal.borrow_mut().close_context_menu(pane_id);
        });
        if paste_text.is_none() {
            paste_item = paste_item.disabled();
        }

        let close_terminal = Rc::clone(&self.terminal);
        let popup = PopupMenu::new(
            Empty::new().with_size(Vector2F::zero()).finish(),
            vec![copy_item, paste_item],
        )
        .with_open(Rc::new(RefCell::new(true)))
        .with_menu_id(super::TERMINAL_CONTEXT_MENU_ID)
        .with_on_close(move || {
            close_terminal.borrow_mut().close_context_menu(pane_id);
        })
        .with_panel_offset(Vector2F::new(0.0, -8.0))
        .finish();
        Stack::new()
            .with_children(vec![content])
            .with_overlay(popup, Vector2F::new(menu.anchor.0, menu.anchor.1))
            .finish()
    }
}

/// The body of an agent pane's bottom terminal dock: the same PTY-backed
/// [`TerminalView`] the shell pane draws, without the pane header or the rich
/// input bar. The dock's own header/resize chrome is built by the chat module;
/// this is only the live shell surface inside it.
pub fn build_terminal_dock(
    app: &AppContext,
    state: &crate::ui::UiSnapshot,
    actions: &crate::ui::UiActions,
    pane_id: u64,
    cwd: String,
    active: bool,
) -> Box<dyn Element> {
    let view = TerminalView::new(
        state.terminal.clone(),
        pane_id,
        cwd,
        active,
        BlockView::Terminal,
        false,
        None,
        actions.on_pane_activate.clone(),
        actions.on_terminal_command.clone(),
        actions.on_set_pane_harness_mode.clone(),
        actions.on_open_agent_view.clone(),
        actions.on_shell_line.clone(),
        actions.on_copy_terminal.clone(),
    )
    .with_conversation_info(card_infos(state))
    .with_scroll(
        state
            .pane_terminal_scroll
            .get(&pane_id)
            .cloned()
            .unwrap_or_else(|| Rc::new(RefCell::new(goble_ui::ScrollState::following()))),
    )
    .with_block_plumbing(TerminalBlockPlumbing::new(
        state.terminal_filters.clone(),
        state.terminal_global_filters.get(&pane_id).cloned(),
        Some(actions.on_copy_terminal.clone()),
    ))
    // The dock is a terminal, not the pane's block history: draw the live
    // alacritty viewport and nothing else. The side panel's Terminal tab calls
    // this same builder, so both surfaces are the one grid renderer.
    .with_grid_only(true)
    .finish();
    Container::new(view)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .finish()
}
