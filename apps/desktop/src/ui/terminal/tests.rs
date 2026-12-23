//! The terminal command block shared by the chat transcript and the removed
//! main-work-area terminal pane's session model. The interactive terminal now
//! lives only in the side panel, but a command the agent (or the user's `!`
//! line) ran in a conversation still renders as this block in the transcript.

use std::cell::RefCell;
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::{
    terminal_block, AppContext, ChatFragment, ChatMessageBubble, ChatRole, Element,
    TerminalBlockPlumbing, TerminalData, TerminalFilter, TerminalStatus, ToolCall,
};
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::test_util::render_element;
use goble_ui::{ColorU, theme::FontFamily};

use super::blocks::block_status;
use super::*;
use crate::emulator::{Emulator, VisibleBlock};
use crate::terminal::TerminalSession;

fn text_runs(commands: &[RenderCommand]) -> Vec<(String, ColorU, FontFamily, f32)> {
    commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText {
                text,
                color,
                font_family,
                font_size,
                ..
            } => Some((text.clone(), *color, *font_family, *font_size)),
            _ => None,
        })
        .collect()
}

fn paint(element: Box<dyn Element>, app: &AppContext) -> Vec<RenderCommand> {
    let mut element = element;
    render_element(&mut element, vec2f(600.0, 200.0), app)
}

fn status_marks(commands: &[RenderCommand]) -> (Option<ColorU>, bool) {
    let mut pole = None;
    let mut wash = false;
    for command in commands {
        if let RenderCommand::FillRect { rect, color, .. } = command {
            if (rect.width() - 3.0).abs() < 0.01 {
                pole = Some(*color);
            } else if rect.width() > 500.0 && rect.height() > 20.0 {
                wash = true;
            }
        }
    }
    (pole, wash)
}

/// Q8: a command the user ran as a terminal block and an agent tool command
/// both stay in the transcript. The user/`!` block renders identically through
/// the shared terminal block element; an agent tool call remains a tool row
/// with its own expanded output.
#[test]
fn a_command_block_renders_identically_in_the_transcript_and_the_pane() {
    let app = AppContext::default();

    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"echo hi\r\nhi\r\n");
    let session = TerminalSession::with_emulator(emulator);
    let block_data = executed_command_block(&session).expect("the session has its block");
    let block_runs = text_runs(&paint(
        terminal_block(&block_data, TerminalFilter::default(), None, None),
        &app,
    ));
    assert!(
        !block_runs.is_empty(),
        "the command block draws the session's output"
    );

    let transcript = ChatMessageBubble::new(
        ChatRole::Tool,
        vec![ChatFragment::terminal(block_data.clone())],
    );
    let transcript_runs = text_runs(&paint(Box::new(transcript), &app));
    assert_eq!(
        transcript_runs, block_runs,
        "the same block renders in the transcript"
    );

    // An agent's command is its tool row, not the shared user block.
    let call = ToolCall {
        id: "call-1".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"echo hi"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("hi".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let fold = Rc::new(RefCell::new(std::collections::HashMap::from([(
        goble_ui::tool_fold_key(&call, 0),
        goble_ui::ToolDisplayMode::Expanded,
    )])));
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call])
        .with_tool_fold(fold);
    let bubble_runs = text_runs(&paint(Box::new(bubble), &app));
    assert!(
        bubble_runs
            .iter()
            .any(|(text, _, _, _)| text.contains("echo hi")),
        "the agent tool row names the command, got {bubble_runs:?}"
    );
    assert!(
        bubble_runs.iter().any(|(text, _, _, _)| text == "hi"),
        "the agent tool row draws its output, got {bubble_runs:?}"
    );
    let row = bubble_runs
        .iter()
        .find(|(text, _, _, _)| text.starts_with("Printed hi"))
        .expect("the tool row is drawn");
    assert_eq!(row.3, 14.0, "the tool row is the body's 14 px tier");
    assert_eq!(row.2, FontFamily::System, "the row is prose");
    let body = bubble_runs
        .iter()
        .find(|(text, _, _, _)| text == "hi")
        .expect("the body is drawn");
    assert_eq!(body.3, 11.0, "the body is DSH's 11 px code tier");
    assert_eq!(body.2, FontFamily::Mono, "the body stays mono");
}

#[test]
fn a_command_block_is_drawn_from_its_lifecycle_not_a_guess() {
    use goble_terminal::{BlockId, BlockOwner, BlockState};
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let block = |command: &str, state: BlockState, exit_code: Option<i32>| VisibleBlock {
        id: BlockId(1),
        owner: BlockOwner::Agent {
            conversation_id: "c1".to_string(),
            call_id: "call-1".to_string(),
        },
        command: command.to_string(),
        output: String::new(),
        state,
        exit_code,
        pwd: None,
        git_branch: None,
        duration: None,
        started_at: None,
        prompt: None,
        card: None,
    };

    let running = block("sleep 30", BlockState::Executing, None);
    let background = block("tail -f log", BlockState::Background, None);
    let done = block("ls", BlockState::DoneWithExecution, Some(0));
    let failed = block("boom", BlockState::DoneWithExecution, Some(2));
    assert_eq!(block_status(&running), TerminalStatus::Running);
    assert_eq!(block_status(&background), TerminalStatus::Running);
    assert_eq!(block_status(&done), TerminalStatus::Success);
    assert_eq!(block_status(&failed), TerminalStatus::Error);

    let marks_of = |block: &VisibleBlock| {
        let data =
            TerminalData::for_command(block.command.clone(), &block.output, block_status(block));
        status_marks(&paint(
            terminal_block(&data, TerminalFilter::default(), None, None),
            &app,
        ))
    };
    for (block, what) in [
        (&running, "a still-running block"),
        (&background, "a promoted-to-background block"),
    ] {
        assert_eq!(
            marks_of(block).0,
            Some(app.theme.color(ColorToken::Accent)),
            "{what} stands an accent pole, not a success"
        );
        assert!(!marks_of(block).1, "{what} is not washed as a failure");
    }
    assert_eq!(
        marks_of(&done).0,
        None,
        "a finished zero-exit block draws no pole"
    );
    assert!(!marks_of(&done).1, "and no failure wash");
    assert_eq!(
        marks_of(&failed).0,
        Some(app.theme.color(ColorToken::Error)),
        "a finished non-zero-exit block stands the error pole"
    );
    assert!(
        marks_of(&failed).1,
        "and washes the block in the error colour"
    );
}

#[test]
fn the_executed_command_block_reads_the_blocks_status() {
    use goble_terminal::hooks::{encode_hook, CommandFinishedValue, PreexecValue};
    use goble_terminal::HookEvent;

    let session = |command: &str, exit: Option<i32>| {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
        emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
            command: Some(command.to_string()),
        })));
        emulator.feed(format!("{command}\r\noutput\r\n").as_bytes());
        if let Some(exit_code) = exit {
            emulator.feed(&encode_hook(&HookEvent::CommandFinished(
                CommandFinishedValue {
                    exit_code,
                    ..Default::default()
                },
            )));
        }
        TerminalSession::with_emulator(emulator)
    };

    let running = executed_command_block(&session("sleep 30", None))
        .expect("a running command still draws its block");
    assert_eq!(running.status, Some(TerminalStatus::Running));

    let failed = executed_command_block(&session("boom", Some(2)))
        .expect("a failed command draws its block");
    assert_eq!(failed.status, Some(TerminalStatus::Error));
}

#[test]
fn the_executed_command_block_reports_when_its_command_started() {
    use goble_terminal::hooks::{encode_hook, PreexecValue};
    use goble_terminal::HookEvent;

    let before = std::time::SystemTime::now();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some("echo hi".to_string()),
    })));
    emulator.feed(b"echo hi\r\nhi\r\n");
    let session = TerminalSession::with_emulator(emulator);

    let (_, started) = executed_command_block_at(&session).expect("a run command draws its block");
    let started = started.expect("a run command carries its start time");
    assert!(
        started >= before,
        "the start time is when the command ran, not the block's creation"
    );
}

fn test_pane_view(terminal: Rc<RefCell<TerminalRegistry>>, pane_id: u64) -> TerminalView {
    TerminalView::new(
        terminal,
        pane_id,
        "/tmp".to_string(),
        true,
        BlockView::Terminal,
        false,
        None,
        Rc::new(RefCell::new(|_: u64| {})),
        Rc::new(RefCell::new(|_: u64, _: bool| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: String| {})),
    )
    .with_block_plumbing(TerminalBlockPlumbing::new(
        Rc::new(RefCell::new(std::collections::HashMap::new())),
        None,
        None,
    ))
}

/// Q6: a terminal frame whose blocks did not change rebuilds no derived
/// `TerminalData` and clones no output text or output rows, while a changed
/// block updates on the very next frame.
#[test]
fn terminal_render_reuses_sections_until_a_block_revision_changes() {
    use goble_terminal::hooks::{encode_hook, BootstrappedValue, PreexecValue};
    use goble_terminal::HookEvent;

    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Bootstrapped(
        BootstrappedValue::default(),
    )));
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some("echo hi".to_string()),
    })));
    emulator.feed(b"echo hi\r\nhi\r\n");
    // Finish the command before rendering: its duration label then stays
    // constant across the two unchanged frames, so "no change" really means
    // the derived section and every drawn run are identical.
    emulator.feed(&encode_hook(
        &HookEvent::CommandFinished(Default::default()),
    ));
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    terminal
        .borrow_mut()
        .sessions
        .insert(1, TerminalSession::with_emulator(emulator));

    let render = |terminal: &Rc<RefCell<TerminalRegistry>>| {
        let mut element: Box<dyn Element> = Box::new(test_pane_view(Rc::clone(terminal), 1));
        render_element(&mut element, vec2f(800.0, 600.0), &app)
    };

    let first = render(&terminal);
    let first_texts = text_runs(&first);
    let first_stats = terminal.borrow().pane_section_cache_stats(1);
    let first_materialization = terminal.borrow().pane_block_materialization_stats(1);
    assert!(
        first_stats.builds >= 1,
        "the first frame builds the command section"
    );
    assert!(
        first_materialization.output_lines_clones >= 1,
        "the first frame reads the changed block's cells"
    );
    assert!(
        first_texts.iter().any(|(text, _, _, _)| text == "hi"),
        "the first frame draws the block's output: {first_texts:?}"
    );

    let second = render(&terminal);
    let second_texts = text_runs(&second);
    let second_stats = terminal.borrow().pane_section_cache_stats(1);
    let second_materialization = terminal.borrow().pane_block_materialization_stats(1);
    assert_eq!(
        second_stats.builds, first_stats.builds,
        "an unchanged frame rebuilds no TerminalData"
    );
    assert!(
        second_stats.reuses > first_stats.reuses,
        "the unchanged frame reuses the memoized sections"
    );
    assert_eq!(
        second_materialization.output_text_clones, first_materialization.output_text_clones,
        "an unchanged frame clones no block output text"
    );
    assert_eq!(
        second_materialization.output_lines_clones, first_materialization.output_lines_clones,
        "an unchanged frame clones no block output rows"
    );
    assert!(
        second_materialization.revision_reads > first_materialization.revision_reads,
        "the unchanged frame still checks the lightweight block revisions"
    );
    assert_eq!(
        first_texts, second_texts,
        "the cached frame draws the same runs"
    );

    // Starting the next command and writing output bumps its block's revision
    // and is drawn at once.
    {
        let mut registry = terminal.borrow_mut();
        let session = registry.sessions.get_mut(&1).expect("the pane's session");
        session.feed_hook(HookEvent::Preexec(PreexecValue {
            command: Some("echo more".to_string()),
        }));
        session.feed_output_for_test(b"echo more\r\nmore\r\n");
    }
    let third = render(&terminal);
    let third_texts = text_runs(&third);
    let third_stats = terminal.borrow().pane_section_cache_stats(1);
    let third_materialization = terminal.borrow().pane_block_materialization_stats(1);
    assert!(
        third_stats.builds > second_stats.builds,
        "the changed block rebuilds its section immediately"
    );
    assert!(
        third_materialization.output_lines_clones > second_materialization.output_lines_clones,
        "only the changed block's cells are read again"
    );
    assert_eq!(
        third_materialization.output_text_clones, second_materialization.output_text_clones,
        "the styled block path still never materializes plain output text"
    );
    assert!(
        third_texts
            .iter()
            .any(|(text, _, _, _)| text.contains("more")),
        "the changed output is drawn on the very next frame: {third_texts:?}"
    );
}
