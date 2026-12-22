//! Native media previews for the side panel.
//!
//! [`video`] is the in-process MJPEG/AVI decoder and its worker protocol. The
//! tab/view state lives in `state::ui_state::preview`, and the element tree in
//! `ui::preview`; both compose the `goble-ui` image/video preview elements.

pub mod video;

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long a tab-close waits for its background decoder/worker to observe
/// cancellation before detaching it. Bounded so closing a tab never stalls the
/// UI on a large image/video decode.
pub(crate) const WORKER_JOIN_GRACE: Duration = Duration::from_millis(200);

/// Join a worker thread only if it finishes within `grace`; otherwise drop its
/// handle (detaching it). The worker owns its file/handles and exits on its own
/// cancellation signal, so a hung/expensive decode can never block the UI.
pub(crate) fn join_worker(handle: Option<JoinHandle<()>>, done: &Receiver<()>, grace: Duration) {
    let Some(handle) = handle else {
        return;
    };
    match done.recv_timeout(grace) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            let _ = handle.join();
        }
        Err(RecvTimeoutError::Timeout) => {
            // Dropping the JoinHandle detaches the thread.
        }
    }
}
