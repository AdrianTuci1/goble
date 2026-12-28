//! Windows shell selection, quoting, and command-line helpers.
//!
//! Everything here is platform-neutral on purpose: the Windows terminal
//! backend uses it on Windows, the desktop shell launch uses it on Windows, and
//! the unit tests exercise it on Linux so the rules stay covered even where no
//! Windows runtime is available.

use std::path::{Path, PathBuf};

/// The Windows shells the pane tries, in preference order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowsShellKind {
    /// PowerShell 7 (`pwsh`), preferred when installed.
    Pwsh,
    /// Windows PowerShell (`powershell.exe`), present on every Windows install.
    WindowsPowerShell,
    /// The command prompt fallback (`%ComSpec%` / `cmd.exe`).
    Cmd,
}

impl WindowsShellKind {
    /// Whether this shell can load the PowerShell integration script.
    pub fn is_powershell(self) -> bool {
        matches!(self, Self::Pwsh | Self::WindowsPowerShell)
    }

    /// The integration script's file name, when the shell supports one.
    pub fn integration_file(self) -> Option<&'static str> {
        self.is_powershell().then_some("goble.ps1")
    }
}

/// The selected Windows shell: the program to spawn and what family it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsShell {
    pub program: String,
    pub kind: WindowsShellKind,
}

/// Choose the Windows shell: `pwsh`, then `powershell.exe`, then `%ComSpec%`
/// (or plain `cmd.exe`).
///
/// `path_dirs` and `is_file` are injected so the preference order can be
/// tested without a Windows filesystem.
pub fn choose_windows_shell(
    path_dirs: &[PathBuf],
    comspec: Option<&str>,
    mut is_file: impl FnMut(&Path) -> bool,
) -> WindowsShell {
    for (name, kind) in [
        ("pwsh.exe", WindowsShellKind::Pwsh),
        ("pwsh", WindowsShellKind::Pwsh),
        ("powershell.exe", WindowsShellKind::WindowsPowerShell),
        ("powershell", WindowsShellKind::WindowsPowerShell),
    ] {
        let found = path_dirs
            .iter()
            .map(|dir| dir.join(name))
            .find(|candidate| is_file(candidate));
        if let Some(found) = found {
            return WindowsShell {
                program: found.to_string_lossy().into_owned(),
                kind,
            };
        }
    }
    let program = comspec
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| "cmd.exe".to_string());
    WindowsShell {
        program,
        kind: WindowsShellKind::Cmd,
    }
}

/// Classify a shell program path, accepting both `/` and `\` separators and an
/// optional `.exe` suffix (case-insensitively).
pub fn shell_kind(program: &str) -> Option<WindowsShellKind> {
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let lower = base.to_ascii_lowercase();
    let name = lower.strip_suffix(".exe").unwrap_or(&lower);
    match name {
        "pwsh" => Some(WindowsShellKind::Pwsh),
        "powershell" => Some(WindowsShellKind::WindowsPowerShell),
        "cmd" => Some(WindowsShellKind::Cmd),
        _ => None,
    }
}

/// Quote a value as a PowerShell single-quoted string literal. PowerShell
/// escapes an embedded apostrophe by doubling it; every other character
/// (including backslashes and `$`) is literal inside single quotes.
pub fn powershell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// The arguments that start PowerShell with the integration script dot-sourced.
///
/// The profile is intentionally not disabled (`-NoProfile` is absent): the
/// pane's shell keeps the user's own environment and aliases. `-NoExit` keeps
/// the interactive shell alive after the script runs.
pub fn powershell_integration_args(script: &Path) -> Vec<String> {
    vec![
        "-NoLogo".to_string(),
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-NoExit".to_string(),
        "-Command".to_string(),
        format!(". {}", powershell_single_quote(&script.to_string_lossy())),
    ]
}

/// Quote one argument for a Windows PowerShell command line.
pub fn quote_powershell_arg(arg: &str) -> String {
    powershell_single_quote(arg)
}

/// Compose a command line for the Windows pane shell (PowerShell).
///
/// Bare arguments without shell metacharacters stay bare, matching the Unix
/// composer's readable approval rows; anything else is single-quoted the way
/// PowerShell expects.
pub fn shell_line(command: &str, args: &[String]) -> Option<String> {
    let command = command.trim();
    if command.is_empty() {
        return None;
    }
    let mut line = command.to_string();
    for arg in args {
        line.push(' ');
        let needs_quoting = arg.is_empty()
            || arg
                .chars()
                .any(|c| c.is_whitespace() || "'\"\\$`;&|<>()*?[]{}!~#".contains(c));
        if needs_quoting {
            line.push_str(&quote_powershell_arg(arg));
        } else {
            line.push_str(arg);
        }
    }
    Some(line)
}

/// The Enter terminator an interactive shell expects. ConPTY input treats a
/// carriage return as Enter, just as a real terminal keypress does.
pub fn line_ending(is_windows: bool) -> &'static str {
    if is_windows {
        "\r"
    } else {
        "\n"
    }
}

/// The bytes of a shell command line submitted to an interactive shell.
///
/// Any trailing CR/LF in `text` is dropped first, so a Windows line that
/// already ends in `\r\n` does not get a second Enter, and the platform's
/// terminator is appended.
pub fn command_bytes(text: &str, is_windows: bool) -> Vec<u8> {
    let mut line = text.trim_end().to_string();
    line.push_str(line_ending(is_windows));
    line.into_bytes()
}

/// The arguments for `taskkill`, the Windows way to terminate a process tree
/// (used by the in-process ConPTY backend on clean close).
pub fn taskkill_args(pid: u32) -> [String; 4] {
    [
        "/PID".to_string(),
        pid.to_string(),
        "/T".to_string(),
        "/F".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> impl FnMut(&Path) -> bool {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        move |candidate: &Path| paths.iter().any(|path| path == candidate)
    }

    #[test]
    fn shell_selection_prefers_pwsh_then_windows_powershell_then_cmd() {
        let dirs = vec![PathBuf::from("/tools"), PathBuf::from("/windows/system32")];

        let pwsh = choose_windows_shell(
            &dirs,
            Some("C:\\Windows\\System32\\cmd.exe"),
            files(&["/tools/pwsh.exe", "/windows/system32/powershell.exe"]),
        );
        assert_eq!(pwsh.kind, WindowsShellKind::Pwsh);
        assert_eq!(pwsh.program, "/tools/pwsh.exe");

        let powershell = choose_windows_shell(
            &dirs,
            Some("C:\\Windows\\System32\\cmd.exe"),
            files(&["/windows/system32/powershell.exe"]),
        );
        assert_eq!(powershell.kind, WindowsShellKind::WindowsPowerShell);
        assert_eq!(powershell.program, "/windows/system32/powershell.exe");

        let cmd = choose_windows_shell(&dirs, Some("C:\\Windows\\System32\\cmd.exe"), files(&[]));
        assert_eq!(cmd.kind, WindowsShellKind::Cmd);
        assert_eq!(cmd.program, "C:\\Windows\\System32\\cmd.exe");

        let bare_cmd = choose_windows_shell(&dirs, None, files(&[]));
        assert_eq!(bare_cmd.kind, WindowsShellKind::Cmd);
        assert_eq!(bare_cmd.program, "cmd.exe");
    }

    #[test]
    fn shell_selection_falls_back_to_bare_names_when_extensions_are_absent() {
        let dirs = vec![PathBuf::from("/usr/local/bin")];
        let shell = choose_windows_shell(&dirs, None, files(&["/usr/local/bin/pwsh"]));
        assert_eq!(shell.kind, WindowsShellKind::Pwsh);
        assert_eq!(shell.program, "/usr/local/bin/pwsh");
    }

    #[test]
    fn shell_kind_handles_windows_paths_and_case() {
        assert_eq!(
            shell_kind("C:\\Program Files\\PowerShell\\7\\pwsh.exe"),
            Some(WindowsShellKind::Pwsh)
        );
        assert_eq!(
            shell_kind("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\PowerShell.EXE"),
            Some(WindowsShellKind::WindowsPowerShell)
        );
        assert_eq!(
            shell_kind("C:/Windows/System32/cmd.exe"),
            Some(WindowsShellKind::Cmd)
        );
        assert_eq!(shell_kind("/bin/bash"), None);
    }

    #[test]
    fn powershell_quoting_handles_spaces_and_apostrophes() {
        assert_eq!(powershell_single_quote("a b"), "'a b'");
        assert_eq!(powershell_single_quote("it's"), "'it''s'");
        assert_eq!(
            powershell_single_quote("C:\\Users\\O'Brien\\my app"),
            "'C:\\Users\\O''Brien\\my app'"
        );
    }

    #[test]
    fn integration_args_dot_source_the_script_and_keep_the_profile() {
        let args = powershell_integration_args(Path::new("C:\\Users\\O'Brien\\goble.ps1"));
        assert!(!args.iter().any(|arg| arg == "-NoProfile"));
        assert!(args.iter().any(|arg| arg == "-NoExit"));
        assert!(args.iter().any(|arg| arg == "-Command"));
        let command = args.last().expect("the command argument");
        assert_eq!(command, ". 'C:\\Users\\O''Brien\\goble.ps1'");
    }

    #[test]
    fn windows_shell_line_quotes_with_single_quotes() {
        assert_eq!(shell_line("echo", &[]).as_deref(), Some("echo"));
        assert_eq!(
            shell_line("echo", &["a b".to_string()]).as_deref(),
            Some("echo 'a b'")
        );
        assert_eq!(
            shell_line("echo", &["it's".to_string()]).as_deref(),
            Some("echo 'it''s'")
        );
        assert_eq!(
            shell_line("type", &["C:\\Program Files\\my app\\file.txt".to_string()]).as_deref(),
            Some("type 'C:\\Program Files\\my app\\file.txt'")
        );
        assert_eq!(shell_line("   ", &[]), None);
    }

    #[test]
    fn command_bytes_use_cr_on_windows_and_strip_existing_crlf() {
        assert_eq!(command_bytes("echo hi", true), b"echo hi\r");
        assert_eq!(command_bytes("echo hi\r\n", true), b"echo hi\r");
        assert_eq!(command_bytes("echo hi\n", true), b"echo hi\r");
        assert_eq!(command_bytes("echo hi", false), b"echo hi\n");
        assert_eq!(command_bytes("echo hi\r\n", false), b"echo hi\n");
        assert_eq!(line_ending(true), "\r");
        assert_eq!(line_ending(false), "\n");
    }

    #[test]
    fn taskkill_terminates_the_whole_tree() {
        let args = taskkill_args(4242);
        assert_eq!(
            args,
            [
                "/PID".to_string(),
                "4242".to_string(),
                "/T".to_string(),
                "/F".to_string()
            ]
        );
    }
}
