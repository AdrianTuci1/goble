//! Root-view acceptance cases: the app's own event drain, the topbar cue and
//! the sub-agent rows, one module per surface.
//!
//! [`drain`] covers the live-event path, [`sub_agent_events`] the parent's
//! transcript row, [`sub_agent_panel`] the strip under the pane header,
//! [`topbar`] the live count cue, [`child_view`] entering a child's
//! conversation, [`nested_child`] a child entered from inside a child view,
//! [`return_to_shell`] the pane a conversation switch or an agent delete sends
//! back to its shell (U1), and [`worker_pane`] the viewer pane a remote-routed
//! conversation gets and its re-attach to the session it runs on.
//! The fixtures every case shares live here.

use goble_ui::event::DispatchedEvent;
use goble_ui::EventContext;

use super::*;
use goble_core::store::Store;
use goble_desktop_service::{EventBus, ThreadStore};

/// Mount a real `RootView` over an in-memory store and a collecting bus, so
/// the scripted events go through the real [`RootView::drain_events`] path
/// rather than the state setters.
fn root_with_bus() -> (RootView, CollectingEventBus, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let bus = CollectingEventBus::new();
    let view = RootView::new(&AppContext::default(), &desktop, Some(bus.clone()));
    settle_startup_integration();
    (view, bus, dir)
}

/// The app starts one background integration detection pass when the first
/// window mounts, and the frame clock deliberately stays at the active rate
/// until it lands (see `RootView::wants_animation`). A case about an otherwise
/// idle window has to let that startup pass finish first, or it would be
/// measuring the pass rather than the state it names.
fn settle_startup_integration() {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while goble_core::integration::snapshot_all_pending() {
        assert!(
            std::time::Instant::now() < deadline,
            "the startup integration detection pass settles"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

mod announcement;
mod child_view;
mod conversation_chords;
mod drain;
mod environment;
mod filter_chord;
mod hover_chip;
mod nested_child;
mod return_to_shell;
mod shimmer;
mod sub_agent_events;
mod topbar;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod transcript_copy;
mod worker_pane;
