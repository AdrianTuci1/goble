//! Memoized terminal sections, derived once per block revision.
//!
//! Building a section (`TerminalData`) is the expensive half of drawing the
//! terminal's block view: it flattens a block's output screen into styled runs,
//! highlights the command, formats the header and walks every output cell.
//! The view tree is rebuilt every frame, so without a memo an idle terminal
//! recomputes all of it on every frame.
//!
//! The memo lives on the session (which survives frames), keyed by block id and
//! the block's own [`goble_terminal::Block::revision`]. A frame first scans the
//! lightweight revisions — no command, output text or output rows are cloned —
//! and only reads a block's screen and rebuilds its section when the revision,
//! palette or drawing flavor changed. Text and row clone counters on the
//! emulator make that measurable in tests.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use goble_terminal::blocks::BlockView;
use goble_terminal::{BlockId, BlockOwner, BlockState, CursorState, Palette};
use goble_ui::elements::{TerminalData, TerminalMeta, TerminalStatus};

use crate::emulator::{AgentViewCard, BlockSectionSource};
use crate::ui::terminal::duration_text;

use super::TerminalSession;

/// How a section's output is drawn: from the screen's cells (the terminal
/// pane) or from its flattened text (a transcript row built from a snapshot).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SectionFlavor {
    Styled,
    Plain,
}

/// One block of a view with its memoized drawable section.
#[derive(Debug, Clone)]
pub struct CachedBlockSection {
    pub id: BlockId,
    pub revision: u64,
    pub owner: BlockOwner,
    pub started_at: Option<SystemTime>,
    pub card: Option<AgentViewCard>,
    /// `None` for a conversation card or a block with no command (an empty
    /// prompt block), which draw no section at all.
    pub data: Option<Arc<TerminalData>>,
    /// The running command's caret, when the block is still executing.
    pub cursor: Option<CursorState>,
}

/// A snapshot of one session's derived-section memo, for tests and benchmarks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalSectionCacheStats {
    /// Sections built from a block's source because the block was new or changed.
    pub builds: u64,
    /// Sections reused without rebuilding or cloning output.
    pub reuses: u64,
    /// Entries currently held (one per visible block and flavor).
    pub entries: usize,
}

struct CachedSection {
    revision: u64,
    palette: Palette,
    status: TerminalStatus,
    data: Option<Arc<TerminalData>>,
}

#[derive(Default)]
pub(super) struct TerminalSectionMemo {
    entries: HashMap<(BlockId, SectionFlavor), CachedSection>,
    builds: u64,
    reuses: u64,
}

impl TerminalSectionMemo {
    pub(super) fn stats(&self) -> TerminalSectionCacheStats {
        TerminalSectionCacheStats {
            builds: self.builds,
            reuses: self.reuses,
            entries: self.entries.len(),
        }
    }
}

/// The status a section draws from the block's lifecycle and exit code.
pub(crate) fn section_status(state: BlockState, exit_code: Option<i32>) -> TerminalStatus {
    if !state.is_done() {
        return TerminalStatus::Running;
    }
    match exit_code {
        Some(code) if code != 0 => TerminalStatus::Error,
        _ => TerminalStatus::Success,
    }
}

fn section_meta(source: &BlockSectionSource) -> TerminalMeta {
    let mut meta = TerminalMeta::new(crate::state::display_path(
        source.pwd.as_deref().unwrap_or_default(),
    ));
    if let Some(prompt) = source.prompt.as_deref().filter(|p| !p.is_empty()) {
        meta = meta.with_prompt(prompt);
    }
    if let Some(branch) = source.git_branch.as_deref().filter(|b| !b.is_empty()) {
        meta = meta.with_branch(branch);
    }
    if let Some(duration) = source.duration {
        meta = meta.with_duration(duration_text(duration));
    }
    meta
}

/// Build a section from an emulator source. The flavor decides whether the
/// screen's rows or its text feed the output lines, keeping the two callers'
/// exact prior behavior.
fn build_section(
    source: BlockSectionSource,
    palette: Palette,
    status: TerminalStatus,
    flavor: SectionFlavor,
) -> Option<Arc<TerminalData>> {
    let command = source.command.trim_end();
    if command.is_empty() {
        return None;
    }
    let meta = section_meta(&source);
    let data = match flavor {
        SectionFlavor::Styled => {
            TerminalData::for_section_lines(command, &source.output_lines, palette, meta, status)
        }
        SectionFlavor::Plain => {
            let text = source.output_text.unwrap_or_default();
            TerminalData::for_section(command, &text, meta, status)
        }
    };
    Some(Arc::new(data))
}

/// Update only the elapsed duration label of a reused running block. The
/// command/output lines stay shared; this keeps a running command's header
/// ticking exactly as a freshly built one did.
fn refresh_duration(data: &mut TerminalData, duration: Option<Duration>) {
    let label = duration.map(duration_text);
    if let Some(meta) = data.meta.as_mut() {
        if meta.duration != label {
            meta.duration = label;
        }
    }
}

impl TerminalSession {
    /// The memoized sections of the blocks `view` draws, styled from the
    /// screen's cells. This is the terminal pane's per-frame path.
    pub fn cached_sections(&self, view: &BlockView, palette: Palette) -> Vec<CachedBlockSection> {
        self.cached_sections_with(view, palette, SectionFlavor::Styled)
    }

    /// The same memo, drawing output from flattened text. Used by transcript
    /// rows built from the agent session's blocks.
    pub(crate) fn cached_plain_sections(
        &self,
        view: &BlockView,
        palette: Palette,
    ) -> Vec<CachedBlockSection> {
        self.cached_sections_with(view, palette, SectionFlavor::Plain)
    }

    fn cached_sections_with(
        &self,
        view: &BlockView,
        palette: Palette,
        flavor: SectionFlavor,
    ) -> Vec<CachedBlockSection> {
        let Ok(state) = self.state.lock() else {
            return Vec::new();
        };
        let revisions = state.visible_block_revisions(view);
        let mut memo = self.sections.borrow_mut();
        let mut frames = Vec::with_capacity(revisions.len());
        let mut live: HashSet<BlockId> = HashSet::with_capacity(revisions.len());
        for info in revisions {
            if let Some(card) = info.card.clone() {
                frames.push(CachedBlockSection {
                    id: info.id,
                    revision: info.revision,
                    owner: info.owner,
                    started_at: info.started_at,
                    card: Some(card),
                    data: None,
                    cursor: None,
                });
                continue;
            }
            live.insert(info.id);
            let key = (info.id, flavor);
            let status = section_status(info.state, info.exit_code);
            let mut reusable = false;
            if let Some(entry) = memo.entries.get_mut(&key) {
                if entry.revision == info.revision
                    && entry.palette == palette
                    && entry.status == status
                {
                    let new_duration = info.duration.map(duration_text);
                    let duration_changed = entry
                        .data
                        .as_deref()
                        .and_then(|data| data.meta.as_ref())
                        .map(|meta| meta.duration != new_duration)
                        .unwrap_or(new_duration.is_some());
                    if !duration_changed {
                        reusable = true;
                    } else if let Some(data) = entry.data.as_mut().and_then(Arc::get_mut) {
                        refresh_duration(data, info.duration);
                        reusable = true;
                    }
                }
            }
            let data = if reusable {
                memo.reuses = memo.reuses.saturating_add(1);
                memo.entries.get(&key).and_then(|entry| entry.data.clone())
            } else {
                memo.builds = memo.builds.saturating_add(1);
                let data = state
                    .block_section_source(info.id, flavor == SectionFlavor::Plain)
                    .and_then(|source| build_section(source, palette, status, flavor));
                memo.entries.insert(
                    key,
                    CachedSection {
                        revision: info.revision,
                        palette,
                        status,
                        data: data.clone(),
                    },
                );
                data
            };
            let cursor = if info.state == BlockState::Executing {
                state.block_output_cursor_of(info.id)
            } else {
                None
            };
            frames.push(CachedBlockSection {
                id: info.id,
                revision: info.revision,
                owner: info.owner,
                started_at: info.started_at,
                card: None,
                data,
                cursor,
            });
        }
        // A block that left the view (or the list) must not pin its section.
        memo.entries.retain(|key, _| live.contains(&key.0));
        frames
    }

    /// This session's derived-section memo counters and size.
    pub fn section_cache_stats(&self) -> TerminalSectionCacheStats {
        self.sections.borrow().stats()
    }

    /// How many block output text/row clones the emulator paths have made.
    pub fn block_materialization_stats(&self) -> crate::emulator::BlockMaterializationStats {
        self.state
            .lock()
            .map(|state| state.block_materialization_stats())
            .unwrap_or_default()
    }
}

/// The thread-local-free cache slot type is `RefCell` on the session; this
/// alias keeps the initialization in `TerminalSession::with_emulator` short.
pub(super) type SessionSectionMemo = RefCell<TerminalSectionMemo>;
