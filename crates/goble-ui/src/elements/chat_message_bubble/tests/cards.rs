//! The transcript's expandable cards: questions, a terminal command and the
//! work thread. Each test asserts both the collapsed/expanded shape (a 1 px
//! border, the sections the reference shows) and the click that toggles it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::super::ChatMessageBubble;
use super::*;
use crate::elements::chat_content::{
    ChatFragment, ChatRole, Question, QuestionsCard, TerminalCommandCard, WorkStep, WorkStepStatus,
    WorkThread,
};
use crate::elements::AppContext;
use crate::geometry::vec2f;
use crate::render::RenderCommand;
use crate::theme::FontFamily;

fn card_border(commands: &[RenderCommand]) -> Option<crate::geometry::RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::StrokeRect {
            rect,
            width,
            corner_radius,
            ..
        } if (*width - 1.0).abs() < f32::EPSILON
            && (*corner_radius - 10.0).abs() < f32::EPSILON =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

#[test]
fn a_questions_card_draws_its_header_questions_and_descriptions() {
    let app = AppContext::default();
    let card = QuestionsCard::from_pairs(
        "questions-1",
        [
            ("Which runtime?", "(Recommended) The local runtime."),
            ("Which database?", "(Recommended) Postgres."),
        ],
    );
    let mut bubble =
        ChatMessageBubble::new(ChatRole::Assistant, vec![ChatFragment::questions(card)]);
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);

    assert!(
        texts.iter().any(|text| text == "2 questions"),
        "the header states the count: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Which runtime?"),
        "the first question is drawn: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Which database?"),
        "the second question is drawn: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "(Recommended) Postgres."),
        "the muted description is drawn: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "side-question"
        )),
        "the header carries the help/question glyph"
    );
    assert!(
        card_border(&commands).is_some(),
        "the card is a 1 px-border card"
    );
    // One rule under the header and one between the two questions.
    let rules = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, .. }
                    if rect.height() == 1.0 && rect.width() > 40.0
            )
        })
        .count();
    assert!(
        rules >= 2,
        "the header and the questions are separated by 1 px rules, got {rules}"
    );
}

#[test]
fn a_questions_card_header_click_collapses_and_reopens_it() {
    let app = AppContext::default();
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let card = QuestionsCard::from_pairs("questions-2", [("Keep this visible?", "Yes.")]);
    let mut bubble =
        ChatMessageBubble::new(ChatRole::Assistant, vec![ChatFragment::questions(card)])
            .with_card_fold(fold.clone());
    let commands = paint_bubble(&mut bubble, &app);
    let header = run_origin(&commands, "1 question");
    assert!(drawn_texts(&commands)
        .iter()
        .any(|text| text == "Keep this visible?"));

    click_at(&mut bubble, &app, header + vec2f(12.0, 8.0));
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "1 question"),
        "the collapsed card keeps its header: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Keep this visible?"),
        "the collapsed card hides its questions: {texts:?}"
    );
    assert_eq!(fold.borrow().get("questions-2"), Some(&false));

    let header = run_origin(&commands, "1 question");
    click_at(&mut bubble, &app, header + vec2f(12.0, 8.0));
    let commands = paint_bubble(&mut bubble, &app);
    assert!(
        drawn_texts(&commands)
            .iter()
            .any(|text| text == "Keep this visible?"),
        "the reopened card draws its question again"
    );
    assert_eq!(fold.borrow().get("questions-2"), Some(&true));
}

#[test]
fn a_terminal_command_card_opens_onto_its_scrollable_monospace_output() {
    let app = AppContext::default();
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let card = TerminalCommandCard::new(
        "command-1",
        "cargo test -p goble-ui",
        "running 977 tests\nall green\n",
    );
    let mut bubble = ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::terminal_command(card)],
    )
    .with_card_fold(fold.clone());
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "cargo test -p goble-ui"),
        "the command is the card's header: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "all green"),
        "the collapsed card hides its output: {texts:?}"
    );
    assert!(
        card_border(&commands).is_some(),
        "the command card is bordered"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "terminal"
        )),
        "the terminal card's command header draws no tool-type glyph: {commands:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::ClipRect(rect) if (rect.height() - 18.0).abs() < 0.01
        )),
        "the command header is a one-line clipped box"
    );

    let header = run_origin(&commands, "cargo test -p goble-ui");
    click_at(&mut bubble, &app, header + vec2f(12.0, 8.0));
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "all green"),
        "the expanded card draws its output: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, font_family, .. }
                if text == "all green" && *font_family == FontFamily::Mono
        )),
        "the output is monospace"
    );
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, RenderCommand::ClipRect(_))),
        "the output lives in its own scroll viewport"
    );
    assert_eq!(fold.borrow().get("command-1"), Some(&true));
}

#[test]
fn a_long_terminal_command_header_stays_one_clipped_line() {
    let app = AppContext::default();
    let long = format!("cargo test -p goble-ui --lib {}", "a".repeat(400));
    let card = TerminalCommandCard::new("command-long", &long, "ok\n");
    let mut bubble = ChatMessageBubble::new(
        ChatRole::Assistant,
        vec![ChatFragment::terminal_command(card)],
    );
    let commands = paint_bubble_at(&mut bubble, &app, 320.0);
    let clip = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::ClipRect(rect) if (rect.height() - 18.0).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .expect("the command header paints under its one-line clip");
    assert!(
        clip.width() <= 320.0,
        "the header clip stays inside the card, got {clip:?}"
    );
    assert_eq!(
        commands
            .iter()
            .filter(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == &long
            ))
            .count(),
        1,
        "the long command is drawn once as one clipped line"
    );
}

#[test]
fn a_work_thread_shows_worked_for_and_progress_then_opens_its_checklist() {
    let app = AppContext::default();
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let thread = WorkThread::new(
        "work-1",
        "10m",
        vec![
            WorkStep::done("Implement the card"),
            WorkStep::done("Add the behaviour tests"),
            WorkStep::active("Run the suite"),
            WorkStep::pending("Deliver the report"),
        ],
    );
    let mut bubble =
        ChatMessageBubble::new(ChatRole::Assistant, vec![ChatFragment::work_thread(thread)])
            .with_card_fold(fold.clone());
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Worked for 10m"),
        "the collapsed row states the time: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "2/4 steps"),
        "the collapsed row states the progress: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Run the suite"),
        "the collapsed work thread hides its checklist: {texts:?}"
    );

    let header = run_origin(&commands, "Worked for 10m");
    click_at(&mut bubble, &app, header + vec2f(10.0, 8.0));
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    for step in [
        "Implement the card",
        "Add the behaviour tests",
        "Run the suite",
        "Deliver the report",
    ] {
        assert!(
            texts.iter().any(|text| text == step),
            "the open checklist draws {step:?}: {texts:?}"
        );
    }
    assert!(
        card_border(&commands).is_some(),
        "the checklist is a bordered card"
    );
    let checks = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "check"
            )
        })
        .count();
    assert_eq!(checks, 2, "the two done steps carry check circles");
    let running = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "status-running"
            )
        })
        .count();
    assert_eq!(running, 1, "the header marks the running thread");
    let progress_bars = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, .. }
                    if (rect.width() - 2.0).abs() < f32::EPSILON
                        && (rect.height() - 6.0).abs() < f32::EPSILON
            )
        })
        .count();
    assert_eq!(progress_bars, 2, "the active step draws its running marks");
    assert_eq!(fold.borrow().get("work-1"), Some(&true));
}

#[test]
fn the_work_thread_counts_and_status_are_read_from_the_steps() {
    let thread = WorkThread::from_status("work-2", "1h 4m", ["plan", "build", "test"], 1, true);
    assert_eq!(thread.total(), 3);
    assert_eq!(thread.done_count(), 1);
    assert!(thread.is_running());
    assert_eq!(thread.steps[0].status, WorkStepStatus::Done);
    assert_eq!(thread.steps[1].status, WorkStepStatus::Active);
    assert_eq!(thread.steps[2].status, WorkStepStatus::Pending);

    let finished = WorkThread::from_status("work-3", "2m", ["plan", "build"], 2, false);
    assert_eq!(finished.done_count(), 2);
    assert!(!finished.is_running());
}

#[test]
fn a_questions_card_can_be_built_from_a_tool_call_payload() {
    let card = QuestionsCard::from_json(
        "ask-1",
        r#"{"questions":[{"question":"Which runtime?","options":[{"label":"Local","description":"Recommended for speed."}]},{"header":"Which DB?","description":"Postgres already runs here."}]}"#,
    )
    .expect("the payload carries questions");
    assert_eq!(card.len(), 2);
    assert_eq!(card.questions[0].question, "Which runtime?");
    assert_eq!(
        card.questions[0].description,
        "(Local) Recommended for speed."
    );
    assert_eq!(card.questions[1].question, "Which DB?");
    assert_eq!(card.questions[1].description, "Postgres already runs here.");

    let command = TerminalCommandCard::from_json(
        "cmd-1",
        r#"{"command":"git status"}"#,
        Some("nothing to commit"),
    )
    .expect("the payload names a command");
    assert_eq!(command.command, "git status");
    assert_eq!(command.output, "nothing to commit");
}

/// A stored answer rebuilds the card: the harness's `Answer to question '…':`
/// prefix and any credential note are not part of the line, and a multi-line
/// answer (a quick reply plus typed text) stays on the card's one muted line.
#[test]
fn an_answered_ask_call_rebuilds_as_one_muted_answer_line() {
    let card = QuestionsCard::from_answered_ask(
        "ask-card",
        r#"{"question":"Which environment?","quick_replies":["staging","production"]}"#,
        "Answer to question 'Which environment?': staging\nkeep it small\nCredential stored as deploy_key. Reference it in run_command as {{credential:deploy_key}}.",
    )
    .expect("the stored answer rebuilds a card");
    assert_eq!(card.len(), 1);
    assert_eq!(card.questions[0].question, "Which environment?");
    assert_eq!(
        card.questions[0].answer.as_deref(),
        Some("staging, keep it small"),
        "the chosen reply and the typed text share the one line; the credential note is not the answer"
    );

    // A call with no recorded answer is the live ask panel's, not a card.
    assert!(QuestionsCard::from_answered_ask("ask-card", r#"{"question":"Q?"}"#, "").is_none());
}

#[test]
fn every_question_constructor_keeps_the_bold_and_muted_rows() {
    let question = Question::new("Q", "D");
    assert_eq!(
        (question.question.as_str(), question.description.as_str()),
        ("Q", "D")
    );
    assert_eq!(Question::plain("Q").description, "");
}

#[test]
fn a_two_question_card_keeps_padding_for_each_option_block() {
    let app = AppContext::default();
    let card = QuestionsCard::new(
        "questions-options",
        vec![
            Question::new("Which runtime?", "(Recommended) Local.")
                .with_options(vec!["Local".to_string(), "Cloud".to_string()]),
            Question::new("Which database?", "(Recommended) Postgres.")
                .with_options(vec!["Postgres".to_string(), "SQLite".to_string()]),
        ],
    );
    let mut bubble =
        ChatMessageBubble::new(ChatRole::Assistant, vec![ChatFragment::questions(card)]);
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    for expected in ["Which runtime?", "Which database?", "1. Local", "2. SQLite"] {
        assert!(
            texts.iter().any(|text| text == expected),
            "{expected:?}: {texts:?}"
        );
    }
    let x = |needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(origin.x),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn"))
    };
    for text in ["Which runtime?", "1. Local", "Which database?", "2. SQLite"] {
        assert!(
            x(text) >= 12.0,
            "{text:?} keeps the card inner padding: {}",
            x(text)
        );
    }
}

#[test]
fn an_answered_question_shows_the_question_then_its_answer() {
    let app = AppContext::default();
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let card = QuestionsCard::new(
        "questions-answered",
        vec![
            Question::new("Which runtime?", "Choose a runtime.")
                .with_options(vec!["Local".into(), "Cloud".into()])
                .with_answer("Cloud"),
            Question::new("Which databases?", "Choose databases.")
                .with_options(vec!["Postgres".into(), "SQLite".into()])
                .with_answer("Postgres, SQLite"),
            Question::new("Anything else?", "Type a note.").with_answer("keep it small"),
        ],
    );
    let mut bubble =
        ChatMessageBubble::new(ChatRole::Assistant, vec![ChatFragment::questions(card)])
            .with_card_fold(fold.clone());
    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    for expected in [
        "Which runtime?",
        "Cloud",
        "Which databases?",
        "Postgres, SQLite",
        "Anything else?",
        "keep it small",
    ] {
        assert_eq!(
            texts
                .iter()
                .filter(|text| text.as_str() == expected)
                .count(),
            1,
            "the chain draws {expected:?} exactly once: {texts:?}"
        );
    }
    for absent in [
        "Local",
        "Redis",
        "Choose a runtime.",
        "Choose databases.",
        "Type a note.",
    ] {
        assert!(
            !texts.iter().any(|text| text == absent),
            "an answered chain draws no unselected option/prompt: {absent:?}: {texts:?}"
        );
    }
    let header = run_origin(&commands, "3 questions");
    click_at(&mut bubble, &app, header + vec2f(12.0, 8.0));
    assert_eq!(
        drawn_texts(&paint_bubble(&mut bubble, &app)),
        texts,
        "an answered card has no body to toggle"
    );
}
