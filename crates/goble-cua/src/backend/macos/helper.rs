//! Locate, launch and supervise the bundled Swift macOS native helper app.
//!
//! The Swift helper is a standalone signed `.app` bundle (`goble-cua-helper.app`)
//! that owns the Accessibility and Screen Recording TCC identity. It speaks the
//! same JSON-lines request/response envelope as `goble-cua-helper`; this module
//! is only the transport/supervision boundary.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::{CuaError, CuaResult};
use crate::protocol::{Request, Response};

/// Executable name inside the signed helper bundle.
pub const NATIVE_EXECUTABLE: &str = "goble-cua-native";
const APP_NAMES: [&str; 2] = ["goble-cua-helper.app", "goble-cua-helper-dev.app"];

/// A live stdio connection to the Swift helper proxy. The proxy starts or joins
/// the shared signed application service through LaunchServices and owns no AX
/// or input state itself.
pub struct SwiftHelper {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    timeout: Duration,
    next_id: u64,
}

impl SwiftHelper {
    pub fn spawn(executable: &Path, timeout: Duration) -> CuaResult<Self> {
        let mut command = Command::new(executable);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = command.spawn().map_err(|error| {
            CuaError::new(
                "HELPER_UNAVAILABLE",
                format!(
                    "Cannot start macOS native helper at {}: {error}",
                    executable.display()
                ),
            )
        })?;
        let stdin = child.stdin.take().ok_or_else(|| {
            CuaError::new(
                "HELPER_UNAVAILABLE",
                "macOS native helper stdin is not available",
            )
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            CuaError::new(
                "HELPER_UNAVAILABLE",
                "macOS native helper stdout is not available",
            )
        })?;
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("goble-cua-macos-native-reader".to_string())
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
                    format!("macOS native helper reader failed: {error}"),
                )
            })?;
        Ok(Self {
            child,
            stdin: Some(stdin),
            lines: receiver,
            timeout,
            next_id: 1,
        })
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn request(&mut self, method: &str, params: Value) -> CuaResult<Value> {
        let id = format!("goble-macos-{}", self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let frame = serde_json::to_string(&Request {
            id: id.clone(),
            method: method.to_string(),
            params,
        })
        .map_err(|error| {
            CuaError::new(
                "NATIVE_PROTOCOL",
                format!("Cannot encode macOS helper request: {error}"),
            )
        })?;
        let stdin = self.stdin.as_mut().ok_or_else(|| {
            CuaError::new(
                "NATIVE_CLOSED",
                "macOS native helper is closed; select applications again",
            )
        })?;
        if writeln!(stdin, "{frame}").is_err() || stdin.flush().is_err() {
            let failure = CuaError::new(
                "NATIVE_EOF",
                "macOS native helper connection closed while writing the request",
            );
            self.terminate();
            return Err(failure);
        }
        loop {
            let line = match self.lines.recv_timeout(self.timeout) {
                Ok(line) => line,
                Err(RecvTimeoutError::Timeout) => {
                    let failure = CuaError::new(
                        "NATIVE_TIMEOUT",
                        format!("{method} exceeded {} ms", self.timeout.as_millis()),
                    );
                    self.terminate();
                    return Err(failure);
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let failure = CuaError::new(
                        "NATIVE_EOF",
                        "macOS native helper connection ended; select applications again",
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
                        format!("Invalid macOS native helper response: {error}"),
                    );
                    self.terminate();
                    return Err(failure);
                }
            };
            if response.id != id {
                // Diagnostics/late replies never satisfy the single-flight request.
                continue;
            }
            if let Some(error) = response.error {
                return Err(map_swift_error(error));
            }
            return Ok(response.result.unwrap_or(Value::Null));
        }
    }

    /// Kill and reap immediately after a timeout or transport failure, where
    /// the proxy may be stuck and cannot drain its stdin.
    fn terminate(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Closing stdin asks the Swift proxy to drain and disconnect so the shared
    /// daemon releases held keys/buttons; fall back to termination after a
    /// short grace period.
    pub fn shutdown(&mut self) {
        self.stdin.take();
        let deadline = Instant::now() + Duration::from_secs(3);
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
}

impl Drop for SwiftHelper {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Map Swift-helper protocol codes onto Goble's stable error vocabulary.
pub fn map_swift_error(error: CuaError) -> CuaError {
    match error.code.as_str() {
        "INVALID_ARGUMENT" => CuaError::new("INVALID_PARAMS", error.message),
        "AMBIGUOUS_APP" => CuaError::new("APP_AMBIGUOUS", error.message),
        _ => error,
    }
}

/// Resolve an explicit/env helper override or the packaged/development app.
pub fn resolve_helper_path(explicit: Option<&Path>) -> CuaResult<PathBuf> {
    let mut searched: Vec<String> = Vec::new();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = explicit {
        candidates.push(path.to_path_buf());
    }
    for key in ["GOBLE_CUA_MACOS_HELPER", "GOBLE_CUA_MACOS_HELPER_APP"] {
        if let Ok(value) = std::env::var(key) {
            if !value.trim().is_empty() {
                candidates.push(PathBuf::from(value));
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for app in APP_NAMES {
                candidates.push(dir.join(app).join("Contents/MacOS").join(NATIVE_EXECUTABLE));
                for parent in ["Resources", "Helpers"] {
                    candidates.push(
                        dir.join("..")
                            .join(parent)
                            .join(app)
                            .join("Contents/MacOS")
                            .join(NATIVE_EXECUTABLE),
                    );
                }
            }
        }
    }
    // Source/development builds keep the signed app generation under the crate.
    let architecture = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let dev_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("native")
        .join("macos")
        .join("bin")
        .join(format!("darwin-{architecture}"))
        .join("current.json");
    candidates.push(dev_root);

    for candidate in candidates {
        searched.push(candidate.display().to_string());
        if let Some(resolved) = resolve_candidate(&candidate) {
            return Ok(resolved);
        }
    }
    Err(CuaError::new(
        "HELPER_UNAVAILABLE",
        format!(
            "Cannot locate the signed macOS native helper ({} or {}). Build it with scripts/build-macos-cua-helper.sh and set GOBLE_CUA_MACOS_HELPER to the executable or .app bundle. Searched: {}",
            APP_NAMES[0],
            APP_NAMES[1],
            searched.join(", ")
        ),
    ))
}

fn resolve_candidate(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        if path.file_name().and_then(|name| name.to_str()) == Some("current.json") {
            return resolve_receipt(path);
        }
        return Some(fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
    }
    if path.is_dir() {
        if path.extension().and_then(|ext| ext.to_str()) == Some("app") {
            return resolve_app_bundle(path);
        }
        if path.join("current.json").is_file() {
            return resolve_receipt(&path.join("current.json"));
        }
        if let Some(found) = resolve_app_bundle(path) {
            return Some(found);
        }
        for app in APP_NAMES {
            if let Some(found) = resolve_app_bundle(&path.join(app)) {
                return Some(found);
            }
        }
    }
    None
}

fn resolve_receipt(receipt: &Path) -> Option<PathBuf> {
    let directory = receipt.parent()?;
    let text = fs::read_to_string(receipt).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let bundle = value.get("bundle")?.as_str()?;
    let generation = directory.join(bundle);
    for app in APP_NAMES {
        if let Some(found) = resolve_app_bundle(&generation.join(app)) {
            return Some(found);
        }
    }
    None
}

fn resolve_app_bundle(app: &Path) -> Option<PathBuf> {
    let executable = app.join("Contents/MacOS").join(NATIVE_EXECUTABLE);
    if executable.is_file() {
        return Some(fs::canonicalize(&executable).unwrap_or(executable));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_helper_app(root: &Path, app_name: &str) -> PathBuf {
        let executable = root
            .join(app_name)
            .join("Contents")
            .join("MacOS")
            .join(NATIVE_EXECUTABLE);
        std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
        std::fs::write(&executable, b"helper").unwrap();
        executable
    }

    #[test]
    fn a_packaged_helper_app_bundle_resolves_to_its_executable() {
        let dir = tempfile::tempdir().unwrap();
        let executable = fake_helper_app(&dir.path().join("Helpers"), "goble-cua-helper.app");
        let app = dir.path().join("Helpers").join("goble-cua-helper.app");
        let resolved = resolve_candidate(&app).expect("helper app resolves");
        assert_eq!(resolved, fs::canonicalize(&executable).unwrap());
    }

    #[test]
    fn a_content_addressed_receipt_directory_resolves_the_release_generation() {
        let dir = tempfile::tempdir().unwrap();
        let generation = dir.path().join("abc123");
        let executable = fake_helper_app(&generation, "goble-cua-helper.app");
        std::fs::write(dir.path().join("current.json"), r#"{"bundle":"abc123"}"#).unwrap();
        let resolved = resolve_candidate(dir.path()).expect("receipt directory resolves");
        assert_eq!(resolved, fs::canonicalize(&executable).unwrap());
    }
}
