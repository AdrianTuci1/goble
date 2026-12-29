//! Goble native app library.
//!
//! The executable (`main.rs`) is a thin shell that opens the backend, mounts
//! [`root_view::RootView`] and runs the event loop. Everything else — the
//! state machinery, action wiring, UI builder and the runtime/orchestration
//! decision — lives here in the app crate (matching warp-new's thick-app
//! model), so the app owns both the state and the element tree without a
//! hot-reusable dylib or ABI boundary.

pub mod actions;
pub mod ai;
pub mod clipboard;
pub mod control;
pub mod daemon;
pub mod emulator;
pub mod features;
pub mod git_process;
pub mod logging;
pub mod media;
pub mod notifications;
pub mod preview;
pub mod projects;
pub mod root_view;
pub mod runtime;
pub mod remote_backend;
pub mod ssh_remote;
pub mod state;
pub mod telemetry;
pub mod terminal;
pub mod ui;
#[cfg(test)]
pub(crate) mod test_support;
pub mod update;

/// The version a crash report, update check and About screen compare against.
///
/// `packaging/` sets `GOBLE_RELEASE_VERSION` from the release tag, so a shipped
/// binary does not keep claiming to be the `0.1.0` in `Cargo.toml`.
pub fn app_version() -> &'static str {
    option_env!("GOBLE_RELEASE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}
