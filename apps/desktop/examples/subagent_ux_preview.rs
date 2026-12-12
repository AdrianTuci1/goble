//! Headless dark/light previews for the subagent UX (IF 1834-1839): the live
//! end-of-chat running summary, the `Started` parent row (running and settled),
//! the robot-marked side tab in the topbar, the Overview status circle
//! (seen/paused/spinner) and the first parent-message card.
//!
//! Usage: cargo run -p goble-app --example subagent_ux_preview --no-default-features
//! Output: docs/design/previews/subagent-*.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use goble_app::state::SideTabKind;
use goble_app::ui::chrome::build_side_tab_chip_preview;
use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{SubAgentRow, SubAgentRowStatus, ToolCall};
use goble_ui::elements::chat_typography;
use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, EdgeInsets, Element, Fill, Flex, HoverChipLayer,
    MainAxisSize, Stack, SubAgentStatusCircle, Text,
};
use goble_ui::geometry::vec2f;
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView, RunningWorkItem, RunningWorkKind};

fn call(id: &str, description: &str) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: "spawn_subagent".to_string(),
        arguments: format!(
            "{{\"subagent_type\":\"reviewer\",\"description\":\"{description}\",\"prompt\":\"audit it\"}}"
        ),
        status: ToolCallStatus::Finished,
        result: Some("the migration is safe".to_string()),
        diff: None,
    }
}

fn record(
    child: &str,
    description: &str,
    status: SubAgentRowStatus,
    elapsed: Duration,
    outcome: Option<&str>,
) -> SubAgentRow {
    SubAgentRow {
        child_id: child.to_string(),
        subagent_type: "reviewer".to_string(),
        description: description.to_string(),
        status,
        activity: if status == SubAgentRowStatus::Running {
            "reading the schema".to_string()
        } else {
            String::new()
        },
        elapsed,
        turns: 2,
        tool_calls: 4,
        tokens: 1234,
        outcome: outcome.map(str::to_string),
        background: true,
    }
}

fn chat(messages: Vec<ChatMessage>, sub_agents: HashMap<String, SubAgentRow>) -> ChatView {
    ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_sub_agents(sub_agents)
        .with_spinner_phase(0.0)
        .with_animations(true)
}

fn started_rows(app: &AppContext) -> Box<dyn Element> {
    let running = call("call-running", "audit the migration");
    let done = call("call-done", "review the schema");
    let messages = vec![
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Delegating the migration audit.")],
        )
        .with_tool_calls(vec![running.clone()]),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("The schema review came back.")],
        )
        .with_tool_calls(vec![done.clone()]),
    ];
    let records = HashMap::from([
        (
            running.id.clone(),
            record(
                "child-running",
                "audit the migration",
                SubAgentRowStatus::Running,
                Duration::from_secs(12),
                None,
            ),
        ),
        (
            done.id.clone(),
            record(
                "child-done",
                "review the schema",
                SubAgentRowStatus::Completed,
                Duration::from_secs(43),
                Some("the migration is safe"),
            ),
        ),
    ]);
    let mut view = chat(messages, records).finish();
    view.layout(
        goble_ui::elements::SizeConstraint::loose(goble_ui::geometry::vec2f(880.0, 360.0)),
        &mut goble_ui::elements::LayoutContext::default(),
        app,
    );
    view
}

fn completed_row(app: &AppContext) -> Box<dyn Element> {
    let done = call("call-done", "audit the migration");
    let messages = vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("The migration audit finished.")],
    )
    .with_tool_calls(vec![done.clone()])];
    let records = HashMap::from([(
        done.id.clone(),
        record(
            "child-done",
            "audit the migration",
            SubAgentRowStatus::Completed,
            Duration::from_secs(43),
            Some("the migration is safe"),
        ),
    )]);
    let mut view = chat(messages, records).finish();
    view.layout(
        goble_ui::elements::SizeConstraint::loose(goble_ui::geometry::vec2f(880.0, 300.0)),
        &mut goble_ui::elements::LayoutContext::default(),
        app,
    );
    view
}

fn parent_message(app: &AppContext) -> Box<dyn Element> {
    let prompt = ChatMessage::from_markdown(
        ChatRole::User,
        "Please review the migration before we ship it.\n\n\
         Focus on `crates/goble-core` and keep the **public API stable**. In order:\n\n\
         1. Run the targeted tests.\n\
         2. Check the schema compatibility notes.\n\
         3. Report the commit SHA and any residual risk.",
    )
    .with_parent_message(true);
    let reply = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("I'll start with the targeted tests.")],
    );
    let mut view = ChatView::new()
        .without_composer()
        .with_messages(vec![prompt, reply])
        .with_spinner_phase(0.0)
        .finish();
    view.layout(
        goble_ui::elements::SizeConstraint::loose(goble_ui::geometry::vec2f(880.0, 520.0)),
        &mut goble_ui::elements::LayoutContext::default(),
        app,
    );
    view
}

fn running_summary(app: &AppContext) -> Box<dyn Element> {
    let messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Run the suite and audit the migration.")],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "The suite is green. Two checks are still working; the summary \
                 under this reply counts them, and its cards open each one.",
            )],
        ),
    ];
    let items = vec![
        RunningWorkItem::new(
            "task-1",
            RunningWorkKind::Task,
            "Run cargo test -p goble-ui",
            "running · 42s",
        )
        .with_elapsed(Duration::from_secs(42)),
        RunningWorkItem::new(
            "child-1",
            RunningWorkKind::SubAgent,
            "audit the migration",
            "reading the schema · 12s",
        )
        .with_elapsed(Duration::from_secs(12)),
    ];
    let open = Rc::new(RefCell::new(true));
    let on_stop: Rc<RefCell<dyn FnMut(RunningWorkKind, String)>> = Rc::new(RefCell::new(|_, _| {}));
    let chat = ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_running_work(items)
        .with_running_work_open(open)
        .with_on_stop_running_work(on_stop)
        .finish();
    let mut element = Stack::new()
        .with_children(vec![chat, HoverChipLayer::new().finish()])
        .finish();
    element.layout(
        goble_ui::elements::SizeConstraint::loose(goble_ui::geometry::vec2f(920.0, 520.0)),
        &mut goble_ui::elements::LayoutContext::default(),
        app,
    );
    element
}

fn robot_tabs(app: &AppContext) -> Box<dyn Element> {
    let strip = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(build_side_tab_chip_preview(
            app,
            SideTabKind::Agent,
            Some("New Side Question"),
            false,
            true,
        ))
        .with_child(build_side_tab_chip_preview(
            app,
            SideTabKind::SubAgent,
            Some("audit the migration"),
            true,
            true,
        ))
        .with_child(build_side_tab_chip_preview(
            app,
            SideTabKind::Files,
            Some("reviewer.rs"),
            false,
            true,
        ))
        .finish();
    Container::new(strip)
        .with_padding(EdgeInsets::new(14.0, 10.0, 14.0, 10.0))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .finish()
}

fn overview_status(app: &AppContext) -> Box<dyn Element> {
    let heading = Text::new("Subagents")
        .with_theme_color(ColorToken::Muted, app)
        .with_font_size(chat_typography::SMALL_SIZE)
        .with_line_height(chat_typography::PILL_LH)
        .finish();
    let row = |status: SubAgentRowStatus, label: &str, phase: f32| -> Box<dyn Element> {
        Container::new(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(10.0)
                .with_child(SubAgentStatusCircle::new(status).with_phase(phase).finish())
                .with_child(
                    Text::new(label)
                        .with_theme_color(ColorToken::Text, app)
                        .with_font_size(13.0)
                        .with_line_height(chat_typography::ROW_LH)
                        .finish(),
                )
                .finish(),
        )
        .with_padding(EdgeInsets::new(12.0, 7.0, 12.0, 7.0))
        .finish()
    };
    let list = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0)
        .with_child(heading)
        .with_child(row(SubAgentRowStatus::Running, "audit the migration", 0.0))
        .with_child(row(SubAgentRowStatus::Completed, "review the schema", 0.0))
        .with_child(row(
            SubAgentRowStatus::Cancelled,
            "check the flaky suite",
            0.0,
        ))
        .finish();
    Container::new(list)
        .with_padding(EdgeInsets::new(16.0, 14.0, 16.0, 14.0))
        .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
        .finish()
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (name, width, height, mut element) in [
            ("subagent-started-rows", 920.0, 420.0, started_rows(&app)),
            ("subagent-result-row", 920.0, 320.0, completed_row(&app)),
            (
                "subagent-parent-message",
                920.0,
                560.0,
                parent_message(&app),
            ),
            (
                "subagent-running-summary",
                960.0,
                560.0,
                running_summary(&app),
            ),
            ("subagent-robot-tab", 760.0, 110.0, robot_tabs(&app)),
            (
                "subagent-overview-status",
                560.0,
                260.0,
                overview_status(&app),
            ),
        ] {
            app.set_window_size(vec2f(width, height));
            let path = out_dir.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut element,
                width,
                height,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
