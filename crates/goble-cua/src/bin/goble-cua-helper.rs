//! `goble-cua-helper`: the separate native computer-use helper process.
//!
//! Speaks JSON Lines on stdin/stdout (one request at a time, with host cancel
//! frames accepted). System/XTEST input is disabled unless launched with
//! `--allow-system-input`, which the host only passes after policy approval.

use std::io::{self, BufRead, Write};

use goble_cua::backend::{BackendConfig, PlatformBackend};
use goble_cua::server::{dispatch_line, ServerConfig};
use goble_cua::CuaBackend;

fn main() {
    let mut allow_system_input = false;
    let mut session_id = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--allow-system-input" => allow_system_input = true,
            "--session-id" => session_id = args.next(),
            "--version" => {
                println!("goble-cua-helper {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                eprintln!(
                    "Usage: goble-cua-helper [--allow-system-input] [--session-id <id>] [--version]"
                );
                return;
            }
            other => {
                eprintln!("goble-cua-helper: unknown argument {other}");
                std::process::exit(2);
            }
        }
    }
    let backend = PlatformBackend::new(BackendConfig {
        allow_system_input,
        session_id,
    });
    run(backend, ServerConfig { allow_system_input });
}

fn run(mut backend: PlatformBackend, config: ServerConfig) {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let reader = stdin.lock();
    for line in reader.lines() {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                eprintln!("goble-cua-helper: stdin read failed: {error}");
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(response) = dispatch_line(&mut backend, &config, &line) {
            if writeln!(stdout, "{response}").is_err() || stdout.flush().is_err() {
                break;
            }
        }
    }
    // Best-effort cleanup: release any held input before exiting.
    let _ = backend.release_held_inputs();
}
