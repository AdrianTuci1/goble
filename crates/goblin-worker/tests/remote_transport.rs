//! Real end-to-end transport test: a locally spawned `goblin --mode=local`
//! worker behind a TCP stand-in for the SSH `-L` tunnel, driven by the same
//! `goble_daemon_client::RemoteClient` the desktop SSH window uses.
//!
//! Covers: pair -> token/Origin rejection -> authenticated WS + Hello/pairing
//! handshake -> snapshot/settings/chats -> PTY open/input/resize/exit ->
//! disconnect + reconnect with durable PTY replay/resume -> agent turn ->
//! file/media/git reads -> cancellation.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use goble_core::agent::AgentSpec;
use goble_core::protocol::{
    decode_attachment_bytes, DesktopMessage, WorkerMessage, PROTOCOL_VERSION,
};
use goble_core::worker::WorkerId;
use goble_daemon_client::remote::{
    BackoffConfig, PairingConfig, PtyEvent, RemoteClient, RemoteConfig, RemoteError, RemoteEvent,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

const GOBLIN_BIN: &str = env!("CARGO_BIN_EXE_goblin");

fn find_free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().unwrap().port()
}

/// A TCP stand-in for `ssh -N -L local:127.0.0.1:worker`: every accepted
/// connection is forwarded byte-for-byte to the worker's real port.
async fn spawn_tunnel(target: SocketAddr) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind tunnel");
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut inbound, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let Ok(mut outbound) = TcpStream::connect(target).await else {
                    return;
                };
                let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
            });
        }
    });
    (addr, handle)
}

struct WorkerGuard {
    child: tokio::process::Child,
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

async fn spawn_worker(
    workspace_root: &Path,
    scratch: &Path,
    port: u16,
) -> WorkerGuard {
    assert!(Path::new(GOBLIN_BIN).exists(), "goblin binary built");
    let mut command = tokio::process::Command::new(GOBLIN_BIN);
    command
        .args([
            "--mode=local",
            "--bind",
            &format!("127.0.0.1:{port}"),
            "--workspace-root",
            &workspace_root.to_string_lossy(),
            "--task-store",
            &scratch.join("tasks.db").to_string_lossy(),
            "--vault-path",
            &scratch.join("vault.json").to_string_lossy(),
        ])
        .env("RUST_LOG", "warn")
        .env("LLM_PROVIDER", "mock")
        .env("GOBLIN_REQUIRE_AUTH", "1")
        .env("SHELL", "/bin/sh")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("spawn goblin --mode=local");
    for _ in 0..100 {
        if let Ok(response) = reqwest::get(format!("http://127.0.0.1:{port}/health")).await {
            if response.status().is_success() {
                return WorkerGuard { child };
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = child.start_kill();
    panic!("goblin did not become healthy");
}

async fn wait_pty_output(
    events: &mut broadcast::Receiver<RemoteEvent>,
    pane_id: &str,
    needle: &str,
    timeout: Duration,
) -> String {
    let pane_id = pane_id.to_string();
    let pane_for_err = pane_id.clone();
    let needle = needle.to_string();
    let needle_for_err = needle.clone();
    tokio::time::timeout(timeout, async move {
        let mut seen = String::new();
        loop {
            match events.recv().await.expect("event stream closed") {
                RemoteEvent::Pty {
                    pane_id: pane,
                    event: PtyEvent::Output(bytes),
                } if pane == pane_id => {
                    seen.push_str(&String::from_utf8_lossy(&bytes));
                    if seen.contains(&needle) {
                        return seen;
                    }
                }
                RemoteEvent::Pty {
                    pane_id: pane,
                    event: PtyEvent::Error(message),
                } if pane == pane_id => panic!("pty error: {message}"),
                _ => {}
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for PTY output {needle_for_err:?} on {pane_for_err}"))
}

async fn wait_pty_exit(
    events: &mut broadcast::Receiver<RemoteEvent>,
    pane_id: &str,
    timeout: Duration,
) -> Option<i32> {
    let pane_id = pane_id.to_string();
    tokio::time::timeout(timeout, async move {
        loop {
            match events.recv().await.expect("event stream closed") {
                RemoteEvent::Pty {
                    pane_id: pane,
                    event: PtyEvent::Exit(code),
                } if pane == pane_id => return code,
                _ => {}
            }
        }
    })
    .await
    .expect("timed out waiting for PTY exit")
}

async fn wait_worker_message(
    events: &mut broadcast::Receiver<RemoteEvent>,
    timeout: Duration,
    mut matches: impl FnMut(&WorkerMessage) -> bool,
) -> WorkerMessage {
    tokio::time::timeout(timeout, async {
        loop {
            if let RemoteEvent::Worker(message) = events.recv().await.expect("event stream closed")
            {
                if matches(&message) {
                    return message;
                }
            }
        }
    })
    .await
    .expect("timed out waiting for worker message")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_transport_end_to_end_over_ssh_tunnel_standin() {
    let temp = tempfile::tempdir().expect("tempdir");
    let workspace = temp.path().join("workspace");
    let scratch = temp.path().join("scratch");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(&scratch).unwrap();
    // Files the worker serves over the transport.
    std::fs::write(workspace.join("hello.txt"), b"hello from remote").unwrap();
    let image_bytes = b"\x89PNG\r\n\x1a\nremote-image-payload-bytes";
    std::fs::write(workspace.join("photo.png"), image_bytes).unwrap();
    if std::process::Command::new("git")
        .arg("-C")
        .arg(&workspace)
        .args(["init", "-q"])
        .status()
        .is_ok_and(|status| status.success())
    {
        std::fs::write(workspace.join("changed.txt"), b"new line\n").unwrap();
    }

    let port = find_free_port();
    let _worker = spawn_worker(&workspace, &scratch, port).await;
    let target: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let (tunnel, _tunnel_task) = spawn_tunnel(target).await;
    let tunnel_addr = tunnel.to_string();
    let ws_url = format!("ws://{tunnel_addr}/ws");

    // A production (require-auth) worker rejects unauthenticated /ws even
    // before any pairing has happened.
    assert!(
        tokio_tungstenite::connect_async(&ws_url).await.is_err(),
        "a fresh require-auth worker rejects unauthenticated /ws"
    );

    // --- /pair issues a session token through the tunnel ---
    let pairing_code_hash = goble_core::crypto::hash_pairing_code("e2e-code", &[0u8; 16]).unwrap();
    let response = reqwest::Client::new()
        .post(format!("http://{tunnel_addr}/pair"))
        .json(&serde_json::json!({ "pairing_code_hash": pairing_code_hash }))
        .send()
        .await
        .expect("POST /pair through tunnel");
    let status = response.status();
    let body = response.text().await.unwrap();
    assert!(status.is_success(), "pair status {status}: {body}");
    let paired: serde_json::Value = serde_json::from_str(&body).unwrap();
    let token = paired["auth_token"]
        .as_str()
        .expect("pair returns auth token")
        .to_string();
    let worker_id = paired["worker_id"].as_str().unwrap().to_string();
    assert!(!token.is_empty() && !worker_id.is_empty());

    // --- token and Origin rejection on /ws ---
    assert!(
        tokio_tungstenite::connect_async(&ws_url).await.is_err(),
        "a /ws without the issued token is rejected"
    );
    assert!(
        tokio_tungstenite::connect_async(format!("{ws_url}?token=not-the-token"))
            .await
            .is_err(),
        "a wrong token is rejected"
    );
    {
        use tokio_tungstenite::tungstenite::http::HeaderValue;
        let mut request = format!("{ws_url}?token={token}")
            .as_str()
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Origin", HeaderValue::from_static("https://evil.example"));
        assert!(
            tokio_tungstenite::connect_async(request).await.is_err(),
            "a cross-site browser Origin is rejected even with a valid token"
        );
    }
    {
        use tokio_tungstenite::tungstenite::http::HeaderValue;
        let mut request = format!("{ws_url}?token={token}")
            .as_str()
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Origin", HeaderValue::from_static("http://127.0.0.1:8787"));
        let (stream, _) = tokio_tungstenite::connect_async(request)
            .await
            .expect("loopback Origin + valid token is accepted");
        let (mut write, _read) = stream.split();
        let _ = write.send(Message::Close(None)).await;
    }

    // --- RemoteClient connects via the tunnel, authenticates and pairs ---
    let config = RemoteConfig::for_tunnel(&tunnel_addr)
        .with_token(Some(token.clone()))
        .with_pairing(PairingConfig {
            worker_id: Some(WorkerId(worker_id.clone())),
            pairing_code_hash: Some(pairing_code_hash.clone()),
            link_id: None,
        })
        .with_timeouts(Duration::from_secs(5), Duration::from_secs(10))
        .with_backoff(BackoffConfig::fixed(Duration::from_millis(30), Some(5)));
    let client = RemoteClient::connect_blocking(config.clone())
        .expect("RemoteClient connects through tunnel, pairs and handshakes");
    assert!(client.phase().is_connected());
    let info = client.connected_info().expect("HelloAck negotiated");
    assert_eq!(info.protocol_version, PROTOCOL_VERSION);
    assert_eq!(info.worker_id, worker_id);
    for capability in ["pty", "agents", "files", "media", "ui_state", "git"] {
        assert!(
            info.supports(capability),
            "worker advertises {capability}: {:?}",
            info.capabilities
        );
    }

    // --- snapshot / settings / chats over request-correlated RPCs ---
    let snapshot = client
        .request(
            "snap-1",
            DesktopMessage::SnapshotRequest {
                request_id: "snap-1".into(),
            },
            Duration::from_secs(5),
        )
        .expect("snapshot reply");
    match snapshot {
        WorkerMessage::Snapshot { snapshot, .. } => {
            assert_eq!(
                snapshot["workspace_root"],
                workspace.to_string_lossy().as_ref()
            );
            assert_eq!(snapshot["worker_id"], worker_id);
        }
        other => panic!("unexpected snapshot reply {other:?}"),
    }
    let canceled = client
        .request(
            "cancel-me",
            DesktopMessage::CancelRequest {
                request_id: "cancel-me".into(),
            },
            Duration::from_secs(5),
        )
        .expect("cancel reply");
    assert_eq!(
        canceled,
        WorkerMessage::RequestCancelled {
            request_id: "cancel-me".into()
        }
    );

    // --- file read: whole, range chunks, MIME and error codes ---
    let hello_path = workspace.join("hello.txt").display().to_string();
    let chunk = client
        .request(
            "file-1",
            DesktopMessage::ReadFileRequest {
                request_id: "file-1".into(),
                path: hello_path.clone(),
                offset: None,
                max_bytes: None,
            },
            Duration::from_secs(5),
        )
        .expect("whole file read");
    match chunk {
        WorkerMessage::FileChunk {
            data,
            mime,
            total_size,
            eof,
            ..
        } => {
            assert_eq!(decode_attachment_bytes(&data).unwrap(), b"hello from remote");
            assert_eq!(mime, "text/plain");
            assert_eq!(total_size, 17);
            assert!(eof);
        }
        other => panic!("unexpected file reply {other:?}"),
    }
    let part = client
        .request(
            "file-2",
            DesktopMessage::ReadFileRequest {
                request_id: "file-2".into(),
                path: hello_path.clone(),
                offset: Some(0),
                max_bytes: Some(5),
            },
            Duration::from_secs(5),
        )
        .unwrap();
    match part {
        WorkerMessage::FileChunk { data, eof, .. } => {
            assert_eq!(decode_attachment_bytes(&data).unwrap(), b"hello");
            assert!(!eof);
        }
        other => panic!("unexpected file reply {other:?}"),
    }
    let missing = client
        .request(
            "file-3",
            DesktopMessage::ReadFileRequest {
                request_id: "file-3".into(),
                path: "does-not-exist.txt".into(),
                offset: None,
                max_bytes: None,
            },
            Duration::from_secs(5),
        );
    assert!(
        matches!(&missing, Err(RemoteError::Rejected { code, .. }) if code == "not_found"),
        "missing file is rejected with not_found: {missing:?}"
    );

    // --- media fetch chunked with MIME + EOF ---
    let photo_path = workspace.join("photo.png").display().to_string();
    let mut offset = 0u64;
    let mut fetched = Vec::new();
    let mut mime = String::new();
    for index in 0..32 {
        let request_id = format!("media-{index}");
        let reply = client
            .request(
                request_id.clone(),
                DesktopMessage::ReadMediaRequest {
                    request_id,
                    path: photo_path.clone(),
                    offset: Some(offset),
                    max_bytes: Some(8),
                },
                Duration::from_secs(5),
            )
            .expect("media chunk");
        match reply {
            WorkerMessage::MediaChunk {
                data, eof, mime: m, ..
            } => {
                let bytes = decode_attachment_bytes(&data).unwrap();
                assert!(bytes.len() <= 8, "media chunk capped at requested size");
                fetched.extend_from_slice(&bytes);
                mime = m;
                offset += bytes.len() as u64;
                if eof {
                    break;
                }
            }
            other => panic!("unexpected media reply {other:?}"),
        }
    }
    assert_eq!(fetched, image_bytes);
    assert_eq!(mime, "image/png");

    // --- git changed-files / diff ---
    if workspace.join(".git").exists() {
        let changed = client
            .request(
                "changed-1",
                DesktopMessage::ChangedFilesRequest {
                    request_id: "changed-1".into(),
                    path: workspace.display().to_string(),
                },
                Duration::from_secs(5),
            )
            .expect("changed files");
        match changed {
            WorkerMessage::ChangedFiles { files, .. } => {
                assert!(
                    files
                        .iter()
                        .any(|file| file["path"] == "changed.txt"),
                    "changed.txt is reported: {files:?}"
                );
            }
            other => panic!("unexpected changed reply {other:?}"),
        }
        let diff = client
            .request(
                "diff-1",
                DesktopMessage::DiffRequest {
                    request_id: "diff-1".into(),
                    path: workspace.display().to_string(),
                    file: None,
                },
                Duration::from_secs(5),
            )
            .expect("diff");
        match diff {
            WorkerMessage::Diff { diff, .. } => {
                let entry = diff["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|file| file["path"] == "changed.txt")
                    .expect("changed.txt in diff");
                assert!(
                    entry["diff"].as_str().unwrap_or("").contains("+new line"),
                    "diff body carries the new line: {entry:?}"
                );
            }
            other => panic!("unexpected diff reply {other:?}"),
        }
    }

    // --- PTY open -> input -> resize -> exit over the transport ---
    let mut events = client.subscribe();
    client
        .open_pty_sync(
            "pane-1",
            workspace.to_str().unwrap(),
            80,
            24,
            Duration::from_secs(5),
        )
        .expect("open remote PTY");
    client
        .pty_input("pane-1", b"printf 'remote-%s\\n' hello\n")
        .unwrap();
    wait_pty_output(&mut events, "pane-1", "remote-hello", Duration::from_secs(10)).await;
    client.pty_resize("pane-1", 100, 30).unwrap();
    client.pty_input("pane-1", b"stty size\n").unwrap();
    wait_pty_output(&mut events, "pane-1", "30 100", Duration::from_secs(10)).await;
    client.pty_input("pane-1", b"exit 7\n").unwrap();
    let exit = wait_pty_exit(&mut events, "pane-1", Duration::from_secs(10)).await;
    assert_eq!(exit, Some(7), "remote PTY reports its child's exit code");
    client.close_pty("pane-1").unwrap();

    // --- reconnect/resume: the worker keeps the PTY and replays scrollback ---
    client
        .open_pty_sync(
            "pane-2",
            workspace.to_str().unwrap(),
            80,
            24,
            Duration::from_secs(5),
        )
        .expect("open durable PTY");
    client
        .pty_input("pane-2", b"printf 'keep-%s\\n' alive\n")
        .unwrap();
    wait_pty_output(&mut events, "pane-2", "keep-alive", Duration::from_secs(10)).await;

    // Simulate the GUI's socket going away; the remote server keeps running.
    client.shutdown_blocking(Duration::from_secs(2));
    tokio::time::sleep(Duration::from_millis(150)).await;

    let resumed = RemoteClient::connect_blocking(config.clone())
        .expect("reconnect to the same worker");
    assert!(resumed.phase().is_connected());
    let mut resumed_events = resumed.subscribe();
    resumed
        .open_pty_sync(
            "pane-2",
            workspace.to_str().unwrap(),
            90,
            25,
            Duration::from_secs(5),
        )
        .expect("reattach durable PTY after reconnect");
    let replay = wait_pty_output(
        &mut resumed_events,
        "pane-2",
        "keep-alive",
        Duration::from_secs(10),
    )
    .await;
    assert!(
        replay.contains("keep-alive"),
        "reconnect replayed the scrollback: {replay:?}"
    );
    resumed
        .pty_input("pane-2", b"printf 'post-%s\\n' reconnect\n")
        .unwrap();
    wait_pty_output(
        &mut resumed_events,
        "pane-2",
        "post-reconnect",
        Duration::from_secs(10),
    )
    .await;
    resumed.close_pty("pane-2").unwrap();
    let _ = wait_pty_exit(&mut resumed_events, "pane-2", Duration::from_secs(10)).await;

    // --- agent turn over RunAgentForThreadReply (mock provider) ---
    let trace_id = "trace-e2e";
    let spec = AgentSpec::new("remote-e2e", "do nothing and finish");
    resumed
        .send_message(DesktopMessage::RunAgentForThreadReply {
            trace_id: trace_id.into(),
            thread_id: "thread-e2e".into(),
            agent_id: spec.id.clone(),
            prompt: "say ok".into(),
            spec: spec.clone(),
            mcp_servers: Vec::new(),
        })
        .expect("send remote turn");
    let reply = wait_worker_message(&mut resumed_events, Duration::from_secs(20), |message| {
        matches!(message, WorkerMessage::ThreadAgentReply { thread_id, .. } if thread_id == "thread-e2e")
    })
    .await;
    match reply {
        WorkerMessage::ThreadAgentReply { content, .. } => {
            assert!(!content.trim().is_empty(), "remote agent replied: {content:?}");
        }
        other => panic!("unexpected turn reply {other:?}"),
    }
    let fetched = resumed
        .request(
            "chat-e2e",
            DesktopMessage::ChatRequest {
                request_id: "chat-e2e".into(),
                chat_id: "thread-e2e".into(),
            },
            Duration::from_secs(5),
        )
        .expect("read remote chat");
    match fetched {
        WorkerMessage::Chat { chat: Some(chat), .. } => {
            let messages = chat["messages"].as_array().unwrap();
            assert!(
                messages.iter().any(|m| m["role"] == "user" && m["content"] == "say ok"),
                "user message persisted: {messages:?}"
            );
            assert!(
                messages.iter().any(|m| m["role"] == "assistant"),
                "assistant reply persisted: {messages:?}"
            );
        }
        other => panic!("unexpected chat reply {other:?}"),
    }

    // --- subscription + server-pushed state event ---
    let subscribed = resumed
        .request(
            "sub-1",
            DesktopMessage::Subscribe {
                request_id: "sub-1".into(),
                topics: vec!["chats".into(), "settings".into()],
            },
            Duration::from_secs(5),
        )
        .expect("subscribe reply");
    assert_eq!(
        subscribed,
        WorkerMessage::Subscribed {
            request_id: "sub-1".into(),
            topics: vec!["chats".into(), "settings".into()],
        }
    );
    let appended = resumed
        .request(
            "append-1",
            DesktopMessage::AppendChatMessageRequest {
                request_id: "append-1".into(),
                chat_id: "thread-e2e".into(),
                role: "user".into(),
                content: "follow-up".into(),
            },
            Duration::from_secs(5),
        )
        .expect("append message reply");
    assert!(matches!(appended, WorkerMessage::MessageStored { .. }));
    let event = wait_worker_message(&mut resumed_events, Duration::from_secs(5), |message| {
        matches!(message, WorkerMessage::Event { topic, .. } if topic == "chats")
    })
    .await;
    assert!(matches!(event, WorkerMessage::Event { .. }));

    resumed.shutdown_blocking(Duration::from_secs(2));
}
