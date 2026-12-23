use super::*;
use crate::color::ColorU;
use crate::elements::AppContext;
use crate::elements::Element;
use crate::elements::LayoutContext;
use crate::elements::SizeConstraint;
use crate::geometry::vec2f;
use crate::geometry::Vector2F;
use crate::render::RenderCommand;
use crate::test_util::{command_counts, render_element};
use crate::theme::ColorToken;

fn sample_text() -> String {
    [
        "diff --git a/src/lib.rs b/src/lib.rs",
        "index 1111111..2222222 100644",
        "--- a/src/lib.rs",
        "+++ b/src/lib.rs",
        "@@ -1,3 +1,4 @@ fn main() {",
        " fn main() {",
        "-    let x = 1;",
        "+    let x = 2;",
        "+    let y = 3;",
        " }",
        "@@ -10,3 +11,2 @@ fn other() {",
        "     do_thing();",
        "-    removed();",
        " }",
    ]
    .join("\n")
}

fn painted_diff() -> Vec<(String, ColorU)> {
    let app = AppContext::default();
    let mut element: Box<dyn Element> = Box::new(Diff::new(parse_unified_diff(&sample_text())));
    let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } => Some((text.clone(), *color)),
            _ => None,
        })
        .collect()
}

#[test]
fn parses_unified_diff_into_hunks() {
    let hunks = parse_unified_diff(&sample_text());
    assert_eq!(hunks.len(), 2);
    assert_eq!(
        (
            hunks[0].old_start,
            hunks[0].old_count,
            hunks[0].new_start,
            hunks[0].new_count
        ),
        (1, 3, 1, 4)
    );
    assert_eq!(hunks[0].section, "fn main() {");
    assert_eq!(hunks[0].header(), "@@ -1,3 +1,4 @@ fn main() {");
    assert_eq!(hunks[1].header(), "@@ -10,3 +11,2 @@ fn other() {");
}

#[test]
fn gutter_columns_encode_the_change_type() {
    let hunks = parse_unified_diff(&sample_text());
    let lines = &hunks[0].lines;
    // Context: both columns carry a number.
    assert_eq!(lines[0].kind, DiffLineKind::Context);
    assert_eq!((lines[0].old_line, lines[0].new_line), (Some(1), Some(1)));
    // Removed: only the old column is populated.
    assert_eq!(lines[1].kind, DiffLineKind::Removed);
    assert_eq!((lines[1].old_line, lines[1].new_line), (Some(2), None));
    // Added: only the new column is populated.
    assert_eq!(lines[2].kind, DiffLineKind::Added);
    assert_eq!((lines[2].old_line, lines[2].new_line), (None, Some(2)));
    assert_eq!((lines[3].old_line, lines[3].new_line), (None, Some(3)));
}

#[test]
fn hunk_and_diff_line_counts() {
    let hunks = parse_unified_diff(&sample_text());
    assert_eq!(
        (hunks[0].added(), hunks[0].removed(), hunks[0].context()),
        (2, 1, 2)
    );
    assert_eq!(
        (hunks[1].added(), hunks[1].removed(), hunks[1].context()),
        (0, 1, 2)
    );
    let diff = Diff::new(hunks);
    assert_eq!(
        diff.stats(),
        DiffStats {
            added: 2,
            removed: 2
        }
    );
}

#[test]
fn skipped_context_between_hunks_is_a_gap_row() {
    let diff = Diff::new(parse_unified_diff(&sample_text()));
    let rows = diff.display_rows();

    let gaps: Vec<usize> = rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::Gap { skipped } => Some(*skipped),
            _ => None,
        })
        .collect();
    // Hunk 1 ends at old line 4; hunk 2 starts at old line 10.
    assert_eq!(gaps, vec![6]);

    let gap_at = rows
        .iter()
        .position(|row| matches!(row, DiffRow::Gap { .. }))
        .expect("a gap row");
    let second_header = rows
        .iter()
        .position(|row| matches!(row, DiffRow::HunkHeader { old_start: 10, .. }))
        .expect("the second hunk header");
    assert_eq!(gap_at + 1, second_header, "the gap sits between the hunks");
    assert!(
        matches!(rows[0], DiffRow::HunkHeader { old_start: 1, .. }),
        "the first row is the first hunk's header, not a gap"
    );
    // 2 headers + 5 body lines + 3 body lines + 1 gap.
    assert_eq!(rows.len(), 11);
}

#[test]
fn renders_gutters_and_theme_change_colours() {
    let app = AppContext::default();
    let runs = painted_diff();
    let success = app.theme.color(ColorToken::Success);
    let error = app.theme.color(ColorToken::Error);
    let text = app.theme.color(ColorToken::Text);
    let muted = app.theme.color(ColorToken::Muted);

    assert!(
        !runs.iter().any(|(run, _)| run == "+" || run == "-"),
        "a diff draws no +/- sign column, got {runs:?}"
    );
    assert!(
        runs.iter()
            .any(|(run, color)| run == "    let x = 2;" && *color == success),
        "added body text uses the success token"
    );
    assert!(
        runs.iter()
            .any(|(run, color)| run == "    let x = 1;" && *color == error),
        "removed body text uses the error token"
    );
    assert!(
        runs.iter()
            .any(|(run, color)| run == "fn main() {" && *color == text),
        "context body text stays in the text token"
    );
    // The one gutter draws a row's new number, or the old one for a removed
    // line, in the muted token.
    assert!(runs
        .iter()
        .any(|(run, color)| run == "11" && *color == muted));
    assert!(runs
        .iter()
        .any(|(run, color)| run == "12" && *color == muted));
}

#[test]
fn changed_rows_paint_the_theme_band_at_full_width() {
    let app = AppContext::default();
    let mut element: Box<dyn Element> = Box::new(Diff::new(parse_unified_diff(&sample_text())));
    let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);

    let insert = app.theme.color(ColorToken::DiffInsertBg);
    let delete = app.theme.color(ColorToken::DiffDeleteBg);
    let width = element.size().expect("a laid out diff has a size").x;

    let bands: Vec<(ColorU, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == insert || *color == delete => {
                Some((*color, rect.width()))
            }
            _ => None,
        })
        .collect();

    assert!(
        bands.iter().any(|(color, _)| *color == insert),
        "an added row paints the insert band, got {bands:?}"
    );
    assert!(
        bands.iter().any(|(color, _)| *color == delete),
        "a removed row paints the delete band, got {bands:?}"
    );
    assert!(
        bands.iter().all(|(_, band_width)| *band_width == width),
        "every band spans the full row width {width}, got {bands:?}"
    );

    // The weak 10% surface tint this used to be is gone.
    let surface = app.theme.color(ColorToken::Surface);
    let success = app.theme.color(ColorToken::Success);
    let error = app.theme.color(ColorToken::Error);
    let old_tints = [surface.mix(&success, 0.10), surface.mix(&error, 0.10)];
    assert!(
        !bands.iter().any(|(color, _)| old_tints.contains(color)),
        "changed rows no longer paint a 10% surface tint, got {bands:?}"
    );
}

#[test]
fn changed_lines_are_highlighted_inside_the_band() {
    let line = "    let x = 2;";
    let app = AppContext::default();
    let mut element: Box<dyn Element> =
        Box::new(Diff::new(parse_unified_diff(&sample_text())).with_language("src/lib.rs"));
    let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
    let insert = app.theme.color(ColorToken::DiffInsertBg);

    let band = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == insert => Some(*rect),
            _ => None,
        })
        .expect("the first added row paints an insert band");

    let mut runs: Vec<(f32, String, ColorU)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text,
                color,
                ..
            } if origin.y >= band.min_y() && origin.y < band.max_y() => {
                Some((origin.x, text.clone(), *color))
            }
            _ => None,
        })
        .collect();
    runs.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("finite x"));

    let joined: String = runs.iter().map(|(_, text, _)| text.as_str()).collect();
    assert!(
        joined.ends_with(line),
        "the runs reconstruct the code line, got {joined:?}"
    );

    let drawn: std::collections::HashSet<ColorU> =
        runs.iter().map(|(_, _, color)| *color).collect();
    assert!(
        drawn.len() > 1,
        "the code inside the band is painted in the highlighter's colours: {drawn:?}"
    );
}

/// Function names are syntax runs, not the change colour: context, removed and
/// added rows all keep the theme's Function Definition foreground even though
/// the changed rows carry their own insert/delete band.
#[test]
fn function_names_keep_the_function_colour_on_mixed_rows() {
    let function = ColorU::new(0x7a, 0xa2, 0xf7, 0xff);
    let cases = [
        (
            "src/panes.rs",
            "pub fn build_panes(state: &State) -> Vec<Pane> {",
            "build_panes",
        ),
        (
            "src/panes.ts",
            "export function buildPanes(state: State): Pane[] {",
            "buildPanes",
        ),
        ("src/panes.py", "def build_panes(state):", "build_panes"),
    ];
    for (path, declaration, name) in cases {
        let hunks = vec![Hunk {
            old_start: 10,
            old_count: 3,
            new_start: 10,
            new_count: 3,
            section: declaration.to_string(),
            lines: vec![
                DiffLine {
                    kind: DiffLineKind::Context,
                    old_line: Some(10),
                    new_line: Some(10),
                    text: declaration.to_string(),
                },
                DiffLine {
                    kind: DiffLineKind::Removed,
                    old_line: Some(11),
                    new_line: None,
                    text: declaration.to_string(),
                },
                DiffLine {
                    kind: DiffLineKind::Added,
                    old_line: None,
                    new_line: Some(11),
                    text: declaration.to_string(),
                },
            ],
        }];
        let app = AppContext::default();
        let mut element: Box<dyn Element> = FileDiffView::new(hunks)
            .with_language(path)
            .with_line_numbers(false)
            .with_hunk_headers(false)
            .finish();
        let commands = render_element(&mut element, vec2f(900.0, 240.0), &app);

        let name_runs: Vec<ColorU> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, color, .. } if text == name => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(
            name_runs,
            vec![function; 3],
            "{path}: the function name is the theme's Function Definition colour on the context, \
             removed and added rows, got {name_runs:?}"
        );

        // The change tint is behind the row, not over its foregrounds.
        let insert = app.theme.color(ColorToken::DiffInsertBg);
        let delete = app.theme.color(ColorToken::DiffDeleteBg);
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::FillRect { color, .. } if *color == insert)),
            "{path}: the added row paints its insert band"
        );
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::FillRect { color, .. } if *color == delete)),
            "{path}: the removed row paints its delete band"
        );
    }
}

/// The review diff reads as code, not as a two-colour change: a function
/// declaration and calls, a keyword, a type, a string, a number and a comment
/// each take their own theme foreground, on both hunks of a multi-hunk diff.
/// The add/delete bands and the gutter numbers stay outside that palette.
#[test]
fn review_diff_carries_the_full_syntax_palette_across_hunks() {
    let function = ColorU::new(0x7a, 0xa2, 0xf7, 0xff);
    // `export` is the theme's keyword.control colour; `function` is its
    // storage type, so the scene pins the former here.
    let keyword = ColorU::new(0x7d, 0xcf, 0xff, 0xff);
    // TSX scopes a type name as `entity.name`, the theme's entity foreground.
    let type_name = ColorU::new(0xc8, 0xc8, 0xc8, 0xff);
    let string = ColorU::new(0x9e, 0xce, 0x6a, 0xff);
    let number = ColorU::new(0xff, 0x9e, 0x64, 0xff);
    let comment = ColorU::new(0x51, 0x59, 0x7d, 0xff);

    let line = |kind, old, new, text: &str| DiffLine {
        kind,
        old_line: old,
        new_line: new,
        text: text.to_string(),
    };
    let hunks = vec![
        Hunk {
            old_start: 40,
            old_count: 4,
            new_start: 40,
            new_count: 4,
            section: "export function buildPanes(state: State) {".to_string(),
            lines: vec![
                line(
                    DiffLineKind::Context,
                    Some(40),
                    Some(40),
                    "export function buildPanes(state: State): Pane[] {",
                ),
                line(
                    DiffLineKind::Removed,
                    Some(41),
                    None,
                    "  return legacyLayout(state);",
                ),
                line(
                    DiffLineKind::Added,
                    None,
                    Some(41),
                    "  const rows: Array<Pane> = layoutPanes(state, \"review\", 2);",
                ),
                line(
                    DiffLineKind::Context,
                    Some(42),
                    Some(42),
                    "  // keep the panes order",
                ),
            ],
        },
        Hunk {
            old_start: 80,
            old_count: 2,
            new_start: 80,
            new_count: 2,
            section: "function second() {".to_string(),
            lines: vec![
                line(
                    DiffLineKind::Context,
                    Some(80),
                    Some(80),
                    "function second() {",
                ),
                line(
                    DiffLineKind::Context,
                    Some(81),
                    Some(81),
                    "  collectPanes(state);",
                ),
            ],
        },
    ];
    let app = AppContext::default();
    let mut element: Box<dyn Element> = FileDiffView::new(hunks)
        .with_language("src/Panes.tsx")
        .with_hunk_headers(false)
        .with_fill_width(true)
        .finish();
    let commands = render_element(&mut element, vec2f(760.0, 320.0), &app);

    let drawn = |text: &str| -> Vec<(ColorU, f32)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text: drawn,
                    color,
                    ..
                } if drawn == text => Some((*color, origin.x)),
                _ => None,
            })
            .collect()
    };
    let one = |text: &str, colour: ColorU| {
        let runs = drawn(text);
        assert_eq!(runs.len(), 1, "{text} is one highlighted run, got {runs:?}");
        assert_eq!(runs[0].0, colour, "{text} takes its theme foreground");
        runs[0].1
    };

    let declaration_x = one("buildPanes", function);
    one("legacyLayout", function);
    one("layoutPanes", function);
    let call_x = one("collectPanes", function);
    one("export", keyword);
    one("Array", type_name);
    one("review", string);
    one("2", number);
    let comment_runs: Vec<(String, ColorU, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text,
                color,
                ..
            } if text.starts_with("//") => Some((text.clone(), *color, origin.x)),
            _ => None,
        })
        .collect();
    assert!(
        comment_runs.iter().any(|(_, colour, _)| *colour == comment),
        "the comment is its theme foreground: {comment_runs:?}"
    );

    // Both hunks are coloured: the declaration is in the first hunk and the
    // call in the second, and both are real code-column runs.
    assert!(
        declaration_x > 0.0 && call_x > 0.0,
        "both hunks are coloured: {declaration_x} {call_x}"
    );

    // The line numbers are gutter runs, not syntax runs: no token colour is
    // painted at or left of the gutter's own column.
    let numbers: Vec<(String, ColorU, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text,
                color,
                ..
            } if origin.x < 100.0
                && text.chars().all(|c| c.is_ascii_digit())
                && !text.is_empty() =>
            {
                Some((text.clone(), *color, origin.x))
            }
            _ => None,
        })
        .collect();
    assert!(
        numbers.iter().any(|(text, ..)| text == "40"),
        "the hunk's line numbers are drawn: {numbers:?}"
    );
    let gutter_right = numbers
        .iter()
        .map(|(_, _, x)| *x)
        .fold(f32::NEG_INFINITY, f32::max);
    let token_colours = [function, keyword, type_name, string, number, comment];
    for (text, colour, x) in &numbers {
        assert!(
            !token_colours.contains(colour),
            "line number {text} wears a syntax colour {colour:?}: {numbers:?}"
        );
        assert!(
            *x <= gutter_right,
            "line number {text} stays in the gutter column: {numbers:?}"
        );
    }
    for token in [
        "buildPanes",
        "legacyLayout",
        "layoutPanes",
        "collectPanes",
        "export",
        "Array",
        "review",
        "2",
    ] {
        for (_, x) in drawn(token) {
            assert!(
                x > gutter_right,
                "{token} is drawn in the code column, right of the gutter: {x} <= {gutter_right}"
            );
        }
    }
    for (text, _, x) in &comment_runs {
        assert!(
            *x > gutter_right,
            "the comment run {text:?} is right of the gutter: {x} <= {gutter_right}"
        );
    }

    // The row tints are still behind the text and separate from its colour.
    let insert = app.theme.color(ColorToken::DiffInsertBg);
    let delete = app.theme.color(ColorToken::DiffDeleteBg);
    let bands: Vec<ColorU> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { color, .. } if *color == insert || *color == delete => {
                Some(*color)
            }
            _ => None,
        })
        .collect();
    assert!(
        bands.contains(&insert),
        "the added row keeps its insert band"
    );
    assert!(
        bands.contains(&delete),
        "the removed row keeps its delete band"
    );
    assert!(
        !token_colours.contains(&insert) && !token_colours.contains(&delete),
        "the change bands are not token colours"
    );
}

#[test]
fn an_unknown_language_keeps_the_flat_change_colour() {
    let app = AppContext::default();
    let mut element: Box<dyn Element> =
        Box::new(Diff::new(parse_unified_diff(&sample_text())).with_language("not-a-language"));
    let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
    let success = app.theme.color(ColorToken::Success);
    let runs: Vec<(String, ColorU)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } => Some((text.clone(), *color)),
            _ => None,
        })
        .collect();
    assert!(
        runs.iter()
            .any(|(run, color)| run == "    let x = 2;" && *color == success),
        "an unresolved language must fall back to the flat success colour, got {runs:?}"
    );
}

#[test]
fn draws_the_hunk_header_and_the_skipped_context_separator() {
    let runs = painted_diff();
    assert!(
        runs.iter()
            .any(|(run, _)| run == "@@ -1,3 +1,4 @@ fn main() {"),
        "the first hunk header is drawn"
    );
    assert!(
        runs.iter()
            .any(|(run, _)| run == "@@ -10,3 +11,2 @@ fn other() {"),
        "the second hunk header is drawn"
    );
    assert!(
        runs.iter()
            .any(|(run, _)| run == "... 6 unchanged lines skipped"),
        "the gap separator names how much context was skipped, got {runs:?}"
    );
}

#[test]
fn is_inline_and_draws_no_box() {
    let app = AppContext::default();
    let mut element: Box<dyn Element> = Box::new(Diff::new(parse_unified_diff(&sample_text())));
    let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
    let counts = command_counts(&commands);

    assert_eq!(
        counts.stroke_rect, 0,
        "a diff is inline: it draws no border"
    );
    for command in &commands {
        if let RenderCommand::FillRect { corner_radius, .. } = command {
            assert_eq!(
                *corner_radius, 0.0,
                "diff rows are square rails and tints, never a rounded card"
            );
        }
    }
    assert!(
        counts.fill_rect > 0,
        "changed rows paint a full-width tint and a gutter fill"
    );
    assert!(counts.draw_text > 0);
}

#[test]
fn empty_diff_lays_out_to_nothing() {
    let app = AppContext::default();
    let mut element: Box<dyn Element> = Box::new(Diff::new(Vec::new()));
    let commands = render_element(&mut element, vec2f(300.0, 200.0), &app);
    assert!(commands.is_empty(), "an empty diff paints nothing");
    assert_eq!(element.size(), Some(Vector2F::zero()));
}

/// The inline transcript diff (a changed-file card's body) uses the same rule:
/// a digit-measured narrow gutter, muted numbers, no sign column, and the code
/// begins at the gutter's edge.
#[test]
fn inline_diff_uses_the_narrow_gutter_with_no_sign_gap() {
    let app = AppContext::default();
    let mut element: Box<dyn Element> = Box::new(Diff::new(parse_unified_diff(&sample_text())));
    let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
    let gutter = narrow_gutter(2);
    assert!(gutter < 42.0, "the inline gutter is narrower than 3.5em");

    let texts = text_runs(&commands);
    assert!(
        !texts.iter().any(|(text, _, _)| text == "+" || text == "-"),
        "the inline diff draws no +/- column: {texts:?}"
    );
    let x = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "    let x = 2;" => {
                Some(origin.x)
            }
            _ => None,
        })
        .expect("the added line is drawn");
    assert!(
        (x - gutter).abs() < 0.01,
        "the inline code starts at the gutter edge {gutter}, got {x}"
    );
    let numbers = number_runs(&commands, gutter);
    assert!(!numbers.is_empty(), "the inline diff numbers the body");
    assert_one_number_column(&numbers, gutter, "inline");
}

#[test]
fn hiding_line_numbers_drops_the_gutters() {
    let app = AppContext::default();
    let mut element: Box<dyn Element> =
        Box::new(Diff::new(parse_unified_diff(&sample_text())).with_line_numbers(false));
    let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
    let runs: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        !runs.iter().any(|run| run == "11" || run == "12"),
        "the gutter numbers must not be drawn, got {runs:?}"
    );
    assert!(runs.iter().any(|run| run == "    let x = 2;"));
}

// ---------------------------------------------------------------------------
// DiffSpec: DSH's measurements are declared once, in public constants.
// ---------------------------------------------------------------------------

#[test]
fn diff_spec_carries_dshs_review_changed_files_and_line_tokens() {
    use crate::elements::diff::DiffSpec;

    assert_eq!(DiffSpec::REVIEW_HEADER_HEIGHT, 38.0);
    assert_eq!(DiffSpec::REVIEW_SELECTOR_HEIGHT, 28.0);
    assert_eq!(DiffSpec::REVIEW_TOOL_SIZE, 28.0);

    assert_eq!(DiffSpec::CHANGED_FILES_HEADER_HEIGHT, 60.0);
    assert_eq!(DiffSpec::CHANGED_FILES_TILE, 40.0);
    assert_eq!(DiffSpec::CHANGED_FILES_TILE_RADIUS, 10.0);
    assert_eq!(DiffSpec::CHANGED_FILES_TITLE_SIZE, 13.0);
    assert_eq!(DiffSpec::CHANGED_FILES_TITLE_LINE_HEIGHT, 20.0);
    assert_eq!(DiffSpec::CHANGED_FILES_STAT_SIZE, 10.0);
    assert_eq!(DiffSpec::CHANGED_FILES_STAT_LINE_HEIGHT, 16.0);
    assert_eq!(
        (
            DiffSpec::CHANGED_FILES_ROW_PAD_TOP,
            DiffSpec::CHANGED_FILES_ROW_PAD_RIGHT,
            DiffSpec::CHANGED_FILES_ROW_PAD_BOTTOM,
            DiffSpec::CHANGED_FILES_ROW_PAD_LEFT,
        ),
        (7.0, 18.0, 7.0, 14.0)
    );
    assert_eq!(DiffSpec::CHANGED_FILES_PATH_SIZE, 12.0);
    assert_eq!(DiffSpec::CHANGED_FILES_COUNT_SIZE, 11.0);
    assert_eq!(DiffSpec::CHANGED_FILES_COUNT_LINE_HEIGHT, 18.0);
    assert_eq!(DiffSpec::CHANGED_FILES_FOLD, 4);

    assert_eq!(DiffSpec::DIFF_LINE_HEIGHT, 22.0);
    // The gutter is measured from the digits plus a small pad either side; it
    // has no fixed em width and no sign column.
    assert_eq!(DiffSpec::DIFF_GUTTER_PAD_LEFT, 4.0);
    assert_eq!(DiffSpec::DIFF_GUTTER_PAD_RIGHT, 6.0);
}

// ---------------------------------------------------------------------------
// FileDiffView: the reusable unified/split comparison.
// ---------------------------------------------------------------------------

fn commands_for(element: &mut Box<dyn Element>, width: f32) -> Vec<RenderCommand> {
    let app = AppContext::default();
    crate::test_util::render_element(element, vec2f(width, 2_000.0), &app)
}

fn text_runs(commands: &[RenderCommand]) -> Vec<(String, ColorU, f32)> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text,
                color,
                origin,
                ..
            } => Some((text.clone(), *color, origin.y)),
            _ => None,
        })
        .collect()
}

/// The narrow gutter the comparison measures for `digits` line-number digits:
/// the digits' mono advance plus the two small pads.
fn narrow_gutter(digits: u32) -> f32 {
    use crate::platform::text_atlas::{measure_text_family, FontWeight};
    use crate::theme::FontFamily;

    let digits = "0".repeat(digits.max(1) as usize);
    measure_text_family(
        &digits,
        DiffSpec::DIFF_FONT_SIZE,
        DiffSpec::DIFF_LINE_HEIGHT_FACTOR,
        f32::INFINITY,
        FontWeight::Regular,
        FontFamily::Mono,
        false,
    )
    .x + DiffSpec::DIFF_GUTTER_PAD_LEFT
        + DiffSpec::DIFF_GUTTER_PAD_RIGHT
}

/// Every line-number run a comparison draws, as `(digits, left, right)`. The
/// right edge is what must line up: one narrow number and one wide number are
/// both right-aligned inside the same gutter column. Runs at or right of the
/// code column are code literals, not gutter numbers.
fn number_runs(commands: &[RenderCommand], gutter: f32) -> Vec<(String, f32, f32)> {
    use crate::platform::text_atlas::{measure_text_family, FontWeight};
    use crate::theme::FontFamily;

    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if !text.is_empty()
                    && text.chars().all(|ch| ch.is_ascii_digit())
                    && origin.x < gutter =>
            {
                let width = measure_text_family(
                    text,
                    DiffSpec::DIFF_FONT_SIZE,
                    DiffSpec::DIFF_LINE_HEIGHT_FACTOR,
                    f32::INFINITY,
                    FontWeight::Regular,
                    FontFamily::Mono,
                    false,
                )
                .x;
                Some((text.clone(), origin.x, origin.x + width))
            }
            _ => None,
        })
        .collect()
}

/// Assert the runs form exactly one right-aligned gutter column.
fn assert_one_number_column(runs: &[(String, f32, f32)], gutter: f32, label: &str) {
    let expected_right = gutter - DiffSpec::DIFF_GUTTER_PAD_RIGHT;
    for (text, _, right) in runs {
        assert!(
            (right - expected_right).abs() < 0.01,
            "{label}: number {text:?} ends at {right}, not the single gutter's \
             right edge {expected_right}: {runs:?}"
        );
    }
    let mut rights: Vec<f32> = runs.iter().map(|(_, _, right)| *right).collect();
    rights.sort_by(|a, b| a.total_cmp(b));
    rights.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    assert_eq!(
        rights.len(),
        1,
        "{label}: every number shares one column edge: {runs:?}"
    );
}

#[test]
fn file_diff_view_draws_one_narrow_unified_gutter_and_bands() {
    let app = AppContext::default();
    let hunks = parse_unified_diff(&sample_text());
    let mut element: Box<dyn Element> = FileDiffView::new(hunks)
        .with_layout(DiffLayout::Unified)
        .with_language("src/lib.rs")
        .finish();
    let commands = commands_for(&mut element, 600.0);
    let size = element.size().expect("a laid out comparison has a size");

    // Two hunks: 2 headers (22 + 4 + 4), 8 body rows at 22, one 8 px hunk gap
    // and the body's 8 + 16 vertical padding.
    assert_eq!(
        size.y,
        8.0 + (30.0 * 2.0) + (22.0 * 8.0) + (8.0 * 2.0) + 16.0
    );

    let insert = app.theme.color(ColorToken::DiffInsertBg);
    let delete = app.theme.color(ColorToken::DiffDeleteBg);
    let bands: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == insert || *color == delete => {
                Some(rect.width())
            }
            _ => None,
        })
        .collect();
    assert!(
        bands.iter().any(|width| *width == size.x),
        "changed rows paint the full comparison width, got {bands:?}"
    );

    let marker_fills = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if *color == app.theme.color(ColorToken::Success)
                        || *color == app.theme.color(ColorToken::Error)
            )
        })
        .count();
    assert_eq!(
        marker_fills, 0,
        "a changed row carries no success/error rail: the band and the number are the signal"
    );

    let texts = text_runs(&commands);
    assert!(texts
        .iter()
        .any(|(text, _, _)| text == "@@ -1,3 +1,4 @@ fn main() {"));
    assert!(
        !texts.iter().any(|(text, _, _)| text == "+" || text == "-"),
        "the comparison draws no +/- sign column"
    );

    // One column, numbered from the new file: context 1, removed 2 (its old
    // number in the same slot), adds 2 and 3, context 4; then hunk two 11, 11,
    // 12. There is no second gutter and no repeated pair of columns.
    let gutter = narrow_gutter(2);
    assert!(gutter < 42.0, "the measured gutter is narrower than 3.5em");
    let numbers = number_runs(&commands, gutter);
    let drawn: Vec<&str> = numbers.iter().map(|(text, _, _)| text.as_str()).collect();
    assert_eq!(drawn, ["1", "2", "2", "3", "4", "11", "11", "12"]);
    assert_one_number_column(&numbers, gutter, "mixed hunk");
    assert!(
        texts
            .iter()
            .any(|(text, color, _)| text == "1" && *color == app.theme.color(ColorToken::Muted)),
        "the gutter numbers stay muted"
    );
}

/// The old sign column is gone: the code starts exactly where the narrow
/// gutter ends, with no blank strip where `+`/`-` used to sit.
#[test]
fn file_diff_view_code_starts_at_the_narrow_gutter_with_no_gap() {
    let hunks = parse_unified_diff(&sample_text());
    let mut element: Box<dyn Element> = FileDiffView::new(hunks).finish();
    let commands = commands_for(&mut element, 600.0);
    let gutter = narrow_gutter(2);

    for line in ["    let x = 2;", "    let x = 1;", "fn main() {"] {
        let x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == line => Some(origin.x),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the comparison draws {line:?}"));
        assert!(
            (x - gutter).abs() < 0.01,
            "code {line:?} starts at the gutter edge {gutter}, got {x}"
        );
    }
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "+" || text == "-"
        )),
        "no sign glyph is drawn"
    );
}

/// The gutter width follows the widest number in the diff, not a fixed em
/// column; the smaller number is still right-aligned inside it.
#[test]
fn file_diff_view_gutter_tightens_to_the_digit_count() {
    fn context_at(number: u32) -> Vec<Hunk> {
        vec![Hunk {
            old_start: number,
            old_count: 1,
            new_start: number,
            new_count: 1,
            section: String::new(),
            lines: vec![DiffLine {
                kind: DiffLineKind::Context,
                old_line: Some(number),
                new_line: Some(number),
                text: "value".to_string(),
            }],
        }]
    }

    let mut one: Box<dyn Element> = FileDiffView::new(context_at(9)).finish();
    let one_commands = commands_for(&mut one, 400.0);
    let one_gutter = narrow_gutter(1);
    let one_x = one_commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "value" => Some(origin.x),
            _ => None,
        })
        .expect("the one-digit body text");
    assert!((one_x - one_gutter).abs() < 0.01);

    let mut four: Box<dyn Element> = FileDiffView::new(context_at(1234)).finish();
    let four_commands = commands_for(&mut four, 400.0);
    let four_gutter = narrow_gutter(4);
    let four_x = four_commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if text == "value" => Some(origin.x),
            _ => None,
        })
        .expect("the four-digit body text");
    assert!((four_x - four_gutter).abs() < 0.01);
    assert!(
        four_gutter > one_gutter,
        "a four-digit gutter {four_gutter} is wider than a one-digit one {one_gutter}"
    );
    assert!(
        four_gutter < 42.0,
        "even four digits stay narrower than the old 3.5em gutter: {four_gutter}"
    );
    let numbers = number_runs(&four_commands, four_gutter);
    assert_eq!(
        numbers
            .iter()
            .map(|(text, _, _)| text.as_str())
            .collect::<Vec<_>>(),
        ["1234"]
    );
    assert_one_number_column(&numbers, four_gutter, "four digits");
}

/// A split comparison keeps one gutter per side, each measured from that
/// side's numbers, and still draws no sign glyphs.
#[test]
fn file_diff_view_split_has_one_narrow_gutter_per_side_and_no_signs() {
    let hunks = vec![Hunk {
        old_start: 100,
        old_count: 1,
        new_start: 1,
        new_count: 1,
        section: String::new(),
        lines: vec![
            DiffLine {
                kind: DiffLineKind::Removed,
                old_line: Some(100),
                new_line: None,
                text: "old_value".to_string(),
            },
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                text: "new_value".to_string(),
            },
        ],
    }];
    let mut element: Box<dyn Element> = FileDiffView::new(hunks)
        .with_layout(DiffLayout::Split)
        .finish();
    let commands = commands_for(&mut element, 600.0);
    let width = element.size().expect("laid out").x;
    let cell = (width - DiffSpec::DIFF_SPLIT_DIVIDER) * 0.5;
    let old_gutter = narrow_gutter(3);
    let new_gutter = narrow_gutter(1);
    assert!(old_gutter > new_gutter);

    let x_of = |text: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text: drawn,
                    ..
                } if drawn == text => Some(origin.x),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the split draws {text:?}"))
    };
    assert!(
        (x_of("old_value") - old_gutter).abs() < 0.01,
        "the old side's code starts after its own three-digit gutter"
    );
    assert!(
        (x_of("new_value") - (cell + DiffSpec::DIFF_SPLIT_DIVIDER + new_gutter)).abs() < 0.01,
        "the new side's code starts after its own one-digit gutter"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "+" || text == "-"
        )),
        "the split draws no sign glyph"
    );
}

#[test]
fn file_diff_view_splits_into_two_cells_and_fills_empty_sides() {
    let app = AppContext::default();
    let hunks = parse_unified_diff(&sample_text());
    let mut element: Box<dyn Element> = FileDiffView::new(hunks)
        .with_layout(DiffLayout::Split)
        .finish();
    let commands = commands_for(&mut element, 600.0);

    let text = |needle: &str| {
        commands.iter().any(
            |command| matches!(command, RenderCommand::DrawText { text, .. } if text == needle),
        )
    };
    // The removed line has an old number and an empty new side; the added line
    // the reverse. Context appears on both sides.
    assert!(text("    let x = 1;"), "the removed line draws on the left");
    assert!(text("    let x = 2;"), "the added line draws on the right");
    assert!(text("fn main() {"));

    let empty = ColorU::new(
        app.theme.color(ColorToken::Hover).r,
        app.theme.color(ColorToken::Hover).g,
        app.theme.color(ColorToken::Hover).b,
        128,
    );
    let empty_fills = commands
        .iter()
        .filter(
            |command| matches!(command, RenderCommand::FillRect { color, .. } if *color == empty),
        )
        .count();
    assert!(empty_fills > 0, "paired rows paint an empty side fill");
}

#[test]
fn file_diff_view_wraps_and_doubles_the_row_height() {
    let mut long = String::from("+");
    for _ in 0..60 {
        long.push_str("word ");
    }
    let diff = format!("--- a/long.txt\n+++ b/long.txt\n@@ -1 +1 @@\n-old\n{long}\n");
    let hunks = parse_unified_diff(&diff);
    let mut plain: Box<dyn Element> = FileDiffView::new(hunks.clone()).finish();
    plain.layout(
        SizeConstraint::loose(vec2f(320.0, 2_000.0)),
        &mut LayoutContext::default(),
        &AppContext::default(),
    );
    let plain_height = plain.size().expect("laid out").y;

    let mut wrapped: Box<dyn Element> = FileDiffView::new(hunks).with_wrap(true).finish();
    let commands = commands_for(&mut wrapped, 320.0);
    let wrapped_height = wrapped.size().expect("laid out").y;
    assert!(
        wrapped_height > plain_height,
        "wrapping a long line makes its row taller: plain {plain_height}, wrapped {wrapped_height}"
    );
    let drawn = text_runs(&commands).len();
    assert!(
        drawn > 5,
        "the wrapped line is drawn as several visual lines, got {drawn} runs"
    );
}

#[test]
fn prepared_diff_prepares_split_rows_and_side_colours() {
    let hunks = parse_unified_diff(&sample_text());
    let prepared = PreparedDiff::new(&hunks, "src/lib.rs");
    let split = prepared.split_rows();
    assert!(
        split.iter().any(|row| matches!(row, super::SplitDiffRow::Row(row) if row.left.is_some() && row.right.is_none())),
        "a deletion pairs with an empty new side"
    );
    assert!(
        split.iter().any(|row| matches!(row, super::SplitDiffRow::Row(row) if row.left.is_none() && row.right.is_some())),
        "an addition pairs with an empty old side"
    );
    let (old, new) = prepared.highlighted_lines();
    assert!(
        !old.is_empty() || !new.is_empty(),
        "the prepared sides carry coloured lines"
    );
}

#[test]
fn file_diff_view_paints_nothing_for_an_empty_comparison() {
    let mut element: Box<dyn Element> = FileDiffView::new(Vec::new()).finish();
    let commands = commands_for(&mut element, 400.0);
    assert!(commands.is_empty());
    assert_eq!(element.size(), Some(Vector2F::zero()));
}

// ---------------------------------------------------------------------------
// Highlighted runs and wrapping: the drawn text must reconstruct the source.
// ---------------------------------------------------------------------------

fn context_hunk(text: &str) -> Vec<Hunk> {
    vec![Hunk {
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 1,
        section: "fn build()".to_string(),
        lines: vec![DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(1),
            new_line: Some(1),
            text: text.to_string(),
        }],
    }]
}

/// The body text commands of a one-line comparison, in paint order.
fn body_text(commands: &[RenderCommand]) -> String {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if origin.y >= 30.0 => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_highlighter_reconstructs_the_source_line_byte_for_byte() {
    let lines = [
        "    let panes = build_panes(state);",
        "        draw_new(pane);",
        "        mark_visible(&pane);",
        "    let value = compute(arg_one, arg_two);",
        "fn build_reviewer(state: &ReviewState) -> Reviewer {",
        "    for pane in panes.iter().filter(|pane| pane.visible) {",
    ];
    for line in lines {
        let highlighted = crate::syntax::highlight(line, "rust").expect("rust resolves");
        let joined: String = highlighted
            .iter()
            .flatten()
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(joined, line, "highlight runs must spell the source line");
    }
}

#[test]
fn wrapped_highlighted_lines_reconstruct_the_source_exactly() {
    let lines = [
        "    let panes = build_panes(state);",
        "        draw_new(pane);",
        "    let value = compute(arg_one, arg_two);",
        "fn build_reviewer(state: &ReviewState) -> Reviewer {",
    ];
    for line in lines {
        for wrap in [false, true] {
            for width in [90.0, 120.0, 180.0, 260.0, 320.0] {
                let mut element: Box<dyn Element> = FileDiffView::new(context_hunk(line))
                    .with_language("src/panes.rs")
                    .with_wrap(wrap)
                    .with_line_numbers(false)
                    .finish();
                let commands = commands_for(&mut element, width);
                assert_eq!(
                    body_text(&commands),
                    line,
                    "wrap={wrap} width={width} must draw the source line exactly"
                );
            }
        }
    }
}

#[test]
fn wrapped_highlighted_runs_keep_the_space_at_a_run_boundary() {
    // `build_panes(state)` splits into several highlighted runs; at a width
    // that folds between two of them, every run must still land on the source.
    let line = "    let panes = build_panes(state);";
    let mut element: Box<dyn Element> = FileDiffView::new(context_hunk(line))
        .with_language("src/panes.rs")
        .with_wrap(true)
        .with_line_numbers(false)
        .finish();
    let commands = commands_for(&mut element, 160.0);
    let rows: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if origin.y >= 30.0 => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        rows.len() > 1,
        "the line wraps into at least two rows: {rows:?}"
    );
    assert_eq!(rows.concat(), line);
}

/// NH: a wrapped continuation row starts at the left code margin, never at
/// the original character column of the line. The line's own leading
/// indentation stays on the first visual row only.
#[test]
fn wrapped_continuation_rows_start_at_the_left_code_margin() {
    let line = "    let subtotal_cents: u64 = items.iter().map(|unit_cents| unit_cents.saturating_mul(100)).sum::<u64>();";
    let mut element: Box<dyn Element> = FileDiffView::new(context_hunk(line))
        .with_language("src/items.rs")
        .with_wrap(true)
        .finish();
    let commands = commands_for(&mut element, 260.0);
    let mut rows: Vec<(f32, Vec<(f32, String, ColorU)>)> = Vec::new();
    for command in &commands {
        if let RenderCommand::DrawText {
            origin, text, color, ..
        } = command
        {
            // Body only, and without the one-digit gutter number drawn beside
            // the first visual row.
            if origin.y < 30.0 || text.trim() == "1" {
                continue;
            }
            match rows.iter_mut().find(|(y, _)| (y - origin.y).abs() < 0.5) {
                Some((_, runs)) => runs.push((origin.x, text.clone(), *color)),
                None => rows.push((origin.y, vec![(origin.x, text.clone(), *color)])),
            }
        }
    }
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    assert!(
        rows.len() >= 2,
        "the long line folds across visual rows: {rows:?}"
    );
    let left_edge = |runs: &[(f32, String, ColorU)]| -> f32 {
        runs.iter()
            .map(|(x, _, _)| *x)
            .fold(f32::INFINITY, f32::min)
    };
    let margin = left_edge(&rows[0].1);
    let first_text: String = rows[0].1.iter().map(|(_, text, _)| text.as_str()).collect();
    assert!(
        first_text.starts_with("    let"),
        "the original leading indentation stays on the first visual row: {first_text:?}"
    );
    for (y, runs) in rows.iter().skip(1) {
        let left = left_edge(runs);
        assert!(
            (left - margin).abs() < 0.5,
            "continuation row at y {y} starts at {left}, not the left code margin {margin}: {runs:?}"
        );
        let text: String = runs.iter().map(|(_, text, _)| text.as_str()).collect();
        assert!(
            !text.starts_with(' '),
            "a continuation row has no phantom leading spaces: {text:?}"
        );
    }
    let colours: std::collections::HashSet<_> = rows
        .iter()
        .skip(1)
        .flat_map(|(_, runs)| runs.iter().map(|(_, _, color)| *color))
        .collect();
    assert!(
        colours.len() > 1,
        "syntax colours stay on the continuation rows: {colours:?}"
    );
}

// ---------------------------------------------------------------------------
// One-sided comparisons: split collapses to one full-width column.
// ---------------------------------------------------------------------------

fn add_only_hunk() -> Vec<Hunk> {
    vec![Hunk {
        old_start: 0,
        old_count: 0,
        new_start: 1,
        new_count: 2,
        section: String::new(),
        lines: vec![
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                text: "        draw_new(pane);".to_string(),
            },
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(2),
                text: "        mark_visible(&pane);".to_string(),
            },
        ],
    }]
}

fn del_only_hunk() -> Vec<Hunk> {
    vec![Hunk {
        old_start: 1,
        old_count: 2,
        new_start: 0,
        new_count: 0,
        section: String::new(),
        lines: vec![
            DiffLine {
                kind: DiffLineKind::Removed,
                old_line: Some(1),
                new_line: None,
                text: "        draw_old(pane);".to_string(),
            },
            DiffLine {
                kind: DiffLineKind::Removed,
                old_line: Some(2),
                new_line: None,
                text: "        legacy_footer();".to_string(),
            },
        ],
    }]
}

fn two_sided_hunk() -> Vec<Hunk> {
    vec![Hunk {
        old_start: 1,
        old_count: 1,
        new_start: 1,
        new_count: 1,
        section: String::new(),
        lines: vec![
            DiffLine {
                kind: DiffLineKind::Removed,
                old_line: Some(1),
                new_line: None,
                text: "        draw_old(pane);".to_string(),
            },
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(1),
                text: "        draw_new(pane);".to_string(),
            },
            DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(2),
                text: "        mark_visible(&pane);".to_string(),
            },
        ],
    }]
}

fn empty_fill(commands: &[RenderCommand], app: &AppContext) -> usize {
    let hover = app.theme.color(ColorToken::Hover);
    let empty = ColorU::new(hover.r, hover.g, hover.b, 128);
    commands
        .iter()
        .filter(
            |command| matches!(command, RenderCommand::FillRect { color, .. } if *color == empty),
        )
        .count()
}

#[test]
fn one_sided_unified_diffs_keep_the_same_single_gutter() {
    // A removed-only file still numbers its lines from the old side, in the
    // one column; an added-only file numbers from the new side. Either way the
    // column edge is the same.
    for (label, hunks, expected) in [
        ("add-only", add_only_hunk(), vec!["1", "2"]),
        ("del-only", del_only_hunk(), vec!["1", "2"]),
    ] {
        let mut element: Box<dyn Element> = FileDiffView::new(hunks)
            .with_layout(DiffLayout::Unified)
            .with_language("src/panes.rs")
            .finish();
        let commands = commands_for(&mut element, 500.0);
        let gutter = narrow_gutter(1);
        let numbers = number_runs(&commands, gutter);
        let drawn: Vec<&str> = numbers.iter().map(|(text, _, _)| text.as_str()).collect();
        assert_eq!(drawn, expected, "{label}: one number per body line");
        assert_one_number_column(&numbers, gutter, label);
    }
}

#[test]
fn unified_gutter_does_not_shift_when_the_comparison_changes_width() {
    let hunks = parse_unified_diff(&sample_text());
    let mut narrow: Box<dyn Element> = FileDiffView::new(hunks.clone())
        .with_layout(DiffLayout::Unified)
        .finish();
    let mut wide: Box<dyn Element> = FileDiffView::new(hunks)
        .with_layout(DiffLayout::Unified)
        .finish();
    let gutter = narrow_gutter(2);
    let narrow_numbers = number_runs(&commands_for(&mut narrow, 360.0), gutter);
    let wide_numbers = number_runs(&commands_for(&mut wide, 1000.0), gutter);
    assert_one_number_column(&narrow_numbers, gutter, "narrow");
    assert_one_number_column(&wide_numbers, gutter, "wide");
    let right = |runs: &[(String, f32, f32)]| runs[0].2;
    assert!(
        (right(&narrow_numbers) - right(&wide_numbers)).abs() < 0.01,
        "the gutter keeps its right edge when the card expands: {} vs {}",
        right(&narrow_numbers),
        right(&wide_numbers)
    );
}

#[test]
fn a_one_sided_split_collapses_to_one_full_width_column() {
    let app = AppContext::default();
    for (label, hunks, band) in [
        (
            "add-only",
            add_only_hunk(),
            app.theme.color(ColorToken::DiffInsertBg),
        ),
        (
            "del-only",
            del_only_hunk(),
            app.theme.color(ColorToken::DiffDeleteBg),
        ),
    ] {
        let view = FileDiffView::new(hunks)
            .with_layout(DiffLayout::Split)
            .with_language("src/panes.rs");
        assert!(view.is_one_sided(), "{label} is one-sided");
        let mut element: Box<dyn Element> = view.finish();
        let commands = commands_for(&mut element, 500.0);
        let width = element.size().expect("laid out").x;
        assert_eq!(width, 500.0);
        assert_eq!(
            empty_fill(&commands, &app),
            0,
            "{label} must not paint an empty half: {commands:?}"
        );
        let bands: Vec<f32> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == band => Some(rect.width()),
                _ => None,
            })
            .collect();
        assert!(
            bands.iter().any(|band_width| *band_width == width),
            "{label} paints its change band across the full width: {bands:?}"
        );
    }
}

#[test]
fn a_two_sided_split_keeps_its_two_half_columns() {
    let app = AppContext::default();
    let view = FileDiffView::new(two_sided_hunk())
        .with_layout(DiffLayout::Split)
        .with_language("src/panes.rs");
    assert!(!view.is_one_sided());
    assert_eq!(view.resolved_layout(), DiffLayout::Split);
    let mut element: Box<dyn Element> = view.finish();
    let commands = commands_for(&mut element, 500.0);
    let width = element.size().expect("laid out").x;
    let insert = app.theme.color(ColorToken::DiffInsertBg);
    let bands: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. } if *color == insert => Some(rect.width()),
            _ => None,
        })
        .collect();
    assert!(
        bands.iter().any(|band_width| *band_width < width * 0.5),
        "a two-sided add fills only its cell, not the row: {bands:?}"
    );
    assert!(
        empty_fill(&commands, &app) > 0,
        "a two-sided split still fills the empty half of a paired row"
    );
}

/// The runs of one highlighted line must start at the exact pen position the
/// rasterizer will have reached, not at the whole-pixel layout budget: the old
/// `advance_width` rounded every glyph up, so each style boundary after the
/// first drifted right by a fraction of a pixel per glyph and the preview read
/// `build_panes (state );` instead of `build_panes(state);`. Concatenating the
/// run texts cannot see that drift, so this asserts the geometry.
#[test]
fn adjacent_highlight_runs_start_at_the_exact_pen_advance() {
    use crate::platform::text_atlas::{advance_width, advance_width_exact, FontWeight};
    use crate::theme::FontFamily;

    let line = "    let panes = build_panes(state);";
    let mut element: Box<dyn Element> = FileDiffView::new(context_hunk(line))
        .with_language("src/panes.rs")
        .with_wrap(false)
        .with_line_numbers(false)
        .finish();
    let commands = commands_for(&mut element, 420.0);
    let mut runs: Vec<(f32, String)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if origin.y >= 30.0 => {
                Some((origin.x, text.clone()))
            }
            _ => None,
        })
        .collect();
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert!(
        runs.len() > 2,
        "the line is highlighted in several runs: {runs:?}"
    );

    let mut rounded_differed = false;
    for pair in runs.windows(2) {
        let (x, text) = &pair[0];
        let (next_x, next_text) = &pair[1];
        let exact = advance_width_exact(
            text,
            super::DiffSpec::DIFF_FONT_SIZE,
            FontWeight::Regular,
            FontFamily::Mono,
            false,
        );
        let rounded = advance_width(
            text,
            super::DiffSpec::DIFF_FONT_SIZE,
            FontWeight::Regular,
            FontFamily::Mono,
            false,
        );
        assert!(
            (next_x - (x + exact)).abs() < 0.01,
            "run {next_text:?} starts at the exact pen position after {text:?}: \
             expected {}, got {next_x}",
            x + exact
        );
        rounded_differed |= rounded > exact;
    }
    assert!(
        rounded_differed,
        "the fixture must contain a boundary where the rounded budget \
         overshoots, or this test cannot catch the corruption"
    );
}

/// A transcript tool diff is rebuilt every frame; its changed and context
/// lines must reuse the shared highlight memo instead of re-tokenising both
/// sides, while painting the exact same coloured runs.
#[test]
fn rebuilt_tool_diffs_reuse_the_shared_highlight_memo() {
    use crate::syntax::{clear_highlight_cache, highlight_cache_stats};

    let app = AppContext::default();
    clear_highlight_cache();
    let render = || {
        let mut element: Box<dyn Element> =
            Box::new(Diff::new(parse_unified_diff(&sample_text())).with_language("src/lib.rs"));
        let commands = render_element(&mut element, vec2f(600.0, 400.0), &app);
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, color, .. } => Some((text.clone(), *color)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let first_commands = render();
    let first = highlight_cache_stats();
    assert!(first.misses > 0, "the first diff parses its sides");

    let second_commands = render();
    let second = highlight_cache_stats();
    assert_eq!(
        second.misses, first.misses,
        "the rebuilt tool diff does not parse its sides again"
    );
    assert!(
        second.hits > first.hits,
        "the rebuilt tool diff reuses the cached highlight runs"
    );
    assert_eq!(
        first_commands, second_commands,
        "the cached colouring paints identical text and colours"
    );
}

/// `PreparedDiff` measures the gutter widths and one-sidedness once; a
/// per-frame `FileDiffView` handed the prepared diff reuses them without
/// walking every row again, and a one-sided split still collapses.
#[test]
fn prepared_diff_precomputes_gutters_and_one_sidedness_for_the_view() {
    use super::paint::{diff_scan_counts, reset_diff_scan_counts};
    use std::rc::Rc;

    let hunks = parse_unified_diff(&sample_text());
    reset_diff_scan_counts();
    let prepared = PreparedDiff::new(&hunks, "src/lib.rs");
    let after_prepare = diff_scan_counts();
    assert_eq!(
        after_prepare,
        (1, 1),
        "preparing measures gutters and one-sidedness once"
    );

    let shared = Rc::new(hunks.clone());
    let prepared_view = FileDiffView::from_prepared(Rc::clone(&shared), prepared.clone());
    assert_eq!(
        diff_scan_counts(),
        after_prepare,
        "from_prepared reuses the prepared gutters and one-sidedness"
    );
    assert_eq!(prepared_view.is_one_sided(), prepared.is_one_sided());

    let direct = FileDiffView::new(hunks.clone());
    reset_diff_scan_counts();
    let with_prepared = direct.with_prepared(prepared.clone());
    assert_eq!(
        diff_scan_counts(),
        (0, 0),
        "with_prepared walks no rows to re-measure them"
    );
    assert_eq!(with_prepared.is_one_sided(), prepared.is_one_sided());

    let one_sided_hunks = parse_unified_diff(
        "--- a/one.rs\n+++ b/one.rs\n@@ -0,0 +1,2 @@\n+fn one() {}\n+fn two() {}\n",
    );
    let one_prepared = PreparedDiff::new(&one_sided_hunks, "src/one.rs");
    assert!(one_prepared.is_one_sided());
    let view = FileDiffView::from_prepared(Rc::new(one_sided_hunks), one_prepared)
        .with_layout(DiffLayout::Split);
    assert!(view.is_one_sided());
    assert_eq!(
        view.resolved_layout(),
        DiffLayout::Unified,
        "a prepared one-sided split still collapses to one column"
    );
}
