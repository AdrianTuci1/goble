//! PTY-backed terminal pane support.
//!
//! One module per surface of the terminal feature: the TUI agent catalogue
//! ([`agents`]), the key and pointer encoding policy ([`keys`]), the input-line
//! model ([`input`]), the shell spawn ([`shell`]), the claim protocol
//! ([`claim`]), the per-pane session ([`session`]) and the pane registry
//! ([`registry`]). The items keep the paths their callers already use: they
//! are re-exported here.

mod agents;
mod claim;
mod copy;
mod harness_session;
mod harness_title;
mod input;
mod keys;
mod registry;
mod session;
mod shell;

pub use agents::{command_installed, TerminalMode, TerminalSnapshot, TuiAgent};
pub use claim::{ClaimError, ClaimOutcome, PendingCommandClaim, CLAIM_TIMEOUT, PANE_TOOL_TIMEOUT};
pub use copy::{
    classify_copy_key, classify_find_key, is_copy_mode_chord, line_selection, selection_text,
    shift_selection_motion, word_selection, Cell, ContextMenu, CopyAction, CopyMode, CopyMotion,
    FindAction, FindBar, PaneTerminalState, Selection, MULTI_CLICK_INTERVAL,
};
pub use harness_session::{
    newest_session, resume_command_for, resume_or_launch, sessions_newest_first,
};
pub use harness_title::{session_title, session_title_for};
pub use input::{classify_input, update_input_mirror, InputClass};
pub use keys::{
    classify_key, is_agent_enter, is_agent_submit, mouse_report, terminal_modifiers,
    TerminalKeyAction,
};
pub use registry::TerminalRegistry;
pub(crate) use session::section_status;
pub use session::{
    CachedBlockSection, TerminalSectionCacheStats, TerminalSession, TerminalViewState,
};
pub(crate) use shell::command_line_bytes;
pub use shell::{default_shell, resolve_cwd};

#[cfg(test)]
mod tests;
