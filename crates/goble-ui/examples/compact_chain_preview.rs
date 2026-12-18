//! Headless previews of the compact three-level tool chain.
//!
//! Renders the real `ChatView` tree in dark and light:
//!
//! * `compact-chain-live-{exploring,commands,editing}-{dark,light}.png` — a
//!   running turn collapsed to the one L1 row whose words follow the newest
//!   live action, with the plan card above it.
//! * `compact-chain-phases-{dark,light}.png` — a settled run opened at L1, so
//!   its three L2 phase rows (`Explored …`, `Ran …`, `Edited …`) are visible.
//! * `compact-chain-expanded-{dark,light}.png` — the same run with one L2 phase
//!   opened, so its L3 calls are visible under the phase.
//! * `compact-chain-combined-{dark,light}.png` — an L2 phase that read and
//!   searched, drawn as one combined line, opened to its L3 calls.
//! * `compact-chain-chevrons-{dark,light}.png` — closed, open and failed rows
//!   side by side, showing the tight centred chevron and the direction/ink
//!   mapping.
//!
//! Usage: `cargo run -p goble-ui --example compact_chain_preview -- --out <dir>`
//! The committed shots live under `docs/design/previews/`.

#[path = "composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::tool_fold_key;
use goble_ui::elements::chat_content::{
    ChatFragment, ChatMessage, ChatRole, ToolCall, ToolDisplayMode,
};
use goble_ui::elements::{AppContext, Element, TurnActivity, TurnStatus};
use goble_ui::theme::Theme;
use goble_ui::ChatView;

fn call(
    id: &str,
    name: &str,
    arguments: &str,
    status: ToolCallStatus,
    result: Option<&str>,
    diff: Option<&str>,
) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status,
        result: result.map(str::to_string),
        diff: diff.map(str::to_string),
        auto_approved_sensitive: false,
    }
}

fn plan_call() -> ToolCall {
    call(
        "plan-1",
        "update_plan",
        r#"{"explanation":"Ship the compact chain","summary":"Collapse the live chain, group the phases and verify the chevrons.","plan":[
            {"step":"Collapse the live chain","status":"completed"},
            {"step":"Group the phases","status":"in_progress"},
            {"step":"Verify the chevrons","status":"pending"}
        ]}"#,
        ToolCallStatus::Running,
        Some("plan recorded"),
        None,
    )
}

fn user() -> ChatMessage {
    ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text(
            "Tighten the tool chain and keep the plan visible while you work.",
        )],
    )
}

/// A live turn whose newest call is the action the header must follow.
fn live_turn(action: &str) -> ChatMessage {
    let read = call(
        "read-1",
        "read_file",
        r#"{"path":"src/chain.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn chain() {}\n"),
        None,
    );
    let command = call(
        "run-1",
        "run_command",
        r#"{"command":"cargo test -p goble-ui chain"}"#,
        if action == "commands" {
            ToolCallStatus::Running
        } else {
            ToolCallStatus::Finished
        },
        Some("test result: ok\n"),
        None,
    );
    let edit = call(
        "edit-1",
        "edit_file",
        r#"{"path":"src/chain.rs"}"#,
        if action == "editing" {
            ToolCallStatus::Running
        } else {
            ToolCallStatus::Finished
        },
        Some("edited"),
        Some("--- a/src/chain.rs\n+++ b/src/chain.rs\n@@ -1 +1,2 @@\n fn chain() {}\n+fn phase() {}\n"),
    );
    let started = (chrono::Utc::now() - chrono::Duration::seconds(12)).to_rfc3339();
    let mut calls = vec![plan_call(), read, command, edit];
    if action == "exploring" {
        calls[1].status = ToolCallStatus::Running;
        calls[2].status = ToolCallStatus::Finished;
        calls[3].status = ToolCallStatus::Finished;
    }
    ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text(
            "I'll tighten the chain while the tests run.",
        )],
    )
    .with_tool_calls(calls)
    .with_work_run("Explored, ran and edited.", Some(started), None)
}

/// The visible calls of a settled run, in the same order the renderer sees
/// them after dropping the plan call.
fn settled_visible() -> Vec<ToolCall> {
    vec![
        call(
            "read-a",
            "read_file",
            r#"{"path":"src/chain.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn chain() {}\n"),
            None,
        ),
        call(
            "read-b",
            "read_file",
            r#"{"path":"src/phases.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn phases() {}\n"),
            None,
        ),
        call(
            "run-a",
            "run_command",
            r#"{"command":"cargo test -p goble-ui chain"}"#,
            ToolCallStatus::Finished,
            Some("ok\n"),
            None,
        ),
        call(
            "run-b",
            "run_command",
            r#"{"command":"cargo test -p goble-ui phases"}"#,
            ToolCallStatus::Finished,
            Some("ok\n"),
            None,
        ),
        call(
            "edit-a",
            "edit_file",
            r#"{"path":"src/chain.rs"}"#,
            ToolCallStatus::Finished,
            Some("edited"),
            Some("--- a/src/chain.rs\n+++ b/src/chain.rs\n@@ -1 +1,2 @@\n fn chain() {}\n+fn phase() {}\n"),
        ),
    ]
}

fn settled_turn() -> ChatMessage {
    let mut calls = vec![plan_call()];
    calls[0].status = ToolCallStatus::Finished;
    calls.extend(settled_visible());
    ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text(
            "The chain is compact and the phases read clearly.",
        )],
    )
    .with_tool_calls(calls)
    .with_work_run(
        "Explored 2 files, ran 2 commands and edited 1 file.",
        Some("2026-01-01T00:00:00Z".to_string()),
        Some("2026-01-01T00:04:01Z".to_string()),
    )
}

fn completed_answer() -> ChatMessage {
    ChatMessage::from_markdown(
        ChatRole::Assistant,
        "The live header follows the action, the phases group the calls, and the chevrons sit on the text line.",
    )
}

/// The app-owned fold keys the preview needs. The plan call is not part of the
/// visible run, so the keys are anchored on the visible calls, exactly as the
/// renderer derives them.
fn work_key(visible: &[ToolCall]) -> String {
    format!("work-run:{}", tool_fold_key(&visible[0], 0))
}

fn phase_key(visible: &[ToolCall], start: usize) -> String {
    format!("phase-group:{}", tool_fold_key(&visible[start], start))
}

fn fold(entries: &[(String, ToolDisplayMode)]) -> Rc<RefCell<HashMap<String, ToolDisplayMode>>> {
    Rc::new(RefCell::new(entries.iter().cloned().collect()))
}

fn view(
    messages: Vec<ChatMessage>,
    fold: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    status: TurnStatus,
) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_tool_fold(fold)
        .with_tool_hover(Rc::new(RefCell::new(None)))
        .with_turn_status(status)
        // A still frame has no clock to advance the sweep: freeze it mid-run
        // so the highlight lands on the header's letters instead of off-canvas
        // at phase 0 (where the soft/core windows sit left of the text).
        .with_animations(true)
        .with_spinner_phase(0.38)
        .with_on_open_artifact(|_| {})
        .finish()
}

fn main() -> anyhow::Result<()> {
    let mut out = PathBuf::from("docs/design/previews");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            if let Some(value) = args.next() {
                out = PathBuf::from(value);
            }
        }
    }
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let render = |name: &str, messages: Vec<ChatMessage>, status: TurnStatus, height: f32| {
            let mut scene = view(messages, fold(&[]), status);
            raster::render_element_to_png(
                &assets,
                &app,
                &mut scene,
                920.0,
                height,
                2.0,
                None,
                &out.join(format!("{name}-{label}.png")),
            )
        };

        for action in ["exploring", "commands", "editing"] {
            render(
                &format!("compact-chain-live-{action}"),
                vec![user(), live_turn(action)],
                TurnStatus::busy(TurnActivity::Responding, None, 1),
                520.0,
            )?;
        }

        // GJ/1462: a tight shot of the live header so the glyph sweep is
        // readable on the letters (no band), still at the same mid-run phase.
        let mut closeup = view(
            vec![live_turn("commands")],
            fold(&[]),
            TurnStatus::busy(TurnActivity::Responding, None, 1),
        );
        raster::render_element_to_png(
            &assets,
            &app,
            &mut closeup,
            620.0,
            150.0,
            3.0,
            None,
            &out.join(format!("compact-chain-running-shimmer-{label}.png")),
        )?;

        let visible = settled_visible();
        let phases = fold(&[(work_key(&visible), ToolDisplayMode::Expanded)]);
        let mut scene = view(
            vec![user(), settled_turn(), completed_answer()],
            phases,
            TurnStatus::Idle,
        );
        raster::render_element_to_png(
            &assets,
            &app,
            &mut scene,
            920.0,
            760.0,
            2.0,
            None,
            &out.join(format!("compact-chain-phases-{label}.png")),
        )?;

        let expanded = fold(&[
            (work_key(&visible), ToolDisplayMode::Expanded),
            (phase_key(&visible, 2), ToolDisplayMode::Expanded),
        ]);
        let mut scene = view(
            vec![user(), settled_turn(), completed_answer()],
            expanded,
            TurnStatus::Idle,
        );
        raster::render_element_to_png(
            &assets,
            &app,
            &mut scene,
            920.0,
            760.0,
            2.0,
            None,
            &out.join(format!("compact-chain-expanded-{label}.png")),
        )?;

        // A single phase that read and searched: the combined L2 line, opened.
        let combined_visible = vec![
            call(
                "read-c",
                "read_file",
                r#"{"path":"src/chain.rs"}"#,
                ToolCallStatus::Finished,
                Some("fn chain() {}\n"),
                None,
            ),
            call(
                "grep-c",
                "grep",
                r#"{"pattern":"fn chain"}"#,
                ToolCallStatus::Finished,
                Some("src/chain.rs:1:fn chain() {}\n"),
                None,
            ),
        ];
        let combined_turn = ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Finding the chain and its callers.")],
        )
        .with_tool_calls(combined_visible.clone())
        .with_work_run(
            "Explored 1 file and searched 1 pattern.",
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:22Z".to_string()),
        );
        let combined_fold = fold(&[
            (work_key(&combined_visible), ToolDisplayMode::Expanded),
            (phase_key(&combined_visible, 0), ToolDisplayMode::Expanded),
        ]);
        let mut scene = view(
            vec![user(), combined_turn, completed_answer()],
            combined_fold,
            TurnStatus::Idle,
        );
        raster::render_element_to_png(
            &assets,
            &app,
            &mut scene,
            920.0,
            620.0,
            2.0,
            None,
            &out.join(format!("compact-chain-combined-{label}.png")),
        )?;

        // Closed, expanded and failed rows in one turn so the arrow directions
        // and the error ink are visible together.
        let chevron_turn = ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Checking the disclosure arrows.")],
        )
        .with_tool_calls(vec![
            call(
                "ok-closed",
                "run_command",
                r#"{"command":"git status"}"#,
                ToolCallStatus::Finished,
                Some("clean\n"),
                None,
            ),
            call(
                "ok-open",
                "grep",
                r#"{"pattern":"fn chain"}"#,
                ToolCallStatus::Finished,
                Some("src/chain.rs:1:fn chain() {}\n"),
                None,
            ),
            call(
                "bad",
                "run_command",
                r#"{"command":"cargo test"}"#,
                ToolCallStatus::Error,
                Some("1 failed\n"),
                None,
            ),
        ])
        .with_work_run(
            "Checked the disclosures.",
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:07Z".to_string()),
        );
        let chevron_visible = chevron_turn.tool_calls.clone();
        let chevron_fold = fold(&[
            (work_key(&chevron_visible), ToolDisplayMode::Expanded),
            (phase_key(&chevron_visible, 1), ToolDisplayMode::Expanded),
            (phase_key(&chevron_visible, 2), ToolDisplayMode::Expanded),
            (
                tool_fold_key(&chevron_visible[1], 1),
                ToolDisplayMode::Expanded,
            ),
        ]);
        let mut scene = view(vec![user(), chevron_turn], chevron_fold, TurnStatus::Idle);
        raster::render_element_to_png(
            &assets,
            &app,
            &mut scene,
            920.0,
            520.0,
            2.0,
            None,
            &out.join(format!("compact-chain-chevrons-{label}.png")),
        )?;
    }
    Ok(())
}
