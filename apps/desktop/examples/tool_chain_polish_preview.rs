//! Headless dark/light previews for the tool-chain polish pass (JK):
//!
//! * `tool-chain-shimmer-scope-*` — the expanded live chain: shimmer runs on
//!   the run header (first element) and the last still-running row only;
//!   middle running rows and finished rows stay still.
//! * `tool-chain-failed-chevron-*` — a failed row keeps a neutral/muted
//!   disclosure chevron; the error lives on the row/status mark.
//! * `tool-chain-read-command-*` — read-only inspection commands finish as
//!   answers (grep/rg no-match is success), never a failed chain.
//! * `tool-chain-planner-before/after-*` — the same plan card updating its
//!   step statuses in place as the planner advances.
//! * `tool-chain-ordering-*` — a new turn's live thinking row sits BELOW the
//!   newest user message, never on the previous turn's assistant row above it.
//! * `tool-chain-new-turn-tool-*` — a new turn's live tool row sits BELOW the
//!   newest user message too.
//! * `tool-chain-command-labels-*` — complete command labels with arguments,
//!   workdir and unwrapped shell wrappers (no repeated literal `sh` rows).
//! * `tool-chain-failed-normal-*` — a non-zero exit draws as an ordinary tool
//!   row: no red ink, chevron, failed mark or error sentence.
//! * `tool-chain-sensitive-shield-*` — a sensitive command auto-run under
//!   auto approval carries a muted shield immediately after the action text.
//! * `tool-chain-normal-no-shield-*` — ordinary commands carry no shield.
//!
//! Usage: `cargo run -p goble-app --example tool_chain_polish_preview`
//! Output: `docs/design/previews/tool-chain-*-{dark,light}.png`.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{
    tool_fold_key, ChatFragment, ChatMessage, ChatRole, ToolCall, ToolDisplayMode,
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
) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status,
        result: result.map(str::to_string),
        diff: None,
        auto_approved_sensitive: false,
    }
}

fn user(text: &str) -> ChatMessage {
    ChatMessage::new(ChatRole::User, vec![ChatFragment::text(text)])
}

fn assistant(calls: Vec<ToolCall>, prose: &str, summary: &str, started: String) -> ChatMessage {
    ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text(prose)])
        .with_tool_calls(calls)
        .with_work_run(summary, Some(started), None)
}

fn fold(entries: &[(String, ToolDisplayMode)]) -> Rc<RefCell<HashMap<String, ToolDisplayMode>>> {
    Rc::new(RefCell::new(entries.iter().cloned().collect()))
}

fn view(
    messages: Vec<ChatMessage>,
    folds: Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    status: TurnStatus,
    animations: bool,
) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_tool_fold(folds)
        .with_tool_hover(Rc::new(RefCell::new(None)))
        .with_turn_status(status)
        .with_animations(animations)
        .with_spinner_phase(0.35)
        .with_on_open_artifact(|_| {})
        .finish()
}

fn open_work(calls: &[ToolCall]) -> String {
    format!("work-run:{}", tool_fold_key(&calls[0], 0))
}

fn open_phase(calls: &[ToolCall], start: usize) -> String {
    format!("phase-group:{}", tool_fold_key(&calls[start], start))
}

fn shimmer_scene() -> (
    Vec<ChatMessage>,
    Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    TurnStatus,
) {
    let started = (chrono::Utc::now() - chrono::Duration::seconds(12)).to_rfc3339();
    let calls = vec![
        call(
            "sh-read",
            "read_file",
            r#"{"path":"src/chain.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn chain() {}\n"),
        ),
        call(
            "sh-alpha",
            "run_command",
            r#"{"command":"echo alpha --target first"}"#,
            ToolCallStatus::Running,
            None,
        ),
        call(
            "sh-tests",
            "run_command",
            r#"{"command":"cargo test -p goble-ui --lib"}"#,
            ToolCallStatus::Running,
            None,
        ),
    ];
    let message = assistant(
        calls.clone(),
        "I'm checking the chain while the tests run.",
        "Explored 1 file and ran 2 commands.",
        started,
    );
    let folds = fold(&[
        (open_work(&calls), ToolDisplayMode::Expanded),
        (open_phase(&calls, 0), ToolDisplayMode::Expanded),
        (open_phase(&calls, 1), ToolDisplayMode::Expanded),
    ]);
    let status = TurnStatus::busy(TurnActivity::Responding, None, 2);
    (
        vec![
            user("Tighten the tool chain and keep the plan visible."),
            message,
        ],
        folds,
        status,
    )
}

fn failed_scene() -> (
    Vec<ChatMessage>,
    Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    TurnStatus,
) {
    let started = (chrono::Utc::now() - chrono::Duration::seconds(5)).to_rfc3339();
    let calls = vec![
        call(
            "fail-read",
            "read_file",
            r#"{"path":"src/chain.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn chain() {}\n"),
        ),
        call(
            "fail-command",
            "run_command",
            r#"{"command":"cargo test -p goble-ui --lib"}"#,
            ToolCallStatus::Error,
            Some("test failed: one assertion"),
        ),
    ];
    let mut message = assistant(
        calls.clone(),
        "The test run reported a failure.",
        "Explored 1 file and ran 1 command.",
        started,
    );
    message.work_finished_at = Some(chrono::Utc::now().to_rfc3339());
    let folds = fold(&[
        (open_work(&calls), ToolDisplayMode::Expanded),
        (open_phase(&calls, 0), ToolDisplayMode::Expanded),
        (open_phase(&calls, 1), ToolDisplayMode::Expanded),
    ]);
    (
        vec![user("Run the tests and check the failure."), message],
        folds,
        TurnStatus::Idle,
    )
}

fn read_command_scene() -> (
    Vec<ChatMessage>,
    Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    TurnStatus,
) {
    let calls = vec![
        call(
            "read-status",
            "run_command",
            r#"{"command":"git status --short"}"#,
            ToolCallStatus::Finished,
            Some(""),
        ),
        call(
            "read-grep",
            "run_command",
            r#"{"command":"rg","args":["needle","src"]}"#,
            ToolCallStatus::Finished,
            Some(""),
        ),
        call(
            "read-list",
            "run_command",
            r#"{"command":"ls","args":["-la","/tmp/gl/repo"]}"#,
            ToolCallStatus::Finished,
            Some("total 24\nNOTES.md\ndata\ndocs"),
        ),
    ];
    let message = assistant(
        calls.clone(),
        "The repository inspection found no matches.",
        "",
        "2026-01-01T00:00:00Z".into(),
    );
    let mut message = message;
    message.work_finished_at = Some("2026-01-01T00:00:04Z".into());
    let folds = fold(&[
        (open_work(&calls), ToolDisplayMode::Expanded),
        (open_phase(&calls, 0), ToolDisplayMode::Expanded),
    ]);
    (
        vec![
            user("Inspect the repository for the missing needle."),
            message,
        ],
        folds,
        TurnStatus::Idle,
    )
}

fn planner_scene(
    done: usize,
) -> (
    Vec<ChatMessage>,
    Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    TurnStatus,
) {
    let statuses = [
        if done >= 1 {
            "completed"
        } else {
            "in_progress"
        },
        if done >= 2 {
            "completed"
        } else if done == 1 {
            "in_progress"
        } else {
            "pending"
        },
        if done >= 3 {
            "completed"
        } else if done == 2 {
            "in_progress"
        } else {
            "pending"
        },
    ];
    let plan = serde_json::json!({
        "explanation": "Ship the planner update",
        "plan": [
            { "step": "Parse the call", "status": statuses[0] },
            { "step": "Render the card", "status": statuses[1] },
            { "step": "Verify live progress", "status": statuses[2] }
        ]
    });
    let calls = vec![call(
        "plan-live",
        "update_plan",
        &plan.to_string(),
        ToolCallStatus::Running,
        Some("plan recorded"),
    )];
    let started = (chrono::Utc::now() - chrono::Duration::minutes(2)).to_rfc3339();
    let message = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Updating the plan as the work lands.")],
    )
    .with_tool_calls(calls)
    .with_work_run("", Some(started), None);
    let folds = fold(&[(format!("work-run:plan-live"), ToolDisplayMode::Expanded)]);
    let status = TurnStatus::busy(TurnActivity::Thinking, None, 0);
    (
        vec![user("Track the work in an explicit plan."), message],
        folds,
        status,
    )
}

fn ordering_scene() -> (Vec<ChatMessage>, TurnStatus) {
    let first = user("Run the suite and tell me what broke.");
    let earlier_reply = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("The earlier turn finished.")],
    );
    let later = user("One more thing: check the docs too.");
    let status = TurnStatus::busy(
        TurnActivity::WaitingForResponse,
        Some(std::time::Duration::from_secs(5)),
        0,
    );
    (vec![first, earlier_reply, later], status)
}

fn new_turn_tool_scene() -> (
    Vec<ChatMessage>,
    Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    TurnStatus,
) {
    let started = (chrono::Utc::now() - chrono::Duration::seconds(3)).to_rfc3339();
    let calls = vec![call(
        "new-turn-read",
        "read_file",
        r#"{"path":"src/composer.rs"}"#,
        ToolCallStatus::Running,
        None,
    )];
    let live = assistant(
        calls.clone(),
        "",
        "Read 1 file.",
        started,
    );
    let folds = fold(&[
        (open_work(&calls), ToolDisplayMode::Expanded),
        (open_phase(&calls, 0), ToolDisplayMode::Expanded),
    ]);
    let status = TurnStatus::busy(
        TurnActivity::Tool {
            name: "read_file".to_string(),
            arguments: r#"{"path":"src/composer.rs"}"#.to_string(),
        },
        Some(std::time::Duration::from_secs(6)),
        1,
    );
    (
        vec![
            user("Run the suite and tell me what broke."),
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text("The earlier turn finished.")],
            ),
            user("One more thing: check the docs."),
            live,
        ],
        folds,
        status,
    )
}

fn command_label_scene() -> (
    Vec<ChatMessage>,
    Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    TurnStatus,
) {
    let calls = vec![
        call(
            "cmd-ls",
            "run_command",
            r#"{"command":"ls","args":["-la","/tmp/gl/repo"]}"#,
            ToolCallStatus::Finished,
            Some("total 24"),
        ),
        call(
            "cmd-wrapped",
            "run_command",
            r#"{"command":"sh","args":["-c","grep -rn needle src"]}"#,
            ToolCallStatus::Finished,
            Some(""),
        ),
        call(
            "cmd-bash",
            "bash",
            r#"{"command":"cargo test -p goble-ui --lib","workdir":"/repo/crates/goble-ui","description":"Run the UI tests"}"#,
            ToolCallStatus::Finished,
            Some("test result: ok. 1236 passed"),
        ),
    ];
    let mut message = assistant(
        calls.clone(),
        "The commands name their real targets and working directory.",
        "Ran 3 commands.",
        "2026-01-01T00:00:00Z".into(),
    );
    message.work_finished_at = Some("2026-01-01T00:00:09Z".into());
    let folds = fold(&[
        (open_work(&calls), ToolDisplayMode::Expanded),
        (open_phase(&calls, 0), ToolDisplayMode::Expanded),
    ]);
    (
        vec![
            user("Show the real command labels, not repeated `sh` rows."),
            message,
        ],
        folds,
        TurnStatus::Idle,
    )
}

fn sensitive_shield_scene(
    auto_approved: bool,
) -> (
    Vec<ChatMessage>,
    Rc<RefCell<HashMap<String, ToolDisplayMode>>>,
    TurnStatus,
) {
    let started = (chrono::Utc::now() - chrono::Duration::seconds(4)).to_rfc3339();
    let mut sensitive = call(
        "shield-push",
        "run_command",
        r#"{"command":"git push origin main"}"#,
        ToolCallStatus::Finished,
        Some("everything up-to-date"),
    );
    sensitive.auto_approved_sensitive = auto_approved;
    let ordinary = call(
        "shield-tests",
        "run_command",
        r#"{"command":"cargo test -p goble-ui --lib"}"#,
        ToolCallStatus::Finished,
        Some("test result: ok. 1236 passed"),
    );
    let calls = vec![sensitive, ordinary];
    let mut message = assistant(
        calls.clone(),
        "The push ran and the test suite is green.",
        "Ran 2 commands.",
        started,
    );
    message.work_finished_at = Some(chrono::Utc::now().to_rfc3339());
    let folds = fold(&[
        (open_work(&calls), ToolDisplayMode::Expanded),
        (open_phase(&calls, 0), ToolDisplayMode::Expanded),
    ]);
    (
        vec![
            user("Push the branch and run the UI library tests."),
            message,
        ],
        folds,
        TurnStatus::Idle,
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
        let mut render = |name: &str,
                          element: &mut Box<dyn Element>,
                          width: f32,
                          height: f32|
         -> anyhow::Result<()> {
            let path = out.join(format!("tool-chain-{name}-{label}.png"));
            raster::render_element_to_png(&assets, &app, element, width, height, 2.0, None, &path)?;
            println!("wrote {}", path.display());
            Ok(())
        };

        let (messages, folds, status) = shimmer_scene();
        render(
            "shimmer-scope",
            &mut view(messages, folds, status, true),
            920.0,
            520.0,
        )?;

        let (messages, folds, status) = failed_scene();
        render(
            "failed-chevron",
            &mut view(messages.clone(), folds.clone(), status.clone(), true),
            920.0,
            420.0,
        )?;
        render(
            "failed-normal",
            &mut view(messages, folds, status, true),
            920.0,
            420.0,
        )?;

        let (messages, folds, status) = read_command_scene();
        render(
            "read-command",
            &mut view(messages, folds, status, true),
            920.0,
            420.0,
        )?;

        for (name, done) in [("planner-before", 1usize), ("planner-after", 2usize)] {
            let (messages, folds, status) = planner_scene(done);
            render(
                name,
                &mut view(messages, folds, status, false),
                920.0,
                560.0,
            )?;
        }

        let (messages, status) = ordering_scene();
        render(
            "ordering",
            &mut view(messages, fold(&[]), status, false),
            920.0,
            360.0,
        )?;

        let (messages, folds, status) = new_turn_tool_scene();
        render(
            "new-turn-tool",
            &mut view(messages, folds, status, false),
            920.0,
            420.0,
        )?;

        let (messages, folds, status) = command_label_scene();
        render(
            "command-labels",
            &mut view(messages, folds, status, true),
            920.0,
            460.0,
        )?;

        let (messages, folds, status) = sensitive_shield_scene(true);
        render(
            "sensitive-shield",
            &mut view(messages, folds, status, true),
            920.0,
            460.0,
        )?;

        let (messages, folds, status) = sensitive_shield_scene(false);
        render(
            "normal-no-shield",
            &mut view(messages, folds, status, true),
            920.0,
            460.0,
        )?;
    }
    Ok(())
}
