//! Linux display-session detection and Wayland/portal capability reporting.
//!
//! Wayland has no shared window tree or global input injection. Observation is
//! supported through AT-SPI (when the accessibility bus is present). Screen
//! capture and input need an xdg-desktop-portal ScreenCast + RemoteDesktop
//! session, which requires interactive approval and PipeWire; this phase probes
//! portal availability and reports the missing capability honestly instead of
//! pretending X11-style capture/input works.

use crate::backend::linux::dbus::{DbusConnection, Writer};
use crate::error::CuaResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplaySession {
    X11,
    Wayland,
    Headless,
}

#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub session: DisplaySession,
    pub x11_display: Option<String>,
    pub wayland_display: Option<String>,
    pub session_type: String,
    pub portal_available: bool,
    pub portal_version: Option<u32>,
}

/// Detect the active display session from the environment. `CUA_LINUX_BACKEND`
/// can force `x11` or `wayland` for tests/diagnostics.
pub fn detect_session() -> SessionInfo {
    let x11_display = std::env::var("DISPLAY")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let wayland_display = std::env::var("WAYLAND_DISPLAY")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let session_type_env = std::env::var("XDG_SESSION_TYPE")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let forced = std::env::var("CUA_LINUX_BACKEND")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let session = if forced == "wayland" {
        DisplaySession::Wayland
    } else if forced == "x11" {
        DisplaySession::X11
    } else if session_type_env == "wayland" && wayland_display.is_some() {
        DisplaySession::Wayland
    } else if x11_display.is_some() {
        DisplaySession::X11
    } else if wayland_display.is_some() {
        DisplaySession::Wayland
    } else {
        DisplaySession::Headless
    };
    let (portal_available, portal_version) = probe_portal();
    SessionInfo {
        session,
        x11_display,
        wayland_display,
        session_type: match session {
            DisplaySession::X11 => "x11",
            DisplaySession::Wayland => "wayland",
            DisplaySession::Headless => "headless",
        }
        .to_string(),
        portal_available,
        portal_version,
    }
}

fn probe_portal() -> (bool, Option<u32>) {
    let Ok(mut connection) = DbusConnection::connect_session() else {
        return (false, None);
    };
    let mut writer = Writer::new();
    writer.write_string("org.freedesktop.portal.Desktop");
    let has_owner = connection
        .call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            "s",
            &writer.buf,
        )
        .ok()
        .and_then(|(values, _)| values.first().and_then(|v| v.as_bool()))
        .unwrap_or(false);
    if !has_owner {
        return (false, None);
    }
    let mut version = None;
    for interface in [
        "org.freedesktop.portal.RemoteDesktop",
        "org.freedesktop.portal.ScreenCast",
    ] {
        let mut writer = Writer::new();
        writer.write_string(interface);
        writer.write_string("version");
        if let Ok((values, _)) = connection.call(
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.DBus.Properties",
            "Get",
            "ss",
            &writer.buf,
        ) {
            if let Some(value) = values
                .first()
                .and_then(|value| value.unwrap_variant().as_u32())
            {
                version = Some(version.map_or(value, |current: u32| current.max(value)));
            }
        }
    }
    (true, version)
}

/// Human-readable Wayland capability summary used in `platformStatus`.
pub fn wayland_status(
    info: &SessionInfo,
    atspi_available: bool,
    portal_active: bool,
    pipewire_capture: bool,
) -> String {
    let portal = if info.portal_available {
        if portal_active {
            "xdg-desktop-portal ScreenCast+RemoteDesktop session is active"
        } else {
            "xdg-desktop-portal is present; a ScreenCast+RemoteDesktop session is created on first capture/input (user approval may be required)"
        }
    } else {
        "xdg-desktop-portal is unavailable"
    };
    let capture = if pipewire_capture {
        "PipeWire capture is built in and uses portal per-frame buffers"
    } else {
        "PipeWire capture needs a build with --features wayland-pipewire and libpipewire-0.3"
    };
    let input = if info.portal_available {
        "portal RemoteDesktop input is system-level (level 1: requires allow_system_input plus useSystemPointer/useSystemInput); background pointer/keyboard input does not exist on Wayland, use AT-SPI AX actions at level 4"
    } else {
        "portal input is unavailable; use AT-SPI AX actions at level 4 or an X11 session"
    };
    format!(
        "Wayland session: AT-SPI accessibility is {}; {portal}; {capture}; {input}.",
        if atspi_available { "available" } else { "unavailable" }
    )
}

pub fn probe_atspi_bus() -> CuaResult<bool> {
    let mut session = DbusConnection::connect_session()?;
    let (values, _) = session.call(
        "org.a11y.Bus",
        "/org/a11y/bus",
        "org.a11y.Bus",
        "GetAddress",
        "",
        &[],
    )?;
    Ok(values.first().and_then(|v| v.as_str()).is_some())
}
