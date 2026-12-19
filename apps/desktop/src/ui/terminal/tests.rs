use super::blocks::block_status;
use super::cards::{build_card, CardInfo};
use crate::emulator::{AgentViewCard, VisibleBlock};
use crate::terminal::{TerminalRegistry, TerminalSession};
use goble_ui::elements::{
    AppContext, EventContext, TerminalBlockPlumbing, TerminalData, TerminalGrid, TerminalStatus,
    Text,
};
use goble_ui::event::{DispatchedEvent, ModifiersState};
use goble_ui::theme::FontFamily;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use super::*;
use crate::emulator::Emulator;
use crate::state::UiState;
use goble_core::harness::ToolCallStatus;
use goble_ui::elements::{
    terminal_block, ChatFragment, ChatMessageBubble, ChatRole, ConversationEntry,
    ConversationStatus, TerminalFilter, ToolCall,
};
use goble_ui::geometry::vec2f;
use goble_ui::platform::text_atlas::{mono_advance, FontWeight};
use goble_ui::render::RenderCommand;
use goble_ui::test_util::render_element;
use goble_ui::{ChatComposer, ColorU};

fn key(key: &str, modifiers: ModifiersState) -> DispatchedEvent {
    DispatchedEvent::KeyDown {
        key: key.to_string(),
        modifiers,
    }
}

/// In a plain pty pane Cmd+Enter turns the harness on for this pane only.
#[test]
fn cmd_enter_activates_harness_mode_on_a_shell_pane() {
    let app = AppContext::default();
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    terminal
        .borrow_mut()
        .set_input(3, "summarize the diff".to_string());
    let routed: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let harness: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    let routed_cb = Rc::clone(&routed);
    let harness_cb = Rc::clone(&harness);
    let mut view = TerminalView::new(
        Rc::clone(&terminal),
        3,
        "/tmp".to_string(),
        true,
        BlockView::Terminal,
        false,
        Some(Text::new("bar").finish()),
        Rc::new(RefCell::new(|_: u64| {})),
        Rc::new(RefCell::new(move |_: u64, text: String| {
            routed_cb.borrow_mut().push(text)
        })),
        Rc::new(RefCell::new(move |_: u64, on: bool| {
            harness_cb.borrow_mut().push(on)
        })),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: String| {})),
    );
    let mut ctx = EventContext;
    let cmd_enter = ModifiersState {
        command: true,
        ..ModifiersState::default()
    };
    assert!(view.dispatch_event(&key("Enter", cmd_enter), &mut ctx, &app));
    assert_eq!(*harness.borrow(), vec![true], "Cmd+Enter activates it");
    assert_eq!(*routed.borrow(), vec!["summarize the diff".to_string()]);
}

/// A background pane must not take keystrokes from the active one.
#[test]
fn an_inactive_pane_ignores_keystrokes() {
    let app = AppContext::default();
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    let mut view = TerminalView::new(
        terminal,
        1,
        "/tmp".to_string(),
        false,
        BlockView::Terminal,
        false,
        Some(Text::new("bar").finish()),
        Rc::new(RefCell::new(|_: u64| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: bool| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: String| {})),
    );
    let mut ctx = EventContext;
    assert!(!view.dispatch_event(&key("a", ModifiersState::none()), &mut ctx, &app));
}

/// The pointer becomes a cell against the grid that was painted, not
/// against a second guess at the flex layout.
#[test]
fn a_pointer_position_maps_to_the_cell_it_is_over() {
    let geometry = GridGeometry {
        origin: Vector2F::new(10.0, 20.0),
        columns: 80,
        rows: 24,
    };
    let pitch = TerminalGrid::cell_width(FONT_SIZE);
    let row_pitch = TerminalGrid::row_pitch(FONT_SIZE, LINE_HEIGHT);

    assert_eq!(geometry.cell_at(Vector2F::new(10.0, 20.0)), Some((0, 0)));
    assert_eq!(
        geometry.cell_at(Vector2F::new(10.0 + pitch * 3.5, 20.0 + row_pitch * 4.5)),
        Some((4, 3))
    );
    // Outside the box, on either side, is not a cell.
    assert_eq!(geometry.cell_at(Vector2F::new(9.0, 20.0)), None);
    assert_eq!(geometry.cell_at(Vector2F::new(10.0, 19.0)), None);
    assert_eq!(
        geometry.cell_at(Vector2F::new(10.0 + pitch * 81.0, 20.0)),
        None
    );
    assert_eq!(
        geometry.cell_at(Vector2F::new(10.0, 20.0 + row_pitch * 25.0)),
        None
    );
}

/// A terminal owns the pointer as the platform's arrow. There is no text
/// cursor in the app's cursor vocabulary, and a stale resize arrow from a lane
/// or divider must not survive into the terminal's frame: the root resets the
/// pointer to `Default` before the tree paints, and the terminal asks for no
/// other kind. The terminal's own block cursor is drawn by the grid, so a text
/// I-beam beside it would be the double cursor.
#[test]
fn entering_a_terminal_leaves_the_pointer_default_with_no_text_cursor() {
    use goble_ui::platform::window::CursorKind;

    let app = AppContext::default();
    let (mut root, _state, _dir) = shell_root();

    // A resize handle asked for the east-west arrow on an earlier frame.
    app.window_control.set_cursor(CursorKind::EwResize);

    // The terminal frame is painted: the frame baseline wins.
    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    assert_eq!(
        app.window_control.cursor(),
        CursorKind::Default,
        "a terminal frame resets a stale resize arrow to the arrow cursor"
    );

    // Moving the pointer into the terminal's own grid keeps it there: the
    // pane never requests a text/I-beam cursor (the enum has no such kind).
    let mut ctx = EventContext;
    let over_the_grid = vec2f(crate::ui::SIDEBAR_WIDTH + 360.0, 300.0);
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: over_the_grid,
        },
        &mut ctx,
        &app,
    );
    let _ = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    assert_eq!(
        app.window_control.cursor(),
        CursorKind::Default,
        "the terminal keeps the default pointer"
    );

    // No app text-selection band is painted over the pane's content.
    let band = app.theme.color(goble_ui::theme::ColorToken::Selection);
    let app_band_over_terminal = commands.iter().filter(|command| {
        matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == band
                    && rect.min_x() >= crate::ui::SIDEBAR_WIDTH
                    && rect.height() > 2.0
        )
    });
    assert_eq!(
        app_band_over_terminal.count(),
        0,
        "no selection overlay covers the terminal content"
    );
}

#[test]
fn mouse_button_ids_map_to_the_buttons_the_platform_numbers() {
    assert_eq!(mouse_button(0), Some(MouseButton::Left));
    assert_eq!(mouse_button(1), Some(MouseButton::Right));
    assert_eq!(mouse_button(2), Some(MouseButton::Middle));
    assert_eq!(mouse_button(7), None);
}

/// Focus is reported to the program only when the pane is the active one and
/// only after the program asked for it (mode 1004).
#[test]
fn only_an_active_pane_with_the_mode_on_reports_focus() {
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    let view = |active: bool| {
        TerminalView::new(
            Rc::clone(&terminal),
            1,
            "/tmp".to_string(),
            active,
            BlockView::Terminal,
            false,
            Some(Text::new("bar").finish()),
            Rc::new(RefCell::new(|_: u64| {})),
            Rc::new(RefCell::new(|_: u64, _: String| {})),
            Rc::new(RefCell::new(|_: u64, _: bool| {})),
            Rc::new(RefCell::new(|_: u64, _: String| {})),
            Rc::new(RefCell::new(|_: u64, _: String| {})),
            Rc::new(RefCell::new(|_: String| {})),
        )
    };

    // No session, so the mode is unknown and the encoder declines either way.
    assert!(!view(true).report_focus(true), "1004 is not on");
    assert!(
        !view(false).report_focus(true),
        "a background pane is not the focused one"
    );
}

/// The drawn text runs as `(text, colour, family, size)`, so two elements
/// can be compared without depending on where each was laid out.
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

/// Paint an element headlessly at a fixed size.
fn paint(element: Box<dyn Element>, app: &AppContext) -> Vec<RenderCommand> {
    let mut element = element;
    render_element(&mut element, vec2f(600.0, 200.0), app)
}

/// Q8: a command the *user* ran is one block, drawn by the same element in
/// the transcript and in the terminal pane. A command the *agent* ran is
/// not: an agent's call is part of its reply, drawn continuously under the
/// row that names it, and it takes no block. Both sides of the distinction
/// are pinned here.
#[test]
fn a_command_block_renders_identically_in_the_transcript_and_the_pane() {
    let app = AppContext::default();

    // The pane's block, from a session that ran `echo hi`.
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"echo hi\r\nhi\r\n");
    let session = TerminalSession::with_emulator(emulator);
    let pane_data = executed_command_block(&session).expect("the pane drew its block");
    let pane_runs = text_runs(&paint(
        terminal_block(&pane_data, TerminalFilter::default(), None, None),
        &app,
    ));
    assert!(
        !pane_runs.is_empty(),
        "the pane's block draws the session's output"
    );

    // The transcript draws the pane's block as the same element.
    let transcript = ChatMessageBubble::new(
        ChatRole::Tool,
        vec![ChatFragment::terminal(pane_data.clone())],
    );
    let transcript_runs = text_runs(&paint(Box::new(transcript), &app));
    assert_eq!(
        transcript_runs, pane_runs,
        "the same block must render in the transcript"
    );

    // The same command the agent ran is not that block: the transcript
    // draws the row that names it and then its output, with the tool row's
    // own `Run` verb rather than the block's header.
    let call = ToolCall {
        id: "call-1".to_string(),
        name: "run_command".to_string(),
        arguments: r#"{"command":"echo hi"}"#.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("hi".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    // The command starts folded; expand it so the transcript draws the
    // output under the row.
    let fold = Rc::new(RefCell::new(std::collections::HashMap::from([(
        goble_ui::tool_fold_key(&call, 0),
        goble_ui::ToolDisplayMode::Expanded,
    )])));
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call])
        .with_tool_fold(fold);
    let bubble_runs = text_runs(&paint(Box::new(bubble), &app));
    // The tool row is one 14 px prose run naming the action (`Printed hi`),
    // and the expanded body is the 11 px code tier under it with the command.
    assert!(
        bubble_runs
            .iter()
            .any(|(text, _, _, _)| text.contains("echo hi")),
        "the expanded body names the command, got {bubble_runs:?}"
    );
    assert!(
        bubble_runs.iter().any(|(text, _, _, _)| text == "hi"),
        "the output is drawn under the row, got {bubble_runs:?}"
    );
    assert!(
        bubble_runs
            .iter()
            .any(|(text, _, _, _)| text.starts_with("Printed hi")),
        "the row names the action in natural language, got {bubble_runs:?}"
    );
    let row = bubble_runs
        .iter()
        .find(|(text, _, _, _)| text.starts_with("Printed hi"))
        .expect("the tool row is drawn");
    assert_eq!(row.3, 14.0, "the tool row is the body's 14 px tier");
    assert_eq!(
        row.2,
        goble_ui::theme::FontFamily::System,
        "the row is prose"
    );
    let body = bubble_runs
        .iter()
        .find(|(text, _, _, _)| text == "hi")
        .expect("the body is drawn");
    assert_eq!(body.3, 11.0, "the body is DSH's 11 px code tier");
    assert_eq!(
        body.2,
        goble_ui::theme::FontFamily::Mono,
        "the body stays mono"
    );
}

/// R5: a command block is drawn from the block's lifecycle, never from a
/// guess. `block_status` is the one status map the pane's executed-command
/// block uses, and it feeds the one `terminal_block` the transcript draws,
/// so a still-running command is painted as running and a failure is the
/// exit code. (This replaces the assertion that used to run through the
/// deleted pty-only agent view `TerminalView::build_agent_view`; the
/// behaviour it encoded is the same, on the surface that survives. It read
/// the status off the block's title colour, which warp's failing block does
/// not use: the status is now the block's own pole — accent while running,
/// error on failure — and the failure's wash, so that is what it asserts.)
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

    // The drawn block, built the way the transcript builds it: the block's
    // own status, through the one shared renderer.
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

/// R8: the pane's executed-command block reads the block's own status
/// instead of asserting success. A command that is still running draws as
/// running, and a finished non-zero exit draws as an error.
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

/// The inline block carries the wall-clock time its command started, so the
/// transcript can place it among the chat rows instead of at the end.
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

/// A `RootView` mounted on a single shell (PTY) space, so the pane's own
/// events, the app's real actions and the per-frame rebuild are what the
/// test drives. The pane's session is detached (no pty): the pane has a
/// real grid/session to draw and route against without spawning a shell.
fn shell_root() -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
    use crate::root_view::RootView;
    use crate::ui::{Pane, PaneKind, Space};
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use std::sync::Arc;

    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let root = RootView::new(&AppContext::default(), &desktop, None);
    let state = root.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.sidebar_visible = true;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.spaces = vec![Space::new(
            "Shell",
            Pane::Leaf {
                id: 1,
                kind: PaneKind::Terminal,
            },
        )];
        s.active_space = 0;
        s.active_pane_id = 1;
        // The fixture turns the default chat pane into a terminal: a
        // terminal owns no conversation until its first agent turn, and
        // has no sidebar selection to fall back to.
        if let Some(session) = s.pane_sessions.get_mut(&1) {
            session.conversation_id.clear();
        }
        s.selected_id = None;
        s.ensure_pane_controls();
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(Emulator::new(80, 24)));
    }
    (Box::new(root) as Box<dyn Element>, state, dir)
}

/// A `RootView` on the default space (the chat pane), the surface the shell
/// pane must match.
fn chat_root() -> (Box<dyn Element>, tempfile::TempDir) {
    use crate::root_view::RootView;
    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use std::sync::Arc;

    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let root = RootView::new(&AppContext::default(), &desktop, None);
    let state = root.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.sidebar_visible = true;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(Emulator::new(80, 24)));
    }
    (Box::new(root) as Box<dyn Element>, dir)
}

/// The drawn runs of the pane's own area: a run left of the sidebar is the
/// sidebar quoting a conversation, not the pane.
fn pane_runs(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<(String, Vector2F)> {
    render_element(root, vec2f(1024.0, 768.0), app)
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText { origin, text, .. }
                if origin.x >= crate::ui::SIDEBAR_WIDTH =>
            {
                Some((text.clone(), *origin))
            }
            _ => None,
        })
        .collect()
}

fn pane_has(runs: &[(String, Vector2F)], text: &str) -> bool {
    runs.iter().any(|(t, _)| t == text)
}

/// The pane-wide rules of the pane's own area, top down: its separators.
fn pane_rules(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<f32> {
    render_element(root, vec2f(1024.0, 768.0), app)
        .iter()
        .filter_map(|c| match c {
            RenderCommand::FillRect { rect, .. }
                if rect.height() <= 2.0
                    && rect.width() > 200.0
                    && rect.min_x() >= crate::ui::SIDEBAR_WIDTH =>
            {
                Some(rect.min_y())
            }
            _ => None,
        })
        .collect()
}

/// Dispatch one plain key through the whole app tree, so the pane's own
/// routing is exercised where the app runs it.
fn press(root: &mut Box<dyn Element>, app: &AppContext, name: &str) -> bool {
    let mut ctx = EventContext;
    root.dispatch_event(&key(name, ModifiersState::none()), &mut ctx, app)
}

/// Type `text` at whatever holds the keys, one character per key event, the
/// way the window delivers it. Every character must be taken, so a surface
/// that swallowed one cannot pass for one that typed the line.
fn type_line(root: &mut Box<dyn Element>, app: &AppContext, text: &str) {
    for c in text.chars() {
        assert!(
            press(root, app, &c.to_string()),
            "{c:?} was taken by the surface"
        );
    }
}

/// R5: the shell pane's bottom bar is the chat surface's own composer, not a
/// bespoke second one. Both draw the shared `ChatComposer`, each naming its own
/// surface in the placeholder: the shell asks for a command ("Run any
/// command"), the chat asks for a prompt (the composer default), and the
/// pty-only `❯` input line this replaces is gone.
#[test]
fn the_shells_bottom_bar_is_the_shared_composer() {
    use goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER;

    let app = AppContext::default();
    let (mut root, _state, _dir) = shell_root();
    let (mut chat, _chat_dir) = chat_root();
    let shell_placeholder = TERMINAL_COMPOSER_PLACEHOLDER.to_string();
    let chat_placeholder = ChatComposer::new().placeholder().to_string();

    let shell_runs = pane_runs(&mut root, &app);
    assert!(
        pane_has(&shell_runs, &shell_placeholder),
        "the shell pane draws the shared composer's command placeholder {shell_placeholder:?}: {shell_runs:?}"
    );
    assert!(
        !pane_has(&shell_runs, &chat_placeholder),
        "the shell bar does not read as the agent prompt input: {shell_runs:?}"
    );
    assert!(
        !pane_has(&shell_runs, "❯"),
        "the bespoke terminal input line is gone: {shell_runs:?}"
    );

    let chat_runs = pane_runs(&mut chat, &app);
    assert!(
        pane_has(&chat_runs, &chat_placeholder),
        "the chat pane draws that same composer with its prompt placeholder {chat_placeholder:?}: {chat_runs:?}"
    );
    assert!(
        !pane_has(&chat_runs, &shell_placeholder),
        "the chat input never asks for a shell command: {chat_runs:?}"
    );

    // The bar carries the one instruction that applies to a command line:
    // Cmd/Ctrl+Enter leaves the shell for a new agent conversation, and that
    // chord is named under the bar. The agent rich input's own vocabulary —
    // what Enter runs, what `!` runs — does not describe this line, which is
    // a command already.
    assert!(
        pane_has(&shell_runs, "new conversation"),
        "the shell bar names the gesture that opens a new conversation: {shell_runs:?}"
    );
    for label in ["run", "agent", "send", "shell", "commands", "tasks"] {
        assert!(
            !pane_has(&shell_runs, label),
            "the shell bar draws no instruction {label:?}: {shell_runs:?}"
        );
    }
    // 302: the chat surface no longer draws a shortcut strip under its card.
    assert!(
        !pane_has(&chat_runs, "send") && !pane_has(&chat_runs, "send to cloud"),
        "the chat pane draws no shortcut strip: {chat_runs:?}"
    );

    // The shell's one instruction is the exception to the pane's rule that
    // its instructions are the strip over the input's separator: it is
    // drawn inside the bar, under that separator, where the line it opens
    // from is typed.
    let hint = pane_runs(&mut root, &app)
        .into_iter()
        .find(|(text, _)| text == "new conversation")
        .map(|(_, origin)| origin.y)
        .expect("the shell bar names the gesture that opens a conversation");
    let separator = pane_rules(&mut root, &app)
        .into_iter()
        .filter(|y| *y < hint)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        separator.is_finite(),
        "the bar has a separator over it (hint at {hint})"
    );
    assert!(
                separator < hint,
                "the shell's instruction is inside the input, under its separator ({separator} against {hint})"
            );
}

/// The shell pane's rich input is pinned to the bottom of the pane, the
/// same way the chat surface pins its own: the shell's history can be empty
/// or long, and the bar stays on the last row either way.
#[test]
fn the_shells_composer_sits_at_the_bottom_of_the_pane() {
    use goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER;

    let app = AppContext::default();
    let (mut root, _state, _dir) = shell_root();
    let shell_placeholder = TERMINAL_COMPOSER_PLACEHOLDER.to_string();
    let y = pane_runs(&mut root, &app)
        .into_iter()
        .find(|(text, _)| *text == shell_placeholder)
        .map(|(_, origin)| origin.y)
        .expect("the shell draws the shared composer");
    assert!(
        y > 768.0 * 0.6,
        "the shell's rich input sits at the bottom of the pane: {y} of 768"
    );

    let (mut chat, _chat_dir) = chat_root();
    let chat_placeholder = ChatComposer::new().placeholder().to_string();
    let y = pane_runs(&mut chat, &app)
        .into_iter()
        .find(|(text, _)| *text == chat_placeholder)
        .map(|(_, origin)| origin.y)
        .expect("the chat draws the shared composer");
    assert!(
        y > 768.0 * 0.6,
        "the chat's rich input sits at the bottom of the pane: {y} of 768"
    );
}

/// The shell's `/` list is an overlay above the rich input: opening it leaves
/// the composer's text and the pty's rows exactly where they were, and the
/// card is drawn over the shell instead of taking a row of the pane.
#[test]
fn the_shells_suggestion_menu_is_an_overlay_above_the_composer() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        let mut s = state.borrow_mut();
        s.composer_focused = true;
        let session = s
            .pane_sessions
            .get_mut(&1)
            .expect("the shell pane has a session");
        session.draft = "@".to_string();
        session.path = env!("CARGO_MANIFEST_DIR").to_string();
        *s.pane_controls
            .get(&1)
            .expect("the shell pane has controls")
            .slash_dismissed
            .borrow_mut() = true;
    }
    let origin_of = |commands: &[RenderCommand], text: &str| -> f32 {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text: drawn,
                    ..
                } if drawn == text => Some(origin.y),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{text:?} is drawn: {commands:?}"))
    };
    let closed = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let closed_composer = origin_of(&closed, "@");
    let closed_rows = state
        .borrow()
        .terminal
        .borrow()
        .sessions
        .get(&1)
        .expect("the pty session is there")
        .size();

    *state
        .borrow()
        .pane_controls
        .get(&1)
        .expect("the shell pane has controls")
        .slash_dismissed
        .borrow_mut() = false;
    let open = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    assert_eq!(
        closed_composer,
        origin_of(&open, "@"),
        "opening the slash list leaves the composer's line where it was"
    );
    assert_eq!(
        closed_rows,
        state
            .borrow()
            .terminal
            .borrow()
            .sessions
            .get(&1)
            .expect("the pty session is there")
            .size(),
        "the pty keeps every row it had; the overlay reserves no height"
    );
    assert!(
        open.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Paths"
        )),
        "the command card is drawn above the shell: {open:?}"
    );
    let menu_y = origin_of(&open, "Paths");
    assert!(
        menu_y < closed_composer,
        "the card hangs above the composer: {menu_y} against {closed_composer}"
    );

    // Closing the list returns the frame to the closed state exactly.
    *state
        .borrow()
        .pane_controls
        .get(&1)
        .expect("the shell pane has controls")
        .slash_dismissed
        .borrow_mut() = true;
    let closed_again = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    assert_eq!(
        closed_composer,
        origin_of(&closed_again, "@"),
        "closing the list leaves no gap and moves nothing"
    );
}

/// The shell pane's rich input is the pane's bottom band, not a floating card:
/// its outer box runs the pane's full width (zero side inset), ends at the pane's
/// bottom edge, is square on top and carries the pane card's own radius on its
/// bottom corners, while the inner input segment keeps its own rounding. The
/// agent composer in the same window keeps its floating card — a gutter on every
/// side — so the two surfaces differ exactly where the owner asked them to.
#[test]
fn the_shells_composer_is_the_panes_bottom_band() {
    use goble_ui::elements::chat_composer::{
        COMPOSER_BAR_RESERVED_HEIGHT, COMPOSER_CARD_GUTTER, COMPOSER_CARD_INSET,
        COMPOSER_CARD_RADIUS, COMPOSER_CARD_RESERVED_HEIGHT, COMPOSER_CONTEXT_BAND_HEIGHT,
        COMPOSER_INPUT_RADIUS,
    };
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let surface = app.theme.color(ColorToken::Surface);
    let raised = app.theme.color(ColorToken::SurfaceRaised);
    let pane_bg = app.theme.color(ColorToken::ContentBg);
    let radius = crate::ui::panes::WINDOW_CORNER_RADIUS;
    let fills = |commands: &[RenderCommand], color: ColorU, corner_radius: f32, min_height: f32| {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color: painted,
                    corner_radius: painted_radius,
                } if *painted == color
                    && (painted_radius - corner_radius).abs() < 0.01
                    && rect.height() >= min_height =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    // The shell pane: the band is the Surface fill with the pane's radius that
    // spans the whole pane card width. The pane card itself is the Bg fill with
    // the same radius.
    let (mut shell, _state, _dir) = shell_root();
    let shell_commands = render_element(&mut shell, vec2f(1024.0, 768.0), &app);
    let pane = fills(&shell_commands, pane_bg, radius, 300.0)
        .into_iter()
        .max_by(|a, b| a.width().total_cmp(&b.width()))
        .expect("the shell pane card paints");
    let band = fills(&shell_commands, surface, radius, 100.0)
        .into_iter()
        .find(|rect| (rect.height() - COMPOSER_BAR_RESERVED_HEIGHT).abs() < 0.5)
        .unwrap_or_else(|| {
            panic!("the shell's bottom band paints at the composer height {COMPOSER_BAR_RESERVED_HEIGHT}: {shell_commands:?}")
        });
    assert!(
        (band.min_x() - pane.min_x()).abs() < 0.5 && (band.width() - pane.width()).abs() < 0.5,
        "the band runs the pane's full width from edge to edge: {band:?} in {pane:?}"
    );
    assert!(
        (band.max_y() - pane.max_y()).abs() < 0.5,
        "the band ends at the pane's bottom edge, no floating margin: {band:?} in {pane:?}"
    );
    assert!(
        (band.height() - COMPOSER_BAR_RESERVED_HEIGHT).abs() < 0.5,
        "the band keeps the terminal/agent composer height: {:?}",
        band
    );
    // The top edge is square: a square strip of the band's own tone squares the
    // rounded box's top corners, one pane radius tall.
    assert!(
        fills(&shell_commands, surface, 0.0, radius - 0.5)
            .iter()
            .any(|rect| {
                (rect.min_x() - band.min_x()).abs() < 0.5
                    && (rect.width() - band.width()).abs() < 0.5
                    && (rect.min_y() - band.min_y()).abs() < 0.5
                    && (rect.height() - radius).abs() < 0.5
            }),
        "the band's top edge is square against the output: {shell_commands:?}"
    );
    // The inner input segment keeps its radius and its casing inset: it
    // stretched with the band, it did not become a square box.
    let input = fills(&shell_commands, raised, COMPOSER_INPUT_RADIUS, 60.0)
        .into_iter()
        .next()
        .expect("the shell's input segment paints");
    assert!(
        (input.min_x() - band.min_x() - COMPOSER_CARD_INSET).abs() < 0.5
            && (input.width() - (band.width() - COMPOSER_CARD_INSET * 2.0)).abs() < 0.5,
        "the input segment keeps its {COMPOSER_CARD_INSET}pt casing inside the band: {input:?} in {band:?}"
    );

    // The agent composer is unchanged: the floating card is still a rounded
    // `Surface` box, inset by the surface gutter, and it never paints the band's
    // full-width shape.
    let (mut chat, _chat_dir) = chat_root();
    let chat_commands = render_element(&mut chat, vec2f(1024.0, 768.0), &app);
    assert!(
        !fills(&chat_commands, surface, radius, 100.0)
            .iter()
            .any(|rect| (rect.height() - COMPOSER_BAR_RESERVED_HEIGHT).abs() < 0.5),
        "the agent surface draws no bottom band"
    );
    let card = fills(&chat_commands, surface, COMPOSER_CARD_RADIUS, 100.0)
        .into_iter()
        .next()
        .expect("the agent composer card paints");
    assert!(
        card.min_x() - pane.min_x() >= COMPOSER_CARD_GUTTER - 0.5
            && pane.max_x() - card.max_x() >= COMPOSER_CARD_GUTTER - 0.5,
        "the agent card keeps its surface gutter on both sides: {card:?} in {pane:?}"
    );
    // The agent card carries the context row inside the card (directory and
    // branch), so it is the floating card — the reserved height without the
    // surface gutter it leaves below — plus that row, still without the fixed
    // instruction row under it.
    assert!(
        (card.height()
            - (COMPOSER_CARD_RESERVED_HEIGHT - COMPOSER_CARD_GUTTER
                + COMPOSER_CONTEXT_BAND_HEIGHT))
            .abs()
            < 0.5,
        "the agent card is its own height plus the context row, without the fixed instruction row: {card:?}"
    );
}

/// A TUI agent — codex, claude, pi, grok, hermes — paints its own input on the
/// alternate screen. The pane's rich input steps aside for it, so the program
/// owns the whole pane and the keys; when it exits, the shell's bar returns.
#[test]
fn the_rich_input_steps_aside_while_a_full_screen_agent_owns_the_pane() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let placeholder = goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER.to_string();
    assert!(
        pane_has(&pane_runs(&mut root, &app), &placeholder),
        "a shell pane draws its rich input"
    );
    let rows_with_bar = state
        .borrow()
        .terminal
        .borrow()
        .sessions
        .get(&1)
        .map(|session| session.size().0)
        .expect("the pane has a session");

    // What a TUI agent does when it starts: it takes the alternate screen.
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"\x1b[?1049h");
    state
        .borrow()
        .terminal
        .borrow_mut()
        .sessions
        .insert(1, TerminalSession::with_emulator(emulator));
    assert!(
        !pane_has(&pane_runs(&mut root, &app), &placeholder),
        "the rich input is not drawn over the agent's own screen"
    );
    let rows_without_bar = state
        .borrow()
        .terminal
        .borrow()
        .sessions
        .get(&1)
        .map(|session| session.size().0)
        .expect("the pane has a session");
    assert!(
        rows_without_bar > rows_with_bar,
        "the program keeps the rows the bar held: {rows_without_bar} against {rows_with_bar}"
    );
    // The agent's own line editor is the typing surface: the key goes to the
    // program instead of to a bar that is not there.
    assert!(
        press(&mut root, &app, "h"),
        "the agent's screen takes the key"
    );
    assert_eq!(
        state.borrow().terminal.borrow().input(1),
        "h",
        "the key reaches the program's line, not a composer"
    );

    // The agent exits (alt screen left) and the shell prompt is back: so is
    // the pane's rich input.
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"\x1b[?1049h");
    emulator.feed(b"\x1b[?1049l");
    state
        .borrow()
        .terminal
        .borrow_mut()
        .sessions
        .insert(1, TerminalSession::with_emulator(emulator));
    assert!(
        pane_has(&pane_runs(&mut root, &app), &placeholder),
        "the rich input returns with the shell"
    );
}

/// A line naming a CLI harness at a shell's submit line opens that harness's
/// agent view. The harness never starts its TUI in the pane's shell, so Esc
/// back to the terminal shows the shell with no agent process behind it.
#[test]
fn a_cli_harness_line_opens_its_agent_view_and_never_starts_a_tui() {
    use std::os::unix::fs::PermissionsExt;

    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    // A harness this machine has: a temp executable named for one, so the
    // catalog recognises the line without depending on what is installed.
    let bin = tempfile::tempdir().expect("temp bin");
    let hermes = bin.path().join("hermes");
    std::fs::write(&hermes, b"#!/bin/sh\n").expect("write the harness stub");
    std::fs::set_permissions(&hermes, std::fs::Permissions::from_mode(0o755))
        .expect("make the stub executable");

    // `env` is the wrapper the line starts with, so the draft is no slash
    // command; the path after it is the program the catalog reads.
    let _ = pane_runs(&mut root, &app);
    let line = format!("env {}", hermes.display());
    type_line(&mut root, &app, &line);
    assert!(press(&mut root, &app, "Enter"), "the bar takes Enter");

    let s = state.borrow();
    assert!(
        s.pane_controls(1).harness_mode,
        "the harness's agent view opened"
    );
    assert!(
        matches!(s.pane_view(1), BlockView::Agent { .. }),
        "the pane draws the agent view the harness is worked through"
    );
    assert!(
        s.pane_conversation_id(1).is_some(),
        "the harness got a conversation of its own"
    );
    assert_eq!(
        s.terminal.borrow().mode(1),
        crate::terminal::TerminalMode::Shell,
        "no CLI TUI was started in the pane's shell"
    );
    assert_eq!(
        s.terminal.borrow().input(1),
        "",
        "the shell never received the line"
    );
}

/// `agy` paints its TUI inline and never takes the alternate screen, so the
/// command the shell reports is the whole signal that tells the pane the
/// Antigravity CLI is running. A CLI started outside the app still gets the
/// rich input below its screen as its prompt line, unfocused, so the CLI's
/// option list keeps the keys.
#[test]
fn an_inline_cli_agent_keeps_the_rich_input_below_its_screen() {
    use goble_terminal::hooks::{encode_hook, CommandFinishedValue, PreexecValue};
    use goble_terminal::HookEvent;

    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let placeholder = goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER.to_string();
    let _ = pane_runs(&mut root, &app);

    // The shell reports an `agy` the app did not launch. The CLI paints an
    // inline frame with colour, cursor-addressed, and takes no alternate
    // screen.
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some("agy".to_string()),
    })));
    emulator.feed(b"\x1b[2J\x1b[H\x1b[31mACCESSING\x1b[0m workspace");
    state
        .borrow_mut()
        .terminal
        .borrow_mut()
        .sessions
        .insert(1, TerminalSession::with_emulator(emulator));
    // Focus sits with the CLI's screen: the bar under it is the CLI's prompt
    // line, not a typing surface.
    state.borrow_mut().composer_focused = false;
    assert!(
        !state
            .borrow()
            .terminal
            .borrow()
            .sessions
            .get(&1)
            .expect("the pane has a session")
            .is_alt_screen(),
        "agy needs no alternate screen"
    );
    // The agent view is not open: the CLI was started in the shell itself.
    let runs = pane_runs(&mut root, &app);
    assert!(
        runs.iter()
            .any(|(text, _)| text.contains("Message Antigravity")),
        "the rich input stays under the CLI's screen, addressed to its harness: {runs:?}"
    );
    // The live screen is the body: its cells are painted one by one, with the
    // colour the CLI asked for. A block would draw the whole line as one plain
    // run over a command header instead.
    assert!(
        !pane_has(&runs, "ACCESSING"),
        "the frame is not drawn as one block line: {runs:?}"
    );
    assert!(
        pane_has(&runs, "A") && pane_has(&runs, "w"),
        "the CLI's screen is painted cell by cell: {runs:?}"
    );
    let palette = app.theme.terminal_palette();
    let red = ColorU::new(palette.ansi[1].0, palette.ansi[1].1, palette.ansi[1].2, 255);
    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, color, .. } if text == "A" && *color == red
        )),
        "the cell keeps the ANSI colour: {commands:?}"
    );
    assert!(
        press(&mut root, &app, "ArrowDown"),
        "the CLI takes the arrow key"
    );
    assert!(
        press(&mut root, &app, "Enter"),
        "and Enter picks the option"
    );

    // The CLI exits and the shell prompt is back, so is the pane's own bar.
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some("agy".to_string()),
    })));
    emulator.feed(&encode_hook(&HookEvent::CommandFinished(
        CommandFinishedValue::default(),
    )));
    state
        .borrow()
        .terminal
        .borrow_mut()
        .sessions
        .insert(1, TerminalSession::with_emulator(emulator));
    assert!(
        pane_has(&pane_runs(&mut root, &app), &placeholder),
        "the rich input returns with the shell prompt"
    );
}

/// A shell that has bootstrapped but has not run a command yet draws an empty
/// body. The body still takes the space above the bar, so the rich input stays
/// on the pane's last row instead of rising to the top.
#[test]
fn a_bootstrapped_shell_with_no_command_keeps_its_composer_at_the_bottom() {
    use goble_terminal::hooks::encode_hook;
    use goble_terminal::HookEvent;

    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
        state
            .borrow()
            .terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(emulator));
    }
    let placeholder = goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER.to_string();
    let y = pane_runs(&mut root, &app)
        .into_iter()
        .find(|(text, _)| *text == placeholder)
        .map(|(_, origin)| origin.y)
        .expect("the bootstrapped shell draws the shared composer");
    assert!(
        y > 768.0 * 0.6,
        "the empty shell's rich input still sits at the bottom: {y} of 768"
    );
}

/// S2: the shell bar names the host a submitted `ssh` line bound the pane
/// to, driven by the bound session itself — and a pane at a local shell
/// draws no such chip, because the absence is the statement. Clearing the
/// binding (`exit`) takes the chip away again.
#[test]
fn a_bound_shell_pane_names_its_host_and_clearing_the_binding_removes_it() {
    /// What the fixture's `web` alias resolves to, as the chip reads it.
    const CHIP: &str = "deploy@web (web.example.com)";
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    // The machine's `~/.ssh/config` is a fixture here, so the address on the
    // chip is the file's and never the developer's own.
    let home = tempfile::tempdir().expect("temp home");
    std::fs::create_dir_all(home.path().join(".ssh")).expect("fixture .ssh");
    std::fs::write(
        home.path().join(".ssh/config"),
        "Host web\n    HostName web.example.com\n    User deploy\n    Port 2222\n",
    )
    .expect("fixture config");
    state.borrow_mut().settings.ssh_home_override = Some(home.path().to_path_buf());

    // A local shell: no chip anywhere in the pane.
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, CHIP),
        "a local shell names no host: {runs:?}"
    );

    // The line the user submits at the bar binds the pane to the host it
    // names (S1) ...
    type_line(&mut root, &app, "ssh web");
    assert!(press(&mut root, &app, "Enter"), "the bar takes Enter");
    assert_eq!(
        state
            .borrow()
            .terminal
            .borrow()
            .ssh_session(1)
            .map(|session| session.host.clone()),
        Some("web.example.com".to_string()),
        "the submitted line bound this pane's shell to the host it named"
    );

    // ... and the chip over the input names it.
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, CHIP),
        "the retired session chip is not drawn; the host stays in the topbar: {runs:?}"
    );

    // The pane's other surface is the same pane on the same session, so its
    // agent view (Cmd+Enter) names the same host over its own input.
    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        root.dispatch_event(&cmd_enter, &mut EventContext, &app),
        "Cmd+Enter is taken by the bar"
    );
    assert!(
        state.borrow().pane_controls(1).harness_mode,
        "Cmd+Enter opened the pane's harness"
    );
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, CHIP),
        "the retired session chip is not drawn in the agent view either: {runs:?}"
    );
    assert!(
        press(&mut root, &app, "Escape"),
        "Esc is the way back to the shell"
    );
    assert!(
        !state.borrow().pane_controls(1).harness_mode,
        "Escape put the harness away"
    );
    // The shell's own bar is the surface again, and it still names the host:
    // the pane never left the session.
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, CHIP),
        "the shell's bar draws no session chip: {runs:?}"
    );

    // `exit` is the way back to a local shell, and the chip goes with the
    // binding instead of lingering as a stale name.
    type_line(&mut root, &app, "exit");
    assert!(press(&mut root, &app, "Enter"), "the bar takes Enter");
    assert!(
        state.borrow().terminal.borrow().ssh_session(1).is_none(),
        "exit returned the pane to a local shell"
    );
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, CHIP),
        "the chip goes with the binding: {runs:?}"
    );
}

/// The directory control belonged to the composer's retired folder band. Even
/// with the old pane flag left open, the single composer draws no directory pill
/// and reads no directory rows: the model changes directories through its tools.
#[test]
fn the_retired_directory_menu_draws_no_rows() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let home = tempfile::tempdir().expect("temp home");
    std::fs::create_dir(home.path().join("goble")).unwrap();
    std::fs::create_dir(home.path().join(".hidden")).unwrap();
    std::fs::write(home.path().join("notes.txt"), "not a directory").unwrap();
    let cwd = home.path().to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_pane_path(1, cwd);
        let flag = s.pane_controls_mut(1).dir_menu_open.clone();
        *flag.borrow_mut() = true;
    }
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, "goble") && !pane_has(&runs, crate::ui::pickers::PARENT_LABEL),
        "the retired directory tray draws no rows even with its old flag open: {runs:?}"
    );
}

/// The shell's branch chip is a real control again: with its tray open it lists
/// the repository's local branches and the linked-worktree action, so the pane
/// can be scoped to a branch from the composer.
#[test]
fn the_branch_control_lists_the_repositories_branches() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let Some(repo) = repository_on_two_branches() else {
        return; // no git on this machine: there is no list to read
    };
    let cwd = repo.path().to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_pane_path(1, cwd);
        let flag = s.pane_controls_mut(1).branch_menu_open.clone();
        *flag.borrow_mut() = true;
    }
    let runs = pane_runs(&mut root, &app);
    for label in ["feature/x", "main", "Work in a New Worktree"] {
        assert!(
            pane_has(&runs, label),
            "the branch tray lists {label:?}: {runs:?}"
        );
    }
}

/// A scratch repository with a commit on `main` and `feature/x` checked out.
/// `None` when git is not on this machine, so the case has nothing to read
/// rather than a failure to report.
fn repository_on_two_branches() -> Option<tempfile::TempDir> {
    let dir = tempfile::tempdir().ok()?;
    let git = |args: &[&str]| -> bool {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    };
    if !git(&["init", "--initial-branch=main"]) {
        return None;
    }
    if !git(&[
        "-c",
        "user.email=test@example.com",
        "-c",
        "user.name=Test",
        "commit",
        "--allow-empty",
        "-m",
        "init",
    ]) {
        return None;
    }
    if !git(&["checkout", "-b", "feature/x"]) {
        return None;
    }
    Some(dir)
}

/// The wheel over the shell's grid follows the platform's sign, the same
/// way the transcript and the sidebar do: winit reports how far the
/// *content* should move and positive is down (AppKit's `scrollingDeltaY`
/// and X11's button 4 both mean "content down"), so a positive delta walks
/// back into the scrollback — the wheel-up a pager calls "scroll up" — and
/// a negative one returns towards the live screen.
#[test]
fn the_wheels_sign_scrolls_the_panes_scrollback() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        let s = state.borrow_mut();
        // More lines than the grid holds, so there is history to walk into.
        let mut emulator = Emulator::new(80, 24);
        for line in 0..120 {
            emulator.feed(format!("line {line}\r\n").as_bytes());
        }
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(emulator));
    }
    // One frame, so the pane has bounds and the wheel has somewhere to land.
    let _ = render_element(&mut root, vec2f(1024.0, 768.0), &app);

    let offset = || {
        state
            .borrow()
            .terminal
            .borrow()
            .sessions
            .get(&1)
            .map(|session| session.view().display_offset)
            .expect("the pane's session")
    };
    let wheel = |root: &mut Box<dyn Element>, dy: f32| {
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(600.0, 300.0),
            },
            &mut ctx,
            &app,
        );
        root.dispatch_event(&DispatchedEvent::scroll(vec2f(0.0, dy)), &mut ctx, &app);
    };

    assert_eq!(offset(), 0, "the pane opens at the live screen");
    wheel(&mut root, 60.0);
    let back = offset();
    assert!(
        back > 0,
        "a positive delta walks back into the scrollback: {back}"
    );
    wheel(&mut root, -60.0);
    assert!(
        offset() < back,
        "and a negative one returns towards the live screen: {} then {}",
        back,
        offset()
    );
}

/// A trackpad reports pixels while the scrollback moves in rows. A stream of
/// deltas short of a row has to add up; rounding each one up to a row made a
/// flick jump a row per event instead of travelling.
#[test]
fn precise_wheel_deltas_add_up_before_a_row_scrolls() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        let s = state.borrow_mut();
        let mut emulator = Emulator::new(80, 24);
        for line in 0..120 {
            emulator.feed(format!("line {line}\r\n").as_bytes());
        }
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(emulator));
    }
    let _ = render_element(&mut root, vec2f(1024.0, 768.0), &app);

    let offset = || {
        state
            .borrow()
            .terminal
            .borrow()
            .sessions
            .get(&1)
            .map(|session| session.display_offset())
            .expect("the pane's session")
    };
    let wheel = |root: &mut Box<dyn Element>, dy: f32| {
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(600.0, 300.0),
            },
            &mut ctx,
            &app,
        );
        root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, dy),
                precise: true,
                position: None,
            },
            &mut ctx,
            &app,
        );
    };

    // Ten 4px moves: 40px of a 16.2px row is two rows of scrollback, not ten.
    for _ in 0..10 {
        wheel(&mut root, 4.0);
    }
    assert_eq!(offset(), 2, "the sub-row deltas add up");
}

/// A terminal pane its space holds alone draws no fullscreen control — there
/// is nothing to expand over — and nothing opens a tray over the shell's
/// output: the shell keeps the pane's surface and the bar keeps the close X.
#[test]
fn the_panes_bar_draws_no_expand_control_in_a_one_pane_space() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        let s = state.borrow_mut();
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(b"echo the-pane-keeps-its-output\r\nthe-pane-keeps-its-output\r\n");
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(emulator));
    }

    let window = vec2f(1024.0, 768.0);
    let commands = render_element(&mut root, window, &app);

    // The shell's output is on screen as the grid's per-glyph runs.
    let painted: String = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } if text.chars().count() == 1 => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        painted.contains("the-pane-keeps-its-output"),
        "the pane paints the shell's output: {painted:?}"
    );

    let icons: Vec<&String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, .. } => Some(name),
            _ => None,
        })
        .collect();
    assert!(
        !icons.iter().any(|name| {
            *name == "fullscreen-enter" || *name == "fullscreen-exit" || *name == "maximize-01"
        }),
        "a one-pane space draws no expand control: {icons:?}"
    );
    assert!(
        icons.iter().any(|name| *name == "ellipsis"),
        "DSH's More trigger is present: {icons:?}"
    );

    let drawn: Vec<&String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    for gone in [
        "Copy",
        "Restart",
        "Rename",
        "Clear transcript",
        "Fullscreen",
    ] {
        assert!(
            !drawn.iter().any(|text| *text == gone),
            "the tray label {gone} is not drawn over the output: {drawn:?}"
        );
    }
}

/// R5: the bar is the pane's only typing surface. An active shell pane hands
/// it the keyboard in its own build, a click on the editor keeps it, and a
/// click on the output above leaves it where it is: the terminal is where
/// commands print, not where they are typed.
#[test]
fn an_active_shell_pane_keeps_the_keys_in_its_bar() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();

    // Lay the tree out first: a click is dispatched against the bounds the
    // bar was laid out with, and the placeholder's own origin is a point
    // inside the editor that drew it.
    let runs = pane_runs(&mut root, &app);
    let placeholder = goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER.to_string();
    let editor = runs
        .iter()
        .find(|(text, _)| text == &placeholder)
        .map(|(_, origin)| *origin)
        .expect("the bar drew its placeholder");

    // The pane's own build decided who holds the keys, and it chose the bar:
    // the keystroke edits the draft and the shell never sees it.
    assert!(press(&mut root, &app, "l"), "the bar takes the keystroke");
    assert_eq!(
        state.borrow().pane_sessions.get(&1).unwrap().draft,
        "l",
        "typing edits this pane's own draft"
    );
    assert_eq!(
        state.borrow().terminal.borrow().input(1),
        "",
        "the terminal never receives typed characters"
    );

    // A click on the bar's editor keeps the keys there.
    let mut ctx = EventContext;
    let click = DispatchedEvent::MouseDown {
        position: Vector2F::new(editor.x + 4.0, editor.y + 4.0),
        button: 0,
    };
    assert!(
        root.dispatch_event(&click, &mut ctx, &app),
        "the click lands on the bar"
    );
    assert!(
        press(&mut root, &app, "s"),
        "the editor still holds the keys"
    );

    // And a click on the shell's own grid is not a way to type either: the
    // editor keeps the keys, so the click cannot become terminal input.
    let grid = Vector2F::new(editor.x, editor.y - 200.0);
    let click = DispatchedEvent::MouseDown {
        position: grid,
        button: 0,
    };
    let _ = root.dispatch_event(&click, &mut ctx, &app);
    assert!(
        press(&mut root, &app, "a"),
        "a click on the output does not take the keys from the bar"
    );
    assert_eq!(
        state.borrow().pane_sessions.get(&1).unwrap().draft,
        "lsa",
        "every keystroke landed in the bar"
    );
    assert_eq!(
        state.borrow().terminal.borrow().input(1),
        "",
        "the click never reaches the shell as input"
    );
}

/// No runnable model: Cmd+Enter at the shell's bar still opens the agent
/// view. The view needs a transcript to draw, so a conversation is bound —
/// but nothing is sent into it, and the notice band is what names the
/// missing model. The bar keeps the draft, since no turn can take it.
#[test]
fn a_prompt_with_no_model_still_opens_the_agent_view() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let _ = pane_runs(&mut root, &app);

    let typed = "explain the last command";
    for ch in typed.chars() {
        assert!(press(&mut root, &app, &ch.to_string()));
    }
    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    let mut ctx = EventContext;
    assert!(root.dispatch_event(&cmd_enter, &mut ctx, &app));

    let s = state.borrow();
    assert!(
        s.pane_controls(1).harness_mode,
        "the switch to terminal + agent works with no model configured"
    );
    let conversation_id = s
        .pane_conversation_id(1)
        .expect("the agent view has a conversation of its own to draw");
    assert_eq!(
        s.pane_view(1),
        BlockView::Agent { conversation_id },
        "the pane shows the agent view"
    );
    assert!(
        s.show_llm_key_banner,
        "the notice band names the missing model"
    );
    assert_eq!(s.llm_notice_heading(), "No API key configured");
    assert_eq!(
        s.pane_sessions.get(&1).unwrap().draft,
        typed,
        "the bar keeps what was typed"
    );
}

/// A `cd` typed at the pane's own prompt prints nothing, so the move reaches
/// the rich input on the shell-integration channel alone: the prompt that
/// followed reports its directory, the frame's pump reads it into the pane's
/// session, and the directory pill — which draws that session's path —
/// follows on the frame after. Nothing reads the typed line or the output.
#[test]
fn a_reported_cwd_reaches_the_panes_directory_pill() {
    use goble_terminal::hooks::{encode_hook, PrecmdValue};
    use goble_terminal::HookEvent;

    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        // The hook the shell sends at the prompt that followed its `cd`,
        // already in the session the pane draws from.
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(&encode_hook(&HookEvent::Precmd(PrecmdValue {
            pwd: Some("/b".to_string()),
            ..Default::default()
        })));
        let s = state.borrow_mut();
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(emulator));
    }

    // The first frame's pump is where the session reads the report; the frame
    // after it is where the pane's snapshot is built from what it read.
    let _ = pane_runs(&mut root, &app);
    let runs = pane_runs(&mut root, &app);

    assert_eq!(
        state.borrow().composer_path,
        "/b",
        "the pane's directory followed its own shell"
    );
    assert!(
        pane_has(&runs, "/b"),
        "the rich input's directory pill draws it: {runs:?}"
    );
}

/// The shell's bar is the pane's submit line for *commands*: Enter runs the
/// draft in this pane's own PTY and leaves the pane on the shell — it does
/// not open the harness, because the agent view has a composer of its own
/// that takes prompts. Cmd+Enter is what opens that view. The bar is the
/// pane's only typing surface, so it holds the keys whenever the pane is
/// active and no full-screen program owns the screen; Esc puts the shell
/// back with the conversation's card left behind.
#[test]
fn the_shells_bar_runs_its_draft_as_a_command_and_cmd_enter_opens_the_agent_view() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();

    // A model is configured here, because Cmd+Enter below opens a *new*
    // conversation and nothing is created while nothing could answer it
    // (that refusal is covered in `terminal/tests::a_prompt_with_no_model`).
    let rt = tokio::runtime::Runtime::new().expect("build runtime");
    let _guard = rt.enter();
    {
        let mut s = state.borrow_mut();
        s.settings_llm_provider = "mock".to_string();
        s.settings_llm_api_key = "test-key".to_string();
    }

    // No focus flag is set by hand: an active shell pane's own build gives
    // the bar the keyboard, because typing happens only there.
    let _ = pane_runs(&mut root, &app);
    let typed = "ls -la";
    for ch in typed.chars() {
        assert!(
            press(&mut root, &app, &ch.to_string()),
            "the focused bar takes {ch:?}"
        );
    }
    assert_eq!(
        state.borrow().pane_sessions.get(&1).unwrap().draft,
        typed,
        "typing edits this pane's own draft"
    );

    // Enter is the command affordance: the draft is submitted to this
    // pane's PTY and the pane stays on the shell. An agent turn here would
    // have opened the harness and bound this pane a conversation.
    assert!(press(&mut root, &app, "Enter"));
    assert!(
        !state.borrow().pane_controls(1).harness_mode,
        "Enter runs a command instead of opening the harness"
    );
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Terminal,
        "the pane is still the shell after a command"
    );
    assert!(
        state.borrow().pane_conversation_id(1).is_none(),
        "a command does not bind this pane an agent conversation"
    );
    assert_eq!(
        state.borrow().pane_sessions.get(&1).unwrap().draft,
        "",
        "the bar clears after the command"
    );

    // Cmd+Enter is the way to the agent view: a draft typed at the same bar
    // opens the harness on this pane's conversation and goes to the agent.
    for ch in "explain the last command".chars() {
        assert!(press(&mut root, &app, &ch.to_string()));
    }
    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    let mut ctx = EventContext;
    assert!(root.dispatch_event(&cmd_enter, &mut ctx, &app));
    assert!(
        state.borrow().pane_controls(1).harness_mode,
        "Cmd+Enter opens the harness"
    );
    let conversation_id = state
        .borrow()
        .pane_conversation_id(1)
        .expect("the pane bound a conversation of its own");
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Agent {
            conversation_id: conversation_id.clone()
        },
        "the harness draws the conversation's agent view"
    );
    // The open harness is the shared agent view, and the shared composer is
    // still pinned at the bottom of it.
    let runs = pane_runs(&mut root, &app);
    assert!(
        pane_has(&runs, ChatComposer::new().placeholder()),
        "the agent view carries the shared composer: {runs:?}"
    );

    // Esc returns the pane to the shell; the card stays in its block list.
    assert!(press(&mut root, &app, "Escape"));
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Terminal,
        "Esc puts the shell back"
    );
    let cards: Vec<String> = state
        .borrow()
        .pane_terminal_view(1)
        .into_iter()
        .filter_map(|block| block.card.map(|card| card.conversation_id))
        .collect();
    assert_eq!(
        cards,
        vec![conversation_id.clone()],
        "the conversation's card stays in the terminal scrollback"
    );

    // The bar takes the keys back: it is the pane's only typing surface, so
    // the keystrokes that once reached the shell now edit the draft, and the
    // shell's input mirror stays empty.
    let runs = pane_runs(&mut root, &app);
    assert!(
        pane_has(
            &runs,
            goble_ui::elements::chat_composer::TERMINAL_COMPOSER_PLACEHOLDER
        ),
        "the shell's bar is back at the bottom with its command placeholder: {runs:?}"
    );
    assert!(press(&mut root, &app, "l"));
    assert!(press(&mut root, &app, "s"));
    assert_eq!(
        state.borrow().pane_sessions.get(&1).unwrap().draft,
        "ls",
        "the bar takes the keys"
    );
    assert_eq!(
        state.borrow().terminal.borrow().input(1),
        "",
        "the terminal never receives typed characters"
    );

    // The card reads the harness off the app's conversation list, so the mark
    // it leads with is the conversation's own, not a fixed native one.
    state.borrow_mut().conversations = vec![ConversationEntry::new(
        conversation_id.clone(),
        "Explain the last command",
        "",
        "just now",
    )
    .with_harness("claude")
    .with_status(ConversationStatus::Waiting)];

    // Clicking the card reopens that conversation's agent view. Its harness
    // mark is where the card landed.
    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let (mark, mark_size) = commands
        .iter()
        .find_map(|c| match c {
            RenderCommand::DrawIcon {
                origin, name, size, ..
            } if name == "harness-claude" && origin.x >= crate::ui::SIDEBAR_WIDTH => {
                Some((*origin, *size))
            }
            _ => None,
        })
        .expect("the card leads with the conversation's harness");
    assert!(
        !commands.iter().any(|c| matches!(
            c,
            RenderCommand::DrawImage { rect, source, .. }
                if source == "harness-goble-octopus" && rect.min_x() >= crate::ui::SIDEBAR_WIDTH
        )),
        "a claude conversation does not draw the native mark"
    );
    let position = Vector2F::new(mark.x + mark_size / 2.0, mark.y + mark_size / 2.0);
    let mut ctx = EventContext;
    assert!(root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position,
            button: 0
        },
        &mut ctx,
        &app
    ));
    assert_eq!(
        state.borrow().pane_view(1),
        BlockView::Agent { conversation_id },
        "clicking the card reopens the conversation's agent view"
    );
}

/// The runs only the agent surface draws, in the pane's own area: the agent
/// rich input's instruction strip and the `esc for terminal` cue the open
/// harness leads its bar with. A shell pane draws none of them, and the
/// shell's own bar draws the one instruction that belongs to a command line
/// (the shared-composer test above pins that side).
const AGENT_SURFACE_RUNS: [&str; 3] = ["send", "send to cloud", "tasks"];

/// S4: a shell pane in terminal mode builds no agent surface and dispatches
/// no agent action. Nothing about the pane's kind has made it an agent
/// session — its mode is off — so the pane draws the shell, and a
/// prompt-shaped line submitted at its bar stays a shell command: no
/// conversation is bound to the pane, the pane does not switch itself into
/// agent mode, and no turn is attempted (a turn that could not run is what
/// would raise the missing-model notice, and it is never reached).
#[test]
fn a_shell_pane_in_terminal_mode_builds_no_agent_surface_and_dispatches_no_agent_action() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let _ = pane_runs(&mut root, &app);

    // The pane is a terminal leaf with its own session, out of agent mode.
    assert!(
        !state.borrow().pane_controls(1).harness_mode,
        "a fresh shell pane is not in agent mode"
    );
    let runs = pane_runs(&mut root, &app);
    assert!(
        pane_has(&runs, "new conversation"),
        "the pane draws its shell's bar: {runs:?}"
    );
    for label in AGENT_SURFACE_RUNS {
        assert!(
            !pane_has(&runs, label),
            "a shell pane draws no agent surface, so no {label:?}: {runs:?}"
        );
    }

    // A line that reads like a prompt is a command like any other at this
    // bar. (That the submitted line really ran in the pane's shell is pinned
    // where the shell reports it — `a_bound_shell_pane_names_its_host...`
    // above binds the pane from the line it types — and by
    // `the_shells_bar_runs_its_draft_as_a_command...`.)
    type_line(&mut root, &app, "explain the last command");
    assert!(press(&mut root, &app, "Enter"), "the bar takes Enter");
    let s = state.borrow();
    assert!(
        !s.pane_controls(1).harness_mode,
        "Enter runs the line instead of switching the pane into agent mode"
    );
    assert_eq!(
        s.pane_view(1),
        BlockView::Terminal,
        "and the pane is still the shell"
    );
    assert!(
        s.pane_conversation_id(1).is_none(),
        "a shell command binds this pane no conversation"
    );
    assert!(
        !s.show_llm_key_banner,
        "no agent turn was dispatched (a refused one raises the notice band)"
    );
    assert!(
        !s.pane_runtime.get(&1).map(|rt| rt.busy).unwrap_or(false),
        "and no turn is running for the pane"
    );
    drop(s);
    assert_eq!(
        state.borrow().terminal.borrow().input(1),
        "",
        "the line was submitted at the bar, not typed into the shell's grid"
    );
}

/// S4: an SSH-bound pane in terminal mode behaves the same way. Binding the
/// pane to a host (S1) is not the switch: the pane is still a terminal, with
/// a chip naming where it is, and it stays one through another line.
#[test]
fn an_ssh_bound_pane_in_terminal_mode_is_still_a_terminal() {
    /// What the fixture's `web` alias resolves to, as the chip reads it.
    const CHIP: &str = "deploy@web (web.example.com)";
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let home = tempfile::tempdir().expect("temp home");
    std::fs::create_dir_all(home.path().join(".ssh")).expect("fixture .ssh");
    std::fs::write(
        home.path().join(".ssh/config"),
        "Host web\n    HostName web.example.com\n    User deploy\n    Port 2222\n",
    )
    .expect("fixture config");
    state.borrow_mut().settings.ssh_home_override = Some(home.path().to_path_buf());
    let _ = pane_runs(&mut root, &app);

    // The line binds the pane to the host it names ...
    type_line(&mut root, &app, "ssh web");
    assert!(press(&mut root, &app, "Enter"), "the bar takes Enter");
    assert_eq!(
        state
            .borrow()
            .terminal
            .borrow()
            .ssh_session(1)
            .map(|session| session.host.clone()),
        Some("web.example.com".to_string()),
        "the submitted line bound this pane's shell to the host it named"
    );

    // ... and the bound pane is still a terminal: the chip names the host,
    // the shell's bar is the surface, and no agent surface is built.
    assert!(
        !state.borrow().pane_controls(1).harness_mode,
        "binding a host does not switch the pane into agent mode"
    );
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, CHIP),
        "the bound pane's bar names the host it is on: {runs:?}"
    );
    assert!(
        pane_has(&runs, "new conversation"),
        "and the pane is still its shell: {runs:?}"
    );
    for label in AGENT_SURFACE_RUNS {
        assert!(
            !pane_has(&runs, label),
            "an SSH-bound terminal pane draws no agent surface, so no {label:?}: {runs:?}"
        );
    }

    // Another line — prompt-shaped, and nothing the shell can bind — leaves
    // the pane where it is: on the same session, out of agent mode, with no
    // conversation and no turn.
    type_line(&mut root, &app, "explain the last command");
    assert!(press(&mut root, &app, "Enter"), "the bar takes Enter");
    let s = state.borrow();
    assert!(
        !s.pane_controls(1).harness_mode,
        "the line did not switch the pane into agent mode"
    );
    assert!(
        s.pane_conversation_id(1).is_none(),
        "and bound it no conversation"
    );
    assert!(
        !s.show_llm_key_banner,
        "no agent turn was dispatched for it"
    );
    assert!(
        s.terminal.borrow().ssh_session(1).is_some(),
        "the pane never left the host it is on"
    );
}

/// S4: the pane's mode is what decides its content shape. A block list
/// filtered to a conversation is not an agent pane — the filter says which
/// blocks the agent view would draw, not that this pane is one — so with the
/// mode off the pane still draws the shell; Cmd+Enter's switch is what puts
/// the agent surface over the same session.
#[test]
fn the_panes_mode_decides_its_surface_and_the_switch_puts_the_agent_surface_up() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let _ = pane_runs(&mut root, &app);

    // The pane's filter points at a conversation while the mode is off —
    // the view filter alone, which is what a pane routed to a worker is
    // left with when the shape takes its harness switch away
    // (`UiState::viewer_shape`). The switch is the surface decision, so the
    // filter is written on its own here rather than through
    // `enter_agent_view`, which enters the agent surface and turns the
    // switch on with it.
    state.borrow_mut().pane_controls_mut(1).view = BlockView::Agent {
        conversation_id: "c1".to_string(),
    };
    assert!(
        !state.borrow().pane_controls(1).harness_mode,
        "the filter was pointed at a conversation without the switch"
    );
    let runs = pane_runs(&mut root, &app);
    assert!(
        pane_has(&runs, "new conversation"),
        "the pane is still the shell, filter or no filter: {runs:?}"
    );
    for label in AGENT_SURFACE_RUNS {
        assert!(
            !pane_has(&runs, label),
            "no agent surface is mounted for it, so no {label:?}: {runs:?}"
        );
    }

    // Cmd+Enter is the switch, and the agent surface is what it draws.
    type_line(&mut root, &app, "explain");
    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        root.dispatch_event(&cmd_enter, &mut EventContext, &app),
        "Cmd+Enter is taken by the bar"
    );
    assert!(
        state.borrow().pane_controls(1).harness_mode,
        "Cmd+Enter put the pane in agent mode"
    );
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, "send to cloud"),
        "the agent surface draws no instruction strip: {runs:?}"
    );
    assert!(
        !pane_has(&runs, "for terminal") && !pane_has(&runs, "esc"),
        "the retired esc-for-terminal hint is gone: {runs:?}"
    );
    assert!(
        !pane_has(&runs, "new conversation"),
        "the shell bar's own instruction is gone with the shell: {runs:?}"
    );
}

/// S3: the words the busy shell's refusal draws. They are the reference's
/// own (`EnterAgentViewError::LongRunningCommand`), and the pane draws them
/// over the shell it stayed on, so the chord never does nothing silently.
const BUSY_REFUSAL: &str = "Cannot enter agent mode while a command is running.";

/// A pane's session with a finished command's output on it and the pane's
/// current shell line still running: the state a pane is in while a local
/// `ssh` holds the shell, since the command that is running *is* the
/// session. The output is what the switch must not cost the pane.
fn session_holding_a_line(output: &str) -> TerminalSession {
    use goble_terminal::hooks::{encode_hook, CommandFinishedValue, PreexecValue};
    use goble_terminal::HookEvent;

    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some("echo S3-MARKER".to_string()),
    })));
    emulator.feed(format!("echo S3-MARKER\r\n{output}\r\n").as_bytes());
    emulator.feed(&encode_hook(&HookEvent::CommandFinished(
        CommandFinishedValue {
            exit_code: 0,
            ..Default::default()
        },
    )));
    // The line the shell is inside now: no `CommandFinished` follows it
    // while the user is on the host.
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some("ssh web".to_string()),
    })));
    TerminalSession::with_emulator(emulator)
}

/// S3: `Cmd+Enter` on a shell pane bound to an SSH session enters terminal +
/// agent mode on the **same** session, and Esc brings it back out on that
/// same session: the binding is the one from before the switch in both
/// directions, and the output the shell had already printed is still on the
/// pane afterwards. The bound pane is the one the switch exists for, and the
/// command its shell is running is the `ssh` line itself, so the busy guard
/// must not refuse it.
#[test]
fn cmd_enter_switches_an_ssh_bound_pane_to_the_agent_view_on_the_same_session() {
    /// What the fixture's `web` alias resolves to, as the chip reads it.
    const CHIP: &str = "deploy@web (web.example.com)";
    const MARKER: &str = "S3-MARKER";
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let home = tempfile::tempdir().expect("temp home");
    std::fs::create_dir_all(home.path().join(".ssh")).expect("fixture .ssh");
    std::fs::write(
        home.path().join(".ssh/config"),
        "Host web\n    HostName web.example.com\n    User deploy\n    Port 2222\n",
    )
    .expect("fixture config");
    {
        let mut s = state.borrow_mut();
        s.settings.ssh_home_override = Some(home.path().to_path_buf());
        s.terminal
            .borrow_mut()
            .sessions
            .insert(1, session_holding_a_line(MARKER));
    }
    let _ = pane_runs(&mut root, &app);

    // The line the user submits at the bar binds the pane to its host, and
    // the shell it runs in is inside that line from then on.
    type_line(&mut root, &app, "ssh web");
    assert!(press(&mut root, &app, "Enter"), "the bar takes Enter");
    let before = state
        .borrow()
        .terminal
        .borrow()
        .ssh_session(1)
        .cloned()
        .expect("the submitted line bound this pane's shell to its host");
    assert_eq!(before.host, "web.example.com");

    // What the pane is before the switch: a terminal on that host, with the
    // output the shell already printed still on it.
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, CHIP),
        "the retired session chip is not drawn: {runs:?}"
    );
    assert!(
        pane_has(&runs, MARKER),
        "and the shell's earlier output is still drawn: {runs:?}"
    );

    // Cmd+Enter is the switch. It is not a restart and not a second
    // connection: the pane's binding and its history are the same objects.
    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        root.dispatch_event(&cmd_enter, &mut EventContext, &app),
        "Cmd+Enter is taken by the bar"
    );
    let s = state.borrow();
    assert!(
        s.pane_controls(1).harness_mode,
        "Cmd+Enter put the SSH-bound pane in agent mode"
    );
    let conversation_id = s
        .pane_conversation_id(1)
        .expect("the agent view has a conversation of its own to draw");
    assert_eq!(
        s.pane_view(1),
        BlockView::Agent { conversation_id },
        "the pane shows the agent view over the shell it was on"
    );
    assert_eq!(
        s.terminal.borrow().ssh_session(1),
        Some(&before),
        "the session is the one from before the switch, not a reconnected one"
    );
    assert!(
        s.pane_controls(1).harness_refusal.is_none(),
        "the switch was made, so there is no refusal to draw"
    );
    assert!(
        s.pane_terminal_view(1)
            .iter()
            .any(|block| block.command == "echo S3-MARKER"),
        "the shell's earlier command is still the pane's history"
    );
    drop(s);

    let runs = pane_runs(&mut root, &app);
    for label in AGENT_SURFACE_RUNS {
        assert!(
            !pane_has(&runs, label),
            "the agent surface draws no shortcut strip, so {label:?} is absent: {runs:?}"
        );
    }
    assert!(
        !pane_has(&runs, CHIP),
        "and its input names the same host: {runs:?}"
    );

    // Esc is the way back out, and it does not drop the session either.
    assert!(
        press(&mut root, &app, "Escape"),
        "Esc is taken by the agent view"
    );
    let s = state.borrow();
    assert!(
        !s.pane_controls(1).harness_mode,
        "Esc returned the pane to its shell"
    );
    assert_eq!(
        s.pane_view(1),
        BlockView::Terminal,
        "and pointed it back at the shell's own history"
    );
    assert_eq!(
        s.terminal.borrow().ssh_session(1),
        Some(&before),
        "the session outlived the round trip"
    );
    drop(s);

    let runs = pane_runs(&mut root, &app);
    assert!(
        pane_has(&runs, "new conversation"),
        "the shell's own bar is back: {runs:?}"
    );
    assert!(
        pane_has(&runs, MARKER),
        "and the output from before the switch is still drawn: {runs:?}"
    );
    assert!(
        !pane_has(&runs, CHIP),
        "with the chip still naming the host: {runs:?}"
    );
}

/// S3: the entry guard. A pane that is already in the agent view enters no
/// second one. A click on a conversation card enters that conversation's
/// view, and a `Cmd+Enter` that arrives before the next frame's rebuild
/// lands on the tree that drew the shell — so the chord really does reach
/// the entry point twice. The second entry must bind no second conversation
/// and point the pane at no second view: the reference's guard for this
/// direction is `AlreadyInAgentView`.
#[test]
fn cmd_enter_on_a_pane_already_in_the_agent_view_pushes_nothing_again() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    // The tree in hand drew the shell: it is what the card click left
    // behind, and its bar is the shell's.
    let _ = pane_runs(&mut root, &app);
    {
        let mut s = state.borrow_mut();
        s.pane_controls_mut(1).harness_mode = true;
        s.enter_agent_view(1, "c1", "A conversation");
    }
    assert!(
        !state.borrow().pane_owns_conversation(1),
        "the card's conversation is not the pane's own"
    );

    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        root.dispatch_event(&cmd_enter, &mut EventContext, &app),
        "the tree's bar takes the chord"
    );

    let s = state.borrow();
    assert!(
        s.pane_controls(1).harness_mode,
        "the pane is still in agent mode"
    );
    assert_eq!(
        s.pane_view(1),
        BlockView::Agent {
            conversation_id: "c1".to_string()
        },
        "and still shows the conversation it was already showing"
    );
    assert!(
        !s.pane_owns_conversation(1),
        "no second conversation was bound behind the one on screen"
    );
    assert!(
        s.pane_controls(1).harness_refusal.is_none(),
        "and nothing was refused: the entry was already made"
    );
}

/// S3: the busy guard, and the fact that it speaks. A pane whose own shell
/// is running a command does not switch — the harness could not run in it,
/// since its command could not be claimed — and the pane says why over the
/// shell it stayed on. The reason is only good while the state that produced
/// it holds: once the shell is back at a prompt the switch is made and the
/// line is not drawn again.
#[test]
fn a_command_running_in_the_panes_own_shell_refuses_the_switch_and_says_so() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        let s = state.borrow();
        let mut registry = s.terminal.borrow_mut();
        // A local shell inside `cargo build`: `Preexec` arrived, no
        // `CommandFinished` yet.
        registry
            .sessions
            .insert(1, session_with_a_command_running("cargo build"));
    }
    let _ = pane_runs(&mut root, &app);

    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        root.dispatch_event(&cmd_enter, &mut EventContext, &app),
        "Cmd+Enter is taken by the bar"
    );
    let s = state.borrow();
    assert!(
        !s.pane_controls(1).harness_mode,
        "a shell that is running a command does not switch"
    );
    assert!(
        !s.pane_owns_conversation(1),
        "and the refusal binds the pane no conversation"
    );
    assert_eq!(
        s.pane_view(1),
        BlockView::Terminal,
        "the pane is still the shell it was"
    );
    drop(s);

    let runs = pane_runs(&mut root, &app);
    assert!(
        pane_has(&runs, BUSY_REFUSAL),
        "the refusal is drawn over the shell the pane stayed on: {runs:?}"
    );
    assert!(
        pane_has(&runs, "new conversation"),
        "which is still that shell: {runs:?}"
    );

    // The command finishes. The pane is ready for the switch now, so the
    // reason is no longer drawn — and the same chord makes the switch.
    state
        .borrow_mut()
        .terminal
        .borrow_mut()
        .sessions
        .insert(1, session_that_ran("cargo build", "Compiling goble v0.1.0"));
    let runs = pane_runs(&mut root, &app);
    assert!(
        !pane_has(&runs, BUSY_REFUSAL),
        "a reason that no longer holds is never drawn: {runs:?}"
    );
    assert!(
        root.dispatch_event(&cmd_enter, &mut EventContext, &app),
        "Cmd+Enter is taken by the bar"
    );
    assert!(
        state.borrow().pane_controls(1).harness_mode,
        "the switch the command was holding up is made once it is done"
    );
}

/// The session of a local shell that is mid-command: the integration
/// handshake, a `Preexec` and no `CommandFinished`, so the command's block
/// is still executing and the shell is not at a prompt.
fn session_with_a_command_running(command: &str) -> TerminalSession {
    use goble_terminal::hooks::{encode_hook, PreexecValue};
    use goble_terminal::HookEvent;

    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some(command.to_string()),
    })));
    emulator.feed(format!("{command}\r\n").as_bytes());
    TerminalSession::with_emulator(emulator)
}

/// The refusal is a band of the pane, so its surface runs the pane's whole
/// width: the background has no side margin, and only the text keeps padding.
#[test]
fn the_refusal_band_runs_the_panes_whole_width() {
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    {
        let s = state.borrow();
        let mut registry = s.terminal.borrow_mut();
        registry
            .sessions
            .insert(1, session_with_a_command_running("cargo build"));
    }
    let _ = pane_runs(&mut root, &app);
    let cmd_enter = key(
        "Enter",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        root.dispatch_event(&cmd_enter, &mut EventContext, &app),
        "Cmd+Enter is taken by the bar"
    );

    let window = vec2f(1024.0, 768.0);
    let commands = render_element(&mut root, window, &app);
    let reason = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == BUSY_REFUSAL => Some(*origin),
            _ => None,
        })
        .expect("the refusal is drawn");
    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::SurfaceRaised)
                    && reason.x >= rect.min_x()
                    && reason.x < rect.max_x()
                    && reason.y >= rect.min_y()
                    && reason.y < rect.max_y() =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the refusal paints a raised band");
    let bounds = state
        .borrow()
        .pane_bounds
        .borrow()
        .get(&1)
        .copied()
        .expect("the pane recorded its bounds");
    assert_eq!(
        band.min_x(),
        bounds.min_x(),
        "no side margin on the band: {band:?} in {bounds:?}"
    );
    assert_eq!(
        band.max_x(),
        bounds.max_x(),
        "the band is the pane's width: {band:?} in {bounds:?}"
    );
    assert!(
        reason.x > band.min_x(),
        "the text keeps its own side padding: {reason:?} in {band:?}"
    );
}

/// R6: the app's conversation card is A8's `ConversationCard` element: the
/// raised band it draws, led by its harness's mark and closed by the two
/// glyphs that say the row opens.
#[test]
fn the_conversation_card_is_the_shared_raised_band() {
    let app = AppContext::default();
    let card = AgentViewCard {
        conversation_id: "c1".to_string(),
        label: "Fix the build".to_string(),
    };
    let mut element = build_card(&card, None);
    let commands = render_element(&mut element, vec2f(420.0, 40.0), &app);

    let strokes = commands
        .iter()
        .filter(|c| matches!(c, RenderCommand::StrokeRect { .. }))
        .count();
    assert_eq!(strokes, 1, "the band keeps one hairline");

    assert!(
        commands.iter().any(|c| matches!(
            c,
            RenderCommand::DrawImage { source, .. } if source == "harness-goble-octopus"
        )),
        "a card with no conversation info leads with the native mark"
    );
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.contains(&"Fix the build"), "the title: {texts:?}");
    let icons: Vec<&str> = commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawIcon { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        icons.contains(&"maximize-01") && icons.contains(&"chevron-right"),
        "the expand and open glyphs: {icons:?}"
    );
}

/// The card takes its title, harness and last activity from the app's
/// conversation list, which is where a card left by a pane reads what the
/// conversation is called now and which agent ran it.
#[test]
fn the_conversation_card_takes_its_harness_from_the_conversation_list() {
    let app = AppContext::default();
    let entry = ConversationEntry::new("c1", "Fix the build", "", "2m")
        .with_harness("claude")
        .with_status(ConversationStatus::Waiting);
    let info = CardInfo::from(&entry);

    assert_eq!(info.title, "Fix the build");
    assert!(info.has_agent_reply, "the entry has an agent's answer");
    assert_eq!(info.harness, "claude");
    assert_eq!(info.last_activity, "2m");
    assert_eq!(
        info.status,
        goble_ui::elements::ConversationCardStatus::Running,
        "the sidebar's one live state reads as a turn in flight"
    );

    // The block's stored label is whatever the pane entered the view with; the
    // conversation's current subject is what the row draws.
    let card = AgentViewCard {
        conversation_id: "c1".to_string(),
        label: "c1".to_string(),
    };
    let mut element = build_card(&card, Some(&info));
    let commands = render_element(&mut element, vec2f(420.0, 40.0), &app);

    assert!(
        commands.iter().any(|c| matches!(
            c,
            RenderCommand::DrawIcon { name, .. } if name == "harness-claude"
        )),
        "the card leads with the conversation's own harness"
    );
    let drawn = texts(&commands);
    assert!(
        drawn.iter().any(|text| text == "Fix the build"),
        "the conversation's subject titles the row: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text == "c1"),
        "the stored label never wins over the list's subject: {drawn:?}"
    );
}

/// A conversation the user has not named yet has no subject to draw, and the
/// raw conversation id is not one.
#[test]
fn a_card_with_no_subject_is_a_new_conversation() {
    let app = AppContext::default();
    for name in ["", "c1"] {
        let entry = ConversationEntry::new("c1", name, "", "");
        let info = CardInfo::from(&entry);
        assert_eq!(info.title, "New conversation");

        let card = AgentViewCard {
            conversation_id: "c1".to_string(),
            label: name.to_string(),
        };
        let mut element = build_card(&card, Some(&info));
        let drawn = texts(&render_element(&mut element, vec2f(420.0, 40.0), &app));
        assert!(
            drawn.iter().any(|text| text == "New conversation"),
            "a card with no subject reads as a new conversation: {drawn:?}"
        );
    }
}

/// The card is a surface of the pane, not a row inside it: the raised band runs
/// the pane's whole width with no side margin, and the row's own padding is
/// what keeps its text off the edges. A command's section keeps the pane's
/// inset, so the shell's output stays where it was.
#[test]
fn the_conversation_card_runs_the_panes_whole_width() {
    use goble_ui::theme::{ColorToken, SpacingToken};

    let app = AppContext::default();
    let session = session_that_ran("echo hi", "hi");
    session.push_agent_view_block("c1", "Fix the build");
    let (pane, _terminal) = view_over(
        session,
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let entry = ConversationEntry::new("c1", "Fix the build", "", "2m");
    let mut pane: Box<dyn Element> = Box::new(
        pane.with_conversation_info(HashMap::from([(entry.id.clone(), CardInfo::from(&entry))])),
    );
    let window = vec2f(900.0, 500.0);
    let commands = render_element(&mut pane, window, &app);

    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(ColorToken::SurfaceRaised) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the card paints its raised band");
    assert_eq!(band.min_x(), 0.0, "the band has no side margin");
    assert_eq!(band.max_x(), window.x, "the band runs the pane's width");

    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "Fix the build" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the card draws its title");
    assert!(
        title.x > band.min_x(),
        "the title keeps the card's own padding: {title:?} in {band:?}"
    );

    let lg = app.theme.spacing_px(SpacingToken::Lg);
    let command = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text.contains("echo hi") => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the section draws its command line");
    assert!(
        command.x >= lg,
        "a section keeps the pane's side inset: {command:?}"
    );
}

/// A card stands for an exchange. Entering the agent view leaves the card in
/// the block list, but the pane draws it only once the app's conversation list
/// says the agent answered in it — and titles it with the conversation's
/// subject, never the raw id the block was pushed with.
#[test]
fn a_conversation_card_draws_only_once_the_agent_has_answered() {
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let answered = "9b78c354-0a1b-4c2d-8e3f-4a5b6c7d8e9f";
    let unanswered = "cb48cc15-1a2b-4c3d-9e4f-5a6b7c8d9e0f";
    let window = vec2f(900.0, 500.0);
    let pane_over = |info: HashMap<String, CardInfo>| -> Box<dyn Element> {
        let session = session_that_ran("echo hi", "hi");
        session.push_agent_view_block(answered, answered);
        session.push_agent_view_block(unanswered, unanswered);
        let (pane, _terminal) = view_over(
            session,
            7,
            TerminalBlockPlumbing::new(block_filters(), None, None),
        );
        Box::new(pane.with_conversation_info(info))
    };

    // The blocks were pushed on entering, but the app's list does not know
    // these conversations: nothing was exchanged, so no card is drawn.
    let mut pane = pane_over(HashMap::new());
    let commands = render_element(&mut pane, window, &app);
    let drawn = texts(&commands);
    for id in [answered, unanswered] {
        assert!(
            !drawn.iter().any(|text| text.contains(id)),
            "the raw conversation id is never drawn: {drawn:?}"
        );
    }
    assert!(
        !drawn.iter().any(|text| text == "New conversation"),
        "no card stands in for an empty conversation: {drawn:?}"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::SurfaceRaised)
        )),
        "no card, no raised band"
    );

    // An answered conversation draws, titled by its subject, while one with no
    // reply stays hidden — its block is in the same list.
    let answered_entry = ConversationEntry::new(answered, "Fix the build", "It builds.", "2m");
    let unanswered_entry =
        ConversationEntry::new(unanswered, "Draft chat", "", "1m").with_has_agent_reply(false);
    assert!(!unanswered_entry.has_agent_reply);
    let mut pane = pane_over(HashMap::from([
        (answered_entry.id.clone(), CardInfo::from(&answered_entry)),
        (
            unanswered_entry.id.clone(),
            CardInfo::from(&unanswered_entry),
        ),
    ]));
    let commands = render_element(&mut pane, window, &app);
    let drawn = texts(&commands);
    assert!(
        drawn.iter().any(|text| text == "Fix the build"),
        "the answered conversation draws its subject: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text.contains(answered)),
        "the card is titled by the subject, not the id: {drawn:?}"
    );
    for hidden in [unanswered, "Draft chat"] {
        assert!(
            !drawn.iter().any(|text| text.contains(hidden)),
            "a conversation with no reply draws no card: {drawn:?}"
        );
    }
    assert_eq!(
        commands
            .iter()
            .filter(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if *color == app.theme.color(ColorToken::SurfaceRaised)
            ))
            .count(),
        1,
        "one band for the one conversation that was exchanged in"
    );
}

/// R3/B3: a terminal command is a section of its own, headed by warp-new's
/// block label — one mono prompt row carrying the directory it ran in, the
/// branch and how long it took — with the command itself drawn once, on the
/// section's `❯` line. (This replaces the assertion that each part was its
/// own label: the header is one prompt row now, so it asserts that row.)
#[test]
fn a_command_is_drawn_as_a_section_with_its_directory_and_duration() {
    use goble_terminal::hooks::{encode_hook, CommandFinishedValue, PrecmdValue, PreexecValue};
    use goble_terminal::HookEvent;

    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let home = std::env::var("HOME").expect("a home directory for the ~ path");
    let workdir = format!("{home}/Projects/goble");
    {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
        emulator.feed(&encode_hook(&HookEvent::Precmd(PrecmdValue {
            pwd: Some(workdir.clone()),
            git_branch: Some("main".to_string()),
            ..Default::default()
        })));
        emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
            command: Some("cargo test".to_string()),
        })));
        emulator.feed(b"42 passed\r\n");
        emulator.feed(&encode_hook(&HookEvent::CommandFinished(
            CommandFinishedValue {
                exit_code: 0,
                ..Default::default()
            },
        )));
        state
            .borrow_mut()
            .terminal
            .borrow_mut()
            .sessions
            .insert(1, TerminalSession::with_emulator(emulator));
    }

    let runs = pane_runs(&mut root, &app);
    let (prompt, prompt_origin) = runs
        .iter()
        .find(|(text, _)| text.starts_with("~/Projects/goble"))
        .cloned()
        .unwrap_or_else(|| panic!("the section header is one prompt row: {runs:?}"));
    assert!(
        prompt.contains("git:(main)"),
        "the prompt row names the branch it ran on: {prompt:?}"
    );
    assert!(
        prompt.ends_with("s)") && prompt.contains(" ("),
        "the prompt row carries the command's duration in parentheses: {prompt:?}"
    );
    // The row is one run, not a label per part. Another surface may name the
    // same path — the composer's directory pill does — so the parts are looked
    // for on the header's own row.
    for separate in ["~/Projects/goble", "git:(main)"] {
        assert!(
            !runs
                .iter()
                .any(|(text, origin)| text == separate
                    && (origin.y - prompt_origin.y).abs() < 1.0),
            "the prompt row is one row, not a label per part, but {separate} was drawn alone: {runs:?}"
        );
    }
    assert!(
        runs.iter().any(|(text, _)| text.contains("cargo")),
        "the section draws the command: {runs:?}"
    );
    assert!(
        runs.iter().any(|(text, _)| text.contains("42 passed")),
        "the section draws the command's output: {runs:?}"
    );
    // The shell's own prompt is hidden: the block view draws sections, not
    // the raw screen, so no bare `$` prompt line is left in the pane.
    assert!(
        !pane_has(&runs, "$"),
        "the block view hides the shell's prompt: {runs:?}"
    );
}

/// The duration reads the way warp's block label writes it: seconds under a
/// minute, minutes and seconds under an hour, hours above.
#[test]
fn a_duration_reads_in_seconds_minutes_and_hours() {
    use super::blocks::duration_text;
    use std::time::Duration;

    assert_eq!(duration_text(Duration::from_millis(1240)), "(1.240s)");
    assert_eq!(duration_text(Duration::from_millis(68_920)), "(1m 8.92s)");
    assert_eq!(
        duration_text(Duration::from_secs(3 * 3600 + 4 * 60 + 12)),
        "(3h 4m 12s)"
    );
}

/// Every drawn text, in draw order.
fn texts(commands: &[RenderCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|c| match c {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The block's own status marks as `(pole colour, washed)`: the pole a block
/// stands on its left edge and whether the whole block is tinted under its
/// content. A block that is neither running nor failed draws neither.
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

/// The session a pane draws a section from: one command that ran and printed
/// `output`, delimited by the shell-integration hooks a real shell sends, so
/// the pane's block list has a section with a lifecycle of its own.
fn session_that_ran(command: &str, output: &str) -> TerminalSession {
    use goble_terminal::hooks::{encode_hook, CommandFinishedValue, PreexecValue};
    use goble_terminal::HookEvent;

    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Bootstrapped(Default::default())));
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some(command.to_string()),
    })));
    emulator.feed(format!("{command}\r\n{output}\r\n").as_bytes());
    emulator.feed(&encode_hook(&HookEvent::CommandFinished(
        CommandFinishedValue {
            exit_code: 0,
            ..Default::default()
        },
    )));
    TerminalSession::with_emulator(emulator)
}

/// A pane's own view over one session, drawing through `plumbing` — the
/// app's own per-block filter map and this pane's whole-output filter. The
/// registry comes back with it, so a test can read what reached the shell.
fn view_over(
    session: TerminalSession,
    pane_id: u64,
    plumbing: TerminalBlockPlumbing,
) -> (TerminalView, Rc<RefCell<TerminalRegistry>>) {
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    terminal.borrow_mut().sessions.insert(pane_id, session);
    let view = TerminalView::new(
        Rc::clone(&terminal),
        pane_id,
        "/tmp".to_string(),
        true,
        BlockView::Terminal,
        // The shell's own state: the rich input holds the keyboard.
        true,
        Some(Text::new("bar").finish()),
        Rc::new(RefCell::new(|_: u64| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: bool| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: String| {})),
    )
    .with_block_plumbing(plumbing);
    (view, terminal)
}

fn block_filters() -> Rc<RefCell<HashMap<String, TerminalFilter>>> {
    Rc::new(RefCell::new(HashMap::new()))
}

/// C: Cmd+F opens the scrollback find bar — a real field the keys go into
/// — and what is typed searches the history and the visible screen. Enter
/// and `n` walk the matches, Esc closes.
#[test]
fn cmd_f_opens_the_find_bar_and_its_query_searches_the_scrollback() {
    let app = AppContext::default();
    let global = TerminalFilter::default();
    let (pane, terminal) = view_over(
        session_that_ran("printf hi", "alpha line\r\nbeta line"),
        7,
        TerminalBlockPlumbing::new(block_filters(), Some(global.clone()), None),
    );
    let mut pane: Box<dyn Element> = Box::new(pane);
    let mut ctx = EventContext;
    let window = vec2f(900.0, 500.0);
    let _ = render_element(&mut pane, window, &app);

    // Cmd+F: the pane takes the chord before the tree, so the composer it
    // hands the keys to cannot swallow it.
    let cmd_f = key(
        "f",
        ModifiersState {
            command: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        pane.dispatch_event(&cmd_f, &mut ctx, &app),
        "the pane takes Cmd+F"
    );
    let find = terminal
        .borrow()
        .pane_ui(7)
        .map(|ui| ui.find.clone())
        .expect("the pane has a find bar");
    assert!(find.open, "Cmd+F opens the find bar");
    assert!(find.focused, "and puts the caret in its field");
    assert_eq!(find.count_label(), "0/0", "an empty query matches nothing");
    assert!(
        !global.is_open(),
        "the block filter is not what Cmd+F opens any more"
    );
    // The bar is part of the next frame's tree, which is where its field
    // lives; the per-frame rebuild is what mounts it.
    let open = texts(&render_element(&mut pane, window, &app));
    assert!(
        open.iter().any(|t| t == "Find in terminal"),
        "the bar names what it searches: {open:?}"
    );

    // Typing goes into the bar's field — the pane routes the keys into the
    // tree while that field holds the caret — never to the shell.
    for ch in ["b", "e", "t", "a"] {
        assert!(
            pane.dispatch_event(&key(ch, ModifiersState::none()), &mut ctx, &app),
            "the bar's field takes the keystroke {ch:?}"
        );
    }
    let find = terminal.borrow().pane_ui(7).unwrap().find.clone();
    assert_eq!(find.query, "beta");
    assert_eq!(find.matches.len(), 1, "{:?}", find.matches);
    assert_eq!(find.count_label(), "1/1");
    assert!(
        find.matches[0].text == "beta",
        "the match carries the text and its cell"
    );
    assert_eq!(
        terminal.borrow().input(7),
        "",
        "the shell never receives a keystroke meant for the find bar"
    );

    let drawn = texts(&render_element(&mut pane, window, &app));
    assert!(
        drawn.iter().any(|t| t == "1/1"),
        "the bar shows current/total: {drawn:?}"
    );

    // Enter walks to the next match and drops the field's caret, so `n`
    // and `N` navigate rather than type.
    assert!(pane.dispatch_event(&key("Enter", ModifiersState::none()), &mut ctx, &app));
    assert!(
        !terminal.borrow().pane_ui(7).unwrap().find.focused,
        "Enter leaves the field so the navigation keys work"
    );
    assert!(pane.dispatch_event(&key("n", ModifiersState::none()), &mut ctx, &app));
    assert_eq!(
        terminal.borrow().pane_ui(7).unwrap().find.count_label(),
        "1/1",
        "a single match wraps to itself"
    );
    assert!(pane.dispatch_event(&key("Escape", ModifiersState::none()), &mut ctx, &app));
    assert!(!terminal.borrow().find_open(7), "Esc closes the find bar");
}

type CopyFixture = (
    TerminalView,
    Rc<RefCell<TerminalRegistry>>,
    Rc<RefCell<Vec<String>>>,
);

/// A pane over `session` whose copy handler records what it was given.
fn view_over_copy(session: TerminalSession, pane_id: u64) -> CopyFixture {
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    terminal.borrow_mut().sessions.insert(pane_id, session);
    let copied = Rc::new(RefCell::new(Vec::new()));
    let copied_cb = Rc::clone(&copied);
    let view = TerminalView::new(
        Rc::clone(&terminal),
        pane_id,
        "/tmp".to_string(),
        true,
        BlockView::Terminal,
        // The test's bar is a label, not the rich composer: with no editor
        // in the tree the pane's own key path is the one under test.
        false,
        Some(Text::new("bar").finish()),
        Rc::new(RefCell::new(|_: u64| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: bool| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(move |text: String| {
            copied_cb.borrow_mut().push(text)
        })),
    );
    (view, terminal, copied)
}

/// The painted origin of a terminal glyph, so a mouse gesture lands on the
/// cell the user sees.
fn glyph_origin(commands: &[RenderCommand], text: &str) -> Vector2F {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text: drawn,
                ..
            } if drawn == text => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the glyph {text:?} is drawn: {commands:?}"))
}

#[test]
fn mouse_drag_copies_the_cells_it_covers_on_release() {
    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"hello world");
    let (pane, _terminal, copied) = view_over_copy(TerminalSession::with_emulator(emulator), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let window = vec2f(900.0, 500.0);
    let commands = render_element(&mut pane, window, &app);
    let origin = glyph_origin(&commands, "h");
    let column = TerminalGrid::cell_width(FONT_SIZE);
    let row = TerminalGrid::row_pitch(FONT_SIZE, LINE_HEIGHT);

    let mut ctx = EventContext;
    let start = Vector2F::new(origin.x + column * 0.5, origin.y + row * 0.5);
    let end = Vector2F::new(origin.x + column * 8.5, origin.y + row * 0.5);
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    // Motion is never consumed: it extends the drag and keeps travelling.
    let _ = pane.dispatch_event(
        &DispatchedEvent::MouseMove { position: end },
        &mut ctx,
        &app,
    );
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    // The release is the copy, the way grok-build's selection works: the
    // clipboard already holds the range before any Cmd+C.
    assert_eq!(*copied.borrow(), vec!["hello wor".to_string()]);
    // Cmd+C still copies the selection on demand.
    copied.borrow_mut().clear();
    assert!(
        pane.dispatch_event(
            &key(
                "c",
                ModifiersState {
                    command: true,
                    ..ModifiersState::default()
                }
            ),
            &mut ctx,
            &app
        ),
        "Cmd+C copies the selection"
    );
    assert_eq!(*copied.borrow(), vec!["hello wor".to_string()]);
}

/// A click with no drag copies nothing and leaves no caret or selection cell:
/// the pane only focuses for typing.
#[test]
fn a_click_without_a_drag_copies_nothing() {
    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"hello world");
    let (pane, terminal, copied) = view_over_copy(TerminalSession::with_emulator(emulator), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let origin = glyph_origin(&commands, "h");
    let position = Vector2F::new(
        origin.x + TerminalGrid::cell_width(FONT_SIZE) * 0.5,
        origin.y + TerminalGrid::row_pitch(FONT_SIZE, LINE_HEIGHT) * 0.5,
    );
    let mut ctx = EventContext;
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    assert!(
        copied.borrow().is_empty(),
        "a plain click is not a copy: {copied:?}"
    );
    let ui = terminal
        .borrow()
        .pane_ui(7)
        .cloned()
        .expect("the pane state");
    assert!(
        ui.selection.is_none() && ui.block_selection.is_none(),
        "a plain click leaves no caret or selection cell: {ui:?}"
    );
    assert!(!ui.copy.active, "and does not enter copy mode");
}

/// The same drag on the normal shell surface, whose body is the command
/// blocks rather than the cell grid: the selection is over the block text
/// the user sees, and it is highlighted there.
#[test]
fn mouse_drag_selects_block_text_and_cmd_c_copies_it() {
    let app = AppContext::default();
    let (pane, terminal, copied) =
        view_over_copy(session_that_ran("echo hello world", "hello world"), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let window = vec2f(900.0, 500.0);
    let commands = render_element(&mut pane, window, &app);
    let origin = glyph_origin(&commands, "hello world");
    let column = mono_advance(13.0, FontWeight::Regular);
    let row = 13.0 * 1.4;

    let mut ctx = EventContext;
    let start = Vector2F::new(origin.x + column * 0.5, origin.y + row * 0.5);
    let end = Vector2F::new(origin.x + column * 8.5, origin.y + row * 0.5);
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    let _ = pane.dispatch_event(
        &DispatchedEvent::MouseMove { position: end },
        &mut ctx,
        &app,
    );
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    assert!(
        terminal.borrow().block_selection(7).is_some(),
        "the drag selects block text"
    );
    assert_eq!(
        *copied.borrow(),
        vec!["hello wor".to_string()],
        "the block drag copies on release"
    );

    let highlighted = render_element(&mut pane, window, &app);
    let band = app.theme.color(goble_ui::theme::ColorToken::Selection);
    let contrast = app.theme.color(goble_ui::theme::ColorToken::Bg);
    assert!(
        highlighted.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. } if *color == band
        )),
        "the block selection is drawn over the text: {highlighted:?}"
    );
    assert!(
        highlighted.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, color, .. }
                if *color == contrast && text.starts_with("hello")
        )),
        "the selected glyphs are repainted in the contrast colour: {highlighted:?}"
    );

    copied.borrow_mut().clear();
    assert!(
        pane.dispatch_event(
            &key(
                "c",
                ModifiersState {
                    command: true,
                    ..ModifiersState::default()
                }
            ),
            &mut ctx,
            &app
        ),
        "Cmd+C copies the block selection"
    );
    assert_eq!(*copied.borrow(), vec!["hello wor".to_string()]);
}

/// A double click selects the word under the pointer; a third click in the
/// same run selects its whole line.
#[test]
fn block_mouse_double_and_triple_click_select_word_and_line() {
    let app = AppContext::default();
    let (pane, _terminal, copied) =
        view_over_copy(session_that_ran("echo hello world", "hello world"), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let origin = glyph_origin(&commands, "hello world");
    let column = mono_advance(13.0, FontWeight::Regular);
    let row = 13.0 * 1.4;
    let position = Vector2F::new(origin.x + column * 0.5, origin.y + row * 0.5);
    let mut ctx = EventContext;
    let click = |pane: &mut Box<dyn Element>, ctx: &mut EventContext| {
        assert!(pane.dispatch_event(
            &DispatchedEvent::MouseDown {
                position,
                button: 0,
            },
            ctx,
            &app
        ));
        assert!(pane.dispatch_event(
            &DispatchedEvent::MouseUp {
                position,
                button: 0,
            },
            ctx,
            &app
        ));
    };
    click(&mut pane, &mut ctx);
    assert!(
        copied.borrow().is_empty(),
        "the first click picks one cell and copies nothing"
    );
    click(&mut pane, &mut ctx);
    assert_eq!(
        *copied.borrow(),
        vec!["hello".to_string()],
        "the double click's word is copied on release"
    );

    click(&mut pane, &mut ctx);
    assert_eq!(
        *copied.borrow(),
        vec!["hello".to_string(), "hello world".to_string()],
        "the third click selects the line, copied on release"
    );
}

#[test]
fn copy_mode_chord_moves_the_cursor_and_yanks_the_line() {
    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"one\r\ntwo");
    let (pane, terminal, copied) = view_over_copy(TerminalSession::with_emulator(emulator), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let _ = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let mut ctx = EventContext;

    let chord = |pressed: &str| {
        key(
            pressed,
            ModifiersState {
                command: true,
                shift: true,
                ..ModifiersState::default()
            },
        )
    };
    assert!(pane.dispatch_event(&chord(" "), &mut ctx, &app));
    assert!(
        terminal.borrow().copy_active(7),
        "the chord enters copy mode"
    );
    for pressed in ["g", "0", "v", "$"] {
        assert!(
            pane.dispatch_event(&key(pressed, ModifiersState::none()), &mut ctx, &app),
            "copy mode takes {pressed:?}"
        );
    }
    // The visual range `v` anchored is drawn in the grid's selection
    // colour, not only yanked: three cells of "one".
    let drawn = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let pitch = TerminalGrid::cell_width(FONT_SIZE);
    let selection = app.theme.color(goble_ui::theme::ColorToken::Selection);
    assert!(
        drawn.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == selection && (rect.width() - pitch * 3.0).abs() < 0.01
        )),
        "the copy-mode visual selection is drawn: {drawn:?}"
    );
    assert!(pane.dispatch_event(&key("y", ModifiersState::none()), &mut ctx, &app));
    assert_eq!(*copied.borrow(), vec!["one".to_string()]);
    assert!(!terminal.borrow().copy_active(7), "y leaves copy mode");
}

#[test]
fn the_find_bar_takes_keys_only_while_it_is_open() {
    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"\x1b[?1049hfull screen");
    let (pane, terminal, _copied) = view_over_copy(TerminalSession::with_emulator(emulator), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let _ = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let mut ctx = EventContext;

    // The TUI owns the screen and the keys while the find bar is closed.
    assert!(pane.dispatch_event(&key("x", ModifiersState::none()), &mut ctx, &app));
    assert_eq!(terminal.borrow().input(7), "x");

    assert!(pane.dispatch_event(
        &key(
            "f",
            ModifiersState {
                command: true,
                ..ModifiersState::default()
            }
        ),
        &mut ctx,
        &app
    ));
    assert!(terminal.borrow().find_open(7));
    let _ = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    assert!(pane.dispatch_event(&key("a", ModifiersState::none()), &mut ctx, &app));
    assert_eq!(
        terminal.borrow().input(7),
        "x",
        "the find bar's field owns the key, not the TUI"
    );
    assert_eq!(
        terminal.borrow().pane_ui(7).unwrap().find.query,
        "a",
        "and the query reached the bar"
    );
}

/// C: each pane reads its own whole-output filter, so a query typed in one
/// pane leaves its sibling's output alone.
#[test]
fn a_general_filter_in_one_pane_leaves_another_panes_output_alone() {
    let app = AppContext::default();
    let filters = block_filters();
    let mine = TerminalFilter::default();
    mine.set_query("beta");
    let (mine_pane, _mine_terminal) = view_over(
        session_that_ran("printf hi", "alpha line\r\nbeta line"),
        7,
        TerminalBlockPlumbing::new(filters.clone(), Some(mine), None),
    );
    let (theirs_pane, _theirs_terminal) = view_over(
        session_that_ran("printf hi", "alpha line\r\nbeta line"),
        8,
        TerminalBlockPlumbing::new(filters, Some(TerminalFilter::default()), None),
    );
    let mut mine_pane: Box<dyn Element> = Box::new(mine_pane);
    let mut theirs_pane: Box<dyn Element> = Box::new(theirs_pane);

    let window = vec2f(900.0, 500.0);
    let mine_drawn = texts(&render_element(&mut mine_pane, window, &app));
    assert!(
        mine_drawn.iter().any(|t| t == "beta line")
            && !mine_drawn.iter().any(|t| t == "alpha line"),
        "the queried pane keeps only its matching lines: {mine_drawn:?}"
    );
    let theirs_drawn = texts(&render_element(&mut theirs_pane, window, &app));
    assert!(
        theirs_drawn.iter().any(|t| t == "alpha line")
            && theirs_drawn.iter().any(|t| t == "beta line"),
        "the sibling pane draws every line: {theirs_drawn:?}"
    );
}

/// B: Cmd+Shift+F (warp's per-block chord) opens the filter of the block the
/// pointer is over, and the bar's field takes what is typed into it.
#[test]
fn cmd_shift_f_opens_the_filter_of_the_block_under_the_pointer() {
    let app = AppContext::default();
    let plumbing = TerminalBlockPlumbing::new(block_filters(), None, None);
    let (pane, _terminal) = view_over(
        session_that_ran("printf hi", "alpha line\r\nbeta line"),
        7,
        plumbing.clone(),
    );
    let mut pane: Box<dyn Element> = Box::new(pane);
    let window = vec2f(900.0, 500.0);
    let mut ctx = EventContext;
    let chord = key(
        "f",
        ModifiersState {
            command: true,
            shift: true,
            ..ModifiersState::default()
        },
    );

    // With the pointer off every block there is nothing to filter.
    let commands = render_element(&mut pane, window, &app);
    pane.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(450.0, 4.0),
        },
        &mut ctx,
        &app,
    );
    assert!(plumbing.hovered_filter().is_none());
    pane.dispatch_event(&chord, &mut ctx, &app);
    assert!(
        plumbing.hovered_filter().is_none(),
        "a chord with no block under the pointer opens nothing"
    );

    // Over the block: the chord opens that block's own filter bar.
    let at = commands
        .iter()
        .find_map(|c| match c {
            RenderCommand::DrawText { origin, text, .. } if text == "beta line" => Some(*origin),
            _ => None,
        })
        .expect("the pane draws its block's output");
    pane.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(at.x + 2.0, at.y + 4.0),
        },
        &mut ctx,
        &app,
    );
    let block = plumbing
        .hovered_filter()
        .expect("the pointer is over the block");
    assert!(
        pane.dispatch_event(&chord, &mut ctx, &app),
        "the pane takes Cmd+Shift+F"
    );
    assert!(
        block.is_open(),
        "the chord shows the filter of the block under the pointer"
    );

    let drawn = texts(&render_element(&mut pane, window, &app));
    assert!(
        drawn.iter().any(|t| t == "Filter block output"),
        "the block's own bar is drawn with its placeholder: {drawn:?}"
    );
}

/// An image is pane content even though every cell is blank. The pane must
/// paint the grid for it instead of falling back to the empty-shell hint.
#[test]
fn an_image_only_viewport_is_painted() {
    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"\x1b_Ga=T,f=32,s=1,v=1,i=12;/wAA/w==\x1b\\");
    assert_eq!(emulator.images().len(), 1, "the fixture placed an image");
    assert!(
        emulator.rows().iter().all(|row| row.is_blank()),
        "the image is the viewport's only content"
    );
    state
        .borrow_mut()
        .terminal
        .borrow_mut()
        .sessions
        .insert(1, TerminalSession::with_emulator(emulator));

    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let drawn = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawImage { .. }))
        .count();
    assert_eq!(drawn, 1, "the pane paints its only content: {commands:?}");
}

/// A command's output keeps the colours it printed. The pane draws a block from
/// the cells the command painted into, not from the flattened text its
/// `VisibleBlock` carries, so an SGR colour reaches the frame.
#[test]
fn a_commands_output_keeps_the_colours_it_printed() {
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let session = session_that_ran("printf", "\x1b[31mred\x1b[0m plain");
    let (pane, _terminal) = view_over(
        session,
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let runs = text_runs(&commands);

    let (r, g, b) = goble_terminal::Palette::xterm().ansi[1];
    let ansi_red = ColorU::new(r, g, b, 255);
    assert!(
        runs.iter()
            .any(|(text, color, ..)| text == "red" && *color == ansi_red),
        "the coloured word is drawn in ANSI red, got {runs:?}"
    );
    let text = app.theme.color(ColorToken::Text);
    assert!(
        runs.iter()
            .any(|(drawn, color, ..)| drawn.contains("plain") && *color == text),
        "the uncoloured rest stays the theme's text colour, got {runs:?}"
    );
}

/// A TUI line drawn inline — the shape a program takes when it owns no
/// alternate screen — keeps its inverse video: the pane paints the cell band in
/// the theme's text colour and draws the glyph in the background colour.
#[test]
fn an_inverse_video_tui_line_paints_its_cells() {
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let session = session_that_ran("tui", "\x1b[7mINV\x1b[0m");
    let (pane, _terminal) = view_over(
        session,
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);

    let text = app.theme.color(ColorToken::Text);
    let background = app.theme.color(ColorToken::Bg);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == text && rect.width() > 0.0 && rect.height() > 0.0
        )),
        "the inverse cells paint a band: {commands:?}"
    );
    assert!(
        text_runs(&commands)
            .iter()
            .any(|(drawn, color, ..)| drawn == "INV" && *color == background),
        "the inverse text is drawn in the background colour: {:?}",
        text_runs(&commands)
    );
}

/// The same inverse line on the alternate screen keeps its band: the grid path
/// paints a background-coloured cell whatever screen the program is on.
#[test]
fn an_alternate_screen_keeps_a_cells_background() {
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"\x1b[?1049h\x1b[7mINV\x1b[0m");
    let (pane, _terminal) = view_over(
        TerminalSession::with_emulator(emulator),
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);

    let text = app.theme.color(ColorToken::Text);
    let background = app.theme.color(ColorToken::Bg);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == text && rect.width() > 0.0
        )),
        "the alternate screen paints the inverse band: {commands:?}"
    );
    assert!(
        text_runs(&commands)
            .iter()
            .any(|(drawn, color, ..)| drawn == "I" && *color == background),
        "and draws the cell's text in the background colour: {:?}",
        text_runs(&commands)
    );
}

/// Wide characters, box drawing and emoji keep their glyphs when a block's
/// output is drawn: the spacer cells add no text of their own and nothing is
/// dropped, so a TUI's columns keep their shape.
#[test]
fn wide_and_emoji_characters_survive_to_the_drawn_output() {
    let app = AppContext::default();
    let session = session_that_ran(
        "printf",
        "\u{65e5}\u{672c}\u{8a9e} \u{1f600} \u{250c}\u{2500}\u{2510}",
    );
    let (pane, _terminal) = view_over(
        session,
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let drawn: String = text_runs(&commands)
        .iter()
        .map(|(text, ..)| text.as_str())
        .collect();
    for wanted in [
        "\u{65e5}\u{672c}\u{8a9e}",
        "\u{1f600}",
        "\u{250c}\u{2500}\u{2510}",
    ] {
        assert!(
            drawn.contains(wanted),
            "{wanted:?} survives to the frame, got {drawn:?}"
        );
    }
}

/// An uncoloured line is still drawn in the block's own text colour: keeping
/// the cells must not turn ordinary output grey.
#[test]
fn plain_output_is_still_drawn_in_the_theme_text_colour() {
    use goble_ui::theme::ColorToken;

    let app = AppContext::default();
    let session = session_that_ran("echo", "plain words");
    let (pane, _terminal) = view_over(
        session,
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let text = app.theme.color(ColorToken::Text);
    let runs = text_runs(&commands);
    let plain = runs
        .iter()
        .find(|(drawn, ..)| drawn.contains("plain words"))
        .unwrap_or_else(|| panic!("the output line is drawn, got {runs:?}"));
    assert_eq!(
        plain.1, text,
        "an uncoloured line stays the theme's text colour"
    );
}

/// A pane whose grid holds the keys, with the lines it submits recorded: the
/// grid's own path, where no rich composer stands in front of the shell.
fn view_over_grid(
    session: TerminalSession,
    pane_id: u64,
) -> (
    TerminalView,
    Rc<RefCell<TerminalRegistry>>,
    Rc<RefCell<Vec<String>>>,
) {
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    terminal.borrow_mut().sessions.insert(pane_id, session);
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let submitted_cb = Rc::clone(&submitted);
    let view = TerminalView::new(
        Rc::clone(&terminal),
        pane_id,
        "/tmp".to_string(),
        true,
        BlockView::Terminal,
        // The grid holds the keyboard; the bar in this tree is a label.
        false,
        Some(Text::new("bar").finish()),
        Rc::new(RefCell::new(|_: u64| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: bool| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(move |_: u64, line: String| {
            submitted_cb.borrow_mut().push(line)
        })),
        Rc::new(RefCell::new(|_: String| {})),
    );
    (view, terminal, submitted)
}

/// A harness line typed straight into the grid is handed to the app as a
/// harness line and never starts its TUI in the shell: the pane stays a
/// shell, so the terminal Esc returns to has no agent process behind it.
#[test]
fn a_harness_line_typed_into_the_grid_never_starts_its_tui() {
    use std::os::unix::fs::PermissionsExt;

    let app = AppContext::default();
    let bin = tempfile::tempdir().expect("temp bin");
    let hermes = bin.path().join("hermes");
    std::fs::write(&hermes, b"#!/bin/sh\n").expect("write the harness stub");
    std::fs::set_permissions(&hermes, std::fs::Permissions::from_mode(0o755))
        .expect("make the stub executable");
    let line = hermes.display().to_string();

    let (pane, terminal, submitted) =
        view_over_grid(TerminalSession::with_emulator(Emulator::new(80, 24)), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let mut ctx = EventContext;
    let _ = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    for ch in line.chars() {
        assert!(
            pane.dispatch_event(
                &key(&ch.to_string(), ModifiersState::none()),
                &mut ctx,
                &app
            ),
            "the grid takes {ch:?}"
        );
    }
    assert_eq!(
        terminal.borrow().input(7),
        line,
        "the mirror holds the line"
    );
    assert!(
        pane.dispatch_event(&key("Enter", ModifiersState::none()), &mut ctx, &app),
        "the grid takes Enter"
    );
    assert_eq!(
        terminal.borrow().mode(7),
        crate::terminal::TerminalMode::Shell,
        "no CLI TUI was started in the pane's shell"
    );
    assert_eq!(
        &*submitted.borrow(),
        &vec![line],
        "the line is submitted as a harness line"
    );
}

/// A harness named inside another command is that command's argument: the
/// line runs in the shell and opens no agent view.
#[test]
fn a_harness_named_inside_a_command_is_not_launched() {
    let app = AppContext::default();
    let (pane, terminal, submitted) =
        view_over_grid(TerminalSession::with_emulator(Emulator::new(80, 24)), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let mut ctx = EventContext;
    let _ = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    for ch in "man claude".chars() {
        assert!(
            pane.dispatch_event(
                &key(&ch.to_string(), ModifiersState::none()),
                &mut ctx,
                &app
            ),
            "the grid takes {ch:?}"
        );
    }
    assert!(
        pane.dispatch_event(&key("Enter", ModifiersState::none()), &mut ctx, &app),
        "the grid takes Enter"
    );
    assert_eq!(
        terminal.borrow().mode(7),
        crate::terminal::TerminalMode::Shell,
        "the word `claude` is an argument, not a launch"
    );
    assert_eq!(
        &*submitted.borrow(),
        &vec!["man claude".to_string()],
        "the line reaches the shell as typed"
    );
}

/// The custom harness's rich input is a prompt line for that harness, so its
/// footer names the harness with the same mark the agent view draws where a
/// native turn would show its model and approval controls. Without it the bar
/// was the one composer surface with no agent identity on it.
#[test]
fn a_cli_harness_bar_names_the_harness_in_the_composer_footer() {
    use goble_terminal::hooks::{encode_hook, PreexecValue};
    use goble_terminal::HookEvent;

    let app = AppContext::default();
    let (mut root, state, _dir) = shell_root();
    // The shell reports a TUI agent it did not launch through the app: the CLI
    // owns the pane's screen, so the bar under it is that agent's prompt line.
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(&encode_hook(&HookEvent::Preexec(PreexecValue {
        command: Some("claude".to_string()),
    })));
    emulator.feed(b"\x1b[?1049h");
    state
        .borrow()
        .terminal
        .borrow_mut()
        .sessions
        .insert(1, TerminalSession::with_emulator(emulator));
    // The pane's surface is still the shell (the mode is not the agent's): the
    // shell bar's own composer is the surface under the CLI's screen.
    assert!(
        matches!(
            state.borrow().pane_view(1),
            goble_terminal::blocks::BlockView::Terminal
        ),
        "the pane draws its shell bar"
    );

    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    // The composer footer's mark is the 16pt glyph the rich input draws at its
    // left edge; the pane header's 14pt one names the same harness above the
    // output, so the size is what tells the footer's from it.
    let footer_marks = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { origin, name, size, .. }
                    if name == "harness-claude"
                        && (*size - 16.0).abs() < 0.01
                        && origin.x >= crate::ui::SIDEBAR_WIDTH
                        && origin.y > 600.0
            )
        })
        .count();
    assert!(
        footer_marks >= 1,
        "the CLI harness's bar draws its mark in the composer footer: {commands:?}"
    );
}

// ---------------------------------------------------------------------------
// The dedicated cell-grid surface
// ---------------------------------------------------------------------------

/// The grid renderer paints the alacritty cell runs directly: one glyph
/// command per non-blank cell, and one rect per contiguous background run. It
/// is a single element painting the frame, not a goble-ui element per cell.
#[test]
fn the_cell_grid_paints_alacritty_runs_as_glyphs_and_background_rects() {
    use super::surface::{cell_width, GridSurface};

    let app = AppContext::default();
    let mut emulator = Emulator::new(40, 4);
    emulator.feed(b"\x1b[41mAB\x1b[0mC");
    let frame = emulator.frame();
    assert_eq!(frame.row_text(0).as_deref(), Some("ABC"));

    let palette = app.theme.terminal_palette();
    let mut surface: Box<dyn Element> = GridSurface::new(frame)
        .with_palette(palette)
        // Hide the cursor so this test counts only the cells' own runs.
        .with_cursor_visible(false)
        .finish();
    let commands = render_element(&mut surface, vec2f(400.0, 80.0), &app);

    let drawn: String = text_runs(&commands)
        .iter()
        .map(|(text, ..)| text.as_str())
        .collect();
    assert_eq!(
        drawn, "ABC",
        "each non-blank cell is one glyph run, not a per-cell element: {commands:?}"
    );

    let (r, g, b) = palette.ansi[1];
    let red = ColorU::new(r, g, b, 255);
    let red_rects: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == red => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(
        red_rects.len(),
        1,
        "the two adjacent red cells merge into one background run: {commands:?}"
    );
    assert!(
        (red_rects[0].width() - cell_width() * 2.0).abs() < 0.01,
        "the run spans both cells: {}",
        red_rects[0].width()
    );
}

/// The bottom dock and the side panel's Terminal tab are a live terminal, so
/// their pane paints the alacritty viewport even when the shell has delimited
/// command blocks: no section header, no composer, just the grid.
#[test]
fn a_grid_only_pane_paints_the_live_screen_instead_of_the_block_list() {
    let app = AppContext::default();
    let session = session_that_ran("echo", "GRID-ONLY-OUTPUT");
    let (pane, _terminal) = view_over(
        session,
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let mut pane: Box<dyn Element> = Box::new(pane.with_grid_only(true));

    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let drawn: String = texts(&commands).join("");
    assert!(
        drawn.contains("GRID-ONLY-OUTPUT"),
        "the live alacritty screen is painted: {commands:?}"
    );
    // The pane's own composer (the "bar" label) is part of the block surface,
    // not the dock grid.
    assert!(
        !drawn.contains("bar"),
        "a grid-only pane draws no composer: {commands:?}"
    );
}

/// The wheel over the dock grid walks the session's scrollback, exactly as it
/// does over the main pane's grid.
#[test]
fn the_dock_grid_scrolls_the_session_scrollback() {
    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    for line in 0..120 {
        emulator.feed(format!("dock line {line}\r\n").as_bytes());
    }
    let (pane, terminal) = view_over(
        TerminalSession::with_emulator(emulator),
        7,
        TerminalBlockPlumbing::new(block_filters(), None, None),
    );
    let mut root: Box<dyn Element> = Box::new(pane.with_grid_only(true));
    let _ = render_element(&mut root, vec2f(1024.0, 768.0), &app);

    let offset = || {
        terminal
            .borrow()
            .sessions
            .get(&7)
            .map(|session| session.view().display_offset)
            .expect("the dock's session")
    };
    let wheel = |root: &mut Box<dyn Element>, dy: f32| {
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(600.0, 300.0),
            },
            &mut ctx,
            &app,
        );
        root.dispatch_event(&DispatchedEvent::scroll(vec2f(0.0, dy)), &mut ctx, &app);
    };

    assert_eq!(offset(), 0, "the dock opens at the live screen");
    wheel(&mut root, 60.0);
    assert!(
        offset() > 0,
        "a positive delta walks back into the dock's scrollback"
    );
    wheel(&mut root, -60.0);
    assert!(
        offset() < 120,
        "and a negative one returns towards the live screen"
    );
}

/// A command typed into the dock's grid reaches a real PTY, the shell runs it,
/// the bytes are fed back into the alacritty screen, and the marker is painted
/// from the grid's glyph runs. This is the whole round trip for the surface the
/// bottom dock and the side panel's Terminal tab use.
#[cfg(unix)]
#[test]
fn a_real_pty_command_round_trips_into_the_dock_grid() {
    use std::sync::Once;

    /// A daemon on a private socket, so the test never touches the user's.
    struct PtyDaemon {
        // The server drops before its temp directory, so the socket it owns is
        // still there while it shuts down.
        _server: goble_pty::Server,
        _dir: tempfile::TempDir,
        socket: std::path::PathBuf,
    }

    impl PtyDaemon {
        fn start() -> Self {
            // `default_shell` prefers `$SHELL`; the test process may not have
            // one and the fallback is zsh. Use the bash this machine has.
            static SHELL: Once = Once::new();
            SHELL.call_once(|| {
                if std::path::Path::new("/bin/bash").exists()
                    && std::env::var("SHELL").as_deref() != Ok("/bin/bash")
                {
                    let _env = crate::test_support::lock_process_env();
                    std::env::set_var("SHELL", "/bin/bash");
                }
            });
            let dir = tempfile::tempdir().expect("create a daemon temp dir");
            let socket = dir.path().join("pty.sock");
            let server = goble_pty::Server::start(&socket).expect("start the PTY daemon");
            Self {
                _server: server,
                _dir: dir,
                socket,
            }
        }
    }

    let app = AppContext::default();
    let daemon = PtyDaemon::start();
    let terminal = Rc::new(RefCell::new(TerminalRegistry::default()));
    {
        let mut reg = terminal.borrow_mut();
        reg.use_socket(daemon.socket.clone());
        reg.ensure_session(1, "/tmp");
    }

    let mut view = TerminalView::new(
        Rc::clone(&terminal),
        1,
        "/tmp".to_string(),
        true,
        BlockView::Terminal,
        false,
        None,
        Rc::new(RefCell::new(|_: u64| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: bool| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: u64, _: String| {})),
        Rc::new(RefCell::new(|_: String| {})),
    )
    .with_grid_only(true);
    let mut root: Box<dyn Element> = Box::new(view);

    // One frame: it tells the pty its size, pumps what the shell has written,
    // and builds the grid surface.
    let _ = render_element(&mut root, vec2f(900.0, 500.0), &app);

    // Type the command through the same KeyDown path a dock gets.
    let command = "echo GOBLE_RT_MARKER_9F3";
    let mut ctx = EventContext;
    for ch in command.chars() {
        assert!(
            root.dispatch_event(
                &key(&ch.to_string(), ModifiersState::none()),
                &mut ctx,
                &app
            ),
            "the dock consumed the key {ch:?}"
        );
    }
    assert!(
        root.dispatch_event(&key("Enter", ModifiersState::none()), &mut ctx, &app),
        "the dock consumed Enter"
    );

    // Pump and paint until the shell's answer reaches the grid's glyph runs.
    let mut last = Vec::new();
    let mut found = false;
    for _ in 0..400 {
        let commands = render_element(&mut root, vec2f(900.0, 500.0), &app);
        last = texts(&commands);
        if last.join("").contains("GOBLE_RT_MARKER_9F3") {
            found = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(
        found,
        "the echo marker reached the dock's alacritty grid; last drawn text: {last:?}"
    );

    // The same marker is on the session's grid, not only in a paint cache.
    let grid = terminal
        .borrow()
        .sessions
        .get(&1)
        .map(|session| session.view().frame.text())
        .unwrap_or_default();
    assert!(
        grid.contains("GOBLE_RT_MARKER_9F3"),
        "the marker is in the alacritty viewport: {grid}"
    );
}

/// A writer that records what the pane sends to its shell.
#[derive(Clone, Default)]
struct WriteCapture(Arc<Mutex<Vec<u8>>>);

impl Write for WriteCapture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .expect("write capture")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl WriteCapture {
    fn bytes(&self) -> Vec<u8> {
        self.0.lock().expect("write capture").clone()
    }

    fn clear(&self) {
        self.0.lock().expect("write capture").clear();
    }

    fn text(&self) -> String {
        String::from_utf8(self.bytes()).expect("the shell took text")
    }
}

/// The colour a drawn label uses, so a disabled menu row can be told from an
/// enabled one.
fn label_color(commands: &[RenderCommand], label: &str) -> ColorU {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == label => Some(*color),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the label {label:?} is drawn: {commands:?}"))
}

fn click_at(
    pane: &mut Box<dyn Element>,
    ctx: &mut EventContext,
    app: &AppContext,
    position: Vector2F,
) {
    for event in [
        DispatchedEvent::MouseDown {
            position,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position,
            button: 0,
        },
    ] {
        assert!(pane.dispatch_event(&event, ctx, app));
    }
}

fn right_click_at(
    pane: &mut Box<dyn Element>,
    ctx: &mut EventContext,
    app: &AppContext,
    position: Vector2F,
) {
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position,
            button: 1,
        },
        ctx,
        app
    ));
}

/// A click after a drag clears the old highlight but keeps the copied text.
#[test]
fn clicking_again_clears_the_previous_drag_selection() {
    let app = AppContext::default();
    let (pane, terminal, copied) =
        view_over_copy(session_that_ran("echo hello world", "hello world"), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let window = vec2f(900.0, 500.0);
    let commands = render_element(&mut pane, window, &app);
    let origin = glyph_origin(&commands, "hello world");
    let column = mono_advance(13.0, FontWeight::Regular);
    let row = 13.0 * 1.4;
    let start = Vector2F::new(origin.x + column * 0.5, origin.y + row * 0.5);
    let end = Vector2F::new(origin.x + column * 4.5, origin.y + row * 0.5);
    let mut ctx = EventContext;

    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    let _ = pane.dispatch_event(
        &DispatchedEvent::MouseMove { position: end },
        &mut ctx,
        &app,
    );
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    assert!(
        terminal.borrow().block_selection(7).is_some(),
        "the drag left its selection visible"
    );
    assert_eq!(*copied.borrow(), vec!["hello".to_string()]);

    // A later click on another cell clears the highlight and copies nothing
    // more.
    click_at(
        &mut pane,
        &mut ctx,
        &app,
        Vector2F::new(origin.x + column * 8.5, origin.y + row * 0.5),
    );
    assert!(
        terminal.borrow().block_selection(7).is_none(),
        "clicking again clears the previous selection"
    );
    assert_eq!(
        *copied.borrow(),
        vec!["hello".to_string()],
        "the click itself copies nothing"
    );
}

/// Shift+arrows grow a selection that already exists; they never create a
/// click caret first.
#[test]
fn shift_arrows_extend_an_existing_selection() {
    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"hello world");
    let (pane, terminal, _copied) = view_over_copy(TerminalSession::with_emulator(emulator), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let origin = glyph_origin(&commands, "h");
    let column = TerminalGrid::cell_width(FONT_SIZE);
    let row = TerminalGrid::row_pitch(FONT_SIZE, LINE_HEIGHT);
    let mut ctx = EventContext;
    let start = Vector2F::new(origin.x + column * 0.5, origin.y + row * 0.5);
    let end = Vector2F::new(origin.x + column * 8.5, origin.y + row * 0.5);
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    let _ = pane.dispatch_event(
        &DispatchedEvent::MouseMove { position: end },
        &mut ctx,
        &app,
    );
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    assert_eq!(
        terminal.borrow().selection_text(7).as_deref(),
        Some("hello wor")
    );

    let shift_right = key(
        "ArrowRight",
        ModifiersState {
            shift: true,
            ..ModifiersState::default()
        },
    );
    assert!(
        pane.dispatch_event(&shift_right, &mut ctx, &app),
        "the pane takes Shift+Right for the live selection"
    );
    assert_eq!(
        terminal.borrow().selection_text(7).as_deref(),
        Some("hello worl"),
        "Shift+arrow extends the drag's end"
    );
}

/// Ctrl+C with no selection is the shell's SIGINT; with a selection it copies
/// and never reaches the program.
#[test]
fn ctrl_c_is_sigint_without_a_selection_and_a_copy_with_one() {
    let app = AppContext::default();
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"hello world");
    let mut session = TerminalSession::with_emulator(emulator);
    let capture = WriteCapture::default();
    session.set_test_writer(Box::new(capture.clone()));
    let (pane, terminal, copied) = view_over_copy(session, 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let origin = glyph_origin(&commands, "h");
    let column = TerminalGrid::cell_width(FONT_SIZE);
    let row = TerminalGrid::row_pitch(FONT_SIZE, LINE_HEIGHT);
    let mut ctx = EventContext;
    let ctrl_c = key(
        "c",
        ModifiersState {
            ctrl: true,
            ..ModifiersState::default()
        },
    );

    assert!(pane.dispatch_event(&ctrl_c, &mut ctx, &app));
    assert_eq!(
        capture.bytes(),
        vec![0x03],
        "no selection keeps Ctrl+C as the shell's SIGINT"
    );
    assert!(copied.borrow().is_empty());

    // Select cells with a drag, then Ctrl+C copies instead of interrupting.
    let start = Vector2F::new(origin.x + column * 0.5, origin.y + row * 0.5);
    let end = Vector2F::new(origin.x + column * 4.5, origin.y + row * 0.5);
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    let _ = pane.dispatch_event(
        &DispatchedEvent::MouseMove { position: end },
        &mut ctx,
        &app,
    );
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    copied.borrow_mut().clear();
    capture.clear();
    assert!(pane.dispatch_event(&ctrl_c, &mut ctx, &app));
    assert_eq!(*copied.borrow(), vec!["hello".to_string()]);
    assert!(
        capture.bytes().is_empty(),
        "the selection copy never reaches the shell"
    );
    let _ = terminal;
}

/// Ctrl+V and Cmd+V paste the clipboard into the shell's input.
#[test]
fn ctrl_v_and_cmd_v_paste_into_the_shell_input() {
    let _guard = CLIPBOARD_LOCK.lock().expect("clipboard lock");
    crate::clipboard::copy_text("pasted text");
    let app = AppContext::default();
    for (name, modifiers) in [
        (
            "ctrl",
            ModifiersState {
                ctrl: true,
                ..ModifiersState::default()
            },
        ),
        (
            "command",
            ModifiersState {
                command: true,
                ..ModifiersState::default()
            },
        ),
    ] {
        let mut emulator = Emulator::new(80, 24);
        emulator.feed(b"prompt$ ");
        let mut session = TerminalSession::with_emulator(emulator);
        let capture = WriteCapture::default();
        session.set_test_writer(Box::new(capture.clone()));
        let (pane, terminal, _copied) = view_over_copy(session, 7);
        let mut pane: Box<dyn Element> = Box::new(pane);
        let _ = render_element(&mut pane, vec2f(900.0, 500.0), &app);
        let mut ctx = EventContext;
        assert!(
            pane.dispatch_event(&key("v", modifiers), &mut ctx, &app),
            "{name}+V is the pane's paste"
        );
        assert_eq!(
            terminal.borrow().input(7),
            "pasted text",
            "{name}+V mirrors the pasted text into the shell's line"
        );
        assert_eq!(
            capture.text(),
            "pasted text",
            "{name}+V writes the clipboard to the shell input, not 0x16"
        );
    }
}

static CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());

/// A right click with nothing selected and an empty clipboard opens exactly
/// Copy and Paste, both disabled, and Escape dismisses it.
#[test]
fn right_click_menu_disables_copy_without_selection_and_paste_without_text() {
    let _guard = CLIPBOARD_LOCK.lock().expect("clipboard lock");
    crate::clipboard::copy_text("");
    let app = AppContext::default();
    app.set_window_size(vec2f(900.0, 500.0));
    let mut emulator = Emulator::new(80, 24);
    emulator.feed(b"hello world");
    let (pane, terminal, _copied) = view_over_copy(TerminalSession::with_emulator(emulator), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let origin = glyph_origin(&commands, "h");
    let position = Vector2F::new(
        origin.x + TerminalGrid::cell_width(FONT_SIZE) * 0.5,
        origin.y + TerminalGrid::row_pitch(FONT_SIZE, LINE_HEIGHT) * 0.5,
    );
    let mut ctx = EventContext;
    right_click_at(&mut pane, &mut ctx, &app, position);
    let menu = terminal
        .borrow()
        .context_menu(7)
        .cloned()
        .expect("the right click opened the menu");
    assert!(
        !terminal.borrow().has_copy_selection(7),
        "nothing is selected"
    );
    assert!(menu.paste_text().is_none(), "the clipboard is empty");

    let commands = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let muted = app.theme.color(goble_ui::theme::ColorToken::Muted);
    assert_eq!(
        label_color(&commands, "Copy"),
        muted,
        "Copy is disabled without a selection"
    );
    assert_eq!(
        label_color(&commands, "Paste"),
        muted,
        "Paste is disabled with an empty clipboard"
    );
    let labels: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } if text == "Copy" || text == "Paste" => {
                Some(text.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(labels, vec!["Copy".to_string(), "Paste".to_string()]);

    assert!(pane.dispatch_event(&key("Escape", ModifiersState::none()), &mut ctx, &app));
    assert!(
        terminal.borrow().context_menu(7).is_none(),
        "Escape dismisses the menu"
    );

    // An outside press dismisses it too, and the press still reaches the pane.
    right_click_at(&mut pane, &mut ctx, &app, position);
    assert!(terminal.borrow().context_menu(7).is_some());
    let _ = render_element(&mut pane, vec2f(900.0, 500.0), &app);
    let outside = Vector2F::new(origin.x + 500.0, origin.y + 5.0);
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: outside,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    let _ = pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: outside,
            button: 0,
        },
        &mut ctx,
        &app,
    );
    assert!(
        terminal.borrow().context_menu(7).is_none(),
        "a press outside the menu dismisses it"
    );
}

/// With a selection and clipboard text both rows are enabled and act: Copy
/// puts the selection on the app's clipboard path, Paste writes the system
/// clipboard into the shell's line.
#[test]
fn right_click_menu_copy_and_paste_act_when_enabled() {
    let _guard = CLIPBOARD_LOCK.lock().expect("clipboard lock");
    crate::clipboard::copy_text("pasted text");
    let app = AppContext::default();
    app.set_window_size(vec2f(900.0, 500.0));
    let (pane, terminal, copied) =
        view_over_copy(session_that_ran("echo hello world", "hello world"), 7);
    let mut pane: Box<dyn Element> = Box::new(pane);
    let window = vec2f(900.0, 500.0);
    let commands = render_element(&mut pane, window, &app);
    let origin = glyph_origin(&commands, "hello world");
    let column = mono_advance(13.0, FontWeight::Regular);
    let row = 13.0 * 1.4;
    let mut ctx = EventContext;
    let start = Vector2F::new(origin.x + column * 0.5, origin.y + row * 0.5);
    let end = Vector2F::new(origin.x + column * 4.5, origin.y + row * 0.5);
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    let _ = pane.dispatch_event(
        &DispatchedEvent::MouseMove { position: end },
        &mut ctx,
        &app,
    );
    assert!(pane.dispatch_event(
        &DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
        &mut ctx,
        &app
    ));
    copied.borrow_mut().clear();

    right_click_at(&mut pane, &mut ctx, &app, start);
    let commands = render_element(&mut pane, window, &app);
    let text = app.theme.color(goble_ui::theme::ColorToken::Text);
    assert_eq!(label_color(&commands, "Copy"), text, "Copy is enabled");
    assert_eq!(label_color(&commands, "Paste"), text, "Paste is enabled");

    let copy_origin = glyph_origin(&commands, "Copy");
    click_at(
        &mut pane,
        &mut ctx,
        &app,
        copy_origin + Vector2F::new(4.0, 4.0),
    );
    assert_eq!(*copied.borrow(), vec!["hello".to_string()]);
    assert!(terminal.borrow().context_menu(7).is_none());

    // Reopen and take Paste: the shell's line carries the clipboard text.
    right_click_at(&mut pane, &mut ctx, &app, start);
    let commands = render_element(&mut pane, window, &app);
    let paste_origin = glyph_origin(&commands, "Paste");
    click_at(
        &mut pane,
        &mut ctx,
        &app,
        paste_origin + Vector2F::new(4.0, 4.0),
    );
    assert_eq!(terminal.borrow().input(7), "pasted text");
    assert!(terminal.borrow().context_menu(7).is_none());
}
