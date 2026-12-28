//! Windows platform hooks for goble-ui.
//!
//! Text metrics are the fallback heuristics. The native file and directory
//! choosers use the Windows Common Item Dialog (`IFileOpenDialog`) through
//! `rfd`, which drives COM with `CoInitializeEx(COINIT_APARTMENTTHREADED)` on
//! the calling (UI) thread. No PowerShell or external helper process is
//! involved.

pub use super::fallback::*;

pub(crate) fn os_pick(request: PickRequest) -> PickOutcome {
    let mut dialog = rfd::FileDialog::new();
    let picked = match request {
        PickRequest::Directory => dialog
            .set_title("Choose folder")
            .pick_folder()
            .map(|path| vec![path]),
        PickRequest::Files { multiple } => {
            dialog = dialog.set_title(if multiple {
                "Choose files"
            } else {
                "Choose a file"
            });
            if multiple {
                dialog.pick_files()
            } else {
                dialog.pick_file().map(|path| vec![path])
            }
        }
        PickRequest::Images { multiple } => {
            dialog = dialog
                .set_title(if multiple {
                    "Choose images"
                } else {
                    "Choose an image"
                })
                .add_filter("Images", IMAGE_EXTENSIONS);
            if multiple {
                dialog.pick_files()
            } else {
                dialog.pick_file().map(|path| vec![path])
            }
        }
    };
    super::picker::path_bufs_to_outcome(picked)
}

/// The COM file dialogs ship with Windows itself (Vista+), so the backend is
/// always available.
pub(crate) fn os_picker_available() -> bool {
    true
}

pub(crate) fn os_picker_backend() -> &'static str {
    "win32-com"
}
