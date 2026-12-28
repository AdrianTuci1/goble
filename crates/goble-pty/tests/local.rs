//! The in-process PTY backend: replay, detach/attach and clean kill. Runs on
//! Linux through the same portable-pty path Windows uses for ConPTY, so the
//! session lifecycle is covered where the Unix daemon suite runs.

#![cfg(unix)]

use std::time::{Duration, Instant};

use goble_pty::{LocalEvent, LocalPty, LocalRecv, LocalSpawnOptions};

const WAIT: Duration = Duration::from_secs(10);

fn wait_for_output(subscription: &goble_pty::LocalSubscription, needle: &[u8]) -> Vec<u8> {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        match subscription.next_timeout(Duration::from_millis(50)) {
            LocalRecv::Event(LocalEvent::Output { bytes, .. }) => {
                seen.extend_from_slice(&bytes);
                if seen.windows(needle.len()).any(|window| window == needle) {
                    return seen;
                }
            }
            LocalRecv::Event(LocalEvent::Exit { code }) => {
                panic!(
                    "session exited with {code} before emitting {needle:?}: {:?}",
                    String::from_utf8_lossy(&seen)
                )
            }
            LocalRecv::Timeout => {}
            LocalRecv::Closed => panic!("session closed before emitting {needle:?}"),
        }
    }
    panic!(
        "timed out waiting for {:?}; saw {:?}",
        String::from_utf8_lossy(needle),
        String::from_utf8_lossy(&seen)
    );
}

fn shell_options(script: &str) -> LocalSpawnOptions {
    LocalSpawnOptions {
        pane_id: "pane-local".to_string(),
        program: "/bin/sh".to_string(),
        args: vec!["-c".to_string(), script.to_string()],
        env: Vec::new(),
        cwd: std::env::temp_dir().display().to_string(),
        cols: 80,
        rows: 24,
    }
}

#[test]
fn replay_survives_detach_and_kill_removes_the_session() {
    let session = LocalPty::spawn(shell_options("printf 'LOCAL-READY\\n'; exec sleep 30"))
        .expect("spawn the local pty");
    let session_id = session.session_id().to_string();

    let first = session.subscribe(0).expect("subscribe live");
    wait_for_output(&first, b"LOCAL-READY");

    // Dropping the subscription detaches it; the shell stays alive and a new
    // attach replays the bytes from the replay ring.
    drop(first);
    assert!(session.is_alive(), "detach does not kill the shell");
    assert!(
        LocalPty::attach(&session_id, 0).is_ok(),
        "the session can be reattached"
    );

    let attached = LocalPty::attach(&session_id, 0).expect("reattach");
    wait_for_output(&attached.subscription, b"LOCAL-READY");
    drop(attached);

    session.kill();
    assert!(!session.is_alive(), "kill marks the session dead");
    assert!(
        LocalPty::attach(&session_id, 0).is_err(),
        "a killed session cannot be attached"
    );
}

#[test]
fn output_resize_and_exit_report_the_child_exit_code() {
    // The shell waits for one line before exiting, so the subscription is
    // attached before the exit event can be produced.
    let session = LocalPty::spawn(shell_options("printf 'EXIT-ME\\n'; IFS= read -r _; exit 7"))
        .expect("spawn a short-lived shell");
    session.resize(100, 30, 0, 0).expect("resize the pty");
    let info = session.info();
    assert_eq!((info.cols, info.rows), (100, 30));

    let subscription = session.subscribe(0).expect("subscribe");
    wait_for_output(&subscription, b"EXIT-ME");
    session.write(b"\r").expect("let the shell exit");

    let deadline = Instant::now() + WAIT;
    let mut code = None;
    while Instant::now() < deadline {
        match subscription.next_timeout(Duration::from_millis(50)) {
            LocalRecv::Event(LocalEvent::Output { .. }) => {}
            LocalRecv::Event(LocalEvent::Exit { code: exit }) => {
                code = Some(exit);
                break;
            }
            LocalRecv::Timeout => {}
            LocalRecv::Closed => break,
        }
    }
    assert_eq!(code, Some(7), "the child's exit code reaches subscribers");
    assert!(!session.is_alive());
}

#[test]
fn writing_input_reaches_the_shell_and_bad_cwd_is_refused() {
    let mut options = shell_options("read line; printf 'GOT:%s\\n' \"$line\"; exit 0");
    options.args = vec![
        "-c".to_string(),
        "IFS= read -r line; printf 'GOT:%s\\n' \"$line\"; exit 0".to_string(),
    ];
    let session = LocalPty::spawn(options).expect("spawn a reading shell");
    let subscription = session.subscribe(0).expect("subscribe");
    session.write(b"hello\r").expect("write input");
    wait_for_output(&subscription, b"GOT:hello");
    session.kill();

    let mut bad = shell_options("exit 0");
    bad.cwd = "/definitely/not/a/real/dir/xyz".to_string();
    assert!(LocalPty::spawn(bad).is_err(), "a missing cwd is refused");
}
