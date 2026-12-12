//! Headless previews of the transcript's closing running-work summary and the
//! popover a click opens above it: one row per running task/subagent with its
//! status mark, title, elapsed reading and open affordance; the task/subagent
//! group headings; the paused/seen marks; the internally scrolling long list;
//! and the settled, empty state after the last item finishes. Dark and light.
//!
//! Usage: cargo run -p goble-app --example running_summary_preview --no-default-features
//! Output: /tmp/goble-work/out/running-work-*-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use goble_core::llm::TokenUsage;
use goble_ui::elements::{AppContext, Element, HoverChipLayer, Stack};
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;
use goble_ui::{
    ChatFragment, ChatMessage, ChatRole, ChatView, RunningWorkItem, RunningWorkKind,
    RunningWorkStatus,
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
                 migration. The summary under this reply counts them; click it to \
                 open each one in the side panel.",
            )],
        ),
    ]
}

fn item(
    id: &str,
    kind: RunningWorkKind,
    name: &str,
    status: &str,
    mark: RunningWorkStatus,
    seconds: u64,
) -> RunningWorkItem {
    RunningWorkItem::new(id, kind, name, status)
        .with_mark(mark)
        .with_elapsed(Duration::from_secs(seconds))
}

fn task(id: &str, name: &str, seconds: u64) -> RunningWorkItem {
    item(
        id,
        RunningWorkKind::Task,
        name,
        "running",
        RunningWorkStatus::Running,
        seconds,
    )
}

fn subagent(id: &str, name: &str, status: &str, seconds: u64) -> RunningWorkItem {
    item(
        id,
        RunningWorkKind::SubAgent,
        name,
        status,
        RunningWorkStatus::Running,
        seconds,
    )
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
            42 + index as u64,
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
                "reading the schema"
            } else {
                "Waiting for response…"
            },
            12 + index as u64,
        ));
    }
    items
}

/// The mixed list: both groups, one paused task and one seen subagent, so the
/// preview shows every status mark beside the live spinners.
fn paused_and_seen() -> Vec<RunningWorkItem> {
    vec![
        item(
            "task-paused",
            RunningWorkKind::Task,
            "Run cargo test -p goble-core",
            "paused",
            RunningWorkStatus::Paused,
            3 * 60 + 21,
        ),
        task("task-running", "Run cargo test -p goble-ui", 42),
        item(
            "agent-seen",
            RunningWorkKind::SubAgent,
            "review the schema",
            "seen",
            RunningWorkStatus::Seen,
            2 * 60 + 8,
        ),
        subagent(
            "agent-running",
            "audit the migration",
            "reading the schema",
            12,
        ),
    ]
}

fn view(items: Vec<RunningWorkItem>, open: bool) -> Box<dyn Element> {
    let open = Rc::new(RefCell::new(open));
    let on_open: Rc<RefCell<dyn FnMut(RunningWorkKind, String)>> = Rc::new(RefCell::new(|_, _| {}));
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
        .with_on_open_running_work(on_open)
        .finish()
}

fn popover(items: Vec<RunningWorkItem>) -> Box<dyn Element> {
    Stack::new()
        .with_children(vec![view(items, true), HoverChipLayer::new().finish()])
        .finish()
}

/// The pointer position over `title`'s popover row, so a hover preview paints
/// the row's one-pixel border rather than the resting state.
fn row_cursor(
    element: &mut Box<dyn Element>,
    app: &AppContext,
    canvas: goble_ui::geometry::Vector2F,
    title: &str,
) -> goble_ui::geometry::Vector2F {
    let commands = raster::render_commands(element, canvas, app);
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == title => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the popover draws the row {title:?}"));
    origin + vec2f(24.0, 5.0)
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

        // The closed summary line: the count grammar across every form.
        for (form, tasks, subagents) in [
            ("1-task", 1, 0),
            ("2-tasks", 2, 0),
            ("1-subagent", 0, 1),
            ("2-subagents", 0, 2),
            ("1-task-1-subagent", 1, 1),
            ("2-tasks-3-subagents", 2, 3),
        ] {
            app.set_window_size(vec2f(920.0, 400.0));
            let mut element = view(items(tasks, subagents), false);
            let path = dir.join(format!("running-summary-{form}-{label}.png"));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut element,
                920.0,
                400.0,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }

        // The click-open popover, dark and light, with one task, one subagent,
        // several of each, both groups, and the paused/seen marks. The window
        // publishes its size so the panel clamps to the real frame.
        for (form, list) in [
            ("1-task", items(1, 0)),
            ("several-tasks", items(4, 0)),
            ("1-subagent", items(0, 1)),
            ("several-subagents", items(0, 4)),
            ("mixed", items(2, 3)),
            ("paused-seen", paused_and_seen()),
        ] {
            app.set_window_size(vec2f(920.0, 620.0));
            let mut element = popover(list);
            let path = dir.join(format!("running-work-popover-{form}-{label}.png"));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut element,
                920.0,
                620.0,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }

        // The popover hover: one row and many rows, so the bordered row and
        // its no-fill band are visible dark and light.
        for (form, list, title) in [
            ("1", items(1, 0), "Run cargo test -p goble-ui"),
            ("many", items(3, 3), "Run cargo test -p goble-app"),
        ] {
            app.set_window_size(vec2f(920.0, 620.0));
            let mut element = popover(list);
            let cursor = row_cursor(&mut element, &app, vec2f(920.0, 620.0), title);
            let path = dir.join(format!("running-work-popover-hover-{form}-{label}.png"));
            raster::render_element_to_png_at(
                &assets,
                &app,
                &mut element,
                920.0,
                620.0,
                2.0,
                cursor,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }

        // A long list: the panel stops at its window cap and the body scrolls.
        app.set_window_size(vec2f(920.0, 560.0));
        let mut element = popover(items(6, 6));
        let path = dir.join(format!("running-work-popover-scroll-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut element, 920.0, 560.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        // The settled state: every item finished while the popover was up, so
        // the summary states it and the panel states the empty list.
        app.set_window_size(vec2f(920.0, 520.0));
        let mut element = popover(Vec::new());
        let path = dir.join(format!("running-work-popover-empty-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut element, 920.0, 520.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        // Keep the IF preview's open-summary shot in step with the new panel.
        app.set_window_size(vec2f(960.0, 560.0));
        let mut element = popover(items(2, 3));
        let path = dir.join(format!("running-summary-popover-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut element, 960.0, 560.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
