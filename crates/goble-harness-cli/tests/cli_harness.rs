//! End-to-end tests for [`goble_harness_cli::CliHarness`] driving a real
//! subprocess (the `harness_fixture` bin in this crate).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use goble_harness_cli::{CliHarness, CliHarnessConfig};
use goble_harness_protocol::HarnessServerEvent;
use goble_harness_runtime::HarnessRuntime;
use goble_harness_types::{HarnessId, HarnessTurn, SessionId};

fn fixture_path() -> &'static str {
    env!("CARGO_BIN_EXE_harness_fixture")
}

fn harness(mode: &str) -> CliHarness {
    CliHarness::new(CliHarnessConfig::new(
        HarnessId::new("cli"),
        vec![fixture_path().to_string(), mode.to_string()],
    ))
    .expect("build cli harness")
}

fn turn(session: &str) -> HarnessTurn {
    HarnessTurn::new(HarnessId::new("cli"), SessionId::new(session), "do it")
}

#[tokio::test]
async fn run_streams_delta_then_done() {
    let h = harness("happy");
    let run = h.run(turn("s1"), Arc::new(AtomicBool::new(false)));

    let events: Vec<_> = tokio::time::timeout(
        Duration::from_secs(5),
        run.events.collect(),
    )
    .await
    .expect("turn should finish");

    assert!(
        events.iter().any(|e| matches!(e, HarnessServerEvent::AssistantDelta { delta, .. } if delta == "from-fixture")),
        "expected the fixture delta"
    );
    assert!(
        events.iter().any(|e| matches!(e, HarnessServerEvent::Done { session_id } if session_id == &SessionId::new("s1"))),
        "expected a Done for the session"
    );
}

#[tokio::test]
async fn cancel_ends_a_suspended_stream() {
    let h = harness("suspend");
    let cancel = Arc::new(AtomicBool::new(false));
    let mut run = h.run(turn("s1"), Arc::clone(&cancel));

    // First event is the delta the fixture emits on Run.
    let first = tokio::time::timeout(Duration::from_secs(5), run.events.next())
        .await
        .expect("delta should arrive")
        .expect("stream not empty");
    assert!(matches!(first, HarnessServerEvent::AssistantDelta { .. }));

    // Cancel kills the child; the stream must terminate without a Done.
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    h.cancel();

    let rest: Vec<_> = tokio::time::timeout(
        Duration::from_secs(5),
        run.events.collect(),
    )
    .await
    .expect("cancelled stream should end");

    assert!(
        !rest.iter().any(|e| matches!(e, HarnessServerEvent::Done { .. })),
        "a cancelled turn must not report Done"
    );
}

#[tokio::test]
async fn resume_streams_response_then_done() {
    let h = CliHarness::new(CliHarnessConfig::new(
        HarnessId::new("cli"),
        vec![fixture_path().to_string(), "resume".to_string()],
    ))
    .expect("build cli harness");

    let run = h
        .resume(&SessionId::new("s1"), "my answer", None)
        .expect("resume is supported");

    let events: Vec<_> = tokio::time::timeout(
        Duration::from_secs(5),
        run.events.collect(),
    )
    .await
    .expect("resumed turn should finish");

    assert!(
        events.iter().any(|e| matches!(e, HarnessServerEvent::AssistantDelta { delta, .. } if delta == "my answer")),
        "resume should stream the response"
    );
    assert!(
        events.iter().any(|e| matches!(e, HarnessServerEvent::Done { .. })),
        "resume should settle with Done"
    );
}

fn read_tree_pids(path: &Path) -> (u32, u32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            let pids: Vec<u32> = text
                .lines()
                .filter_map(|line| line.trim().parse().ok())
                .collect();
            if pids.len() >= 2 {
                return (pids[0], pids[1]);
            }
        }
        assert!(
            Instant::now() < deadline,
            "fixture did not write its parent/grandchild pids to {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn process_alive(pid: u32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some(close) = stat.rfind(')') else {
        return true;
    };
    let state = stat[close + 1..]
        .split_whitespace()
        .next()
        .unwrap_or("R");
    !matches!(state, "Z" | "X" | "x")
}

async fn assert_process_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if !process_alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("process {pid} survived cleanup");
}

fn tree_harness(pid_file: &Path) -> CliHarness {
    CliHarness::new(CliHarnessConfig::new(
        HarnessId::new("cli"),
        vec![
            fixture_path().to_string(),
            "tree".to_string(),
            pid_file.to_string_lossy().to_string(),
        ],
    ))
    .expect("build tree cli harness")
}

#[tokio::test]
async fn cancel_kills_child_and_grandchild_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("tree.pids");
    let h = tree_harness(&pid_file);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut run = h.run(turn("tree-cancel"), Arc::clone(&cancel));

    let first = tokio::time::timeout(Duration::from_secs(5), run.events.next())
        .await
        .expect("fixture delta should arrive")
        .expect("stream not empty");
    assert!(matches!(
        first,
        HarnessServerEvent::AssistantDelta { delta, .. } if delta == "from-fixture-tree"
    ));
    let (parent, grandchild) = read_tree_pids(&pid_file);
    assert!(process_alive(parent), "parent fixture should be running");
    assert!(process_alive(grandchild), "grandchild should be running");

    cancel.store(true, Ordering::Relaxed);
    h.cancel();
    let rest: Vec<_> = tokio::time::timeout(Duration::from_secs(5), run.events.collect())
        .await
        .expect("cancelled stream should end");
    assert!(
        !rest
            .iter()
            .any(|event| matches!(event, HarnessServerEvent::Done { .. })),
        "a cancelled turn must not report Done"
    );
    assert_process_gone(parent).await;
    assert_process_gone(grandchild).await;
}

#[tokio::test]
async fn turn_timeout_kills_child_and_grandchild_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("tree.pids");
    let config = CliHarnessConfig::new(
        HarnessId::new("cli"),
        vec![
            fixture_path().to_string(),
            "tree".to_string(),
            pid_file.to_string_lossy().to_string(),
        ],
    )
    .with_turn_timeout(Duration::from_millis(500))
    .with_kill_timeout(Duration::from_secs(2));
    let h = CliHarness::new(config).expect("build tree cli harness");
    let run = h.run(turn("tree-timeout"), Arc::new(AtomicBool::new(false)));
    let events: Vec<_> = tokio::time::timeout(Duration::from_secs(5), run.events.collect())
        .await
        .expect("timed out turn should finish promptly");
    let message = events
        .iter()
        .find_map(|event| match event {
            HarnessServerEvent::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .expect("timeout should surface an Error event");
    assert!(message.contains("timed out"), "{message}");
    let (parent, grandchild) = read_tree_pids(&pid_file);
    assert_process_gone(parent).await;
    assert_process_gone(grandchild).await;
}

#[tokio::test]
async fn dropping_the_stream_kills_child_and_grandchild() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("tree.pids");
    let h = tree_harness(&pid_file);
    let mut run = h.run(turn("tree-drop"), Arc::new(AtomicBool::new(false)));
    let first = tokio::time::timeout(Duration::from_secs(5), run.events.next())
        .await
        .expect("fixture delta should arrive")
        .expect("stream not empty");
    assert!(matches!(
        first,
        HarnessServerEvent::AssistantDelta { delta, .. } if delta == "from-fixture-tree"
    ));
    let (parent, grandchild) = read_tree_pids(&pid_file);
    drop(run);
    assert_process_gone(parent).await;
    assert_process_gone(grandchild).await;
}

#[tokio::test]
async fn dropping_the_harness_kills_active_child_and_grandchild() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("tree.pids");
    let h = tree_harness(&pid_file);
    let mut run = h.run(turn("tree-harness-drop"), Arc::new(AtomicBool::new(false)));
    let first = tokio::time::timeout(Duration::from_secs(5), run.events.next())
        .await
        .expect("fixture delta should arrive")
        .expect("stream not empty");
    assert!(matches!(
        first,
        HarnessServerEvent::AssistantDelta { delta, .. } if delta == "from-fixture-tree"
    ));
    let (parent, grandchild) = read_tree_pids(&pid_file);
    drop(h);
    assert_process_gone(parent).await;
    assert_process_gone(grandchild).await;
    let rest: Vec<HarnessServerEvent> =
        tokio::time::timeout(Duration::from_secs(5), run.events.collect())
            .await
            .expect("stream should settle after the harness is dropped");
    assert!(
        !rest
            .iter()
            .any(|event| matches!(event, HarnessServerEvent::Done { .. })),
        "a dropped harness must not report Done"
    );
}
