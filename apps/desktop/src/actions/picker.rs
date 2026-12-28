//! Shared handling of native picker outcomes for the app's action groups.
//!
//! The platform facade returns `Picked`/`Cancelled`/`Unavailable`; these
//! helpers keep attachment filtering/deduplication and the honest
//! "no picker available" notice in one place.

use goble_ui::platform::current::PickOutcome;

use crate::state::{ToastKind, UiState};

/// Surface the honest notice for a machine with no usable picker backend.
pub(crate) fn report_unavailable(state: &mut UiState, what: &str) {
    state.show_toast(ToastKind::PickerUnavailable {
        what: what.to_string(),
    });
}

/// Add the paths a picker returned to `pane_id`'s composer. The image gesture
/// only accepts photo attachments (the chooser filters them too), and repeated
/// paths collapse through [`UiState::attach_pane_file`].
pub(crate) fn attach_picked(
    state: &mut UiState,
    pane_id: u64,
    outcome: PickOutcome,
    images_only: bool,
) {
    match outcome {
        PickOutcome::Picked(paths) => {
            for path in paths {
                if images_only && !goble_ui::elements::is_photo_attachment(&path) {
                    continue;
                }
                state.attach_pane_file(pane_id, path);
            }
        }
        PickOutcome::Cancelled => {}
        PickOutcome::Unavailable => report_unavailable(state, "file"),
    }
}
