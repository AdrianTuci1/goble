//! Host integration for Computer Use: the `computer_use` tool, policy and
//! per-application consent gating, audit logging, and the lazy connection to
//! the separate `goble-cua-helper` process (or an in-process transport for
//! tests).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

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
                let result = state
                    .client
                    .as_mut()
                    .unwrap()
                    .request(method, params.clone())
                    .map_err(cua_to_anyhow)?;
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
            let mut result = state
                .client
                .as_mut()
                .unwrap()
                .request(method, params.clone())
                .map_err(cua_to_anyhow)?;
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

/// Execute a `computer_use` call from the harness dispatcher.
pub(crate) fn execute_computer_use(
    runtime: Option<&CuaToolRuntime>,
    arguments: &Value,
    depth: u32,
) -> Result<String> {
    let Some(runtime) = runtime else {
        return Err(anyhow::anyhow!(
            "CUA_DISABLED: Computer use is disabled; enable [cua] enabled = true in config.toml (Plugins → Computer Use)"
        ));
    };
    runtime.execute(arguments, depth)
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
