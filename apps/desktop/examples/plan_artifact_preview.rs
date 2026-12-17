//! Headless preview of the plan card inside the live tool chain.
//!
//! Every image is the real transcript tree drawn from the harness-shaped
//! `update_plan` call, not a mock checklist:
//!
//! * `plan-{2,3,4}of4-{collapsed,expanded}-{dark,light}.png` — a running turn
//!   whose plan has advanced to 2/4, 3/4 and 4/4. The collapsed header states
//!   `Working for 9m › || N/4 steps`; opening it draws only the step rows, the
//!   active step carrying the two-bar progress mark.
//! * `plan-4of4-expanded-narrow-{dark,light}.png` — the same card in a narrow
//!   chat, proving it shrinks to the pane instead of forcing a full-width
//!   block.
//! * `plan-complete-4of4-expanded-{dark,light}.png` — the settled turn: the
//!   run header states `Worked for 9m › ✓ 4/4 steps` in the muted grey ink, and
//!   the grey-check step rows stay under it.
//!
//! Usage: `cargo run -p goble-app --example plan_artifact_preview`
//! Output: `docs/design/previews/plan-*.png`.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{
    ChatFragment, ChatMessage, ChatRole, ToolCall, ToolDisplayMode,
};
use goble_ui::elements::{AppContext, Element, TurnActivity, TurnStatus};
use goble_ui::theme::Theme;
use goble_ui::ChatView;

/// One `update_plan` call in the harness's whole-list shape. The title and
/// description are deliberately present: the preview proves the card no longer
/// repeats them above the steps.
fn plan_call(id: &str, done: usize, total: usize, running: bool) -> ToolCall {
    let steps: Vec<String> = (0..total)
        .map(|index| {
            let status = if index < done {
                "completed"
            } else if index == done && running {
                "in_progress"
            } else {
                "pending"
            };
            format!(
                r#"{{"step":"Step {} of the plan: {}","status":"{status}"}}"#,
                index + 1,
                match index {
                    0 => "record the checklist",
                    1 => "render the live card",
                    2 => "verify collapsed and expanded layouts",
                    _ => "keep the settled progress readable",
                }
            )
        })
        .collect();
    ToolCall {
        id: id.to_string(),
        name: "update_plan".to_string(),
        arguments: format!(
            r#"{{"explanation":"Ship the plan card","summary":"This description must stay out of the card body.","plan":[{}]}}"#,
            steps.join(",")
        ),
        status: if running {
            ToolCallStatus::Running
        } else {
            ToolCallStatus::Finished
        },
        result: Some("plan recorded".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    }
}

fn user_message() -> ChatMessage {
    ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text(
            "Record the plan and keep its progress on the work header while you run it.",
        )],
    )
}

fn running_plan_message(id: &str, done: usize, total: usize) -> ChatMessage {
    let started = (chrono::Utc::now() - chrono::Duration::minutes(9)).to_rfc3339();
    ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan_call(id, done, total, true)])
        .with_work_run(String::new(), Some(started), None)
}

fn complete_plan_message(id: &str, done: usize, total: usize) -> ChatMessage {
    ChatMessage::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan_call(id, done, total, false)])
        .with_work_run(
            String::new(),
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:09:00Z".to_string()),
        )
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
                      message: ChatMessage,
                      status: TurnStatus,
                      width: f32,
                      height: f32,
                      open: bool,
                      run_key: &str|
         -> anyhow::Result<()> {
            let fold = if open {
                HashMap::from([(run_key.to_string(), ToolDisplayMode::Expanded)])
            } else {
                HashMap::new()
            };
            let mut view = ChatView::new()
                .without_composer()
                .with_messages(vec![user_message(), message])
                .with_tool_fold(Rc::new(RefCell::new(fold)))
                .with_tool_hover(Rc::new(RefCell::new(None)))
                .with_turn_status(status)
                .with_on_open_artifact(|_| {})
                .finish();
            let path = out.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut view, width, height, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
            Ok(())
        };

        for (done, id) in [(2, "plan-2of4"), (3, "plan-3of4"), (4, "plan-4of4")] {
            let key = format!("work-run:{id}");
            let running = TurnStatus::busy(TurnActivity::Responding, None, 4);
            render(
                &format!("plan-{done}of4-collapsed"),
                running_plan_message(id, done, 4),
                running.clone(),
                920.0,
                680.0,
                false,
                &key,
            )?;
            render(
                &format!("plan-{done}of4-expanded"),
                running_plan_message(id, done, 4),
                running,
                920.0,
                680.0,
                true,
                &key,
            )?;
        }

        // The narrow pane shrinks the card instead of clipping it or drawing a
        // full-width block.
        render(
            "plan-4of4-expanded-narrow",
            running_plan_message("plan-narrow", 4, 4),
            TurnStatus::busy(TurnActivity::Responding, None, 4),
            460.0,
            760.0,
            true,
            "work-run:plan-narrow",
        )?;

        // Completion keeps the same progress on the settled chain header.
        render(
            "plan-complete-4of4-expanded",
            complete_plan_message("plan-complete", 4, 4),
            TurnStatus::Idle,
            920.0,
            680.0,
            true,
            "work-run:plan-complete",
        )?;
    }
    Ok(())
}
