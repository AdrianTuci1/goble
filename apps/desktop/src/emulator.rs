//! The VT state behind a terminal pane.
//!
//! One [`Emulator`] owns the screen (grid, cursor, modes, scrollback) and the
//! two byte taps that observe what the VT parser throws away: the
//! shell-integration hook channel and the OSC numbers (`7` working directory,
//! `133` prompt markers). A byte read from the pty goes through both taps and
//! then into the parser, so only our own envelopes are lifted out and every
//! other byte reaches the screen untouched.
//!
//! There is no I/O here. The reader thread holds the lock while it feeds and
//! the UI thread takes it for the time it needs to clone the visible rows, so
//! neither ever waits on the other for long. Answers the screen asks for (a
//! colour report, the text-area size) are queued as bytes for the session to
//! write back to the pty.

use goble_terminal::blocks::BlockView;
use goble_terminal::{
    Block, BlockEvent, BlockId, BlockList, BlockOwner, BlockState, CursorState, GridFrame,
    HookEvent, HookTap, OscEvent, OscTap, Palette, Screen, ScreenConfig, ScreenEvent, ScreenLine,
    ScreenQuery, ScreenSize, SearchError, SearchMatch, SearchOptions, TermMode,
};
use std::cell::Cell;
use std::time::Duration;

/// Lines of scrollback a pane keeps above the viewport.
const SCROLLBACK: usize = 10_000;

/// The card a conversation leaves behind in the terminal: the block that marks
/// where the conversation happened, named so a click can reopen its agent view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentViewCard {
    pub conversation_id: String,
    pub label: String,
}

/// One block as a view shows it: the command, who ran it and what it printed.
/// The owner is what puts an agent's command in its conversation's view and
/// leaves the user's own out of it; a conversation card is a block too, so it
/// carries its identity here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleBlock {
    pub id: BlockId,
    pub owner: BlockOwner,
    pub command: String,
    /// Everything the command printed, or `""` for a conversation card.
    pub output: String,
    /// Where the block is in its lifecycle, so a view can tell a command still
    /// running from one that finished instead of guessing from an exit flag.
    pub state: BlockState,
    /// The command's exit code once the shell reported it; `None` while it runs.
    pub exit_code: Option<i32>,
    /// Where the command ran, as the shell reported it. The view shortens it for
    /// display; the block itself keeps what the shell said.
    pub pwd: Option<String>,
    /// The git branch the command ran on, when the shell reported one.
    pub git_branch: Option<String>,
    /// How long the command took: its finished duration, or how long it has been
    /// running so far. `None` before the shell reported the command.
    pub duration: Option<Duration>,
    /// When the command started, on the wall clock, so a conversation view can
    /// interleave this block with chat rows by their `created_at`. `None` for a
    /// block that never ran.
    pub started_at: Option<std::time::SystemTime>,
    /// The prompt line this command was typed at, drawn as the block's header:
    /// the shell's own prompt when it drew one, otherwise the prompt its shell
    /// would draw at this directory. The body never repeats it.
    pub prompt: Option<String>,
    /// Set when this block is a conversation card rather than a shell block.
    pub card: Option<AgentViewCard>,
}

/// Counters for the block materialization paths a frame takes, for tests and
/// benchmarks. A cached render should not increment `output_text_clones` or
/// `output_lines_clones`; it still reads revisions to know a block is unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockMaterializationStats {
    /// Full `VisibleBlock` scans, each cloning every block's output text.
    pub visible_block_scans: u64,
    /// Calls that flattened a block's output screen into text.
    pub output_text_clones: u64,
    /// Calls that cloned a block's output rows as `ScreenLine`s.
    pub output_lines_clones: u64,
    /// Per-block section source reads (cache misses).
    pub section_source_reads: u64,
    /// Lightweight revision scans that clone no output rows or text.
    pub revision_reads: u64,
}

/// The cheap per-block header a view reads to decide whether its memoized
/// drawable data is still current. It carries no command, output text or rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleBlockRevision {
    pub id: BlockId,
    pub revision: u64,
    pub owner: BlockOwner,
    pub state: BlockState,
    pub exit_code: Option<i32>,
    pub duration: Option<Duration>,
    pub started_at: Option<std::time::SystemTime>,
    pub card: Option<AgentViewCard>,
}

/// The raw block fields a derived section needs on a memo miss. Only one of
/// `output_lines` (styled drawing) or `output_text` (plain text drawing) is
/// materialized, so a frame never pays for both.
#[derive(Debug, Clone)]
pub struct BlockSectionSource {
    pub command: String,
    pub output_lines: Vec<ScreenLine>,
    pub output_text: Option<String>,
    pub pwd: Option<String>,
    pub git_branch: Option<String>,
    pub prompt: Option<String>,
    pub duration: Option<Duration>,
}

/// What finished a block, for an observer that only receives its id.
///
/// The block event says what happened but not what the block was; this is the
/// rest of it, read while the block is still in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedBlock {
    pub owner: BlockOwner,
    pub duration: Option<Duration>,
    /// False for the empty block a bare prompt leaves behind, which is not a
    /// command anybody ran.
    pub ran_a_command: bool,
}

/// The VT state of one pane.
pub struct Emulator {
    screen: Screen,
    hooks: HookTap,
    osc: OscTap,
    hook_events: Vec<HookEvent>,
    osc_events: Vec<OscEvent>,
    /// The block list of this session: the command boundaries the hooks delimit,
    /// with each block's own screens. It is what the pane draws as its sections
    /// and what turns a claimed command into a tool result
    /// (`BlockEvent::ToolResult`); `screen` is still kept for what blocks cannot
    /// represent — the alternate screen of a full-screen program.
    blocks: BlockList,
    /// Block-level events the pane has not read yet (block starts/finishes and
    /// claimed commands' tool results).
    block_events: Vec<BlockEvent>,
    /// Bytes the screen cannot write itself and the session must send back.
    replies: Vec<u8>,
    columns: usize,
    screen_lines: usize,
    visible_block_scans: Cell<u64>,
    output_text_clones: Cell<u64>,
    output_lines_clones: Cell<u64>,
    section_source_reads: Cell<u64>,
    revision_reads: Cell<u64>,
}

impl std::fmt::Debug for Emulator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emulator")
            .field("columns", &self.columns)
            .field("screen_lines", &self.screen_lines)
            .field("scrollback", &self.screen.history_size())
            .finish_non_exhaustive()
    }
}

impl Emulator {
    pub fn new(columns: usize, screen_lines: usize) -> Self {
        Self {
            screen: Screen::new(
                ScreenSize::new(columns, screen_lines),
                ScreenConfig::scrolling(SCROLLBACK),
            ),
            hooks: HookTap::new(),
            osc: OscTap::new(),
            hook_events: Vec::new(),
            osc_events: Vec::new(),
            blocks: BlockList::new(ScreenSize::new(columns, screen_lines)),
            block_events: Vec::new(),
            replies: Vec::new(),
            columns,
            screen_lines,
            visible_block_scans: Cell::new(0),
            output_text_clones: Cell::new(0),
            output_lines_clones: Cell::new(0),
            section_source_reads: Cell::new(0),
            revision_reads: Cell::new(0),
        }
    }

    /// How many block-output text/row clones the materialization paths have
    /// made, and how many lightweight revision scans ran.
    pub fn block_materialization_stats(&self) -> BlockMaterializationStats {
        BlockMaterializationStats {
            visible_block_scans: self.visible_block_scans.get(),
            output_text_clones: self.output_text_clones.get(),
            output_lines_clones: self.output_lines_clones.get(),
            section_source_reads: self.section_source_reads.get(),
            revision_reads: self.revision_reads.get(),
        }
    }

    /// Interpret one chunk of pty output.
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut staged = Vec::with_capacity(bytes.len());
        let hooks = self.hooks.tap_ordered(bytes, &mut staged);

        // The blocks see the same bytes the screen does, in stream order: the
        // bytes before a hook are fed before it is applied, and the bytes after
        // it after. A reattached pane gets a whole session in a few chunks, so
        // feeding all bytes first would put a command's output in the block
        // before the command.
        let mut passthrough = Vec::with_capacity(staged.len());
        let mut cursor = 0usize;
        for (offset, hook) in hooks {
            let offset = offset.min(staged.len());
            if offset > cursor {
                let before = passthrough.len();
                let osc = self.osc.tap(&staged[cursor..offset], &mut passthrough);
                self.osc_events.extend(osc);
                self.blocks.feed(&passthrough[before..]);
                cursor = offset;
            }
            let events = self.blocks.apply(hook.clone());
            self.hook_events.push(hook);
            // A `Preexec` is where the block's owner is decided. Once it is
            // known, an agent's command joins its conversation's view right
            // away, while a user's command — whose owner is `User` — stays out.
            for event in &events {
                if let BlockEvent::BlockStarted { id } = event {
                    self.associate_owner(*id);
                }
            }
            self.block_events.extend(events);
        }
        if cursor < staged.len() {
            let before = passthrough.len();
            let osc = self.osc.tap(&staged[cursor..], &mut passthrough);
            self.osc_events.extend(osc);
            self.blocks.feed(&passthrough[before..]);
        }
        self.screen.feed(&passthrough);
    }

    /// Make a block the agent owns visible inside its conversation's agent
    /// view. A user-owned block names no conversation, so the terminal view
    /// keeps it to itself.
    fn associate_owner(&mut self, id: BlockId) {
        let conversation_id = match self.blocks.get(id).map(Block::owner) {
            Some(BlockOwner::Agent {
                conversation_id, ..
            }) => conversation_id.clone(),
            _ => return,
        };
        self.blocks
            .associate_with_conversation(id, &conversation_id);
    }

    /// Reshape the grid. Content reflows, so a pane resize never loses text.
    pub fn resize(&mut self, columns: usize, screen_lines: usize) {
        if (columns, screen_lines) == (self.columns, self.screen_lines) {
            return;
        }
        self.columns = columns;
        self.screen_lines = screen_lines;
        self.blocks.resize(ScreenSize::new(columns, screen_lines));
        self.screen.resize(ScreenSize::new(columns, screen_lines));
    }

    /// Whether the shell's integration has bootstrapped — B0's handshake hook,
    /// which is what makes the shell able to report a `Preexec` at all. The
    /// block list only offers a claimable block once it has arrived.
    pub fn bootstrapped(&self) -> bool {
        self.blocks.bootstrapped()
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    /// The image placements visible in the current viewport, top row first.
    pub fn images(&self) -> Vec<goble_terminal::ImagePlacement> {
        self.screen.images()
    }

    /// The visible rows, top row first.
    pub fn rows(&self) -> Vec<ScreenLine> {
        self.screen.lines()
    }

    /// The viewport as paint runs, read directly from the alacritty grid.
    pub fn frame(&self) -> GridFrame {
        self.screen.frame()
    }

    pub fn cursor(&self) -> CursorState {
        self.screen.cursor()
    }

    /// How a key or a pointer report has to be encoded for the program that is
    /// running: cursor-key style, bracketed paste, focus reporting, mouse.
    pub fn input_mode(&self) -> TermMode {
        self.screen.input_mode()
    }

    pub fn is_alt_screen(&self) -> bool {
        self.screen.is_alt_screen()
    }

    /// Whether a command is running right now (a block in the executing state),
    /// so a pane knows output is still arriving and keeps repainting instead of
    /// idling between keystrokes.
    pub fn has_running_command(&self) -> bool {
        self.blocks
            .blocks()
            .iter()
            .any(|block| block.state() == BlockState::Executing)
    }

    /// The command the shell is running right now, if it reported one. The
    /// command line is what tells a TUI agent from any other foreground
    /// program once the alternate screen is gone.
    pub fn running_command(&self) -> Option<&str> {
        self.blocks
            .blocks()
            .iter()
            .find(|block| block.state() == BlockState::Executing)
            .map(|block| block.command_text())
            .filter(|command| !command.is_empty())
    }

    /// Lines scrolled back from the bottom of the display.
    pub fn display_offset(&self) -> usize {
        self.screen.display_offset()
    }

    pub fn history_size(&self) -> usize {
        self.screen.history_size()
    }

    /// Rows of scrollback held above the visible screen.
    pub fn history_len(&self) -> usize {
        self.screen.history_len()
    }

    /// Every row the screen holds: history followed by the visible screen.
    pub fn total_lines(&self) -> usize {
        self.screen.total_lines()
    }

    /// Changes whenever the grid's content changes; a find bar caches its
    /// matches against it.
    pub fn revision(&self) -> u64 {
        self.screen.revision()
    }

    /// One row by absolute index, oldest first.
    pub fn line_at(&self, index: usize) -> Option<ScreenLine> {
        self.screen.line_at(index)
    }

    /// The last occupied column count of a row, for copy-mode motions.
    pub fn line_len(&self, index: usize) -> usize {
        self.screen
            .line_at(index)
            .map(|line| {
                line.cells
                    .iter()
                    .enumerate()
                    .fold(0, |end, (column, cell)| {
                        if cell.ch == ' ' && cell.zerowidth.is_empty() {
                            end
                        } else {
                            column + if cell.attrs.wide { 2 } else { 1 }
                        }
                    })
            })
            .unwrap_or(0)
    }

    /// Search history and the visible screen.
    pub fn search(
        &self,
        query: &str,
        options: SearchOptions,
    ) -> Result<Vec<SearchMatch>, SearchError> {
        self.screen.search(query, options)
    }

    /// The visible row an absolute content row is painted on, if any.
    pub fn visible_row_of(&self, line: usize) -> Option<usize> {
        self.screen.visible_row_of(line)
    }

    /// Scroll the display until `line` is visible.
    pub fn scroll_to_line(&mut self, line: usize) {
        self.screen.scroll_to_line(line);
    }

    /// Where copy mode starts: the shell's cursor, clamped to the content.
    pub fn copy_start_cell(&self) -> (usize, usize) {
        let total = self.screen.total_lines();
        let line = self.screen.cursor_line().min(total.saturating_sub(1));
        (line, self.screen.cursor().column)
    }

    /// Convert a viewport row into an absolute content row.
    pub fn absolute_line(&self, row: usize) -> Option<usize> {
        let history = self.screen.history_len();
        let top = history.saturating_sub(self.screen.display_offset());
        let line = top.saturating_add(row);
        (line < self.screen.total_lines()).then_some(line)
    }

    /// Scroll the display through the scrollback. 0 is the live bottom.
    pub fn scroll(&mut self, lines: i32) {
        self.screen.scroll_display(lines);
    }

    pub fn take_hook_events(&mut self) -> Vec<HookEvent> {
        std::mem::take(&mut self.hook_events)
    }

    /// Block-level events seen since the last call, oldest first. A claimed
    /// command's tool result arrives here as `BlockEvent::ToolResult`.
    pub fn take_block_events(&mut self) -> Vec<BlockEvent> {
        std::mem::take(&mut self.block_events)
    }

    /// The blocks a view draws, oldest first: the terminal's own view, or one
    /// conversation's agent view. The filter is the per-block visibility the
    /// owner set, so the two views agree on who ran what.
    pub fn visible_blocks(&self, view: &BlockView) -> Vec<VisibleBlock> {
        // The prompt a block's header draws is built from the session the shell
        // reported, so a shell that hides its own prompt still has one the view
        // can show above the command instead of a prompt row in the output.
        let session = self.blocks.session();
        let host = session
            .host
            .as_deref()
            .map(short_host)
            .filter(|host| !host.is_empty());
        let shell = session.shell.as_deref();
        self.visible_block_scans
            .set(self.visible_block_scans.get().saturating_add(1));
        self.blocks
            .visible_blocks(view)
            .into_iter()
            .map(|block| {
                self.output_text_clones
                    .set(self.output_text_clones.get().saturating_add(1));
                VisibleBlock {
                    id: block.id(),
                    owner: block.owner().clone(),
                    command: block.command_text().to_string(),
                    output: block.output_text(),
                    state: block.state(),
                    exit_code: block.exit_code(),
                    pwd: block.metadata().pwd.clone(),
                    git_branch: block.metadata().git_branch.clone(),
                    duration: block.duration().or_else(|| block.elapsed()),
                    started_at: block.started_wall(),
                    prompt: block_prompt(block, host, shell),
                    card: block
                        .conversation_id()
                        .map(|conversation_id| AgentViewCard {
                            conversation_id: conversation_id.to_string(),
                            label: block.label().unwrap_or_default().to_string(),
                        }),
                }
            })
            .collect()
    }

    /// The lightweight per-block headers of the blocks `view` draws, oldest
    /// first. This scans the block list and reads each block's revision without
    /// cloning its command, output text or output rows, so a view can decide
    /// whether its memoized derived data is still current before paying for any
    /// of them.
    pub fn visible_block_revisions(&self, view: &BlockView) -> Vec<VisibleBlockRevision> {
        self.revision_reads
            .set(self.revision_reads.get().saturating_add(1));
        self.blocks
            .visible_blocks(view)
            .into_iter()
            .map(|block| VisibleBlockRevision {
                id: block.id(),
                revision: block.revision(),
                owner: block.owner().clone(),
                state: block.state(),
                exit_code: block.exit_code(),
                duration: block.duration().or_else(|| block.elapsed()),
                started_at: block.started_wall(),
                card: block
                    .conversation_id()
                    .map(|conversation_id| AgentViewCard {
                        conversation_id: conversation_id.to_string(),
                        label: block.label().unwrap_or_default().to_string(),
                    }),
            })
            .collect()
    }

    /// The fields a derived section is built from, for one block. `plain`
    /// selects flattened output text instead of the screen's cells so only the
    /// representation the caller draws is materialized.
    pub fn block_section_source(&self, id: BlockId, plain: bool) -> Option<BlockSectionSource> {
        let block = self.blocks.get(id)?;
        if !block.kind().is_shell() {
            return None;
        }
        self.section_source_reads
            .set(self.section_source_reads.get().saturating_add(1));
        let command = block.command_text().trim_end().to_string();
        let metadata = block.metadata();
        let duration = block.duration().or_else(|| block.elapsed());
        if command.is_empty() {
            return Some(BlockSectionSource {
                command,
                output_lines: Vec::new(),
                output_text: None,
                pwd: metadata.pwd.clone(),
                git_branch: metadata.git_branch.clone(),
                prompt: None,
                duration,
            });
        }
        let session = self.blocks.session();
        let host = session
            .host
            .as_deref()
            .map(short_host)
            .filter(|host| !host.is_empty());
        let shell = session.shell.as_deref();
        let prompt = block_prompt(block, host, shell);
        let (output_lines, output_text) = if plain {
            self.output_text_clones
                .set(self.output_text_clones.get().saturating_add(1));
            (Vec::new(), Some(block.output_text()))
        } else {
            self.output_lines_clones
                .set(self.output_lines_clones.get().saturating_add(1));
            (block.output_lines(), None)
        };
        Some(BlockSectionSource {
            command,
            output_lines,
            output_text,
            pwd: metadata.pwd.clone(),
            git_branch: metadata.git_branch.clone(),
            prompt,
            duration,
        })
    }

    /// The cursor of one block still running in the view, if it has one.
    pub fn block_output_cursor_of(&self, id: BlockId) -> Option<CursorState> {
        self.blocks.get(id).and_then(Block::output_cursor)
    }

    /// The output rows of every block `view` draws, keyed by block id, with the
    /// cells the command painted into rather than their flattened text.
    ///
    /// [`VisibleBlock::output`] is plain text: it is what a copy, a filter and a
    /// tool result read. A block that is *drawn* needs the colours, backgrounds
    /// and attributes too, and those only exist in the block's own screen.
    pub fn block_output_lines(
        &self,
        view: &BlockView,
    ) -> std::collections::HashMap<BlockId, Vec<ScreenLine>> {
        // Read the block list directly instead of going through
        // `visible_blocks`: that would clone every block's output text only to
        // throw it away, which made this a second full output copy per frame.
        self.blocks
            .visible_blocks(view)
            .into_iter()
            .map(|block| {
                self.output_lines_clones
                    .set(self.output_lines_clones.get().saturating_add(1));
                (block.id(), block.output_lines())
            })
            .collect()
    }

    /// The output rows of one block, cells and all. `None` for an id the list
    /// no longer holds.
    pub fn block_output_lines_of(&self, id: BlockId) -> Option<Vec<ScreenLine>> {
        let block = self.blocks.get(id)?;
        self.output_lines_clones
            .set(self.output_lines_clones.get().saturating_add(1));
        Some(block.output_lines())
    }

    /// The cursor of every block still running in `view`, keyed by block id and
    /// measured in the rows [`Self::block_output_lines`] returns for it.
    ///
    /// A finished block keeps no caret: its command is over, and a cursor drawn
    /// at where it stopped would read as an insertion point that does nothing.
    pub fn block_output_cursors(
        &self,
        view: &BlockView,
    ) -> std::collections::HashMap<BlockId, CursorState> {
        // Same one-pass rule as `block_output_lines`: no intermediate
        // `visible_blocks` output clones.
        self.blocks
            .visible_blocks(view)
            .into_iter()
            .filter(|block| block.state() == BlockState::Executing)
            .filter_map(|block| block.output_cursor().map(|cursor| (block.id(), cursor)))
            .collect()
    }

    /// What a block that just finished actually was: who owned it, how long it
    /// ran, and whether a command was behind it at all.
    ///
    /// A block event carries only an id, and by the time a frame handles the
    /// event the block is frozen but still in the list. `None` means the list
    /// no longer holds it, which happens after a `clear`.
    pub fn finished_block(&self, id: BlockId) -> Option<FinishedBlock> {
        let block = self.blocks.get(id)?;
        Some(FinishedBlock {
            owner: block.owner().clone(),
            duration: block.duration(),
            ran_a_command: !block.command_text().trim().is_empty(),
        })
    }

    /// Push the card standing for `conversation_id` into the block list, or
    /// return the one already there.
    ///
    /// A round trip through the terminal enters a conversation more than once,
    /// so the card is reused rather than stacked: one conversation leaves one
    /// card in the list.
    pub fn push_agent_view_block(&mut self, conversation_id: &str, label: &str) -> BlockId {
        if let Some(existing) = self
            .blocks
            .blocks()
            .iter()
            .find(|block| block.conversation_id() == Some(conversation_id))
        {
            return existing.id();
        }
        self.blocks.push_agent_view_block(conversation_id, label)
    }

    /// Aim the next `Preexec` at the active block for `owner`, so the block the
    /// agent's command runs in belongs to that tool call.
    ///
    /// False when the active block cannot be claimed (the shell has not
    /// bootstrapped yet), so the caller fails the tool call instead of writing a
    /// command whose result could never be attributed.
    pub fn claim_active_block(&mut self, owner: BlockOwner) -> bool {
        let id = self.blocks.active_block().id();
        self.blocks.claim_next_pre_exec(id, owner)
    }

    /// Make the block the shell is about to run belong to `conversation_id`'s
    /// agent view alone.
    ///
    /// A command typed inside a conversation is the conversation's command: the
    /// agent view draws it, and the terminal's own history leaves it out — the
    /// split warp-new keeps between a block created in the terminal and one
    /// created inside an agent view. False when the shell is not waiting at a
    /// prompt, since there is then no block that can be the command's.
    pub fn run_block_for_conversation(&mut self, conversation_id: &str) -> bool {
        let active = self.blocks.active_block();
        if active.state() != BlockState::BeforeExecution {
            return false;
        }
        // The line is written right after this, and the block it runs in is
        // only known at its `Preexec`: a shell that has just started finishes
        // its startup block first. The command is filed under the conversation
        // when it actually starts.
        self.blocks.hold_next_command_for(conversation_id);
        true
    }

    pub fn take_osc_events(&mut self) -> Vec<OscEvent> {
        std::mem::take(&mut self.osc_events)
    }

    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.replies)
    }

    /// Collect the screen's events and answer everything it is waiting on.
    ///
    /// The answers are bytes for the pty, and the cell metrics come from the
    /// caller because they belong to the font, not to the emulator.
    pub fn pump(&mut self, palette: &Palette, cell: (u16, u16)) -> Vec<ScreenEvent> {
        let mut events = Vec::new();
        for event in self.screen.drain_events() {
            match event {
                // The screen already knows how to phrase these; it just cannot
                // write to the pty itself.
                ScreenEvent::PtyWrite(bytes) => self.replies.extend_from_slice(bytes.as_bytes()),
                // Announced only so the caller knows to look at the queue below.
                ScreenEvent::QueryPending => {}
                other => events.push(other),
            }
        }

        let queries = self.screen.drain_queries();
        for query in queries {
            if let Some(reply) = self.answer(&query, palette, cell) {
                self.replies.extend_from_slice(reply.as_bytes());
            }
        }

        events
    }

    fn answer(&self, query: &ScreenQuery, palette: &Palette, cell: (u16, u16)) -> Option<String> {
        if let Some(index) = query.color_index() {
            let index = u8::try_from(index).unwrap_or(u8::MAX);
            return query.color_reply(index as usize, palette.indexed(index));
        }
        if let Some(reply) = query.text_area_reply(
            self.columns as u16,
            self.screen_lines as u16,
            cell.0,
            cell.1,
        ) {
            return Some(reply);
        }
        // A clipboard read is answered with nothing: a program in the pane does
        // not get to read what the user copied elsewhere.
        query.clipboard_reply("")
    }
}

/// The host a shell prompt names: the short name, the way zsh's `%m` and bash's
/// `\h` write it.
fn short_host(host: &str) -> &str {
    host.split('.').next().unwrap_or(host)
}

/// The prompt a block's header carries: the shell's own prompt row when it drew
/// one, otherwise the prompt its shell would draw at the command's directory.
fn block_prompt(block: &Block, host: Option<&str>, shell: Option<&str>) -> Option<String> {
    block
        .prompt_text()
        .or_else(|| synthesized_prompt(block, host, shell))
}

/// The prompt a block's header carries when the shell has hidden its own: the
/// default prompt its shell would draw at the command's directory,
/// `user@host cwd %`. The directory comes from the block's pre-exec metadata, so
/// a command that changed directories keeps the prompt it ran under.
fn synthesized_prompt(block: &Block, host: Option<&str>, shell: Option<&str>) -> Option<String> {
    let pwd = block.metadata().pwd.as_deref()?;
    let cwd = crate::state::display_path(pwd);
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()?;
    let sigil = match shell {
        Some(shell) if shell.starts_with("bash") => {
            if user == "root" {
                "#"
            } else {
                "$"
            }
        }
        _ => "%",
    };
    Some(match host {
        Some(host) => format!("{user}@{host} {cwd} {sigil}"),
        None => format!("{cwd} {sigil}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows_text(emulator: &Emulator) -> Vec<String> {
        emulator.rows().iter().map(|line| line.text()).collect()
    }

    #[test]
    fn text_and_escapes_land_on_the_grid() {
        let mut emulator = Emulator::new(20, 3);
        emulator.feed(b"\x1b[31mred\x1b[0m plain");
        assert_eq!(rows_text(&emulator)[0], "red plain");
    }

    #[test]
    fn cursor_positioning_is_interpreted_not_printed() {
        let mut emulator = Emulator::new(20, 3);
        emulator.feed(b"\x1b[2;3Hmid");
        assert_eq!(rows_text(&emulator)[1], "  mid");
        let cursor = emulator.cursor();
        assert_eq!((cursor.line, cursor.column), (1, 5));
    }

    #[test]
    fn a_hook_envelope_is_lifted_out_of_the_stream() {
        let mut emulator = Emulator::new(40, 3);
        let mut stream = goble_terminal::hooks::encode_hook(&HookEvent::Precmd(Default::default()));
        stream.extend_from_slice(b"after");
        emulator.feed(&stream);
        assert_eq!(emulator.take_hook_events().len(), 1);
        assert_eq!(rows_text(&emulator)[0], "after");
    }

    #[test]
    fn osc_seven_and_osc_133_are_observed_and_still_parsed() {
        let mut emulator = Emulator::new(40, 3);
        emulator.feed(b"\x1b]7;file://host/tmp/dir\x07\x1b]133;A\x07$ ");
        let events = emulator.take_osc_events();
        assert_eq!(events.len(), 2);
        // `text()` trims the trailing blank the shell left after the prompt.
        assert_eq!(rows_text(&emulator)[0], "$");
    }

    #[test]
    fn resize_reflows_instead_of_dropping_content() {
        let mut emulator = Emulator::new(40, 6);
        emulator.feed(b"one\r\ntwo\r\nthree");
        emulator.resize(20, 3);
        let text = rows_text(&emulator).join("\n");
        assert!(text.contains("one"), "{text:?}");
        assert!(text.contains("two"), "{text:?}");
        assert!(text.contains("three"), "{text:?}");
    }

    #[test]
    fn resize_to_the_same_size_is_a_no_op() {
        let mut emulator = Emulator::new(20, 3);
        emulator.feed(b"keep");
        emulator.resize(20, 3);
        assert_eq!(rows_text(&emulator)[0], "keep");
    }

    #[test]
    fn input_mode_follows_the_application() {
        let mut emulator = Emulator::new(20, 3);
        assert!(!emulator.input_mode().app_cursor);
        emulator.feed(b"\x1b[?1h\x1b[?2004h\x1b[?1000h\x1b[?1006h");
        let mode = emulator.input_mode();
        assert!(mode.app_cursor && mode.bracketed_paste);
        assert!(mode.mouse_click && mode.sgr_mouse);
    }

    #[test]
    fn a_text_area_request_is_answered_with_the_cell_metrics() {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(b"\x1b[14t");
        // 24 rows of 16pt and 80 columns of 8pt.
        emulator.pump(&Palette::xterm(), (8, 16));
        let reply = String::from_utf8(emulator.take_replies()).unwrap();
        assert_eq!(reply, "\x1b[4;384;640t");
    }

    #[test]
    fn a_colour_request_is_answered_from_the_palette() {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(b"\x1b]4;1;?\x07");
        emulator.pump(&Palette::xterm(), (8, 16));
        let reply = String::from_utf8(emulator.take_replies()).unwrap();
        // Index 1 is the xterm red, 205,0,0, reported as 16-bit channels.
        assert_eq!(reply, "\x1b]4;1;rgb:cdcd/0000/0000\x07");
    }

    /// The cell/cursor helpers read the block list directly instead of going
    /// through `visible_blocks`, so they never clone full output text on the
    /// way to cloning the screen rows they actually return.
    #[test]
    fn block_row_helpers_do_not_clone_output_text() {
        let mut emulator = Emulator::new(40, 6);
        emulator.feed(&goble_terminal::hooks::encode_hook(
            &HookEvent::Bootstrapped(Default::default()),
        ));
        emulator.feed(&goble_terminal::hooks::encode_hook(&HookEvent::Preexec(
            goble_terminal::hooks::PreexecValue {
                command: Some("echo hi".to_string()),
            },
        )));
        emulator.feed(b"echo hi\r\nhi\r\n");
        emulator.feed(&goble_terminal::hooks::encode_hook(
            &HookEvent::CommandFinished(Default::default()),
        ));
        let view = BlockView::Terminal;
        let before = emulator.block_materialization_stats();
        let rows = emulator.block_output_lines(&view);
        let cursors = emulator.block_output_cursors(&view);
        let after = emulator.block_materialization_stats();
        assert!(!rows.is_empty(), "the visible block carries its rows");
        assert!(cursors.is_empty(), "a finished block keeps no caret");
        assert_eq!(
            after.output_text_clones, before.output_text_clones,
            "the row helpers never materialize plain output text"
        );
        assert!(
            after.output_lines_clones > before.output_lines_clones,
            "only the requested screen rows are cloned"
        );
    }

    #[test]
    fn the_alternate_screen_is_reported() {
        let mut emulator = Emulator::new(20, 3);
        emulator.feed(b"\x1b[?1049h");
        assert!(emulator.is_alt_screen());
        emulator.feed(b"\x1b[?1049l");
        assert!(!emulator.is_alt_screen());
    }
}
