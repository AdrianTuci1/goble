pub mod app;
pub mod browser_download;
pub mod browser_meta;
pub mod icon_atlas;
pub mod scroll_momentum;
pub mod text_atlas;
pub mod wgpu_render_engine;
pub mod window;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "windows")]
pub mod windows;

pub use browser_meta::{BrowserFavicon, BrowserMeta};
pub use window::{run_with_root, CursorKind, WindowControl};

/// Whether this binary was compiled with the optional `webview` feature. The
/// Browser tab uses it to distinguish "this build has no native view" from a
/// runtime failure (missing WebView2 Runtime, no X11 display).
pub fn native_webview_compiled() -> bool {
    cfg!(feature = "webview")
}

/// Reap a fire-and-forget child process (an OS opener, settings pane or login
/// helper) in a detached thread. The UI never blocks on these commands, and
/// dropping the [`std::process::Child`] without waiting would leave a zombie
/// for the rest of the app's lifetime once the child exits.
pub fn reap_child(mut child: std::process::Child) {
    let _ = std::thread::Builder::new()
        .name("goble-child-reaper".to_string())
        .spawn(move || {
            let _ = child.wait();
        });
}

pub mod current {
    cfg_if::cfg_if! {
        if #[cfg(target_os = "macos")] {
            pub use super::mac::*;
        } else if #[cfg(target_os = "linux")] {
            pub use super::linux::*;
        } else if #[cfg(target_os = "windows")] {
            pub use super::windows::*;
        } else {
            pub use super::fallback::*;
        }
    }
}

pub mod fallback {
    //! Fallback implementations for unknown targets.
    //! These are the same heuristic-based metrics used everywhere until a native backend is added.

    use crate::geometry::Vector2F;

    /// Open the platform's file picker and return the path the user chose.
    ///
    /// A target with no native picker opens none, so the caller adds nothing:
    /// this is the whole feature on macOS (see `mac::pick_file`), and an
    /// explicit "no file chosen" everywhere else.
    pub fn pick_file() -> Option<String> {
        None
    }

    /// Open the platform's directory picker and return the folder the user
    /// chose.
    ///
    /// The "add workspace" flow's one step that needs the OS: a Workspace in
    /// the sidebar is a directory, and picking it is the native part (see
    /// `mac::pick_directory`). A target with no native picker answers `None`,
    /// so the flow adds nothing rather than inventing a path.
    pub fn pick_directory() -> Option<String> {
        None
    }

    /// Reveal `path` in the platform's file manager (DSH's "Show in Finder",
    /// the workspace row's second menu action). macOS implements it with
    /// `NSWorkspace` in [`super::mac`]; the other targets open the containing
    /// folder in their own file manager, and an unknown target honestly answers
    /// `false` rather than pretending something opened.
    pub fn reveal_in_file_manager(path: &str) -> bool {
        #[cfg(target_os = "linux")]
        {
            let folder = std::path::Path::new(path)
                .parent()
                .unwrap_or_else(|| std::path::Path::new(path));
            return match std::process::Command::new("xdg-open").arg(folder).spawn() {
                Ok(child) => {
                    super::reap_child(child);
                    true
                }
                Err(_) => false,
            };
        }
        #[cfg(target_os = "windows")]
        {
            return match std::process::Command::new("explorer")
                .arg(format!("/select,{path}"))
                .spawn()
            {
                Ok(child) => {
                    super::reap_child(child);
                    true
                }
                Err(_) => false,
            };
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let _ = path;
            false
        }
    }

    pub fn default_font_family() -> &'static str {
        "system-ui"
    }

    pub fn estimate_text_size(
        text: &str,
        font_size: f32,
        line_height: f32,
        max_width: f32,
    ) -> Vector2F {
        const APPROX_CHAR_WIDTH_RATIO: f32 = 0.55;
        if text.is_empty() {
            return crate::geometry::vec2f(0.0, font_size * line_height);
        }
        let char_width = font_size * APPROX_CHAR_WIDTH_RATIO;
        let full_width = text.chars().count() as f32 * char_width;
        if full_width <= max_width || max_width.is_infinite() || max_width <= 0.0 {
            return crate::geometry::vec2f(full_width, font_size * line_height);
        }
        let chars_per_line = (max_width / char_width).max(1.0) as usize;
        let total_chars = text.chars().count();
        let raw_lines = (total_chars + chars_per_line - 1) / chars_per_line.max(1);
        let line_count = raw_lines.max(1);
        let width = (chars_per_line as f32 * char_width).min(full_width);
        crate::geometry::vec2f(width, font_size * line_height * line_count as f32)
    }
}


#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_fire_and_forget_child_is_reaped() {
        let child = std::process::Command::new("sh")
            .arg("-c")
            .arg("exit 0")
            .spawn()
            .expect("spawn short child");
        let pid = child.id();
        reap_child(child);
        let proc_path = format!("/proc/{pid}");
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(2) {
            if !std::path::Path::new(&proc_path).exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{pid} stayed around as a zombie");
    }
}
