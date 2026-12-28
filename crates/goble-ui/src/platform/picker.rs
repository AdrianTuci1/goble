//! Cross-platform native file and directory pickers.
//!
//! Every UI flow goes through this one facade ([`pick`], [`pick_file`],
//! [`pick_files`], [`pick_images`], [`pick_directory`]) so the platform backend
//! can be swapped in tests without touching call sites. On Linux the backend is
//! the xdg-desktop-portal through `rfd` (falling back to zenity/kdialog command
//! dialogs); on Windows it is the native COM file dialog through `rfd`; on macOS
//! it remains AppKit's `NSOpenPanel`.
//!
//! A picker returns an absolute path list, `Cancelled` when the user dismissed
//! the chooser, or `Unavailable` when this machine has no usable chooser at all
//! (the honest headless-Linux answer). The modal chooser runs on the calling
//! (UI) thread, matching the native panel requirements of each platform.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The extensions offered by the image chooser. This follows the app's photo
/// attachment rule (`elements::photo_attachment::is_photo_attachment`), so an
/// image the chooser offers is drawn as a composer photo rather than a file
/// chip.
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jfif", "webp", "gif", "svg", "bmp", "ico", "avif", "heic", "heif",
];

/// What the caller wants the user to choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickRequest {
    /// Any file(s); `multiple` allows a multi-selection.
    Files { multiple: bool },
    /// Image file(s), filtered to [`IMAGE_EXTENSIONS`].
    Images { multiple: bool },
    /// One directory (the folder chooser is always single-select).
    Directory,
}

impl PickRequest {
    pub const fn files(multiple: bool) -> Self {
        Self::Files { multiple }
    }

    pub const fn images(multiple: bool) -> Self {
        Self::Images { multiple }
    }

    pub const fn directory() -> Self {
        Self::Directory
    }

    /// Whether the request may return more than one path.
    pub const fn multiple(self) -> bool {
        match self {
            Self::Files { multiple } | Self::Images { multiple } => multiple,
            Self::Directory => false,
        }
    }

    pub const fn is_directory(self) -> bool {
        matches!(self, Self::Directory)
    }

    pub const fn is_images(self) -> bool {
        matches!(self, Self::Images { .. })
    }
}

/// The answer from a picker: absolute paths, a user cancel, or no backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickOutcome {
    /// Chosen paths, already normalized to absolute paths and deduplicated.
    Picked(Vec<String>),
    /// The user dismissed the chooser (or the OS refused to open one off the
    /// required thread); the caller should change nothing.
    Cancelled,
    /// This machine has no usable picker backend (for example headless Linux
    /// with no portal and no zenity/kdialog). Callers surface an honest notice.
    Unavailable,
}

impl PickOutcome {
    /// The first picked path of a successful selection.
    pub fn first(self) -> Option<String> {
        match self {
            Self::Picked(mut paths) if !paths.is_empty() => Some(paths.remove(0)),
            _ => None,
        }
    }

    /// Every picked path of a successful selection.
    pub fn paths(self) -> Vec<String> {
        match self {
            Self::Picked(paths) => paths,
            _ => Vec::new(),
        }
    }

    pub fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable)
    }

    pub fn was_picked(&self) -> bool {
        matches!(self, Self::Picked(_))
    }
}

type TestPickerFn = Rc<dyn Fn(PickRequest) -> PickOutcome>;

#[derive(Clone)]
struct PickerOverride {
    available: bool,
    pick: TestPickerFn,
}

thread_local! {
    static TEST_PICKER: RefCell<Option<PickerOverride>> = const { RefCell::new(None) };
}

/// Restores the previous picker override (normally the real OS backend) when
/// dropped. Hold the guard for the duration of a test or preview scene.
pub struct PickerGuard {
    previous: Option<PickerOverride>,
}

impl Drop for PickerGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        TEST_PICKER.with(|cell| {
            *cell.borrow_mut() = previous;
        });
    }
}

/// Install a fake picker for the current thread, for tests and headless
/// previews. The guard restores whatever override existed before it is dropped.
pub fn set_test_picker<F>(picker: F) -> PickerGuard
where
    F: Fn(PickRequest) -> PickOutcome + 'static,
{
    set_test_picker_with_availability(true, picker)
}

/// Like [`set_test_picker`], with explicit control over [`can_pick`]. A fake
/// that reports `available = false` makes `pick` return `Unavailable` without
/// running the closure, which is how a test simulates headless Linux.
pub fn set_test_picker_with_availability<F>(available: bool, picker: F) -> PickerGuard
where
    F: Fn(PickRequest) -> PickOutcome + 'static,
{
    let next = PickerOverride {
        available,
        pick: Rc::new(picker),
    };
    TEST_PICKER.with(|cell| {
        let previous = cell.borrow_mut().replace(next);
        PickerGuard { previous }
    })
}

/// Whether a test/preview picker override is currently installed on this
/// thread.
pub fn has_test_picker() -> bool {
    TEST_PICKER.with(|cell| cell.borrow().is_some())
}

/// Ask the picker for a selection and return the normalized outcome.
pub fn pick(request: PickRequest) -> PickOutcome {
    let override_now = TEST_PICKER.with(|cell| cell.borrow().clone());
    let outcome = match override_now {
        Some(override_now) if override_now.available => (override_now.pick)(request),
        Some(_) => PickOutcome::Unavailable,
        None => backend_pick(request),
    };
    normalize_outcome(outcome)
}

/// Whether this machine (or the installed test override) can open a chooser.
pub fn can_pick() -> bool {
    let override_now = TEST_PICKER.with(|cell| cell.borrow().clone());
    match override_now {
        Some(override_now) => override_now.available,
        None => backend_available(),
    }
}

/// Alias for [`can_pick`] used by the UI call sites.
pub fn picker_available() -> bool {
    can_pick()
}

/// The backend that would answer a pick on this machine ("xdg-desktop-portal",
/// "zenity", "kdialog", "win32-com", "appkit-nsopenpanel", "test" or "none").
pub fn picker_backend() -> &'static str {
    if has_test_picker() {
        "test"
    } else {
        backend_name()
    }
}

/// Open the single-file chooser and return the chosen absolute path.
pub fn pick_file() -> Option<String> {
    pick(PickRequest::Files { multiple: false }).first()
}

/// Open the multi-file chooser (Add files) and return its outcome.
pub fn pick_files() -> PickOutcome {
    pick(PickRequest::Files { multiple: true })
}

/// Open the image chooser (Add image) and return its outcome.
pub fn pick_images() -> PickOutcome {
    pick(PickRequest::Images { multiple: true })
}

/// Open the folder chooser and return its outcome.
pub fn pick_directory_outcome() -> PickOutcome {
    pick(PickRequest::Directory)
}

/// Open the folder chooser and return the chosen absolute path.
pub fn pick_directory() -> Option<String> {
    pick_directory_outcome().first()
}

fn backend_pick(request: PickRequest) -> PickOutcome {
    #[cfg(target_os = "linux")]
    {
        super::linux::os_pick(request)
    }
    #[cfg(target_os = "macos")]
    {
        super::mac::os_pick(request)
    }
    #[cfg(target_os = "windows")]
    {
        super::windows::os_pick(request)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = request;
        PickOutcome::Unavailable
    }
}

fn backend_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        super::linux::os_picker_available()
    }
    #[cfg(target_os = "macos")]
    {
        super::mac::os_picker_available()
    }
    #[cfg(target_os = "windows")]
    {
        super::windows::os_picker_available()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

fn backend_name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        super::linux::os_picker_backend()
    }
    #[cfg(target_os = "macos")]
    {
        super::mac::os_picker_backend()
    }
    #[cfg(target_os = "windows")]
    {
        super::windows::os_picker_backend()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        "none"
    }
}

fn normalize_outcome(outcome: PickOutcome) -> PickOutcome {
    match outcome {
        PickOutcome::Picked(paths) => {
            let mut seen = HashSet::new();
            let mut normalized = Vec::new();
            for raw in paths {
                let Some(path) = normalize_picked_path(&raw) else {
                    continue;
                };
                if seen.insert(path.clone()) {
                    normalized.push(path);
                }
            }
            if normalized.is_empty() {
                PickOutcome::Cancelled
            } else {
                PickOutcome::Picked(normalized)
            }
        }
        other => other,
    }
}

/// Turn one raw picker answer into an absolute path string.
fn normalize_picked_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let decoded = if let Some(rest) = trimmed.strip_prefix("file://") {
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        decode_percent(path)
    } else {
        trimmed.to_string()
    };
    if decoded.trim().is_empty() {
        return None;
    }
    let path = Path::new(&decoded);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    let absolute = std::path::absolute(&absolute).ok().unwrap_or(absolute);
    let text = absolute.to_string_lossy().into_owned();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn decode_percent(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = hex_nibble(bytes[index + 1]);
            let low = hex_nibble(bytes[index + 2]);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The path representation used by native backends internally.
#[allow(dead_code)]
pub(crate) fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Turn native `PathBuf` answers into an absolute path list.
#[allow(dead_code)]
pub(crate) fn path_bufs_to_outcome(paths: Option<Vec<PathBuf>>) -> PickOutcome {
    match paths {
        Some(paths) if !paths.is_empty() => {
            PickOutcome::Picked(paths.into_iter().map(|path| path_string(&path)).collect())
        }
        Some(_) => PickOutcome::Cancelled,
        None => PickOutcome::Cancelled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_picker_is_used_and_restores_the_previous_override() {
        let outer = set_test_picker(|request| match request {
            PickRequest::Files { multiple } => {
                assert!(multiple, "the outer fake saw the multi-file request");
                PickOutcome::Picked(vec!["/tmp/outer.txt".to_string()])
            }
            _ => PickOutcome::Cancelled,
        });
        assert_eq!(
            pick_files(),
            PickOutcome::Picked(vec!["/tmp/outer.txt".to_string()])
        );
        assert_eq!(picker_backend(), "test");
        assert!(can_pick());

        {
            let _inner = set_test_picker(|request| {
                assert_eq!(request, PickRequest::Directory);
                PickOutcome::Picked(vec!["/tmp/inner".to_string()])
            });
            assert_eq!(pick_directory(), Some("/tmp/inner".to_string()));
        }

        drop(outer);
        assert!(!has_test_picker(), "the guard restored no override");
    }

    #[test]
    fn an_unavailable_test_picker_reports_unavailable_without_calling_backend() {
        let _guard = set_test_picker_with_availability(false, |_| {
            panic!("the fake closure must not run when unavailable")
        });
        assert!(!can_pick());
        assert!(!picker_available());
        assert_eq!(pick_files(), PickOutcome::Unavailable);
        assert_eq!(pick_images(), PickOutcome::Unavailable);
        assert_eq!(pick_directory_outcome(), PickOutcome::Unavailable);
        assert_eq!(pick_file(), None);
    }

    #[test]
    fn picked_paths_become_absolute_and_duplicates_collapse() {
        let relative = "goble-picker-relative-fixture.png";
        let expected_relative = std::env::current_dir()
            .expect("cwd")
            .join(relative)
            .to_string_lossy()
            .into_owned();
        let _guard = set_test_picker(move |_| {
            PickOutcome::Picked(vec![
                "/tmp/one.png".to_string(),
                "/tmp/one.png".to_string(),
                relative.to_string(),
                "   ".to_string(),
            ])
        });
        assert_eq!(
            pick_files(),
            PickOutcome::Picked(vec!["/tmp/one.png".to_string(), expected_relative]),
            "absolute paths are kept, repeats collapse, blanks drop"
        );
    }

    #[test]
    fn file_uris_are_decoded_and_made_absolute() {
        let _guard = set_test_picker(|_| {
            PickOutcome::Picked(vec![
                "file:///tmp/hello%20world.png".to_string(),
                "file://localhost/tmp/second.jpg".to_string(),
            ])
        });
        assert_eq!(
            pick_files(),
            PickOutcome::Picked(vec![
                "/tmp/hello world.png".to_string(),
                "/tmp/second.jpg".to_string(),
            ])
        );
    }

    #[test]
    fn an_empty_pick_is_a_cancel() {
        let _guard = set_test_picker(|_| PickOutcome::Picked(Vec::new()));
        assert_eq!(pick_file(), None);
        let _guard2 = set_test_picker(|_| PickOutcome::Cancelled);
        assert_eq!(pick_directory_outcome(), PickOutcome::Cancelled);
    }

    #[test]
    fn request_helpers_describe_the_chooser_shape() {
        assert!(PickRequest::files(true).multiple());
        assert!(!PickRequest::files(false).multiple());
        assert!(PickRequest::images(true).is_images());
        assert!(PickRequest::images(true).multiple());
        assert!(!PickRequest::images(false).multiple());
        assert!(PickRequest::directory().is_directory());
        assert!(!PickRequest::directory().multiple());
    }
}
