//! History paging state shared by the app and the transcript's top-edge
//! sentinel.
//!
//! The transcript never owns the page: the app reads pages from the store and
//! hands the view the current status. This enum is what the sentinel draws and
//! what the app's debounced scroll handler records.

/// The status of the transcript's older-history request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryLoadStatus {
    /// Nothing is in flight. When `has_more` is true the sentinel offers a
    /// manual "Load earlier messages" row.
    #[default]
    Idle,
    /// A page is being read. The sentinel draws its spinner row and a second
    /// request is refused.
    Loading,
    /// The last page failed. The sentinel says so and offers a retry instead of
    /// silently retrying on every frame.
    Error,
}

impl HistoryLoadStatus {
    /// Whether a request may start right now.
    pub fn can_request(&self) -> bool {
        !matches!(self, Self::Loading)
    }
}
