//! Goble Computer Use (CUA): a pure-Rust protocol, consent/policy layer, and
//! per-OS native backends behind one helper binary (`goble-cua-helper`).
//!
//! The wire protocol is JSON Lines: every request is
//! `{"id":"<id>","method":"<method>","params":{...}}` and every response is
//! either `{"id":"<id>","result":...}` or
//! `{"id":"<id>","error":{"code":"...","message":"..."}}`. A host-only
//! cancellation frame `{"type":"cancel","id":"<id>"}` is accepted by the helper.
//!
//! The codebase compiles one native backend per target with `cfg(target_os)`:
//! Linux (X11 + AT-SPI, Wayland capability reporting), macOS (Rust provider
//! over the bundled signed MIT-licensed Swift helper app) and Windows (the
//! separately packaged MIT-DSH-derived `.NET`/UIA helper behind this same
//! helper/protocol surface) are implemented.

pub mod audit;
pub mod backend;
pub mod client;
pub mod consent;
pub mod error;
pub mod policy;
pub mod protocol;
pub mod server;

pub use backend::{CuaBackend, PlatformBackend};
pub use client::{CuaClient, HelperConfig, HelperProcess};
pub use consent::{
    app_identity_id, AppConsent, AppIdentity, ConsentDecision, ConsentMode, ConsentState,
    ConsentStatus, ConsentStore,
};
pub use error::{CuaError, CuaResult};
pub use policy::{disruption_level_for, method_disruption_level, CuaPolicy, DisruptionLevel};
pub use protocol::*;
pub use server::{dispatch_line, dispatch_request, CuaServer, ServerConfig};
