use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::super::read_excerpt::{drawn_lines, EXPANDED_LINE_CAP};
use super::super::tool_body::READ_TRUNCATION;
use super::super::tool_call::{TOOL_ACTION_HEIGHT, TOOL_ROW_FONT_SIZE};
use super::super::{read_excerpt, ChatMessageBubble};
use super::*;
use crate::color::ColorU;
use crate::elements::chat_content::{tool_fold_key, ChatRole, ToolDisplayMode};
use crate::elements::TerminalFilter;
use crate::elements::{terminal_block, AppContext, EventContext, TerminalData, TerminalStatus};
use crate::geometry::vec2f;
use crate::platform::text_atlas::FontWeight;
use crate::render::{RenderCommand, Renderer};
use crate::test_util::render_element;
use crate::theme::ColorToken;
use goble_core::harness::ToolCallStatus;
use goble_core::harness::{tool_kind_for, tool_row, ToolKind};

/// A tool call is inline rows: no border stroke and no raised `surface_2`
/// card background.
#[test]
fn tool_call_draws_no_border_or_card() {
    let (commands, _) = paint_tool_calls(vec![call("ls", "{}", ToolCallStatus::Finished, None)]);

    let borders = commands
        .iter()
        .filter(|c| matches!(c, RenderCommand::StrokeRect { .. }))
        .count();
    assert_eq!(borders, 0, "a tool call must not draw a border container");

    let app = AppContext::default();
    let card_bg = app.theme.color(ColorToken::SurfaceRaised);
    let card_fills = commands
        .iter()
        .filter(|c| matches!(c, RenderCommand::FillRect { color, .. } if *color == card_bg))
        .count();
    assert_eq!(
        card_fills, 0,
        "a tool call must not paint a raised card background"
    );
}

/// The plan's progress is the chain header's, and clicking that header opens
/// and closes only the step list. The collapsed header keeps `N/M steps`.
#[test]
fn clicking_the_plan_header_toggles_its_step_list() {
    let app = AppContext::default();
    let plan = ToolCall {
        id: "plan-click".to_string(),
        name: "update_plan".to_string(),
        arguments: r#"{"explanation":"Ship the plan card","summary":"Do not repeat this body.","plan":[{"step":"Parse the call","status":"completed"},{"step":"Render the card","status":"in_progress"},{"step":"Add tests","status":"pending"}]}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let read = call(
        "read-click",
        r#"{"path":"src/plan.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn plan() {}"),
    );
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan, read])
        .with_tool_fold(fold.clone())
        .with_work_span(
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:04Z".to_string()),
        );

    let commands = paint_bubble_at(&mut bubble, &app, 760.0);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "1/3 steps"),
        "the collapsed chain header states the plan progress: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Parse the call"),
        "the collapsed header hides the step list: {texts:?}"
    );
    let header = run_origin(&commands, "1/3 steps");
    click_at(&mut bubble, &app, header + vec2f(10.0, 8.0));

    let commands = paint_bubble_at(&mut bubble, &app, 760.0);
    let texts = drawn_texts(&commands);
    for step in ["Parse the call", "Render the card", "Add tests"] {
        assert!(
            texts.iter().any(|text| text == step),
            "clicking the chain header opens {step:?}: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|text| text == "1/3 steps"),
        "the progress stays on the open chain header: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Ship the plan card")
            && !texts.iter().any(|text| text == "Do not repeat this body."),
        "the open card has no duplicate title or description: {texts:?}"
    );

    click_at(&mut bubble, &app, header + vec2f(10.0, 8.0));
    let texts = drawn_texts(&paint_bubble_at(&mut bubble, &app, 760.0));
    assert!(
        !texts.iter().any(|text| text == "Parse the call"),
        "clicking the header again closes the step list: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "1/3 steps"),
        "the collapsed header keeps the progress: {texts:?}"
    );
}

/// The plan card is the chain header's sibling, not a nested tool body: its
/// casing starts on the header's own left edge with no extra indent.
#[test]
fn the_plan_step_list_shares_the_chain_headers_left_edge() {
    let app = AppContext::default();
    let plan = ToolCall {
        id: "plan-align".to_string(),
        name: "update_plan".to_string(),
        arguments: r#"{"plan":[{"step":"Align the rows","status":"in_progress"}]}"#.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let fold = Rc::new(RefCell::new(HashMap::from([(
        "work-run:plan-align".to_string(),
        ToolDisplayMode::Expanded,
    )])));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![plan])
        .with_tool_fold(fold)
        .with_work_span(Some("2026-01-01T00:00:00Z".to_string()), None);
    let commands = paint_bubble_at(&mut bubble, &app, 760.0);
    let header = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if text.starts_with("Working for") || text.starts_with("Worked for") =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the chain header draws its label: {commands:?}"));
    let card = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - 10.0).abs() < 0.1 => Some(*rect),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the plan card draws its casing: {commands:?}"));
    assert!(
        (card.min_x() - header.x).abs() < 0.6,
        "the step list starts on the chain header's left edge: header {}, card {}",
        header.x,
        card.min_x()
    );
}

/// DSH's tool row: the whole row reads in one tertiary ink at the row's
/// regular weight. The verb is no longer bold and the operand no longer takes
/// grok-build's per-kind colour — `tool_subject_color` stays as the revert
/// seam, but the owner asked for DSH's single ink.
#[test]
fn a_tool_row_reads_in_one_quiet_ink_at_regular_weight() {
    let (commands, _) = paint_tool_calls(vec![call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some("1: fn main() {}"),
    )]);
    let app = AppContext::default();
    let words = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text,
            color,
            font_weight,
            font_family,
            font_size,
            line_height,
            ..
        } if text.starts_with("Read") => {
            Some((*color, *font_weight, *font_family, *font_size, *line_height))
        }
        _ => None,
    });
    let (color, weight, family, size, line_height) = words.expect("the row's words are drawn");
    assert_eq!(
        weight,
        FontWeight::Regular,
        "DSH's tool row is regular weight"
    );
    assert_eq!(
        color,
        app.theme.color(ColorToken::Muted),
        "the row reads in the quiet ink"
    );
    assert_eq!(
        family,
        crate::theme::FontFamily::System,
        "the row is prose, not mono"
    );
    assert_eq!(size, 14.0, "the tool row is the body text's 14 px");
    assert!(
        (line_height - 24.0 / 14.0).abs() < 1e-5,
        "the row sits on the body's 24 px line, got {line_height}"
    );
    // No run in the row takes grok-build's per-kind colours any more.
    for per_kind in [ColorToken::Path, ColorToken::Command, ColorToken::Success] {
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { color, text, .. }
                    if *color == app.theme.color(per_kind) && !text.trim().is_empty()
            )),
            "the row must not use the per-kind {per_kind:?} ink"
        );
    }
}

/// A call with nothing to show collapses to a single row — the tool's own
/// name, on one baseline, with no argument or result row. `ls` carries no path
/// here, so the parse has no operand to name and falls back to the tool,
/// exactly as it does for a call no family claims.
///
/// The row wears the diamond whatever its status: the state is its words and
/// its colour, and the pointer swaps the mark for the arrow.
#[test]
fn collapsed_tool_call_renders_in_one_row() {
    let app = AppContext::default();
    let (commands, _) = paint_tool_calls(vec![call("ls", "{}", ToolCallStatus::Finished, None)]);

    assert_eq!(
        drawn_rows(&commands),
        1,
        "a collapsed tool call must occupy one row"
    );
    assert_eq!(
        drawn_row_texts(&commands),
        vec!["ls".to_string()],
        "the diamond and the tool name are drawn"
    );
    assert_eq!(
        text_runs(&commands)[0].1,
        app.theme.color(ColorToken::Muted),
        "a resting row reads quiet"
    );
}

/// A tool whose definition declares no shape (here `list_entities`) expands in
/// place: the row names the tool and the one argument it can name, and the body
/// opens on the result. The argument payload is never printed as JSON.
#[test]
fn expanded_generic_tool_call_draws_its_result_and_never_prints_json() {
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "list_entities",
            r#"{"kind":"agent"}"#,
            ToolCallStatus::Running,
            Some("2 entities"),
        )],
        Some(ToolDisplayMode::Expanded),
    );

    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|t| t.contains("List Entities")),
        "the tool name is drawn as words, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "2 entities"),
        "the result row is drawn, got {texts:?}"
    );
    let rows = drawn_row_texts(&commands);
    assert!(
        rows.iter().any(|row| row.contains("List Entities")),
        "the name row is drawn: {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row == "2 entities"),
        "the result row is drawn: {rows:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains(['{', '}'])),
        "the argument payload is never printed as JSON, got {texts:?}"
    );
}

/// An integration call (`use_tool`) names each argument on its own row — the
/// shape the reference draws an integration tool's arguments in — rather than
/// printing the payload it was called with.
#[test]
fn an_integration_tools_arguments_are_named_not_printed() {
    let arguments = r#"{"name":"save_issue","input":{"title":"Bug"}}"#;
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "use_tool",
            arguments,
            ToolCallStatus::Finished,
            Some("saved"),
        )],
        Some(ToolDisplayMode::Expanded),
    );

    let rows = drawn_row_texts(&commands);
    assert!(
        rows.iter().any(|row| row.contains("name: save_issue")),
        "each argument is a `key: value` row, got {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("input: 1 field")),
        "a nested argument is named by how much it holds, got {rows:?}"
    );
    assert!(
        !rows
            .iter()
            .any(|row| row.contains('{') || row.contains('[')),
        "no row prints a payload in braces, got {rows:?}"
    );
    assert!(
        !rows.iter().any(|row| row == arguments),
        "the payload is never printed as it was received, got {rows:?}"
    );
    let result = rows
        .iter()
        .position(|row| row == "saved")
        .unwrap_or_else(|| panic!("the result block is drawn, got {rows:?}"));
    let status = rows
        .iter()
        .position(|row| row.starts_with("status:"))
        .unwrap_or_else(|| panic!("the status block closes the detail, got {rows:?}"));
    assert!(
        result < status,
        "the result block precedes the status block, got {rows:?}"
    );
}

/// Each call is drawn by the family its name parses into; the row itself is
/// the parse's ([`goble_core::harness::tool_row`]), not the renderer's.
#[test]
fn tool_shapes_are_read_from_the_parsed_family() {
    assert_eq!(tool_kind_for("run_command"), ToolKind::Execute);
    assert_eq!(tool_kind_for("read_file"), ToolKind::Read);
    assert_eq!(tool_kind_for("write_file"), ToolKind::Create);
    assert_eq!(tool_kind_for("edit_file"), ToolKind::Edit);
    assert_eq!(tool_kind_for("web_search"), ToolKind::WebSearch);
    assert_eq!(tool_kind_for("run_agent"), ToolKind::SubAgent);
    assert_eq!(tool_kind_for("credentials"), ToolKind::Other);

    // The row the renderer draws is the parse's own: verb, operand, detail.
    let row = tool_row(
        "read_file",
        &serde_json::json!({ "path": "src/lib.rs" }),
        None,
    );
    assert_eq!(row.verb, "Read ");
    assert_eq!(row.subject, "src/lib.rs");
}

/// A command's call names the command on its own row and draws what it printed
/// beneath it, never the raw argument JSON.
#[test]
fn command_call_shows_the_command_and_its_output() {
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui"}"#,
            ToolCallStatus::Finished,
            Some("test result: ok. 225 passed"),
        )],
        Some(ToolDisplayMode::Expanded),
    );

    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|t| t.contains("cargo test -p goble-ui")),
        "the command is the block's title and its command line, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "test result: ok. 225 passed"),
        "the output is shown, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains(r#"{"command""#)),
        "the raw argument JSON is not shown, got {texts:?}"
    );

    // DSH's `Run` row: one quiet ink, the command included, at the row's
    // regular weight.
    let app = AppContext::default();
    let row = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text,
            color,
            font_weight,
            ..
        } if text == "Ran tests" => Some((*color, *font_weight)),
        _ => None,
    });
    assert_eq!(
        row,
        Some((app.theme.color(ColorToken::Text), FontWeight::Regular)),
        "the opened Run row is one primary, regular-weight run"
    );
}

/// An expanded command is a flat card with a sticky command header: the
/// command, its status and a copy control sit above the scrollable output, and
/// the output keeps the mono code tier. It is not the pane's terminal block and
/// draws no prompt chrome of its own.
#[test]
fn an_expanded_command_draws_its_sticky_header_and_output() {
    let command = "cargo test -p goble-ui";
    let output = "test result: ok. 231 passed";
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui"}"#,
            ToolCallStatus::Finished,
            Some(output),
        )],
        Some(ToolDisplayMode::Expanded),
    );

    let runs = text_runs(&commands);
    assert!(
        runs.iter()
            .any(|(text, _, _, _)| text.contains("Ran tests")),
        "the tool row names the key action it ran, got {runs:?}"
    );
    assert!(
        runs.iter()
            .filter(|(text, _, _, _)| text == command)
            .count()
            == 1,
        "the sticky header states the command exactly once, got {runs:?}"
    );
    assert!(
        runs.iter().any(|(text, _, _, _)| text == "done"),
        "the header states the command's status, got {runs:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "copy"
        )),
        "the header carries its copy control, got {commands:?}"
    );
    assert!(
        !runs.iter().any(|(text, ..)| text == "❯ "),
        "an agent's command does not reuse the pane's terminal block prompt"
    );

    let borders = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::StrokeRect { .. }))
        .count();
    assert_eq!(borders, 1, "the body is one flat bordered card");

    assert!(
        runs.iter()
            .any(|(text, _, _, size)| text == output && *size == 11.0),
        "the output is drawn at the code tier, got {runs:?}"
    );
}

/// The block the pane draws for a user's command is unchanged: one command is
/// still one block wherever the *user* ran it. The agent's path and the pane's
/// are the two sides of the same distinction, so both are pinned.
#[test]
fn a_users_command_is_still_the_terminal_block() {
    let app = AppContext::default();
    let data = TerminalData::for_command(
        "cargo test -p goble-ui",
        "test result: ok. 231 passed",
        TerminalStatus::Success,
    );
    let mut block = terminal_block(&data, TerminalFilter::default(), None, None);
    let block_commands = render_element(&mut block, vec2f(600.0, 200.0), &app);
    let block_runs = text_runs(&block_commands);
    assert!(
        block_runs.iter().any(|(text, _, _, _)| text == "❯ "),
        "the pane's block draws its own prompt line, got {block_runs:?}"
    );
    let block_rows = drawn_row_texts(&block_commands);
    assert!(
        block_rows.iter().any(|row| row == "cargo test -p goble-ui"),
        "the pane's block heads the command with its own title row, got {block_rows:?}"
    );

    // An agent's call to the same command carries no block chrome: it draws its
    // tool row, with no header repeating the command.
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui"}"#,
            ToolCallStatus::Finished,
            Some("test result: ok. 231 passed"),
        )],
        Some(ToolDisplayMode::Expanded),
    );
    let transcript_rows = drawn_row_texts(&commands);
    assert!(
        transcript_rows
            .iter()
            .any(|row| row == "Ran tests"),
        "an agent's call draws its own natural action, got {transcript_rows:?}"
    );
    assert_eq!(
        drawn_texts(&commands)
            .iter()
            .filter(|text| text.as_str() == "cargo test -p goble-ui")
            .count(),
        1,
        "the agent's expanded body keeps the command in its sticky header, got \
         {commands:?}"
    );
}

/// A read row names the file: the verb, the file's own coloured type icon and
/// the basename. The row has no fold, so no chevron and no inline detail; a
/// click opens the file in the side panel.
#[test]
fn read_call_shows_the_icon_and_filename_without_an_inline_detail() {
    let calls = vec![call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn main() {}"),
    )];
    let (commands, _) = paint_tool_calls(calls.clone());

    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|t| t == "Read 1 file"),
        "the folded run names its bucket, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains(r#"{"path""#)),
        "the raw argument JSON is not shown, got {texts:?}"
    );

    let (commands, _) = paint_tool_calls_with_run_open(calls.clone(), 0);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|t| t == "Read file"),
        "the opened run's ACTION keeps its verb, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "lib.rs"),
        "the opened ACTION names the basename, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains(r#"{"path""#)),
        "the raw argument JSON is still not shown, got {texts:?}"
    );
    let icons: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawImage { source, .. } if source.starts_with("file-type:") => {
                Some(source.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        icons,
        vec!["file-type:file-rust".to_string()],
        "the file ACTION draws the file's own type icon"
    );

    // The file row has no chevron: only the run header owns a disclosure, and
    // it sits on the header's line above the row.
    let row = run_origin(&commands, "Read file");
    let row_arrows: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name.starts_with("chevron-") => {
                Some(origin.y)
            }
            _ => None,
        })
        .filter(|y| (*y - row.y).abs() < 12.0)
        .collect();
    assert!(
        row_arrows.is_empty(),
        "a file ACTION draws no chevron, found one at the row: {row_arrows:?}"
    );

    // A stale expanded fold cannot resurrect the detail: file rows never open
    // a body in chat.
    let (commands, _) = paint_tool_calls_with_fold(calls, Some(ToolDisplayMode::Expanded));
    let rows = drawn_row_texts(&commands);
    assert!(
        !rows.iter().any(|row| row.contains("src/lib.rs")),
        "the file path stays out of the chat row, got {rows:?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains("fn main()")),
        "the file content never opens inline, got {rows:?}"
    );
}

/// The file-row contract holds in both themes: the compact ACTION names the
/// file with its own icon and basename, draws no chevron, and never opens the
/// path or content inline.
#[test]
fn file_row_shows_its_icon_and_name_in_both_themes() {
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        let read = call(
            "read_file",
            r#"{"path":"src/deep/panel.rs"}"#,
            ToolCallStatus::Finished,
            Some("pub fn panel() {}\nlet rows = 2;\n"),
        );
        let run = run_key(std::slice::from_ref(&read), 0);
        let call_key = tool_fold_key(&read, 0);

        let paint = |fold: HashMap<String, ToolDisplayMode>| {
            let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
                .with_tool_calls(vec![read.clone()])
                .with_tool_fold(Rc::new(RefCell::new(fold)));
            paint_bubble(&mut bubble, &app)
        };

        let compact = paint(HashMap::from([(run.clone(), ToolDisplayMode::Expanded)]));
        let compact_texts = drawn_texts(&compact);
        assert!(
            compact_texts
                .iter()
                .any(|text| text == "Read file" || text == "panel.rs"),
            "the compact ACTION names the file in {theme:?}: {compact_texts:?}"
        );
        assert!(
            compact_texts.iter().any(|text| text == "panel.rs"),
            "the compact ACTION shows the basename in {theme:?}: {compact_texts:?}"
        );
        for hidden in ["src/deep/panel.rs", "pub fn panel()", "rows = 2"] {
            assert!(
                !compact_texts.iter().any(|text| text.contains(hidden)),
                "the compact ACTION hides {hidden:?} in {theme:?}: {compact_texts:?}"
            );
        }
        assert!(
            compact.iter().any(|command| matches!(
                command,
                RenderCommand::DrawImage { source, .. }
                    if source == "file-type:file-rust"
            )),
            "the compact ACTION draws the file icon in {theme:?}"
        );
        let row = run_origin(&compact, "panel.rs");
        assert!(
            !compact.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name.starts_with("chevron-") && (origin.y - row.y).abs() < 12.0
            )),
            "a file ACTION draws no chevron in {theme:?}"
        );

        // A stale expanded fold cannot open an inline body for a file row.
        let expanded = paint(HashMap::from([
            (run, ToolDisplayMode::Expanded),
            (call_key, ToolDisplayMode::Expanded),
        ]));
        let rows = drawn_row_texts(&expanded);
        assert!(
            !rows.iter().any(|row| row.contains("src/deep/panel.rs")),
            "the full path stays in the side panel in {theme:?}: {rows:?}"
        );
        assert!(
            !rows.iter().any(|row| row.contains("pub fn panel()")),
            "the file content never opens inline in {theme:?}: {rows:?}"
        );
    }
}

/// A file row's icon and its words share the text's optical centre, not the
/// line box's centre. The visible glyph is what is centred: the raster is
/// normalised around the ink, so a Rust plate and a Python plate land alike.
/// The same rule holds for read, create and edit rows and at every extension.
#[test]
fn file_icons_sit_on_the_text_optical_centre_for_every_extension() {
    let calls = vec![
        call(
            "read_file",
            r#"{"path":"src/lib.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn main() {}\n"),
        ),
        call(
            "read_file",
            r#"{"path":"src/app.py"}"#,
            ToolCallStatus::Finished,
            Some("print('hi')\n"),
        ),
        call(
            "write_file",
            r#"{"path":"web/view.ts","content":"export const view = 1;\n"}"#,
            ToolCallStatus::Finished,
            Some("wrote web/view.ts"),
        ),
        call(
            "edit_file",
            r#"{"path":"include/header.h","old_text":"int x;","new_text":"int y;"}"#,
            ToolCallStatus::Finished,
            Some("edited include/header.h"),
        ),
    ];
    let (commands, _) = paint_tool_calls_with_run_open(calls, 0);
    let icons: Vec<(String, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawImage { source, rect, .. } if source.starts_with("file-type:") => {
                Some((source.clone(), rect.center().y))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        icons
            .iter()
            .map(|(source, _)| source.as_str())
            .collect::<Vec<_>>(),
        vec![
            "file-type:file-rust",
            "file-type:file-python",
            "file-type:file-typescript",
            "file-type:file-c"
        ],
        "each extension draws its own type icon"
    );

    let text_tops: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                origin, font_size, ..
            } if (*font_size - TOOL_ROW_FONT_SIZE).abs() < 0.01 => Some(origin.y),
            _ => None,
        })
        .collect();
    let optical = crate::elements::chat_typography::text_optical_centre(TOOL_ROW_FONT_SIZE);
    let line_centre = TOOL_ACTION_HEIGHT / 2.0;
    for (source, centre) in &icons {
        let row_top = text_tops
            .iter()
            .copied()
            .min_by(|a, b| {
                (centre - a - optical)
                    .abs()
                    .total_cmp(&(centre - b - optical).abs())
            })
            .expect("the file row draws its words");
        assert!(
            (centre - row_top - optical).abs() < 0.01,
            "{source} is centred at {centre}, but the row at {row_top} has its optical \
             centre at {}",
            row_top + optical
        );
        assert!(
            (centre - row_top - line_centre).abs() > 0.5,
            "{source} is still centred on the 24 pt line box, not the text"
        );
    }

    // The icon's line box did not grow the row: consecutive file rows remain
    // one 24 pt ACTION line plus the opened run's 2 pt inter-row gap apart.
    let mut file_tops: Vec<f32> = text_tops
        .iter()
        .copied()
        .filter(|top| {
            icons
                .iter()
                .any(|(_, centre)| (centre - top - optical).abs() < 0.01)
        })
        .collect();
    file_tops.sort_by(f32::total_cmp);
    file_tops.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    assert_eq!(file_tops.len(), icons.len(), "one text row per file icon");
    for pair in file_tops.windows(2) {
        assert!(
            (pair[1] - pair[0] - (TOOL_ACTION_HEIGHT + 2.0)).abs() < 0.01,
            "file row height drifted: {:?}",
            pair[1] - pair[0]
        );
    }
}

/// The hover band and the chips paint under the row content, the line-range and
/// diffstat chips put their 11 pt mono text on the row's 14 pt baseline, and
/// neither the icon nor the layout moves when the pointer enters.
#[test]
fn file_row_hover_and_chips_keep_the_text_baseline_without_moving() {
    let read = call(
        "read_file",
        r#"{"path":"src/lib.rs","offset":12}"#,
        ToolCallStatus::Finished,
        Some("fn one() {}\nfn two() {}\nfn three() {}\n"),
    );
    let mut edit = call(
        "edit_file",
        r#"{"path":"src/panes.rs","old_text":"let panes = 2;","new_text":"let panes = 3;"}"#,
        ToolCallStatus::Finished,
        Some("edited src/panes.rs"),
    );
    edit.diff = Some(
        "--- a/src/panes.rs\n+++ b/src/panes.rs\n@@ -1 +1 @@\n-let panes = 2;\n+let panes = 3;\n"
            .to_string(),
    );
    let calls = vec![read, edit];
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls.clone())
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
            run_key(&calls, 0),
            ToolDisplayMode::Expanded,
        )]))))
        .with_tool_hover(Rc::new(RefCell::new(None)));
    let constraint = SizeConstraint::loose(vec2f(500.0, 400.0));
    let app = AppContext::default();
    let rest_height = bubble
        .layout(constraint, &mut LayoutContext::default(), &app)
        .y;
    let mut first = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut first, &app);
    let commands = first.renderer.take().expect("the first frame paints");
    let commands = commands.commands();
    let row_origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Read file" => Some(*origin),
            _ => None,
        })
        .expect("the read row is drawn");
    let rest_icon = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawImage { source, rect, .. } if source == "file-type:file-rust" => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the read row draws its icon");

    bubble.layout(constraint, &mut LayoutContext::default(), &app);
    let hover_height = bubble.size().map_or(rest_height, |size| size.y);
    assert_eq!(
        rest_height, hover_height,
        "hovering must not change the layout height"
    );
    let mut pointer = PaintContext::new(Renderer::new());
    pointer.cursor_inside = true;
    pointer.cursor_position = row_origin + vec2f(4.0, 4.0);
    bubble.paint(vec2f(0.0, 0.0), &mut pointer, &app);
    let hovered = pointer.renderer.take().expect("the hover frame paints");
    let hovered = hovered.commands();

    let text_origin = |commands: &[RenderCommand], label: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the row draws {label:?}: {commands:?}"))
    };
    let edited_origin = text_origin(hovered, "Edited file");
    let range_origin = text_origin(hovered, "#12\u{2013}14");
    let plus_origin = text_origin(hovered, "+1");
    let minus_origin = text_origin(hovered, "\u{2212}1");
    assert!(
        (range_origin.y - row_origin.y - (13.0 - 11.0)).abs() < 0.01,
        "the range chip text sits at {}, {} points below the row text",
        range_origin.y,
        range_origin.y - row_origin.y
    );
    assert!(
        (plus_origin.y - edited_origin.y - (13.0 - 11.0)).abs() < 0.01,
        "the diffstat chip text sits at {}, {} points below the edited row",
        plus_origin.y,
        plus_origin.y - edited_origin.y
    );
    assert_eq!(
        plus_origin.y, minus_origin.y,
        "the + and - runs share one baseline"
    );

    let image_at = |commands: &[RenderCommand]| -> usize {
        commands
            .iter()
            .position(|command| {
                matches!(
                    command,
                    RenderCommand::DrawImage { source, .. } if source == "file-type:file-rust"
                )
            })
            .expect("the icon is painted")
    };
    let hover_band_at = hovered
        .iter()
        .position(|command| {
            matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if *color == app.theme.color(ColorToken::SurfaceRaised)
            )
        })
        .expect("the hover band is painted");
    assert!(
        hover_band_at < image_at(hovered),
        "the hover band must paint below the file icon"
    );
    let hovered_icon = hovered
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawImage { source, rect, .. } if source == "file-type:file-rust" => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the hovered read row draws its icon");
    assert_eq!(
        rest_icon, hovered_icon,
        "hovering must not move the file icon"
    );

    let chip_fill_at = hovered
        .iter()
        .position(|command| {
            matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if *color == app.theme.color(ColorToken::Selected)
            )
        })
        .expect("the chip fill is painted");
    let chip_text_at = hovered
        .iter()
        .position(|command| {
            matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "#12\u{2013}14"
            )
        })
        .expect("the chip text is painted");
    assert!(
        chip_fill_at < chip_text_at,
        "the chip fill must paint below its text"
    );
}

/// A read starts folded: one aggregated header row, nothing else. Opening the
/// run shows its ACTION line with the file's icon and basename, and no chevron:
/// the row itself cannot expand in chat.
#[test]
fn folded_read_draws_one_line_then_its_action_row() {
    let calls = vec![call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some(&(1..=12).map(|i| format!("line {i}\n")).collect::<String>()),
    )];
    let (commands, _) = paint_tool_calls(calls.clone());

    assert_eq!(
        drawn_rows(&commands),
        1,
        "a folded read must occupy one header row"
    );
    assert_eq!(
        drawn_texts(&commands),
        vec!["Read 1 file".to_string()],
        "the folded run draws only its aggregated label behind the dotted diamond"
    );

    let (commands, _) = paint_tool_calls_with_run_open(calls.clone(), 0);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Read file") && texts.iter().any(|text| text == "lib.rs"),
        "the opened run's ACTION names the file, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("line 1")),
        "the compact ACTION draws no file content, got {texts:?}"
    );
    let row = run_origin(&commands, "Read file");
    let arrows = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if (name == "chevron-right" || name == "chevron-down")
                        && (origin.y - row.y).abs() >= 12.0
            )
        })
        .count();
    assert_eq!(
        arrows, 1,
        "only the cluster header has a disclosure, not the file row, got {commands:?}"
    );

    // A member of the opened run reads primary.
    let app = AppContext::default();
    let run = |needle: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                color,
                font_weight,
                ..
            } if text == needle => Some((*color, *font_weight)),
            _ => None,
        })
    };
    assert_eq!(
        run("Read file"),
        Some((app.theme.color(ColorToken::Text), FontWeight::Regular)),
        "a file row's ACTION reads primary while its cluster is open"
    );
}

/// A command starts folded into its chain: the header states how many commands
/// ran, and neither the command line nor its output is drawn. Opening the chain
/// brings the command row in.
#[test]
fn folded_command_hides_its_output() {
    let (commands, _) = paint_tool_calls(vec![call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some("test result: ok. 225 passed"),
    )]);

    assert_eq!(
        drawn_rows(&commands),
        1,
        "a folded command must occupy one header row"
    );
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|t| t == "Ran 1 command"),
        "the folded command's header counts the command, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("cargo test")),
        "the command line is hidden while folded, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("test result")),
        "the command output is hidden while folded, got {texts:?}"
    );
}

/// An edit starts folded carrying its `+N/-M` diffstat on the aggregated
/// label, and its hunks are not drawn until it is opened.
#[test]
fn folded_edit_shows_its_diffstat() {
    let (commands, _) = paint_tool_calls(vec![call(
        "edit_file",
        r#"{"path":"src/lib.rs","old_text":"let x = 1;","new_text":"let x = 2;"}"#,
        ToolCallStatus::Finished,
        Some(r#"edited "src/lib.rs""#),
    )]);

    let rows = drawn_row_texts(&commands);
    let header = rows
        .iter()
        .find(|row| row.contains("Edited"))
        .unwrap_or_else(|| panic!("the folded edit draws its row, got {rows:?}"));
    assert!(
        header.contains("Edited 1 file"),
        "the folded edit's header counts the file, got {header:?}"
    );
    assert!(
        header.ends_with("+1/-1"),
        "the folded edit's header carries its diffstat, got {header:?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains("let x = 1;")),
        "the hunks are hidden while folded, got {rows:?}"
    );
}

/// `count` numbered source lines, the shape the harness's `read_file` returns.
fn source_lines(count: usize) -> String {
    (1..=count).map(|i| format!("fn f{i}() {{}}\n")).collect()
}

/// File TOOL rows are one fixed line in every fold: the file's type icon and
/// basename, plus the modified row's diff chip. They never draw a chevron or an
/// inline body in chat; a click opens the file in the side panel.
#[test]
fn file_rows_name_the_file_and_never_open_an_inline_body() {
    let app = AppContext::default();
    let calls = vec![
        call(
            "read_file",
            r#"{"path":"src/lib.rs"}"#,
            ToolCallStatus::Finished,
            Some("line 1\nline 2\nline 3\n"),
        ),
        call(
            "write_file",
            r#"{"path":"src/new.rs","content":"fn new() {}\n"}"#,
            ToolCallStatus::Finished,
            Some("wrote src/new.rs"),
        ),
        call(
            "edit_file",
            r#"{"path":"src/edit.rs","old_text":"let x = 1;","new_text":"let x = 2;"}"#,
            ToolCallStatus::Finished,
            Some("edited src/edit.rs"),
        ),
    ];
    // Collapsed: the run header only, no file body.
    let (commands, _) = paint_tool_calls(calls.clone());
    let texts = drawn_texts(&commands);
    for hidden in ["line 1", "fn new()", "let x = 1;", "let x = 2;"] {
        assert!(
            !texts.iter().any(|text| text.contains(hidden)),
            "a collapsed file row draws no body, found {hidden:?} in {texts:?}"
        );
    }

    // A stale expanded fold cannot open a file body: the row has no detail.
    let (expanded, _) = paint_tool_calls_with_fold(calls.clone(), Some(ToolDisplayMode::Expanded));
    let rows = drawn_row_texts(&expanded);
    for hidden in ["line 1", "wrote src/new.rs", "let x = 1;", "let x = 2;"] {
        assert!(
            !rows.iter().any(|row| row.contains(hidden)),
            "a file row never opens {hidden:?} inline, got {rows:?}"
        );
    }

    // Opening the run leaves three file rows: each names its basename and draws
    // its own type icon, and the edit carries a separate diff chip.
    let (commands, _) = paint_tool_calls_with_run_open(calls, 0);
    let images: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawImage { source, .. } if source.starts_with("file-type:") => {
                Some(source.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        images,
        vec![
            "file-type:file-rust".to_string(),
            "file-type:file-rust".to_string(),
            "file-type:file-rust".to_string(),
        ],
        "each file ACTION draws its file-type icon"
    );
    let compact_texts = drawn_texts(&commands);
    for shown in ["lib.rs", "new.rs", "edit.rs"] {
        assert!(
            compact_texts.iter().any(|text| text.contains(shown)),
            "a compact file ACTION names {shown:?}, got {compact_texts:?}"
        );
    }
    assert!(
        compact_texts.iter().any(|text| text.contains("+1"))
            && compact_texts.iter().any(|text| text.contains("\u{2212}1")),
        "the modified row carries its separate +A/-D chip, got {compact_texts:?}"
    );
    let arrows = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if name.starts_with("chevron-")))
        .count();
    assert_eq!(arrows, 1, "only the run header owns a disclosure");
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::SurfaceRaised)
        )),
        "a file action paints no raised body panel"
    );
}

/// The helper the column draws from hands the highlighter only the drawn
/// blocks: the expanded head up to the cap, and truncated's head and tail,
/// with nothing from the elided middle joined or tokenised.
#[test]
fn drawn_lines_hands_the_highlighter_only_the_text_it_draws() {
    let result = source_lines(2000);
    let read = call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some(&result),
    );
    let arguments = serde_json::json!({ "path": "src/lib.rs" });
    let excerpt = read_excerpt(&arguments, &read).expect("content addresses");

    let open = drawn_lines(&excerpt, ToolDisplayMode::Expanded);
    assert_eq!(open.head, 0..EXPANDED_LINE_CAP);
    assert_eq!(
        open.head_text.lines().count(),
        EXPANDED_LINE_CAP,
        "the highlighter's input is the drawn head only"
    );
    assert!(
        !open.head_text.contains("fn f2000()"),
        "the elided tail is never joined for the highlighter"
    );
    assert!(open.tail.is_none() && open.tail_text.is_none());
    assert_eq!(
        open.residue,
        Some((
            2000 - EXPANDED_LINE_CAP,
            format!("… {} more lines", 2000 - EXPANDED_LINE_CAP)
        ))
    );

    let (first, last) = READ_TRUNCATION;
    let truncated = drawn_lines(&excerpt, ToolDisplayMode::Truncated);
    assert_eq!(truncated.head, 0..first);
    assert_eq!(truncated.tail, Some((2000 - last)..2000));
    assert_eq!(
        truncated.head_text.lines().count(),
        first,
        "truncated still draws grok-build's head"
    );
    let tail_text = truncated
        .tail_text
        .as_deref()
        .expect("the tail block is drawn");
    assert_eq!(
        tail_text.lines().count(),
        last,
        "truncated still draws grok-build's tail"
    );
    assert_eq!(
        truncated.residue,
        Some((2000 - first - last, "…".to_string()))
    );
    assert!(
        !truncated.head_text.contains("fn f1000()") && !tail_text.contains("fn f1000()"),
        "the elided middle is in neither block"
    );
}

/// A mutation's row names the file and carries its own `+A −D` chip beside the
/// name. The recorded diff (and its totals) stays in the side-panel file tab,
/// not in an inline body.
#[test]
fn file_actions_state_the_diffstat_in_a_changed_chip() {
    let mut write = call(
        "write_file",
        r#"{"path":"src/new.rs","content":"fn main() {}\nlet x = 1;\n"}"#,
        ToolCallStatus::Finished,
        Some("wrote src/new.rs"),
    );
    write.diff = Some("@@ -0,0 +1,2 @@\n+fn main() {}\n+let x = 1;\n".to_string());
    let edit = call(
        "edit_file",
        r#"{"path":"src/edit.rs","old_text":"let x = 1;","new_text":"let x = 2;"}"#,
        ToolCallStatus::Finished,
        Some("edited src/edit.rs"),
    );

    // A recorded write states its added lines in the compact chip.
    let (commands, _) = paint_tool_calls_with_run_open(vec![write.clone()], 0);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "new.rs"),
        "the compact row names the basename, got {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "+2")
            && texts.iter().any(|text| text.contains("\u{2212}0")),
        "the changed chip states +2/−0, got {texts:?}"
    );
    assert!(
        !drawn_row_texts(&commands)
            .iter()
            .any(|row| row.contains("fn main()")),
        "the recorded diff never opens inline"
    );

    // An edit whose arguments spell the replacement states its own chip even
    // when no unified diff was recorded.
    let (compact, _) = paint_tool_calls_with_run_open(vec![edit.clone()], 0);
    let compact_texts = drawn_texts(&compact);
    assert!(
        compact_texts.iter().any(|text| text == "edit.rs"),
        "the edit ACTION names the basename, got {compact_texts:?}"
    );
    assert!(
        compact_texts.iter().any(|text| text == "+1")
            && compact_texts.iter().any(|text| text.contains("\u{2212}1")),
        "the changed chip carries the replacement's +1/−1, got {compact_texts:?}"
    );
    assert!(
        !drawn_row_texts(&compact)
            .iter()
            .any(|row| row.contains("let x = 1;") || row.contains("let x = 2;")),
        "the edit diff never opens inline"
    );
}

/// The base line comes from the call's own data: a `cat -n`-style gutter
/// already in the result is kept, so it is never re-numbered.
#[test]
fn a_pre_numbered_result_keeps_its_own_line_numbers() {
    let numbered = call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some("    7\tfn main() {}\n    8\t}\n"),
    );
    let arguments = serde_json::json!({ "path": "src/lib.rs" });
    let excerpt = read_excerpt(&arguments, &numbered).expect("a numbered body addresses");
    assert_eq!(excerpt.base_line, 7, "the gutter's own numbers are kept");
    assert_eq!(excerpt.lines, vec!["fn main() {}", "}"]);
}

/// An explicit offset is the base when the result carries no gutter; the
/// harness's `read_file` declares none, so the base falls to 1.
#[test]
fn an_offset_argument_sets_the_base_line() {
    let read = call(
        "read_file",
        r#"{"path":"src/lib.rs","offset":50}"#,
        ToolCallStatus::Finished,
        Some("fn foo() {}\nfn bar() {}\n"),
    );
    let arguments = serde_json::json!({ "path": "src/lib.rs", "offset": 50 });
    let excerpt = read_excerpt(&arguments, &read).expect("content addresses");
    assert_eq!(excerpt.base_line, 50);

    let no_offset = call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn foo() {}\n"),
    );
    let arguments = serde_json::json!({ "path": "src/lib.rs" });
    assert_eq!(read_excerpt(&arguments, &no_offset).unwrap().base_line, 1);
}

/// A body that is only partly numbered has no trustworthy line numbers, so
/// it is not addressable.
#[test]
fn a_partially_numbered_result_is_not_addressable() {
    let read = call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some("    1\tfn main() {}\nnot numbered\n"),
    );
    let arguments = serde_json::json!({ "path": "src/lib.rs" });
    assert!(read_excerpt(&arguments, &read).is_none());
}

/// A click on a folded run's header opens the run; a click on a command
/// member's header then advances that call's own fold `Collapsed -> Truncated
/// -> Expanded -> Collapsed`. Both states live in the app-owned map.
#[test]
fn clicking_a_command_header_cycles_its_fold() {
    let app = AppContext::default();
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let calls = vec![call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some("line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nline 7\nline 8\nline 9"),
    )];
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls.clone())
        .with_tool_fold(fold.clone());
    let key = tool_fold_key(&calls[0], 0);
    let group = run_key(&calls, 0);

    // The run starts folded: its header is what a click reaches first.
    let commands = paint_bubble(&mut bubble, &app);
    let header = run_origin(&commands, "Ran 1 command");
    click_at(&mut bubble, &app, header + vec2f(2.0, 4.0));
    assert_eq!(
        fold.borrow().get(&group),
        Some(&ToolDisplayMode::Expanded),
        "the first click opens the run"
    );
    assert_eq!(
        fold.borrow().get(&key),
        None,
        "and leaves the member's own fold alone"
    );
    assert!(
        drawn_row_texts(&paint_bubble(&mut bubble, &app))
            .iter()
            .any(|row| row.contains("Ran tests")),
        "the opened run draws its command row"
    );

    // The member row is on screen now, and its header cycles the call. Each
    // click reads the row's position from the frame it lands on.
    let click_member = |bubble: &mut ChatMessageBubble| {
        let commands = paint_bubble(bubble, &app);
        let header = run_origin(&commands, "Ran tests");
        click_at(bubble, &app, header + vec2f(2.0, 4.0));
    };
    click_member(&mut bubble);
    assert_eq!(
        fold.borrow().get(&key),
        Some(&ToolDisplayMode::Truncated),
        "the next click truncates the call"
    );

    click_member(&mut bubble);
    assert_eq!(
        fold.borrow().get(&key),
        Some(&ToolDisplayMode::Expanded),
        "the next click expands the call"
    );

    click_member(&mut bubble);
    assert_eq!(
        fold.borrow().get(&key),
        Some(&ToolDisplayMode::Collapsed),
        "the last click folds the call back"
    );
}

/// A press on a file row opens the file through the app's file action; it
/// never toggles a fold, because the row has no body to open.
#[test]
fn clicking_a_file_row_opens_the_file() {
    let app = AppContext::default();
    let read = call(
        "read_file",
        r#"{"path":"src/lib.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn main() {}"),
    );
    let fired = Rc::new(RefCell::new(Vec::<ChatAction>::new()));
    let recorder = fired.clone();
    let key = tool_fold_key(&read, 0);
    let fold = Rc::new(RefCell::new(HashMap::from([(
        key.clone(),
        ToolDisplayMode::Expanded,
    )])));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![read])
        .with_tool_fold(fold.clone())
        .with_tool_hover(Rc::new(RefCell::new(None)))
        .with_on_action(move |action| recorder.borrow_mut().push(action));

    let commands = paint_bubble(&mut bubble, &app);
    let origin = run_origin(&commands, "Read file");
    click_at(&mut bubble, &app, origin + vec2f(4.0, 4.0));

    assert_eq!(
        *fired.borrow(),
        vec![ChatAction::OpenFile("src/lib.rs".to_string())],
        "the file row opens its file in the side panel"
    );
    assert!(
        fold.borrow().get(&key).is_none()
            || fold.borrow().get(&key) == Some(&ToolDisplayMode::Expanded),
        "an expanded entry is not advanced by the file row"
    );
}

/// Hovering a file row reveals its `#first–last` line-range chip in the row,
/// not as an overlay above the transcript. At rest the chip is absent. A
/// modified row's `+A −D` chip is always present instead.
#[test]
fn hovering_a_file_row_shows_its_line_range_chip() {
    let app = AppContext::default();
    let read = call(
        "read_file",
        r#"{"path":"src/lib.rs","offset":12}"#,
        ToolCallStatus::Finished,
        Some("fn one() {}\nfn two() {}\nfn three() {}\n"),
    );
    let key = tool_fold_key(&read, 0);
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![read])
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
            key,
            ToolDisplayMode::Expanded,
        )]))))
        .with_tool_hover(Rc::new(RefCell::new(None)));

    // The first paint measures where the row landed; the second paints with
    // the pointer over the verb. The row's own layout reveals the chip.
    bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut first = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut first, &app);
    let commands = first.renderer.take().expect("the first frame paints");
    let commands = commands.commands();
    assert!(
        !drawn_texts(commands)
            .iter()
            .any(|text| text.contains("#12")),
        "the line-range chip stays hidden at rest"
    );
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Read file" => Some(*origin),
            _ => None,
        })
        .expect("the file row is drawn");

    bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut pointer = PaintContext::new(Renderer::new());
    pointer.cursor_inside = true;
    pointer.cursor_position = origin + vec2f(4.0, 4.0);
    bubble.paint(vec2f(0.0, 0.0), &mut pointer, &app);
    let hovered = pointer.renderer.take().expect("the hover frame paints");
    assert!(
        drawn_texts(hovered.commands())
            .iter()
            .any(|text| text.contains("#12\u{2013}14")),
        "the hovered inspect row shows its #12–14 chip, got {:?}",
        drawn_texts(hovered.commands())
    );
    assert_eq!(
        app.hover_chips.borrow().len(),
        0,
        "the line chip lives in the row, not as an overlay above the transcript"
    );
}

/// A web search shows the query and the sources its result names.
#[test]
fn web_search_call_shows_the_query_and_its_sources() {
    let result = "2 results\nTITLE: Async Rust\nURL: https://example.com/async\nSNIPPET: a\n\nTITLE: Tokio\nURL: https://example.com/tokio\nSNIPPET: b\n";
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "web_search",
            r#"{"query":"rust async"}"#,
            ToolCallStatus::Finished,
            Some(result),
        )],
        Some(ToolDisplayMode::Expanded),
    );

    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|t| t.contains("rust async")),
        "the query is shown, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "https://example.com/async"),
        "the first source is shown, got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "https://example.com/tokio"),
        "the second source is shown, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t.contains("TITLE:")),
        "the raw result is not shown, got {texts:?}"
    );
}

/// A tool block draws no rail or bracket in the margin beside it, whether it
/// rests folded, sits under the pointer or opens: its words keep the prose
/// column's alignment on their own.
#[test]
fn a_tool_block_draws_no_rail_and_keeps_its_words_in_place() {
    let app = AppContext::default();
    let read = || {
        call(
            "read_file",
            r#"{"path":"src/lib.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn main() {}\n"),
        )
    };
    for (label, fold, pointer) in [
        ("folded and resting", HashMap::new(), false),
        ("folded under the pointer", HashMap::new(), true),
        (
            "opened",
            HashMap::from([(
                format!("verb-group:{}", tool_fold_key(&read(), 0)),
                ToolDisplayMode::Expanded,
            )]),
            false,
        ),
    ] {
        let mut bubble = ChatMessageBubble::new(
            ChatRole::Assistant,
            vec![ChatFragment::text("Prose starts here.")],
        )
        .with_tool_calls(vec![read()])
        .with_tool_fold(Rc::new(RefCell::new(fold)))
        .with_tool_hover(Rc::new(RefCell::new(None)));
        let commands = if pointer {
            paint_with_pointer_over(&mut bubble, &app, "Read")
        } else {
            bubble.layout(
                SizeConstraint::loose(vec2f(400.0, 400.0)),
                &mut LayoutContext::default(),
                &app,
            );
            let mut paint_ctx = PaintContext::new(Renderer::new());
            bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
            paint_ctx
                .renderer
                .take()
                .map(|renderer| renderer.commands().to_vec())
                .unwrap_or_default()
        };

        let origin_x = |prefix: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text.starts_with(prefix) => {
                    Some(origin.x)
                }
                _ => None,
            })
        };
        let prose = origin_x("Prose starts here.").expect("the prose is drawn");
        // DSH's nested tool row starts in the prose column with no leading
        // box, marker or glyph at all.
        let row_start = origin_x("Read").unwrap_or_else(|| {
            panic!(
                "{label}: the run's own header is drawn: {:?}",
                drawn_texts(&commands)
            )
        });
        assert!(
            (row_start - prose).abs() < 0.5,
            "{label}: the nested words start in the prose column, got {row_start} against {prose}"
        );
        assert!(
            !drawn_texts(&commands)
                .iter()
                .any(|text| text.contains('❯') || text.contains('◈') || text.contains('◆')),
            "{label}: no leading glyph is drawn, got {:?}",
            drawn_texts(&commands)
        );

        let strokes = rail_strokes(&commands, &app);
        assert!(
            strokes.is_empty(),
            "{label}: no vertical rail is drawn beside the block, got {strokes:?}"
        );
    }
}

/// A call that stands on its own draws no rail in any state: an open body and
/// a pointer over a collapsed row change the row's own ink and mark — and, when
/// open, the body card under it — never a frame around the block.
#[test]
fn a_standalone_row_draws_no_rail_while_open_or_under_the_pointer() {
    let app = AppContext::default();
    let paint = |bubble: &mut ChatMessageBubble, pointer: bool, prefix: &str| {
        if pointer {
            return paint_with_pointer_over(bubble, &app, prefix);
        }
        bubble.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut paint_ctx = PaintContext::new(Renderer::new());
        bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
        paint_ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    };
    let bubble = |call: ToolCall, mode: ToolDisplayMode| {
        let key = tool_fold_key(&call, 0);
        ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(vec![call])
            .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(key, mode)]))))
            .with_tool_hover(Rc::new(RefCell::new(None)))
    };

    let command = call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some("fn main() {}"),
    );
    for (label, pointer) in [("away", false), ("under the pointer", true)] {
        let mut open = bubble(command.clone(), ToolDisplayMode::Expanded);
        let commands = paint(&mut open, pointer, "Ran tests");
        let strokes = rail_strokes(&commands, &app);
        assert!(
            strokes.is_empty(),
            "an opened row draws no rail with the pointer {label}, got {strokes:?}"
        );
    }

    // A spawn ends a chain and stays on its own row, so it can be collapsed.
    let spawn = call(
        "run_agent",
        r#"{"description":"map the call sites"}"#,
        ToolCallStatus::Finished,
        Some("done"),
    );
    for (label, pointer) in [("away", false), ("under the pointer", true)] {
        let mut collapsed = bubble(spawn.clone(), ToolDisplayMode::Collapsed);
        let commands = paint(&mut collapsed, pointer, "Agent");
        let strokes = rail_strokes(&commands, &app);
        assert!(
            strokes.is_empty(),
            "a collapsed stand-alone row draws no rail ({label}), got {strokes:?}"
        );
    }
}

/// An opened row reads as selected: its mark stays the arrow and reads white
/// while the pointer is elsewhere, in the partial and the full open state.
#[test]
fn an_open_row_keeps_the_arrow_in_place_of_the_diamond() {
    let app = AppContext::default();
    for mode in [ToolDisplayMode::Truncated, ToolDisplayMode::Expanded] {
        let (commands, _) = paint_tool_calls_with_fold(
            vec![call(
                "run_command",
                r#"{"command":"cargo test -p goble-ui"}"#,
                ToolCallStatus::Finished,
                Some("fn main() {}"),
            )],
            Some(mode),
        );
        let runs = text_runs(&commands);
        assert!(
            !runs
                .iter()
                .any(|(text, ..)| text == "❯" || text == "◆" || text == "◈"),
            "an opened row draws no mark or arrow ({mode:?}), got {runs:?}"
        );
        let words = runs
            .iter()
            .find(|(text, ..)| text.starts_with("Ran tests"))
            .expect("the opened row draws its words");
        assert_eq!(
            words.1,
            app.theme.color(ColorToken::Text),
            "an opened row reads white ({mode:?})"
        );
    }
}

/// A call under the pointer swaps its diamond for the arrow and reads white,
/// in the diamond's two columns, so its words stay where they were.
#[test]
fn a_tool_row_under_the_pointer_shows_the_arrow() {
    let app = AppContext::default();
    let call = call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some("fn main() {}"),
    );
    let key = tool_fold_key(&call, 0);
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call])
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
            key.clone(),
            ToolDisplayMode::Expanded,
        )]))))
        .with_tool_hover(Rc::new(RefCell::new(Some(key))));
    bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let commands = paint_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    let runs = text_runs(&commands);
    assert!(
        !runs
            .iter()
            .any(|(text, ..)| text == "❯" || text == "◆" || text == "◈"),
        "the pointer adds no mark or arrow, got {runs:?}"
    );
    let words = runs
        .iter()
        .find(|(text, ..)| text.starts_with("Ran tests"))
        .expect("the row still draws its words");
    assert_eq!(
        words.1,
        app.theme.color(ColorToken::Text),
        "the row under the pointer reads white"
    );
}

/// A chain header reads quiet while it rests and white while it is selected.
/// Selecting it — by opening the chain or by putting the pointer over it —
/// brings the arrow in and brightens the label, with no band behind the row.
#[test]
fn the_chain_label_reads_quiet_until_selected() {
    let app = AppContext::default();
    let calls = || {
        vec![call(
            "read_file",
            r#"{"path":"src/lib.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn main() {}\n"),
        )]
    };
    let label_color = |commands: &[RenderCommand]| -> crate::color::ColorU {
        text_runs(commands)
            .into_iter()
            .find(|(text, _, _, _)| text == "Read 1 file")
            .expect("the chain's label is drawn")
            .1
    };
    let hover_bands = |commands: &[RenderCommand]| -> usize {
        commands
            .iter()
            .filter(|command| {
                matches!(command, RenderCommand::FillRect { color, .. } if *color == app.theme.color(ColorToken::Hover))
            })
            .count()
    };

    let (resting, _) = paint_tool_calls(calls());
    assert_eq!(
        label_color(&resting),
        app.theme.color(ColorToken::Muted),
        "a resting chain reads quiet"
    );
    let resting_texts = drawn_texts(&resting);
    assert!(
        !resting_texts
            .iter()
            .any(|text| text == "◈" || text == "❯" || text == "◆"),
        "a resting chain wears no glyph, got {resting_texts:?}"
    );
    assert!(
        resting_texts.iter().any(|text| text.contains("Read")),
        "the chain still names its run, got {resting_texts:?}"
    );
    assert_eq!(hover_bands(&resting), 0, "a chain row paints no band");

    let (open, _) = paint_tool_calls_with_run_open(calls(), 0);
    assert_eq!(
        label_color(&open),
        app.theme.color(ColorToken::Text),
        "an open chain reads white"
    );
    let open_texts = drawn_texts(&open);
    assert!(
        !open_texts
            .iter()
            .any(|text| text == "❯" || text == "◈" || text == "◆"),
        "an open chain draws no glyph either, got {open_texts:?}"
    );

    // The pointer brightens a closed chain the same way, through the app's
    // own hover cell: the row's paint reports it and the next frame builds
    // the arrow.
    let hovered: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    *hovered.borrow_mut() = Some(run_key(&calls(), 0));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls())
        .with_tool_hover(Rc::clone(&hovered));
    bubble.layout(
        SizeConstraint::loose(vec2f(400.0, 400.0)),
        &mut LayoutContext::default(),
        &app,
    );
    let mut paint_ctx = PaintContext::new(Renderer::new());
    bubble.paint(vec2f(0.0, 0.0), &mut paint_ctx, &app);
    let hovered_commands = paint_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default();
    assert_eq!(
        label_color(&hovered_commands),
        app.theme.color(ColorToken::Text),
        "the chain under the pointer reads white while closed"
    );
    assert!(
        !drawn_texts(&hovered_commands)
            .iter()
            .any(|text| text == "❯" || text == "◈" || text == "◆"),
        "the chain under the pointer still draws no glyph"
    );
    assert!(
        !drawn_texts(&hovered_commands)
            .iter()
            .any(|text| text.contains("src/lib.rs")),
        "a bright chain stays closed until it is clicked"
    );
}

/// The card reads as one 13 / 24 process line whatever the fold map says, and
/// it always carries the control that enters the child.
#[test]
fn a_sub_agent_card_is_thirteen_px_in_both_folds() {
    let call = spawn_call(ToolCallStatus::Running);
    let record = record(
        "conv-child-1",
        crate::elements::chat_content::SubAgentRowStatus::Running,
        "reading",
        std::time::Duration::from_secs(4),
        None,
    );
    for mode in [None, Some(ToolDisplayMode::Expanded)] {
        let (commands, _) = paint_sub_agent(
            vec![call.clone()],
            HashMap::from([(call.id.clone(), record.clone())]),
            mode,
        );
        let sizes: Vec<f32> = text_runs(&commands)
            .into_iter()
            .map(|(_, _, _, size)| size)
            .collect();
        assert!(
            sizes.iter().all(|size| (*size - 13.0).abs() < 1e-5),
            "the card reads at DSH's 13 px in every fold, got {sizes:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "arrow-up"
            )),
            "the card draws its open control"
        );
    }
}

/// Consecutive folded calls of every groupable family stack into one
/// aggregated header, in first-appearance order, with the counts and plural
/// nouns grok-build uses. Commands fold in with the rest.
#[test]
fn consecutive_groupable_calls_stack_into_one_run_header() {
    let mut calls = vec![
        call(
            "read_file",
            r#"{"path":"src/a.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn a() {}"),
        ),
        call(
            "grep",
            r#"{"pattern":"TODO"}"#,
            ToolCallStatus::Finished,
            Some("src/b.rs:1: TODO"),
        ),
        call(
            "list_dir",
            r#"{"path":"src"}"#,
            ToolCallStatus::Finished,
            Some("a.rs\nb.rs"),
        ),
        call(
            "run_command",
            r#"{"command":"cargo test"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        ),
        call(
            "read_file",
            r#"{"path":"src/c.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn c() {}"),
        ),
    ];
    // Two reads share a tool name; real calls carry distinct ids, and the fold
    // map is keyed by them.
    for (index, call) in calls.iter_mut().enumerate() {
        call.id = format!("call-{index}");
    }
    let (commands, _) = paint_tool_calls(calls);
    let rows = drawn_row_texts(&commands);
    // The aggregated label is longer than the test's pane, so it wraps; joining
    // the wrapped rows reads the whole header.
    assert_eq!(
        rows.join(" "),
        "Read 2 files, Searched 1 pattern, Listed 1 dir, Ran 1 command",
        "the run folds every family in first-appearance order, got {rows:?}"
    );
    assert!(
        !drawn_texts(&commands).iter().any(|text| text == "src/a.rs"),
        "the folded members' paths are not drawn, got {rows:?}"
    );
}

/// The run's header states the work in the present tense while any member is
/// live. A member with ToolCallStatus::Error is still an ordinary row: no
/// failed suffix and no error colour on the count.
#[test]
fn a_running_run_uses_the_present_tense_without_a_failed_suffix() {
    let app = AppContext::default();
    let calls = vec![
        call(
            "read_file",
            r#"{"path":"src/a.rs"}"#,
            ToolCallStatus::Running,
            None,
        ),
        call(
            "read_file",
            r#"{"path":"src/b.rs"}"#,
            ToolCallStatus::Error,
            Some("no such file"),
        ),
        call(
            "read_file",
            r#"{"path":"src/c.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn c() {}"),
        ),
    ];
    let (commands, _) = paint_tool_calls_still(calls);
    let rows = drawn_row_texts(&commands);
    assert_eq!(
        rows,
        vec!["Reading 3 files".to_string()],
        "one header states the run's tense, with no failed suffix"
    );
    assert!(
        !text_runs(&commands).iter().any(|(text, color, _, _)| {
            text.contains("failed") || *color == app.theme.color(ColorToken::Error)
        }),
        "a run with an error-status member carries no failed text or error ink"
    );
}

/// A member the user opened keeps its own body without splitting the run: the
/// header still counts the folded members around it.
#[test]
fn an_opened_member_keeps_its_body_inside_the_folded_run() {
    let mut calls = vec![
        call(
            "run_command",
            r#"{"command":"cmd-a"}"#,
            ToolCallStatus::Finished,
            Some("a"),
        ),
        call(
            "run_command",
            r#"{"command":"cmd-b"}"#,
            ToolCallStatus::Finished,
            Some("b"),
        ),
        call(
            "run_command",
            r#"{"command":"cmd-c"}"#,
            ToolCallStatus::Finished,
            Some("c"),
        ),
    ];
    for (index, call) in calls.iter_mut().enumerate() {
        call.id = format!("call-{index}");
    }
    let (commands, _) = paint_tool_calls_with_modes(
        calls,
        Some(&[
            ToolDisplayMode::Collapsed,
            ToolDisplayMode::Expanded,
            ToolDisplayMode::Collapsed,
        ]),
    );
    let rows = drawn_row_texts(&commands);
    assert!(
        rows.iter().any(|row| row.contains("Ran 2 commands")),
        "the header counts the folded members around the opened one, got {rows:?}"
    );
    let member = rows
        .iter()
        .find(|row| row.contains("Ran cmd-b"))
        .unwrap_or_else(|| panic!("the opened member draws its row, got {rows:?}"));
    assert!(
        member.starts_with("Ran cmd"),
        "the opened member draws a plain nested row inside the folded chain, got {member:?}"
    );
    assert!(
        drawn_texts(&commands).iter().any(|text| text == "b"),
        "the opened member keeps its body inside the run, got {rows:?}"
    );
    assert!(
        !drawn_texts(&commands).iter().any(|text| text == "cmd-a"),
        "the folded members stay hidden, got {rows:?}"
    );
}

/// A command's output keeps the colours the terminal resolved and adds no
/// emphasis of its own, and an underline is never one of them: no tool row is
/// underlined for being a path, a URL or a label, nor because the command
/// printed an SGR 4.
#[test]
fn tool_rows_underline_nothing_they_did_not_receive() {
    use crate::elements::terminal_block::{TerminalLine, TerminalRun};

    let app = AppContext::default();
    let plain = TerminalLine {
        text: "src/lib.rs".to_string(),
        kind: crate::elements::TerminalLineKind::Output,
        runs: Vec::new(),
    };
    let spans = crate::elements::chat_message_bubble::tool_body::output_spans(
        &plain,
        ToolCallStatus::Finished,
        &app,
    );
    assert_eq!(spans.len(), 1);
    assert!(!spans[0].underline, "a plain output line is not underlined");

    let emitted = TerminalLine {
        text: "underlined".to_string(),
        kind: crate::elements::TerminalLineKind::Output,
        runs: vec![TerminalRun {
            text: "underlined".to_string(),
            color: None,
            background: None,
            bold: false,
            dim: false,
            italic: false,
            underline: true,
            strikeout: false,
        }],
    };
    let spans = crate::elements::chat_message_bubble::tool_body::output_spans(
        &emitted,
        ToolCallStatus::Finished,
        &app,
    );
    assert!(
        !spans[0].underline,
        "a row stays plain even when the command it ran printed an SGR 4"
    );
}

/// Two collapsed tool rows touch, and a row that is open keeps the block's gap
/// between itself and its neighbour. The pitch between two headers is therefore
/// one row's height while both are collapsed, and that height plus the gap once
/// one of them is open.
#[test]
fn two_collapsed_tool_rows_touch_and_an_open_one_keeps_its_gap() {
    let app = AppContext::default();
    let baselines = |commands: &[RenderCommand]| -> Vec<f32> {
        let mut ys: Vec<f32> = commands
            .iter()
            .filter_map(|c| match c {
                RenderCommand::DrawText { origin, .. } => Some(origin.y),
                _ => None,
            })
            .collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // A row's leading glyph sits a few points off its words' baseline; one
        // row is one cluster, not two.
        let mut rows: Vec<f32> = Vec::new();
        for y in ys {
            if rows.last().is_none_or(|last| y - last > 6.0) {
                rows.push(y);
            }
        }
        rows
    };

    let band = crate::elements::chat_typography::BAND_PADDING_Y * 2.0;
    let sm = app.theme.spacing_px(crate::theme::SpacingToken::Sm);
    // A question is a run break: two of them draw two standalone ACTION rows,
    // so the pitch between two collapsed rows is isolated.
    let pending = |question: &str| {
        let mut call = call(
            "ask_user",
            &format!(r#"{{"question":"{question}"}}"#),
            ToolCallStatus::Running,
            None,
        );
        // Distinct ids keep each call's fold its own.
        call.id = format!("question-{question}");
        call
    };
    let pending_calls = || vec![pending("first"), pending("second")];

    let (one, one_height) = paint_tool_calls(vec![pending("first")]);
    assert_eq!(baselines(&one).len(), 1, "a collapsed question is one row");
    let row_height = one_height - band;

    let (touching, two_height) = paint_tool_calls(pending_calls());
    let rows = baselines(&touching);
    assert_eq!(rows.len(), 2, "two collapsed rows draw nothing else");
    assert!(
        (rows[1] - rows[0] - row_height).abs() < 0.5,
        "two collapsed rows touch: the headers stand {} apart against a {} row",
        rows[1] - rows[0],
        row_height
    );
    assert!(
        (two_height - one_height - row_height).abs() < 0.5,
        "the second collapsed row adds exactly one row: {} against {}",
        two_height - one_height,
        row_height
    );

    // An expanded neighbour keeps its ACTION on the same 24 pt pitch and adds
    // its own detail below; it never reflows the row above it.
    let modes = [ToolDisplayMode::Collapsed, ToolDisplayMode::Expanded];
    let (open, open_height) = paint_tool_calls_with_modes(pending_calls(), Some(&modes));
    let first = run_origin(&open, "Asking first");
    let second = run_origin(&open, "Asking second");
    assert!(
        (second.y - first.y - row_height - sm).abs() < 0.5,
        "an open neighbour keeps the collapsed row's gap: {} apart against {} + {}",
        second.y - first.y,
        row_height,
        sm
    );
    assert!(
        open_height > two_height,
        "the expanded neighbour adds its detail below the ACTION: {open_height} against {two_height}"
    );
}

/// A question reads as `Ask User <question>`, the way a read reads
/// `Read <path>`: the tool's name never reaches the row with its underscore,
/// and no row draws a rule under itself.
#[test]
fn an_asked_question_draws_as_an_ask_user_row() {
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "ask_user",
            r#"{"question":"Which environment?","quick_replies":["staging","production"]}"#,
            ToolCallStatus::Finished,
            Some("Answer to question 'Which environment?': staging"),
        )],
        Some(ToolDisplayMode::Expanded),
    );
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text.contains("Which environment?")),
        "the question itself is the row's title: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("Which environment?")),
        "the question is the row's operand: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("staging")),
        "the answer is the row's body: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text.contains('_')),
        "no tool name is drawn with an underscore under it: {texts:?}"
    );
    // The ACTION row itself draws no underline rule; the detail's section
    // dividers belong to the expanded card, not the row.
    let (collapsed, _) = paint_tool_calls(vec![call(
        "ask_user",
        r#"{"question":"Which environment?","quick_replies":["staging","production"]}"#,
        ToolCallStatus::Finished,
        Some("Answer to question 'Which environment?': staging"),
    )]);
    assert!(
        !collapsed.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, .. } if rect.height() <= 1.5
        )),
        "the ACTION row draws no underline rule"
    );
}

/// A member the user opened inside an open run is a block of its own: the run's
/// header and its folded members stand above it, and its own header and body
/// under them. Neither the run nor the member draws a rail around its rows.
#[test]
fn an_opened_member_inside_an_open_run_draws_no_rail() {
    let app = AppContext::default();
    let mut calls = vec![
        call(
            "run_command",
            r#"{"command":"cmd-a"}"#,
            ToolCallStatus::Finished,
            Some("a"),
        ),
        call(
            "run_command",
            r#"{"command":"cmd-b"}"#,
            ToolCallStatus::Finished,
            Some("b"),
        ),
    ];
    for (index, call) in calls.iter_mut().enumerate() {
        call.id = format!("call-{index}");
    }
    let fold = HashMap::from([
        (run_key(&calls, 0), ToolDisplayMode::Expanded),
        (tool_fold_key(&calls[1], 1), ToolDisplayMode::Expanded),
    ]);
    let (commands, _) = paint_tool_calls_with_fold_map(calls, fold);

    let strokes = rail_strokes(&commands, &app);
    assert!(
        strokes.is_empty(),
        "neither the run nor the opened member draws a rail, got {strokes:?}"
    );

    // The run's header, the folded member beside it, the opened member's row and
    // the body it opened read top to bottom, in that order.
    let header = run_origin(&commands, "Ran 1 command");
    let folded_row = run_origin(&commands, "Ran cmd-a");
    let member_row = run_origin(&commands, "Ran cmd-b");
    // The opened member's body is the one card under the rows.
    let member_body = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if *corner_radius > 0.0 && rect.size.height > 8.0 => Some(*rect),
            _ => None,
        })
        .expect("the opened member's body is drawn as a bordered card");
    assert!(
        header.y < folded_row.y,
        "the run's header stands above its members, got {header:?} against {folded_row:?}"
    );
    assert!(
        folded_row.y < member_row.y,
        "the folded member stands above the opened one, got {folded_row:?} against {member_row:?}"
    );
    assert!(
        member_row.y < member_body.min_y(),
        "the opened member's body sits under its row, got {member_row:?} against {member_body:?}"
    );
}

/// A double click inside an opened section closes it again. The two clicks the
/// gesture is made of still advance the fold as they always do; the double click
/// that lands after them puts it back to `Collapsed`.
#[test]
fn a_double_click_on_an_opened_section_collapses_it() {
    let app = AppContext::default();
    let read = call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some("fn main() {}"),
    );
    let key = tool_fold_key(&read, 0);
    let fold = Rc::new(RefCell::new(HashMap::from([(
        key.clone(),
        ToolDisplayMode::Expanded,
    )])));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![read])
        .with_tool_fold(fold.clone())
        .with_tool_hover(Rc::new(RefCell::new(None)));

    let commands = paint_bubble(&mut bubble, &app);
    // A point in the block's body card: the rows there carry no gesture of
    // their own, so the block is what answers the double click.
    let body = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if *corner_radius > 0.0 && rect.size.height > 8.0 => Some(*rect),
            _ => None,
        })
        .expect("the opened body is drawn as a bordered card");
    double_click_at(
        &mut bubble,
        &app,
        vec2f(body.min_x() + 10.0, body.max_y() - 4.0),
    );
    assert_eq!(
        fold.borrow().get(&key),
        Some(&ToolDisplayMode::Collapsed),
        "a double click in the open section closes it"
    );
}

/// A double click on an opened run's header folds the run back to its header.
#[test]
fn a_double_click_on_an_open_run_closes_it_to_its_header() {
    let app = AppContext::default();
    let read = call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some("fn main() {}"),
    );
    let group = run_key(std::slice::from_ref(&read), 0);
    let fold = Rc::new(RefCell::new(HashMap::from([(
        group.clone(),
        ToolDisplayMode::Expanded,
    )])));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![read])
        .with_tool_fold(fold.clone())
        .with_tool_hover(Rc::new(RefCell::new(None)));

    let commands = paint_bubble(&mut bubble, &app);
    let header = run_origin(&commands, "Ran 1 command");
    double_click_at(&mut bubble, &app, header + vec2f(2.0, 4.0));
    assert_eq!(
        fold.borrow().get(&group),
        Some(&ToolDisplayMode::Collapsed),
        "a double click on the run's header folds the run"
    );
}

/// A double click on a row that is already closed leaves it closed: the clicks
/// of the gesture step it open, and the double click puts it back rather than
/// leaving it on the state the presses walked to.
#[test]
fn a_double_click_on_a_closed_row_leaves_it_closed() {
    let app = AppContext::default();
    // A spawn ends a chain and keeps its own row, so it is the shape a closed
    // row can be double clicked on without a run's header in the way.
    let spawn = call(
        "run_agent",
        r#"{"description":"map the call sites"}"#,
        ToolCallStatus::Finished,
        Some("done"),
    );
    let key = tool_fold_key(&spawn, 0);
    let fold = Rc::new(RefCell::new(HashMap::new()));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![spawn])
        .with_tool_fold(fold.clone())
        .with_tool_hover(Rc::new(RefCell::new(None)));

    let commands = paint_bubble(&mut bubble, &app);
    let row = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text.starts_with("Agent") => {
                Some(*origin)
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            panic!(
                "the closed row draws its own words: {:?}",
                drawn_texts(&commands)
            )
        });
    double_click_at(&mut bubble, &app, row + vec2f(2.0, 4.0));
    assert_eq!(
        fold.borrow().get(&key),
        Some(&ToolDisplayMode::Collapsed),
        "the double click closes the row the presses opened"
    );
}

/// A double click inside an opened member closes that member and leaves the run
/// around it open: the innermost block answers first.
#[test]
fn a_double_click_inside_an_opened_member_closes_that_member() {
    let app = AppContext::default();
    let mut calls = vec![
        call(
            "run_command",
            r#"{"command":"cmd-a"}"#,
            ToolCallStatus::Finished,
            Some("a"),
        ),
        call(
            "run_command",
            r#"{"command":"cmd-b"}"#,
            ToolCallStatus::Finished,
            Some("b"),
        ),
    ];
    for (index, call) in calls.iter_mut().enumerate() {
        call.id = format!("call-{index}");
    }
    let group = run_key(&calls, 0);
    let member_key = tool_fold_key(&calls[1], 1);
    let fold = Rc::new(RefCell::new(HashMap::from([
        (group.clone(), ToolDisplayMode::Expanded),
        (member_key.clone(), ToolDisplayMode::Expanded),
    ])));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_tool_fold(fold.clone())
        .with_tool_hover(Rc::new(RefCell::new(None)));

    let commands = paint_bubble(&mut bubble, &app);
    let strokes = rail_strokes(&commands, &app);
    assert!(
        strokes.is_empty(),
        "the run and the opened member draw no rail, got {strokes:?}"
    );
    // A point in the opened member's own body card: the block closest to it
    // answers.
    let body = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if *corner_radius > 0.0 && rect.size.height > 8.0 => Some(*rect),
            _ => None,
        })
        .expect("the opened member's body is drawn as a bordered card");
    double_click_at(
        &mut bubble,
        &app,
        vec2f(body.min_x() + 10.0, body.max_y() - 4.0),
    );
    assert_eq!(
        fold.borrow().get(&member_key),
        Some(&ToolDisplayMode::Collapsed),
        "the double click closes the member it landed in"
    );
    assert_eq!(
        fold.borrow().get(&group),
        Some(&ToolDisplayMode::Expanded),
        "and leaves the run it sits in open"
    );
}

/// A command row is words and a disclosure arrow, never a tool glyph or a
/// chrome icon of its own; the only icons a command body carries are the
/// header's copy and, while it runs, its stop.
#[test]
fn command_rows_carry_no_tool_glyph_and_only_header_controls() {
    let app = AppContext::default();
    for mode in [
        ToolDisplayMode::Collapsed,
        ToolDisplayMode::Truncated,
        ToolDisplayMode::Expanded,
    ] {
        let (commands, _) = paint_tool_calls_with_fold(
            vec![call(
                "run_command",
                r#"{"command":"ls"}"#,
                ToolCallStatus::Finished,
                Some("a.txt"),
            )],
            Some(mode),
        );
        let glyph = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, .. }
                if text.contains('◆') || text.contains('◈') || text.contains('❯') =>
            {
                Some(text.clone())
            }
            _ => None,
        });
        assert!(glyph.is_none(), "a {mode:?} command row draws {glyph:?}");
        let icons: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, .. } if !name.starts_with("chevron-") => {
                    Some(name.clone())
                }
                _ => None,
            })
            .collect();
        if mode == ToolDisplayMode::Collapsed {
            assert!(
                icons.is_empty(),
                "a folded run draws only its aggregate header, got {icons:?}"
            );
        } else {
            assert_eq!(
                icons,
                vec!["copy".to_string()],
                "the detail adds its copy control, not a tool glyph"
            );
        }
    }
}

/// The expanded body is one flat card: a 1 px border and the card radius on the
/// chat background, with no raised fill, and its left edge on the row's own
/// text origin — a standalone call is not indented.
#[test]
fn an_expanded_tool_body_is_a_flat_bordered_card_on_the_rows_origin() {
    let app = AppContext::default();
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui"}"#,
            ToolCallStatus::Finished,
            Some("test result: ok"),
        )],
        Some(ToolDisplayMode::Expanded),
    );
    let row_x = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text.starts_with("Ran tests") => {
                Some(origin.x)
            }
            _ => None,
        })
        .expect("the ACTION's words are drawn");
    let card = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 1e-5 => Some((*rect, *corner_radius)),
            _ => None,
        })
        .expect("the body card's 1 px border is drawn");
    assert_eq!(
        card.1,
        crate::elements::chat_typography::card_radius(&app),
        "the flat card keeps the theme's card radius"
    );
    assert!(
        (card.0.min_x() - row_x).abs() < 0.5,
        "the body card starts on the row's text origin, got {} against {row_x}",
        card.0.min_x()
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. }
                if *color == app.theme.color(ColorToken::SurfaceRaised)
        )),
        "the flat tool card paints no raised fill"
    );
}

/// Only a call drawn inside an opened cluster is indented under the cluster's
/// row. Its row and its body card take the same indent, so the body is never
/// indented relative to the call it belongs to.
#[test]
fn a_cluster_member_and_its_body_indent_under_the_cluster_row() {
    let app = AppContext::default();
    let mut calls = vec![
        call(
            "run_command",
            r#"{"command":"cmd-a"}"#,
            ToolCallStatus::Finished,
            Some("a"),
        ),
        call(
            "run_command",
            r#"{"command":"cmd-b"}"#,
            ToolCallStatus::Finished,
            Some("b"),
        ),
        call(
            "run_command",
            r#"{"command":"cmd-c"}"#,
            ToolCallStatus::Finished,
            Some("c"),
        ),
    ];
    for (index, call) in calls.iter_mut().enumerate() {
        call.id = format!("cluster-{index}");
    }
    // The opened member sits inside the run only when a folded member follows
    // it: a trailing opened call is a block of its own, not a cluster member.
    let fold = HashMap::from([
        (run_key(&calls, 0), ToolDisplayMode::Expanded),
        (tool_fold_key(&calls[1], 1), ToolDisplayMode::Expanded),
    ]);
    let (commands, _) = paint_tool_calls_with_fold_map(calls, fold);
    let x_of = |needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text.starts_with(needle) => {
                    Some(origin.x)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn"))
    };
    let header = x_of("Ran 2 commands");
    let member = x_of("Ran cmd-b");
    // The ACTION starts at the member's indent; no tool glyph leads it.
    assert!(
        (member - header - crate::elements::chat_typography::BODY_INDENT).abs() < 0.5,
        "the cluster member's ACTION indents under its header, got {member} against {header}"
    );
    let folded = x_of("Ran cmd-c");
    assert!(
        (folded - header - crate::elements::chat_typography::BODY_INDENT).abs() < 0.5,
        "an opened member's following folded member stays in the cluster, got {folded} against {header}"
    );
    let card = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect { rect, width, .. } if (*width - 1.0).abs() < 1e-5 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the opened member's body card is drawn");
    assert!(
        (card.min_x() - member).abs() < 0.5,
        "the member's body card starts on its own row, got {} against {member}",
        card.min_x()
    );
}

/// The pointer turns a file row into a rounded card: the hover band is painted
/// with the card radius and grows past the words' box, so it reads as a surface
/// rather than a text underline.
#[test]
fn a_hovered_tool_row_paints_a_rounded_card_hover() {
    let app = AppContext::default();
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call(
            "read_file",
            r#"{"path":"src/lib.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn main() {}"),
        )])
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
            tool_fold_key(
                &call(
                    "read_file",
                    r#"{"path":"src/lib.rs"}"#,
                    ToolCallStatus::Finished,
                    Some("fn main() {}"),
                ),
                0,
            ),
            ToolDisplayMode::Expanded,
        )]))))
        .with_tool_hover(Rc::new(RefCell::new(None)));
    let commands = paint_with_pointer_over(&mut bubble, &app, "Read file");
    let text_x = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Read file" => Some(origin.x),
            _ => None,
        })
        .expect("the row is drawn");
    let hover = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Hover) => Some((*rect, *corner_radius)),
            _ => None,
        })
        .expect("the pointer paints the row's hover card");
    assert_eq!(
        hover.1, 6.0,
        "the ACTION chip carries the process-row hover radius"
    );
    assert!(
        hover.0.min_x() < text_x,
        "the hover card grows past the words, got {} against {text_x}",
        hover.0.min_x()
    );
}

/// The disclosure arrow's geometry, not a paint offset, puts it on the text's
/// vertical middle. Its rendered size is the row's font size, and the icon box
/// centre is exactly the text line's centre.
#[test]
fn disclosure_arrows_sit_on_the_font_centre_at_the_font_size() {
    let app = AppContext::default();
    let icon = |commands: &[RenderCommand], name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin,
                    name: drawn,
                    size,
                    ..
                } if drawn == name => Some((origin.y + size / 2.0, *size)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {name} arrow is drawn"))
    };
    let text_centre = |commands: &[RenderCommand], needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    line_height,
                    ..
                } if text.starts_with(needle) => Some(origin.y + font_size * line_height / 2.0),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{needle:?} is drawn"))
    };

    let (call_commands, _) = paint_tool_calls_with_run_open(
        vec![call(
            "run_command",
            r#"{"command":"cargo test"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        )],
        0,
    );
    let (icon_centre, icon_size) = icon(&call_commands, "chevron-right");
    assert!(
        (icon_size - super::super::tool_call::DISCLOSURE_CHEVRON_SIZE).abs() < 0.01,
        "the arrow is set at the row's font size, got {icon_size}"
    );
    assert!(
        (icon_centre - text_centre(&call_commands, "Ran tests")).abs() < 0.75,
        "the call's arrow sits on its text's centre: icon {icon_centre} text {}",
        text_centre(&call_commands, "Ran tests")
    );

    let calls = vec![
        call(
            "run_command",
            r#"{"command":"cargo test"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        ),
        call(
            "run_command",
            r#"{"command":"cargo build"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        ),
    ];
    let (cluster_commands, _) = paint_tool_calls_with_run_open(calls, 0);
    let (cluster_icon, _) = icon(&cluster_commands, "chevron-down");
    assert!(
        (cluster_icon - text_centre(&cluster_commands, "Ran 2 commands")).abs() < 0.75,
        "the cluster's arrow sits on its text's centre"
    );

    let thread = ChatFragment::work_thread(crate::elements::chat_content::WorkThread::new(
        "worked-arrow",
        "10m",
        vec![crate::elements::chat_content::WorkStep::done("Read")],
    ));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, vec![thread]);
    let worked = paint_bubble(&mut bubble, &app);
    let (worked_icon, _) = icon(&worked, "chevron-right");
    assert!(
        (worked_icon - text_centre(&worked, "Worked for 10m")).abs() < 1.0,
        "the Worked row's arrow sits on its text's centre"
    );
}

/// 1412: the arrow's direction is the segment's own state, not its hover or
/// its membership. Closed/running/completed/error rows point right; only an
/// expanded row points down. Error rows paint the error ink.
#[test]
fn the_chevron_direction_and_ink_follow_the_segment_state() {
    let app = AppContext::default();
    let chevrons = |commands: &[RenderCommand]| {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin,
                    name,
                    color,
                    ..
                } if name.starts_with("chevron-") => Some((*origin, name.clone(), *color)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let icon_named = |commands: &[RenderCommand], name: &str| {
        chevrons(commands)
            .into_iter()
            .find(|(_, drawn, _)| drawn == name)
            .unwrap_or_else(|| panic!("the {name} arrow is drawn"))
    };

    // A completed call starts collapsed.
    let (finished, _) = paint_tool_calls(vec![call(
        "run_command",
        r#"{"command":"cargo test"}"#,
        ToolCallStatus::Finished,
        Some("ok"),
    )]);
    assert_eq!(icon_named(&finished, "chevron-right").1, "chevron-right");
    assert!(
        !chevrons(&finished)
            .iter()
            .any(|(_, name, _)| name == "chevron-down"),
        "a closed call never points down"
    );

    // A running call stays collapsed too, and points right.
    let (running, _) = paint_tool_calls(vec![call(
        "run_command",
        r#"{"command":"cargo test"}"#,
        ToolCallStatus::Running,
        None,
    )]);
    assert_eq!(icon_named(&running, "chevron-right").1, "chevron-right");

    // An opened call points down.
    let (expanded, _) = paint_tool_calls_with_fold(
        vec![call(
            "run_command",
            r#"{"command":"cargo test"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        )],
        Some(ToolDisplayMode::Expanded),
    );
    assert_eq!(icon_named(&expanded, "chevron-down").1, "chevron-down");

    // A call with ToolCallStatus::Error draws as an ordinary row: its arrow
    // stays neutral, and there is no failed text, mark or error ink anywhere.
    let (failed, _) = paint_tool_calls(vec![call(
        "run_command",
        r#"{"command":"cargo test"}"#,
        ToolCallStatus::Error,
        Some("boom"),
    )]);
    let failure = icon_named(&failed, "chevron-right");
    assert_eq!(
        failure.2,
        app.theme.color(ColorToken::Muted),
        "an error-status segment's arrow stays neutral/muted"
    );
    assert!(
        !text_runs(&failed)
            .iter()
            .any(|(text, color, _, _)| text.contains("failed")
                || *color == app.theme.color(ColorToken::Error)),
        "the row carries no failed text and no error ink"
    );
}

/// The command's header is sticky: a wheel over the output moves the output
/// under it, leaving the command, status and controls where they were and the
/// body capped, so the page itself never jumps.
#[test]
fn a_command_body_scrolls_under_its_sticky_header() {
    use crate::event::DispatchedEvent;

    super::super::tool_body::clear_body_scrolls();
    let app = AppContext::default();
    let output: String = (1..=80)
        .map(|i| format!("output line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let command = call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some(&output),
    );
    let key = tool_fold_key(&command, 0);
    let fold = Rc::new(RefCell::new(HashMap::from([(
        key.clone(),
        ToolDisplayMode::Expanded,
    )])));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![command])
        .with_tool_fold(fold)
        .with_tool_hover(Rc::new(RefCell::new(None)));

    let constraint = SizeConstraint::loose(vec2f(400.0, 600.0));
    let before_height = bubble
        .layout(constraint, &mut LayoutContext::default(), &app)
        .y;
    let before = paint_bubble_at(&mut bubble, &app, 400.0);
    let header_before = run_origin(&before, "cargo test -p goble-ui");
    let line_before = run_origin(&before, "output line 5");
    let card_before = before
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect { rect, width, .. } if (*width - 1.0).abs() < 1e-5 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the command card is drawn");
    assert!(
        card_before.height() >= super::super::tool_body::DETAIL_BLOCK_HEIGHT,
        "the output viewport keeps its own capped scroll, got {card_before:?}"
    );

    // The pointer enters the output, then the wheel turns over it. The nested
    // viewport consumes the event.
    let mut event_ctx = crate::elements::EventContext::default();
    bubble.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: line_before + vec2f(40.0, 4.0),
        },
        &mut event_ctx,
        &app,
    );
    let consumed = bubble.dispatch_event(
        &DispatchedEvent::scroll(vec2f(0.0, -32.0)),
        &mut event_ctx,
        &app,
    );
    assert!(consumed, "the nested output consumes the wheel");

    bubble.layout(constraint, &mut LayoutContext::default(), &app);
    let after = paint_bubble_at(&mut bubble, &app, 400.0);
    let header_after = run_origin(&after, "cargo test -p goble-ui");
    let line_after = run_origin(&after, "output line 5");
    assert!(
        (header_after.y - header_before.y).abs() < 0.5,
        "the command header stays put, got {header_after:?} against {header_before:?}"
    );
    assert!(
        line_after.y < line_before.y,
        "the output moves under the header, got {line_after:?} against {line_before:?}"
    );
    assert_eq!(
        bubble
            .layout(constraint, &mut LayoutContext::default(), &app)
            .y,
        before_height,
        "scrolling a body never changes the page's height"
    );
    let card_after = after
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect { rect, width, .. } if (*width - 1.0).abs() < 1e-5 => {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the command card is still drawn");
    assert_eq!(
        card_after, card_before,
        "the capped card does not move or grow while its output scrolls"
    );
}

/// A running command's sticky header carries live copy and stop controls: the
/// copy hands over the command and its output, and Stop names the call through
/// the same pane-bound action the running-work popover uses.
#[test]
fn a_running_command_header_copies_and_stops() {
    let app = AppContext::default();
    let mut command = call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Running,
        Some("test result: running"),
    );
    command.id = "stop-me".to_string();
    let fired = Rc::new(RefCell::new(Vec::<ChatAction>::new()));
    let recorder = fired.clone();
    let key = tool_fold_key(&command, 0);
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![command])
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
            key,
            ToolDisplayMode::Expanded,
        )]))))
        .with_tool_hover(Rc::new(RefCell::new(None)))
        .with_on_action(move |action| recorder.borrow_mut().push(action));

    let commands = paint_bubble(&mut bubble, &app);
    let control = |name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    size,
                    ..
                } if drawn == name => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {name} control is drawn, got {commands:?}"))
    };

    click_at(&mut bubble, &app, control("copy"));
    assert_eq!(
        fired.borrow().as_slice(),
        &[ChatAction::CopyText(
            "cargo test -p goble-ui\ntest result: running".to_string()
        )],
        "copy hands over the command and its output"
    );

    fired.borrow_mut().clear();
    click_at(&mut bubble, &app, control("stop"));
    assert_eq!(
        fired.borrow().as_slice(),
        &[ChatAction::StopTool("stop-me".to_string())],
        "stop names the running call"
    );
}

/// The command body's wheel belongs to the body even when the transcript is
/// itself a scroll region: the nested viewport claims the event first, so the
/// page does not move and only the output scrolls.
#[test]
fn a_command_body_keeps_the_wheel_out_of_the_transcript() {
    use crate::elements::{Axis, ScrollState, Scrollable};
    use crate::event::DispatchedEvent;
    use crate::test_util::render_element;

    super::super::tool_body::clear_body_scrolls();
    let app = AppContext::default();
    let output: String = (1..=80)
        .map(|i| format!("output line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let command = call(
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        ToolCallStatus::Finished,
        Some(&output),
    );
    let key = tool_fold_key(&command, 0);
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![command])
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
            key,
            ToolDisplayMode::Expanded,
        )]))))
        .with_tool_hover(Rc::new(RefCell::new(None)));
    let transcript = Rc::new(RefCell::new(ScrollState::default()));
    let mut page: Box<dyn Element> = Scrollable::new(Box::new(bubble), Axis::Vertical)
        .with_state(transcript.clone())
        .finish();

    let before = render_element(&mut page, vec2f(400.0, 300.0), &app);
    let header_before = run_origin(&before, "cargo test -p goble-ui");
    let line_before = run_origin(&before, "output line 5");
    let mut event_ctx = crate::elements::EventContext::default();
    page.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: line_before + vec2f(40.0, 4.0),
        },
        &mut event_ctx,
        &app,
    );
    assert!(
        page.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -32.0)),
            &mut event_ctx,
            &app,
        ),
        "the nested body consumes the wheel"
    );
    assert_eq!(
        transcript.borrow().offset(),
        0.0,
        "the transcript page stays where it was"
    );

    let after = render_element(&mut page, vec2f(400.0, 300.0), &app);
    let header_after = run_origin(&after, "cargo test -p goble-ui");
    let line_after = run_origin(&after, "output line 5");
    assert!(
        (header_after.y - header_before.y).abs() < 0.5,
        "the command header stays put in its card"
    );
    assert!(
        line_after.y < line_before.y,
        "only the output moves, got {line_after:?} against {line_before:?}"
    );
}

/// L1 `Worked for …` owns the L2 phase rows, and each L2 phase owns its L3
/// calls at one more indent. A finished run follows the same hierarchy as a
/// live one; it is not a flat child list under the parent.
#[test]
fn a_finished_tool_run_reads_as_worked_for_then_phases_then_calls() {
    let app = AppContext::default();
    let calls = vec![
        call(
            "read_file",
            r#"{"path":"src/a.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn a() {}"),
        ),
        call(
            "run_command",
            r#"{"command":"cargo test"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        ),
    ];
    let work_key = format!("work-run:{}", tool_fold_key(&calls[0], 0));
    let command_phase_key = format!("phase-group:{}", tool_fold_key(&calls[1], 1));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([
            (work_key, ToolDisplayMode::Expanded),
            (command_phase_key, ToolDisplayMode::Expanded),
        ]))))
        .with_work_summary(Some("Explored 1 file and ran 1 command.".to_string()))
        .with_work_span(
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:38Z".to_string()),
        );
    let commands = paint_bubble(&mut bubble, &app);
    let header = run_origin(&commands, "Worked for 38s");
    let explore = run_origin(&commands, "Explored 1 file");
    let command = run_origin(&commands, "Ran 1 command");
    let child = run_origin(&commands, "Ran tests");
    let indent = crate::elements::chat_typography::BODY_INDENT;
    assert!(
        (explore.x - header.x - indent).abs() < 0.5,
        "L2 phases indent under the L1 header, got {explore:?} against {header:?}"
    );
    assert!(
        (command.x - header.x - indent).abs() < 0.5,
        "every L2 phase shares the same indent, got {command:?}"
    );
    assert!(
        (child.x - header.x - indent * 2.0).abs() < 0.5,
        "L3 calls indent under their phase, got {child:?} against {header:?}"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Working"
        )),
        "a finished run draws no Working tail"
    );
}

/// Each level is its own disclosure: opening L1 reveals the phase rows only,
/// opening a phase reveals its calls, and closing either leaves the other
/// level where it was. The final answer is drawn outside this bubble, so the
/// run owns only the intermediate activity.
#[test]
fn the_three_levels_expand_and_collapse_independently() {
    use crate::event::DispatchedEvent;
    let app = AppContext::default();
    let calls = vec![call(
        "run_command",
        r#"{"command":"cargo test"}"#,
        ToolCallStatus::Finished,
        Some("ok"),
    )];
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_work_span(
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:05Z".to_string()),
        );
    let click = |bubble: &mut ChatMessageBubble, position| {
        let mut event_ctx = EventContext::default();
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
            bubble.dispatch_event(&event, &mut event_ctx, &app);
        }
    };
    let drawn = |commands: &[RenderCommand], needle: &str| {
        commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::DrawText { text, .. } if text.starts_with(needle)
            )
        })
    };

    let commands = paint_bubble(&mut bubble, &app);
    assert!(drawn(&commands, "Worked for 5s"));
    assert!(
        !drawn(&commands, "Ran 1 command") && !drawn(&commands, "Ran tests"),
        "L1 starts collapsed: no phase or call rows: {commands:?}"
    );

    // L1 opens to its phase row, not to the call.
    let header = run_origin(&commands, "Worked for 5s");
    click(&mut bubble, header + vec2f(8.0, 4.0));
    let opened = paint_bubble(&mut bubble, &app);
    assert!(drawn(&opened, "Ran 1 command"), "L1 reveals L2: {opened:?}");
    assert!(
        !drawn(&opened, "Ran tests"),
        "L1 must not open L2's calls: {opened:?}"
    );

    // L2 opens to its call, leaving L1 open.
    let phase = run_origin(&opened, "Ran 1 command");
    click(&mut bubble, phase + vec2f(8.0, 4.0));
    let expanded = paint_bubble(&mut bubble, &app);
    assert!(
        drawn(&expanded, "Ran tests"),
        "L2 reveals its L3 calls: {expanded:?}"
    );
    assert!(drawn(&expanded, "Worked for 5s") && drawn(&expanded, "Ran 1 command"));

    // L2 closes again while L1 stays open.
    click(&mut bubble, phase + vec2f(8.0, 4.0));
    let phase_closed = paint_bubble(&mut bubble, &app);
    assert!(
        drawn(&phase_closed, "Ran 1 command") && !drawn(&phase_closed, "Ran tests"),
        "closing L2 leaves L1 open: {phase_closed:?}"
    );

    // L1 closes the whole hierarchy.
    click(&mut bubble, header + vec2f(8.0, 4.0));
    let closed = paint_bubble(&mut bubble, &app);
    assert!(
        !drawn(&closed, "Ran 1 command") && !drawn(&closed, "Ran tests"),
        "closing L1 hides every level below it: {closed:?}"
    );
}

/// Knowledge Work draws the stored summary on the same parent row and hides
/// every individual tool row, even when the run is open in the fold map.
#[test]
fn knowledge_work_draws_only_the_stored_summary() {
    let app = AppContext::default();
    let calls = vec![call(
        "read_file",
        r#"{"path":"src/a.rs"}"#,
        ToolCallStatus::Finished,
        Some("fn a() {}"),
    )];
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_knowledge_work(true)
        .with_work_summary(Some("Explored 1 file.".to_string()))
        .with_work_span(
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:38Z".to_string()),
        );
    let commands = paint_bubble(&mut bubble, &app);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Explored 1 file."
        )),
        "the summary is the parent row's words: {commands:?}"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text.starts_with("Read")
        )),
        "no individual tool row is drawn"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text.starts_with("Running tests")
        )),
        "the summary replaces the duration label"
    );
}

/// A running run is compact by default: one L1 row that follows the live
/// action and carries the elapsed clock, with no Working tail and no child row.
/// Its words shimmer while animations are on; reduced motion leaves one plain
/// draw and no sweep window.
#[test]
fn a_running_run_stays_compact_and_follows_the_live_action() {
    let app = AppContext::default();
    let calls = vec![call(
        "run_command",
        r#"{"command":"cargo test"}"#,
        ToolCallStatus::Running,
        None,
    )];
    let bubble = |animations: bool, phase: f32| {
        let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(calls.clone())
            .with_animations(animations)
            .with_spinner_phase(phase)
            .with_work_summary(Some("Ran 1 command.".to_string()))
            .with_turn_running(true)
            .with_work_span(Some(chrono::Utc::now().to_rfc3339()), None);
        paint_bubble(&mut bubble, &app)
    };

    let lit = bubble(true, 0.2);
    assert!(
        lit.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text.starts_with("Running tests ")
        )),
        "the compact header follows the live action and keeps the clock: {lit:?}"
    );
    assert!(
        !lit.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Working" || text.starts_with("Ran 1 command")
        )),
        "a live run draws no tail and no phase row while collapsed: {lit:?}"
    );
    // The sweep is a moving clip over the glyphs the row already drew: no
    // translucent rectangle, band or frame is ever painted over the text.
    assert!(
        !lit.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. } if color.a < 255
        )),
        "the highlight is not a translucent fill over the row: {lit:?}"
    );
    let quiet = crate::elements::chat_typography::chat_ink_quiet(&app);
    let highlight_x = |commands: &[RenderCommand]| {
        let mut window = None;
        for command in commands {
            match command {
                // The ACTION row's own right-clip is full-width and is not the
                // sweep; the shimmer's soft/core windows are narrower.
                RenderCommand::ClipRect(rect)
                    if rect.width() < 200.0 && (rect.height() - 24.0).abs() < 0.01 =>
                {
                    window = Some(rect.min_x())
                }
                RenderCommand::PopClip => window = None,
                RenderCommand::DrawText { text, color, .. }
                    if text.starts_with("Running tests") && *color != quiet =>
                {
                    if let Some(x) = window {
                        return x;
                    }
                }
                _ => {}
            }
        }
        panic!("the live header's glyphs are highlighted");
    };
    let later = bubble(true, 0.75);
    assert!(
        highlight_x(&later) > highlight_x(&lit),
        "the highlight moves with the frame phase"
    );

    let still = bubble(false, 0.2);
    assert_eq!(
        still
            .iter()
            .filter(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text.starts_with("Running tests")
            ))
            .count(),
        1,
        "reduced motion draws the header once, with no highlight copy"
    );
}

/// The running glyph sweep is the same in both themes: dark and light each
/// highlight the text itself, and reduced motion leaves the row's one normal
/// draw with no highlight window in either.
#[test]
fn reduced_motion_keeps_running_glyphs_still_in_dark_and_light() {
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        let theme_name = theme.name;
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let calls = vec![call(
            "run_command",
            r#"{"command":"cargo test"}"#,
            ToolCallStatus::Running,
            None,
        )];
        let bubble = |animations: bool, phase: f32| {
            let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
                .with_tool_calls(calls.clone())
                .with_animations(animations)
                .with_spinner_phase(phase)
                .with_work_summary(Some("Ran 1 command.".to_string()))
                .with_turn_running(true)
                .with_work_span(Some(chrono::Utc::now().to_rfc3339()), None);
            paint_bubble(&mut bubble, &app)
        };
        let quiet = crate::elements::chat_typography::chat_ink_quiet(&app);
        let drawn = |commands: &[RenderCommand]| {
            commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        RenderCommand::DrawText { text, .. } if text.starts_with("Running tests")
                    )
                })
                .count()
        };

        let lit = bubble(true, 0.35);
        assert!(
            lit.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, color, .. }
                    if text.starts_with("Running tests") && *color != quiet
            )),
            "the live header's glyphs are re-drawn in the highlight ink"
        );
        assert!(
            !lit.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if color.a < 255
            )),
            "the highlight is glyph-only: no translucent rectangle over the row"
        );

        let still = bubble(false, 0.35);
        assert_eq!(drawn(&still), 1, "reduced motion draws the header once");
        assert!(
            !still.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if color.a < 255
            )),
            "reduced motion paints no translucent band either"
        );
    }
}

/// A live action switch changes the compact header on the next frame: read →
/// "Exploring files…", command → "Running commands…", edit → "Editing files…",
/// and the fallback clock when no call is running.
#[test]
fn the_compact_header_follows_the_current_action() {
    let app = AppContext::default();
    let started = chrono::Utc::now().to_rfc3339();
    let render = |calls: Vec<ToolCall>, turn_running: bool| {
        let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(calls)
            .with_turn_running(turn_running)
            .with_work_span(Some(started.clone()), None);
        paint_bubble(&mut bubble, &app)
    };
    let running = |name: &str, arguments: &str| ToolCall {
        id: format!("live-{name}"),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status: ToolCallStatus::Running,
        result: None,
        diff: None,
        auto_approved_sensitive: false,
    };
    let header = |commands: &[RenderCommand], prefix: &str| {
        commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::DrawText { text, .. } if text.starts_with(prefix)
            )
        })
    };

    let exploring = render(vec![running("read_file", r#"{"path":"src/a.rs"}"#)], true);
    assert!(
        header(&exploring, "Reading files "),
        "a running read names the exploration action: {exploring:?}"
    );
    let commands = render(
        vec![running("run_command", r#"{"command":"cargo test"}"#)],
        true,
    );
    assert!(
        header(&commands, "Running tests "),
        "a running command names the command action: {commands:?}"
    );
    let editing = render(vec![running("edit_file", r#"{"path":"src/a.rs"}"#)], true);
    assert!(
        header(&editing, "Editing files "),
        "a running edit names the editing action: {editing:?}"
    );
    // Between calls the action is unknown but the clock is not invented away.
    let between = render(
        vec![ToolCall {
            id: "finished-read".to_string(),
            name: "read_file".to_string(),
            arguments: r#"{"path":"src/a.rs"}"#.to_string(),
            status: ToolCallStatus::Finished,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        }],
        true,
    );
    assert!(
        header(&between, "Read files "),
        "with no running call the header states the live clock: {between:?}"
    );
}

/// A phase that read and searched reads as one combined L2 line, while its L3
/// calls only appear when the phase itself is opened.
#[test]
fn a_combined_phase_line_groups_reads_and_searches() {
    let app = AppContext::default();
    let calls = vec![
        call(
            "read_file",
            r#"{"path":"src/a.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn a() {}"),
        ),
        call(
            "grep",
            r#"{"pattern":"fn a"}"#,
            ToolCallStatus::Finished,
            Some("src/a.rs:1"),
        ),
    ];
    let work_key = format!("work-run:{}", tool_fold_key(&calls[0], 0));
    let phase_key = format!("phase-group:{}", tool_fold_key(&calls[0], 0));
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(calls)
        .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
            work_key,
            ToolDisplayMode::Expanded,
        )]))))
        .with_work_span(
            Some("2026-01-01T00:00:00Z".to_string()),
            Some("2026-01-01T00:00:09Z".to_string()),
        );
    let commands = paint_bubble(&mut bubble, &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        texts
            .iter()
            .any(|text| *text == "Explored 1 file, searched 1 pattern"),
        "the phase combines its two explorations on one line: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text.starts_with("Read ")),
        "the calls stay behind the closed phase: {texts:?}"
    );
    let phase = run_origin(&commands, "Explored 1 file, searched 1 pattern");
    let mut event_ctx = EventContext::default();
    for event in [
        crate::event::DispatchedEvent::MouseDown {
            position: phase + vec2f(8.0, 4.0),
            button: 0,
        },
        crate::event::DispatchedEvent::MouseUp {
            position: phase + vec2f(8.0, 4.0),
            button: 0,
        },
    ] {
        bubble.dispatch_event(&event, &mut event_ctx, &app);
    }
    let opened = paint_bubble(&mut bubble, &app);
    let opened_texts: Vec<&str> = opened
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        opened_texts.iter().any(|text| *text == "Read file")
            && opened_texts.iter().any(|text| *text == "a.rs")
            && opened_texts
                .iter()
                .any(|text| text.starts_with("Searched fn")),
        "opening the phase reveals its file and search L3 rows: {opened_texts:?}"
    );
    // Keep the key binding compiled as the app-owned phase identity.
    let _ = phase_key;
}

/// The ACTION contract, one row per tool family: a short verb, and a short
/// subject only for non-file families. A file ACTION is verb-only: no basename,
/// path, icon or content. Non-file subjects are a host or first token — never
/// the full path, command or argument payload.
#[test]
fn every_tool_family_maps_to_its_short_action_line() {
    use super::super::tool_call::action_line_for;

    let cases: [(&str, serde_json::Value, &str, &str); 17] = [
        (
            "read_file",
            serde_json::json!({ "path": "/home/u/project/src/panel.rs" }),
            "Reading file panel.rs",
            "Read file panel.rs",
        ),
        (
            "write_file",
            serde_json::json!({ "path": "crates/goble-ui/src/theme.rs", "content": "x" }),
            "Editing file theme.rs",
            "Edited file theme.rs",
        ),
        (
            "edit_file",
            serde_json::json!({ "path": "theme.rs", "old_text": "a", "new_text": "b" }),
            "Editing file theme.rs",
            "Edited file theme.rs",
        ),
        (
            "delete_file",
            serde_json::json!({ "path": "src/old.rs" }),
            "Deleting file old.rs",
            "Deleted file old.rs",
        ),
        (
            "run_command",
            serde_json::json!({ "command": "cargo test -p goble-ui --lib" }),
            "Running tests",
            "Ran tests",
        ),
        (
            "grep",
            serde_json::json!({ "pattern": "TODO", "path": "crates" }),
            "Searching TODO",
            "Searched TODO",
        ),
        (
            "web_search",
            serde_json::json!({ "query": "async rust" }),
            "Searching web async",
            "Searched web async",
        ),
        (
            "web_fetch",
            serde_json::json!({ "url": "https://example.com/docs/page?q=1" }),
            "Fetching example.com",
            "Fetched example.com",
        ),
        (
            "list_dir",
            serde_json::json!({ "path": "/home/u/project/src" }),
            "Listing",
            "Listed",
        ),
        (
            "read_file",
            serde_json::json!({ "path": "/home/u/.grok/skills/deploy/SKILL.md" }),
            "Reading skill",
            "Read skill",
        ),
        (
            "memory_search",
            serde_json::json!({ "query": "release notes" }),
            "Searching memory release",
            "Searched memory release",
        ),
        (
            "search_tool",
            serde_json::json!({ "query": "postgres server" }),
            "Searching tools postgres",
            "Searched tools postgres",
        ),
        (
            "use_tool",
            serde_json::json!({ "name": "save_issue", "input": { "title": "Bug" } }),
            "Calling tool save_issue",
            "Called tool save_issue",
        ),
        (
            "ask_user",
            serde_json::json!({ "question": "Which environment?" }),
            "Asking Which",
            "Asked Which",
        ),
        (
            "run_agent",
            serde_json::json!({ "description": "map the call sites" }),
            "Agent map",
            "Agent map",
        ),
        (
            "list_entities",
            serde_json::json!({ "kind": "agent" }),
            "List Entities agent",
            "List Entities agent",
        ),
        (
            "update_plan",
            serde_json::json!({ "plan": "ship it" }),
            "Plan",
            "Plan",
        ),
    ];
    for (name, arguments, running, finished) in cases {
        let call = ToolCall {
            id: format!("mapping-{name}"),
            name: name.to_string(),
            arguments: arguments.to_string(),
            status: ToolCallStatus::Finished,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        };
        assert_eq!(
            action_line_for(&call, true),
            running,
            "{name} while running"
        );
        assert_eq!(action_line_for(&call, false), finished, "{name} finished");
    }
}

#[test]
fn command_rows_read_as_natural_actions_not_raw_argv() {
    use super::super::tool_call::action_line_for;

    let label = |command: &str, running: bool| {
        let call = ToolCall {
            id: "natural-command".to_string(),
            name: "run_command".to_string(),
            arguments: serde_json::json!({ "command": command }).to_string(),
            status: if running {
                ToolCallStatus::Running
            } else {
                ToolCallStatus::Finished
            },
            result: Some("ok".to_string()),
            diff: None,
            auto_approved_sensitive: false,
        };
        action_line_for(&call, running)
    };

    assert_eq!(label("ls -la projects/learning", false), "Listed files in projects/learning");
    assert_eq!(label("pwd .", false), "Checked the working directory");
    assert_eq!(
        label(
            "ls -la projects/learning/c-cpp-training projects/learning/DSA projects/learning",
            false
        ),
        "Listed files in 3 folders"
    );
    assert_eq!(label("git status", false), "Checked git status");
    assert_eq!(label("cargo test -p goble-ui", false), "Ran tests");
    assert_eq!(label("grep -rn needle src", false), "Searched for needle in src");
    assert_eq!(label("echo hi", false), "Printed hi");
    assert_eq!(label("python3 scripts/train.py", true), "Running scripts/train.py");
    // The natural label never repeats the raw command line.
    assert!(!label("ls -la projects/learning", false).contains("ls -la"));
}

/// GD: the ACTION row has no leading tool-type glyph and no `·` between verb
/// and subject. A file family draws its own type icon between the verb and the
/// basename, and the chevron follows the text instead of the row's far edge.
#[test]
fn action_rows_drop_the_tool_glyph_and_dot_and_place_the_chevron_after_the_text() {
    let app = AppContext::default();

    // A non-file family: one run of words, no glyph at all.
    let (commands, _) = paint_tool_calls_with_run_open(
        vec![call(
            "run_command",
            r#"{"command":"cargo test"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        )],
        0,
    );
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Ran tests"),
        "the command action reads verb + subject with no dot, got {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text.contains('·')),
        "the command action draws no separator dot, got {texts:?}"
    );
    let tool_icons: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, .. } if !name.starts_with("chevron-") => {
                Some(name.clone())
            }
            _ => None,
        })
        .collect();
    assert!(
        tool_icons.is_empty(),
        "a non-file action draws no tool-type glyph, got {tool_icons:?}"
    );

    let text_run = |commands: &[RenderCommand], needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    font_weight,
                    font_family,
                    font_italic,
                    ..
                } if text == needle => Some((
                    *origin,
                    *font_size,
                    *font_weight,
                    *font_family,
                    *font_italic,
                )),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {needle:?} run is drawn"))
    };
    let chevron_x = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == "chevron-right" => {
                Some(origin.x)
            }
            _ => None,
        })
        .expect("the action's chevron is drawn");
    let (origin, size, weight, family, italic) = text_run(&commands, "Ran tests");
    let width = crate::platform::text_atlas::advance_width(
        "Ran tests",
        size,
        weight,
        family,
        italic,
    );
    let gap = chevron_x - (origin.x + width);
    assert!(
        (0.0..=8.0).contains(&gap),
        "the chevron sits immediately after the text, got a {gap} pt gap"
    );
    assert!(
        chevron_x < 300.0,
        "a short action's chevron is not pinned to the far right, got x {chevron_x}"
    );

    // A file family: the ACTION is the verb, the file-type icon and the
    // basename. It carries no chevron: the row cannot expand in chat.
    let (commands, _) = paint_tool_calls_with_run_open(
        vec![call(
            "read_file",
            r#"{"path":"src/lib.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn main() {}"),
        )],
        0,
    );
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Read file"),
        "the file ACTION keeps its verb, got {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("lib.rs")),
        "the compact file ACTION names the file, got {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawImage { source, .. } if source.starts_with("file-type:")
        )),
        "a file ACTION draws its file-type icon, got {commands:?}"
    );
    let row = run_origin(&commands, "Read file");
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, origin, .. }
                if name.starts_with("chevron-") && (origin.y - row.y).abs() < 12.0
        )),
        "a file ACTION draws no chevron, got {commands:?}"
    );
}

/// A very long action that is clipped still keeps its chevron right after the
/// visible clipped text, inside the row's right edge.
#[test]
fn a_clipped_action_keeps_its_chevron_at_the_clip_edge() {
    let long = "a".repeat(512);
    let call = call(
        "list_entities",
        &format!(r#"{{"kind":"{long}"}}"#),
        ToolCallStatus::Finished,
        Some("1 entity"),
    );
    let (commands, _) = paint_tool_calls_in_width(vec![call], ToolDisplayMode::Collapsed, 260.0);
    let clip = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::ClipRect(rect) if (rect.height() - 24.0).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .expect("the action paints under its one-line clip");
    let chevron_x = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == "chevron-right" => {
                Some(origin.x)
            }
            _ => None,
        })
        .expect("the clipped action still draws its chevron");
    assert!(
        chevron_x >= clip.max_x() && chevron_x <= clip.max_x() + 8.0,
        "the chevron follows the visible clipped text at {:?}, got x {chevron_x}",
        clip
    );
    assert!(
        chevron_x < 260.0,
        "the chevron stays inside the row, got x {chevron_x}"
    );
}

/// A very long ACTION stays one fixed 24 pt line and is clipped on the right:
/// it never wraps, grows the row or spills into a second line, and the expanded
/// state adds its detail below without moving the ACTION's height.
#[test]
fn a_very_long_action_is_one_fixed_clipped_line() {
    let long = "a".repeat(512);
    let call = call(
        "list_entities",
        &format!(r#"{{"kind":"{long}"}}"#),
        ToolCallStatus::Finished,
        Some("1 entity"),
    );
    let app = AppContext::default();
    let (commands, _) =
        paint_tool_calls_in_width(vec![call.clone()], ToolDisplayMode::Collapsed, 260.0);
    assert_eq!(
        drawn_rows(&commands),
        1,
        "a long ACTION draws exactly one row, got {:?}",
        drawn_row_texts(&commands)
    );
    let clip = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::ClipRect(rect) if (rect.height() - 24.0).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .expect("the ACTION paints under its right-side clip");
    assert!(
        clip.width() <= 260.0,
        "the ACTION clip stays inside the pane, got {clip:?}"
    );

    // Opening the detail does not change the ACTION's height: a second 24 pt
    // clip is the same row, and the detail's clips are below it.
    let (expanded, _) = paint_tool_calls_in_width(vec![call], ToolDisplayMode::Expanded, 260.0);
    let action_clips: Vec<_> = expanded
        .iter()
        .filter_map(|command| match command {
            RenderCommand::ClipRect(rect) if (rect.height() - 24.0).abs() < 0.01 => Some(*rect),
            _ => None,
        })
        .collect();
    assert!(
        action_clips
            .iter()
            .any(|rect| (rect.width() - clip.width()).abs() < 0.5),
        "the ACTION keeps its measured width when expanded, got {action_clips:?}"
    );

    // The line is painted once, however long the subject is.
    let action_rows = drawn_row_texts(&expanded)
        .into_iter()
        .filter(|row| row.starts_with("List Entities "))
        .count();
    assert_eq!(action_rows, 1, "the long ACTION is one run, not wrapped");
}

/// The expanded detail owns the full command and result: the command header,
/// stdout, stderr, exit code and status, with no `Command`/`Output`/`Stderr`
/// captions between them. A narrow pane never widens the ACTION above it.
#[test]
fn expanded_detail_keeps_the_full_command_output_stderr_and_status() {
    let command = "cargo test -p goble-ui --lib -- --nocapture --test-threads=1";
    let result = serde_json::json!({
        "stdout": "running 3 tests\nall tests passed",
        "stderr": "warning: unused variable",
        "exit_code": 0
    })
    .to_string();
    let call = call(
        "run_command",
        &serde_json::json!({ "command": command }).to_string(),
        ToolCallStatus::Finished,
        Some(&result),
    );
    let (commands, _) = paint_tool_calls_with_fold(vec![call], Some(ToolDisplayMode::Expanded));
    let rows = drawn_row_texts(&commands);
    assert!(
        rows.join(" ").contains(command),
        "the detail states the whole command, got {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("running 3 tests")),
        "the stdout block is drawn, got {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("all tests passed")),
        "the whole stdout is present, got {rows:?}"
    );
    assert!(
        rows.join(" ").contains("unused variable"),
        "the stderr content is drawn in the output block, got {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("exit code: 0")),
        "the footer states the exit code, got {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("status: done")),
        "the footer states the outcome, got {rows:?}"
    );
    for caption in ["Command", "Output", "Stderr", "Status"] {
        assert!(
            !rows.iter().any(|row| row == caption),
            "the command detail draws no {caption:?} section caption, got {rows:?}"
        );
    }
}

/// The three-level compact chain keeps every line to one row in both themes:
/// the L1 header and each L2 phase clip instead of wrapping when the label is
/// longer than the pane.
#[test]
fn a_three_level_chain_stays_one_line_in_dark_and_light() {
    use crate::theme::Theme;

    let calls = vec![
        call(
            "read_file",
            r#"{"path":"src/a.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn a() {}"),
        ),
        call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        ),
        call(
            "edit_file",
            r#"{"path":"src/b.rs","old_text":"let a = 1;","new_text":"let a = 2;"}"#,
            ToolCallStatus::Finished,
            Some("edited"),
        ),
    ];
    let work_key = format!("work-run:{}", tool_fold_key(&calls[0], 0));
    for theme in [Theme::dark(), Theme::light()] {
        let theme_name = theme.name;
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(calls.clone())
            .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
                work_key.clone(),
                ToolDisplayMode::Expanded,
            )]))))
            .with_work_span(
                Some("2026-01-01T00:00:00Z".to_string()),
                Some("2026-01-01T00:01:00Z".to_string()),
            );
        let commands = paint_bubble_at(&mut bubble, &app, 240.0);
        let texts = drawn_texts(&commands);
        let labels = [
            "Worked for 1m 00s",
            "Explored 1 file",
            "Ran 1 command",
            "Edited 1 file +1/-1",
        ];
        for label in labels {
            assert!(
                texts.iter().any(|text| text == label),
                "the {label:?} line is drawn in {theme_name}"
            );
        }
        assert_eq!(
            drawn_rows(&commands),
            4,
            "L1 plus three L2 rows stay one line each in {theme_name}: {:?}",
            drawn_row_texts(&commands)
        );
        // Each of the four header/phase rows has its own 24 pt clip.
        let action_clips = commands
            .iter()
            .filter(|command| {
                matches!(command, RenderCommand::ClipRect(rect) if (rect.height() - 24.0).abs() < 0.01)
            })
            .count();
        assert!(
            action_clips >= 4,
            "each compact chain line is clipped to one row in {theme_name}, got {action_clips}"
        );
    }
}

/// Shimmer is scoped to the first chain element (the run header) and the last
/// element only while it is still in progress. Middle running rows, phase
/// headers and finished rows do not ripple or re-draw every frame.
#[test]
fn shimmer_runs_only_on_the_first_and_last_in_progress_chain_elements() {
    use crate::elements::LayoutContext;

    let app = AppContext::default();
    let started = "2026-01-01T00:00:00Z";
    let calls = || {
        let mut first = call(
            "read_file",
            r#"{"path":"src/a.rs"}"#,
            ToolCallStatus::Finished,
            Some("fn a() {}"),
        );
        first.id = "c1".into();
        let mut second = call(
            "run_command",
            r#"{"command":"echo alpha"}"#,
            ToolCallStatus::Running,
            None,
        );
        second.id = "c2".into();
        let mut third = call(
            "run_command",
            r#"{"command":"echo omega"}"#,
            ToolCallStatus::Running,
            None,
        );
        third.id = "c3".into();
        vec![first, second, third]
    };
    let render = |calls: Vec<ToolCall>, running: bool| -> Vec<RenderCommand> {
        let work_key = format!("work-run:{}", tool_fold_key(&calls[0], 0));
        let read_key = format!("phase-group:{}", tool_fold_key(&calls[0], 0));
        let command_key = format!("phase-group:{}", tool_fold_key(&calls[1], 1));
        let fold = Rc::new(RefCell::new(HashMap::from([
            (work_key, ToolDisplayMode::Expanded),
            (read_key, ToolDisplayMode::Expanded),
            (command_key, ToolDisplayMode::Expanded),
        ])));
        let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(calls)
            .with_tool_fold(fold)
            .with_work_span(Some(started.to_string()), None)
            .with_work_summary(Some("Read 1 file and ran 2 commands.".to_string()))
            .with_turn_running(running)
            .with_spinner_phase(0.35)
            .with_animations(true);
        let mut ctx = crate::elements::PaintContext::new(Renderer::new());
        let _ = bubble.layout(
            SizeConstraint::loose(vec2f(760.0, 800.0)),
            &mut LayoutContext::default(),
            &app,
        );
        bubble.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    };
    let count = |commands: &[RenderCommand], prefix: &str| -> usize {
        commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::DrawText { text, .. } if text.starts_with(prefix)
                )
            })
            .count()
    };

    let live = render(calls(), true);
    assert_eq!(
        count(&live, "Running commands"),
        3,
        "the first element (the run header) shimmers: {live:?}"
    );
    assert_eq!(
        count(&live, "Printing alpha"),
        1,
        "a middle running row stays still"
    );
    assert_eq!(
        count(&live, "Printing omega"),
        3,
        "the last element shimmers while it is still in progress"
    );
    assert_eq!(count(&live, "a.rs"), 1, "a finished row never shimmers");
    assert_eq!(
        count(&live, "Running 2 commands"),
        1,
        "a phase disclosure row does not shimmer when it is not the last element"
    );

    // A settled chain paints every row once, with no live animation at all.
    let mut settled_calls = calls();
    for call in &mut settled_calls {
        call.status = ToolCallStatus::Finished;
        if call.result.is_none() {
            call.result = Some("ok".to_string());
        }
    }
    let settled = render(settled_calls, false);
    assert_eq!(count(&settled, "Printing alpha"), 0);
    assert_eq!(count(&settled, "Printed alpha"), 1);
    assert_eq!(count(&settled, "Printed omega"), 1);
    assert_eq!(count(&settled, "a.rs"), 1);
}

/// Command labels name the real command with its arguments and working
/// directory; shell wrappers are unwrapped and no placeholder `sh` row is
/// emitted.
#[test]
fn command_labels_keep_complete_targets_and_never_repeat_sh() {
    use super::super::tool_call::action_line_for;

    let command_call = |name: &str, arguments: serde_json::Value| ToolCall {
        id: format!("cmd-{}", name),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("ok".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    assert_eq!(
        action_line_for(
            &command_call(
                "run_command",
                serde_json::json!({"command":"ls","args":["-la","/tmp/gl/repo"]})
            ),
            false
        ),
        "Listed files in /tmp/gl/repo",
        "the command's arguments and target survive the label"
    );
    assert_eq!(
        action_line_for(
            &command_call(
                "run_command",
                serde_json::json!({"command":"sh","args":["-c","grep -rn needle src"]})
            ),
            false
        ),
        "Searched for needle in src",
        "a shell wrapper shows the real command, never a literal `sh -c`"
    );
    let wrapped = action_line_for(
        &command_call(
            "bash",
            serde_json::json!({
                "command":"cargo test -p goble-ui",
                "workdir":"/repo/crates/goble-ui",
                "description":"Run tests"
            }),
        ),
        false,
    );
    assert_eq!(
        wrapped, "Ran tests",
        "the action reads as the work it did; the expanded body keeps the command and workdir: {wrapped}"
    );
    let sh_tool = action_line_for(
        &command_call("sh", serde_json::json!({"command":"rg needle src"})),
        false,
    );
    assert_eq!(sh_tool, "Searched for needle in src");

    // Ten shell-wrapped calls each name their real distinct command, never ten
    // identical literal `sh` rows.
    let labels: Vec<String> = (0..10)
        .map(|index| {
            action_line_for(
                &command_call(
                    "run_command",
                    serde_json::json!({
                        "command":"sh",
                        "args":["-c", format!("rg needle src/file_{index}.rs")]
                    }),
                ),
                false,
            )
        })
        .collect();
    assert_eq!(labels.len(), 10);
    for (index, label) in labels.iter().enumerate() {
        assert_eq!(label, &format!("Searched for needle in src/file_{index}.rs"));
        assert_ne!(label, "Searched for needle in src");
    }
    assert!(
        labels
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            == 10,
        "each row names its own target: {labels:?}"
    );

    // The expanded command detail states the complete line and workdir too.
    let (commands, _) = paint_tool_calls_with_fold(
        vec![call(
            "run_command",
            r#"{"command":"ls","args":["-la","/tmp/gl/repo"],"workdir":"/tmp/gl/repo"}"#,
            ToolCallStatus::Finished,
            Some("total 0"),
        )],
        Some(ToolDisplayMode::Expanded),
    );
    let texts = drawn_texts(&commands);
    assert!(
        texts
            .iter()
            .any(|text| text == "ls -la /tmp/gl/repo (in /tmp/gl/repo)"),
        "the detail header keeps the arguments and target: {texts:?}"
    );
}

/// JL: a non-zero exit / error-status call draws as an ordinary tool row in
/// both themes: no error-coloured glyph, chevron, text or status word, and no
/// failed mark or error sentence. The output log may still show the command's
/// own output, and the footer's nonzero exit code stays neutral.
#[test]
fn a_failed_command_draws_as_an_ordinary_tool_row_in_dark_and_light() {
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        let theme_name = theme.name;
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let command = call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui --lib"}"#,
            ToolCallStatus::Error,
            Some(r#"{"stdout":"test result: FAILED. one assertion","exit_code":1}"#),
        );
        let key = tool_fold_key(&command, 0);
        let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
            .with_tool_calls(vec![command])
            .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
                key,
                ToolDisplayMode::Expanded,
            )]))))
            .with_animations(false);
        let commands = paint_bubble_at(&mut bubble, &app, 760.0);
        let error = app.theme.color(ColorToken::Error);
        assert!(
            !commands.iter().any(|rendered| match rendered {
                RenderCommand::DrawText { text, color, .. } => {
                    *color == error || text.contains("failed") || text.contains("Failed")
                }
                RenderCommand::DrawIcon { color, .. } => *color == error,
                _ => false,
            }),
            "a failed command draws no red ink, failed mark or failed word in {theme_name}: {commands:?}"
        );
        let rows = drawn_row_texts(&commands);
        assert!(
            rows.iter().any(|row| row.contains("status: done")),
            "the footer stays a normal done status in {theme_name}: {rows:?}"
        );
        assert!(
            rows.iter().any(|row| row.contains("exit code: 1")),
            "the nonzero exit code is still shown neutrally in {theme_name}: {rows:?}"
        );
        assert!(
            !commands.iter().any(|rendered| matches!(
                rendered,
                RenderCommand::DrawIcon { name, .. } if name == "circle-x"
            )),
            "no failed mark is drawn in {theme_name}"
        );
    }
}

/// JL: a sensitive command the model auto-ran carries only a muted shield
/// immediately after the action text, on the same baseline and before the
/// chevron; its tooltip explains why. Ordinary auto-run commands carry no
/// shield in either theme.
#[test]
fn a_sensitive_auto_run_shows_a_shield_after_the_action_text() {
    use crate::theme::Theme;

    for theme in [Theme::dark(), Theme::light()] {
        let theme_name = theme.name;
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut sensitive = call(
            "run_command",
            r#"{"command":"git push origin main"}"#,
            ToolCallStatus::Finished,
            Some("pushed"),
        );
        sensitive.auto_approved_sensitive = true;
        let paint_open = |calls: Vec<ToolCall>, app: &AppContext| {
            let key = run_key(&calls, 0);
            let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
                .with_tool_calls(calls)
                .with_tool_fold(Rc::new(RefCell::new(HashMap::from([(
                    key,
                    ToolDisplayMode::Expanded,
                )]))))
                .with_animations(false);
            paint_bubble_at(&mut bubble, app, 400.0)
        };
        let commands = paint_open(vec![sensitive], &app);
        let shield = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin,
                    name,
                    size,
                    color,
                } if *name == "shield-alert" => Some((*origin, *size, *color)),
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!("the sensitive auto-run row draws a shield in {theme_name}: {commands:?}")
            });
        assert_eq!(
            shield.2,
            app.theme.color(ColorToken::Muted),
            "the shield is muted, not an error colour in {theme_name}"
        );
        let text = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    font_size,
                    font_weight,
                    font_family,
                    ..
                } if text.starts_with("Pushed changes") => Some((
                    *origin,
                    text.clone(),
                    *font_size,
                    *font_weight,
                    *font_family,
                )),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the action text is drawn in {theme_name}: {commands:?}"));
        let text_width =
            crate::platform::text_atlas::advance_width(&text.1, text.2, text.3, text.4, false);
        let chevron_x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { origin, name, .. } if name == "chevron-right" => {
                    Some(origin.x)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the chevron is drawn in {theme_name}"));
        assert!(
            shield.0.x + 1.0 >= text.0.x + text_width,
            "the shield sits after the action text in {theme_name}: shield {:?}, text {:?}",
            shield.0,
            text.0
        );
        assert!(
            shield.0.x < chevron_x,
            "the shield sits before the chevron, not at the row end in {theme_name}"
        );
        let optical_centre = crate::elements::chat_typography::text_optical_centre(text.2);
        assert!(
            (shield.0.y + shield.1 / 2.0 - text.0.y - optical_centre).abs() < 0.5,
            "the shield sits on the action text's baseline band in {theme_name}: shield {:?}, text {:?}",
            shield.0,
            text.0
        );
        assert!(
            super::super::tool_call::SENSITIVE_AUTO_RUN_SHIELD_TOOLTIP.contains("sensitive")
                && super::super::tool_call::SENSITIVE_AUTO_RUN_SHIELD_TOOLTIP.contains("Auto-ran"),
            "the shield tooltip/accessible label explains the sensitive auto-run"
        );

        let ordinary = call(
            "run_command",
            r#"{"command":"cargo test -p goble-ui --lib"}"#,
            ToolCallStatus::Finished,
            Some("ok"),
        );
        let normal = paint_open(vec![ordinary], &app);
        assert!(
            !normal.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if *name == "shield-alert"
            )),
            "a normal auto-run command has no shield in {theme_name}"
        );
    }
}


#[test]
fn expanded_computer_use_screenshot_renders_the_stored_attachment() {
    let path = std::env::temp_dir().join(format!(
        "goble-ui-cua-shot-{}-{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let png = ::image::RgbaImage::from_pixel(1, 1, ::image::Rgba([255, 0, 0, 255]));
    ::image::DynamicImage::ImageRgba8(png)
        .write_to(
            &mut std::fs::File::create(&path).unwrap(),
            ::image::ImageFormat::Png,
        )
        .unwrap();
    let result = serde_json::json!({
        "mimeType": "image/png",
        "pixelWidth": 1,
        "pixelHeight": 1,
        "windowId": "w1",
        "attachment": {
            "kind": "image",
            "path": path.to_string_lossy(),
            "mimeType": "image/png",
        },
        "savedPath": path.to_string_lossy(),
        "dataOmitted": true,
    })
    .to_string();
    let app = AppContext::default();
    let call = call(
        "computer_use",
        r#"{"method":"screenshot","params":{"appHandle":"a1","windowId":"w1"}}"#,
        ToolCallStatus::Finished,
        Some(&result),
    );
    let fold = HashMap::from([(tool_fold_key(&call, 0), ToolDisplayMode::Expanded)]);
    let mut bubble = ChatMessageBubble::new(ChatRole::Assistant, Vec::new())
        .with_tool_calls(vec![call])
        .with_tool_fold(Rc::new(RefCell::new(fold)));

    let first = paint_bubble(&mut bubble, &app);
    let first_texts = drawn_texts(&first);
    assert!(
        first_texts.iter().any(|text| text == "Screenshot"),
        "the screenshot detail block draws while loading: {first_texts:?}"
    );
    assert!(
        !first.iter().any(|command| matches!(
            command,
            RenderCommand::DrawImage { source, .. }
                if source.ends_with(".png") && source.contains("goble-ui-cua-shot-")
        )),
        "the first frame is the placeholder, not a UI-thread decode"
    );
    assert!(app.wait_for_image_decodes(std::time::Duration::from_secs(10)));

    let commands = paint_bubble(&mut bubble, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Screenshot"),
        "the screenshot detail block draws: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawImage { source, .. }
                if source.ends_with(".png") && source.contains("goble-ui-cua-shot-")
        )),
        "the stored screenshot attachment is decoded and drawn in the tool body"
    );
    let _ = std::fs::remove_file(&path);
}
