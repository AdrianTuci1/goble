//! Shared guards for tests that touch process-global state.
//!
//! `std::env::set_var` mutates a process-wide table: two tests doing it at the
//! same time (or one reading while another writes) is a data race on the
//! environment. App tests that need to point a process-wide variable at a
//! fixture take this lock, and the menu-isolation fixture takes it around its
//! whole chain so no earlier test's environment swap can land mid-frame.

use std::sync::{Mutex, MutexGuard};

static PROCESS_ENV_LOCK: Mutex<()> = Mutex::new(());

/// Serialize a test that reads or mutates process-wide environment variables.
pub(crate) fn lock_process_env() -> MutexGuard<'static, ()> {
    PROCESS_ENV_LOCK
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}
