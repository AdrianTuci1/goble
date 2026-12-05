//! Headless preview of the live tool run and the plan artifact card.
//!
//! Renders the real transcript tree in dark and light:
//!
//! * `plan-live-{dark,light}.png` — a running turn: the plan card plus the
//!   expanded, live "Working for …" chain, every tool row visible and the
//!   Working tail last.
//! * `plan-complete-{dark,light}.png` — the same turn completed: the tool run
//!   compressed to one "Worked for …" row, the final answer after it, and the
//!   plan card still visible outside the run.
//!
//! Usage: `cargo run -p goble-app --example plan_artifact_preview`
//! Output: `docs/design/previews/plan-*-{dark,light}.png`.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{ChatFragment, ChatMessage, ChatRole, ToolCall};
use goble_ui::elements::{
    AppContext, Element, TurnActivity, TurnStatus,
};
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
    }
}

fn plan_call(id: &str, steps: &str, status: ToolCallStatus) -> ToolCall {
    call(
        id,
        "update_plan",
        &format!(
            r#"{{"explanation":"Ship the plan artifact","plan":[{steps}]}}"#
        ),
        status,
        Some("plan recorded"),
        None,
    )
}

fn user_message() -> ChatMessage {
    ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text(
            "Build the plan artifact and keep the live run visible while you work.",
        )],
    )
}

fn running_messages() -> Vec<ChatMessage> {
    let plan = plan_call(
        "plan-1",
        r#"{"step":"Record the plan as an artifact","status":"completed"},
           {"step":"Render the live plan card","status":"in_progress"},
           {"step":"Add the regression tests","status":"pending"}"#,
        ToolCallStatus::Running,
    );
    let read = call(
        "read-1",
        "read_file",
        r#"{"path":"src/plan.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn parse_plan() {}\n"),
        None,
    );
    let run = call(
        "run-1",
        "run_command",
        r#"{"command":"cargo test -p goble-ui plan"}"#,
        ToolCallStatus::Running,
        None,
        None,
    );
    let started = chrono::Utc::now().to_rfc3339();
    let turn = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text(
            "I'll record the plan first, then render it while the tests run.",
        )],
    )
    .with_tool_calls(vec![plan, read, run])
    .with_work_run("Read 1 file and ran 1 command.", Some(started), None);
    vec![user_message(), turn]
}

fn completed_messages() -> Vec<ChatMessage> {
    let diff = "--- a/src/plan.rs\n+++ b/src/plan.rs\n@@ -1,2 +1,3 @@\n fn parse_plan() {}\n+fn render_plan() {}\n";
    let plan = plan_call(
        "plan-2",
        r#"{"step":"Record the plan as an artifact","status":"completed"},
           {"step":"Render the live plan card","status":"completed"},
           {"step":"Add the regression tests","status":"completed"}"#,
        ToolCallStatus::Finished,
    );
    let read = call(
        "read-2",
        "read_file",
        r#"{"path":"src/plan.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn parse_plan() {}\n"),
        None,
    );
    let edit = call(
        "edit-2",
        "edit_file",
        r#"{"path":"src/plan.rs"}"#,
        ToolCallStatus::Finished,
        Some("edited"),
        Some(diff),
    );
    let turn = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text(
            "The plan is recorded, rendered and covered by tests.",
        )],
    )
    .with_tool_calls(vec![plan, read, edit])
    .with_work_run(
        "Read 1 file and edited 1 file.",
        Some("2026-01-01T00:00:00Z".to_string()),
        Some("2026-01-01T00:00:38Z".to_string()),
    );
    let answer = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "The plan artifact is in the Artifacts list and its card stays in the conversation after the run collapses.",
    );
    vec![user_message(), turn, answer]
}

/// The reference plan content: a title plus a wrapped paragraph, so the
/// preview shows the description starting on the title's own left edge.
fn alignment_messages() -> Vec<ChatMessage> {
    let plan = call(
        "plan-target",
        "update_plan",
        r#"{"title":"Fsd V15 V2 Blueprint","description":"Complete English technical blueprint for FSD-v15 Architecture (Driving Policy V2 Dual-System VLA + Reality View V2 SANA-Sprint Self-Forcing), +32.5% more distant drone cam pose (-14.5m, 9.0m, -17 deg, 84 deg FOV), Modal Volume synchronization, and RunPod cost estimates.","plan":[{"step":"Draft the blueprint","status":"completed"}]}"#,
        ToolCallStatus::Finished,
        Some("plan recorded"),
        None,
    );
    let answer = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "The blueprint is recorded as an artifact.",
    );
    let turn = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("The plan is ready.")],
    )
    .with_tool_calls(vec![plan]);
    vec![turn, answer]
}

fn main() -> anyhow::Result<()> {
    let mut out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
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
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let render = |name: &str,
                      messages: Vec<ChatMessage>,
                      status: TurnStatus,
                      height: f32|
         -> anyhow::Result<()> {
            let mut view = ChatView::new()
                .without_composer()
                .with_messages(messages)
                .with_tool_fold(Rc::new(RefCell::new(HashMap::new())))
                .with_tool_hover(Rc::new(RefCell::new(None)))
                .with_turn_status(status)
                .with_on_open_artifact(|_| {})
                .finish();
            let path = out.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut view,
                920.0,
                height,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
            Ok(())
        };
        render(
            "plan-live",
            running_messages(),
            TurnStatus::busy(TurnActivity::Responding, None, 2),
            820.0,
        )?;
        render(
            "plan-complete",
            completed_messages(),
            TurnStatus::Idle,
            860.0,
        )?;
        render(
            "plan-card-alignment",
            alignment_messages(),
            TurnStatus::Idle,
            380.0,
        )?;
    }
    Ok(())
}
