//! Append-only audit log for host-authorized computer-use calls.

use std::path::Path;

use goble_cua::audit::{append_audit, AuditRecord};

use super::cua::AuditRecordInput;

pub(crate) fn append_cua_audit(path: &Path, input: &AuditRecordInput) -> std::io::Result<()> {
    append_audit(
        path,
        &AuditRecord {
            timestamp: chrono::Utc::now().to_rfc3339(),
            session_id: input.session_id.clone(),
            method: input.method.clone(),
            app_handle: input.app_handle.clone(),
            disruption_level: input.disruption_level,
            ok: input.ok,
            error_code: input.error_code.clone(),
        },
    )
}
