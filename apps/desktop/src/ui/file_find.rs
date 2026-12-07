//! The Find bar over a side-panel file tab.
//!
//! The file's own topbar carries the magnifier; it opens this band directly
//! under the topbar and above the code. The band holds one rounded query pill
//! with its `Aa` / `ab` / `.*` toggles, the result label, the previous/next
//! buttons and the close X. Every match in the code is painted with the
//! selection colour, the current one a step stronger, and the source text is
//! searched by the same options the toggles show.

use std::collections::HashMap;

use goble_ui::color::ColorU;
use goble_ui::elements::{
    AppContext, Border, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element,
    Expanded, Fill, Flex, Icon, LayoutContext, MainAxisSize, PaintContext, Point,
    SizeConstraint, Text, TextInput, TopbarButton,
};
use goble_ui::geometry::{rectf, Vector2F};
use goble_ui::platform::text_atlas::{advance_width, FontWeight};
use goble_ui::theme::{ColorToken, FontFamily};

use super::file_view::LINE_BOX;
use super::{UiActions, UiSnapshot};
use crate::state::SIDE_FILE_PANE_ID;

/// The Find band's height: the 30 pt pill plus its compact 4 pt vertical pads.
pub const FIND_BAR_HEIGHT: f32 = 38.0;
/// The query pill's height and full-round radius.
pub const FIND_PILL_HEIGHT: f32 = 30.0;
pub const FIND_PILL_RADIUS: f32 = 15.0;
/// The query run's size.
pub const FIND_QUERY_SIZE: f32 = 13.0;

/// One match in the file's shown lines. `start`/`end` are character offsets in
/// the line (not bytes), which is what the match band needs to measure a cell
/// run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindMatch {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

impl FindMatch {
    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

/// The options a search runs with. Kept separate from the bar so the matcher is
/// testable without an element tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FindOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

/// Why a search could not run (an invalid regex).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindError(pub String);

impl std::fmt::Display for FindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid regex: {}", self.0)
    }
}

/// Search `lines` for `query` with the given options.
pub fn search_lines(
    lines: &[String],
    query: &str,
    options: FindOptions,
) -> Result<Vec<FindMatch>, FindError> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = if options.regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    let pattern = if options.whole_word {
        format!(r"\b(?:{pattern})\b")
    } else {
        pattern
    };
    let regex = regex::RegexBuilder::new(&pattern)
        .case_insensitive(!options.case_sensitive)
        .build()
        .map_err(|error| FindError(error.to_string()))?;
    let mut matches = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        for found in regex.find_iter(line) {
            if found.start() == found.end() {
                continue;
            }
            let start = line[..found.start()].chars().count();
            let end = line[..found.end()].chars().count();
            if start >= end {
                continue;
            }
            matches.push(FindMatch {
                line: line_index,
                start,
                end,
            });
        }
    }
    Ok(matches)
}

/// One frame's search result over the side file, with the current match
/// resolved and its matches indexed by line for the code painter.
pub(crate) struct FindView {
    pub matches: Vec<FindMatch>,
    pub error: Option<String>,
    active: Option<usize>,
    by_line: HashMap<usize, Vec<(usize, usize, bool)>>,
}

impl FindView {
    fn new(matches: Vec<FindMatch>, error: Option<String>, current: usize) -> Self {
        let active = if matches.is_empty() {
            None
        } else {
            Some(current % matches.len())
        };
        let mut by_line: HashMap<usize, Vec<(usize, usize, bool)>> = HashMap::new();
        for (index, found) in matches.iter().enumerate() {
            by_line.entry(found.line).or_default().push((
                found.start,
                found.end,
                active == Some(index),
            ));
        }
        Self {
            matches,
            error,
            active,
            by_line,
        }
    }

    /// The match bands on `line`, as `(start, end, is_current)` character ranges.
    pub fn line_matches(&self, line: usize) -> &[(usize, usize, bool)] {
        self.by_line.get(&line).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Whether the search found a current match.
    pub fn has_matches(&self) -> bool {
        self.active.is_some()
    }

    /// The result label: `No Results`, `1 of N`, or the regex error.
    pub fn label(&self) -> String {
        if let Some(error) = self.error.as_deref() {
            return format!("Invalid regex: {error}");
        }
        match self.active {
            Some(index) => format!("{} of {}", index + 1, self.matches.len()),
            None => "No Results".to_string(),
        }
    }

    fn is_error(&self) -> bool {
        self.error.is_some()
    }
}

/// Search the file the side panel shows, and tell the next/previous actions how
/// many matches there are.
pub(crate) fn evaluate(state: &UiSnapshot) -> FindView {
    let lines: &[String] = state
        .pane_files
        .get(&SIDE_FILE_PANE_ID)
        .and_then(|content| content.lines())
        .unwrap_or(&[]);
    let options = FindOptions {
        case_sensitive: state.file_find_case_sensitive,
        whole_word: state.file_find_whole_word,
        regex: state.file_find_regex,
    };
    let result = search_lines(lines, &state.file_find_query, options);
    let (matches, error) = match result {
        Ok(matches) => (matches, None),
        Err(error) => (Vec::new(), Some(error.to_string())),
    };
    *state.file_find_total.borrow_mut() = matches.len();
    FindView::new(matches, error, state.file_find_current)
}

/// Scroll the file viewer to the current match when a query or a navigation
/// step asked for it. The band still lays out at the top of the tab, so the
/// code's own viewport is what moves.
pub(crate) fn reveal_current(state: &UiSnapshot, view: &FindView) {
    if !*state.file_find_scroll_pending.borrow() {
        return;
    }
    let Some(found) = view.matches.get(
        view.active
            .unwrap_or(0)
            .min(view.matches.len().saturating_sub(1)),
    ) else {
        *state.file_find_scroll_pending.borrow_mut() = false;
        return;
    };
    let Some(scroll) = state.file_scroll.get(&SIDE_FILE_PANE_ID).cloned() else {
        *state.file_find_scroll_pending.borrow_mut() = false;
        return;
    };
    let viewport = scroll.borrow().viewport();
    if viewport <= 0.0 {
        // The first frame has not measured the viewer yet; retry on the next
        // one rather than scrolling against a zero content extent.
        return;
    }
    let line_top = found.line as f32 * LINE_BOX;
    let line_bottom = line_top + LINE_BOX;
    let offset = scroll.borrow().offset();
    let target = (line_top - (viewport - LINE_BOX) / 2.0).max(0.0);
    if line_top < offset || line_bottom > offset + viewport {
        scroll.borrow_mut().scroll_by(target - offset);
    }
    *state.file_find_scroll_pending.borrow_mut() = false;
}

/// Put the Find band above `content` (the file and its tree column).
pub(crate) fn with_find_bar(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    content: Box<dyn Element>,
    view: &FindView,
) -> Box<dyn Element> {
    Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(build_find_bar(app, state, actions, view))
        .with_child(Expanded::new(content).finish())
        .finish()
}

/// The full-width band: the pill, the result label, previous/next and close.
fn build_find_bar(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    view: &FindView,
) -> Box<dyn Element> {
    let bg = app.theme.color(ColorToken::Bg);
    let muted = app.theme.color(ColorToken::Muted);
    let text = app.theme.color(ColorToken::Text);
    let accent = goble_ui::elements::live_accent(app);
    let focus = app.theme.color(ColorToken::Focus);
    let border = app.theme.color(ColorToken::Border);

    let on_change = actions.on_file_find.clone();
    let on_focus = actions.on_file_find.clone();
    let on_submit = actions.on_file_find.clone();
    let on_caret = actions.on_file_find.clone();
    let input = TextInput::new()
        .with_value(state.file_find_query.clone())
        .with_placeholder("Find")
        .with_focused(state.file_find_focus)
        .with_full_width(true)
        .with_plain(true)
        .with_line_scroll(true)
        .with_caret(state.file_find_caret)
        .with_scroll(state.file_find_scroll)
        .with_font_size(FIND_QUERY_SIZE)
        .with_font_weight(FontWeight::Regular)
        .with_on_change(move |value| {
            (on_change.borrow_mut())(FileFindAction::Query(value));
        })
        .with_on_focus_change(move |focused| {
            (on_focus.borrow_mut())(FileFindAction::Focus(focused));
        })
        .with_on_submit(move || {
            (on_submit.borrow_mut())(FileFindAction::Next);
        })
        .with_on_caret_change(move |caret, scroll, _selected| {
            (on_caret.borrow_mut())(FileFindAction::Caret(caret, scroll));
        })
        .finish();

    let pill = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(2.0)
            .with_child(Expanded::new(input).finish())
            .with_child(toggle(actions, "Aa", state.file_find_case_sensitive, false, false, accent, muted))
            .with_child(toggle(actions, "ab", state.file_find_whole_word, false, true, accent, muted))
            .with_child(toggle(actions, ".*", state.file_find_regex, true, false, accent, muted))
            .finish(),
    )
    .with_padding(EdgeInsets::new(10.0, 0.0, 6.0, 0.0))
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_corner_radius(FIND_PILL_RADIUS)
    .with_border(
        Border::all(if state.file_find_focus { 1.5 } else { 1.0 })
            .with_border_color(if state.file_find_focus { focus } else { border }),
    )
    .finish();
    let pill = ConstrainedBox::new(pill).with_height(FIND_PILL_HEIGHT).finish();

    let label_colour = if view.is_error() {
        ColorToken::Error
    } else if view.has_matches() {
        ColorToken::Text
    } else {
        ColorToken::Muted
    };
    let label = Container::new(
        Text::new(view.label())
            .with_font_size(11.5)
            .with_theme_color(label_colour, app)
            .with_max_lines(1)
            .finish(),
    )
    .with_padding(EdgeInsets::new(8.0, 0.0, 4.0, 0.0))
    .finish();

    let previous = nav_button(
        "chevron-up",
        "Previous match",
        !view.has_matches(),
        actions,
        FileFindAction::Previous,
        text,
        muted,
    );
    let next = nav_button(
        "chevron-down",
        "Next match",
        !view.has_matches(),
        actions,
        FileFindAction::Next,
        text,
        muted,
    );
    let close = nav_button(
        "close",
        "Close find",
        false,
        actions,
        FileFindAction::Close,
        text,
        muted,
    );

    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(2.0)
        .with_child(Expanded::new(pill).finish())
        .with_child(label)
        .with_child(previous)
        .with_child(next)
        .with_child(close)
        .finish();
    Container::new(row)
        .with_padding(EdgeInsets::new(8.0, 4.0, 8.0, 4.0))
        .with_background(Fill::Solid(bg))
        .finish()
}

fn toggle(
    actions: &UiActions,
    label: &'static str,
    active: bool,
    mono: bool,
    underline: bool,
    accent: ColorU,
    muted: ColorU,
) -> Box<dyn Element> {
    let colour = if active { accent } else { muted };
    let mut run = Text::new(label)
        .with_font_size(if mono { 10.5 } else { 11.5 })
        .with_weight(if active {
            FontWeight::Medium
        } else {
            FontWeight::Regular
        })
        .with_color(colour);
    if mono {
        run = run.with_font_family(FontFamily::Mono);
    }
    let run: Box<dyn Element> = if underline {
        Container::new(run.finish())
            .with_border(Border::bottom(1.0).with_border_color(colour))
            .finish()
    } else {
        run.finish()
    };
    let on = actions.on_file_find.clone();
    let action = match label {
        "Aa" => FileFindAction::ToggleCase,
        "ab" => FileFindAction::ToggleWholeWord,
        _ => FileFindAction::ToggleRegex,
    };
    TopbarButton::new(run)
        .with_size(22.0)
        .with_corner_radius(5.0)
        .with_active(active)
        .with_on_click(move || (on.borrow_mut())(action.clone()))
        .finish()
}

#[allow(clippy::too_many_arguments)]
fn nav_button(
    icon: &'static str,
    tooltip: &'static str,
    disabled: bool,
    actions: &UiActions,
    action: FileFindAction,
    text: ColorU,
    muted: ColorU,
) -> Box<dyn Element> {
    let colour = if disabled { muted } else { text };
    let on = actions.on_file_find.clone();
    goble_ui::elements::Tooltip::new(
        TopbarButton::new(
            Icon::new(icon)
                .with_size(12.0)
                .with_color(colour)
                .finish(),
        )
        .with_size(24.0)
        .with_corner_radius(11.0)
        .with_on_click(move || (on.borrow_mut())(action.clone()))
        .finish(),
        tooltip,
    )
    .with_position(goble_ui::elements::TooltipPosition::Below)
    .finish()
}

/// One line's match bands painted under the code text. The text itself is the
/// ordinary highlighted `Code`/`Text` row, so syntax colours are untouched.
pub(crate) fn highlight_line(
    app: &AppContext,
    line: &str,
    inner: Box<dyn Element>,
    matches: &[(usize, usize, bool)],
) -> Box<dyn Element> {
    let selection = app.theme.color(ColorToken::Selection);
    let accent = goble_ui::elements::live_accent(app);
    let active = accent.mix(&app.theme.color(ColorToken::Bg), 0.80);
    Box::new(MatchBands {
        inner,
        line: line.to_string(),
        matches: matches.to_vec(),
        selection,
        active,
        size: None,
        origin: None,
    })
}

struct MatchBands {
    inner: Box<dyn Element>,
    line: String,
    matches: Vec<(usize, usize, bool)>,
    selection: ColorU,
    active: ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for MatchBands {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or_default();
        if let Some(renderer) = ctx.renderer.as_mut() {
            if renderer.visible(rectf(origin.x, origin.y, size.x, size.y)) {
                let chars: Vec<char> = self.line.chars().collect();
                for &(start, end, current) in &self.matches {
                    let start = start.min(chars.len());
                    let end = end.min(chars.len());
                    if start >= end {
                        continue;
                    }
                    let prefix: String = chars[..start].iter().collect();
                    let run: String = chars[start..end].iter().collect();
                    let x = origin.x
                        + advance_width(
                            &prefix,
                            super::file_view::LINE_FONT_SIZE,
                            FontWeight::Regular,
                            FontFamily::Mono,
                            false,
                        );
                    let width = advance_width(
                        &run,
                        super::file_view::LINE_FONT_SIZE,
                        FontWeight::Regular,
                        FontFamily::Mono,
                        false,
                    );
                    let band = rectf(x, origin.y + 1.0, width, (size.y - 2.0).max(1.0));
                    renderer.fill_rounded_rect(
                        band,
                        if current { self.active } else { self.selection },
                        2.0,
                    );
                }
            }
        }
        self.inner.paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// One dispatch for the file Find bar. The state machine owns the query,
/// options, current match and the pending scroll, so every rebuild sees them.
#[derive(Debug, Clone, PartialEq)]
pub enum FileFindAction {
    Toggle,
    Close,
    Query(String),
    Focus(bool),
    Caret(usize, f32),
    ToggleCase,
    ToggleWholeWord,
    ToggleRegex,
    Next,
    Previous,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    fn options() -> FindOptions {
        FindOptions::default()
    }

    #[test]
    fn a_literal_search_finds_every_occurrence_in_every_line() {
        let found = search_lines(
            &lines(&["value + value", "let Value = 1;", "nothing"]),
            "value",
            options(),
        )
        .expect("valid search");
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(
            found,
            vec![
                FindMatch { line: 0, start: 0, end: 5 },
                FindMatch { line: 0, start: 8, end: 13 },
                FindMatch { line: 1, start: 4, end: 9 },
            ]
        );
    }

    #[test]
    fn case_whole_word_and_regex_toggles_change_the_result() {
        let lines = lines(&["value", "Value", "valued", "value_2"]);
        assert_eq!(
            search_lines(&lines, "value", options()).unwrap().len(),
            4,
            "the default is case-insensitive and not whole-word"
        );
        assert_eq!(
            search_lines(
                &lines,
                "value",
                FindOptions { case_sensitive: true, ..options() }
            )
            .unwrap()
            .len(),
            3,
            "Aa makes the search case-sensitive"
        );
        assert_eq!(
            search_lines(&lines, "value", FindOptions { whole_word: true, ..options() })
                .unwrap()
                .len(),
            2,
            "ab only matches the whole word"
        );
        assert_eq!(
            search_lines(&lines, "val.*", FindOptions { regex: true, ..options() })
                .unwrap()
                .len(),
            4,
            ".* turns the query into a regex"
        );
    }

    #[test]
    fn an_invalid_regex_is_reported_rather_than_matching_nothing() {
        let error = search_lines(&lines(&["alpha"]), "(", FindOptions { regex: true, ..options() })
            .expect_err("an unclosed group is invalid");
        assert!(error.to_string().contains("invalid regex"), "{error}");
    }

    #[test]
    fn the_view_labels_the_current_match_and_no_results() {
        let found = vec![
            FindMatch { line: 0, start: 0, end: 1 },
            FindMatch { line: 1, start: 0, end: 1 },
            FindMatch { line: 2, start: 0, end: 1 },
        ];
        let view = FindView::new(found, None, 5);
        assert_eq!(view.label(), "3 of 3", "the current index wraps");
        assert!(view.line_matches(2)[0].2, "the current line's band is active");
        assert!(!view.line_matches(0)[0].2, "another line's band is not");

        let none = FindView::new(Vec::new(), None, 0);
        assert_eq!(none.label(), "No Results");
        assert!(!none.has_matches());
    }
}
