use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::model::{
    build_rows, build_split_rows, gap_text, header_text, DiffLine, DiffLineKind, DiffRow,
    DiffStats, Hunk, SplitDiffRow,
};
use super::spec::DiffSpec;
use crate::color::ColorU;
use crate::elements::{
    AppContext, Element, LayoutContext, PaintContext, Point, ScrollState, SizeConstraint, TextSpan,
};
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::platform::text_atlas::{advance_width_exact, measure_text_family, FontWeight};
use crate::syntax::{HighlightedLine, HighlightedSpans};
use crate::theme::{ColorToken, FontFamily};

const FONT_SIZE: f32 = 12.0;

/// DSH's file-diff line box: 22px at the mono 12px size.
const LINE_HEIGHT: f32 = 22.0 / FONT_SIZE;

const PAD_RIGHT: f32 = 16.0;

/// The measured gutter: the digits' advance plus the small pads either side.
/// One width for every row keeps the code column still.
#[derive(Clone, Copy, Debug, Default)]
struct Metrics {
    number_x: f32,
    number_w: f32,
    text_x: f32,
    header_x: f32,
    row_h: f32,
}

/// The narrow gutter the comparison measures from its widest line number.
/// Stored per layout so the digits stay right-aligned and the code column is
/// the same on every row.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GutterWidths {
    pub(crate) unified: f32,
    pub(crate) split_old: f32,
    pub(crate) split_new: f32,
}

/// The rows and syntax runs of a parsed diff, prepared once and shared by every
/// frame that draws it.
///
/// The element tree is rebuilt every frame, so re-deriving the rows and
/// re-highlighting every changed line there would make a large review panel
/// cost tens of milliseconds per frame. A host that keeps a parsed diff across
/// frames prepares one of these when it reads the diff and hands it to
/// [`Diff::with_prepared`].
#[derive(Clone, Default)]
pub struct PreparedDiff {
    rows: Rc<Vec<DiffRow>>,
    split_rows: Rc<Vec<SplitDiffRow>>,
    /// The widest row's text and the digits its gutter needs, measured once
    /// when the rows are built. A card inside a sideways scroll region reads
    /// these every frame; walking every line of every visible file to measure
    /// them again is what made a large review cost the frame.
    text_width: f32,
    gutter_digits: u32,
    /// The comparison's gutter widths and one-sidedness, measured once when
    /// the rows are built. A per-frame host that hands the prepared diff to
    /// [`super::FileDiffView`] reuses them instead of walking every row again.
    gutters: GutterWidths,
    one_sided: bool,
    /// `None` until a host asks for the colour, so a working-tree read can
    /// prepare every diff's rows while only the cards in view pay for syntax.
    /// A review of many hundred changed files would otherwise highlight every
    /// diff on the frame it reads them, freezing the window.
    highlights: Rc<RefCell<Option<Rc<DiffHighlightSets>>>>,
}

/// Which file version a side-by-side cell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSide {
    Old,
    New,
}

/// The coloured runs a prepared diff carries: row-aligned for the unified view,
/// and keyed by file line number for either side of the split view.
#[derive(Clone, Default)]
pub(crate) struct DiffHighlightSets {
    pub(crate) unified: Rc<Vec<Option<HighlightedLine>>>,
    pub(crate) old: Rc<HashMap<u32, HighlightedLine>>,
    pub(crate) new: Rc<HashMap<u32, HighlightedLine>>,
}

/// The rows past which a diff stays in its flat change colours. A diff this
/// tall is opened by hand, and colouring both sides of it in one frame costs
/// more than the read that produced it.
const MAX_HIGHLIGHT_ROWS: usize = 900;

/// One side of a diff as a worker takes it: the lines to colour, joined as one
/// text so the parser keeps its state across them, and the row of this diff
/// each line belongs to.
#[derive(Clone, Debug)]
pub struct DiffHighlightSide {
    pub text: String,
    pub rows: Vec<usize>,
}

/// A diff's colouring work in a form a worker thread can take. A host asks for
/// it with [`PreparedDiff::highlight_job`] and hands the answers back with
/// [`PreparedDiff::install_highlights`], so a large card never colours itself
/// inside a frame.
#[derive(Clone, Debug)]
pub struct DiffHighlightJob {
    pub sides: Vec<DiffHighlightSide>,
}

impl std::fmt::Debug for PreparedDiff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The text spans carry no `Debug`; the counts are what a log needs to
        // tell one prepared diff from another.
        f.debug_struct("PreparedDiff")
            .field("rows", &self.rows.len())
            .field(
                "highlights",
                &self
                    .highlights
                    .borrow()
                    .as_ref()
                    .map(|sets| sets.unified.len()),
            )
            .finish()
    }
}

impl PreparedDiff {
    /// Prepare `hunks` for drawing, highlighting the changed lines as
    /// `language` (a path, extension or language token; an unknown one leaves
    /// the flat change colour).
    pub fn new(hunks: &[Hunk], language: &str) -> Self {
        let prepared = Self::rows_only(hunks);
        prepared.ensure_highlighted(language);
        prepared
    }

    /// Prepare the rows only. The host asks for the colour with
    /// [`Self::ensure_highlighted`] when the diff is actually in view, so a
    /// read of a large working tree does not highlight every changed file.
    pub fn rows_only(hunks: &[Hunk]) -> Self {
        let rows = build_rows(hunks);
        let split_rows = build_split_rows(hunks);
        let text_width = rows_text_width(&rows);
        let gutter_digits = gutter_digits(hunks);
        let gutters = measure_gutters(&rows, &split_rows);
        let one_sided = rows_are_one_sided(&rows);
        Self {
            rows: Rc::new(rows),
            split_rows: Rc::new(split_rows),
            text_width,
            gutter_digits,
            gutters,
            one_sided,
            highlights: Rc::new(RefCell::new(None)),
        }
    }

    /// The work a worker has to do to colour this diff, or `None` when it is
    /// already coloured or too tall to colour. The sides are built here, on
    /// the frame, because they are cheap joins of rows already in memory; the
    /// parser, which is the expensive part, runs on the worker.
    pub fn highlight_job(&self) -> Option<DiffHighlightJob> {
        if self.highlights.borrow().is_some() || self.rows.len() > MAX_HIGHLIGHT_ROWS {
            return None;
        }
        Some(DiffHighlightJob {
            sides: diff_sides(&self.rows),
        })
    }

    /// Install the worker's answers, one per side of `job`, aligned with this
    /// diff's rows. A second install is ignored: the first answer wins, the
    /// same way [`Self::ensure_highlighted`] colours once.
    pub fn install_highlights(&self, job: &DiffHighlightJob, answers: &[Option<HighlightedSpans>]) {
        let mut slot = self.highlights.borrow_mut();
        if slot.is_some() {
            return;
        }
        let lines: Vec<Option<Rc<Vec<HighlightedLine>>>> = answers
            .iter()
            .map(|answer| {
                answer
                    .as_ref()
                    .map(|spans| Rc::new(crate::syntax::spans_to_lines(spans)))
            })
            .collect();
        let assembled = assemble_highlights(&self.rows, &job.sides, &lines);
        *slot = Some(Rc::new(assembled));
    }

    /// Colour this diff once, as `language`, and share the result with every
    /// later frame. A diff past [`MAX_HIGHLIGHT_ROWS`] keeps the flat change
    /// colours; the attempt is still recorded, so no frame asks twice.
    pub fn ensure_highlighted(&self, language: &str) {
        let mut slot = self.highlights.borrow_mut();
        if slot.is_some() {
            return;
        }
        let runs = if self.rows.len() <= MAX_HIGHLIGHT_ROWS {
            highlight_changed_rows(&self.rows, language)
        } else {
            DiffHighlightSets::default()
        };
        *slot = Some(Rc::new(runs));
    }

    /// The syntax runs, or an empty set when nobody has asked for them yet.
    fn highlight_sets(&self) -> Rc<DiffHighlightSets> {
        self.highlights
            .borrow()
            .clone()
            .unwrap_or_else(|| Rc::new(DiffHighlightSets::default()))
    }

    /// The unified view's row-aligned syntax runs, or an empty set when nobody
    /// has asked for the colour yet.
    pub fn highlight_runs(&self) -> Rc<Vec<Option<HighlightedLine>>> {
        Rc::clone(&self.highlight_sets().unified)
    }

    /// The side-by-side view's rows, prepared with the same pass as the
    /// unified rows.
    pub fn split_rows(&self) -> Rc<Vec<SplitDiffRow>> {
        Rc::clone(&self.split_rows)
    }

    /// One side of the side-by-side view's syntax runs, keyed by file line.
    pub(crate) fn side_highlights(&self, side: DiffSide) -> Rc<HashMap<u32, HighlightedLine>> {
        let sets = self.highlight_sets();
        match side {
            DiffSide::Old => Rc::clone(&sets.old),
            DiffSide::New => Rc::clone(&sets.new),
        }
    }

    /// The file lines the split view colours, for a host that wants to draw the
    /// comparison itself.
    pub fn highlighted_lines(
        &self,
    ) -> (
        Rc<HashMap<u32, HighlightedLine>>,
        Rc<HashMap<u32, HighlightedLine>>,
    ) {
        (
            self.side_highlights(DiffSide::Old),
            self.side_highlights(DiffSide::New),
        )
    }

    /// The unified rows the prepared diff draws, gap separators included, kept
    /// in the shared handle so a per-frame host does not copy them.
    pub fn rows_shared(&self) -> Rc<Vec<DiffRow>> {
        Rc::clone(&self.rows)
    }

    /// The unified rows the prepared diff draws, gap separators included.
    pub fn display_rows(&self) -> Vec<DiffRow> {
        (*self.rows).clone()
    }

    /// How many rows the prepared diff draws. A host that stacks several diffs
    /// in one scroll region reads this to know where the next one starts.
    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    /// The width of the widest row, measured when the rows were built.
    pub fn text_width(&self) -> f32 {
        self.text_width
    }

    /// The digits the widest line number needs, measured when the rows were
    /// built.
    pub fn gutter_digits(&self) -> u32 {
        self.gutter_digits
    }

    /// The gutter widths measured once with the rows, reused by the view.
    pub(crate) fn gutters(&self) -> GutterWidths {
        self.gutters
    }

    /// Whether the diff carries additions or deletions only, measured once
    /// with the rows; a requested split collapses to one column for it.
    pub(crate) fn is_one_sided(&self) -> bool {
        self.one_sided
    }
}

/// The one number a unified row shows in the shared gutter.
///
/// Context and added lines are numbered by the new file; a removed line has no
/// new-file number, so it keeps its old-file number in the same column instead
/// of opening a second one. The column is therefore always populated, and its
/// width and right edge do not depend on the change kind.
pub(crate) fn unified_line_number(row: &DiffLine) -> Option<u32> {
    match row.kind {
        DiffLineKind::Context | DiffLineKind::Added => row.new_line,
        DiffLineKind::Removed => row.old_line,
    }
}

/// The gutter width for a digit count: the measured digits plus the small
/// left/right pads. `font` width is the same on every row, so a one-digit and a
/// three-digit number share the column's right edge.
fn number_gutter(digits: u32) -> f32 {
    let digits = digits.max(1);
    line_width(&"0".repeat(digits as usize))
        + DiffSpec::DIFF_GUTTER_PAD_LEFT
        + DiffSpec::DIFF_GUTTER_PAD_RIGHT
}

#[cfg(test)]
thread_local! {
    /// Per-thread so tests running in parallel do not see one another's row
    /// walks when asserting the prepared diff did not re-scan.
    static DIFF_SCAN_COUNTS: std::cell::Cell<(usize, usize)> = std::cell::Cell::new((0, 0));
}

#[cfg(test)]
pub(crate) fn diff_scan_counts() -> (usize, usize) {
    DIFF_SCAN_COUNTS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) fn reset_diff_scan_counts() {
    DIFF_SCAN_COUNTS.with(|counts| counts.set((0, 0)));
}

pub(crate) fn measure_gutters(rows: &[DiffRow], split_rows: &[SplitDiffRow]) -> GutterWidths {
    #[cfg(test)]
    DIFF_SCAN_COUNTS.with(|counts| {
        let (gutters, one_sided) = counts.get();
        counts.set((gutters + 1, one_sided));
    });
    let mut unified = 1;
    for row in rows {
        if let DiffRow::Line(line) = row {
            if let Some(number) = unified_line_number(line) {
                unified = unified.max(digit_count(number));
            }
        }
    }
    let mut split_old = 1;
    let mut split_new = 1;
    for row in split_rows {
        if let SplitDiffRow::Row(row) = row {
            if let Some(number) = row.left.as_ref().and_then(|line| line.old_line) {
                split_old = split_old.max(digit_count(number));
            }
            if let Some(number) = row.right.as_ref().and_then(|line| line.new_line) {
                split_new = split_new.max(digit_count(number));
            }
        }
    }
    GutterWidths {
        unified: number_gutter(unified),
        split_old: number_gutter(split_old),
        split_new: number_gutter(split_new),
    }
}

/// Whether `rows` carry only additions or only deletions (or neither). A
/// comparison with both kinds keeps the side-by-side layout; a comparison with
/// one kind is drawn as a single full-width column.
pub(crate) fn rows_are_one_sided(rows: &[DiffRow]) -> bool {
    #[cfg(test)]
    DIFF_SCAN_COUNTS.with(|counts| {
        let (gutters, one_sided) = counts.get();
        counts.set((gutters, one_sided + 1));
    });
    let mut added = false;
    let mut removed = false;
    for row in rows {
        if let DiffRow::Line(line) = row {
            match line.kind {
                DiffLineKind::Added => added = true,
                DiffLineKind::Removed => removed = true,
                DiffLineKind::Context => {}
            }
        }
        if added && removed {
            return false;
        }
    }
    added != removed
}

/// The width of the widest drawn row, headers and gap notes included.
fn rows_text_width(rows: &[DiffRow]) -> f32 {
    rows.iter()
        .map(|row| match row {
            DiffRow::Line(line) => line_width(&line.text),
            DiffRow::HunkHeader { .. } => line_width(&header_text(row)),
            DiffRow::Gap { skipped } => line_width(&gap_text(*skipped)),
        })
        .fold(0.0_f32, f32::max)
}

/// The digits the line-number gutter needs for this diff. Measure the numbers
/// the rows actually draw, not `start + count`: a hunk ending at line 99 must
/// not open a three-digit gutter just because its exclusive end is 100.
fn gutter_digits(hunks: &[Hunk]) -> u32 {
    let mut max_digits = 1;
    for hunk in hunks.iter() {
        let mut drew_a_number = false;
        for line in &hunk.lines {
            if let Some(number) = line.old_line {
                drew_a_number = true;
                max_digits = max_digits.max(digit_count(number));
            }
            if let Some(number) = line.new_line {
                drew_a_number = true;
                max_digits = max_digits.max(digit_count(number));
            }
        }
        if !drew_a_number {
            max_digits = max_digits.max(digit_count(hunk.old_start));
            max_digits = max_digits.max(digit_count(hunk.new_start));
        }
    }
    max_digits
}

/// Unified-diff rows drawn inline: a narrow, digit-measured line-number gutter
/// and a full-width insert/delete background band from the theme's diff tokens,
/// with a separator row for the context skipped between hunks. Added and
/// removed rows carry no `+`/`-` sign: the band and the gutter number say which
/// they are, and the code starts immediately after the gutter.
///
/// The changed lines are code: when a language is supplied ([`Diff::with_language`])
/// each one is run through the shared highlighter, so the code is coloured
/// inside the band; an unknown language leaves it in the flat change colour.
///
/// It is deliberately not a card: there is no border, no fill behind the whole
/// element and no rounded corner. The element is constructed from parsed
/// [`Hunk`]s (see [`parse_unified_diff`](super::model::parse_unified_diff)), never from a raw diff string.
pub struct Diff {
    hunks: Rc<Vec<Hunk>>,
    show_line_numbers: bool,
    /// Whether the element takes the whole width it is given instead of only
    /// the width its longest row needs. A diff inside a scrollable panel asks
    /// for this so the change bands run to the panel's edge, the way the
    /// reference draws them.
    fill_width: bool,
    rows: Rc<Vec<DiffRow>>,
    /// The measurements [`PreparedDiff`] took when it built the rows, reused
    /// instead of walking every row again on each layout.
    prepared_text_width: Option<f32>,
    prepared_gutter_digits: Option<u32>,
    /// Highlighted runs per row, aligned with [`Diff::rows`]. `None` on a row
    /// means it is drawn in its flat colour (context, header, gap, or a changed
    /// line whose language did not resolve).
    highlights: Rc<Vec<Option<HighlightedLine>>>,
    /// The scroll region this diff is drawn inside, when there is one. Its
    /// last painted viewport lets [`Diff::paint`] skip the rows that are
    /// clipped away instead of emitting a command for every line of a file the
    /// user has scrolled past.
    viewport: Option<Rc<RefCell<ScrollState>>>,
    metrics: Metrics,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Diff {
    pub fn new(hunks: Vec<Hunk>) -> Self {
        Self::new_shared(Rc::new(hunks))
    }

    /// The same, over hunks a host already shares (a cached review panel).
    pub fn new_shared(hunks: Rc<Vec<Hunk>>) -> Self {
        let rows = Rc::new(build_rows(&hunks));
        Self {
            hunks,
            show_line_numbers: true,
            fill_width: false,
            rows,
            prepared_text_width: None,
            prepared_gutter_digits: None,
            highlights: Rc::new(Vec::new()),
            viewport: None,
            metrics: Metrics::default(),
            size: None,
            origin: None,
        }
    }

    /// A diff whose rows and syntax runs were prepared once, at read time. This
    /// is the constructor a per-frame host wants: it derives nothing here.
    pub fn from_prepared(hunks: Rc<Vec<Hunk>>, prepared: PreparedDiff) -> Self {
        let highlights = prepared.highlight_runs();
        Self {
            hunks,
            show_line_numbers: true,
            fill_width: false,
            rows: prepared.rows,
            prepared_text_width: Some(prepared.text_width),
            prepared_gutter_digits: Some(prepared.gutter_digits),
            highlights,
            viewport: None,
            metrics: Metrics::default(),
            size: None,
            origin: None,
        }
    }

    /// Use rows and syntax runs that were prepared once, instead of deriving
    /// them here on every frame.
    pub fn with_prepared(mut self, prepared: PreparedDiff) -> Self {
        let highlights = prepared.highlight_runs();
        self.rows = prepared.rows;
        self.prepared_text_width = Some(prepared.text_width);
        self.prepared_gutter_digits = Some(prepared.gutter_digits);
        self.highlights = highlights;
        self
    }

    /// Highlight the changed lines as `language`.
    ///
    /// `language` may be the edited file's path, its extension or a language
    /// token; an empty or unknown value degrades to the flat change colour
    /// rather than drawing nothing.
    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        let language = language.into();
        self.highlights = highlight_changed_rows(&self.rows, &language).unified;
        self
    }

    /// Skip rows outside the viewport of the scroll region `state` belongs to.
    /// The region clips the element anyway; this keeps a long diff from
    /// building a draw command for every line scrolled out of sight.
    pub fn with_viewport(mut self, state: Rc<RefCell<ScrollState>>) -> Self {
        self.viewport = Some(state);
        self
    }

    /// Hide the line-number gutter, leaving only the code and its change band.
    pub fn with_line_numbers(mut self, show: bool) -> Self {
        self.show_line_numbers = show;
        self
    }

    /// Take the whole width the layout offers. The change bands and the
    /// insert/delete rail then span the panel instead of stopping at the
    /// longest line.
    pub fn with_fill_width(mut self, fill: bool) -> Self {
        self.fill_width = fill;
        self
    }

    pub fn hunks(&self) -> &[Hunk] {
        self.hunks.as_slice()
    }

    pub fn stats(&self) -> DiffStats {
        let mut stats = DiffStats::default();
        for hunk in self.hunks.iter() {
            stats.added += hunk.added();
            stats.removed += hunk.removed();
        }
        stats
    }

    /// The rows the element will draw, derived from the parsed hunks.
    pub fn display_rows(&self) -> Vec<DiffRow> {
        (*self.rows).clone()
    }

    fn text_color(kind: DiffLineKind, app: &AppContext) -> ColorU {
        match kind {
            DiffLineKind::Context => app.theme.color(ColorToken::Text),
            DiffLineKind::Added => app.theme.color(ColorToken::Success),
            DiffLineKind::Removed => app.theme.color(ColorToken::Error),
        }
    }

    /// The full-width band behind a changed row: the theme's insert/delete
    /// background. Context rows are never banded, so they fall back to the
    /// surface.
    fn change_bg(kind: DiffLineKind, app: &AppContext) -> ColorU {
        match kind {
            DiffLineKind::Added => app.theme.color(ColorToken::DiffInsertBg),
            DiffLineKind::Removed => app.theme.color(ColorToken::DiffDeleteBg),
            DiffLineKind::Context => app.theme.color(ColorToken::Surface),
        }
    }
}

/// Highlight every code line of `rows` as `language`, aligned with those rows:
/// a context line is code too, and colouring only the changed half of a hunk
/// makes the review read as two kinds of text. A row that is not a body line,
/// or whose language did not resolve, is `None` — the painter reads that as the
/// flat line colour, the change's own for an added or removed line.
pub(crate) fn highlight_changed_rows(rows: &[DiffRow], language: &str) -> DiffHighlightSets {
    let sides = diff_sides(rows);
    // Each side is joined as one text so the parser's state carries across
    // lines. The shared memo keys on that exact text and language, so a tool
    // diff rebuilt on every frame reuses its colouring instead of re-parsing.
    let answers: Vec<Option<Rc<Vec<HighlightedLine>>>> = sides
        .iter()
        .map(|side| crate::syntax::highlight_shared(&side.text, language))
        .collect();
    assemble_highlights(rows, &sides, &answers)
}

/// The two sides of a diff as the texts a highlighter colours. A hunk carries
/// two versions of the file: the old side is its context and removed lines, the
/// new side its context and added ones. Highlighting each side as one text
/// keeps the parser's state across lines, so a block comment or a multi-line
/// string stays one colour instead of restarting at every row.
fn diff_sides(rows: &[DiffRow]) -> Vec<DiffHighlightSide> {
    let mut sides = Vec::new();
    for new_side in [true, false] {
        let rows_of_side: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| match row {
                DiffRow::Line(line) => match line.kind {
                    DiffLineKind::Context => Some(index),
                    DiffLineKind::Added => new_side.then_some(index),
                    DiffLineKind::Removed => (!new_side).then_some(index),
                },
                _ => None,
            })
            .collect();
        if rows_of_side.is_empty() {
            continue;
        }
        let text = rows_of_side
            .iter()
            .filter_map(|&index| match &rows[index] {
                DiffRow::Line(line) => Some(line.text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        sides.push(DiffHighlightSide {
            text,
            rows: rows_of_side,
        });
    }
    sides
}

/// Put each side's coloured lines on the rows they came from. Context lines are
/// on both sides, and the first side that coloured them wins.
fn assemble_highlights(
    rows: &[DiffRow],
    sides: &[DiffHighlightSide],
    answers: &[Option<Rc<Vec<HighlightedLine>>>],
) -> DiffHighlightSets {
    let mut unified: Vec<Option<HighlightedLine>> = vec![None; rows.len()];
    let mut old = HashMap::new();
    let mut new = HashMap::new();
    for (side, answer) in sides.iter().zip(answers) {
        let Some(lines) = answer else {
            continue;
        };
        for (line_index, &row_index) in side.rows.iter().enumerate() {
            let Some(runs) = lines.get(line_index).filter(|runs| !runs.is_empty()) else {
                continue;
            };
            if unified[row_index].is_none() {
                unified[row_index] = Some(runs.clone());
            }
            let Some(DiffRow::Line(line)) = rows.get(row_index) else {
                continue;
            };
            match line.kind {
                DiffLineKind::Added => {
                    if let Some(number) = line.new_line {
                        new.entry(number).or_insert_with(|| runs.clone());
                    }
                }
                DiffLineKind::Removed => {
                    if let Some(number) = line.old_line {
                        old.entry(number).or_insert_with(|| runs.clone());
                    }
                }
                DiffLineKind::Context => {
                    if let Some(number) = line.old_line {
                        old.entry(number).or_insert_with(|| runs.clone());
                    }
                    if let Some(number) = line.new_line {
                        new.entry(number).or_insert_with(|| runs.clone());
                    }
                }
            }
        }
    }
    DiffHighlightSets {
        unified: Rc::new(unified),
        old: Rc::new(old),
        new: Rc::new(new),
    }
}

/// Draw one changed line's body: its highlighted runs when the language
/// resolved, otherwise the whole line in the change's flat colour. Either way
/// the line is mono and unwrapped, so the layout the gutter and rail were
/// measured against is unchanged.
fn draw_line_text(
    renderer: &mut crate::render::Renderer,
    x: f32,
    y: f32,
    text: &str,
    runs: Option<&[TextSpan]>,
    fallback: ColorU,
) {
    match runs {
        Some(runs) if !runs.is_empty() => {
            let mut x = x;
            for run in runs {
                // The exact pen advance, not the ink extent and not the
                // whole-pixel layout budget: a run that ends in a space paints
                // no ink for it, but the next token still starts after the
                // space, and the renderer places glyphs at fontdue's fractional
                // `glyph.x`. Budgeting the rounded-up advance would push every
                // run after a style boundary right by up to a pixel per glyph,
                // which reads as an inserted space (`build_panes (state );`).
                let width = advance_width_exact(
                    &run.text,
                    FONT_SIZE,
                    run.weight,
                    FontFamily::Mono,
                    run.italic,
                );
                renderer.draw_text_with_font(
                    vec2f(x, y),
                    run.text.clone(),
                    FONT_SIZE,
                    run.color,
                    f32::INFINITY,
                    LINE_HEIGHT,
                    run.weight,
                    FontFamily::Mono,
                    run.italic,
                );
                x += width;
            }
        }
        _ => renderer.draw_text_with_font(
            vec2f(x, y),
            text.to_string(),
            FONT_SIZE,
            fallback,
            f32::INFINITY,
            LINE_HEIGHT,
            FontWeight::Regular,
            FontFamily::Mono,
            false,
        ),
    }
}

impl Default for Diff {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Element for Diff {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let rows = Rc::clone(&self.rows);
        if rows.is_empty() {
            self.size = Some(Vector2F::zero());
            return Vector2F::zero();
        }

        // A prepared diff carries the digit count its gutter needs, so the
        // layout does not walk every hunk of every visible file each frame.
        let max_digits = self
            .prepared_gutter_digits
            .unwrap_or_else(|| gutter_digits(&self.hunks));

        let mut metrics = Metrics {
            row_h: FONT_SIZE * LINE_HEIGHT,
            header_x: PAD_RIGHT,
            ..Metrics::default()
        };
        let mut x = 0.0;
        if self.show_line_numbers {
            // One narrow gutter, right-aligned: the measured digits plus the
            // small pad each side. Context and added lines take their
            // new-file number; a removed line keeps its old-file number in
            // the same column. No sign column follows it.
            let number_w = line_width(&"0".repeat(max_digits as usize))
                + DiffSpec::DIFF_GUTTER_PAD_LEFT
                + DiffSpec::DIFF_GUTTER_PAD_RIGHT;
            metrics.number_x = x;
            metrics.number_w = number_w;
            x += number_w;
        }
        metrics.text_x = x;

        // A panel-width diff does not need its longest row: the width comes
        // from the constraint. Inside a sideways scroll region the width is
        // unbounded instead, so the card is as wide as its longest line, and
        // that is what the swipe travels over. A prepared diff measured that
        // row once when it built its rows.
        let max_text_w = if self.fill_width && constraint.max.x.is_finite() {
            0.0
        } else {
            self.prepared_text_width
                .unwrap_or_else(|| rows_text_width(&rows))
        };

        let content_w = metrics.text_x + max_text_w + PAD_RIGHT;
        let width = if self.fill_width && constraint.max.x.is_finite() {
            constraint.max.x.max(constraint.min.x)
        } else {
            content_w.max(constraint.min.x).min(constraint.max.x)
        };
        let height = rows.len() as f32 * metrics.row_h;
        let size = vec2f(width, height.max(constraint.min.y));

        self.metrics = metrics;
        self.rows = rows;
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };

        let metrics = self.metrics;
        let muted = app.theme.color(ColorToken::Muted);

        // Only the rows the scroll region can show are drawn. Everything else
        // would be clipped away after paying for its command.
        let window = self
            .viewport
            .as_ref()
            .and_then(|state| state.borrow().painted_viewport());
        let (first, last) = match window {
            Some(window) => {
                let top = (window.min_y() - origin.y) / metrics.row_h;
                let bottom = (window.max_y() - origin.y) / metrics.row_h;
                let first = top.floor().max(0.0) as usize;
                let last = (bottom.ceil().max(0.0) as usize + 1).min(self.rows.len());
                (first.min(last), last)
            }
            None => (0, self.rows.len()),
        };

        for index in first..last {
            let row = &self.rows[index];
            let y = origin.y + index as f32 * metrics.row_h;
            match row {
                DiffRow::Line(line) => {
                    let color = Self::text_color(line.kind, app);
                    if line.kind != DiffLineKind::Context {
                        renderer.fill_rect(
                            rectf(origin.x, y, size.x, metrics.row_h),
                            Self::change_bg(line.kind, app),
                        );
                        // DSH's gutter band under the numbers, in the
                        // change's own fill. The band is the only change
                        // signal apart from the muted number itself.
                        let gutter = Self::change_bg(line.kind, app)
                            .mix(&app.theme.color(ColorToken::Text), 0.10);
                        renderer.fill_rect(
                            rectf(
                                origin.x + metrics.number_x,
                                y,
                                metrics.number_w,
                                metrics.row_h,
                            ),
                            gutter,
                        );
                    }
                    if self.show_line_numbers {
                        let number = match line.kind {
                            DiffLineKind::Context | DiffLineKind::Added => line.new_line,
                            DiffLineKind::Removed => line.old_line,
                        };
                        if let Some(number) = number {
                            draw_number(
                                renderer,
                                origin.x + metrics.number_x + metrics.number_w
                                    - DiffSpec::DIFF_GUTTER_PAD_RIGHT,
                                y,
                                number,
                                muted,
                            );
                        }
                    }
                    draw_line_text(
                        renderer,
                        origin.x + metrics.text_x,
                        y,
                        &line.text,
                        self.highlights.get(index).and_then(|runs| runs.as_deref()),
                        color,
                    );
                }
                DiffRow::HunkHeader { .. } => {
                    renderer.fill_rect(
                        rectf(origin.x, y, size.x, metrics.row_h),
                        app.theme.color(ColorToken::SurfaceRaised),
                    );
                    renderer.draw_text_with_font(
                        vec2f(origin.x + metrics.header_x, y + 4.0),
                        header_text(row),
                        FONT_SIZE,
                        muted,
                        f32::INFINITY,
                        LINE_HEIGHT,
                        FontWeight::Regular,
                        FontFamily::Mono,
                        false,
                    );
                }
                DiffRow::Gap { skipped } => {
                    renderer.draw_text_with_font(
                        vec2f(origin.x + metrics.header_x, y),
                        gap_text(*skipped),
                        FONT_SIZE,
                        muted,
                        f32::INFINITY,
                        LINE_HEIGHT,
                        FontWeight::Regular,
                        FontFamily::Mono,
                        false,
                    );
                }
            }
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

fn draw_number(
    renderer: &mut crate::render::Renderer,
    right_x: f32,
    y: f32,
    number: u32,
    color: ColorU,
) {
    let text = number.to_string();
    let width = line_width(&text);
    renderer.draw_text_with_font(
        vec2f(right_x - width, y),
        text,
        FONT_SIZE,
        color,
        f32::INFINITY,
        LINE_HEIGHT,
        FontWeight::Regular,
        FontFamily::Mono,
        false,
    );
}

fn digit_count(mut n: u32) -> u32 {
    let mut digits = 1;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    digits
}

fn line_width(text: &str) -> f32 {
    measure_text_family(
        text,
        FONT_SIZE,
        LINE_HEIGHT,
        f32::INFINITY,
        FontWeight::Regular,
        FontFamily::Mono,
        false,
    )
    .x
}
