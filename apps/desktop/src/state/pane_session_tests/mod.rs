//! Per-pane session behaviour: what each pane's own conversation, runtime and
//! controls do, one module per surface.
//!
//! The cases are grouped the way the state they exercise is: [`binding`]
//! (pane <-> conversation), [`live_events`] (tool/sub-agent/turn events),
//! [`transcript`] (the rows a refresh builds), [`sessions`] (active-pane
//! fallbacks and rebinding), [`chats`] (which conversations are sidebar cards),
//! [`harness_resume`] (reopening a harness's own session), [`harness_sessions`]
//! (which session a conversation claims), [`proposals`] (a suspended command),
//! [`snapshots`] (the per-pane chat snapshot and controls) and
//! [`terminal_switch`] (Esc giving a chat pane a shell).

use super::*;
use crate::emulator::Emulator;
use crate::terminal::TerminalSession;

mod binding;
mod chats;
mod harness_resume;
mod harness_sessions;
mod live_events;
mod paging;
mod proposals;
mod sessions;
mod snapshots;
mod terminal_switch;
mod transcript;
mod usage;
