//! How the harness represents the composer's four approval modes.
//!
//! The composer keeps its own labels — Default, Auto, Full access, Requires
//! review — and this module is the harness half: every turn carries the
//! selected mode, and the mission asks one policy question before a command
//! runs. The mapping is deliberately explicit:
//!
//! | mode | command policy |
//! | --- | --- |
//! | Default (`manual`) | ask for sensitive or external commands only |
//! | Auto (`plan`) | the same-model reviewer decides; a refusal asks the user |
//! | Full access (`always-approve`) | run without approval |
//! | Requires review (`auto-review`) | every command asks the user |
//!
//! The policy is enforced in the harness mission, not in the view that drew
//! the control, so a turn started from any surface runs what its label says.

use serde::{Deserialize, Serialize};

use crate::llm::{CompletionRequest, LlmProvider, LlmToolCall};

use super::commands::command_is_read_only;

/// The composer's approval mode as the harness sees it. The machine names are
/// the labels persisted in `[app] approval_mode` and sent with a turn, so an
/// existing setting keeps its meaning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    /// Full access: commands run without suspending on the approval card.
    AlwaysApprove,
    /// Default: sensitive or external commands ask; ordinary local work runs.
    #[default]
    Manual,
    /// Auto: an experimental same-model reviewer decides before each command;
    /// a refused command is surfaced to the user as an approval card.
    Plan,
    /// Requires review: every command waits for the user.
    AutoReview,
}

impl PermissionMode {
    pub const ALL: [Self; 4] = [
        Self::AlwaysApprove,
        Self::Manual,
        Self::Plan,
        Self::AutoReview,
    ];

    /// The persisted machine label, unchanged from the composer's setting.
    pub fn label(self) -> &'static str {
        match self {
            Self::AlwaysApprove => "always-approve",
            Self::Manual => "manual",
            Self::Plan => "plan",
            Self::AutoReview => "auto-review",
        }
    }

    /// Parse a mode sent with a turn. A value the harness cannot name is loud,
    /// not silently downgraded: it logs and takes the most restrictive policy
    /// (every command asks) so an unknown mode never runs unattended.
    pub fn from_label(value: &str) -> Self {
        match value.trim() {
            "always-approve" => Self::AlwaysApprove,
            "manual" | "" => Self::Manual,
            "plan" => Self::Plan,
            "auto-review" => Self::AutoReview,
            other => {
                log::error!(
                    "harness received unknown approval mode `{other}`; requiring review for every command"
                );
                Self::AutoReview
            }
        }
    }

    /// Whether the mode asks before a command with this text. `None` means the
    /// call runs immediately; `Some` means it waits for the user.
    pub fn command_policy(self, command: &str) -> CommandPolicy {
        match self {
            Self::AlwaysApprove => CommandPolicy::Run,
            Self::Manual if command_is_sensitive_or_external(command) => CommandPolicy::Ask,
            Self::Manual => CommandPolicy::Run,
            Self::Plan => CommandPolicy::AutoReview,
            Self::AutoReview => CommandPolicy::Ask,
        }
    }

    /// Whether commands run without a sandbox. Full access is the one mode
    /// whose copy promises unrestricted execution.
    pub fn uses_sandbox(self) -> bool {
        !matches!(self, Self::AlwaysApprove)
    }

    /// Whether the mode runs an Auto review of each command before deciding.
    pub fn auto_reviews_commands(self) -> bool {
        matches!(self, Self::Plan)
    }
}

/// What the mission does with one command under the selected mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandPolicy {
    /// Run it now.
    Run,
    /// Suspend on the command approval card and wait for the user.
    Ask,
    /// Ask the same-model reviewer first; a refusal becomes an approval card.
    AutoReview,
}

/// Whether a command touches a sensitive or external surface. Default mode
/// asks for these; ordinary local commands run without a card.
///
/// The classifier is intentionally conservative about shell composition: a
/// pipeline, substitution or redirect can reach an outside effect that the
/// first word does not name, so it asks. It is not a sandbox — the command
/// still runs in the harness's sandbox — only the approval boundary.
pub fn command_is_sensitive_or_external(command: &str) -> bool {
    let command = command.trim();
    if command.is_empty() {
        return false;
    }
    // A read-only inspection pipeline (e.g. `git diff | head`) changes nothing,
    // so it never needs an approval card even though it composes commands.
    if command_is_read_only(command) {
        return false;
    }
    // Composition can hide a second command, so it always asks.
    if ["|", ";", ">", "<", "`", "$(", "&&", "||", "&"]
        .iter()
        .any(|meta| command.contains(meta))
    {
        return true;
    }
    let mut words = command.split_whitespace();
    let Some(program) = words.next() else {
        return false;
    };
    let program = program.rsplit('/').next().unwrap_or(program);
    let args: Vec<&str> = words.collect();
    if matches!(
        program,
        "sudo"
            | "su"
            | "doas"
            | "ssh"
            | "scp"
            | "sftp"
            | "rsync"
            | "curl"
            | "wget"
            | "nc"
            | "netcat"
            | "telnet"
            | "docker"
            | "podman"
            | "kubectl"
            | "helm"
            | "terraform"
            | "aws"
            | "gcloud"
            | "az"
            | "gh"
            | "brew"
            | "apt"
            | "apt-get"
            | "yum"
            | "dnf"
            | "pacman"
            | "systemctl"
            | "launchctl"
            | "service"
            | "chmod"
            | "chown"
            | "chgrp"
            | "kill"
            | "pkill"
            | "killall"
            | "reboot"
            | "shutdown"
            | "mount"
            | "umount"
            | "diskutil"
            | "security"
            | "osascript"
            | "open"
            | "defaults"
            | "crontab"
            | "at"
            | "tee"
            | "rm"
            | "rmdir"
            | "mv"
            | "cp"
            | "ln"
    ) {
        return true;
    }
    match program {
        "git" => matches!(
            args.first().copied(),
            Some("push" | "fetch" | "pull" | "clone" | "remote" | "reset" | "clean" | "submodule")
        ),
        "npm" | "pnpm" | "yarn" => matches!(
            args.first().copied(),
            Some("publish" | "install" | "add" | "remove" | "exec" | "dlx")
        ),
        "cargo" => matches!(args.first().copied(), Some("publish" | "install")),
        "pip" | "pip3" => matches!(args.first().copied(), Some("install" | "uninstall")),
        "python" | "python3" => args
            .windows(2)
            .any(|pair| pair[0] == "-m" && pair[1] == "pip"),
        "find" => args.iter().any(|arg| {
            matches!(
                *arg,
                "-delete" | "-exec" | "-execdir" | "-ok" | "-okdir" | "-fprint" | "-fprintf"
                    | "-fls"
            )
        }),
        "sed" | "perl" => args.iter().any(|arg| *arg == "-i" || arg.starts_with("-i")),
        _ => false,
    }
}

/// The Auto review decision for one command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewDecision {
    Allow,
    Deny(Option<String>),
}

/// The fixed policy the Auto reviewer applies.
pub const REVIEW_POLICY: &str = "\
You are the Auto approval reviewer for a coding agent. Review exactly one pending command. \
Allow ordinary project-local work. Deny irreversible deletion of pre-existing objects, production \
operations, external writes, security changes, and anything ambiguous; the user will decide. \
Return one strict JSON object and nothing else: {\"decision\":\"allow\"|\"deny\",\"reason\":\"...\"}. \
`reason` is required for a denial.";

/// Ask the same provider/model the agent runs on whether one command may run.
/// A malformed reply or a transport failure is a denial (the caller surfaces
/// the command to the user), never an implicit allow.
pub async fn review_command(
    llm: &dyn LlmProvider,
    provider: &str,
    model: &str,
    call: &LlmToolCall,
    workspace_dir: &std::path::Path,
) -> anyhow::Result<ReviewDecision> {
    let request = CompletionRequest::new(provider, model)
        .with_system(REVIEW_POLICY)
        .with_user(format!(
            "Working directory: {}\nTool: {}\nArguments: {}",
            workspace_dir.display(),
            call.name,
            serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".to_string())
        ))
        .with_max_tokens(256)
        .with_temperature(Some(0.0));
    let response = llm.complete(request).await?;
    parse_review_reply(&response.content)
}

/// Parse the reviewer's strict JSON reply. A code fence around the object is
/// tolerated; anything without an explicit allow/deny fails closed.
pub fn parse_review_reply(content: &str) -> anyhow::Result<ReviewDecision> {
    let start = content
        .find('{')
        .ok_or_else(|| anyhow::anyhow!("reviewer returned no JSON object: {content}"))?;
    let end = content
        .rfind('}')
        .filter(|end| *end > start)
        .ok_or_else(|| anyhow::anyhow!("reviewer returned an incomplete JSON object: {content}"))?;
    let value: serde_json::Value = serde_json::from_str(&content[start..=end])
        .map_err(|error| anyhow::anyhow!("reviewer returned invalid JSON: {error}"))?;
    let decision = value["decision"].as_str().unwrap_or_default();
    let reason = value["reason"].as_str().map(str::to_string);
    match decision {
        "allow" => Ok(ReviewDecision::Allow),
        "deny" => Ok(ReviewDecision::Deny(reason.filter(|r| !r.trim().is_empty()))),
        other => anyhow::bail!("reviewer returned an unknown decision `{other}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_labels_round_trip_and_unknown_is_loud() {
        for mode in PermissionMode::ALL {
            assert_eq!(PermissionMode::from_label(mode.label()), mode);
        }
        assert_eq!(PermissionMode::from_label(""), PermissionMode::Manual);
        assert_eq!(PermissionMode::from_label("yolo"), PermissionMode::AutoReview);
    }

    #[test]
    fn default_asks_only_for_sensitive_or_external_commands() {
        assert_eq!(
            PermissionMode::Manual.command_policy("cargo test"),
            CommandPolicy::Run
        );
        assert_eq!(
            PermissionMode::Manual.command_policy("git status"),
            CommandPolicy::Run
        );
        assert_eq!(
            PermissionMode::Manual.command_policy("git push origin main"),
            CommandPolicy::Ask
        );
        assert_eq!(
            PermissionMode::Manual.command_policy("curl https://example.com"),
            CommandPolicy::Ask
        );
        assert_eq!(
            PermissionMode::Manual.command_policy("ls | sh"),
            CommandPolicy::Ask
        );
    }

    #[test]
    fn each_mode_maps_to_its_own_command_policy() {
        assert_eq!(
            PermissionMode::AlwaysApprove.command_policy("rm -rf /tmp/x"),
            CommandPolicy::Run
        );
        assert_eq!(
            PermissionMode::AutoReview.command_policy("cargo test"),
            CommandPolicy::Ask
        );
        assert_eq!(
            PermissionMode::Plan.command_policy("cargo test"),
            CommandPolicy::AutoReview
        );
        assert!(!PermissionMode::AlwaysApprove.uses_sandbox());
        assert!(PermissionMode::AutoReview.uses_sandbox());
    }

    #[test]
    fn the_reviewer_reply_is_strict_and_fails_closed() {
        assert_eq!(
            parse_review_reply("{\"decision\":\"allow\"}").unwrap(),
            ReviewDecision::Allow
        );
        assert_eq!(
            parse_review_reply("```json\n{\"decision\":\"deny\",\"reason\":\"external write\"}\n```")
                .unwrap(),
            ReviewDecision::Deny(Some("external write".to_string()))
        );
        assert!(parse_review_reply("sure, go ahead").is_err());
        assert!(parse_review_reply("{\"decision\":\"maybe\"}").is_err());
    }
}
