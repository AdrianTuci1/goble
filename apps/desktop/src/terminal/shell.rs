use std::path::{Path, PathBuf};

use goble_pty::win_shell;

// ---------------------------------------------------------------------------
// Child process / PTY session
// ---------------------------------------------------------------------------

/// The shell to spawn: `$SHELL` when set, else `/bin/zsh`, on Unix; on
/// Windows `pwsh` when installed, else `powershell.exe`, else `%ComSpec%`.
pub fn default_shell() -> String {
    if cfg!(windows) {
        default_windows_shell()
    } else {
        default_unix_shell()
    }
}

fn default_unix_shell() -> String {
    if let Ok(shell) = std::env::var("SHELL") {
        if !shell.trim().is_empty() {
            return shell;
        }
    }
    // macOS defaults to zsh; a Linux host may not ship it, so fall back to the
    // first shell that exists instead of spawning a path the PTY cannot exec.
    for shell in ["/bin/zsh", "/bin/bash", "/bin/sh"] {
        if Path::new(shell).exists() {
            return shell.to_string();
        }
    }
    "/bin/sh".to_string()
}

/// The Windows shell choice: `pwsh.exe` if on PATH (or in the system
/// PowerShell directory), then `powershell.exe`, then `%ComSpec%`/cmd.exe.
fn default_windows_shell() -> String {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    // Windows PowerShell lives in a well-known directory that a stripped PATH
    // (some launchers and debuggers) may omit; include it as a fallback but
    // after PATH so an installed pwsh still wins.
    if let Some(root) = std::env::var_os("SystemRoot").filter(|value| !value.is_empty()) {
        let root = PathBuf::from(root);
        dirs.push(root.join("System32").join("WindowsPowerShell").join("v1.0"));
        dirs.push(root.join("System32"));
    }
    let comspec = std::env::var("ComSpec").ok();
    win_shell::choose_windows_shell(&dirs, comspec.as_deref(), |candidate| candidate.is_file())
        .program
}

/// Resolve a pane's working directory: the per-session path when it exists,
/// else the process cwd (a sane fallback so a shell always launches).
pub fn resolve_cwd(cwd: &str) -> PathBuf {
    if !cwd.is_empty() {
        let p = Path::new(cwd);
        if p.is_dir() {
            return p.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
}

/// The name a shell was invoked as, without its path: `bash`, `zsh`, ...
fn shell_name(shell: &str) -> &str {
    Path::new(shell)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(shell)
}

/// A per-session scratch directory for the integration script, so two panes
/// never share one. Removed when the session drops.
fn integration_dir() -> Option<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("goble-shell-{}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// How the daemon or in-process Windows backend should start one pane's shell.
///
/// The integration script is still the app's: bash is pointed at it with
/// `--rcfile`, zsh with `$ZDOTDIR` plus the shim's own variable, and Windows
/// PowerShell with `-NoExit -Command ". '<goble.ps1>'"`. The backend only
/// receives a program, its arguments and its environment, so PTY bytes (and
/// the hooks inside them) remain the app's to interpret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShellLaunch {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Scratch directory to remove when the session drops.
    pub integration_dir: Option<PathBuf>,
}

/// Build a pane's shell launch, pointing a supported shell at its
/// shell-integration script. bash is given `--rcfile`; zsh reads
/// `$ZDOTDIR/.zshrc`; PowerShell dot-sources `goble.ps1`. Each script then
/// reads the user's own rc itself (for bash/zsh), because both mechanisms
/// replace the file the shell would normally read. An unsupported shell is
/// spawned unchanged and degrades to a plain terminal.
pub(super) fn shell_command(shell: &str) -> ShellLaunch {
    if cfg!(windows) {
        shell_command_windows(shell)
    } else {
        shell_command_unix(shell)
    }
}

/// The Unix shell launch (bash/zsh integration). Also compiled on Windows so
/// cross-platform unit tests can exercise both launch builders; only the
/// platform dispatch above picks which one a real pane uses.
pub(crate) fn shell_command_unix(shell: &str) -> ShellLaunch {
    let program = shell.to_string();
    let name = shell_name(shell);
    if name.starts_with("bash") {
        let Some(dir) = integration_dir() else {
            return ShellLaunch {
                program,
                args: Vec::new(),
                env: Vec::new(),
                integration_dir: None,
            };
        };
        let script = dir.join("goble.bashrc");
        if std::fs::write(&script, goble_terminal::integration::BASH).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return ShellLaunch {
                program,
                args: Vec::new(),
                env: Vec::new(),
                integration_dir: None,
            };
        }
        ShellLaunch {
            program,
            args: vec!["--rcfile".to_string(), script.display().to_string()],
            env: Vec::new(),
            integration_dir: Some(dir),
        }
    } else if name.starts_with("zsh") {
        let Some(dir) = integration_dir() else {
            return ShellLaunch {
                program,
                args: Vec::new(),
                env: Vec::new(),
                integration_dir: None,
            };
        };
        if std::fs::write(dir.join(".zshrc"), goble_terminal::integration::ZSH).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return ShellLaunch {
                program,
                args: Vec::new(),
                env: Vec::new(),
                integration_dir: None,
            };
        }
        if std::fs::write(dir.join(".zshenv"), goble_terminal::integration::ZSH_ENV).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return ShellLaunch {
                program,
                args: Vec::new(),
                env: Vec::new(),
                integration_dir: None,
            };
        }
        let mut env = Vec::new();
        // Hand the script the directory of the user's own zshrc; ZDOTDIR now
        // points at ours, so it cannot find it on its own.
        if let Some(original) = std::env::var_os("ZDOTDIR")
            .filter(|value| !value.is_empty())
            .or_else(|| std::env::var_os("HOME"))
        {
            env.push((
                "GOBLE_ORIG_ZDOTDIR".to_string(),
                original.to_string_lossy().into_owned(),
            ));
        }
        env.push(("ZDOTDIR".to_string(), dir.display().to_string()));
        ShellLaunch {
            program,
            args: Vec::new(),
            env,
            integration_dir: Some(dir),
        }
    } else {
        ShellLaunch {
            program,
            args: Vec::new(),
            env: Vec::new(),
            integration_dir: None,
        }
    }
}

/// The Windows shell launch. PowerShell variants load `goble.ps1`; cmd.exe and
/// unsupported shells are spawned unchanged (and degrade to a plain terminal
/// whose blocks are not attributed by hooks).
pub(crate) fn shell_command_windows(shell: &str) -> ShellLaunch {
    let program = shell.to_string();
    let Some(kind) = win_shell::shell_kind(shell) else {
        return ShellLaunch {
            program,
            args: Vec::new(),
            env: Vec::new(),
            integration_dir: None,
        };
    };
    if !kind.is_powershell() {
        return ShellLaunch {
            program,
            args: Vec::new(),
            env: Vec::new(),
            integration_dir: None,
        };
    }
    let Some(dir) = integration_dir() else {
        return ShellLaunch {
            program,
            args: Vec::new(),
            env: Vec::new(),
            integration_dir: None,
        };
    };
    let script = dir.join("goble.ps1");
    if std::fs::write(&script, goble_terminal::integration::POWERSHELL).is_err() {
        let _ = std::fs::remove_dir_all(&dir);
        return ShellLaunch {
            program,
            args: Vec::new(),
            env: Vec::new(),
            integration_dir: None,
        };
    }
    let args = win_shell::powershell_integration_args(&script);
    ShellLaunch {
        program,
        args,
        env: Vec::new(),
        integration_dir: Some(dir),
    }
}

/// The bytes of a command line submitted to the interactive shell (the pane's
/// terminal, a conversation's `!` shell, or a saved host line).
pub(crate) fn command_line_bytes(text: &str) -> Vec<u8> {
    win_shell::command_bytes(text, cfg!(windows))
}
