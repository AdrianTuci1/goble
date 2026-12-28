use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::platform::scroll_momentum::ScrollMomentum;
use crate::render::Renderer;
use winit::application::ApplicationHandler;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

/// A cursor an element asks the window to show. Elements that own a resize
/// handle request one while the pointer is over it; everything else is the
/// platform default.
///
/// There is deliberately no text/I-beam variant: the app's text fields draw
/// their own insertion caret, and a terminal pane's content is a grid with a
/// terminal cursor, not an editable text surface. Asking the window for a text
/// pointer over a terminal would put an I-beam beside the block cursor — the
/// double cursor this enum refuses to express. Terminal output therefore stays
/// on `Default`; only resize handles change the pointer.
///
/// The window applies the request only when it changes (see
/// [`WindowControl::set_cursor`]), so an element may ask every frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorKind {
    /// The platform's ordinary arrow/pointing cursor.
    #[default]
    Default,
    /// A horizontal (east-west) resize cursor, for a vertical edge that moves
    /// left and right.
    EwResize,
    /// A vertical (north-south) resize cursor, for a horizontal edge that
    /// moves up and down.
    NsResize,
}

/// The smallest inner width the window may be resized to. Matches warp-new's
/// `MIN_WINDOW_WIDTH`, so the two apps stop at the same place.
pub const MIN_WINDOW_WIDTH: f64 = 480.0;
/// The smallest inner height the window may be resized to, warp-new's
/// `MIN_WINDOW_HEIGHT`.
pub const MIN_WINDOW_HEIGHT: f64 = 400.0;

/// A handle the UI uses to request window-level changes (e.g. toggling
/// fullscreen). The winit event loop owns the real [`Window`] and installs a
/// handler here once the window is created; the app layer can safely call
/// [`WindowControl::set_fullscreen`] before/after that (no-ops until a handler
/// is installed, so it can be built without a live window).
///
/// This is how the app crate (which constructs the element tree) reaches the
/// platform window: `AppContext` carries a `WindowControl` clone.
/// One frame's native Browser request: the URL and content rect the Browser
/// tab painted, or a navigation command. The UI records it; the winit loop
/// applies it to the child WebView after paint.
#[derive(Clone, Default)]
pub struct BrowserRequest {
    pub url: String,
    pub rect: Option<RectF>,
    pub visible: bool,
    pub back: bool,
    pub forward: bool,
    pub reload: bool,
    pub frame: u64,
}

#[derive(Clone)]
pub struct WindowControl {
    inner: Rc<RefCell<Option<Box<dyn FnMut(bool)>>>>,
    /// The window's fullscreen state as the platform last reported it, shared
    /// between every clone. `None` means no window has answered yet (a tree
    /// built without one, as in tests), which is what lets a caller fall back
    /// to the app's own flag instead.
    fullscreen: Rc<Cell<Option<bool>>>,
    /// The cursor the tree last asked the window for, shared between clones so
    /// the dedupe in [`WindowControl::set_cursor`] sees every request. The
    /// window itself only hears about changes.
    cursor: Rc<Cell<CursorKind>>,
    /// The handler that applies a cursor request to the real window. Installed
    /// by the platform event loop once the window exists; `None` in a tree
    /// built without one (tests, preview tools), where requests are recorded
    /// but not applied.
    cursor_handler: Rc<RefCell<Option<Box<dyn FnMut(CursorKind)>>>>,
    /// Applies `isMovableByWindowBackground` to the real window: a split drag
    /// must not move the whole window under the pointer.
    movable_handler: Rc<RefCell<Option<Box<dyn FnMut(bool)>>>>,
    /// Starts an OS window drag (the titlebar gesture the app implements on
    /// the bar's empty surfaces, since background movability is off).
    drag_handler: Rc<RefCell<Option<Box<dyn FnMut()>>>>,
    /// Minimizes the real window (Linux/Windows custom chrome controls).
    minimize_handler: Rc<RefCell<Option<Box<dyn FnMut()>>>>,
    /// Toggles the real window's maximized state (Linux/Windows custom chrome
    /// controls and the empty-topbar double click).
    toggle_maximize_handler: Rc<RefCell<Option<Box<dyn FnMut()>>>>,
    /// The window's maximized state as the platform last reported it, shared
    /// between every clone. `None` until a window or mock answers.
    maximized: Rc<Cell<Option<bool>>>,
    /// Registered app commands (name -> callback). Rebuilt by the app layer each
    /// frame (the closures are fresh per frame); the native menu bar and the
    /// command palette dispatch into this table by name.
    pub commands: Rc<RefCell<HashMap<String, Rc<RefCell<dyn FnMut()>>>>>,
    /// 717: native Browser surface request, applied by the event loop.
    browser: Rc<RefCell<BrowserRequest>>,
    browser_frame: Rc<Cell<u64>>,
    /// 1015/1017: the page the native WebView is showing. The Wry title,
    /// navigation and favicon handlers write it; the per-frame tree reads it so
    /// a chip updates without reopening the page.
    browser_meta: Rc<RefCell<crate::platform::browser_meta::BrowserMeta>>,
    /// Set by the UI state when the Browser tab actually closes (not merely
    /// when another tab becomes active). The platform loop destroys the Wry
    /// WebView on the next sync so its renderer/network processes don't live
    /// for the rest of the app's lifetime.
    browser_close_requested: Rc<Cell<bool>>,
    /// Settings → Browser's download folder, kept in one shared cell so a
    /// Wry download handler created earlier sees later setting changes. Empty
    /// keeps Wry's own Downloads folder.
    browser_download_dir: Rc<RefCell<String>>,
    /// The active conversation's live Browser URL cell, installed by the root
    /// view. When the WebView commits an in-page navigation (link click,
    /// redirect, back/forward), the platform loop writes the committed URL
    /// here so the address bar and saved conversation state follow the page.
    browser_url: Rc<RefCell<Option<Rc<RefCell<String>>>>>,
    /// The app's guarded external opener (the same one the Browser topbar's
    /// Open external control uses), installed by the root view so a page's
    /// `target=_blank`/`window.open` opens in the system browser instead of a
    /// second unmanaged WebView.
    external_open_handler: Rc<RefCell<Option<Box<dyn FnMut(&str)>>>>,
    /// A close requested by the tree itself (for example a remote SSH window
    /// whose Stop SSH Server action finished stopping the remote process). The
    /// platform event loop exits on the next frame/event tick.
    close_requested: Rc<Cell<bool>>,
    /// Whether the real window currently has OS keyboard focus, as reported by
    /// winit's `WindowEvent::Focused`. Shared with the app state so agent
    /// notifications can suppress the visible conversation. A headless tree
    /// (tests/previews with no window) starts focused, so the focused
    /// conversation is suppressed unless a test explicitly unfocuses it.
    focused: Rc<Cell<bool>>,
    /// Set when a notification click asked the window to come to the front;
    /// the platform event loop consumes it and calls `focus_window`.
    activate_requested: Rc<Cell<bool>>,
}

impl Default for WindowControl {
    fn default() -> Self {
        Self {
            inner: Rc::default(),
            fullscreen: Rc::default(),
            cursor: Rc::default(),
            cursor_handler: Rc::default(),
            movable_handler: Rc::default(),
            drag_handler: Rc::default(),
            minimize_handler: Rc::default(),
            toggle_maximize_handler: Rc::default(),
            maximized: Rc::default(),
            commands: Rc::default(),
            browser: Rc::default(),
            browser_frame: Rc::default(),
            browser_meta: Rc::default(),
            browser_close_requested: Rc::default(),
            browser_download_dir: Rc::default(),
            browser_url: Rc::default(),
            external_open_handler: Rc::default(),
            close_requested: Rc::default(),
            focused: Rc::new(Cell::new(true)),
            activate_requested: Rc::new(Cell::new(false)),
        }
    }
}

impl WindowControl {
    /// Request the window to enter (`true`) or leave (`false`) fullscreen.
    /// No-op on the window until the event loop has created it and installed a
    /// handler via [`WindowControl::install`]; the request itself is recorded
    /// either way, so a tree built before the window exists still reads it back.
    pub fn set_fullscreen(&self, fullscreen: bool) {
        self.fullscreen.set(Some(fullscreen));
        if let Some(handler) = self.inner.borrow_mut().as_mut() {
            handler(fullscreen);
        }
    }

    /// Record the state the real window is in, as the platform reports it each
    /// frame. The event loop calls this so a fullscreen entered another way —
    /// macOS's green button, the window being restored by the OS — is seen too.
    pub fn note_window_fullscreen(&self, fullscreen: bool) {
        self.fullscreen.set(Some(fullscreen));
    }

    /// The window's fullscreen state as last reported, or `None` when no window
    /// has reported one (nothing has been requested and no frame has run).
    pub fn window_fullscreen(&self) -> Option<bool> {
        self.fullscreen.get()
    }

    /// Whether the window is full screen. A plain shared-cell read: the topbar
    /// asks once per frame, so it must not talk to the window or take a lock.
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.get().unwrap_or(false)
    }

    /// Install a handler that applies fullscreen state to a real window. Called
    /// by the platform event loop once the window exists.
    pub fn install<F: FnMut(bool) + 'static>(&self, handler: F) {
        *self.inner.borrow_mut() = Some(Box::new(handler));
    }

    /// Ask the window whether dragging its background moves it. A split handle
    /// turns this off for the duration of the drag so the gesture resizes the
    /// split instead of repositioning the window.
    pub fn set_window_movable(&self, movable: bool) {
        if let Some(handler) = self.movable_handler.borrow_mut().as_mut() {
            handler(movable);
        }
    }

    /// Install the handler that applies background-movability to the window.
    pub fn install_movable<F: FnMut(bool) + 'static>(&self, handler: F) {
        *self.movable_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Begin the native window-drag gesture from the bar's empty surface.
    pub fn start_window_drag(&self) {
        if let Some(handler) = self.drag_handler.borrow_mut().as_mut() {
            handler();
        }
    }

    /// Install the handler that performs the native window drag.
    pub fn install_drag<F: FnMut() + 'static>(&self, handler: F) {
        *self.drag_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Minimize the real window. No-op until the platform event loop installs
    /// a handler (a headless tree still compiles and can install a mock).
    pub fn minimize(&self) {
        if let Some(handler) = self.minimize_handler.borrow_mut().as_mut() {
            handler();
        }
    }

    /// Install the handler that minimizes the real window.
    pub fn install_minimize<F: FnMut() + 'static>(&self, handler: F) {
        *self.minimize_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Toggle the real window between maximized and restored. No-op until the
    /// platform event loop installs a handler (tests can install a mock).
    pub fn toggle_maximize(&self) {
        if let Some(handler) = self.toggle_maximize_handler.borrow_mut().as_mut() {
            handler();
        }
    }

    /// Install the handler that toggles the real window's maximized state.
    pub fn install_toggle_maximize<F: FnMut() + 'static>(&self, handler: F) {
        *self.toggle_maximize_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Record the real window's maximized state, as the platform reports it
    /// each frame. Also used by tests/mocks to drive the maximize/restore
    /// control's icon and label.
    pub fn note_window_maximized(&self, maximized: bool) {
        self.maximized.set(Some(maximized));
    }

    /// The window's maximized state as last reported, or `None` when no window
    /// has answered yet.
    pub fn window_maximized(&self) -> Option<bool> {
        self.maximized.get()
    }

    /// Whether the window is maximized. A plain shared-cell read, like
    /// [`WindowControl::is_fullscreen`].
    pub fn is_maximized(&self) -> bool {
        self.maximized.get().unwrap_or(false)
    }

    /// Ask the window to show `kind`. Repeated requests for the cursor it is
    /// already showing are dropped, so an element may call this every frame
    /// (which is what makes hover tracking cheap): the window is told only when
    /// the cursor actually changes.
    ///
    /// No-op on the window until the event loop has installed a handler via
    /// [`WindowControl::install_cursor`]; the request is recorded either way, so
    /// a tree built before the window exists still reads it back.
    /// Begin a frame: requests not refreshed by the Browser tab this frame
    /// are hidden by the event loop.
    pub fn begin_browser_frame(&self) -> u64 {
        let next = self.browser_frame.get().wrapping_add(1);
        self.browser_frame.set(next);
        next
    }

    /// The Browser tab painted its native viewport at `rect`.
    pub fn show_browser(&self, url: &str, rect: RectF) {
        let mut request = self.browser.borrow_mut();
        request.url = url.to_string();
        request.rect = Some(rect);
        request.visible = true;
        request.frame = self.browser_frame.get();
    }

    /// Navigation commands from the Browser chrome.
    pub fn browser_back(&self) {
        self.browser.borrow_mut().back = true;
    }
    pub fn browser_forward(&self) {
        self.browser.borrow_mut().forward = true;
    }
    pub fn browser_reload(&self) {
        self.browser.borrow_mut().reload = true;
    }
    /// The shared live page record: title, committed URL and favicon. Cloned
    /// by the UI state so the Wry handlers and the element tree see one value.
    pub fn browser_meta_handle(&self) -> Rc<RefCell<crate::platform::browser_meta::BrowserMeta>> {
        self.browser_meta.clone()
    }

    /// A shared cell the UI state sets when its Browser tab closes, so the
    /// event loop knows to destroy the native WebView instead of only hiding
    /// it. Returns the cell for state construction (the same shared handle as
    /// `browser_meta_handle`).
    pub fn browser_close_handle(&self) -> Rc<Cell<bool>> {
        self.browser_close_requested.clone()
    }

    /// Ask the platform loop to destroy the native Browser WebView on its next
    /// sync, freeing the renderer and network processes.
    pub fn request_browser_close(&self) {
        self.browser_close_requested.set(true);
    }

    /// Consume a pending Browser-close signal. Called once per frame by the
    /// platform loop.
    pub fn take_browser_close(&self) -> bool {
        self.browser_close_requested.replace(false)
    }

    /// Set the folder built-in Browser downloads save to. An empty value
    /// leaves Wry's own Downloads folder in place.
    pub fn set_browser_download_dir(&self, dir: &str) {
        let mut current = self.browser_download_dir.borrow_mut();
        if current.as_str() != dir {
            *current = dir.to_string();
        }
    }

    /// The configured Browser download folder. Empty means the WebView
    /// default.
    pub fn browser_download_dir(&self) -> String {
        self.browser_download_dir.borrow().clone()
    }

    /// Shared handle the Wry download-start handler reads on each download.
    pub fn browser_download_dir_handle(&self) -> Rc<RefCell<String>> {
        self.browser_download_dir.clone()
    }

    /// Register the per-conversation live Browser URL cell so a WebView
    /// commit can update it without rebuilding the tree around an old URL.
    pub fn install_browser_url(&self, url: Rc<RefCell<String>>) {
        *self.browser_url.borrow_mut() = Some(url);
    }

    /// Install the app's guarded external-URL opener for page popups/new
    /// windows (`target=_blank`, `window.open`).
    pub fn install_external_open<F: FnMut(&str) + 'static>(&self, handler: F) {
        *self.external_open_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Hand a page-requested URL to the app's external opener. Answers `false`
    /// when no opener was installed (a headless tree or preview).
    pub fn open_external(&self, url: &str) -> bool {
        if let Some(handler) = self.external_open_handler.borrow_mut().as_mut() {
            handler(url);
            true
        } else {
            false
        }
    }

    /// The platform WebView was created successfully.
    pub fn note_browser_available(&self) {
        self.browser_meta.borrow_mut().mark_native_available();
    }

    /// The platform WebView could not be created; `reason` is the honest
    /// runtime explanation the Browser tab shows instead of the page.
    pub fn note_browser_unavailable(&self, reason: impl Into<String>) {
        self.browser_meta
            .borrow_mut()
            .mark_native_unavailable(reason);
    }

    /// Reset the runtime status when the Browser tab closes and destroys its
    /// WebView, so reopening tries a fresh creation.
    pub fn clear_browser_status(&self) {
        self.browser_meta.borrow_mut().clear_native_status();
    }

    /// 1015: the page reported a new document title.
    pub fn note_browser_title(&self, title: &str) {
        self.browser_meta.borrow_mut().set_title(title);
    }

    /// 1015: the page reported a committed URL (navigation/redirect/SPA
    /// route) for the shared page metadata record.
    pub fn note_browser_page(&self, url: &str) {
        self.browser_meta.borrow_mut().note_page_url(url);
    }

    /// The WebView's committed URL changed during use (link click, redirect,
    /// history move, SPA route). Update both the shared page record and the
    /// installed live URL cell so the address bar follows the page without
    /// looking like a fresh typed navigation.
    pub fn note_browser_committed(&self, url: &str) {
        let url = url.trim();
        if url.is_empty() {
            return;
        }
        self.browser_meta.borrow_mut().note_page_url(url);
        let handle = self.browser_url.borrow().clone();
        if let Some(handle) = handle {
            let changed = handle.borrow().as_str() != url;
            if changed {
                *handle.borrow_mut() = url.to_string();
            }
        }
    }

    /// 1017: the page's favicon script posted its icon over IPC.
    pub fn note_browser_ipc(&self, payload: &str, frame_url: &str) {
        crate::platform::browser_meta::apply_favicon_ipc(
            &mut self.browser_meta.borrow_mut(),
            payload,
            frame_url,
        );
    }

    /// The platform WebView's history availability changed. The Browser
    /// topbar reads it from the shared page record, so Back/Forward can be
    /// disabled exactly when Wry says there is nowhere to go.
    pub fn note_browser_history(&self, can_go_back: bool, can_go_forward: bool) {
        let mut meta = self.browser_meta.borrow_mut();
        meta.can_go_back = can_go_back;
        meta.can_go_forward = can_go_forward;
    }

    /// Take the frame's request and clear one-shot navigation flags.
    pub fn take_browser_request(&self) -> BrowserRequest {
        let mut request = self.browser.borrow_mut();
        let mut taken = request.clone();
        // The Browser tab only records a request while it is the painted
        // surface; a stale request from the previous tab must hide the native
        // view rather than leave it floating over another tab.
        if taken.frame != self.browser_frame.get() {
            taken.visible = false;
            taken.rect = None;
        }
        request.back = false;
        request.forward = false;
        request.reload = false;
        taken
    }

    pub fn set_cursor(&self, kind: CursorKind) {
        if self.cursor.get() == kind {
            return;
        }
        self.cursor.set(kind);
        if let Some(handler) = self.cursor_handler.borrow_mut().as_mut() {
            handler(kind);
        }
    }

    /// The cursor the tree last asked for. `CursorKind::Default` until anything
    /// asks for another one.
    pub fn cursor(&self) -> CursorKind {
        self.cursor.get()
    }

    /// Install the handler that applies cursor requests to a real window.
    /// Called by the platform event loop once the window exists.
    pub fn install_cursor<F: FnMut(CursorKind) + 'static>(&self, handler: F) {
        *self.cursor_handler.borrow_mut() = Some(Box::new(handler));
    }

    /// Ask this window to close after the current frame. Unlike dropping the
    /// tree this lets the caller finish cleanup (e.g. stop a remote server)
    /// before the event loop exits.
    pub fn request_close(&self) {
        self.close_requested.set(true);
    }

    /// Record the window's OS focus state (winit `WindowEvent::Focused`).
    pub fn note_window_focused(&self, focused: bool) {
        self.focused.set(focused);
    }

    /// Whether the window currently has OS focus. A tree with no window
    /// (tests/previews) reads `true`, the product default for the focused
    /// conversation.
    pub fn is_window_focused(&self) -> bool {
        self.focused.get()
    }

    /// Shared focus cell for app state that needs to observe focus changes
    /// without waiting for a frame (agent notifications).
    pub fn focused_handle(&self) -> Rc<Cell<bool>> {
        Rc::clone(&self.focused)
    }

    /// Ask the platform loop to bring the window to the front on its next
    /// tick (used when an OS notification is clicked).
    pub fn request_activate(&self) {
        self.activate_requested.set(true);
    }

    /// Consume a pending activation request.
    pub fn take_activate_request(&self) -> bool {
        self.activate_requested.replace(false)
    }

    /// Whether the tree asked this window to close.
    pub fn close_requested(&self) -> bool {
        self.close_requested.get()
    }

    /// Invoke a registered command by name (e.g. a menu item or the command
    /// palette). No-op if no callback is registered for that name.
    pub fn run_command(&self, name: &str) {
        if let Some(cb) = self.commands.borrow().get(name) {
            (cb.borrow_mut())();
        }
    }
}

/// Whole-app zoom clamps, so a runaway Cmd+Plus never collapses the UI.
pub const ZOOM_MIN: f32 = 0.5;
pub const ZOOM_MAX: f32 = 2.0;
pub const ZOOM_STEP: f32 = 0.1;

/// The frame interval while something is animating (a live turn, a command
/// still printing): roughly the display's own rate.
const ACTIVE_FRAME: std::time::Duration = std::time::Duration::from_millis(16);
/// The idle heartbeat. The tree is rebuilt from app state that background
/// threads also write (the daemon's event bus, a pty's output), so an otherwise
/// idle window still wakes this often to notice a change nobody announced.
const IDLE_FRAME: std::time::Duration = std::time::Duration::from_millis(250);

/// How far one wheel notch travels. Winit reports a notch as a line, and
/// warp-new converts the same line at 40 points, which is what makes a wheel
/// cross a code review at a comparable pace here.
const PIXELS_PER_WHEEL_LINE: f32 = 40.0;

/// Clamp a zoom value into `[ZOOM_MIN, ZOOM_MAX]`.
pub fn clamp_zoom(zoom: f32) -> f32 {
    zoom.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Apply the whole-app zoom to the device-pixel-ratio: the render scale used to
/// lay out (in logical points) and paint. At `zoom > 1` the logical viewport
/// shrinks while the paint scale grows, so everything (fonts included) appears
/// larger.
pub fn render_scale_for(scale: f64, zoom: f32) -> f64 {
    scale * clamp_zoom(zoom) as f64
}

/// The logical size corresponding to `px` physical pixels at `scale`/`zoom`.
pub fn logical_dim(px: u32, scale: f64, zoom: f32) -> f32 {
    px as f32 / render_scale_for(scale, zoom) as f32
}

/// Adjust a zoom value by `delta` (steps), clamped. Returns the new value.
fn adjust_zoom(current: f32, delta: f32) -> f32 {
    clamp_zoom(current + delta)
}

/// The outer resize grab band of a borderless (Linux/Windows) window, in
/// logical points. Matches the pane/sidebar handle half-widths and keeps the
/// topbar controls (which start past a 10 pt leading inset) clear.
const BORDERLESS_RESIZE_EDGE: f32 = 5.0;
/// The general chrome row's height. The far-right Windows/Linux window
/// controls sit flush to the trailing edge for this band, so the trailing
/// resize edge below the row yields to their clicks; the top edge still
/// resizes the top-right corner in the quiet band above the buttons.
const BORDERLESS_TOPBAR_HEIGHT: f32 = 44.0;

/// Which edge/corner of a borderless window the pointer is on, if any.
///
/// `position` and `size` are logical layout points (zoomed). The trailing edge
/// inside the topbar's control buttons band is deliberately not a resize
/// target so a click on Close cannot be swallowed by a resize gesture.
fn borderless_resize_direction_at(
    position: Vector2F,
    size: Vector2F,
) -> Option<winit::window::ResizeDirection> {
    use winit::window::ResizeDirection;
    if size.x <= 0.0 || size.y <= 0.0 {
        return None;
    }
    let edge = BORDERLESS_RESIZE_EDGE.min(size.x / 2.0).min(size.y / 2.0);
    let near_left = position.x <= edge;
    let near_right = position.x >= size.x - edge;
    let near_top = position.y <= edge;
    let near_bottom = position.y >= size.y - edge;
    // The right edge under the topbar's window-control buttons belongs to the
    // buttons, not to a resize gesture. The top edge still owns the corner
    // above them.
    let right_blocked = near_right && !near_top && position.y < BORDERLESS_TOPBAR_HEIGHT;
    let near_right = near_right && !right_blocked;
    match (near_top, near_bottom, near_left, near_right) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (true, _, _, true) => Some(ResizeDirection::NorthEast),
        (_, true, true, _) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, _, _, _) => Some(ResizeDirection::North),
        (_, true, _, _) => Some(ResizeDirection::South),
        (_, _, true, _) => Some(ResizeDirection::West),
        (_, _, _, true) => Some(ResizeDirection::East),
        _ => None,
    }
}

pub fn run_with_root(
    root: Box<dyn Element>,
    app_context: Rc<RefCell<AppContext>>,
) -> anyhow::Result<()> {
    // macOS: the application menu entry is titled from the process name, so it
    // has to be right before AppKit exists to build the menu bar.
    #[cfg(target_os = "macos")]
    crate::platform::mac::menus::prepare_app_name();

    // Wry's Linux child WebView is X11-only (Wayland gets
    // `UnsupportedWindowHandle`). When the webview feature is compiled in and
    // an X display exists (a native X11 session or a Wayland desktop with
    // XWayland), force winit onto X11 so the WebView can attach. A pure
    // Wayland session with no DISPLAY keeps the native backend and the Browser
    // tab reports the honest unavailable state.
    #[cfg(all(target_os = "linux", feature = "webview"))]
    let event_loop = {
        use winit::platform::x11::EventLoopBuilderExtX11;
        let mut builder = EventLoop::builder();
        if std::env::var_os("DISPLAY").is_some() {
            builder.with_x11();
        }
        builder.build()?
    };
    #[cfg(not(all(target_os = "linux", feature = "webview")))]
    let event_loop = EventLoop::new()?;
    let mut app = App {
        window: None,
        surface_state: None,
        root,
        app_context,
        cursor_position: vec2f(0.0, 0.0),
        cursor_inside: false,
        modifiers: winit::event::Modifiers::default(),
        scroll_momentum: ScrollMomentum::default(),
        next_frame: std::time::Instant::now(),
        press_run: None,
        browser: NativeBrowser::default(),
    };
    event_loop.run_app(&mut app)?;
    // The window is gone; make sure the child WebView is dropped before the
    // app's cleanup runs and the process exits (normal quit and update exit).
    app.browser.destroy();
    Ok(())
}

/// A run of presses on one point, the way the app's workspace tabs count one:
/// the count is read on the press, so holding a press does not eat the window
/// between two of them, and the gesture is reported when the button comes back
/// up.
#[derive(Clone, Copy)]
struct PressRun {
    at: std::time::Instant,
    position: Vector2F,
    count: u32,
}

/// Whether two points are close enough to be one press: the slop a double click
/// tolerates between its two presses.
fn near(a: Vector2F, b: Vector2F) -> bool {
    (a.x - b.x).abs() <= crate::event::MULTI_CLICK_SLOP
        && (a.y - b.y).abs() <= crate::event::MULTI_CLICK_SLOP
}

/// Count `position` as a press and note how many presses in a row this is. The
/// point is part of the run, so two presses on different rows are not a double
/// click.
fn count_press(run: &mut Option<PressRun>, position: Vector2F, button: u32) {
    if button != crate::event::BUTTON_PRIMARY {
        return;
    }
    let now = std::time::Instant::now();
    let count = run
        .filter(|run| {
            near(run.position, position)
                && now.saturating_duration_since(run.at) <= crate::event::MULTI_CLICK_INTERVAL
        })
        .map_or(1, |run| (run.count + 1).min(2));
    *run = Some(PressRun {
        at: now,
        position,
        count,
    });
}

/// The double click a release completes, if it completes one: the second press
/// of a run, released on the point it was pressed at. The run is spent once the
/// gesture is reported, so a third press starts a new one, and a drag away from
/// the press is no double click.
fn end_press(
    run: &mut Option<PressRun>,
    position: Vector2F,
    button: u32,
) -> Option<DispatchedEvent> {
    if button != crate::event::BUTTON_PRIMARY {
        return None;
    }
    let press = (*run)?;
    if press.count < 2 || !near(press.position, position) {
        return None;
    }
    *run = None;
    Some(DispatchedEvent::MouseDoubleClick { position, button })
}

#[cfg(feature = "webview")]
#[derive(Default)]
struct NativeBrowser {
    webview: Option<wry::WebView>,
    url: String,
    /// Whether a page load is in flight (`Started` until `Finished`). URL
    /// polling waits for the load to settle so a stale URL cannot look like a
    /// new navigation and restore the previous page.
    loading: Rc<Cell<bool>>,
    /// The URL whose WebView creation already failed. Avoids retrying (and
    /// re-logging) every frame while the tab is visible; a new URL or a tab
    /// reopen clears it and tries again.
    failed_url: Option<String>,
}

/// Without the native webview feature the Browser tab keeps its honest
/// unsupported surface: there is no child view to attach.
#[cfg(not(feature = "webview"))]
#[derive(Default)]
struct NativeBrowser {
    url: String,
}

#[cfg(not(feature = "webview"))]
impl NativeBrowser {
    fn sync(
        &mut self,
        _window: &Window,
        _request: &BrowserRequest,
        control: &WindowControl,
        _render_scale: f64,
    ) {
        // There is no child WebView in this build; consume the close signal so
        // it cannot outlive the tab that requested it.
        let _ = control.take_browser_close();
    }

    fn destroy(&mut self) {}
}

/// Injected into every page the Browser tab loads. It reports the page's
/// favicon, and keeps watching the head so a SPA that swaps its icon or route
/// reports the replacement without a reload.
#[cfg(feature = "webview")]
const FAVICON_SCRIPT: &str = r#"
(function () {
  if (window.__gobleFaviconInstalled) return;
  window.__gobleFaviconInstalled = true;
  var lastKey = '';
  var timer = 0;
  function iconHref() {
    var selectors = [
      'link[rel~="icon"]',
      'link[rel="shortcut icon"]',
      'link[rel="apple-touch-icon"]',
      'link[rel="apple-touch-icon-precomposed"]'
    ];
    for (var i = 0; i < selectors.length; i++) {
      var el = document.querySelector(selectors[i]);
      if (el && el.href) return el.href;
    }
    return null;
  }
  function fallbackHref() {
    try { return new URL('/favicon.ico', location.href).href; } catch (e) { return ''; }
  }
  function post(data, icon) {
    try {
      window.ipc.postMessage(JSON.stringify({
        kind: 'favicon',
        page: location.href,
        icon: icon || '',
        data: data
      }));
    } catch (e) {}
  }
  function readBlob(blob, icon) {
    var reader = new FileReader();
    reader.onloadend = function () { post(reader.result, icon); };
    reader.readAsDataURL(blob);
  }
  function fetchIcon(href) {
    fetch(href, { credentials: 'omit' }).then(function (response) {
      if (!response.ok) throw new Error('favicon status');
      return response.blob();
    }).then(function (blob) {
      readBlob(blob, href);
    }).catch(function () {
      var fallback = fallbackHref();
      if (!fallback || fallback === href) { post(null, href); return; }
      fetch(fallback, { credentials: 'omit' }).then(function (response) {
        if (!response.ok) throw new Error('favicon status');
        return response.blob();
      }).then(function (blob) {
        readBlob(blob, fallback);
      }).catch(function () { post(null, href); });
    });
  }
  function check() {
    var href = iconHref() || fallbackHref();
    if (!href) return;
    var key = href + '|' + location.href;
    if (key === lastKey) return;
    lastKey = key;
    fetchIcon(href);
  }
  function scheduled() {
    if (timer) clearTimeout(timer);
    timer = setTimeout(check, 150);
  }
  if (document.readyState === 'complete') check();
  else window.addEventListener('load', check);
  try {
    new MutationObserver(scheduled).observe(document.documentElement, {
      childList: true, subtree: true,
      attributes: true, attributeFilter: ['href', 'rel']
    });
  } catch (e) {}
})();
"#;

/// Convert the Browser tab's logical layout rect into Wry's coordinate space.
///
/// Layout works in app-logical points (already divided by the display scale
/// and the whole-app zoom), while Wry places the child view in physical
/// pixels and divides by the display scale itself. Passing the physical rect
/// computed from `render_scale = display_scale * zoom` keeps the composited
/// page edge-to-edge with the painted tab at every zoom and HiDPI scale.
#[cfg(feature = "webview")]
fn wry_bounds(rect: RectF, render_scale: f64) -> wry::Rect {
    let position = winit::dpi::PhysicalPosition::new(
        rect.min_x() as f64 * render_scale,
        rect.min_y() as f64 * render_scale,
    );
    let size = winit::dpi::PhysicalSize::new(
        (rect.width() as f64 * render_scale).max(1.0),
        (rect.height() as f64 * render_scale).max(1.0),
    );
    wry::Rect {
        position: position.into(),
        size: size.into(),
    }
}

/// Turn a Wry creation error into the honest Browser-tab explanation. The
/// common runtime absence on Windows is the WebView2 Evergreen Runtime; on
/// Linux Wry's child view is X11-only (XWayland counts) and needs GTK 3 +
/// WebKitGTK 4.1.
#[cfg(feature = "webview")]
fn browser_unavailable_reason(error: &wry::Error) -> String {
    let raw = error.to_string();
    let lower = raw.to_ascii_lowercase();
    if cfg!(target_os = "windows") && lower.contains("webview2") {
        return "WebView2 Runtime is not installed or failed to start. Install the Microsoft Edge WebView2 Evergreen Runtime and reopen the Browser tab.".to_string();
    }
    if cfg!(target_os = "linux") {
        if matches!(error, wry::Error::UnsupportedWindowHandle) {
            return "The native web view needs an X11 window; this session has no X11/XWayland display available. Start Goble with DISPLAY pointing at X11 or XWayland.".to_string();
        }
        if lower.contains("x11 display") {
            return "The native web view could not connect to an X11 display. Check DISPLAY and that GTK 3 + WebKitGTK 4.1 are installed.".to_string();
        }
        return format!(
            "The Linux web view could not be created: {raw}. GTK 3 and WebKitGTK 4.1 (libgtk-3-0, libwebkit2gtk-4.1-0) must be installed, and the window must use X11/XWayland."
        );
    }
    if cfg!(target_os = "macos") {
        return format!("The WKWebView could not be created: {raw}");
    }
    format!("The platform web view could not be created: {raw}")
}

#[cfg(feature = "webview")]
impl NativeBrowser {
    /// Destroy the child WebView and its renderer/network processes. The next
    /// visible Browser request builds a fresh one from the current URL.
    fn destroy(&mut self) {
        if let Some(webview) = self.webview.take() {
            let _ = webview.set_visible(false);
            drop(webview);
        }
        self.url.clear();
        self.loading.set(false);
        self.failed_url = None;
    }

    fn sync(
        &mut self,
        window: &Window,
        request: &BrowserRequest,
        control: &WindowControl,
        render_scale: f64,
    ) {
        if control.take_browser_close() {
            self.destroy();
            control.clear_browser_status();
        }
        let Some(rect) = request.rect.filter(|_| request.visible) else {
            if let Some(webview) = self.webview.as_ref() {
                let _ = webview.set_visible(false);
            }
            return;
        };
        // A failed creation is remembered for that URL only: navigating to a
        // new URL (or reopening the tab) tries again, while repainting the
        // same page does not hammer the missing runtime every frame.
        if self.failed_url.as_deref() != Some(request.url.as_str()) {
            self.failed_url = None;
        }
        if self.webview.is_none() && self.failed_url.is_some() {
            return;
        }
        if self.webview.is_none() {
            // 1015/1017: the page's own events feed the shared record. The
            // title handler is the platform's document-title notification, so
            // it also catches a SPA that changes `document.title`; the favicon
            // script posts the page's icon from inside the page, where the
            // browser's cookies and TLS already apply.
            let title_control = control.clone();
            let load_control = control.clone();
            let ipc_control = control.clone();
            let external_control = control.clone();
            let loading_flag = self.loading.clone();
            let download_dir = control.browser_download_dir_handle();
            let builder = wry::WebViewBuilder::new()
                .with_url(&request.url)
                .with_bounds(wry_bounds(rect, render_scale))
                .with_document_title_changed_handler(move |title| {
                    title_control.note_browser_title(&title);
                })
                .with_on_page_load_handler(move |event, url| match event {
                    wry::PageLoadEvent::Started => {
                        loading_flag.set(true);
                        load_control.note_browser_page(&url);
                    }
                    wry::PageLoadEvent::Finished => {
                        loading_flag.set(false);
                    }
                })
                .with_ipc_handler(move |ipc_request: wry::http::Request<String>| {
                    let frame_url = ipc_request.uri().to_string();
                    ipc_control.note_browser_ipc(ipc_request.body(), &frame_url);
                })
                .with_initialization_script(FAVICON_SCRIPT)
                .with_download_started_handler(move |url, path| {
                    let configured = download_dir.borrow().clone();
                    match crate::platform::browser_download::resolve_download_destination(
                        &configured,
                        path,
                        &url,
                    ) {
                        Some(destination) => {
                            *path = destination;
                            true
                        }
                        None => {
                            log::warn!("browser download refused for {url}: no file name");
                            false
                        }
                    }
                })
                .with_download_completed_handler(move |url, path, success| {
                    if success {
                        log::info!("browser download finished: {url} -> {path:?}");
                    } else {
                        log::warn!("browser download failed: {url}");
                    }
                })
                .with_new_window_req_handler(move |url, _features| {
                    // A side-panel browser has no tabbed child windows: a
                    // target=_blank/window.open link goes to the system
                    // browser through the app's guarded opener instead of a
                    // second unmanaged WebView.
                    if !external_control.open_external(&url) {
                        log::warn!("browser new-window URL has no external opener: {url}");
                    }
                    wry::NewWindowResponse::Deny
                });
            // Mark the first load in flight before Wry starts it, so a fast
            // `Finished` event can never be overwritten by a later `true`.
            self.loading.set(true);
            match builder.build_as_child(window) {
                Ok(webview) => {
                    self.url = request.url.clone();
                    self.failed_url = None;
                    control.note_browser_committed(&request.url);
                    control.note_browser_available();
                    self.webview = Some(webview);
                }
                Err(error) => {
                    let reason = browser_unavailable_reason(&error);
                    log::warn!("native Browser unavailable: {error}");
                    self.loading.set(false);
                    self.failed_url = Some(request.url.clone());
                    control.note_browser_unavailable(reason);
                    return;
                }
            }
        }
        let Some(webview) = self.webview.as_ref() else {
            return;
        };
        // 1015: a link click, redirect or SPA route can move the committed URL
        // without the address bar changing. Poll it only once the load has
        // settled, so a stale pre-navigation URL cannot masquerade as a new
        // page and undo a typed navigation.
        if !self.loading.get() {
            if let Ok(url) = webview.url() {
                if !url.is_empty() && url != self.url {
                    self.url = url.clone();
                    control.note_browser_committed(&url);
                }
            }
        }
        if request.url != self.url {
            self.url = request.url.clone();
            self.loading.set(true);
            control.note_browser_committed(&request.url);
            let _ = webview.load_url(&request.url);
        }
        if request.back {
            let _ = webview.go_back();
        }
        if request.forward {
            let _ = webview.go_forward();
        }
        if request.reload {
            let _ = webview.reload();
        }
        // 1309: real history availability from the platform WebView. A failed
        // query leaves the last known state rather than guessing a direction.
        if let Ok(can_go_back) = webview.can_go_back() {
            if let Ok(can_go_forward) = webview.can_go_forward() {
                control.note_browser_history(can_go_back, can_go_forward);
            }
        }
        let _ = webview.set_bounds(wry_bounds(rect, render_scale));
        let _ = webview.set_visible(true);
    }
}

struct App {
    window: Option<Arc<Window>>,
    surface_state: Option<SurfaceState>,
    root: Box<dyn Element>,
    app_context: Rc<RefCell<AppContext>>,
    cursor_position: Vector2F,
    cursor_inside: bool,
    modifiers: winit::event::Modifiers,
    /// The velocity of the trackpad gesture in flight and the glide a flick
    /// leaves behind, driven here because this is where the whole wheel stream
    /// (and the frames the glide runs on) is visible.
    scroll_momentum: ScrollMomentum,
    /// When the next frame is due. Input requests its own frames; this is the
    /// animation clock, and it also caps how long the window sleeps while idle.
    next_frame: std::time::Instant,
    /// The presses in a row on one point, for the double click a row answers.
    /// The element tree is rebuilt every frame, so the count lives here, where
    /// the whole press stream — and both presses of the gesture — is visible.
    press_run: Option<PressRun>,
    browser: NativeBrowser,
}

impl App {
    /// Read the real window's fullscreen state and record it on the shared
    /// [`WindowControl`], which is the only thing the element tree reads.
    ///
    /// winit tracks both routes into fullscreen: the borderless request this app
    /// makes through `set_fullscreen`, and the native one macOS enters from the
    /// green button (`windowWillEnterFullScreen:` records it, and the exit does
    /// the same), so the window's own answer covers every path. Polling it here
    /// costs one field read per frame and keeps the tree from asking the window
    /// itself — the bar is rebuilt every frame and must not do IPC.
    fn sync_window_fullscreen(&self) {
        if let Some(window) = self.window.as_ref() {
            let fullscreen = window.fullscreen().is_some();
            self.app_context
                .borrow()
                .window_control
                .note_window_fullscreen(fullscreen);
        }
    }

    /// Record the real window's maximized state on the shared
    /// [`WindowControl`], so the Linux/Windows custom maximize control draws
    /// Restore while maximized and Maximize while restored — including when
    /// the window was maximized by the OS directly.
    fn sync_window_maximized(&self) {
        if let Some(window) = self.window.as_ref() {
            let maximized = window.is_maximized();
            self.app_context
                .borrow()
                .window_control
                .note_window_maximized(maximized);
        }
    }

    /// Apply one frame of a trackpad glide: the motion the flick has travelled
    /// since the last frame goes through the tree like any other wheel event.
    ///
    /// An associated function rather than a method because the redraw arm calls
    /// it while it still holds the window handle, which borrows the app's
    /// window field: this touches only the pieces a glide needs.
    fn advance_scroll_momentum(
        momentum: &mut ScrollMomentum,
        root: &mut Box<dyn Element>,
        app_context: &Rc<RefCell<AppContext>>,
    ) {
        let Some(delta) = momentum.advance(std::time::Instant::now()) else {
            return;
        };
        let event = DispatchedEvent::Scroll {
            delta,
            precise: true,
            position: app_context.borrow().pointer_position(),
        };
        let mut event_ctx = crate::elements::EventContext;
        let app_context = app_context.borrow().clone();
        let before = app_context.scroll_moves();
        root.dispatch_event(&event, &mut event_ctx, &app_context);
        let moved = app_context.scroll_moves() != before;
        drop(app_context);
        if !moved {
            // The region under the pointer has nowhere left to go: stop instead
            // of painting frames that would look the same.
            momentum.stop();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            #[cfg(feature = "webview")]
            let _ = gtk::init();
        }
        let mut window_attributes = winit::window::WindowAttributes::default()
            .with_title("Goble")
            .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0))
            // The smallest a window may be dragged to, the same floor warp-new
            // uses: below it the topbar and a single pane stop fitting side by
            // side.
            .with_min_inner_size(winit::dpi::LogicalSize::new(
                MIN_WINDOW_WIDTH,
                MIN_WINDOW_HEIGHT,
            ));

        // macOS: use the real OS titlebar, but make it transparent so the app
        // content (topbar surface) doubles as the titlebar background. The
        // traffic lights stay real and overlay the top-left of our content.
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::WindowAttributesExtMacOS;
            window_attributes = window_attributes
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_fullsize_content_view(true);
        }

        // Linux/Windows: drop the OS titlebar/frame entirely. The app's own
        // general chrome row owns the top edge (exactly like the macOS
        // transparent titlebar), so there is no double topbar; the row's empty
        // surfaces drag the window and its borderless edges resize it (see
        // `borderless_resize_direction_at`), and the custom controls far right
        // drive minimize/maximize/close.
        #[cfg(not(target_os = "macos"))]
        {
            window_attributes = window_attributes.with_decorations(false);
        }

        let window = Arc::new(event_loop.create_window(window_attributes).unwrap());
        // IME composition (CJK input and dead-key composition on platforms that
        // deliver it through the IME) commits through `WindowEvent::Ime`, which
        // the loop routes into the focused text field as text.
        window.set_ime_allowed(true);
        // macOS keeps the native window shape: clip the content view to the
        // rounded frame so the app ends at its border radius.
        #[cfg(target_os = "macos")]
        {
            crate::platform::mac::round_window_corners(window.as_ref());
            crate::platform::mac::position_traffic_lights(window.as_ref());
        }
        let surface_state = pollster::block_on(SurfaceState::new(Arc::clone(&window))).unwrap();
        // Expose a fullscreen control to the UI: the app layer requests the real
        // window to enter/leave borderless fullscreen through
        // `AppContext::window_control`. The handler is installed now, when the
        // window first exists.
        let window_control = self.app_context.borrow().window_control.clone();
        let fullscreen_window = Arc::clone(&window);
        window_control.install(move |fullscreen: bool| {
            if fullscreen {
                fullscreen_window.set_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
            } else {
                fullscreen_window.set_fullscreen(None);
            }
        });

        // The window exists, so it can answer for its own fullscreen state from
        // now on; the frame loop keeps the record current. Recording it here
        // means the first frame reads a real answer instead of "no window".
        window_control.note_window_fullscreen(window.fullscreen().is_some());
        window_control.note_window_maximized(window.is_maximized());
        window_control.note_window_focused(window.has_focus());
        #[cfg(target_os = "macos")]
        {
            let movable_window = Arc::clone(&window);
            window_control.install_movable(move |movable| {
                crate::platform::mac::set_window_movable(&movable_window, movable);
            });
            // Background movability stays off: the bar's empty surfaces start
            // the drag themselves, so interactive handles can never move the
            // window out from under a gesture.
            crate::platform::mac::set_window_movable(window.as_ref(), false);
        }
        {
            let drag_window = Arc::clone(&window);
            window_control.install_drag(move || {
                let _ = drag_window.drag_window();
            });
        }
        // Custom chrome controls (Linux/Windows) and the empty-topbar double
        // click drive the real window's minimize/maximize state through these
        // handlers. Close uses `WindowControl::request_close`, which makes the
        // event loop exit normally so `main` runs all shutdown/telemetry/update
        // cleanup.
        {
            let minimize_window = Arc::clone(&window);
            window_control.install_minimize(move || {
                minimize_window.set_minimized(true);
            });
            let maximize_window = Arc::clone(&window);
            window_control.install_toggle_maximize(move || {
                let next = !maximize_window.is_maximized();
                maximize_window.set_maximized(next);
            });
        }

        // Expose the cursor hook the same way: an element that owns a resize
        // handle asks for a cursor, and the window applies it when it changes
        // (see `WindowControl::set_cursor`).
        let cursor_window = Arc::clone(&window);
        window_control.install_cursor(move |kind| {
            cursor_window.set_cursor(match kind {
                CursorKind::Default => winit::window::CursorIcon::Default,
                CursorKind::EwResize => winit::window::CursorIcon::EwResize,
                CursorKind::NsResize => winit::window::CursorIcon::NsResize,
            });
        });

        // macOS: install the native application menu bar (`NSMenu`), following
        // warp-new. The menu dispatches into the app command registry via
        // `WindowControl::run_command`, and adjusts the whole-app zoom.
        #[cfg(target_os = "macos")]
        {
            let ui_zoom = self.app_context.borrow().ui_zoom.clone();
            unsafe {
                crate::platform::mac::menus::install_main_menu(window_control, ui_zoom);
            }
        }

        self.window = Some(window);
        self.surface_state = Some(surface_state);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: winit::event::WindowEvent,
    ) {
        let window = match self.window.as_ref() {
            Some(w) => w,
            None => return,
        };
        if window_id != window.id() {
            return;
        }

        match event {
            winit::event::WindowEvent::CloseRequested => {
                self.browser.destroy();
                event_loop.exit();
            }
            winit::event::WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers;
                // A modifier key is reported here and nowhere else — pressing
                // Command alone sends no `KeyboardInput` — so the tree is told
                // the modifiers changed and redraws from it (the workspace tabs
                // advertise their shortcut numbers while the chord modifier is
                // held).
                let event = DispatchedEvent::Modifiers {
                    modifiers: map_modifiers(&self.modifiers),
                };
                let mut event_ctx = crate::elements::EventContext::default();
                let app_context = self.app_context.borrow().clone();
                let _ = self
                    .root
                    .dispatch_event(&event, &mut event_ctx, &app_context);
                drop(app_context);
                window.request_redraw();
            }
            winit::event::WindowEvent::Resized(new_size) => {
                if let Some(surface_state) = self.surface_state.as_mut() {
                    surface_state.resize(new_size.width, new_size.height);
                }
                #[cfg(target_os = "macos")]
                {
                    crate::platform::mac::position_traffic_lights(window);
                    // AppKit can re-enable background movement when the window
                    // is ordered/resized; keep it off every frame so a split
                    // drag can never turn into a window drag.
                    crate::platform::mac::set_window_movable(window, false);
                }
                window.request_redraw();
            }
            winit::event::WindowEvent::RedrawRequested => {
                if self.app_context.borrow().window_control.close_requested() {
                    self.browser.destroy();
                    event_loop.exit();
                    return;
                }
                // AppKit lays the standard buttons out again when the window is
                // ordered in, so enforce the reference position every frame
                // (three frame writes, cheap) instead of only at creation.
                #[cfg(target_os = "macos")]
                {
                    crate::platform::mac::position_traffic_lights(window);
                    // AppKit can re-enable background movement when the window
                    // is ordered/resized; keep it off every frame so a split
                    // drag can never turn into a window drag.
                    crate::platform::mac::set_window_movable(window, false);
                }
                // The window's real fullscreen state is read before the tree is
                // laid out, so this frame already draws the padding that state
                // asks for.
                self.sync_window_fullscreen();
                self.sync_window_maximized();
                // A flick from last gesture glides on these frames: the motion
                // it has travelled since the last one lands before the tree
                // lays out, so this frame paints it.
                Self::advance_scroll_momentum(
                    &mut self.scroll_momentum,
                    &mut self.root,
                    &self.app_context,
                );
                let (width, height) = self
                    .surface_state
                    .as_ref()
                    .map(|s| (s.config.width, s.config.height))
                    .unwrap_or_else(|| {
                        let size = window.inner_size();
                        (size.width, size.height)
                    });
                // Layout in logical points; the render pass scales by the device
                // pixel ratio so 1 point == `scale` physical pixels. On HiDPI
                // displays `inner_size()`/surface config are physical pixels,
                // which would otherwise shrink every element on screen. The
                // whole-app zoom factor scales both axes so everything (fonts
                // included) appears larger uniformly.
                let scale = window.scale_factor();
                let zoom = *self.app_context.borrow().ui_zoom.borrow();
                let render_scale = render_scale_for(scale, zoom);
                // The text area places its caret on the physical glyph grid the
                // renderer rasterizes at, so the frame's device-pixel ratio is
                // published before layout.
                self.app_context
                    .borrow()
                    .set_render_scale(render_scale as f32);
                let constraint = SizeConstraint::loose(vec2f(
                    logical_dim(width, scale, zoom),
                    logical_dim(height, scale, zoom),
                ));
                // Publish the logical window for the floating surfaces that
                // flip and clamp inside it (a menu deep in the tree cannot see
                // the root's constraint). The root view repeats this for hosts
                // that lay a tree out without the platform.
                self.app_context.borrow().set_window_size(constraint.max);
                let mut layout_ctx = LayoutContext::default();
                let app_context = self.app_context.borrow().clone();
                let _ = self.root.layout(constraint, &mut layout_ctx, &app_context);
                self.app_context
                    .borrow()
                    .window_control
                    .begin_browser_frame();
                let mut renderer = Renderer::new();
                {
                    let mut paint_ctx = PaintContext::new(renderer);
                    paint_ctx.cursor_position = self.cursor_position;
                    paint_ctx.cursor_inside = self.cursor_inside;
                    self.root
                        .paint(vec2f(0.0, 0.0), &mut paint_ctx, &app_context);
                    renderer = paint_ctx.renderer.take().unwrap();
                }
                {
                    let control = self.app_context.borrow().window_control.clone();
                    let request = control.take_browser_request();
                    self.browser.sync(window, &request, &control, render_scale);
                }
                if let Some(surface_state) = self.surface_state.as_mut() {
                    if let Err(e) = surface_state.render(&renderer, render_scale) {
                        log::error!("render error: {e}");
                    }
                }
            }
            winit::event::WindowEvent::CursorEntered { .. } => {
                self.cursor_inside = true;
            }
            winit::event::WindowEvent::CursorLeft { .. } => {
                self.cursor_inside = false;
                // A cursor the tree asked for (a resize strip under the
                // pointer) must not outlive the pointer leaving the window, and
                // the next frame is not guaranteed to run for a while.
                self.app_context
                    .borrow()
                    .window_control
                    .set_cursor(CursorKind::Default);
                self.app_context.borrow().clear_pointer_position();
            }
            // A terminal tells the program it hosts whether the user is looking
            // at it (mode 1004), so the focus has to reach the element tree.
            winit::event::WindowEvent::Focused(gained) => {
                self.app_context
                    .borrow()
                    .window_control
                    .note_window_focused(gained);
                let event = DispatchedEvent::Focus { gained };
                let mut event_ctx = crate::elements::EventContext::default();
                let app_context = self.app_context.borrow().clone();
                // A release that landed outside the window never reaches it:
                // a window losing the keyboard ends any press it still counts.
                if !gained {
                    app_context.pointer_down.set(false);
                }
                let _ = self
                    .root
                    .dispatch_event(&event, &mut event_ctx, &app_context);
                drop(app_context);
            }
            winit::event::WindowEvent::MouseInput { state, button, .. } => {
                let button_id = match button {
                    winit::event::MouseButton::Left => crate::event::BUTTON_PRIMARY,
                    winit::event::MouseButton::Right => crate::event::BUTTON_SECONDARY,
                    _ => 2,
                };
                let position = self.cursor_position;
                // A decoration-less window (Linux/Windows) has no OS resize
                // border, so its outer band starts a native resize gesture
                // before the press reaches the element tree. The far-right
                // topbar button band is excluded in the helper, so the custom
                // window controls keep their clicks.
                #[cfg(not(target_os = "macos"))]
                if state == winit::event::ElementState::Pressed
                    && button == winit::event::MouseButton::Left
                {
                    let zoom = *self.app_context.borrow().ui_zoom.borrow();
                    let render_scale = render_scale_for(window.scale_factor(), zoom);
                    let logical = window.inner_size().to_logical::<f64>(render_scale);
                    let size = vec2f(logical.width as f32, logical.height as f32);
                    if let Some(direction) = borderless_resize_direction_at(position, size) {
                        let _ = window.drag_resize_window(direction);
                        return;
                    }
                }
                // The press is counted here and the gesture reported on the
                // release that ends it: a row's own click has run by then, so a
                // section that opens on a click closes on the double click that
                // follows it. Both events land in this one handler, so no frame
                // draws the state between them.
                let (event, double_click) = match state {
                    winit::event::ElementState::Pressed => {
                        count_press(&mut self.press_run, position, button_id);
                        (
                            DispatchedEvent::MouseDown {
                                position,
                                button: button_id,
                            },
                            None,
                        )
                    }
                    winit::event::ElementState::Released => (
                        DispatchedEvent::MouseUp {
                            position,
                            button: button_id,
                        },
                        end_press(&mut self.press_run, position, button_id),
                    ),
                };
                let mut event_ctx = crate::elements::EventContext::default();
                let app_context = self.app_context.borrow().clone();
                // The button's state is the app's while the event is handled:
                // a field rebuilt every frame reads it to know a press that
                // started on it is still dragging.
                app_context
                    .pointer_down
                    .set(matches!(state, winit::event::ElementState::Pressed));
                let _ = self
                    .root
                    .dispatch_event(&event, &mut event_ctx, &app_context);
                if let Some(double_click) = double_click {
                    let _ = self
                        .root
                        .dispatch_event(&double_click, &mut event_ctx, &app_context);
                }
                drop(app_context);
                window.request_redraw();
            }
            winit::event::WindowEvent::CursorMoved { position, .. } => {
                // Cursor events arrive in physical pixels; convert to logical
                // (using the same zoomed render scale as layout) so hit-testing
                // against the logical-layout tree stays aligned.
                let zoom = *self.app_context.borrow().ui_zoom.borrow();
                let render_scale = render_scale_for(window.scale_factor(), zoom);
                let logical = position.to_logical::<f64>(render_scale);
                let pos = vec2f(logical.x as f32, logical.y as f32);
                self.cursor_position = pos;
                self.cursor_inside = true;
                self.app_context.borrow().set_pointer_position(pos);
                let event = DispatchedEvent::MouseMove { position: pos };
                let mut event_ctx = crate::elements::EventContext::default();
                let app_context = self.app_context.borrow().clone();
                let _ = self
                    .root
                    .dispatch_event(&event, &mut event_ctx, &app_context);
                drop(app_context);
                // Hover is read at paint time, so a pointer move needs a frame
                // of its own: without one a menu's hover tray (and any other
                // hover-only surface) would wait for the idle heartbeat.
                window.request_redraw();
            }
            winit::event::WindowEvent::MouseWheel { delta, phase, .. } => {
                let zoom = *self.app_context.borrow().ui_zoom.borrow();
                let render_scale = render_scale_for(window.scale_factor(), zoom);
                let (delta, precise) = match delta {
                    winit::event::MouseScrollDelta::LineDelta(x, y) => (
                        vec2f(x * PIXELS_PER_WHEEL_LINE, y * PIXELS_PER_WHEEL_LINE),
                        false,
                    ),
                    // Pixel deltas are physical; divide by the zoomed scale for
                    // logical px (so the scroll amount matches the layout).
                    winit::event::MouseScrollDelta::PixelDelta(p) => {
                        let logical = p.to_logical::<f64>(render_scale);
                        (vec2f(logical.x as f32, logical.y as f32), true)
                    }
                };
                // The gesture's velocity is only visible here, where the whole
                // stream arrives: it is what a trackpad flick glides on.
                let started_glide = self.scroll_momentum.track(
                    delta,
                    precise,
                    scroll_phase(phase),
                    std::time::Instant::now(),
                );
                let event = DispatchedEvent::Scroll {
                    delta,
                    precise,
                    position: Some(self.cursor_position),
                };
                let mut event_ctx = crate::elements::EventContext;
                let app_context = self.app_context.borrow().clone();
                let before = app_context.scroll_moves();
                let consumed = self
                    .root
                    .dispatch_event(&event, &mut event_ctx, &app_context);
                let moved = app_context.scroll_moves() != before;
                drop(app_context);
                if !consumed {
                    // Nothing under the pointer scrolls, so nothing can carry
                    // the glide.
                    self.scroll_momentum.stop();
                }
                // A delta that lands on a region already at its end changes
                // nothing on screen: it is consumed, but it earns no frame.
                if moved || started_glide {
                    window.request_redraw();
                }
            }
            winit::event::WindowEvent::KeyboardInput { event, .. } => {
                if let Some(key) = key_event_string(&event) {
                    // Whole-app zoom (Cmd/Ctrl+Plus/Minus/0). Handled before the
                    // tree so a focused composer cannot swallow the keys. This is
                    // the app-level zoom; on macOS it is also reachable via the
                    // native menubar's View → Zoom items (see `mac/menus.rs`).
                    let cmd =
                        self.modifiers.state().super_key() || self.modifiers.state().control_key();
                    if event.state == winit::event::ElementState::Pressed && cmd {
                        let mut applied = false;
                        {
                            let ui_zoom = self.app_context.borrow().ui_zoom.clone();
                            let mut zoom = ui_zoom.borrow_mut();
                            if key == "+" || key == "=" {
                                *zoom = adjust_zoom(*zoom, ZOOM_STEP);
                                applied = true;
                            } else if key == "-" || key == "_" {
                                *zoom = adjust_zoom(*zoom, -ZOOM_STEP);
                                applied = true;
                            } else if key == "0" {
                                *zoom = 1.0;
                                applied = true;
                            }
                        }
                        if applied {
                            window.request_redraw();
                            return;
                        }
                    }
                    let modifiers = map_modifiers(&self.modifiers);
                    let event = match event.state {
                        winit::event::ElementState::Pressed => {
                            DispatchedEvent::KeyDown { key, modifiers }
                        }
                        winit::event::ElementState::Released => {
                            DispatchedEvent::KeyUp { key, modifiers }
                        }
                    };
                    let mut event_ctx = crate::elements::EventContext::default();
                    let app_context = self.app_context.borrow().clone();
                    let _ = self
                        .root
                        .dispatch_event(&event, &mut event_ctx, &app_context);
                    drop(app_context);
                    window.request_redraw();
                }
            }
            // An IME commit is text, not a key: route the committed string to
            // whichever text field owns the keyboard. The preedit is not drawn
            // as an inline underline yet, so only the committed text lands in
            // the value (the IME still shows its own candidate window).
            winit::event::WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                if !text.is_empty() && !text.chars().any(char::is_control) {
                    let event = DispatchedEvent::KeyDown {
                        key: text,
                        modifiers: crate::event::ModifiersState::none(),
                    };
                    let mut event_ctx = crate::elements::EventContext::default();
                    let app_context = self.app_context.borrow().clone();
                    let _ = self
                        .root
                        .dispatch_event(&event, &mut event_ctx, &app_context);
                    drop(app_context);
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.app_context.borrow().window_control.close_requested() {
            self.browser.destroy();
            event_loop.exit();
            return;
        }
        if self
            .app_context
            .borrow()
            .window_control
            .take_activate_request()
        {
            if let Some(window) = self.window.as_ref() {
                window.focus_window();
            }
        }
        #[cfg(target_os = "linux")]
        {
            #[cfg(feature = "webview")]
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
        }
        // The window repaints on demand. Input events request their own frames
        // as they arrive; between them a frame is only due when something is
        // animating (a live turn, a command printing), and an idle window wakes
        // on a slow heartbeat instead of rebuilding and repainting at the
        // display's refresh rate forever.
        let now = std::time::Instant::now();
        let animating = self.scroll_momentum.is_gliding() || self.root.wants_animation();
        let interval = if animating { ACTIVE_FRAME } else { IDLE_FRAME };
        // A glide (or a streamed answer) that starts mid-heartbeat has to pull
        // the clock in: the previous frame may have scheduled the next one at
        // the idle rate, and waiting it out would be a 250ms hole in the
        // animation.
        if now >= self.next_frame || (animating && self.next_frame > now + interval) {
            if let Some(window) = self.window.as_ref() {
                window.request_redraw();
            }
            self.next_frame = now + interval;
        }
        event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(self.next_frame));
    }
}

/// Map winit's wheel phase onto the scroll momentum's own.
fn scroll_phase(phase: winit::event::TouchPhase) -> crate::platform::scroll_momentum::ScrollPhase {
    use crate::platform::scroll_momentum::ScrollPhase;
    match phase {
        winit::event::TouchPhase::Started => ScrollPhase::Began,
        winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled => ScrollPhase::Ended,
        winit::event::TouchPhase::Moved => ScrollPhase::Moved,
    }
}

/// Map winit modifier bits onto the UI [`ModifiersState`].
fn map_modifiers(modifiers: &winit::event::Modifiers) -> crate::event::ModifiersState {
    crate::event::ModifiersState {
        alt: modifiers.state().alt_key(),
        ctrl: modifiers.state().control_key(),
        command: modifiers.state().super_key(),
        shift: modifiers.state().shift_key(),
    }
}

/// Convert a winit key event to the string form used by
/// `DispatchedEvent::KeyDown`.
///
/// Named navigation/editing keys keep their symbolic names so shortcuts and
/// editing elements handle them. Printable keys use the text the OS produced:
/// `event.text` carries composed dead-key output (on Windows a dead key that
/// cannot combine produces the dead character followed by the base character)
/// and the active layout's character (including AltGr symbols), while a bare
/// dead key with no text yet yields nothing so its marker is never inserted.
fn key_event_string(event: &winit::event::KeyEvent) -> Option<String> {
    key_press_string(&event.logical_key, event.text.as_deref())
}

/// Split out from [`key_event_string`] so the conversion is testable without a
/// live window or OS event.
fn key_press_string(logical_key: &winit::keyboard::Key, text: Option<&str>) -> Option<String> {
    match logical_key {
        winit::keyboard::Key::Named(named) => named_key_string(*named).map(|key| key.to_string()),
        winit::keyboard::Key::Character(character) => {
            // The OS-composed text wins when it differs from the logical key
            // (dead-key fallback, IME-ish composition). Control characters are
            // not text; the logical character is still the key's own name.
            let composed = text.filter(|text| {
                !text.is_empty()
                    && *text != character.as_str()
                    && !text.chars().any(char::is_control)
            });
            Some(
                composed
                    .map(str::to_string)
                    .unwrap_or_else(|| character.to_string()),
            )
        }
        // `Key::Dead` (and unidentified keys) alone have no logical character.
        // If the OS produced text for the press, that text is the printable
        // result; otherwise the dead key stays pending for the next press.
        _ => text
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
            .map(str::to_string),
    }
}

/// Map a winit named key onto the symbolic string the tree handles.
fn named_key_string(named: winit::keyboard::NamedKey) -> Option<&'static str> {
    use winit::keyboard::NamedKey as Named;
    let s = match named {
        Named::Backspace => "Backspace",
        Named::Enter => "Enter",
        Named::Tab => "Tab",
        Named::Escape => "Escape",
        Named::Delete => "Delete",
        Named::ArrowLeft => "ArrowLeft",
        Named::ArrowRight => "ArrowRight",
        Named::ArrowUp => "ArrowUp",
        Named::ArrowDown => "ArrowDown",
        Named::Space => " ",
        Named::Home => "Home",
        Named::End => "End",
        Named::PageUp => "PageUp",
        Named::PageDown => "PageDown",
        Named::Insert => "Insert",
        Named::F1 => "F1",
        Named::F2 => "F2",
        Named::F3 => "F3",
        Named::F4 => "F4",
        Named::F5 => "F5",
        Named::F6 => "F6",
        Named::F7 => "F7",
        Named::F8 => "F8",
        Named::F9 => "F9",
        Named::F10 => "F10",
        Named::F11 => "F11",
        Named::F12 => "F12",
        Named::F13 => "F13",
        Named::F14 => "F14",
        Named::F15 => "F15",
        Named::F16 => "F16",
        Named::F17 => "F17",
        Named::F18 => "F18",
        Named::F19 => "F19",
        Named::F20 => "F20",
        Named::F21 => "F21",
        Named::F22 => "F22",
        Named::F23 => "F23",
        Named::F24 => "F24",
        Named::F25 => "F25",
        Named::F26 => "F26",
        Named::F27 => "F27",
        Named::F28 => "F28",
        Named::F29 => "F29",
        Named::F30 => "F30",
        Named::F31 => "F31",
        Named::F32 => "F32",
        Named::F33 => "F33",
        Named::F34 => "F34",
        Named::F35 => "F35",
        _ => return None,
    };
    Some(s)
}

struct SurfaceState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    engine: crate::platform::wgpu_render_engine::WgpuRenderEngine,
}

impl SurfaceState {
    async fn new(window: Arc<winit::window::Window>) -> anyhow::Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..Default::default()
        });
        let surface = instance.create_surface(Arc::clone(&window))?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .map_err(|_| anyhow::anyhow!("no wgpu adapter"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                label: Some("goble-ui device"),
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
            })
            .await?;
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or_else(|| anyhow::anyhow!("no surface config"))?;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        let engine = crate::platform::wgpu_render_engine::WgpuRenderEngine::new(
            &device,
            &queue,
            config.format,
        );
        Ok(Self {
            surface,
            device,
            queue,
            config,
            engine,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.config.width = width.max(1);
        self.config.height = height.max(1);
        self.surface.configure(&self.device, &self.config);
    }

    fn render(&mut self, renderer: &Renderer, scale: f64) -> anyhow::Result<()> {
        let output = self.surface.get_current_texture()?;
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.engine.render(
            &self.device,
            &self.queue,
            &view,
            (self.config.width, self.config.height),
            renderer,
            scale as f32,
        );
        output.present();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_respects_min_and_max_clamp() {
        assert_eq!(clamp_zoom(0.1), ZOOM_MIN);
        assert_eq!(clamp_zoom(2.4), ZOOM_MAX);
        assert_eq!(clamp_zoom(1.0), 1.0);
    }

    #[test]
    fn render_scale_scales_by_zoom() {
        assert_eq!(render_scale_for(2.0, 1.0), 2.0);
        assert!((render_scale_for(2.0, 2.0) - 4.0).abs() < 1e-6);
        assert!((render_scale_for(2.0, 0.5) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn logical_dim_shrinks_as_zoom_grows() {
        let base = logical_dim(1280, 2.0, 1.0);
        let zoomed = logical_dim(1280, 2.0, 2.0);
        assert!(zoomed < base);
        assert!((zoomed - base / 2.0).abs() < 1e-6);
    }

    #[test]
    fn browser_requests_are_frame_scoped_and_navigation_is_one_shot() {
        let wc = WindowControl::default();
        wc.begin_browser_frame();
        wc.show_browser("https://example.com/", rectf(10.0, 46.0, 600.0, 400.0));
        wc.browser_back();
        wc.browser_forward();
        wc.browser_reload();
        let request = wc.take_browser_request();
        assert!(request.visible);
        assert_eq!(request.url, "https://example.com/");
        assert_eq!(request.rect, Some(rectf(10.0, 46.0, 600.0, 400.0)));
        assert!(request.back && request.forward && request.reload);
        // One-shot flags clear after the frame that consumed them.
        let again = wc.take_browser_request();
        assert!(!again.back && !again.forward && !again.reload);
        // A frame in which the Browser tab did not paint hides the native
        // view instead of leaving it floating over another tab.
        wc.begin_browser_frame();
        let stale = wc.take_browser_request();
        assert!(!stale.visible);
        assert!(stale.rect.is_none());
    }

    #[test]
    fn browser_close_is_shared_and_consumed_once() {
        let wc = WindowControl::default();
        let close = wc.browser_close_handle();
        assert!(!wc.take_browser_close());
        close.set(true);
        assert!(wc.take_browser_close());
        assert!(!wc.take_browser_close());
        wc.request_browser_close();
        assert!(wc.take_browser_close());
    }

    #[test]
    fn browser_download_dir_roundtrips_through_the_shared_handle() {
        let wc = WindowControl::default();
        assert_eq!(wc.browser_download_dir(), "");
        let handle = wc.browser_download_dir_handle();
        wc.set_browser_download_dir("/tmp/goble-downloads");
        assert_eq!(wc.browser_download_dir(), "/tmp/goble-downloads");
        assert_eq!(*handle.borrow(), "/tmp/goble-downloads");
        *handle.borrow_mut() = "/tmp/other".to_string();
        assert_eq!(wc.browser_download_dir(), "/tmp/other");
    }

    #[test]
    fn external_open_uses_the_installed_handler_and_reports_when_absent() {
        let wc = WindowControl::default();
        assert!(!wc.open_external("https://example.com/"));
        let seen: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        wc.install_external_open(move |url| seen2.borrow_mut().push(url.to_string()));
        assert!(wc.open_external("https://example.com/a"));
        assert_eq!(*seen.borrow(), vec!["https://example.com/a".to_string()]);
    }

    #[test]
    fn browser_runtime_status_is_shared_with_the_ui_meta() {
        let wc = WindowControl::default();
        let meta = wc.browser_meta_handle();
        wc.note_browser_unavailable("WebView2 Runtime is not installed");
        assert!(!meta.borrow().native_available);
        assert_eq!(
            meta.borrow().unavailable_reason.as_deref(),
            Some("WebView2 Runtime is not installed")
        );
        wc.note_browser_available();
        assert!(meta.borrow().native_available);
        assert!(meta.borrow().unavailable_reason.is_none());
        wc.clear_browser_status();
        assert!(!meta.borrow().native_available);
        assert!(meta.borrow().unavailable_reason.is_none());
    }

    #[test]
    fn run_command_invokes_registered_callback() {
        let wc = WindowControl::default();
        let calls = Rc::new(RefCell::new(0i32));
        let calls2 = Rc::clone(&calls);
        wc.commands.borrow_mut().insert(
            "ping".to_string(),
            Rc::new(RefCell::new(move || {
                *calls2.borrow_mut() += 1;
            })),
        );
        wc.run_command("ping");
        wc.run_command("ping");
        assert_eq!(*calls.borrow(), 2);
        // Unknown commands are a no-op.
        wc.run_command("missing");
        assert_eq!(*calls.borrow(), 2);
    }

    #[test]
    fn fullscreen_state_is_shared_and_read_back() {
        let wc = WindowControl::default();
        assert_eq!(
            wc.window_fullscreen(),
            None,
            "no window has reported a state yet"
        );
        assert!(!wc.is_fullscreen(), "an unanswered state reads as windowed");

        // The state lives in the clones: the event loop records it on one and
        // the element tree reads it from another.
        let clone = wc.clone();
        wc.note_window_fullscreen(true);
        assert_eq!(clone.window_fullscreen(), Some(true));
        assert!(clone.is_fullscreen());
        clone.note_window_fullscreen(false);
        assert!(!wc.is_fullscreen(), "the record is shared both ways");
    }

    #[test]
    fn a_fullscreen_request_is_recorded_with_or_without_a_window() {
        // A tree built before the window exists still reads the request back.
        let headless = WindowControl::default();
        headless.set_fullscreen(true);
        assert_eq!(headless.window_fullscreen(), Some(true));

        // With a handler installed the window is asked as well.
        let asked = Rc::new(RefCell::new(None));
        let asked2 = Rc::clone(&asked);
        let wc = WindowControl::default();
        wc.install(move |fullscreen| *asked2.borrow_mut() = Some(fullscreen));
        wc.set_fullscreen(true);
        assert_eq!(*asked.borrow(), Some(true), "the window is told");
        assert!(wc.is_fullscreen(), "and the state reads back from the tree");
    }

    #[test]
    fn minimize_and_maximize_requests_use_installed_handlers_and_shared_state() {
        let wc = WindowControl::default();
        assert_eq!(wc.window_maximized(), None);
        assert!(!wc.is_maximized());

        // Headless requests are safe no-ops before a window installs handlers.
        wc.minimize();
        wc.toggle_maximize();

        let minimized = Rc::new(RefCell::new(0u32));
        let minimized2 = Rc::clone(&minimized);
        wc.install_minimize(move || *minimized2.borrow_mut() += 1);
        let toggled = Rc::new(RefCell::new(0u32));
        let toggled2 = Rc::clone(&toggled);
        wc.install_toggle_maximize(move || *toggled2.borrow_mut() += 1);

        wc.minimize();
        wc.minimize();
        assert_eq!(
            *minimized.borrow(),
            2,
            "each minimize call reaches the window"
        );
        wc.toggle_maximize();
        assert_eq!(*toggled.borrow(), 1, "each toggle reaches the window");

        // The platform (or a mock) reports the real state; every clone reads it.
        let clone = wc.clone();
        wc.note_window_maximized(true);
        assert_eq!(clone.window_maximized(), Some(true));
        assert!(clone.is_maximized());
        clone.note_window_maximized(false);
        assert!(!wc.is_maximized());
    }

    #[test]
    fn borderless_resize_direction_covers_edges_and_corners() {
        use winit::window::ResizeDirection as D;
        let size = vec2f(1000.0, 800.0);
        assert_eq!(
            borderless_resize_direction_at(vec2f(500.0, 400.0), size),
            None
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(2.0, 400.0), size),
            Some(D::West)
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(998.0, 400.0), size),
            Some(D::East)
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(500.0, 798.0), size),
            Some(D::South)
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(500.0, 2.0), size),
            Some(D::North)
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(2.0, 2.0), size),
            Some(D::NorthWest)
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(998.0, 2.0), size),
            Some(D::NorthEast)
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(2.0, 798.0), size),
            Some(D::SouthWest)
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(998.0, 798.0), size),
            Some(D::SouthEast)
        );
        // The topbar's far-right window-control buttons keep their clicks: the
        // right resize edge yields to them inside the chrome row.
        assert_eq!(
            borderless_resize_direction_at(vec2f(998.0, 20.0), size),
            None,
            "the close control's trailing edge is not a resize handle"
        );
        assert_eq!(
            borderless_resize_direction_at(vec2f(998.0, 100.0), size),
            Some(D::East),
            "the same edge below the chrome row resizes"
        );
    }

    #[test]
    fn focus_and_activate_state_is_shared_and_consumed() {
        let wc = WindowControl::default();
        assert!(wc.is_window_focused(), "headless trees start focused");
        let handle = wc.focused_handle();
        wc.note_window_focused(false);
        assert!(!wc.is_window_focused());
        assert!(
            !handle.get(),
            "the shared app-state cell follows the window"
        );
        handle.set(true);
        assert!(wc.is_window_focused(), "window reads the shared cell back");

        assert!(!wc.take_activate_request());
        wc.request_activate();
        assert!(
            wc.take_activate_request(),
            "the platform consumes one request"
        );
        assert!(!wc.take_activate_request(), "the request is one-shot");
    }

    #[test]
    fn app_context_default_zoom_is_one() {
        let app = crate::elements::AppContext::default();
        assert_eq!(*app.ui_zoom.borrow(), 1.0);
    }

    /// The cursor request is recorded even with no window, so a tree built
    /// before one exists (or a test) can read it back.
    #[test]
    fn a_cursor_request_is_recorded_with_or_without_a_window() {
        let wc = WindowControl::default();
        assert_eq!(
            wc.cursor(),
            CursorKind::Default,
            "the window starts on the arrow"
        );
        wc.set_cursor(CursorKind::EwResize);
        assert_eq!(wc.cursor(), CursorKind::EwResize);
        wc.set_cursor(CursorKind::Default);
        assert_eq!(wc.cursor(), CursorKind::Default);
    }

    /// Only a *change* of cursor reaches the window: an element asks every
    /// frame for its hover state, and the window must not be told again.
    #[test]
    fn the_window_is_told_only_when_the_cursor_changes() {
        let seen: Rc<RefCell<Vec<CursorKind>>> = Rc::new(RefCell::new(Vec::new()));
        let seen2 = Rc::clone(&seen);
        let wc = WindowControl::default();
        wc.install_cursor(move |kind| seen2.borrow_mut().push(kind));

        wc.set_cursor(CursorKind::EwResize);
        wc.set_cursor(CursorKind::EwResize);
        wc.set_cursor(CursorKind::EwResize);
        assert_eq!(
            *seen.borrow(),
            vec![CursorKind::EwResize],
            "one request, one window call"
        );

        wc.set_cursor(CursorKind::Default);
        wc.set_cursor(CursorKind::Default);
        assert_eq!(
            *seen.borrow(),
            vec![CursorKind::EwResize, CursorKind::Default],
            "clearing is a change too; clearing again is not"
        );
    }

    /// The press conversion separates named keys from printable text and keeps
    /// composed dead-key / layout text whole.
    #[test]
    fn key_press_string_keeps_named_keys_and_composed_text() {
        use winit::keyboard::{Key, NamedKey};
        assert_eq!(
            key_press_string(&Key::Named(NamedKey::Enter), Some("\r")),
            Some("Enter".to_string()),
            "named keys keep their symbolic names"
        );
        assert_eq!(
            key_press_string(&Key::Named(NamedKey::Space), None),
            Some(" ".to_string())
        );
        assert_eq!(
            key_press_string(&Key::Character("a".into()), Some("a")),
            Some("a".to_string())
        );
        assert_eq!(
            key_press_string(&Key::Character("é".into()), Some("é")),
            Some("é".to_string()),
            "Unicode layout characters pass through"
        );
        assert_eq!(
            key_press_string(&Key::Character("e".into()), Some("´e")),
            Some("´e".to_string()),
            "a dead-key fallback text run stays whole"
        );
        assert_eq!(
            key_press_string(&Key::Dead(Some('´')), None),
            None,
            "a bare dead key inserts nothing"
        );
        assert_eq!(
            key_press_string(&Key::Dead(Some('´')), Some("´e")),
            Some("´e".to_string()),
            "a dead key with composed OS text delivers that text"
        );
    }
}
