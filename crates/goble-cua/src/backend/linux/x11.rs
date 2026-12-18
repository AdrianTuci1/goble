//! Pure-Rust X11 backend via x11rb: EWMH window discovery, XGetImage window
//! capture with root fallback, window-directed (background) input through
//! XSendEvent, opt-in XTEST system input, and clipboard paste over the X11
//! CLIPBOARD selection.

use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::screensaver::ConnectionExt as ScreensaverExt;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as XtestExt;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::x11_utils::Serialize;

use crate::backend::linux::keys::{keysym_for_key, modifier, SHIFT_MASK};
use crate::error::{CuaError, CuaResult};

#[derive(Debug, Clone)]
pub struct X11Window {
    pub id: u32,
    pub pid: Option<i32>,
    pub app_name: String,
    pub wm_class: String,
    pub title: String,
    pub bounds: (i32, i32, i32, i32),
    pub is_on_screen: bool,
    pub on_current_space: Option<bool>,
    pub minimized: bool,
}

#[derive(Debug, Clone)]
pub struct X11Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub desktop_path: String,
    pub exec: String,
    pub executable_path: Option<String>,
    pub icon: Option<String>,
}

struct Atoms {
    net_client_list: Atom,
    net_client_list_stacking: Atom,
    net_active_window: Atom,
    net_wm_name: Atom,
    utf8_string: Atom,
    net_wm_pid: Atom,
    net_wm_state: Atom,
    net_wm_state_hidden: Atom,
    net_wm_state_iconified: Atom,
    net_wm_desktop: Atom,
    net_current_desktop: Atom,
    wm_class: Atom,
    wm_name: Atom,
    wm_state: Atom,
    wm_change_state: Atom,
    clipboard: Atom,
    targets: Atom,
    text: Atom,
    text_plain: Atom,
    html: Atom,
}

pub struct X11Client {
    pub conn: RustConnection,
    screen_num: usize,
    pub root: Window,
    atoms: Atoms,
    min_keycode: u8,
    max_keycode: u8,
    keysyms_per_keycode: u8,
    keymap: Vec<u32>,
    pub xtest_available: bool,
    pub screensaver_available: bool,
    pub held_keys: Vec<String>,
    pub held_buttons: Vec<String>,
    pub last_pointer_window: Option<(u32, i32, i32)>,
    display: String,
}

impl X11Client {
    pub fn connect() -> CuaResult<Self> {
        let display = std::env::var("DISPLAY").unwrap_or_default();
        let (conn, screen_num) = RustConnection::connect(None).map_err(|error| {
            CuaError::new(
                "DISPLAY_UNAVAILABLE",
                format!("Cannot connect to X11 display {display:?}: {error}"),
            )
        })?;
        let screen = &conn.setup().roots[screen_num];
        let root = screen.root;
        let setup = conn.setup();
        let min_keycode = setup.min_keycode;
        let max_keycode = setup.max_keycode;
        let count = max_keycode.saturating_sub(min_keycode).saturating_add(1);
        let mapping = conn
            .get_keyboard_mapping(min_keycode, count)
            .map_err(x11_err)?
            .reply()
            .map_err(x11_err)?;
        let keysyms_per_keycode = mapping.keysyms_per_keycode;
        let keymap = mapping.keysyms;
        let xtest_available = conn
            .query_extension(b"XTEST")
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.present)
            .unwrap_or(false);
        let screensaver_available = conn
            .query_extension(b"MIT-SCREEN-SAVER")
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.present)
            .unwrap_or(false);

        let atoms = Atoms {
            net_client_list: intern(&conn, "_NET_CLIENT_LIST")?,
            net_client_list_stacking: intern(&conn, "_NET_CLIENT_LIST_STACKING")?,
            net_active_window: intern(&conn, "_NET_ACTIVE_WINDOW")?,
            net_wm_name: intern(&conn, "_NET_WM_NAME")?,
            utf8_string: intern(&conn, "UTF8_STRING")?,
            net_wm_pid: intern(&conn, "_NET_WM_PID")?,
            net_wm_state: intern(&conn, "_NET_WM_STATE")?,
            net_wm_state_hidden: intern(&conn, "_NET_WM_STATE_HIDDEN")?,
            net_wm_state_iconified: intern(&conn, "_NET_WM_STATE_ICONIFIED")?,
            net_wm_desktop: intern(&conn, "_NET_WM_DESKTOP")?,
            net_current_desktop: intern(&conn, "_NET_CURRENT_DESKTOP")?,
            wm_class: intern(&conn, "WM_CLASS")?,
            wm_name: intern(&conn, "WM_NAME")?,
            wm_state: intern(&conn, "WM_STATE")?,
            wm_change_state: intern(&conn, "WM_CHANGE_STATE")?,
            clipboard: intern(&conn, "CLIPBOARD")?,
            targets: intern(&conn, "TARGETS")?,
            text: intern(&conn, "TEXT")?,
            text_plain: intern(&conn, "text/plain;charset=utf-8")?,
            html: intern(&conn, "text/html")?,
        };
        conn.flush().map_err(x11_err)?;
        Ok(Self {
            conn,
            screen_num,
            root,
            atoms,
            min_keycode,
            max_keycode,
            keysyms_per_keycode,
            keymap,
            xtest_available,
            screensaver_available,
            held_keys: Vec::new(),
            held_buttons: Vec::new(),
            last_pointer_window: None,
            display,
        })
    }

    pub fn display_name(&self) -> &str {
        &self.display
    }

    pub fn session_locked(&self) -> Option<bool> {
        if !self.screensaver_available {
            return None;
        }
        let reply = self
            .conn
            .screensaver_query_info(self.root)
            .ok()?
            .reply()
            .ok()?;
        // ScreenSaver state: 0=Off, 1=On, 2=Cycle, 3=Disabled.
        Some(reply.state == 1 || reply.state == 2)
    }

    pub fn active_window(&self) -> Option<u32> {
        let reply = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms.net_active_window,
                AtomEnum::WINDOW,
                0,
                1,
            )
            .ok()?
            .reply()
            .ok()?;
        read_u32_first(&reply).and_then(|value| (value != 0).then_some(value))
    }

    pub fn focused_window(&self) -> Option<u32> {
        self.active_window().or_else(|| {
            let reply = self.conn.get_input_focus().ok()?.reply().ok()?;
            let focus = reply.focus;
            (focus != 0 && focus != self.root && focus != u32::from(x11rb::NONE)).then_some(focus)
        })
    }

    fn property(&self, window: u32, atom: Atom, kind: impl Into<Atom>) -> Option<Vec<u8>> {
        let reply = self
            .conn
            .get_property(false, window, atom, kind.into(), 0, u32::MAX / 4)
            .ok()?
            .reply()
            .ok()?;
        Some(reply.value)
    }

    fn property_atoms(&self, window: u32, atom: Atom) -> Vec<u32> {
        let Some(value) = self.property(window, atom, AtomEnum::ATOM) else {
            return Vec::new();
        };
        value
            .chunks_exact(4)
            .map(|chunk| u32::from_ne_bytes(chunk.try_into().unwrap()))
            .collect()
    }

    fn property_u32(&self, window: u32, atom: Atom) -> Option<u32> {
        let value = self.property(window, atom, AtomEnum::ANY)?;
        if value.len() >= 4 {
            Some(u32::from_ne_bytes(value[..4].try_into().ok()?))
        } else {
            None
        }
    }

    fn title(&self, window: u32) -> String {
        if let Some(bytes) = self.property(window, self.atoms.net_wm_name, self.atoms.utf8_string) {
            if let Ok(text) = String::from_utf8(bytes.clone()) {
                if !text.is_empty() {
                    return text;
                }
            }
        }
        if let Some(bytes) = self.property(window, self.atoms.net_wm_name, AtomEnum::ANY) {
            if let Ok(text) = String::from_utf8(bytes) {
                if !text.is_empty() {
                    return text;
                }
            }
        }
        if let Some(bytes) = self.property(window, self.atoms.wm_name, AtomEnum::ANY) {
            let trimmed: Vec<u8> = bytes.into_iter().take_while(|byte| *byte != 0).collect();
            if let Ok(text) = String::from_utf8(trimmed) {
                if !text.is_empty() {
                    return text;
                }
            }
        }
        String::new()
    }

    fn wm_class(&self, window: u32) -> String {
        let Some(bytes) = self.property(window, self.atoms.wm_class, AtomEnum::STRING) else {
            return String::new();
        };
        let parts: Vec<String> = bytes
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).to_string())
            .collect();
        parts
            .last()
            .or_else(|| parts.first())
            .cloned()
            .unwrap_or_default()
    }

    /// Candidate top-level client windows: EWMH client list, then a bounded
    /// root-tree fallback for sessions without a window manager (e.g. Xvfb).
    fn candidate_windows(&self) -> Vec<u32> {
        let mut windows = self.property_atoms(self.root, self.atoms.net_client_list);
        if windows.is_empty() {
            windows = self.property_atoms(self.root, self.atoms.net_client_list_stacking);
        }
        if !windows.is_empty() {
            return windows;
        }
        let mut out = Vec::new();
        let Ok(cookie) = self.conn.query_tree(self.root) else {
            return out;
        };
        let Ok(root_tree) = cookie.reply() else {
            return out;
        };
        for child in root_tree.children {
            self.collect_fallback_windows(child, 0, &mut out);
            if out.len() >= 256 {
                break;
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn collect_fallback_windows(&self, window: u32, depth: usize, out: &mut Vec<u32>) {
        if depth > 4 || out.len() >= 256 {
            return;
        }
        let has_class = self
            .property(window, self.atoms.wm_class, AtomEnum::ANY)
            .is_some();
        let has_pid = self
            .property(window, self.atoms.net_wm_pid, AtomEnum::ANY)
            .is_some();
        let has_title = self
            .property(window, self.atoms.wm_name, AtomEnum::ANY)
            .is_some()
            || self
                .property(window, self.atoms.net_wm_name, AtomEnum::ANY)
                .is_some();
        if has_class || has_pid || (has_title && depth == 0) {
            // A client top-level window: include it and do not descend into its
            // toolkit-internal child hierarchy.
            out.push(window);
            return;
        }
        let Ok(cookie) = self.conn.query_tree(window) else {
            return;
        };
        let Ok(reply) = cookie.reply() else {
            return;
        };
        for child in reply.children {
            self.collect_fallback_windows(child, depth + 1, out);
        }
    }

    pub fn window_info(&self, window: u32) -> Option<X11Window> {
        let geometry = self.conn.get_geometry(window).ok()?.reply().ok()?;
        let translated = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        let attrs = self.conn.get_window_attributes(window).ok()?.reply().ok()?;
        let pid = self
            .property_u32(window, self.atoms.net_wm_pid)
            .and_then(|value| i32::try_from(value).ok());
        let wm_class = self.wm_class(window);
        let title = self.title(window);
        let app_name = pid
            .and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok())
            .map(|comm| comm.trim().to_string())
            .filter(|name| !name.is_empty())
            .or_else(|| (!wm_class.is_empty()).then(|| wm_class.clone()))
            .or_else(|| (!title.is_empty()).then(|| title.clone()))
            .unwrap_or_else(|| format!("window-{window}"));
        let states = self.property_atoms(window, self.atoms.net_wm_state);
        let iconic = self
            .property_u32(window, self.atoms.wm_state)
            .map(|state| state == 3)
            .unwrap_or(false);
        let hidden = states.contains(&self.atoms.net_wm_state_hidden)
            || states.contains(&self.atoms.net_wm_state_iconified)
            || iconic;
        let viewable = attrs.map_state == MapState::VIEWABLE;
        let is_on_screen = viewable && !hidden;
        let on_current_space = match (
            self.property_u32(window, self.atoms.net_wm_desktop),
            self.property_u32(self.root, self.atoms.net_current_desktop),
        ) {
            (Some(desktop), Some(current)) => {
                if desktop == 0xFFFF_FFFF {
                    Some(true)
                } else {
                    Some(desktop == current)
                }
            }
            _ => None,
        };
        Some(X11Window {
            id: window,
            pid,
            app_name,
            wm_class,
            title,
            bounds: (
                i32::from(translated.dst_x),
                i32::from(translated.dst_y),
                i32::from(geometry.width),
                i32::from(geometry.height),
            ),
            is_on_screen,
            on_current_space,
            minimized: hidden || !viewable,
        })
    }

    pub fn list_windows(&self) -> Vec<X11Window> {
        let mut out = Vec::new();
        for window in self.candidate_windows() {
            if let Some(info) = self.window_info(window) {
                // Skip obvious hidden helper windows with no title/app metadata.
                if info.bounds.2 <= 1
                    && info.bounds.3 <= 1
                    && info.title.is_empty()
                    && info.wm_class.is_empty()
                {
                    continue;
                }
                out.push(info);
            }
        }
        out
    }

    pub fn windows_for_pid(&self, pid: i32) -> Vec<X11Window> {
        self.list_windows()
            .into_iter()
            .filter(|window| {
                window.pid == Some(pid)
                    || (!window.wm_class.is_empty()
                        && window.wm_class == self.wm_class_for_pid(pid).unwrap_or_default())
            })
            .collect()
    }

    fn wm_class_for_pid(&self, pid: i32) -> Option<String> {
        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
        Some(comm.trim().to_string())
    }

    pub fn executable_path(&self, pid: i32) -> Option<String> {
        std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .map(|path| path.to_string_lossy().to_string())
    }

    pub fn geometry(&self, window: u32) -> Option<(i32, i32, i32, i32)> {
        let geometry = self.conn.get_geometry(window).ok()?.reply().ok()?;
        let translated = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some((
            i32::from(translated.dst_x),
            i32::from(translated.dst_y),
            i32::from(geometry.width),
            i32::from(geometry.height),
        ))
    }

    pub fn is_window_viewable(&self, window: u32) -> bool {
        self.conn
            .get_window_attributes(window)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|attrs| attrs.map_state == MapState::VIEWABLE)
            .unwrap_or(false)
    }

    pub fn activate_window(&mut self, window: u32) -> CuaResult<bool> {
        let before = self.active_window();
        // EWMH activation request; also works with lightweight WMs.
        self.send_client_message(self.root, self.atoms.net_active_window, 32, [2, 0, 0, 0, 0])?;
        self.conn
            .configure_window(
                window,
                &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
            )
            .map_err(x11_err)?;
        self.conn.map_window(window).map_err(x11_err)?;
        // Fallback for bare X servers without an EWMH window manager.
        if self.active_window().is_none() {
            self.conn
                .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
                .map_err(x11_err)?;
        }
        self.conn.flush().map_err(x11_err)?;
        thread::sleep(Duration::from_millis(30));
        let after = self.active_window().or_else(|| {
            if self.is_window_viewable(window) {
                Some(window)
            } else {
                None
            }
        });
        Ok(before != after)
    }

    pub fn show_window(&mut self, window: u32) -> CuaResult<()> {
        let before = self.active_window();
        self.conn.map_window(window).map_err(x11_err)?;
        // Ask the WM to restore (NormalState = 1) without activating.
        self.send_client_message(self.root, self.atoms.wm_change_state, 32, [1, 0, 0, 0, 0])?;
        let state = self.property_atoms(window, self.atoms.net_wm_state);
        for atom in [
            self.atoms.net_wm_state_hidden,
            self.atoms.net_wm_state_iconified,
        ] {
            if state.contains(&atom) {
                let mut data = [0u32; 5];
                data[0] = 0; // _NET_WM_STATE_REMOVE
                data[1] = atom;
                data[2] = 0;
                data[3] = 1; // source indication: pager/taskbar
                data[4] = 0;
                self.send_client_message(self.root, self.atoms.net_wm_state, 32, data)?;
            }
        }
        self.conn.flush().map_err(x11_err)?;
        let _ = before;
        Ok(())
    }

    fn send_client_message(
        &self,
        destination: u32,
        type_: Atom,
        format: u8,
        data: [u32; 5],
    ) -> CuaResult<()> {
        let event = ClientMessageEvent {
            response_type: CLIENT_MESSAGE_EVENT,
            format,
            sequence: 0,
            window: destination,
            type_,
            data: ClientMessageData::from(data),
        };
        self.conn
            .send_event(
                false,
                destination,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event.serialize(),
            )
            .map_err(x11_err)?;
        Ok(())
    }

    pub fn screenshot(&mut self, window: u32) -> CuaResult<X11Image> {
        let geometry = self
            .conn
            .get_geometry(window)
            .map_err(x11_err)?
            .reply()
            .map_err(x11_err)?;
        let width = u32::from(geometry.width);
        let height = u32::from(geometry.height);
        if width == 0 || height == 0 {
            return Err(CuaError::window_changed("Window has zero size"));
        }
        if width > 16_384 || height > 16_384 || u64::from(width) * u64::from(height) > 64_000_000 {
            return Err(CuaError::new(
                "CAPTURE_TOO_LARGE",
                "Window is too large to capture",
            ));
        }
        let reply = {
            let image = self.conn.get_image(
                ImageFormat::Z_PIXMAP,
                window,
                0,
                0,
                width as u16,
                height as u16,
                u32::MAX,
            );
            match image {
                Ok(cookie) => cookie.reply().ok(),
                Err(_) => None,
            }
        };
        let Some(reply) = reply else {
            // Fallback: capture the root window at the window's screen
            // rectangle (useful when a window is obscured/unredirected).
            return self.screenshot_from_root(window, width, height);
        };
        self.convert_image(reply.depth, width, height, &reply.data)
    }

    fn screenshot_from_root(
        &mut self,
        window: u32,
        width: u32,
        height: u32,
    ) -> CuaResult<X11Image> {
        let (x, y, _, _) = self
            .geometry(window)
            .ok_or_else(|| CuaError::window_changed("Window disappeared before capture"))?;
        let root_geom = self
            .conn
            .get_geometry(self.root)
            .map_err(x11_err)?
            .reply()
            .map_err(x11_err)?;
        let x = x.max(0) as u16;
        let y = y.max(0) as u16;
        let width = width.min(u32::from(root_geom.width).saturating_sub(u32::from(x)));
        let height = height.min(u32::from(root_geom.height).saturating_sub(u32::from(y)));
        if width == 0 || height == 0 {
            return Err(CuaError::window_changed(
                "Window lies outside the root drawable",
            ));
        }
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                x as i16,
                y as i16,
                width as u16,
                height as u16,
                u32::MAX,
            )
            .map_err(x11_err)?
            .reply()
            .map_err(x11_err)?;
        self.convert_image(reply.depth, width, height, &reply.data)
    }

    fn convert_image(
        &self,
        depth: u8,
        width: u32,
        height: u32,
        data: &[u8],
    ) -> CuaResult<X11Image> {
        let bpp = self
            .conn
            .setup()
            .pixmap_formats
            .iter()
            .find(|format| format.depth == depth)
            .map(|format| format.bits_per_pixel)
            .unwrap_or(32);
        let bytes_per_pixel = usize::from(bpp / 8).max(1);
        let stride = ((width as usize * usize::from(bpp) + 31) / 32) * 4;
        let expected = stride.saturating_mul(height as usize);
        if data.len() < expected && data.len() < width as usize * height as usize * bytes_per_pixel
        {
            return Err(CuaError::new(
                "CAPTURE_FAILED",
                "XGetImage returned truncated pixel data",
            ));
        }
        let mut rgba = Vec::with_capacity((width as usize * height as usize * 4).max(1));
        let row_stride = if data.len() >= stride.saturating_mul(height as usize) {
            stride
        } else {
            width as usize * bytes_per_pixel
        };
        for row in 0..height as usize {
            let row_start = row * row_stride;
            for col in 0..width as usize {
                let offset = row_start + col * bytes_per_pixel;
                if offset + bytes_per_pixel > data.len() {
                    rgba.extend_from_slice(&[0, 0, 0, 255]);
                    continue;
                }
                match bytes_per_pixel {
                    4 => rgba.extend_from_slice(&[
                        data[offset + 2],
                        data[offset + 1],
                        data[offset],
                        255,
                    ]),
                    3 => rgba.extend_from_slice(&[
                        data[offset + 2],
                        data[offset + 1],
                        data[offset],
                        255,
                    ]),
                    2 => {
                        let value = u16::from_ne_bytes([data[offset], data[offset + 1]]);
                        let r = ((value >> 11) & 0x1f) as u8;
                        let g = ((value >> 5) & 0x3f) as u8;
                        let b = (value & 0x1f) as u8;
                        rgba.extend_from_slice(&[r * 255 / 31, g * 255 / 63, b * 255 / 31, 255]);
                    }
                    _ => rgba.extend_from_slice(&[data[offset], data[offset], data[offset], 255]),
                }
            }
        }
        Ok(X11Image {
            width,
            height,
            rgba,
        })
    }

    fn keymap_lookup(&self, keysym: u32) -> Option<(u8, bool)> {
        let per = usize::from(self.keysyms_per_keycode.max(1));
        let count = (self.max_keycode - self.min_keycode) as usize + 1;
        let mut shifted: Option<u8> = None;
        for index in 0..count {
            let keycode = self.min_keycode + index as u8;
            let start = index * per;
            let row = self.keymap.get(start..start + per)?;
            if row.first() == Some(&keysym) {
                return Some((keycode, false));
            }
            if row.get(1) == Some(&keysym) && shifted.is_none() {
                shifted = Some(keycode);
            }
        }
        shifted.map(|keycode| (keycode, true))
    }

    fn resolve_chord(
        &self,
        key: &str,
        modifiers: &[String],
    ) -> CuaResult<(u8, u16, Vec<(u8, u16)>)> {
        let keysym = keysym_for_key(key)?;
        let (keycode, need_shift) = self.keymap_lookup(keysym).ok_or_else(|| {
            CuaError::new(
                "KEY_UNAVAILABLE",
                format!("Key {key:?} is not present in the current X11 keymap"),
            )
        })?;
        let mut state: u16 = if need_shift { SHIFT_MASK } else { 0 };
        let mut mods = Vec::new();
        for name in modifiers {
            let info = modifier(name)?;
            state |= info.mask;
            if let Some((code, _)) = self.keymap_lookup(info.keysym) {
                mods.push((code, info.mask));
            }
        }
        Ok((keycode, state, mods))
    }

    /// Background key press for one chord, directed at `target_window` (or the
    /// focused window when `None`).
    pub fn key_chord_background(
        &mut self,
        target_window: Option<u32>,
        key: &str,
        modifiers: &[String],
    ) -> CuaResult<()> {
        let target = self.resolve_target_window(target_window)?;
        let (keycode, state, mods) = self.resolve_chord(key, modifiers)?;
        let mut current_state = 0u16;
        for (code, mask) in &mods {
            current_state |= *mask;
            self.send_key_event_to(target, *code, true, current_state | state)?;
        }
        self.send_key_event_to(target, keycode, true, state)?;
        self.send_key_event_to(target, keycode, false, state)?;
        for (code, mask) in mods.iter().rev() {
            current_state &= !*mask;
            self.send_key_event_to(target, *code, false, current_state | state)?;
        }
        self.conn.flush().map_err(x11_err)?;
        Ok(())
    }

    pub fn key_chord_system(&mut self, key: &str, modifiers: &[String]) -> CuaResult<()> {
        if !self.xtest_available {
            return Err(CuaError::new(
                "XTEST_UNAVAILABLE",
                "X11 XTEST extension is not available",
            ));
        }
        let (keycode, state, mods) = self.resolve_chord(key, modifiers)?;
        let need_shift = state & SHIFT_MASK != 0;
        let mut pressed = Vec::new();
        for (code, _) in &mods {
            self.xtest_key(*code, true)?;
            pressed.push(*code);
        }
        if need_shift {
            if let Some((shift_code, _)) = self.keymap_lookup(0xffe1) {
                if !pressed.contains(&shift_code) {
                    self.xtest_key(shift_code, true)?;
                    pressed.push(shift_code);
                }
            }
        }
        self.xtest_key(keycode, true)?;
        self.xtest_key(keycode, false)?;
        for code in pressed.into_iter().rev() {
            self.xtest_key(code, false)?;
        }
        self.conn.flush().map_err(x11_err)?;
        Ok(())
    }

    pub fn key_event(
        &mut self,
        target_window: Option<u32>,
        key: &str,
        down: bool,
        system: bool,
    ) -> CuaResult<()> {
        if system {
            if !self.xtest_available {
                return Err(CuaError::new(
                    "XTEST_UNAVAILABLE",
                    "X11 XTEST extension is not available",
                ));
            }
            let keysym = keysym_for_key(key)?;
            let (keycode, _) = self.keymap_lookup(keysym).ok_or_else(|| {
                CuaError::new(
                    "KEY_UNAVAILABLE",
                    format!("Key {key:?} is not in the X11 keymap"),
                )
            })?;
            self.xtest_key(keycode, down)?;
            self.conn.flush().map_err(x11_err)?;
            if down {
                if !self.held_keys.contains(&key.to_string()) {
                    self.held_keys.push(key.to_string());
                }
            } else {
                self.held_keys.retain(|k| k != key);
            }
            return Ok(());
        }
        let target = self.resolve_target_window(target_window)?;
        let keysym = keysym_for_key(key)?;
        let (keycode, need_shift) = self.keymap_lookup(keysym).ok_or_else(|| {
            CuaError::new(
                "KEY_UNAVAILABLE",
                format!("Key {key:?} is not in the X11 keymap"),
            )
        })?;
        let mut state = 0u16;
        if need_shift {
            state |= SHIFT_MASK;
        }
        if down && need_shift {
            if let Some((shift_code, _)) = self.keymap_lookup(0xffe1) {
                self.send_key_event_to(target, shift_code, true, 0)?;
            }
        }
        self.send_key_event_to(target, keycode, down, state)?;
        if !down && need_shift {
            if let Some((shift_code, _)) = self.keymap_lookup(0xffe1) {
                self.send_key_event_to(target, shift_code, false, 0)?;
            }
        }
        self.conn.flush().map_err(x11_err)?;
        if down {
            if !self.held_keys.contains(&key.to_string()) {
                self.held_keys.push(key.to_string());
            }
        } else {
            self.held_keys.retain(|k| k != key);
        }
        Ok(())
    }

    pub fn type_text_background(
        &mut self,
        target_window: Option<u32>,
        text: &str,
    ) -> CuaResult<()> {
        for ch in text.chars() {
            match ch {
                '\n' | '\r' => self.key_chord_background(target_window, "Return", &[])?,
                '\t' => self.key_chord_background(target_window, "Tab", &[])?,
                _ => {
                    let key = ch.to_string();
                    self.key_chord_background(target_window, &key, &[])?;
                }
            }
        }
        Ok(())
    }

    pub fn type_text_system(&mut self, text: &str) -> CuaResult<()> {
        for ch in text.chars() {
            match ch {
                '\n' | '\r' => self.key_chord_system("Return", &[])?,
                '\t' => self.key_chord_system("Tab", &[])?,
                _ => {
                    let key = ch.to_string();
                    self.key_chord_system(&key, &[])?;
                }
            }
        }
        Ok(())
    }

    fn resolve_target_window(&mut self, target_window: Option<u32>) -> CuaResult<u32> {
        if let Some(window) = target_window {
            if self.geometry(window).is_some() {
                return Ok(window);
            }
            return Err(CuaError::window_changed("Target window no longer exists"));
        }
        self.focused_window().ok_or_else(|| {
            CuaError::new(
                "FOCUS_REQUIRED",
                "No focused window is available for keyboard input",
            )
        })
    }

    fn send_key_event_to(
        &self,
        target: u32,
        keycode: u8,
        press: bool,
        state: u16,
    ) -> CuaResult<()> {
        let (root_x, root_y) = self.window_origin_root(target).unwrap_or((0, 0));
        let response_type = if press {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        let event = KeyPressEvent {
            response_type,
            detail: keycode,
            sequence: 0,
            time: x11rb::CURRENT_TIME,
            root: self.root,
            event: target,
            child: 0,
            root_x,
            root_y,
            event_x: 0,
            event_y: 0,
            state: KeyButMask::from(state),
            same_screen: true,
        };
        let mask = if press {
            EventMask::KEY_PRESS
        } else {
            EventMask::KEY_RELEASE
        };
        self.conn
            .send_event(false, target, mask, event.serialize())
            .map_err(x11_err)?;
        Ok(())
    }

    fn window_origin_root(&self, window: u32) -> Option<(i16, i16)> {
        let reply = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some((reply.dst_x, reply.dst_y))
    }

    /// Find the deepest descendant of `window` containing window-local (x,y),
    /// returning the target window and local coordinates. Falls back to `window`.
    fn target_at(&self, window: u32, x: i32, y: i32) -> (u32, i32, i32) {
        let mut current = window;
        let mut local_x = x;
        let mut local_y = y;
        for _ in 0..12 {
            let Ok(cookie) = self.conn.query_tree(current) else {
                break;
            };
            let Ok(tree) = cookie.reply() else {
                break;
            };
            let mut found = None;
            for child in tree.children.iter().rev() {
                if let Ok(cookie) = self.conn.get_geometry(*child) {
                    if let Ok(geom) = cookie.reply() {
                        if local_x >= i32::from(geom.x)
                            && local_y >= i32::from(geom.y)
                            && local_x < i32::from(geom.x) + i32::from(geom.width)
                            && local_y < i32::from(geom.y) + i32::from(geom.height)
                        {
                            found = Some((
                                *child,
                                local_x - i32::from(geom.x),
                                local_y - i32::from(geom.y),
                            ));
                            break;
                        }
                    }
                }
            }
            match found {
                Some((child, cx, cy)) => {
                    current = child;
                    local_x = cx;
                    local_y = cy;
                }
                None => break,
            }
        }
        (current, local_x, local_y)
    }

    fn send_pointer_event(
        &mut self,
        window: u32,
        event: PointerEventKind,
        x: i32,
        y: i32,
        state: u16,
        detail: u8,
    ) -> CuaResult<()> {
        let (target, local_x, local_y) = self.target_at(window, x, y);
        let (origin_x, origin_y) = self.window_origin_root(window).unwrap_or((0, 0));
        let root_x = origin_x.saturating_add(x as i16);
        let root_y = origin_y.saturating_add(y as i16);
        match event {
            PointerEventKind::Motion => {
                let motion = MotionNotifyEvent {
                    response_type: MOTION_NOTIFY_EVENT,
                    detail: Motion::NORMAL,
                    sequence: 0,
                    time: x11rb::CURRENT_TIME,
                    root: self.root,
                    event: target,
                    child: 0,
                    root_x,
                    root_y,
                    event_x: local_x as i16,
                    event_y: local_y as i16,
                    state: KeyButMask::from(state),
                    same_screen: true,
                };
                self.conn
                    .send_event(false, target, EventMask::POINTER_MOTION, motion.serialize())
                    .map_err(x11_err)?;
            }
            PointerEventKind::ButtonPress | PointerEventKind::ButtonRelease => {
                let press = matches!(event, PointerEventKind::ButtonPress);
                let button = ButtonPressEvent {
                    response_type: if press {
                        BUTTON_PRESS_EVENT
                    } else {
                        BUTTON_RELEASE_EVENT
                    },
                    detail: detail,
                    sequence: 0,
                    time: x11rb::CURRENT_TIME,
                    root: self.root,
                    event: target,
                    child: 0,
                    root_x,
                    root_y,
                    event_x: local_x as i16,
                    event_y: local_y as i16,
                    state: KeyButMask::from(state),
                    same_screen: true,
                };
                let mask = if press {
                    EventMask::BUTTON_PRESS
                } else {
                    EventMask::BUTTON_RELEASE
                };
                self.conn
                    .send_event(false, target, mask, button.serialize())
                    .map_err(x11_err)?;
            }
        }
        self.last_pointer_window = Some((window, x, y));
        self.conn.flush().map_err(x11_err)?;
        Ok(())
    }

    fn modifier_state(modifiers: &[String]) -> CuaResult<u16> {
        let mut state = 0u16;
        for name in modifiers {
            state |= modifier(name)?.mask;
        }
        Ok(state)
    }

    fn button_code(button: &str) -> CuaResult<u8> {
        match button {
            "left" => Ok(1),
            "middle" => Ok(2),
            "right" => Ok(3),
            other => Err(CuaError::new(
                "INVALID_PARAMS",
                format!("Unsupported button {other}"),
            )),
        }
    }

    pub fn pointer_move_background(&mut self, window: u32, x: f64, y: f64) -> CuaResult<()> {
        let xi = x.round() as i32;
        let yi = y.round() as i32;
        self.send_pointer_event(window, PointerEventKind::Motion, xi, yi, 0, 0)
    }

    pub fn pointer_move_system(&mut self, window: u32, x: f64, y: f64) -> CuaResult<()> {
        if !self.xtest_available {
            return Err(CuaError::new(
                "XTEST_UNAVAILABLE",
                "X11 XTEST extension is not available",
            ));
        }
        let (origin_x, origin_y) = self
            .window_origin_root(window)
            .ok_or_else(|| CuaError::window_changed("Window disappeared"))?;
        let root_x = i32::from(origin_x) + x.round() as i32;
        let root_y = i32::from(origin_y) + y.round() as i32;
        self.xtest_motion(root_x as i16, root_y as i16)?;
        self.last_pointer_window = Some((window, x.round() as i32, y.round() as i32));
        Ok(())
    }

    fn xtest_motion(&mut self, root_x: i16, root_y: i16) -> CuaResult<()> {
        // MotionNotify = 6; deviceid 0 = current pointer.
        self.conn
            .xtest_fake_input(6, 0, x11rb::CURRENT_TIME, self.root, root_x, root_y, 0)
            .map_err(x11_err)?
            .check()
            .map_err(x11_err)?;
        Ok(())
    }

    fn xtest_button(&mut self, button: u8, press: bool) -> CuaResult<()> {
        // ButtonPress=4, ButtonRelease=5.
        self.conn
            .xtest_fake_input(
                if press { 4 } else { 5 },
                button,
                x11rb::CURRENT_TIME,
                self.root,
                0,
                0,
                0,
            )
            .map_err(x11_err)?
            .check()
            .map_err(x11_err)?;
        Ok(())
    }

    fn xtest_key(&mut self, keycode: u8, press: bool) -> CuaResult<()> {
        // KeyPress=2, KeyRelease=3.
        self.conn
            .xtest_fake_input(
                if press { 2 } else { 3 },
                keycode,
                x11rb::CURRENT_TIME,
                self.root,
                0,
                0,
                0,
            )
            .map_err(x11_err)?
            .check()
            .map_err(x11_err)?;
        Ok(())
    }

    pub fn click(
        &mut self,
        window: u32,
        x: f64,
        y: f64,
        button: &str,
        click_count: u32,
        modifiers: &[String],
        hold_ms: u64,
        system: bool,
    ) -> CuaResult<()> {
        let button_code = Self::button_code(button)?;
        let state = Self::modifier_state(modifiers)?;
        if system {
            if !self.xtest_available {
                return Err(CuaError::new(
                    "XTEST_UNAVAILABLE",
                    "X11 XTEST extension is not available",
                ));
            }
            let (origin_x, origin_y) = self
                .window_origin_root(window)
                .ok_or_else(|| CuaError::window_changed("Window disappeared"))?;
            let root_x = i32::from(origin_x) + x.round() as i32;
            let root_y = i32::from(origin_y) + y.round() as i32;
            self.xtest_motion(root_x as i16, root_y as i16)?;
            self.last_pointer_window = Some((window, x.round() as i32, y.round() as i32));
            // Hold modifiers with XTEST key downs.
            let mut pressed_mods = Vec::new();
            for name in modifiers {
                let info = modifier(name)?;
                if let Some((code, _)) = self.keymap_lookup(info.keysym) {
                    self.xtest_key(code, true)?;
                    pressed_mods.push(code);
                }
            }
            for _ in 0..click_count.max(1) {
                self.xtest_button(button_code, true)?;
                if hold_ms > 0 {
                    self.conn.flush().map_err(x11_err)?;
                    thread::sleep(Duration::from_millis(hold_ms));
                }
                self.xtest_button(button_code, false)?;
            }
            for code in pressed_mods.into_iter().rev() {
                self.xtest_key(code, false)?;
            }
            self.conn.flush().map_err(x11_err)?;
            return Ok(());
        }
        let xi = x.round() as i32;
        let yi = y.round() as i32;
        for _ in 0..click_count.max(1) {
            self.send_pointer_event(
                window,
                PointerEventKind::ButtonPress,
                xi,
                yi,
                state,
                button_code,
            )?;
            if hold_ms > 0 {
                thread::sleep(Duration::from_millis(hold_ms));
            }
            self.send_pointer_event(
                window,
                PointerEventKind::ButtonRelease,
                xi,
                yi,
                state,
                button_code,
            )?;
        }
        Ok(())
    }

    pub fn drag(
        &mut self,
        window: u32,
        from: (f64, f64),
        to: (f64, f64),
        button: &str,
        modifiers: &[String],
        steps: u32,
        duration_ms: u64,
        system: bool,
    ) -> CuaResult<()> {
        let button_code = Self::button_code(button)?;
        let state = Self::modifier_state(modifiers)?;
        let steps = steps.clamp(1, 240);
        let delay = Duration::from_millis(duration_ms / u64::from(steps).max(1));
        if system {
            if !self.xtest_available {
                return Err(CuaError::new(
                    "XTEST_UNAVAILABLE",
                    "X11 XTEST extension is not available",
                ));
            }
            let (origin_x, origin_y) = self
                .window_origin_root(window)
                .ok_or_else(|| CuaError::window_changed("Window disappeared"))?;
            let abs = |px: f64, py: f64| {
                (
                    i32::from(origin_x) + px.round() as i32,
                    i32::from(origin_y) + py.round() as i32,
                )
            };
            let (sx, sy) = abs(from.0, from.1);
            let (ex, ey) = abs(to.0, to.1);
            let mut pressed_mods = Vec::new();
            for name in modifiers {
                let info = modifier(name)?;
                if let Some((code, _)) = self.keymap_lookup(info.keysym) {
                    self.xtest_key(code, true)?;
                    pressed_mods.push(code);
                }
            }
            self.xtest_motion(sx as i16, sy as i16)?;
            self.xtest_button(button_code, true)?;
            self.conn.flush().map_err(x11_err)?;
            for step in 1..=steps {
                let t = f64::from(step) / f64::from(steps);
                let px = from.0 + (to.0 - from.0) * t;
                let py = from.1 + (to.1 - from.1) * t;
                let (rx, ry) = abs(px, py);
                if let Err(error) = self.xtest_motion(rx as i16, ry as i16) {
                    let _ = self.xtest_button(button_code, false);
                    return Err(error);
                }
                if !delay.is_zero() {
                    thread::sleep(delay);
                }
            }
            self.xtest_motion(ex as i16, ey as i16)?;
            self.xtest_button(button_code, false)?;
            for code in pressed_mods.into_iter().rev() {
                self.xtest_key(code, false)?;
            }
            self.conn.flush().map_err(x11_err)?;
            return Ok(());
        }
        let sx = from.0.round() as i32;
        let sy = from.1.round() as i32;
        self.send_pointer_event(window, PointerEventKind::Motion, sx, sy, state, 0)?;
        self.send_pointer_event(
            window,
            PointerEventKind::ButtonPress,
            sx,
            sy,
            state,
            button_code,
        )?;
        let mut failed = None;
        for step in 1..=steps {
            let t = f64::from(step) / f64::from(steps);
            let px = (from.0 + (to.0 - from.0) * t).round() as i32;
            let py = (from.1 + (to.1 - from.1) * t).round() as i32;
            if let Err(error) =
                self.send_pointer_event(window, PointerEventKind::Motion, px, py, state, 0)
            {
                failed = Some(error);
                break;
            }
            if !delay.is_zero() {
                thread::sleep(delay);
            }
        }
        let ex = to.0.round() as i32;
        let ey = to.1.round() as i32;
        let _ = self.send_pointer_event(
            window,
            PointerEventKind::ButtonRelease,
            ex,
            ey,
            state,
            button_code,
        );
        match failed {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn scroll(&mut self, window: u32, x: f64, y: f64, dx: i32, dy: i32) -> CuaResult<()> {
        let xi = x.round() as i32;
        let yi = y.round() as i32;
        // X11 wheel buttons: 4/5 vertical, 6/7 horizontal. Positive deltas reveal
        // content above/left, matching DSH semantics.
        let vertical_button = if dy > 0 { 4 } else { 5 };
        for _ in 0..dy.unsigned_abs() {
            self.send_pointer_event(
                window,
                PointerEventKind::ButtonPress,
                xi,
                yi,
                0,
                vertical_button,
            )?;
            self.send_pointer_event(
                window,
                PointerEventKind::ButtonRelease,
                xi,
                yi,
                0,
                vertical_button,
            )?;
        }
        let horizontal_button = if dx > 0 { 6 } else { 7 };
        for _ in 0..dx.unsigned_abs() {
            self.send_pointer_event(
                window,
                PointerEventKind::ButtonPress,
                xi,
                yi,
                0,
                horizontal_button,
            )?;
            self.send_pointer_event(
                window,
                PointerEventKind::ButtonRelease,
                xi,
                yi,
                0,
                horizontal_button,
            )?;
        }
        Ok(())
    }

    pub fn toggle_button(
        &mut self,
        window: u32,
        button: &str,
        down: bool,
        system: bool,
    ) -> CuaResult<()> {
        let button_code = Self::button_code(button)?;
        if system {
            if !self.xtest_available {
                return Err(CuaError::new(
                    "XTEST_UNAVAILABLE",
                    "X11 XTEST extension is not available",
                ));
            }
            self.xtest_button(button_code, down)?;
            self.conn.flush().map_err(x11_err)?;
        } else {
            let (x, y) = match self.last_pointer_window {
                Some((owner, px, py)) if owner == window => (px, py),
                _ => {
                    let geom = self
                        .geometry(window)
                        .ok_or_else(|| CuaError::window_changed("Window disappeared"))?;
                    (geom.2 / 2, geom.3 / 2)
                }
            };
            self.send_pointer_event(
                window,
                if down {
                    PointerEventKind::ButtonPress
                } else {
                    PointerEventKind::ButtonRelease
                },
                x,
                y,
                0,
                button_code,
            )?;
        }
        if down {
            if !self.held_buttons.contains(&button.to_string()) {
                self.held_buttons.push(button.to_string());
            }
        } else {
            self.held_buttons.retain(|b| b != button);
        }
        Ok(())
    }

    pub fn release_held(&mut self) -> CuaResult<()> {
        let keys = std::mem::take(&mut self.held_keys);
        let buttons = std::mem::take(&mut self.held_buttons);
        for key in keys.iter().rev() {
            let _ = self.key_event(None, key, false, false);
            if self.xtest_available {
                if let Ok(keysym) = keysym_for_key(key) {
                    if let Some((code, _)) = self.keymap_lookup(keysym) {
                        let _ = self.xtest_key(code, false);
                    }
                }
            }
        }
        for button in buttons.iter().rev() {
            if let Ok(code) = Self::button_code(button) {
                if self.xtest_available {
                    let _ = self.xtest_button(code, false);
                }
            }
        }
        // Release two more of each physical button just in case a background
        // press was left behind without tracking.
        if self.xtest_available {
            for button in 1u8..=3 {
                let _ = self.xtest_button(button, false);
            }
        }
        let _ = self.conn.flush();
        Ok(())
    }

    pub fn clipboard_paste(
        &mut self,
        target_window: u32,
        text: &str,
        format: &str,
        read_timeout_ms: u64,
    ) -> CuaResult<()> {
        let selection = self.atoms.clipboard;
        let previous_owner = self
            .conn
            .get_selection_owner(selection)
            .map_err(x11_err)?
            .reply()
            .map_err(x11_err)?
            .owner;
        let screen = &self.conn.setup().roots[self.screen_num];
        let root_visual = screen.root_visual;
        let depth = screen.root_depth;
        let window = self.conn.generate_id().map_err(x11_err)?;
        let aux = CreateWindowAux::new()
            .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY);
        self.conn
            .create_window(
                depth,
                window,
                self.root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                root_visual,
                &aux,
            )
            .map_err(x11_err)?;
        self.conn
            .set_selection_owner(window, selection, x11rb::CURRENT_TIME)
            .map_err(x11_err)?;
        self.conn.flush().map_err(x11_err)?;

        // Send Ctrl+V to the target as a window-directed chord.
        let paste_result =
            self.key_chord_background(Some(target_window), "v", &["control".to_string()]);
        if let Err(error) = paste_result {
            let _ = self.restore_clipboard_owner(previous_owner, selection);
            let _ = self.conn.destroy_window(window);
            return Err(error);
        }
        let timeout = Duration::from_millis(read_timeout_ms.clamp(50, 10_000));
        let started = Instant::now();
        let mut consumed = false;
        while started.elapsed() < timeout {
            // Force a round-trip so pending selection requests are read from
            // the socket into the event queue before polling.
            let _ = self
                .conn
                .get_input_focus()
                .ok()
                .and_then(|cookie| cookie.reply().ok());
            let mut requests = Vec::new();
            while let Ok(Some(event)) = self.conn.poll_for_event() {
                if let Event::SelectionRequest(request) = event {
                    requests.push(request);
                }
            }
            for request in requests {
                let _ = self.answer_selection_request(&request, window, text, format);
                consumed = true;
            }
            if consumed {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.restore_clipboard_owner(previous_owner, selection);
        let _ = self.conn.destroy_window(window);
        let _ = self.conn.flush();
        if !consumed {
            return Err(CuaError::new(
                "PASTE_NOT_CONSUMED",
                "The target application did not request the clipboard before the timeout; inspect before retrying",
            ));
        }
        Ok(())
    }

    fn restore_clipboard_owner(&mut self, previous_owner: u32, selection: Atom) -> CuaResult<()> {
        let owner = if previous_owner == 0 {
            u32::from(x11rb::NONE)
        } else {
            previous_owner
        };
        self.conn
            .set_selection_owner(owner, selection, x11rb::CURRENT_TIME)
            .map_err(x11_err)?;
        self.conn.flush().map_err(x11_err)?;
        Ok(())
    }

    fn answer_selection_request(
        &mut self,
        request: &SelectionRequestEvent,
        owner_window: u32,
        text: &str,
        format: &str,
    ) -> CuaResult<()> {
        let property = if request.property == u32::from(x11rb::NONE) {
            request.target
        } else {
            request.property
        };
        let result_property;
        if request.target == self.atoms.targets {
            let targets = [
                self.atoms.targets,
                self.atoms.utf8_string,
                self.atoms.text,
                self.atoms.text_plain,
                self.atoms.html,
            ];
            let mut data = Vec::with_capacity(targets.len() * 4);
            for atom in targets {
                data.extend_from_slice(&atom.to_ne_bytes());
            }
            self.conn
                .change_property(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    AtomEnum::ATOM,
                    32,
                    targets.len() as u32,
                    &data,
                )
                .map_err(x11_err)?;
            result_property = property;
        } else if request.target == self.atoms.utf8_string
            || request.target == self.atoms.text
            || request.target == self.atoms.text_plain
            || request.target == self.atoms.html
            || request.target == u32::from(AtomEnum::STRING)
        {
            let type_ = if request.target == self.atoms.html && format == "html" {
                self.atoms.html
            } else {
                self.atoms.utf8_string
            };
            let bytes = text.as_bytes();
            self.conn
                .change_property(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    type_,
                    8,
                    bytes.len() as u32,
                    bytes,
                )
                .map_err(x11_err)?;
            result_property = property;
        } else {
            result_property = 0;
        }
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: result_property,
        };
        let mut bytes = [0u8; 32];
        let serialized = notify.serialize();
        let copy_len = serialized.len().min(32);
        bytes[..copy_len].copy_from_slice(&serialized[..copy_len]);
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, bytes)
            .map_err(x11_err)?;
        self.conn.flush().map_err(x11_err)?;
        let _ = owner_window;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum PointerEventKind {
    Motion,
    ButtonPress,
    ButtonRelease,
}

fn intern(conn: &RustConnection, name: &str) -> CuaResult<Atom> {
    conn.intern_atom(false, name.as_bytes())
        .map_err(x11_err)?
        .reply()
        .map(|reply| reply.atom)
        .map_err(x11_err)
}

fn read_u32_first(reply: &GetPropertyReply) -> Option<u32> {
    if reply.value.len() >= 4 {
        Some(u32::from_ne_bytes(reply.value[..4].try_into().ok()?))
    } else {
        None
    }
}

fn x11_err(error: impl std::fmt::Display) -> CuaError {
    CuaError::new("X11_ERROR", format!("X11 request failed: {error}"))
}

/// Parse installed `.desktop` applications from standard application dirs.
pub fn installed_applications() -> Vec<InstalledApp> {
    let mut dirs = vec![
        std::path::PathBuf::from("/usr/share/applications"),
        std::path::PathBuf::from("/usr/local/share/applications"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(std::path::PathBuf::from(home).join(".local/share/applications"));
    }
    if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
        for dir in data_dirs.split(':') {
            if !dir.trim().is_empty() {
                dirs.push(std::path::PathBuf::from(dir).join("applications"));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }
            let Some(id) = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.trim_end_matches(".desktop").to_string())
            else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut name = None;
            let mut exec = None;
            let mut icon = None;
            let mut hidden = false;
            let mut in_desktop = false;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_desktop = line == "[Desktop Entry]";
                    continue;
                }
                if !in_desktop || line.starts_with('#') {
                    continue;
                }
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key.trim() {
                    "Name" if name.is_none() => name = Some(value.trim().to_string()),
                    "Exec" if exec.is_none() => exec = Some(value.trim().to_string()),
                    "Icon" if icon.is_none() => icon = Some(value.trim().to_string()),
                    "Hidden" | "NoDisplay" if value.trim().eq_ignore_ascii_case("true") => {
                        hidden = true
                    }
                    _ => {}
                }
            }
            if hidden {
                continue;
            }
            let Some(name) = name else { continue };
            let Some(exec) = exec else { continue };
            let tokens = shell_split(&exec);
            let Some(executable) = tokens.first().cloned() else {
                continue;
            };
            let executable_path = if executable.starts_with('/') {
                std::fs::canonicalize(&executable)
                    .ok()
                    .map(|path| path.to_string_lossy().to_string())
            } else {
                which(&executable)
            };
            apps.push(InstalledApp {
                id,
                name,
                desktop_path: path.to_string_lossy().to_string(),
                exec,
                executable_path,
                icon,
            });
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

pub fn shell_split(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            c if c.is_whitespace() => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => {
                // Strip freedesktop field codes (%U, %f, ...) from arguments.
                if c == '%' {
                    // handled below conservatively
                    current.push(c);
                } else {
                    current.push(c);
                }
            }
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out.into_iter()
        .filter(|token| !(token.starts_with('%') && token.len() == 2))
        .collect()
}

pub fn which(program: &str) -> Option<String> {
    if program.contains('/') {
        return std::fs::canonicalize(program)
            .ok()
            .map(|path| path.to_string_lossy().to_string());
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            return std::fs::canonicalize(candidate)
                .ok()
                .map(|path| path.to_string_lossy().to_string());
        }
    }
    None
}

/// Parse `WM_CLASS` bytes (instance, class) into the class fallback.
pub fn parse_wm_class(bytes: &[u8]) -> (String, String) {
    let parts: Vec<String> = bytes
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).to_string())
        .collect();
    (
        parts.first().cloned().unwrap_or_default(),
        parts
            .get(1)
            .or_else(|| parts.first())
            .cloned()
            .unwrap_or_default(),
    )
}

/// Group running X11 windows into application rows by PID (or WM_CLASS).
pub fn running_applications(windows: &[X11Window]) -> Vec<(String, String, i32, String)> {
    let mut map: HashMap<String, (String, String, i32, String)> = HashMap::new();
    for window in windows {
        let key = match window.pid {
            Some(pid) => format!("pid:{pid}"),
            None => format!("class:{}", window.wm_class),
        };
        map.entry(key).or_insert_with(|| {
            (
                window
                    .pid
                    .map(|pid| pid.to_string())
                    .filter(|_| window.pid.is_some())
                    .unwrap_or_else(|| window.wm_class.clone()),
                window.app_name.clone(),
                window.pid.unwrap_or(0),
                window.wm_class.clone(),
            )
        });
    }
    let mut rows: Vec<_> = map.into_values().collect();
    rows.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    rows
}
