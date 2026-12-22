//! Host integration for Computer Use: the `computer_use` tool, policy and
//! per-application consent gating, audit logging, and the lazy connection to
//! the separate `goble-cua-helper` process (or an in-process transport for
//! tests).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use goble_cua::backend::{BackendConfig, PlatformBackend};
use goble_cua::client::{CuaClient, HelperConfig, LocalTransport};
use goble_cua::consent::{AppIdentity, ConsentStore};
use goble_cua::policy::CuaPolicy;
use goble_cua::protocol::AppAuthorization;
use goble_cua::server::ServerConfig;
use goble_cua::CuaError;

use crate::config::CuaConfig;
use crate::llm::ToolDefinition;

use super::audit::append_cua_audit;

/// Tool name registered in the harness discovery catalog.
pub const COMPUTER_USE_TOOL: &str = "computer_use";

struct CuaState {
    client: Option<CuaClient>,
    handles: HashMap<String, AppIdentity>,
}

/// Host-side computer-use runtime owned by one harness/turn tree.
pub struct CuaToolRuntime {
    policy: CuaPolicy,
    store: ConsentStore,
    audit_path: Option<PathBuf>,
    in_process: bool,
    state: Mutex<CuaState>,
}

impl CuaToolRuntime {
    /// Build from a validated policy; paths default under `~/.goble` unless
    /// the policy or environment names them.
    pub fn new(policy: CuaPolicy, in_process: bool) -> Self {
        let consent_path = policy
            .consent_store_path
            .clone()
            .or_else(|| {
                std::env::var("GOBLE_CUA_CONSENT_STORE")
                    .ok()
                    .filter(|value| !value.trim().is_empty())
                    .map(PathBuf::from)
            })
            .unwrap_or_else(default_consent_path);
        let audit_path = std::env::var("GOBLE_CUA_AUDIT_LOG")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .or_else(default_audit_path);
        let store = ConsentStore::new(consent_path);
        Self {
            policy,
            store,
            audit_path,
            in_process,
            state: Mutex::new(CuaState {
                client: None,
                handles: HashMap::new(),
            }),
        }
    }

    /// Build from `[cua]` config and the conversation id used as the consent
    /// session.
    pub fn from_config(
        config: &CuaConfig,
        session_id: impl Into<String>,
        in_process: bool,
    ) -> Self {
        let session_id = session_id.into();
        let helper_path = config
            .helper_path
            .as_ref()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from);
        let consent_store_path = config
            .consent_store
            .as_ref()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from);
        let policy = CuaPolicy {
            enabled: config.enabled,
            allow_system_input: config.allow_system_input,
            consent: config.consent_mode(),
            session_id: session_id.clone(),
            helper_path,
            consent_store_path,
        };
        let audit_override = config
            .audit_log
            .as_ref()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from);
        let mut runtime = Self::new(policy, in_process);
        if audit_override.is_some() {
            runtime.audit_path = audit_override;
        }
        runtime
    }

    pub fn with_audit_path(mut self, path: PathBuf) -> Self {
        self.audit_path = Some(path);
        self
    }

    pub fn policy(&self) -> &CuaPolicy {
        &self.policy
    }

    pub fn consent_store(&self) -> &ConsentStore {
        &self.store
    }

    fn ensure_client(&self, state: &mut CuaState) -> Result<()> {
        if state.client.is_some() {
            return Ok(());
        }
        let client = if self.in_process {
            let backend = PlatformBackend::new(BackendConfig {
                allow_system_input: self.policy.allow_system_input,
                session_id: Some(self.policy.session_id.clone()),
            });
            CuaClient::from_transport(Box::new(LocalTransport::new(
                backend,
                ServerConfig {
                    allow_system_input: self.policy.allow_system_input,
                },
            )))
        } else {
            let helper_path = self
                .policy
                .helper_path
                .clone()
                .unwrap_or_else(goble_cua::client::default_helper_path);
            CuaClient::spawn(&HelperConfig {
                helper_path,
                allow_system_input: self.policy.allow_system_input,
                timeout: Duration::from_secs(30),
            })
            .map_err(cua_to_anyhow)?
        };
        state.client = Some(client);
        Ok(())
    }

    /// Execute one `computer_use` tool call. `depth` is the sub-agent depth
    /// (0 for the main agent); sub-agents cannot use system input.
    pub fn execute(&self, arguments: &Value, depth: u32) -> Result<String> {
        self.execute_with_context(arguments, depth, None)
    }

    /// Execute one `computer_use` call with the turn's workspace directory so
    /// screenshot PNGs are admitted into `<workspace>/attachments` (matching
    /// the worker attachment store) instead of staying inline base64 in the
    /// transcript and model request.
    pub fn execute_with_context(
        &self,
        arguments: &Value,
        depth: u32,
        workspace_dir: Option<&Path>,
    ) -> Result<String> {
        let method = arguments
            .get("method")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|method| !method.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!("INVALID_REQUEST: computer_use requires a non-empty method")
            })?;
        let params = arguments
            .get("params")
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !params.is_object() {
            return Err(anyhow::anyhow!(
                "INVALID_REQUEST: computer_use params must be a JSON object"
            ));
        }
        let is_subagent = depth > 0;
        self.policy.require_enabled().map_err(cua_to_anyhow)?;
        let level = self
            .policy
            .authorize_operation(method, &params, is_subagent)
            .map_err(cua_to_anyhow)?;
        let app_handle = params
            .get("appHandle")
            .and_then(Value::as_str)
            .map(str::to_string);

        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("NATIVE_ERROR: computer-use runtime lock was poisoned"))?;
        let outcome = (|| -> Result<Value> {
            self.ensure_client(&mut state)?;
            // Application consent is checked before any app-scoped operation,
            // including getApp (which returns the application identity).
            if method == "getApp" {
                let result = match state
                    .client
                    .as_mut()
                    .unwrap()
                    .request(method, params.clone())
                {
                    Ok(result) => result,
                    Err(error) => {
                        if is_transport_error(&error) {
                            state.client = None;
                            state.handles.clear();
                        }
                        return Err(cua_to_anyhow(error));
                    }
                };
                let authorization_value =
                    result.get("authorization").cloned().ok_or_else(|| {
                        anyhow::anyhow!(
                            "NATIVE_PROTOCOL: getApp returned no authorization identity"
                        )
                    })?;
                let auth: AppAuthorization =
                    serde_json::from_value(authorization_value).map_err(|error| {
                        anyhow::anyhow!(
                            "NATIVE_PROTOCOL: invalid application authorization: {error}"
                        )
                    })?;
                let identity = AppIdentity::from_authorization(&auth);
                self.store
                    .authorize(self.policy.consent, &identity, &self.policy.session_id)
                    .map_err(cua_to_anyhow)?;
                if let Some(handle) = result.get("appHandle").and_then(Value::as_str) {
                    state.handles.insert(handle.to_string(), identity);
                }
                return Ok(result);
            }
            if let Some(handle) = app_handle.as_deref() {
                if method != "getApp" {
                    let identity = state.handles.get(handle).ok_or_else(|| {
                        cua_to_anyhow(CuaError::new(
                            "APP_ACCESS_REQUIRED",
                            "Select the application with getApp and obtain user consent before reading or controlling it",
                        ))
                    })?;
                    self.store
                        .require_access(self.policy.consent, identity, &self.policy.session_id)
                        .map_err(cua_to_anyhow)?;
                }
            }
            let mut result = match state
                .client
                .as_mut()
                .unwrap()
                .request(method, params.clone())
            {
                Ok(result) => result,
                Err(error) => {
                    if is_transport_error(&error) {
                        state.client = None;
                        state.handles.clear();
                    }
                    return Err(cua_to_anyhow(error));
                }
            };
            if method == "screenshot" {
                admit_cua_screenshot(&mut result, workspace_dir)?;
            }
            if method == "getCapabilities" {
                if let Some(object) = result.as_object_mut() {
                    object.insert(
                        "systemInputAllowed".to_string(),
                        json!(self.policy.system_input_allowed(is_subagent)),
                    );
                    object.insert(
                        "policy".to_string(),
                        json!({
                            "enabled": self.policy.enabled,
                            "allowSystemInput": self.policy.allow_system_input,
                            "consent": self.policy.consent.as_str(),
                            "systemInputAllowed": self.policy.system_input_allowed(is_subagent),
                        }),
                    );
                }
            }
            Ok(result)
        })();

        let audit_ok = outcome.is_ok();
        let error_code = outcome.as_ref().err().and_then(|error| {
            error
                .to_string()
                .split(':')
                .next()
                .map(str::trim)
                .map(str::to_string)
        });
        if let Some(path) = &self.audit_path {
            let record = crate::harness::cua::AuditRecordInput {
                session_id: self.policy.session_id.clone(),
                method: method.to_string(),
                app_handle: app_handle.clone(),
                disruption_level: level.number(),
                ok: audit_ok,
                error_code,
            };
            let _ = append_cua_audit(path, &record);
        }
        match outcome {
            Ok(value) => {
                Ok(serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string()))
            }
            Err(error) => Err(error),
        }
    }
}

fn default_consent_path() -> PathBuf {
    crate::app_home::home_dir()
        .map(|dir| dir.join("cua-consent.json"))
        .unwrap_or_else(|_| PathBuf::from(".goble/cua-consent.json"))
}

fn default_audit_path() -> Option<PathBuf> {
    crate::app_home::home_dir()
        .ok()
        .map(|dir| dir.join("cua-audit.jsonl"))
}

fn cua_to_anyhow(error: CuaError) -> anyhow::Error {
    anyhow::anyhow!("{}: {}", error.code, error.message)
}

/// Transport failures mean the helper process is gone or stuck (the client has
/// already killed and reaped it on timeout/IO failure). Drop the client and
/// the old handles so the next call spawns a fresh helper and applications are
/// selected again rather than replaying stale state.
fn is_transport_error(error: &CuaError) -> bool {
    matches!(
        error.code.as_str(),
        "HELPER_UNAVAILABLE"
            | "NATIVE_EOF"
            | "NATIVE_IO"
            | "NATIVE_PROTOCOL"
            | "NATIVE_TIMEOUT"
            | "NATIVE_CLOSED"
            | "NATIVE_STARTUP"
    )
}

/// Execute a `computer_use` call from the harness dispatcher.
pub(crate) fn execute_computer_use(
    runtime: Option<&CuaToolRuntime>,
    arguments: &Value,
    depth: u32,
    workspace_dir: Option<&Path>,
) -> Result<String> {
    let Some(runtime) = runtime else {
        return Err(anyhow::anyhow!(
            "CUA_DISABLED: Computer use is disabled; enable [cua] enabled = true in config.toml (Plugins → Computer Use)"
        ));
    };
    runtime.execute_with_context(arguments, depth, workspace_dir)
}

/// Largest screenshot PNG accepted into the attachment store.
pub const MAX_CUA_SCREENSHOT_BYTES: usize = 32 * 1024 * 1024;

/// Admit a `computer_use` screenshot result into Goble's file attachment
/// store (`<workspace>/attachments`, or `~/.goble/attachments` when there is
/// no workspace) and replace the inline base64 in the protocol result with an
/// attachment reference, a markdown image link and metadata. The PNG bytes are
/// written atomically with owner-only permissions.
pub(crate) fn admit_cua_screenshot(
    result: &mut Value,
    workspace_dir: Option<&Path>,
) -> Result<()> {
    let object = result.as_object_mut().ok_or_else(|| {
        anyhow::anyhow!("ATTACHMENT_FAILED: screenshot result is not a JSON object")
    })?;
    let Some(data) = object.get("data").and_then(Value::as_str) else {
        // A backend that already returned an admitted attachment is a no-op.
        return Ok(());
    };
    let mime_type = object
        .get("mimeType")
        .and_then(Value::as_str)
        .unwrap_or("image/png")
        .to_string();
    if mime_type != "image/png" {
        return Err(anyhow::anyhow!(
            "ATTACHMENT_FAILED: unsupported screenshot mime type {mime_type:?}"
        ));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|error| anyhow::anyhow!("ATTACHMENT_FAILED: invalid screenshot base64: {error}"))?;
    if bytes.is_empty() {
        return Err(anyhow::anyhow!("ATTACHMENT_FAILED: screenshot PNG is empty"));
    }
    if bytes.len() > MAX_CUA_SCREENSHOT_BYTES {
        return Err(anyhow::anyhow!(
            "ATTACHMENT_FAILED: screenshot is {} bytes; the limit is {}",
            bytes.len(),
            MAX_CUA_SCREENSHOT_BYTES
        ));
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(anyhow::anyhow!(
            "ATTACHMENT_FAILED: screenshot payload is not a PNG image"
        ));
    }
    let directory = screenshot_store_dir(workspace_dir)?;
    std::fs::create_dir_all(&directory).with_context(|| {
        format!(
            "ATTACHMENT_FAILED: cannot create attachment directory {}",
            directory.display()
        )
    })?;
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let id = uuid::Uuid::new_v4().to_string();
    let short_id: String = id.chars().take(8).collect();
    let file_name = format!("cua-screenshot-{now_ms}-{short_id}.png");
    let final_path = directory.join(&file_name);
    let temporary = directory.join(format!(".{file_name}.tmp"));
    let write = (|| -> std::io::Result<()> {
        std::fs::write(&temporary, &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&temporary, &final_path)?;
        Ok(())
    })();
    if let Err(error) = write {
        let _ = std::fs::remove_file(&temporary);
        return Err(anyhow::anyhow!(
            "ATTACHMENT_FAILED: cannot write screenshot attachment {}: {error}",
            final_path.display()
        ));
    }
    let saved_path = std::fs::canonicalize(&final_path).unwrap_or(final_path);
    let path_text = saved_path.to_string_lossy().into_owned();
    let width = object.get("pixelWidth").and_then(Value::as_u64);
    let height = object.get("pixelHeight").and_then(Value::as_u64);
    let window_id = object
        .get("windowId")
        .and_then(Value::as_str)
        .unwrap_or("window");
    let sha256 = hex::encode(Sha256::digest(&bytes));
    let alt = format!("Computer-use screenshot of window {window_id}");
    let markdown = format!(
        "![{}]({})",
        alt.replace('[', "(").replace(']', ")"),
        markdown_path(&path_text)
    );
    object.remove("data");
    object.insert("dataOmitted".to_string(), Value::Bool(true));
    object.insert("savedPath".to_string(), Value::String(path_text.clone()));
    object.insert(
        "attachment".to_string(),
        json!({
            "id": id,
            "kind": "image",
            "path": path_text,
            "mimeType": mime_type,
            "bytes": bytes.len(),
            "sha256": sha256,
            "width": width,
            "height": height,
        }),
    );
    object.insert("markdown".to_string(), Value::String(markdown));
    Ok(())
}

fn screenshot_store_dir(workspace_dir: Option<&Path>) -> Result<PathBuf> {
    if let Some(directory) = workspace_dir.filter(|path| !path.as_os_str().is_empty()) {
        return Ok(directory.join("attachments"));
    }
    let home = crate::app_home::home_dir()
        .context("ATTACHMENT_FAILED: cannot resolve the Goble home directory")?;
    Ok(home.join("attachments"))
}

/// Percent-encode the characters that would end or alter a markdown link
/// destination while keeping the absolute path readable.
fn markdown_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        match ch {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            other => out.push(other),
        }
    }
    out
}

/// All method names exposed by the `computer_use` tool schema.
pub fn computer_use_methods() -> Vec<String> {
    let mut methods: Vec<String> = goble_cua::PUBLIC_METHODS
        .iter()
        .chain(goble_cua::NATIVE_ONLY_METHODS.iter())
        .map(|method| (*method).to_string())
        .collect();
    methods.sort();
    methods.dedup();
    methods
}

/// Discovery definition for the `computer_use` tool. It is registered only
/// when `[cua] enabled = true`, like every other optional capability.
pub fn computer_use_tool_definition() -> ToolDefinition {
    ToolDefinition {
        name: COMPUTER_USE_TOOL.to_string(),
        description: "Operate native desktop applications through the Goble computer-use helper using the shared CUA JSON vocabulary. Pass `method` and `params`. Background-first policy: level 4 operations (AX invoke/set/select and window-directed input) move no cursor; level 3 `show` restores a window without activation; level 2 `activate` explicitly requests foreground focus; level 1 system pointer/keyboard input (`useSystemPointer`/`useSystemInput`) is disabled by default and only allowed when `[cua] allow_system_input = true` (and never in sub-agents). Application access requires consent (`getApp` selects and checks the per-app consent store; config `[cua] consent = \"ask\" | \"always\" | \"deny\"`). Start with `getCapabilities`, then `getApp`, `listWindows`, `getState` (element ids are valid only for the latest snapshot), and element/mouse/keyboard actions. Use `getActionSchema` to inspect the four disruption levels and element actions."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "method": {
                    "type": "string",
                    "enum": computer_use_methods(),
                    "description": "CUA operation name: getCapabilities, listApps, findApps, getApp, launchApp, activate, show, listWindows, getState, listActions, getActionSchema, performAction, invoke, setValue, selectText, toggleMouse, mouseMove, click, drag, scroll, pressKey, sendKeyEvent, typeText, paste, screenshot, or native permission/held-input control."
                },
                "params": {
                    "type": "object",
                    "description": "Method parameters using the shared CUA protocol (appHandle, windowId, snapshotId, elementId, coordinates, text, modifiers, useSystemPointer/useSystemInput, ...)."
                }
            },
            "required": ["method", "params"],
            "additionalProperties": false
        }),
    }
}

/// Small input struct used by the audit helper.
pub(crate) struct AuditRecordInput {
    pub session_id: String,
    pub method: String,
    pub app_handle: Option<String>,
    pub disruption_level: u8,
    pub ok: bool,
    pub error_code: Option<String>,
}
