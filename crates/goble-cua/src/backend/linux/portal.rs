//! xdg-desktop-portal ScreenCast + RemoteDesktop session for Wayland.
//!
//! The portal owns the user-facing permission prompt and exposes a PipeWire
//! remote fd plus a session handle used for RemoteDesktop input. This module
//! implements the D-Bus half (session creation, source/device selection,
//! persist/restore tokens, per-call approval records, Request/Session close,
//! input notifications) and hands capture to the optional PipeWire backend.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::backend::linux::dbus::{
    DbusConnection, DbusValue, ReceivedFd, Writer,
};
use crate::error::{CuaError, CuaResult};

pub const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
pub const IFACE_SCREENCAST: &str = "org.freedesktop.portal.ScreenCast";
pub const IFACE_REMOTE_DESKTOP: &str = "org.freedesktop.portal.RemoteDesktop";
pub const IFACE_REQUEST: &str = "org.freedesktop.portal.Request";
pub const IFACE_SESSION: &str = "org.freedesktop.portal.Session";
pub const IFACE_PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// RemoteDesktop device bits (org.freedesktop.portal.RemoteDesktop).
pub const DEVICE_KEYBOARD: u32 = 1;
pub const DEVICE_POINTER: u32 = 2;
pub const DEVICE_TOUCHSCREEN: u32 = 4;

/// ScreenCast source bits.
pub const SOURCE_MONITOR: u32 = 1;
pub const SOURCE_WINDOW: u32 = 2;

/// Cursor modes advertised by ScreenCast: hidden / embedded / metadata.
pub const CURSOR_HIDDEN: u32 = 1;
pub const CURSOR_EMBEDDED: u32 = 2;

const DEFAULT_PORTAL_TIMEOUT_MS: u64 = 60_000;
const STORE_VERSION: u32 = 1;

/// One PipeWire stream returned by Start.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PortalStream {
    pub node_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipewire_serial: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<(i32, i32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(i32, i32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_type: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapping_id: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl PortalStream {
    /// Logical (compositor coordinate) size, falling back to frame pixels when
    /// the portal omitted the property.
    pub fn logical_size(&self, frame: (u32, u32)) -> (f64, f64) {
        match self.size {
            Some((w, h)) if w > 0 && h > 0 => (f64::from(w), f64::from(h)),
            _ => (f64::from(frame.0), f64::from(frame.1)),
        }
    }
}

/// Durable portal state: restore token, granted permissions and the shapes of
/// the last granted session. Restore tokens are single-use, so we replace the
/// stored token with every new Start result.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalStore {
    #[serde(default = "default_store_version")]
    pub version: u32,
    #[serde(default)]
    pub restore_token: Option<String>,
    #[serde(default)]
    pub persist_mode: u32,
    #[serde(default)]
    pub devices: u32,
    #[serde(default)]
    pub source_types: u32,
    #[serde(default)]
    pub cursor_mode: u32,
    #[serde(default)]
    pub last_started_at: Option<String>,
    #[serde(default)]
    pub last_closed_at: Option<String>,
    #[serde(default)]
    pub last_streams: Vec<StoredStream>,
    #[serde(default)]
    pub denied_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn default_store_version() -> u32 {
    STORE_VERSION
}

impl Default for PortalStore {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            restore_token: None,
            persist_mode: default_persist_mode(),
            devices: 0,
            source_types: SourceChoice::default().types(),
            cursor_mode: CURSOR_HIDDEN,
            last_started_at: None,
            last_closed_at: None,
            last_streams: Vec::new(),
            denied_at: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredStream {
    pub node_id: u32,
    pub source_type: Option<u32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// Which ScreenCast source types to request from the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceChoice {
    pub monitor: bool,
    pub window: bool,
}

impl Default for SourceChoice {
    fn default() -> Self {
        Self {
            monitor: true,
            window: true,
        }
    }
}

impl SourceChoice {
    pub fn types(self) -> u32 {
        (if self.monitor { SOURCE_MONITOR } else { 0 })
            | (if self.window { SOURCE_WINDOW } else { 0 })
    }

    pub fn from_env() -> Self {
        match std::env::var("GOBLE_CUA_PORTAL_SOURCES")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "monitor" => Self {
                monitor: true,
                window: false,
            },
            "window" => Self {
                monitor: false,
                window: true,
            },
            _ => Self::default(),
        }
    }
}

pub fn portal_timeout() -> Duration {
    let millis = std::env::var("GOBLE_CUA_PORTAL_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value >= 1_000)
        .unwrap_or(DEFAULT_PORTAL_TIMEOUT_MS);
    Duration::from_millis(millis)
}

pub fn default_persist_mode() -> u32 {
    std::env::var("GOBLE_CUA_PORTAL_PERSIST_MODE")
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|value| *value <= 2)
        .unwrap_or(2)
}

pub fn default_store_path() -> PathBuf {
    if let Ok(path) = std::env::var("GOBLE_CUA_PORTAL_STORE") {
        if !path.trim().is_empty() {
            return PathBuf::from(path);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".goble").join("cua-portal.json")
}

impl PortalStore {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut store: Self = serde_json::from_str(&text).unwrap_or_default();
        if store.version == 0 {
            store.version = STORE_VERSION;
        }
        if store.persist_mode > 2 {
            store.persist_mode = default_persist_mode();
        }
        store
    }

    /// Persist atomically with owner-only permissions. The portal store holds
    /// a capability-like restore token, so it is never world-readable.
    pub fn save(&self, path: &Path) -> CuaResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                CuaError::new(
                    "PORTAL_STORE",
                    format!("Cannot create portal state directory {}: {error}", parent.display()),
                )
            })?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(|error| {
            CuaError::new("PORTAL_STORE", format!("Cannot serialize portal state: {error}"))
        })?;
        let temporary = path.with_extension(format!(
            "tmp-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&temporary)?;
            let mut permissions = file.metadata()?.permissions();
            permissions.set_mode(0o600);
            fs::set_permissions(&temporary, permissions)?;
            file.write_all(&json)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::rename(&temporary, path)
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temporary);
            return Err(CuaError::new(
                "PORTAL_STORE",
                format!("Cannot write portal state {}: {error}", path.display()),
            ));
        }
        Ok(())
    }
}

/// One portal D-Bus session for ScreenCast + RemoteDesktop.
pub struct PortalClient {
    conn: DbusConnection,
    store: PortalStore,
    store_path: PathBuf,
    session_handle: Option<String>,
    streams: Vec<PortalStream>,
    devices: u32,
    active: bool,
    restored: bool,
    cursor_mode: u32,
    source_types: u32,
    persist_mode: u32,
    timeout: Duration,
    token_counter: u64,
    closed: bool,
}

impl PortalClient {
    pub fn connect() -> CuaResult<Self> {
        let conn = DbusConnection::connect_session()?;
        Self::from_connection(conn, default_store_path())
    }

    fn from_connection(mut conn: DbusConnection, store_path: PathBuf) -> CuaResult<Self> {
        conn.set_timeout(Duration::from_secs(30));
        conn.add_match("type='signal',interface='org.freedesktop.portal.Request',member='Response'")?;
        conn.add_match("type='signal',interface='org.freedesktop.portal.Session',member='Closed'")?;
        let store = PortalStore::load(&store_path);
        let source_types = SourceChoice::from_env().types();
        let persist_mode = default_persist_mode();
        Ok(Self {
            conn,
            store,
            store_path,
            session_handle: None,
            streams: Vec::new(),
            devices: 0,
            active: false,
            restored: false,
            cursor_mode: CURSOR_HIDDEN,
            source_types,
            persist_mode,
            timeout: portal_timeout(),
            token_counter: 0,
            closed: false,
        })
    }

    pub fn portal_available() -> bool {
        let Ok(mut conn) = DbusConnection::connect_session() else {
            return false;
        };
        name_has_owner(&mut conn, "org.freedesktop.portal.Desktop").unwrap_or(false)
    }

    pub fn is_active(&self) -> bool {
        self.active && self.session_handle.is_some()
    }

    pub fn streams(&self) -> &[PortalStream] {
        &self.streams
    }

    pub fn devices(&self) -> u32 {
        self.devices
    }

    pub fn restore_token_stored(&self) -> bool {
        self.store.restore_token.as_deref().is_some_and(|token| !token.is_empty())
    }

    pub fn store(&self) -> &PortalStore {
        &self.store
    }

    pub fn was_restored(&self) -> bool {
        self.restored
    }

    /// Start a combined ScreenCast + RemoteDesktop session if one is not
    /// active. The portal may show its source/device permission dialog unless
    /// a valid restore token lets it skip the prompt.
    pub fn ensure_started(&mut self) -> CuaResult<()> {
        self.poll_closed_session();
        if self.is_active() {
            return Ok(());
        }
        self.start_session()
    }

    fn poll_closed_session(&mut self) {
        let Some(session) = self.session_handle.clone() else {
            return;
        };
        if self
            .conn
            .take_signal(IFACE_SESSION, "Closed", Some(&session))
            .is_some()
        {
            self.active = false;
            self.streams.clear();
            self.session_handle = None;
            self.store.last_closed_at = Some(now_rfc3339());
            let _ = self.store.save(&self.store_path);
        }
    }

    fn start_session(&mut self) -> CuaResult<()> {
        let store = self.store.clone();
        // Query cursor modes when advertised; embedded is preferred so the
        // screenshot shows the pointer the caller is moving.
        let available_cursor = self
            .property_u32(IFACE_SCREENCAST, "AvailableCursorModes")
            .unwrap_or(CURSOR_HIDDEN);
        self.cursor_mode = if available_cursor & CURSOR_EMBEDDED != 0 {
            CURSOR_EMBEDDED
        } else {
            CURSOR_HIDDEN
        };
        let source_types = if self.source_types == 0 {
            SOURCE_MONITOR | SOURCE_WINDOW
        } else {
            self.source_types
        };

        let handle = self.create_session()?;
        let select_token = self.token();
        let cursor_mode = self.cursor_mode;
        // RemoteDesktop.SelectDevices carries persistence for the combined
        // session; ScreenCast persistence options must not be used here.
        let restore_token = store.restore_token.clone();
        let attempted_restore = restore_token.is_some();
        let devices_token = self.token();
        let persist_mode = self.persist_mode;
        self.request(
            IFACE_REMOTE_DESKTOP,
            "SelectDevices",
            "oa{sv}",
            |writer| {
                writer.write_string(&handle);
                let mut options = vec![
                    ("handle_token", OptionValue::String(devices_token)),
                    (
                        "types",
                        OptionValue::U32(DEVICE_KEYBOARD | DEVICE_POINTER),
                    ),
                    ("persist_mode", OptionValue::U32(persist_mode)),
                ];
                if let Some(token) = restore_token.as_deref() {
                    options.push(("restore_token", OptionValue::String(token.to_string())));
                }
                write_options(writer, &options);
            },
        )?;
        // ScreenCast.SelectSources on the RemoteDesktop session.
        self.request(
            IFACE_SCREENCAST,
            "SelectSources",
            "oa{sv}",
            |writer| {
                writer.write_string(&handle);
                write_options(
                    writer,
                    &[
                        ("handle_token", OptionValue::String(select_token)),
                        ("types", OptionValue::U32(source_types)),
                        ("multiple", OptionValue::Bool(false)),
                        ("cursor_mode", OptionValue::U32(cursor_mode)),
                    ],
                );
            },
        )?;
        let start_token = self.token();
        let results = self.request(
            IFACE_REMOTE_DESKTOP,
            "Start",
            "osa{sv}",
            |writer| {
                writer.write_string(&handle);
                writer.write_string("");
                write_options(
                    writer,
                    &[("handle_token", OptionValue::String(start_token))],
                );
            },
        )?;
        let results = parse_results(&results)?;
        let devices = results
            .get("devices")
            .and_then(DbusValue::as_u32)
            .unwrap_or(DEVICE_KEYBOARD | DEVICE_POINTER);
        let streams = results
            .get("streams")
            .map(parse_streams)
            .transpose()?
            .unwrap_or_default();
        let restore_token = results
            .get("restore_token")
            .and_then(DbusValue::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or(store.restore_token.clone());
        self.restored = attempted_restore;

        self.session_handle = Some(handle);
        self.streams = streams.clone();
        self.devices = devices;
        self.active = true;
        self.store.version = STORE_VERSION;
        self.store.restore_token = restore_token;
        self.store.persist_mode = self.persist_mode;
        self.store.devices = devices;
        self.store.source_types = source_types;
        self.store.cursor_mode = self.cursor_mode;
        self.store.last_started_at = Some(now_rfc3339());
        self.store.denied_at = None;
        self.store.last_error = None;
        self.store.last_streams = streams
            .iter()
            .map(|stream| StoredStream {
                node_id: stream.node_id,
                source_type: stream.source_type,
                width: stream.size.map(|size| size.0),
                height: stream.size.map(|size| size.1),
            })
            .collect();
        self.store.save(&self.store_path)?;
        Ok(())
    }

    fn create_session(&mut self) -> CuaResult<String> {
        let handle_token = self.token();
        let session_token = self.token();
        let results = self.request(IFACE_REMOTE_DESKTOP, "CreateSession", "a{sv}", |writer| {
            write_options(
                writer,
                &[
                    ("handle_token", OptionValue::String(handle_token)),
                    ("session_handle_token", OptionValue::String(session_token)),
                ],
            );
        })?;
        let results = parse_results(&results)?;
        let session = results
            .get("session_handle")
            .and_then(|value| value.as_str())
            .ok_or_else(|| {
                CuaError::new(
                    "PORTAL_PROTOCOL",
                    "org.freedesktop.portal.RemoteDesktop.CreateSession returned no session_handle",
                )
            })?
            .to_string();
        Ok(session)
    }

    /// Invoke a portal request-returning method, wait for Request.Response and
    /// return the results dict. On timeout or failure the pending Request is
    /// closed so the portal dialog does not linger.
    fn request<F>(
        &mut self,
        interface: &str,
        member: &str,
        signature: &str,
        write_body: F,
    ) -> CuaResult<Vec<DbusValue>>
    where
        F: FnOnce(&mut Writer),
    {
        let mut writer = Writer::new();
        write_body(&mut writer);
        let (values, _) = self.conn.call(
            PORTAL_DEST,
            PORTAL_PATH,
            interface,
            member,
            signature,
            &writer.buf,
        )?;
        let request_path = values
            .first()
            .and_then(DbusValue::as_str)
            .ok_or_else(|| {
                CuaError::new(
                    "PORTAL_PROTOCOL",
                    format!("{interface}.{member} returned no Request handle"),
                )
            })?
            .to_string();
        let response = match self.conn.wait_signal(
            &request_path,
            IFACE_REQUEST,
            "Response",
            self.timeout,
        ) {
            Ok(response) => response,
            Err(error) => {
                self.close_request(&request_path);
                if error.code == "PORTAL_TIMEOUT" {
                    self.store.last_error = Some(error.message.clone());
                    let _ = self.store.save(&self.store_path);
                }
                return Err(error);
            }
        };
        let code = response.first().and_then(DbusValue::as_u32).unwrap_or(2);
        let results = response.get(1).cloned().unwrap_or(DbusValue::Array(Vec::new()));
        match code {
            0 => Ok(vec![results]),
            1 => {
                self.store.denied_at = Some(now_rfc3339());
                self.store.last_error = Some(format!("{interface}.{member} was cancelled"));
                let _ = self.store.save(&self.store_path);
                Err(CuaError::new(
                    "PORTAL_CANCELLED",
                    format!("The desktop portal request {interface}.{member} was cancelled by the user"),
                ))
            }
            2 => {
                self.store.denied_at = Some(now_rfc3339());
                self.store.last_error = Some(format!("{interface}.{member} ended without approval"));
                let _ = self.store.save(&self.store_path);
                Err(CuaError::new(
                    "PORTAL_DENIED",
                    format!("The desktop portal request {interface}.{member} ended without user approval"),
                ))
            }
            other => {
                self.store.last_error = Some(format!(
                    "{interface}.{member} returned response code {other}"
                ));
                let _ = self.store.save(&self.store_path);
                Err(CuaError::new(
                    "PORTAL_DENIED",
                    format!("Desktop portal request {interface}.{member} failed with response code {other}"),
                ))
            }
        }
    }

    fn close_request(&mut self, request_path: &str) {
        let _ = self.conn.call(
            PORTAL_DEST,
            request_path,
            IFACE_REQUEST,
            "Close",
            "",
            &[],
        );
    }

    /// Open the PipeWire remote fd for this session. The caller owns the
    /// returned descriptor.
    pub fn open_pipewire_remote(&mut self) -> CuaResult<ReceivedFd> {
        self.ensure_started()?;
        let session = self.session_handle.clone().ok_or_else(|| {
            CuaError::new("PORTAL_SESSION", "No active portal session for PipeWire remote")
        })?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        let (values, _fields, mut fds) = self.conn.call_with_fds(
            PORTAL_DEST,
            PORTAL_PATH,
            IFACE_SCREENCAST,
            "OpenPipeWireRemote",
            "oa{sv}",
            &writer.buf,
            &[],
        )?;
        let index = values.first().and_then(DbusValue::as_u32).unwrap_or(0) as usize;
        let fd = if index < fds.len() {
            fds.remove(index)
        } else if fds.len() == 1 {
            fds.remove(0)
        } else {
            return Err(CuaError::new(
                "PORTAL_PROTOCOL",
                "ScreenCast.OpenPipeWireRemote returned no PipeWire file descriptor",
            ));
        };
        Ok(fd)
    }

    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(session) = self.session_handle.take() {
            let _ = self.conn.call(
                PORTAL_DEST,
                &session,
                IFACE_SESSION,
                "Close",
                "",
                &[],
            );
        }
        self.active = false;
        self.streams.clear();
        self.devices = 0;
        self.store.last_closed_at = Some(now_rfc3339());
        let _ = self.store.save(&self.store_path);
    }

    /// Explicit permission request from the CUA `requestPermission` method.
    pub fn request_permission(&mut self, permission: &str) -> CuaResult<Value> {
        let wants_input = matches!(permission, "systemInput" | "input" | "keyboard" | "mouse");
        if wants_input && !self.is_active() {
            self.ensure_started()?;
        } else if !self.is_active() {
            self.ensure_started()?;
        }
        // A cancelled/denied request returns an error from ensure_started; a
        // successful one reports what the portal actually granted.
        let granted = if wants_input {
            self.devices & (DEVICE_KEYBOARD | DEVICE_POINTER) != 0
        } else {
            !self.streams.is_empty()
        };
        Ok(serde_json::json!({
            "platform": "linux",
            "sessionType": "wayland",
            "permission": permission,
            "granted": granted,
            "opened": true,
            "portalSessionActive": self.is_active(),
            "restored": self.restored,
            "devices": self.devices,
            "streams": self.streams.len(),
            "persistMode": self.persist_mode,
            "restoreTokenStored": self.store.restore_token.as_deref().is_some_and(|token| !token.is_empty()),
        }))
    }

    pub fn permission_payload(&self) -> Value {
        serde_json::json!({
            "portalAvailable": true,
            "portalSessionActive": self.is_active(),
            "portalRestored": self.restored,
            "portalDevices": self.devices,
            "portalStreams": self.streams.len(),
            "portalRestoreTokenStored": self.store.restore_token.as_deref().is_some_and(|token| !token.is_empty()),
            "portalPersistMode": self.persist_mode,
            "portalSourceTypes": self.source_types,
            "portalCursorMode": self.cursor_mode,
            "portalLastError": self.store.last_error,
        })
    }

    // ----- RemoteDesktop input notifications -----

    fn active_session(&self) -> CuaResult<String> {
        if !self.active {
            return Err(CuaError::new(
                "PORTAL_SESSION",
                "No active RemoteDesktop portal session; call requestPermission or take a screenshot/start input first",
            ));
        }
        self.session_handle.clone().ok_or_else(|| {
            CuaError::new("PORTAL_SESSION", "Portal session handle is missing")
        })
    }

    fn input_call(&mut self, member: &str, signature: &str, body: &[u8]) -> CuaResult<()> {
        self.conn
            .call(
                PORTAL_DEST,
                PORTAL_PATH,
                IFACE_REMOTE_DESKTOP,
                member,
                signature,
                body,
            )
            .map(|_| ())
    }

    pub fn notify_pointer_motion_absolute(
        &mut self,
        stream_node: u32,
        x: f64,
        y: f64,
    ) -> CuaResult<()> {
        let session = self.active_session()?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        writer.write_u32(stream_node);
        writer.write_double(x);
        writer.write_double(y);
        self.input_call("NotifyPointerMotionAbsolute", "oa{sv}udd", &writer.buf)
    }

    pub fn notify_pointer_motion_relative(&mut self, dx: f64, dy: f64) -> CuaResult<()> {
        let session = self.active_session()?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        writer.write_double(dx);
        writer.write_double(dy);
        self.input_call("NotifyPointerMotion", "oa{sv}dd", &writer.buf)
    }

    pub fn notify_pointer_button(&mut self, evdev_button: i32, pressed: bool) -> CuaResult<()> {
        let session = self.active_session()?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        writer.write_i32(evdev_button);
        writer.write_u32(u32::from(pressed));
        self.input_call("NotifyPointerButton", "oa{sv}iu", &writer.buf)
    }

    pub fn notify_pointer_axis(&mut self, dx: f64, dy: f64) -> CuaResult<()> {
        let session = self.active_session()?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        writer.write_double(dx);
        writer.write_double(dy);
        self.input_call("NotifyPointerAxis", "oa{sv}dd", &writer.buf)
    }

    pub fn notify_pointer_axis_discrete(&mut self, axis: u32, steps: i32) -> CuaResult<()> {
        let session = self.active_session()?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        writer.write_u32(axis);
        writer.write_i32(steps);
        self.input_call("NotifyPointerAxisDiscrete", "oa{sv}ui", &writer.buf)
    }

    pub fn notify_keyboard_keysym(&mut self, keysym: i32, pressed: bool) -> CuaResult<()> {
        let session = self.active_session()?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        writer.write_i32(keysym);
        writer.write_u32(u32::from(pressed));
        self.input_call("NotifyKeyboardKeysym", "oa{sv}iu", &writer.buf)
    }

    pub fn notify_keyboard_keycode(&mut self, keycode: i32, pressed: bool) -> CuaResult<()> {
        let session = self.active_session()?;
        let mut writer = Writer::new();
        writer.write_string(&session);
        write_options(&mut writer, &[]);
        writer.write_i32(keycode);
        writer.write_u32(u32::from(pressed));
        self.input_call("NotifyKeyboardKeycode", "oa{sv}iu", &writer.buf)
    }

    pub fn query_u32_property(&mut self, interface: &str, property: &str) -> Option<u32> {
        self.property_u32(interface, property)
    }

    fn property_u32(&mut self, interface: &str, property: &str) -> Option<u32> {
        let mut writer = Writer::new();
        writer.write_string(interface);
        writer.write_string(property);
        let (values, _) = self
            .conn
            .call(
                PORTAL_DEST,
                PORTAL_PATH,
                IFACE_PROPERTIES,
                "Get",
                "ss",
                &writer.buf,
            )
            .ok()?;
        values.first().and_then(|value| value.unwrap_variant().as_u32())
    }

    fn token(&mut self) -> String {
        self.token_counter = self.token_counter.wrapping_add(1);
        format!(
            "goble_cua_{}_{}_{}",
            std::process::id(),
            self.token_counter,
            now_millis()
        )
    }
}

impl Drop for PortalClient {
    fn drop(&mut self) {
        self.close();
    }
}

fn name_has_owner(conn: &mut DbusConnection, name: &str) -> CuaResult<bool> {
    let mut writer = Writer::new();
    writer.write_string(name);
    let (values, _) = conn.call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        "s",
        &writer.buf,
    )?;
    Ok(values
        .first()
        .and_then(DbusValue::as_bool)
        .unwrap_or(false))
}

enum OptionValue {
    U32(u32),
    Bool(bool),
    String(String),
}

fn write_options(writer: &mut Writer, options: &[(&str, OptionValue)]) {
    writer.write_array("{sv}", |writer| {
        for (key, value) in options {
            writer.write_struct(|writer| {
                writer.write_string(key);
                match value {
                    OptionValue::U32(value) => {
                        writer.write_variant("u", |writer| writer.write_u32(*value))
                    }
                    OptionValue::Bool(value) => {
                        writer.write_variant("b", |writer| writer.write_bool(*value))
                    }
                    OptionValue::String(value) => {
                        writer.write_variant("s", |writer| writer.write_string(value))
                    }
                }
            });
        }
    });
}

fn parse_results(values: &[DbusValue]) -> CuaResult<BTreeMap<String, DbusValue>> {
    let Some(dict) = values.first().and_then(DbusValue::as_dict) else {
        return Ok(BTreeMap::new());
    };
    Ok(dict
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.clone()))
        .collect())
}

fn parse_streams(value: &DbusValue) -> CuaResult<Vec<PortalStream>> {
    let Some(items) = value.as_array() else {
        return Ok(Vec::new());
    };
    let mut streams = Vec::with_capacity(items.len());
    for item in items {
        let Some(fields) = item.as_struct() else {
            continue;
        };
        let Some(node_id) = fields.first().and_then(DbusValue::as_u32) else {
            continue;
        };
        let props = fields
            .get(1)
            .and_then(DbusValue::as_dict)
            .map(|dict| {
                dict.into_iter()
                    .map(|(key, value)| (key.to_string(), value.clone()))
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
        let position = props
            .get("position")
            .and_then(DbusValue::as_struct)
            .and_then(|values| {
                Some((
                    values.first()?.as_i32()?,
                    values.get(1)?.as_i32()?,
                ))
            });
        let size = props
            .get("size")
            .and_then(DbusValue::as_struct)
            .and_then(|values| {
                Some((
                    values.first()?.as_i32()?,
                    values.get(1)?.as_i32()?,
                ))
            });
        let pipewire_serial = props
            .get("pipewire-serial")
            .and_then(DbusValue::as_u64);
        let source_type = props.get("source_type").and_then(DbusValue::as_u32);
        let mapping_id = props
            .get("mapping_id")
            .and_then(DbusValue::as_str)
            .map(str::to_string);
        let mut extra = BTreeMap::new();
        for (key, value) in &props {
            if matches!(
                key.as_str(),
                "position" | "size" | "source_type" | "mapping_id" | "pipewire-serial"
            ) {
                continue;
            }
            extra.insert(key.clone(), dbus_value_to_json(value));
        }
        streams.push(PortalStream {
            node_id,
            pipewire_serial,
            position,
            size,
            source_type,
            mapping_id,
            extra,
        });
    }
    Ok(streams)
}

fn dbus_value_to_json(value: &DbusValue) -> Value {
    match value {
        DbusValue::Byte(v) => Value::from(*v),
        DbusValue::Bool(v) => Value::from(*v),
        DbusValue::Int16(v) => Value::from(*v),
        DbusValue::Uint16(v) => Value::from(*v),
        DbusValue::Int32(v) => Value::from(*v),
        DbusValue::Uint32(v) => Value::from(*v),
        DbusValue::Int64(v) => Value::from(*v),
        DbusValue::Uint64(v) => Value::from(*v),
        DbusValue::Double(v) => serde_json::Number::from_f64(*v)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        DbusValue::String(v) | DbusValue::ObjectPath(v) | DbusValue::Signature(v) => {
            Value::from(v.clone())
        }
        DbusValue::Array(values) => Value::Array(values.iter().map(dbus_value_to_json).collect()),
        DbusValue::Struct(values) => Value::Array(values.iter().map(dbus_value_to_json).collect()),
        DbusValue::Variant(inner) => dbus_value_to_json(inner),
        DbusValue::DictEntry(pair) => Value::Array(vec![
            dbus_value_to_json(&pair.0),
            dbus_value_to_json(&pair.1),
        ]),
        DbusValue::UnixFd(index) => Value::from(*index),
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn now_rfc3339() -> String {
    // Keep this module dependency-free of chrono; the portal store only needs
    // an audit ordering stamp.
    format!("unix-ms-{}", now_millis())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{IoSlice, Read as _};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use nix::sys::socket::{sendmsg, ControlMessage, MsgFlags};

    use crate::backend::linux::dbus::{
        encode_method_return, encode_method_return_with_fds, encode_signal, parse_header_fields,
        unmarshal_body, DbusConnection, HeaderFields,
    };

    #[derive(Clone, Debug)]
    struct RecordedCall {
        interface: String,
        member: String,
        values: Vec<DbusValue>,
    }

    struct MockPortal {
        path: PathBuf,
        calls: Arc<Mutex<Vec<RecordedCall>>>,
        listener: Option<UnixListener>,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl MockPortal {
        fn start(connections: usize, start_code: u32) -> Self {
            let directory = tempfile::tempdir().expect("tempdir");
            let socket_path = directory.keep().join("portal-bus.sock");
            let listener = UnixListener::bind(&socket_path).expect("bind mock bus");
            let calls = Arc::new(Mutex::new(Vec::new()));
            let thread_calls = Arc::clone(&calls);
            let starts = Arc::new(Mutex::new(0u32));
            let handle = thread::spawn(move || {
                for _ in 0..connections {
                    let Ok((stream, _)) = listener.accept() else {
                        break;
                    };
                    serve_connection(stream, &thread_calls, &starts, start_code);
                }
            });
            let _ = directory;
            Self {
                path: socket_path,
                calls,
                listener: None,
                handle: Some(handle),
            }
        }

        fn client(&self, store: PathBuf) -> PortalClient {
            let address = format!("unix:path={}", self.path.display());
            let conn = DbusConnection::connect(&address).expect("connect mock bus");
            PortalClient::from_connection(conn, store).expect("portal client")
        }

        fn recorded(&self) -> Vec<RecordedCall> {
            self.calls.lock().unwrap().clone()
        }

        fn finish(mut self) {
            if let Some(listener) = self.listener.take() {
                drop(listener);
            }
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
            let _ = std::fs::remove_file(&self.path);
        }
    }

    impl Drop for MockPortal {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn read_client_message(
        stream: &mut UnixStream,
    ) -> Option<(u8, u32, HeaderFields, Vec<DbusValue>)> {
        let mut fixed = [0u8; 12];
        stream.read_exact(&mut fixed).ok()?;
        let body_len = u32::from_le_bytes(fixed[4..8].try_into().unwrap()) as usize;
        let serial = u32::from_le_bytes(fixed[8..12].try_into().unwrap());
        let mut len_bytes = [0u8; 4];
        stream.read_exact(&mut len_bytes).ok()?;
        let fields_len = u32::from_le_bytes(len_bytes) as usize;
        let header_end = ((16 + fields_len) + 7) & !7;
        let rest_len = header_end.saturating_sub(16);
        let mut rest = vec![0u8; rest_len];
        stream.read_exact(&mut rest).ok()?;
        let mut header = Vec::new();
        header.extend_from_slice(&fixed);
        header.extend_from_slice(&len_bytes);
        header.extend_from_slice(&rest);
        let (fields, _) = parse_header_fields(&header, 12).ok()?;
        let mut body = vec![0u8; body_len];
        if body_len > 0 {
            stream.read_exact(&mut body).ok()?;
        }
        let values = unmarshal_body(&fields.signature, &body).unwrap_or_default();
        Some((fixed[1], serial, fields, values))
    }

    fn write_dict<F: FnOnce(&mut Writer)>(writer: &mut Writer, entries: F) {
        writer.write_array("{sv}", |writer| entries(writer));
    }

    fn write_entry_string(writer: &mut Writer, key: &str, value: &str) {
        writer.write_struct(|writer| {
            writer.write_string(key);
            writer.write_variant("s", |writer| writer.write_string(value));
        });
    }

    fn write_entry_u32(writer: &mut Writer, key: &str, value: u32) {
        writer.write_struct(|writer| {
            writer.write_string(key);
            writer.write_variant("u", |writer| writer.write_u32(value));
        });
    }

    fn response_body(code: u32, write_results: impl FnOnce(&mut Writer)) -> Vec<u8> {
        let mut writer = Writer::new();
        writer.write_u32(code);
        write_dict(&mut writer, write_results);
        writer.buf
    }

    fn send_bytes(stream: &mut UnixStream, bytes: &[u8]) {
        stream.write_all(bytes).expect("write mock reply");
        stream.flush().ok();
    }

    fn serve_connection(
        mut stream: UnixStream,
        calls: &Arc<Mutex<Vec<RecordedCall>>>,
        starts: &Arc<Mutex<u32>>,
        start_code: u32,
    ) {
        // Minimal D-Bus EXTERNAL auth: accept the first AUTH line, then BEGIN.
        let mut line = Vec::new();
        loop {
            let mut byte = [0u8; 1];
            if stream.read_exact(&mut byte).is_err() {
                return;
            }
            line.push(byte[0]);
            if byte[0] == b'\n' {
                let text = String::from_utf8_lossy(&line).into_owned();
                if text.starts_with('\0') && text.contains("AUTH") {
                    send_bytes(
                        &mut stream,
                        b"OK 0123456789abcdef0123456789abcdef\r\n",
                    );
                }
                line.clear();
                if text.contains("BEGIN") {
                    break;
                }
            }
        }
        let mut serial = 100u32;
        let mut requests = 0u32;
        let mut sessions = 0u32;
        let mut fd_holder: Option<UnixStream> = None;
        loop {
            let Some((msg_type, call_serial, fields, values)) = read_client_message(&mut stream)
            else {
                break;
            };
            if msg_type != 1 {
                continue;
            }
            let interface = fields.interface().unwrap_or("").to_string();
            let member = fields.member().unwrap_or("").to_string();
            let path = fields.path().unwrap_or("").to_string();
            calls.lock().unwrap().push(RecordedCall {
                interface: interface.clone(),
                member: member.clone(),
                values: values.clone(),
            });
            serial += 1;
            if interface == "org.freedesktop.DBus" && member == "AddMatch" {
                send_bytes(&mut stream, &encode_method_return(serial, call_serial, "", &[]));
                continue;
            }
            if interface == "org.freedesktop.DBus.Properties" && member == "Get" {
                let mut body = Writer::new();
                body.write_variant("u", |writer| writer.write_u32(CURSOR_EMBEDDED));
                send_bytes(
                    &mut stream,
                    &encode_method_return(serial, call_serial, "v", &body.buf),
                );
                continue;
            }
            if interface == IFACE_SCREENCAST && member == "OpenPipeWireRemote" {
                let (left, right) = UnixStream::pair().expect("socketpair");
                fd_holder = Some(right);
                let mut body = Writer::new();
                body.write_u32(0);
                let reply = encode_method_return_with_fds(serial, call_serial, "h", &body.buf, 1);
                let fds = [left.as_raw_fd()];
                let iov = [IoSlice::new(&reply)];
                let cmsgs = [ControlMessage::ScmRights(&fds)];
                let _ = sendmsg::<()>(stream.as_raw_fd(), &iov, &cmsgs, MsgFlags::MSG_NOSIGNAL, None);
                drop(left);
                continue;
            }
            if interface == IFACE_REMOTE_DESKTOP && member.starts_with("Notify") {
                send_bytes(&mut stream, &encode_method_return(serial, call_serial, "", &[]));
                continue;
            }
            if interface == IFACE_SESSION && member == "Close" {
                send_bytes(&mut stream, &encode_method_return(serial, call_serial, "", &[]));
                continue;
            }
            let is_request = (interface == IFACE_REMOTE_DESKTOP
                && matches!(member.as_str(), "CreateSession" | "SelectDevices" | "Start"))
                || (interface == IFACE_SCREENCAST && member == "SelectSources");
            if is_request {
                requests += 1;
                let request_path = format!(
                    "/org/freedesktop/portal/desktop/request/goble/test{}",
                    requests
                );
                let mut reply_body = Writer::new();
                reply_body.write_string(&request_path);
                send_bytes(
                    &mut stream,
                    &encode_method_return(serial, call_serial, "o", &reply_body.buf),
                );
                let signal_serial = serial + 1000;
                let (code, body) = match member.as_str() {
                    "CreateSession" => {
                        sessions += 1;
                        let session = format!(
                            "/org/freedesktop/portal/desktop/session/goble/session{}",
                            sessions
                        );
                        (
                            0,
                            response_body(0, |writer| {
                                write_entry_string(writer, "session_handle", &session)
                            }),
                        )
                    }
                    "Start" => {
                        let token_number = {
                            let mut starts = starts.lock().unwrap();
                            *starts += 1;
                            *starts
                        };
                        (
                        start_code,
                        response_body(start_code, |writer| {
                            writer.write_struct(|writer| {
                                writer.write_string("streams");
                                writer.write_variant("a(ua{sv})", |writer| {
                                    writer.write_array("(ua{sv})", |writer| {
                                        writer.write_struct(|writer| {
                                            writer.write_u32(7);
                                            write_dict(writer, |writer| {
                                                writer.write_struct(|writer| {
                                                    writer.write_string("position");
                                                    writer.write_variant("(ii)", |writer| {
                                                        writer.write_struct(|writer| {
                                                            writer.write_i32(0);
                                                            writer.write_i32(0);
                                                        });
                                                    });
                                                });
                                                writer.write_struct(|writer| {
                                                    writer.write_string("size");
                                                    writer.write_variant("(ii)", |writer| {
                                                        writer.write_struct(|writer| {
                                                            writer.write_i32(1280);
                                                            writer.write_i32(720);
                                                        });
                                                    });
                                                });
                                                write_entry_u32(writer, "source_type", 1);
                                                writer.write_struct(|writer| {
                                                    writer.write_string("pipewire-serial");
                                                    writer.write_variant("t", |writer| {
                                                        writer.write_u64(42);
                                                    });
                                                });
                                            });
                                        });
                                    });
                                });
                            });
                            write_entry_u32(writer, "devices", 3);
                            writer.write_struct(|writer| {
                                writer.write_string("clipboard_enabled");
                                writer.write_variant("b", |writer| writer.write_bool(true));
                            });
                            let token = format!("restore-token-{}", token_number);
                            write_entry_string(writer, "restore_token", &token);
                        }),
                        )
                    }
                    _ => (0, response_body(0, |_| {})),
                };
                let signal = encode_signal(
                    signal_serial,
                    &request_path,
                    IFACE_REQUEST,
                    "Response",
                    "ua{sv}",
                    &body,
                );
                send_bytes(&mut stream, &signal);
                let _ = code;
                let _ = path;
                fd_holder = fd_holder.take();
                continue;
            }
            // Unknown method: reply Empty so the client sees a protocol error.
            send_bytes(&mut stream, &encode_method_return(serial, call_serial, "", &[]));
        }
    }

    #[test]
    fn portal_session_records_restores_and_sends_input() {
        let portal = MockPortal::start(2, 0);
        let directory = tempfile::tempdir().unwrap();
        let store_path = directory.path().join("cua-portal.json");

        let mut client = portal.client(store_path.clone());
        client.ensure_started().expect("start portal session");
        assert_eq!(client.devices(), DEVICE_KEYBOARD | DEVICE_POINTER);
        assert_eq!(client.streams().len(), 1);
        assert_eq!(client.streams()[0].node_id, 7);
        assert_eq!(client.streams()[0].size, Some((1280, 720)));
        assert_eq!(client.streams()[0].pipewire_serial, Some(42));
        assert!(!client.was_restored());

        // The durable record is owner-only and stores the first restore token.
        let stored = PortalStore::load(&store_path);
        assert_eq!(stored.restore_token.as_deref(), Some("restore-token-1"));
        assert_eq!(stored.devices, 3);
        let mode = std::fs::metadata(&store_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "portal store is owner-only");

        client.notify_pointer_motion_absolute(7, 100.0, 50.0).unwrap();
        client.notify_pointer_button(0x110, true).unwrap();
        client.notify_pointer_button(0x110, false).unwrap();
        client.notify_pointer_axis_discrete(0, -2).unwrap();
        client.notify_keyboard_keysym(0x61, true).unwrap();
        client.notify_keyboard_keysym(0x61, false).unwrap();

        let fd = client.open_pipewire_remote().expect("PipeWire remote fd");
        assert!(fd.as_raw_fd() >= 0);
        drop(fd);

        client.close();
        assert!(client.streams().is_empty(), "close clears streams");
        drop(client);

        let first_calls = portal.recorded();
        assert!(first_calls
            .iter()
            .any(|call| call.interface == IFACE_REMOTE_DESKTOP));
        let members: Vec<&str> = first_calls.iter().map(|call| call.member.as_str()).collect();
        for expected in [
            "CreateSession",
            "SelectDevices",
            "SelectSources",
            "Start",
            "NotifyPointerMotionAbsolute",
            "NotifyPointerButton",
            "NotifyPointerAxisDiscrete",
            "NotifyKeyboardKeysym",
            "OpenPipeWireRemote",
            "Close",
        ] {
            assert!(members.contains(&expected), "missing call {expected}: {members:?}");
        }

        // Second connection must restore from the persisted single-use token.
        let mut restored = portal.client(store_path.clone());
        restored.ensure_started().expect("restore portal session");
        assert!(restored.was_restored());
        let calls = portal.recorded();
        let restore_select = calls
            .iter()
            .filter(|call| call.member == "SelectDevices")
            .nth(1)
            .expect("second SelectDevices");
        let dict = restore_select.values[1]
            .as_dict()
            .expect("SelectDevices options dict");
        assert!(
            dict.iter().any(|(key, value)| {
                *key == "restore_token"
                    && value.as_str() == Some("restore-token-1")
            }),
            "restore_token was not sent to SelectDevices: {dict:?}"
        );
        let stored = PortalStore::load(&store_path);
        assert_eq!(
            stored.restore_token.as_deref(),
            Some("restore-token-2"),
            "restore token rotates after every Start"
        );
        restored.close();
        drop(restored);
        portal.finish();
    }

    #[test]
    fn cancelled_portal_dialog_is_reported_and_recorded() {
        let portal = MockPortal::start(1, 1);
        let directory = tempfile::tempdir().unwrap();
        let store_path = directory.path().join("cua-portal.json");
        let mut client = portal.client(store_path.clone());
        let error = client.ensure_started().unwrap_err();
        assert_eq!(error.code, "PORTAL_CANCELLED");
        let stored = PortalStore::load(&store_path);
        assert!(stored.denied_at.is_some());
        assert!(!client.is_active());
        drop(client);
        portal.finish();
    }
}
