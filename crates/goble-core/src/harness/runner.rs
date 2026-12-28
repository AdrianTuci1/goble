use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use goble_sandbox::{
    run_command_async, sandbox_for, CommandRunError, PreparedCommand, Sandbox, SandboxError,
    SandboxGuard, SandboxProfile,
};

use super::{PermissionMode, ShellLimits, DEFAULT_SHELL_OUTPUT_CAP_BYTES};

/// A command that the harness can execute directly from a tool call.
#[async_trait::async_trait]
pub trait CommandRunner: Send + Sync {
    async fn run(&self, command: &str, args: &[String]) -> Result<String>;

    /// Run a full command line, as an approval card shows it.
    ///
    /// The line is split back into an executable and arguments, so an argv-based
    /// runner still checks the executable against its allow-list instead of
    /// looking for a literal `"ls -la"` entry. A runner that hands the line to a
    /// shell ([`RoutedCommandRunner`] with a pane) overrides this to keep the
    /// text verbatim.
    async fn run_line(&self, line: &str) -> Result<String> {
        let (command, args) =
            split_command_line(line).ok_or_else(|| anyhow::anyhow!("the command line is empty"))?;
        self.run(&command, &args).await
    }
}

/// A no-op / safe command runner for tests and environments where shell execution
/// is not available.
pub struct MockCommandRunner;

#[async_trait::async_trait]
impl CommandRunner for MockCommandRunner {
    async fn run(&self, command: &str, args: &[String]) -> Result<String> {
        Ok(format!("mock ran `{command}` with args {args:?}"))
    }
}

/// A sandboxed shell runner with an allowlist of commands and a per-command timeout.
///
/// The runner applies a configurable [`Sandbox`] around each command when one is
/// set. When no sandbox is configured — or the sandbox backend cannot run on
/// this platform — it executes the command directly, preserving the historical
/// unconfined behavior. The `allowed_commands` allow-list is always enforced
/// regardless of the sandbox configuration.
pub struct SandboxedCommandRunner {
    allowed_commands: HashSet<String>,
    timeout_ms: u64,
    output_cap_bytes: usize,
    working_dir: PathBuf,
    sandbox: Option<Box<dyn Sandbox>>,
}

impl SandboxedCommandRunner {
    pub fn new(
        allowed: impl IntoIterator<Item = impl Into<String>>,
        timeout_seconds: u64,
        working_dir: PathBuf,
    ) -> Self {
        Self {
            allowed_commands: allowed.into_iter().map(Into::into).collect(),
            timeout_ms: timeout_seconds.saturating_mul(1000),
            output_cap_bytes: DEFAULT_SHELL_OUTPUT_CAP_BYTES,
            working_dir,
            sandbox: None,
        }
    }

    pub fn default_tools() -> Self {
        Self::new(
            [
                "echo", "cat", "ls", "pwd", "git", "cargo", "npm", "node", "python3", "rustc",
            ],
            60,
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        )
    }

    /// Configure an isolation backend. Pass `None` (the default) to run commands
    /// directly, exactly as when no sandbox was configured. When `Some`, commands
    /// are run inside the sandbox; if the sandbox backend is unavailable on this
    /// platform the runner degrades to direct execution rather than failing.
    pub fn with_sandbox(mut self, sandbox: Option<Box<dyn Sandbox>>) -> Self {
        self.sandbox = sandbox;
        self
    }

    /// Apply the Plugins → Shell limits: the per-command timeout and the
    /// per-stream output cap.
    pub fn with_shell_limits(mut self, limits: ShellLimits) -> Self {
        self.timeout_ms = limits.command_timeout_ms.max(1);
        self.output_cap_bytes = limits.output_cap_bytes.max(1);
        self
    }

    /// The timeout in force for one command.
    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// The retained byte count in force for each output stream.
    pub fn output_cap_bytes(&self) -> usize {
        self.output_cap_bytes
    }

    /// Run `command` with its arguments, with no allow-list check.
    ///
    /// This is the body both entry points share: [`CommandRunner::run`] checks
    /// the static allow-list first (the unattended path), while
    /// [`CommandRunner::run_line`] is reached only after the user approved the
    /// exact line in the approval card.
    async fn run_argv(&self, command: &str, args: &[String]) -> Result<String> {
        let prepared = PreparedCommand::new(command)
            .args(args.iter().cloned())
            .cwd(self.working_dir.clone());
        let timeout = Duration::from_millis(self.timeout_ms.max(1));
        let output = self.run_prepared(&prepared, timeout).await?;
        // Each stream is capped separately: a command that floods stdout must
        // not consume the budget stderr needs to explain a failure. The cap is
        // the one Plugins → Shell stores, defaulting to 64 000 bytes.
        let stdout = cap_stream(&output.stdout, self.output_cap_bytes);
        let stderr = cap_stream(&output.stderr, self.output_cap_bytes);
        let body = format!("{stdout}{stderr}").trim().to_string();
        if !output.status.success() {
            // A read-only inspection command that exits 1 has answered
            // ("nothing matched", "differences exist"): treating it as a failed
            // tool call turns the chain red over an answer. A command that
            // could not run (or a mutation) keeps its failure.
            let line = shell_line(command, args).unwrap_or_default();
            if super::commands::read_only_exit_is_success(&line, output.status.code()) {
                return Ok(body);
            }
            // What the command did print leaves with the failure: `ls` over a
            // tree lists every directory it could open before it names the one
            // it could not, and dropping that hand the model a stderr line with
            // nothing around it.
            let code = output
                .status
                .code()
                .map_or_else(|| "a signal".to_string(), |code| code.to_string());
            anyhow::bail!("command failed (exit {code}): {body}");
        }
        Ok(body)
    }

    /// Run `command`, applying the configured sandbox when present.
    ///
    /// When no sandbox is configured — or the sandbox backend cannot run on this
    /// platform — the command is executed directly, preserving the historical
    /// unconfined behavior. A command rejected by the sandbox's own allow-list is
    /// still refused rather than silently degraded.
    ///
    /// The command is spawned in its own process group. On timeout the whole
    /// group is killed and reaped within a bounded wait; the timeout error says
    /// what cleanup actually confirmed instead of claiming termination blindly.
    async fn run_prepared(&self, command: &PreparedCommand, timeout: Duration) -> Result<Output> {
        if let Some(sandbox) = &self.sandbox {
            match SandboxGuard::new(&**sandbox, command.clone()) {
                Ok(mut guard) => {
                    return guard
                        .run_async_with_timeout(timeout)
                        .await
                        .map_err(|error| prepared_error(command, error));
                }
                Err(SandboxError::NotInAllowList { command: denied }) => {
                    anyhow::bail!("command `{denied}` is not in the sandbox allow-list")
                }
                Err(SandboxError::UnsupportedLevel { .. })
                | Err(SandboxError::BackendUnavailable { .. }) => {
                    // The backend cannot apply this profile on this platform.
                    // Degrade to direct execution rather than failing the run.
                }
                Err(e) => return Err(e.into()),
            }
        }
        run_command_async(command, Some(timeout))
            .await
            .map_err(|error| prepared_error(command, error))
    }
}

/// Turn a [`CommandRunError`] into the runner's error, keeping the timeout
/// message (which already describes the bounded group cleanup) and adding the
/// command/cwd context to spawn/I/O failures.
fn prepared_error(command: &PreparedCommand, error: CommandRunError) -> anyhow::Error {
    match error {
        CommandRunError::TimedOut { .. } => anyhow::Error::new(error),
        CommandRunError::Io(io) => anyhow::anyhow!(
            "failed to execute command `{}` in `{}`: {io}",
            command.program,
            command.cwd.display()
        ),
    }
}

/// Poll a future against a cancellation flag. `None` means the flag flipped
/// first: the future was dropped, so any command it was running has had its
/// process group killed by its drop guard. Used to propagate a harness/sub-agent
/// cancel into an in-flight `run_command` window instead of waiting for its
/// timeout.
pub(crate) async fn run_until_cancelled<F, C>(future: F, is_cancelled: C) -> Option<F::Output>
where
    F: Future,
    C: Fn() -> bool,
{
    let mut future = std::pin::pin!(future);
    loop {
        if is_cancelled() {
            return None;
        }
        match tokio::time::timeout(Duration::from_millis(20), future.as_mut()).await {
            Ok(output) => return Some(output),
            Err(_) => {}
        }
    }
}

/// The sandbox profile recommended for the harness's command runner.
///
/// The harness must keep the workspace directory *writable* so `write_file`,
/// `edit_file`, `delete_file`, `rename_file` and `git_commit` keep working, so
/// `read_only_fs` is left `false`. When hardened under `bwrap` this binds the
/// workspace read-write instead of `--ro-bind`ing it; everything outside the
/// workspace stays isolated by bwrap's empty mount tree. On Linux the network is
/// unshared (`no_network` -> `--unshare-net`) so a confined command cannot reach
/// out, and `no_new_privs` refuses privilege escalation. At the `Hardened` level
/// the allow-list is not enforced by the sandbox; the runner's own
/// `allowed_commands` gate is the real command allow-list, so the profile stays
/// gate-agnostic.
///
/// The composition roots (desktop service, native host, Tauri app, worker)
/// build [`SandboxedCommandRunner::default_tools`] and opt in with
/// `with_sandbox(harness_sandbox())`. On macOS `harness_sandbox()` returns a
/// Seatbelt-backed sandbox that really confines the *command* it runs (via
/// `sandbox-exec`), never the calling harness/app process. On platforms with no
/// hardening backend it returns `None` and the runner degrades to direct
/// execution, so dev/desktop behavior is unchanged there.
pub fn harness_sandbox_profile() -> SandboxProfile {
    let mut profile = SandboxProfile::hardened("harness");
    // Keep the workspace writable so file tools and git_commit keep working.
    profile.hardened_flags.read_only_fs = false;
    profile
}

/// Build the sandbox for [`harness_sandbox_profile`], or `None` when no backend
/// is available on this platform.
///
/// Availability is probed at construction: a hardened profile only hardens (and
/// therefore is only usable) when a real backend can apply it — bwrap on Linux,
/// Seatbelt (`sandbox-exec`) on macOS. When the backend cannot apply the profile
/// (e.g. an unavailable kernel call) we return `None` rather than claim to be
/// sandboxed. The `bwrap` executable must be installed on Linux for the returned
/// sandbox to actually confine a command; on macOS the `sandbox-exec` launcher
/// must be present, and confinement is applied to each spawned command — never the
/// harness/app process — so model calls stay unconfined. Callers can pass the
/// result straight to [`SandboxedCommandRunner::with_sandbox`].
pub fn harness_sandbox() -> Option<Box<dyn Sandbox>> {
    harness_sandbox_for(PermissionMode::Manual)
}

/// Build the sandbox the selected mode's commands run inside, or `None` when
/// the mode is Full access or no backend is available.
///
/// The mission's approval gate remains the authority when the platform cannot
/// apply a sandbox, so the policy never silently degrades to unapproved: the
/// sandbox is defense in depth for the commands that do run.
pub fn harness_sandbox_for(mode: PermissionMode) -> Option<Box<dyn Sandbox>> {
    if !mode.uses_sandbox() {
        return None;
    }
    // Containers without user namespaces cannot start bwrap; an explicit opt-out
    // keeps the harness usable there with the runner's own gates.
    if std::env::var("GOBLE_NO_SANDBOX").is_ok() {
        return None;
    }
    let profile = harness_sandbox_profile();
    let sb = sandbox_for(profile);
    match sb.prepare(&goble_sandbox::PreparedCommand::new("echo")) {
        Ok(()) => Some(sb),
        Err(SandboxError::UnsupportedLevel { .. })
        | Err(SandboxError::BackendUnavailable { .. }) => None,
        Err(_) => Some(sb),
    }
}

#[async_trait::async_trait]
impl CommandRunner for SandboxedCommandRunner {
    async fn run(&self, command: &str, args: &[String]) -> Result<String> {
        if !self.allowed_commands.contains(command) {
            anyhow::bail!("command `{command}` is not in the allowed list");
        }
        self.run_argv(command, args).await
    }

    /// Run an approved line verbatim.
    ///
    /// The user's approval is the authorization for this exact command, so the
    /// static allow-list (which bounds what the agent may run unattended) does
    /// not apply. The sandbox, when one is configured, still confines the
    /// process and the timeout still bounds it.
    async fn run_line(&self, line: &str) -> Result<String> {
        let (command, args) =
            split_command_line(line).ok_or_else(|| anyhow::anyhow!("the command line is empty"))?;
        self.run_argv(&command, &args).await
    }
}

/// A pane's own shell, as the harness reaches it.
///
/// For an agent + terminal pane the agent's shell tool runs in the pane's own
/// session instead of the sandbox (`agent-terminal-bridge.md` §5). That is a
/// deliberate change of security posture: the command runs in the user's own
/// shell, with the user's environment and credentials, rather than under
/// [`SandboxedCommandRunner`]'s allow-list and 60 s timeout. The gates are the
/// choice of pane and the per-command approval, not the sandbox.
///
/// The implementation is the app's terminal pane: it writes the line to the
/// pty, holds the claim and hands back the block's output. The harness sees
/// only this trait, so it never depends on the pane's threading.
#[async_trait::async_trait]
pub trait PaneSession: Send + Sync {
    /// Run one command line in the pane's shell and return what it printed.
    ///
    /// `Err` when the pane could not run it or the command failed, so the tool
    /// call fails rather than hangs. The line is already composed (see
    /// [`shell_line`]); a command that is still running after a bounded wait is
    /// a failure, not a hang.
    async fn run_in_pane(&self, line: &str) -> Result<String>;
}

/// The shell tool's route for one agent turn: the pane's session when the pane
/// has a terminal, the sandbox when it does not.
///
/// This is the switch that makes agent + terminal mode real. It is installed as
/// the harness's one [`CommandRunner`], so every command tool (`run_command`
/// and the `git_*` tools) takes the same route; a pane with no terminal keeps
/// [`SandboxedCommandRunner`] exactly as before.
pub struct RoutedCommandRunner {
    /// The pane's own shell; `None` for a pane with no terminal.
    pane: Option<Arc<dyn PaneSession>>,
    sandbox: Arc<dyn CommandRunner>,
    /// The same Plugins → Shell bounds applied when the command runs in a
    /// pane instead of the sandbox. The pane hands back one merged stream.
    shell_limits: ShellLimits,
}

impl RoutedCommandRunner {
    /// Route to the sandbox until a pane session is attached.
    pub fn new(sandbox: Arc<dyn CommandRunner>) -> Self {
        Self {
            pane: None,
            sandbox,
            shell_limits: ShellLimits::default(),
        }
    }

    /// Apply the Plugins → Shell limits to the pane route. The sandbox route
    /// carries its own copy of the same values.
    pub fn with_shell_limits(mut self, limits: ShellLimits) -> Self {
        self.shell_limits = limits;
        self
    }

    /// Route through `pane` when the turn's pane has a terminal.
    pub fn with_pane_session(mut self, pane: Option<Arc<dyn PaneSession>>) -> Self {
        self.pane = pane;
        self
    }

    /// Whether commands run in a pane's session rather than the sandbox.
    pub fn runs_in_pane(&self) -> bool {
        self.pane.is_some()
    }
}

#[async_trait::async_trait]
impl CommandRunner for RoutedCommandRunner {
    async fn run(&self, command: &str, args: &[String]) -> Result<String> {
        match &self.pane {
            Some(pane) => {
                let line =
                    shell_line(command, args).context("the agent asked for an empty command")?;
                self.run_in_pane(pane, &line).await
            }
            None => self.sandbox.run(command, args).await,
        }
    }

    async fn run_line(&self, line: &str) -> Result<String> {
        match &self.pane {
            // The pane's shell gets the approved text exactly as the user saw
            // it, so pipes and redirections behave the way that shell does.
            Some(pane) => self.run_in_pane(pane, line).await,
            None => self.sandbox.run_line(line).await,
        }
    }
}

impl RoutedCommandRunner {
    /// Run one line in the pane under the configured timeout and output cap.
    async fn run_in_pane(&self, pane: &Arc<dyn PaneSession>, line: &str) -> Result<String> {
        let timeout = Duration::from_millis(self.shell_limits.command_timeout_ms.max(1));
        let output = tokio::time::timeout(timeout, pane.run_in_pane(line))
            .await
            .with_context(|| {
                format!(
                    "command timed out after {} ms; the pane session did not report completion and may still be running it",
                    self.shell_limits.command_timeout_ms
                )
            })??;
        Ok(cap_stream(
            output.as_bytes(),
            self.shell_limits.output_cap_bytes,
        ))
    }
}

/// Retain at most `cap` bytes of one output stream, cutting on a character
/// boundary and naming how many bytes were dropped. An uncapped stream is
/// returned verbatim.
fn cap_stream(bytes: &[u8], cap: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    if text.len() <= cap {
        return text.into_owned();
    }
    let boundary = (0..=cap)
        .rev()
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(0);
    let cut = text.len() - boundary;
    format!("{}\n… {cut} bytes cut …\n", &text[..boundary])
}

/// How a shell line quotes its arguments. Windows panes run PowerShell, whose
/// single-quoted strings escape an apostrophe by doubling it; Unix shells use
/// the POSIX `'\''` escape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QuoteStyle {
    Posix,
    Windows,
}

fn platform_quote_style() -> QuoteStyle {
    if cfg!(windows) {
        QuoteStyle::Windows
    } else {
        QuoteStyle::Posix
    }
}

/// Compose the command line the pane's shell will run, or `None` for an empty
/// command.
///
/// The sandbox takes an argv; a shell takes one line. An argument containing a
/// character the shell would interpret is single-quoted, so it reaches the
/// command as the one word the model asked for. The platform chooses the
/// quoting: PowerShell on Windows, POSIX shells elsewhere.
pub(super) fn shell_line(command: &str, args: &[String]) -> Option<String> {
    shell_line_with(command, args, platform_quote_style())
}

/// As [`shell_line`], with the quoting style explicit so both rules can be
/// tested on one host.
pub(super) fn shell_line_with(command: &str, args: &[String], style: QuoteStyle) -> Option<String> {
    let command = command.trim();
    if command.is_empty() {
        return None;
    }
    let mut line = command.to_string();
    for arg in args {
        line.push(' ');
        line.push_str(&quote_arg_with(arg, style));
    }
    Some(line)
}

/// Split a command line back into its executable and arguments.
///
/// Undoes the quoting [`shell_line`] applies and accepts the quoting a user or
/// shell writes: POSIX shell quoting on Unix, PowerShell single quotes and
/// Windows double-quoted paths (backslashes preserved) on Windows. Shell
/// operators stay literal words: this runner executes an argv, not a shell.
/// `None` for an empty line.
pub(super) fn split_command_line(line: &str) -> Option<(String, Vec<String>)> {
    split_command_line_with(line, platform_quote_style())
}

/// As [`split_command_line`], with the quoting style explicit so both rules
/// can be tested on one host.
pub(super) fn split_command_line_with(
    line: &str,
    style: QuoteStyle,
) -> Option<(String, Vec<String>)> {
    let words = match style {
        QuoteStyle::Posix => split_posix_words(line),
        QuoteStyle::Windows => split_windows_words(line),
    };
    let mut words = words.into_iter();
    let command = words.next()?;
    if command.is_empty() {
        return None;
    }
    Some((command, words.collect()))
}

fn split_posix_words(line: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    current.push(c);
                }
            }
            Some('"') => {
                if c == '"' {
                    quote = None;
                } else if c == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(c);
                }
            }
            _ => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    in_word = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                    in_word = true;
                }
                c if c.is_whitespace() => {
                    if in_word {
                        words.push(std::mem::take(&mut current));
                        in_word = false;
                    }
                }
                _ => {
                    current.push(c);
                    in_word = true;
                }
            },
        }
    }
    if in_word {
        words.push(current);
    }
    words
}

fn split_windows_words(line: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                // PowerShell single-quoted string: an apostrophe is doubled.
                if c == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                        current.push('\'');
                    } else {
                        quote = None;
                    }
                } else {
                    current.push(c);
                }
            }
            Some('"') => {
                if c == '"' {
                    quote = None;
                } else if c == '\\' {
                    // Windows double-quoted argument: backslashes are literal
                    // unless they immediately precede a quote.
                    let mut slashes = 1usize;
                    while chars.peek() == Some(&'\\') {
                        chars.next();
                        slashes += 1;
                    }
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        for _ in 0..slashes / 2 {
                            current.push('\\');
                        }
                        if slashes % 2 == 1 {
                            current.push('"');
                        } else {
                            quote = None;
                        }
                    } else {
                        for _ in 0..slashes {
                            current.push('\\');
                        }
                        if let Some(next) = chars.next() {
                            current.push(next);
                        }
                    }
                } else {
                    current.push(c);
                }
            }
            _ => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    in_word = true;
                }
                c if c.is_whitespace() => {
                    if in_word {
                        words.push(std::mem::take(&mut current));
                        in_word = false;
                    }
                }
                _ => {
                    // Backslash is an ordinary path separator outside quotes.
                    current.push(c);
                    in_word = true;
                }
            },
        }
    }
    if in_word {
        words.push(current);
    }
    words
}

/// Single-quote `arg` when the shell would otherwise change it.
fn quote_arg_with(arg: &str, style: QuoteStyle) -> String {
    let needs_quoting = arg.is_empty()
        || arg
            .chars()
            .any(|c| c.is_whitespace() || "'\"\\$`;&|<>()*?[]{}!~#".contains(c));
    if !needs_quoting {
        return arg.to_string();
    }
    match style {
        QuoteStyle::Posix => format!("'{}'", arg.replace('\'', "'\\''")),
        QuoteStyle::Windows => format!("'{}'", arg.replace('\'', "''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command that fails still hands back what it printed. `ls` over a tree
    /// lists every directory it could open before it names the one it could
    /// not; the failure keeps that list alongside the error line.
    #[tokio::test]
    async fn a_failing_command_keeps_what_it_printed() {
        let runner = SandboxedCommandRunner::new(["sh"], 10, std::env::temp_dir());
        let error = runner
            .run_argv(
                "sh",
                &[
                    "-c".to_string(),
                    "echo listed; echo missing >&2; exit 3".to_string(),
                ],
            )
            .await
            .expect_err("a command that exits 3 fails")
            .to_string();

        assert!(error.contains("exit 3"), "the exit code is stated: {error}");
        assert!(
            error.contains("listed"),
            "the stdout the command printed before failing: {error}"
        );
        assert!(
            error.contains("missing"),
            "the stderr line the command failed on: {error}"
        );
    }

    /// A search that matched nothing is an answer: `grep` and `rg` exit 1 for
    /// "no line selected", and the tool call succeeds with the empty output.
    #[tokio::test]
    async fn a_search_that_matched_nothing_is_an_empty_answer() {
        let dir = std::env::temp_dir().join("goble-grep-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("haystack.txt");
        std::fs::write(&file, "a needle is not here\n").unwrap();
        let runner = SandboxedCommandRunner::new(["grep"], 10, dir.clone());

        let out = runner
            .run_argv(
                "grep",
                &[
                    "-rn".to_string(),
                    "missing".to_string(),
                    file.to_string_lossy().to_string(),
                ],
            )
            .await
            .expect("a search with no match is not a failure");

        assert!(
            out.is_empty(),
            "nothing matched, so nothing is printed: {out:?}"
        );
        std::fs::remove_file(&file).ok();
    }

    /// A search that could not run stays a failure: exit 2 is grep's own error.
    #[tokio::test]
    async fn a_search_that_could_not_run_fails() {
        let runner = SandboxedCommandRunner::new(["grep"], 10, std::env::temp_dir());
        let error = runner
            .run_argv(
                "grep",
                &[
                    "-rn".to_string(),
                    "x".to_string(),
                    "/no/such/tree".to_string(),
                ],
            )
            .await
            .expect_err("a search over a missing path fails")
            .to_string();
        assert!(error.contains("exit 2"), "{error}");
    }
}
