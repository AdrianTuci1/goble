//! Headless previews of the transcript's closing running-work summary: every
//! form of its count line, and the hover popover with one card per task/subagent
//! and its Stop, in the dark and light themes.
//!
//! Usage: cargo run -p goble-app --example running_summary_preview --no-default-features
//! Output: /tmp/goble-work/out/running-summary-*-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_core::llm::TokenUsage;
use goble_ui::elements::{AppContext, Element, HoverChipLayer, Stack};
use goble_ui::theme::Theme;
use goble_ui::{
    ChatFragment, ChatMessage, ChatRole, ChatView, RunningWorkItem, RunningWorkKind,
};

fn messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Run the suite, review the migration, and keep me posted.",
            )],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "The suite is green. Three checks are still working: one task is \
                 running the integration suite and two subagents are auditing the \
                 migration. The summary under this reply counts them; hover it to \
                 see and stop each one.",
            )],
        ),
    ]
}

fn task(id: &str, name: &str, status: &str) -> RunningWorkItem {
    RunningWorkItem::new(id, RunningWorkKind::Task, name, status)
}

fn subagent(id: &str, name: &str, status: &str) -> RunningWorkItem {
    RunningWorkItem::new(id, RunningWorkKind::SubAgent, name, status)
}

fn items(tasks: usize, subagents: usize) -> Vec<RunningWorkItem> {
    let mut items = Vec::new();
    for index in 0..tasks {
        items.push(task(
            &format!("task-{index}"),
            if index == 0 {
                "Run cargo test -p goble-ui"
            } else {
                "Run cargo test -p goble-app"
            },
            "running · 42s",
        ));
    }
    for index in 0..subagents {
        items.push(subagent(
            &format!("agent-{index}"),
            if index == 0 {
                "audit the migration"
            } else if index == 1 {
                "check the flaky suite"
            } else {
                "review the previews"
            },
            if index == 0 {
                "reading the schema · 12s"
            } else {
                "Waiting for response…"
            },
        ));
    }
    items
}

fn view(items: Vec<RunningWorkItem>, open: bool) -> Box<dyn Element> {
    let open = Rc::new(RefCell::new(open));
    let on_stop: Rc<RefCell<dyn FnMut(RunningWorkKind, String)>> =
        Rc::new(RefCell::new(|_, _| {}));
    ChatView::new()
        .without_composer()
        .with_messages(messages())
        .with_usage(TokenUsage {
            input: 12_480,
            cached: Some(9_216),
            output: 834,
        })
        .with_on_fork(|| {})
        .with_running_work(items)
        .with_running_work_open(open)
        .with_on_stop_running_work(on_stop)
        .finish()
}

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from("/tmp/goble-work/out");
    std::fs::create_dir_all(&dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (form, tasks, subagents) in [
            ("1-task", 1, 0),
            ("2-tasks", 2, 0),
            ("1-subagent", 0, 1),
            ("2-subagents", 0, 2),
            ("1-task-1-subagent", 1, 1),
            ("2-tasks-3-subagents", 2, 3),
        ] {
            let mut element = view(items(tasks, subagents), false);
            let path = dir.join(format!("running-summary-{form}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut element, 920.0, 400.0, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());
        }

        // The popover is drawn by the frame's last layer, so the preview mounts
        // that layer over the transcript exactly as the app root does.
        let chat = view(items(2, 3), true);
        let mut element = Stack::new()
            .with_children(vec![chat, HoverChipLayer::new().finish()])
            .finish();
        let path = dir.join(format!("running-summary-popover-{label}.png"));
        raster::render_element_to_png(
            &assets, &app, &mut element, 920.0, 520.0, 2.0, None, &path,
        )?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
