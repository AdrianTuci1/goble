//! Per-application consent store with conversation-scoped and persistent grants,
//! refusals, revocation generations, and atomic locked writes.
//!
//! The store is shared by the host policy layer and is independent of native
//! helper processes. File state is opened fresh under an exclusive lock for
//! every authorization check, so revocation in one process is observed by all
//! others and old handles cannot silently regain access.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{CuaError, CuaResult};
use crate::protocol::AppAuthorization;

/// How the host policy treats an application selection without a saved grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ConsentMode {
    /// Require an explicit saved grant (the default; there is no interactive
    /// prompt in the core harness yet, so unknown apps are refused clearly).
    #[default]
    Ask,
    /// Automatically record a persistent grant for a selected application.
    Always,
    /// Refuse every application selection.
    Deny,
}

impl ConsentMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ConsentMode::Ask => "ask",
            ConsentMode::Always => "always",
            ConsentMode::Deny => "deny",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "ask" | "prompt" | "" => Some(ConsentMode::Ask),
            "always" | "allow" => Some(ConsentMode::Always),
            "deny" | "never" => Some(ConsentMode::Deny),
            _ => None,
        }
    }
}

/// Effective decision for one application identity in one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConsentDecision {
    Allow,
    Deny,
    Ask,
}

/// Stable, reusable identity of an application. `id` is a 64-character sha256.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppIdentity {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<String>,
    #[serde(default = "default_true")]
    pub persistable: bool,
}

fn default_true() -> bool {
    true
}

impl AppIdentity {
    pub fn from_authorization(auth: &AppAuthorization) -> Self {
        Self {
            id: auth.id.clone(),
            name: auth.name.clone(),
            executable_path: auth.executable_path.clone(),
            persistable: auth.persistable,
        }
    }
}

/// Derive the stable 64-hex identity for an application attribute.
/// `kind` is a platform attribute tag (`linux:desktop`, `linux:exe`, `macos:bundle`,
/// `windows:aumid`, ...) and `value` is the canonical attribute.
pub fn app_identity_id(kind: &str, value: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(kind.as_bytes());
    hasher.update(b":");
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredGrant {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<String>,
    #[serde(default = "default_true")]
    pub persistable: bool,
}

impl StoredGrant {
    fn from_identity(identity: &AppIdentity) -> Self {
        Self {
            id: identity.id.clone(),
            name: identity.name.clone(),
            executable_path: identity.executable_path.clone(),
            persistable: identity.persistable,
        }
    }

    fn to_identity(&self) -> AppIdentity {
        AppIdentity {
            id: self.id.clone(),
            name: self.name.clone(),
            executable_path: self.executable_path.clone(),
            persistable: self.persistable,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionConsent {
    pub decision: ConsentDecision,
    #[serde(default)]
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<StoredGrant>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConsent {
    pub identity: StoredGrant,
    #[serde(default)]
    pub revoked: u64,
    #[serde(default)]
    pub always: bool,
    #[serde(default)]
    pub sessions: BTreeMap<String, SessionConsent>,
}

/// Authoritative on-disk consent state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsentState {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub apps: BTreeMap<String, AppConsent>,
}

fn default_version() -> u32 {
    1
}

impl Default for ConsentState {
    fn default() -> Self {
        Self {
            version: 1,
            apps: BTreeMap::new(),
        }
    }
}

/// View used by a permission page: saved always-grants and refused apps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsentStatus {
    pub allowed_apps: Vec<AppIdentity>,
    pub blocked_apps: Vec<AppIdentity>,
    pub persistent_available: bool,
}

/// Profile-scoped JSON consent store with an adjacent advisory lock file.
#[derive(Debug, Clone)]
pub struct ConsentStore {
    path: PathBuf,
}

impl ConsentStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lock_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_os_string();
        name.push(".lock");
        PathBuf::from(name)
    }

    fn with_state<T>(
        &self,
        mutate: bool,
        op: impl FnOnce(&mut ConsentState) -> CuaResult<T>,
    ) -> CuaResult<T> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|error| {
                    CuaError::new(
                        "CONSENT_IO",
                        format!("Cannot create consent directory: {error}"),
                    )
                })?;
            }
        }
        let lock_file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(self.lock_path())
            .map_err(|error| {
                CuaError::new("CONSENT_IO", format!("Cannot open consent lock: {error}"))
            })?;
        lock_file.lock_exclusive().map_err(|error| {
            CuaError::new("CONSENT_IO", format!("Cannot lock consent store: {error}"))
        })?;
        let result = (|| {
            let mut state = self.load_unlocked()?;
            let outcome = op(&mut state)?;
            if mutate {
                self.save_unlocked(&state)?;
            }
            Ok(outcome)
        })();
        let _ = FileExt::unlock(&lock_file);
        result
    }

    fn load_unlocked(&self) -> CuaResult<ConsentState> {
        if !self.path.exists() {
            return Ok(ConsentState::default());
        }
        let mut file = File::open(&self.path).map_err(|error| {
            CuaError::new("CONSENT_IO", format!("Cannot open consent store: {error}"))
        })?;
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(|error| {
            CuaError::new("CONSENT_IO", format!("Cannot read consent store: {error}"))
        })?;
        if text.trim().is_empty() {
            return Ok(ConsentState::default());
        }
        serde_json::from_str(&text).map_err(|error| {
            CuaError::new(
                "CONSENT_CORRUPT",
                format!("Consent store is not valid JSON: {error}"),
            )
        })
    }

    fn save_unlocked(&self, state: &ConsentState) -> CuaResult<()> {
        let text = serde_json::to_vec_pretty(state).map_err(|error| {
            CuaError::new(
                "CONSENT_IO",
                format!("Cannot encode consent store: {error}"),
            )
        })?;
        let tmp = self.path.with_extension("json.tmp");
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(|error| {
            CuaError::new("CONSENT_IO", format!("Cannot write consent store: {error}"))
        })?;
        file.write_all(&text).map_err(|error| {
            CuaError::new("CONSENT_IO", format!("Cannot write consent store: {error}"))
        })?;
        file.sync_all().map_err(|error| {
            CuaError::new("CONSENT_IO", format!("Cannot sync consent store: {error}"))
        })?;
        fs::rename(&tmp, &self.path).map_err(|error| {
            CuaError::new(
                "CONSENT_IO",
                format!("Cannot replace consent store: {error}"),
            )
        })?;
        Ok(())
    }

    pub fn snapshot(&self) -> CuaResult<ConsentState> {
        self.with_state(false, |state| Ok(state.clone()))
    }

    pub fn status(&self) -> CuaResult<ConsentStatus> {
        let state = self.snapshot()?;
        let mut allowed = Vec::new();
        let mut blocked = Vec::new();
        for app in state.apps.values() {
            if app.always {
                allowed.push(app.identity.to_identity());
            } else if app
                .sessions
                .values()
                .any(|session| session.decision == ConsentDecision::Deny)
            {
                blocked.push(app.identity.to_identity());
            }
        }
        Ok(ConsentStatus {
            allowed_apps: allowed,
            blocked_apps: blocked,
            persistent_available: true,
        })
    }

    /// Read the effective decision for `identity` in `session_id`.
    pub fn check(&self, identity: &AppIdentity, session_id: &str) -> CuaResult<ConsentDecision> {
        let state = self.snapshot()?;
        let Some(app) = state.apps.get(&identity.id) else {
            return Ok(ConsentDecision::Ask);
        };
        if app.always {
            return Ok(ConsentDecision::Allow);
        }
        Ok(app
            .sessions
            .get(session_id)
            .map(|session| session.decision)
            .unwrap_or(ConsentDecision::Ask))
    }

    /// Grant conversation-scoped access.
    pub fn grant_session(&self, identity: &AppIdentity, session_id: &str) -> CuaResult<()> {
        self.with_state(true, |state| {
            mutate_app(state, identity, |app| {
                let revision = app
                    .sessions
                    .get(session_id)
                    .map(|session| session.revision + 1)
                    .unwrap_or(1);
                app.sessions.insert(
                    session_id.to_string(),
                    SessionConsent {
                        decision: ConsentDecision::Allow,
                        revision,
                        identity: Some(StoredGrant::from_identity(identity)),
                    },
                );
                Ok(())
            })
        })
    }

    /// Grant durable access for every session selecting this identity.
    pub fn grant_always(&self, identity: &AppIdentity, session_id: &str) -> CuaResult<()> {
        self.with_state(true, |state| {
            mutate_app(state, identity, |app| {
                app.always = true;
                app.identity = StoredGrant::from_identity(identity);
                let revision = app
                    .sessions
                    .get(session_id)
                    .map(|session| session.revision + 1)
                    .unwrap_or(1);
                app.sessions.insert(
                    session_id.to_string(),
                    SessionConsent {
                        decision: ConsentDecision::Allow,
                        revision,
                        identity: Some(StoredGrant::from_identity(identity)),
                    },
                );
                Ok(())
            })
        })
    }

    /// Record a refusal for this conversation.
    pub fn deny(&self, identity: &AppIdentity, session_id: &str) -> CuaResult<()> {
        self.with_state(true, |state| {
            mutate_app(state, identity, |app| {
                let revision = app
                    .sessions
                    .get(session_id)
                    .map(|session| session.revision + 1)
                    .unwrap_or(1);
                app.sessions.insert(
                    session_id.to_string(),
                    SessionConsent {
                        decision: ConsentDecision::Deny,
                        revision,
                        identity: Some(StoredGrant::from_identity(identity)),
                    },
                );
                Ok(())
            })
        })
    }

    /// Revoke all saved/session access, bump the revocation generation and mark
    /// every session as denied.
    pub fn revoke(&self, app_id: &str) -> CuaResult<()> {
        self.with_state(true, |state| {
            let Some(app) = state.apps.get_mut(app_id) else {
                return Ok(());
            };
            app.always = false;
            app.revoked = app.revoked.saturating_add(1);
            for session in app.sessions.values_mut() {
                session.decision = ConsentDecision::Deny;
                session.revision = session.revision.saturating_add(1);
            }
            Ok(())
        })
    }

    /// Clear refusals without restoring any old handle or saved grant.
    pub fn retry_approval(&self, app_id: &str) -> CuaResult<()> {
        self.with_state(true, |state| {
            let Some(app) = state.apps.get_mut(app_id) else {
                return Ok(());
            };
            for session in app.sessions.values_mut() {
                if session.decision == ConsentDecision::Deny {
                    session.decision = ConsentDecision::Ask;
                    session.revision = session.revision.saturating_add(1);
                }
            }
            Ok(())
        })
    }

    /// Enforce the policy mode plus persisted decisions for one app selection.
    pub fn authorize(
        &self,
        mode: ConsentMode,
        identity: &AppIdentity,
        session_id: &str,
    ) -> CuaResult<()> {
        if mode == ConsentMode::Deny {
            return Err(CuaError::new(
                "APP_ACCESS_DENIED",
                format!(
                    "Computer use is configured to deny application access ({})",
                    identity.name
                ),
            ));
        }
        let decision = self.check(identity, session_id)?;
        match decision {
            ConsentDecision::Allow => Ok(()),
            ConsentDecision::Deny => Err(CuaError::new(
                "APP_ACCESS_DENIED",
                format!(
                    "Application access for {} was denied or revoked; select it again only after the user approves",
                    identity.name
                ),
            )),
            ConsentDecision::Ask => match mode {
                ConsentMode::Always => {
                    if identity.persistable {
                        self.grant_always(identity, session_id)
                    } else {
                        self.grant_session(identity, session_id)
                    }
                }
                ConsentMode::Ask => Err(CuaError::new(
                    "APP_APPROVAL_REQUIRED",
                    format!(
                        "Application access for {} requires consent; grant it in Computer Use permissions or set [cua] consent = \"always\"",
                        identity.name
                    ),
                )),
                ConsentMode::Deny => unreachable!(),
            },
        }
    }

    /// Ensure a previously authorized handle is still permitted, rejecting
    /// revoked or cross-session access.
    pub fn require_access(
        &self,
        mode: ConsentMode,
        identity: &AppIdentity,
        session_id: &str,
    ) -> CuaResult<()> {
        if mode == ConsentMode::Deny {
            return Err(CuaError::new(
                "APP_ACCESS_REVOKED",
                format!(
                    "Application access for {} is disabled by policy",
                    identity.name
                ),
            ));
        }
        match self.check(identity, session_id)? {
            ConsentDecision::Allow => Ok(()),
            ConsentDecision::Deny => Err(CuaError::new(
                "APP_ACCESS_REVOKED",
                format!(
                    "Application access for {} was revoked; acquire a fresh handle after consent",
                    identity.name
                ),
            )),
            ConsentDecision::Ask => Err(CuaError::new(
                "APP_ACCESS_REQUIRED",
                format!(
                    "Select {} with getApp and obtain consent before observing or controlling it",
                    identity.name
                ),
            )),
        }
    }
}

fn mutate_app(
    state: &mut ConsentState,
    identity: &AppIdentity,
    op: impl FnOnce(&mut AppConsent) -> CuaResult<()>,
) -> CuaResult<()> {
    let app = state
        .apps
        .entry(identity.id.clone())
        .or_insert_with(|| AppConsent {
            identity: StoredGrant::from_identity(identity),
            revoked: 0,
            always: false,
            sessions: BTreeMap::new(),
        });
    app.identity = StoredGrant::from_identity(identity);
    op(app)
}
