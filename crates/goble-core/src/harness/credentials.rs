use crate::store::Store;
use anyhow::Result;

/// Substitute `{{credential:<name>}}` placeholders with the stored secret value
/// at execution time. Only the placeholder (a name) is ever exposed to the
/// model; the value is resolved here and passed to the process argv, so it never
/// appears in the transcript or a tool result.
pub(super) fn expand_credential_refs(store: &Store, s: &str) -> Result<String> {
    const OPEN: &str = "{{credential:";
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        match rest.find(OPEN) {
            None => {
                out.push_str(rest);
                break;
            }
            Some(pos) => {
                out.push_str(&rest[..pos]);
                let tail = &rest[pos + OPEN.len()..];
                match tail.find("}}") {
                    None => {
                        out.push_str(OPEN);
                        out.push_str(tail);
                        break;
                    }
                    Some(end) => {
                        let name = tail[..end].trim();
                        match store.get_credential(name)? {
                            Some(value) => out.push_str(&value),
                            None => anyhow::bail!(
                                "unknown credential `{name}`; use the `credentials` tool to list stored credentials"
                            ),
                        }
                        rest = &tail[end + 2..];
                    }
                }
            }
        }
    }
    Ok(out)
}

pub(super) fn list_credentials(store: &Store) -> Result<String> {
    let names = store.list_credential_names()?;
    if names.is_empty() {
        return Ok("no credentials stored".to_string());
    }
    Ok(format!("stored credentials: {}", names.join(", ")))
}

/// The `request_credential` tool's result. The card is the UI's own
/// projection of the call's arguments, so the tool itself only tells the model
/// that the request is now waiting on the user. It is deliberately not a
/// suspend point: the card can be answered from any surface (or already be
/// satisfied by a stored value), and the turn keeps its ordinary shape.
pub(super) fn request_credential(arguments: &serde_json::Value) -> Result<String> {
    let kind = arguments
        .get("kind")
        .and_then(|value| value.as_str())
        .unwrap_or("environment_variable")
        .to_lowercase();
    anyhow::ensure!(
        kind.contains("env") || kind.contains("github") || kind.contains("secret"),
        "request_credential: unknown kind `{kind}`"
    );
    let subject = arguments
        .get("variable")
        .or_else(|| arguments.get("title"))
        .and_then(|value| value.as_str())
        .unwrap_or("the requested credential");
    Ok(format!(
        "A credential request card for {subject} is now shown in the conversation. The user can add it from there; wait for them instead of asking for the value in prose, and do not call request_credential again for this credential in this conversation."
    ))
}

pub(super) fn list_principals(store: &Store) -> Result<String> {
    let principals = store.list_principals()?;
    if principals.is_empty() {
        return Ok("no principals".to_string());
    }
    let mut lines = Vec::new();
    for (id, kind, name, _created) in principals {
        let grants = store.list_access(&id)?;
        let grants_s = if grants.is_empty() {
            "no grants".to_string()
        } else {
            grants
                .iter()
                .map(|(g, s, _)| {
                    if s.is_empty() {
                        g.clone()
                    } else {
                        format!("{g}:{s}")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        lines.push(format!(
            "principal {id} ({kind}, {name}) grants=[{grants_s}]"
        ));
    }
    Ok(lines.join("\n"))
}
