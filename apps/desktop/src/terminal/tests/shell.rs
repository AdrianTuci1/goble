use std::collections::HashSet;
use std::path::{Path, PathBuf};

use goble_pty::win_shell::{
    self, choose_windows_shell, powershell_integration_args, WindowsShellKind,
};

use super::*;

#[test]
fn cwd_resolution_falls_back_to_process_dir() {
    let cwd = resolve_cwd("/definitely/not/a/real/dir/xyz");
    assert!(cwd.is_absolute());
    let cwd2 = resolve_cwd("");
    assert!(cwd2.is_absolute());
}

#[test]
fn windows_shell_selection_prefers_pwsh_then_powershell_then_cmd() {
    let dirs = vec![
        PathBuf::from(r"C:\Program Files\PowerShell\7"),
        PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0"),
    ];
    let has = |files: &[&str]| {
        // `Path::join` uses the host separator; normalise Windows-style seeds
        // and host-joined candidates so the lookup logic is exercised on Unix.
        let normalize = |text: &str| text.replace('\\', "/");
        let files: HashSet<String> = files.iter().map(|f| normalize(f)).collect();
        move |path: &Path| files.contains(&normalize(&path.to_string_lossy()))
    };

    let pwsh = choose_windows_shell(
        &dirs,
        Some(r"C:\Windows\System32\cmd.exe"),
        has(&[
            r"C:\Program Files\PowerShell\7\pwsh.exe",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        ]),
    );
    assert_eq!(pwsh.kind, WindowsShellKind::Pwsh);
    assert_eq!(
        pwsh.program.replace('/', "\\"),
        r"C:\Program Files\PowerShell\7\pwsh.exe"
    );

    let powershell = choose_windows_shell(
        &dirs,
        Some(r"C:\Windows\System32\cmd.exe"),
        has(&[r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"]),
    );
    assert_eq!(powershell.kind, WindowsShellKind::WindowsPowerShell);

    let cmd = choose_windows_shell(&dirs, Some(r"C:\Windows\System32\cmd.exe"), has(&[]));
    assert_eq!(cmd.kind, WindowsShellKind::Cmd);
    assert_eq!(cmd.program, r"C:\Windows\System32\cmd.exe");

    let bare = choose_windows_shell(&dirs, None, has(&[]));
    assert_eq!(bare.program, "cmd.exe");
}

#[test]
fn windows_shell_command_points_powershell_at_the_integration_script() {
    for shell in [
        r"C:\Program Files\PowerShell\7\pwsh.exe",
        r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        "pwsh",
    ] {
        let launch = crate::terminal::shell::shell_command_windows(shell);
        assert_eq!(launch.program, shell);
        assert_eq!(launch.env, Vec::<(String, String)>::new());
        assert!(!launch.args.iter().any(|arg| arg == "-NoProfile"));
        assert!(launch.args.iter().any(|arg| arg == "-NoExit"));
        assert!(launch.args.iter().any(|arg| arg == "-Command"));
        let script = launch
            .integration_dir
            .clone()
            .expect("PowerShell gets an integration temp dir")
            .join("goble.ps1");
        assert!(
            script.is_file(),
            "the integration script was written to {}",
            script.display()
        );
        let written = std::fs::read_to_string(&script).expect("read integration script");
        assert!(written.contains("__GobleEmitPreexec"));
        let command = launch.args.last().expect("the -Command payload");
        assert!(command.contains("goble.ps1"), "{command}");
        let _ = std::fs::remove_dir_all(launch.integration_dir.expect("dir"));
    }
}

#[test]
fn windows_cmd_shell_has_no_integration_and_spawns_unchanged() {
    let launch = crate::terminal::shell::shell_command_windows(r"C:\Windows\System32\cmd.exe");
    assert_eq!(launch.program, r"C:\Windows\System32\cmd.exe");
    assert!(launch.args.is_empty());
    assert!(launch.integration_dir.is_none());
}

#[test]
fn windows_shell_quoting_handles_spaces_apostrophes_and_paths() {
    assert_eq!(
        win_shell::shell_line(
            "type",
            &[r"C:\Users\O'Brien\My Files\notes.txt".to_string()]
        )
        .as_deref(),
        Some(r"type 'C:\Users\O''Brien\My Files\notes.txt'")
    );
    let args = powershell_integration_args(&PathBuf::from(r"C:\Users\O'Brien\goble.ps1"));
    assert_eq!(
        args.last().map(String::as_str),
        Some(r". 'C:\Users\O''Brien\goble.ps1'")
    );
}

#[test]
fn command_line_bytes_use_crlf_safely_per_platform() {
    assert_eq!(
        crate::terminal::shell::command_line_bytes("Get-ChildItem"),
        if cfg!(windows) {
            b"Get-ChildItem\r".to_vec()
        } else {
            b"Get-ChildItem\n".to_vec()
        }
    );
    assert_eq!(win_shell::command_bytes("echo hi\r\n", true), b"echo hi\r");
    assert_eq!(
        win_shell::command_bytes("echo hi\r\n", false),
        b"echo hi\n",
        "a CRLF line does not accumulate a second terminator on Unix"
    );
}

#[test]
fn powershell_integration_script_carries_every_hook_and_keeps_the_prompt() {
    let script = goble_terminal::integration::POWERSHELL;
    for expected in [
        "InitShell",
        "Bootstrapped",
        "Preexec",
        "CommandFinished",
        "Precmd",
        "honor_ps1",
        "PSConsoleHostReadLine",
        "LASTEXITCODE",
    ] {
        assert!(
            script.contains(expected),
            "missing {expected} in PowerShell integration"
        );
    }
}
