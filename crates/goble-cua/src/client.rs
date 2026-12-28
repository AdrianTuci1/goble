//! Host-side helper client: starts the separate `goble-cua-helper` process and
//! speaks JSON Lines over its stdin/stdout. Also offers an in-process transport
//! that runs the same JSON dispatch over a backend for tests and embedders.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::backend::{BackendConfig, CuaBackend, PlatformBackend};
use crate::error::{CuaError, CuaResult};
use crate::protocol::{Request, Response};
use crate::server::{CuaServer, ServerConfig};

/// Transport used by [`CuaClient`]. Production uses [`HelperProcess`]; tests
/// can use [`LocalTransport`] over a mock backend while preserving JSON
/// request/response roundtrips.
pub trait CuaTransport: Send {
    fn request(&mut self, method: &str, params: Value) -> CuaResult<Value>;
}

/// How to launch the helper process.
#[derive(Debug, Clone)]
pub struct HelperConfig {
    pub helper_path: PathBuf,
    pub allow_system_input: bool,
    pub timeout: Duration,
}

impl Default for HelperConfig {
    fn default() -> Self {
        Self {
            helper_path: default_helper_path(),
            allow_system_input: false,
            timeout: Duration::from_secs(30),
        }
    }
}

/// Find `goble-cua-helper` beside an application binary, which is the layout
/// every installer produces (Linux/Windows sibling, macOS Contents/MacOS).
pub fn helper_beside(app_exe: &Path) -> Option<PathBuf> {
    let dir = app_exe.parent()?;
    let sibling = dir.join(if cfg!(windows) {
        "goble-cua-helper.exe"
    } else {
        "goble-cua-helper"
    });
    sibling.is_file().then_some(sibling)
}

/// Find `goble-cua-helper` beside the current executable, or in `PATH`, or via
/// the `GOBLE_CUA_HELPER` environment variable.
pub fn default_helper_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("GOBLE_CUA_HELPER") {
        if !explicit.trim().is_empty() {
            return PathBuf::from(explicit);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(sibling) = helper_beside(&exe) {
            return sibling;
        }
    }
    PathBuf::from("goble-cua-helper")
}

/// How long a helper gets to exit after stdin closes (its cue to release held
/// inputs) before the process is killed.
const GRACEFUL_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// A live helper child process.
pub struct HelperProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    timeout: Duration,
    next_id: u64,
}

impl HelperProcess {
    pub fn spawn(config: &HelperConfig) -> CuaResult<Self> {
        let mut command = Command::new(&config.helper_path);
        if config.allow_system_input {
            command.arg("--allow-system-input");
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = command.spawn().map_err(|error| {
            CuaError::new(
                "HELPER_UNAVAILABLE",
                format!(
                    "Cannot start goble-cua-helper at {}: {error}",
                    config.helper_path.display()
                ),
            )
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| CuaError::new("HELPER_UNAVAILABLE", "Helper stdin is not available"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CuaError::new("HELPER_UNAVAILABLE", "Helper stdout is not available"))?;
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("goble-cua-helper-reader".to_string())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            if sender.send(line.trim_end().to_string()).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .map_err(|error| {
                CuaError::new(
                    "HELPER_UNAVAILABLE",
                    format!("Helper reader failed: {error}"),
                )
            })?;
        Ok(Self {
            child,
            stdin: Some(stdin),
            lines: receiver,
            timeout: config.timeout,
            next_id: 1,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Close stdin and give the helper its grace period to release held inputs
    /// and exit; kill and reap it only if it outlives that grace.
    pub fn shutdown(&mut self) {
        self.stdin.take();
        let deadline = Instant::now() + GRACEFUL_SHUTDOWN_TIMEOUT;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => break,
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Kill and reap immediately. Used after a timeout or transport failure,
    /// where the helper may be stuck mid-operation and cannot release inputs
    /// on its own.
    fn terminate(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for HelperProcess {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl CuaTransport for HelperProcess {
    fn request(&mut self, method: &str, params: Value) -> CuaResult<Value> {
        let id = format!("cua-{}", self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let frame = serde_json::to_string(&Request {
            id: id.clone(),
            method: method.to_string(),
            params,
        })
        .map_err(|error| {
            CuaError::new("NATIVE_PROTOCOL", format!("Cannot encode request: {error}"))
        })?;
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(CuaError::new(
                "NATIVE_CLOSED",
                "Helper is closed; acquire fresh application handles",
            ));
        };
        let write = writeln!(stdin, "{frame}").and_then(|_| stdin.flush());
        if let Err(error) = write {
            let failure = CuaError::new(
                "NATIVE_IO",
                format!("Writing helper request failed: {error}"),
            );
            self.terminate();
            return Err(failure);
        }
        loop {
            let line = match self.lines.recv_timeout(self.timeout) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let failure = CuaError::new(
                        "NATIVE_TIMEOUT",
                        format!("{method} exceeded {} ms", self.timeout.as_millis()),
                    );
                    // A stalled helper is single-flight and holds any inputs it
                    // pressed; kill and reap it so the next call starts fresh.
                    self.terminate();
                    return Err(failure);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let failure = CuaError::new(
                        "NATIVE_EOF",
                        "Helper connection ended; acquire fresh application handles",
                    );
                    self.terminate();
                    return Err(failure);
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            let response: Response = match serde_json::from_str(&line) {
                Ok(response) => response,
                Err(error) => {
                    let failure = CuaError::new(
                        "NATIVE_PROTOCOL",
                        format!("Invalid helper response: {error}"),
                    );
                    self.terminate();
                    return Err(failure);
                }
            };
            if response.id != id {
                // Ignore late replies/diagnostics for another request; the helper
                // is single-flight, so a foreign id is protocol noise.
                continue;
            }
            if let Some(error) = response.error {
                return Err(error);
            }
            return Ok(response.result.unwrap_or(Value::Null));
        }
    }
}

/// In-process transport over any backend, still serializing requests/replies as
/// JSON strings so tests exercise the same wire contract.
pub struct LocalTransport<B: CuaBackend> {
    server: CuaServer<B>,
    next_id: u64,
}

impl<B: CuaBackend> LocalTransport<B> {
    pub fn new(backend: B, config: ServerConfig) -> Self {
        Self {
            server: CuaServer::new(backend, config),
            next_id: 1,
        }
    }
}

impl<B: CuaBackend> CuaTransport for LocalTransport<B> {
    fn request(&mut self, method: &str, params: Value) -> CuaResult<Value> {
        let id = format!("local-{}", self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let line = serde_json::to_string(&Request {
            id: id.clone(),
            method: method.to_string(),
            params,
        })
        .map_err(|error| {
            CuaError::new("NATIVE_PROTOCOL", format!("Cannot encode request: {error}"))
        })?;
        let reply = self
            .server
            .handle_line(&line)
            .ok_or_else(|| CuaError::new("NATIVE_PROTOCOL", "Local server produced no reply"))?;
        let response: Response = serde_json::from_str(&reply).map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Invalid local response: {error}"),
            )
        })?;
        if let Some(error) = response.error {
            return Err(error);
        }
        Ok(response.result.unwrap_or(Value::Null))
    }
}

/// Convenience in-process transport using the compiled platform backend.
pub fn local_platform_transport(allow_system_input: bool) -> CuaClient {
    let backend = PlatformBackend::new(BackendConfig {
        allow_system_input,
        session_id: None,
    });
    CuaClient::from_transport(Box::new(LocalTransport::new(
        backend,
        ServerConfig { allow_system_input },
    )))
}

/// Host CUA client over a transport.
pub struct CuaClient {
    transport: Box<dyn CuaTransport>,
}

impl CuaClient {
    /// Spawn the separate helper process.
    pub fn spawn(config: &HelperConfig) -> CuaResult<Self> {
        let process = HelperProcess::spawn(config)?;
        Ok(Self {
            transport: Box::new(process),
        })
    }

    pub fn from_transport(transport: Box<dyn CuaTransport>) -> Self {
        Self { transport }
    }

    pub fn request(&mut self, method: &str, params: Value) -> CuaResult<Value> {
        self.transport.request(method, params)
    }

    pub fn get_capabilities(&mut self) -> CuaResult<Value> {
        self.request("getCapabilities", json!({}))
    }

    pub fn get_app(&mut self, selector: &str) -> CuaResult<Value> {
        self.request("getApp", json!({ "selector": selector }))
    }

    pub fn permission_status(&mut self) -> CuaResult<Value> {
        self.request("permissionStatus", json!({}))
    }

    pub fn release_held_inputs(&mut self) -> CuaResult<Value> {
        self.request("releaseHeldInputs", json!({}))
    }
}

/// Convenience helper to resolve a helper executable path explicitly.
pub fn resolve_helper_path(explicit: Option<&Path>) -> PathBuf {
    explicit
        .map(Path::to_path_buf)
        .unwrap_or_else(default_helper_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_beside_finds_the_packaged_sibling_only() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join(if cfg!(windows) {
            "goble-app.exe"
        } else {
            "goble-app"
        });
        std::fs::write(&app, b"app").unwrap();
        assert_eq!(helper_beside(&app), None);

        let helper = dir.path().join(if cfg!(windows) {
            "goble-cua-helper.exe"
        } else {
            "goble-cua-helper"
        });
        std::fs::write(&helper, b"helper").unwrap();
        assert_eq!(helper_beside(&app), Some(helper));
    }
}
