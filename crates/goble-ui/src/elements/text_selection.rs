//! The text a surface drew, recorded so a pointer can select and copy it.
//!
//! The tree is rebuilt every frame and its text elements draw whole runs at
//! once, so nothing in the tree knows where a character landed. A surface that
//! wants grok-build's drag-to-copy records what each element painted here: one
//! entry per visual line, with the run's text and the line's box. A pointer is
//! then a `(line, column)` pair in that recording, which is also what the
//! selection and the clipboard read.

use crate::geometry::{rectf, RectF, Vector2F};
use crate::platform::text_atlas::{advance_width_exact, mono_advance, FontWeight};
use crate::theme::FontFamily;

/// A character position in the recorded text: the visual line in paint order
/// and the character column in that line's own text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SelectionPoint {
    pub line: usize,
    pub column: usize,
}

/// A keyboard move over a recorded text flow. The transcript has no caret of
/// its own, so a shifted key moves the selection's end from the current point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMove {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

impl SelectionPoint {
    pub const fn new(line: usize, column: usize) -> Self {
        Self { line, column }
    }
}

/// The face a run is measured with, so a column is the character the renderer
/// actually drew there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunMetrics {
    pub font_size: f32,
    pub line_height: f32,
    pub family: FontFamily,
    pub weight: FontWeight,
    pub italic: bool,
}

impl RunMetrics {
    pub const fn new(
        font_size: f32,
        line_height: f32,
        family: FontFamily,
        weight: FontWeight,
        italic: bool,
    ) -> Self {
        Self {
            font_size,
            line_height,
            family,
            weight,
            italic,
        }
    }

    /// The metrics a monospaced terminal/code run is drawn with.
    pub const fn mono(font_size: f32, line_height: f32) -> Self {
        Self::new(
            font_size,
            line_height,
            FontFamily::Mono,
            FontWeight::Regular,
            false,
        )
    }

    fn advance(&self, text: &str) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        if self.family == FontFamily::Mono {
            // Monospaced runs are laid out in whole cells, so the recorded
            // column widths are those cells, not the face's fractional pen
            // advance.
            return self.mono_width() * text.chars().count() as f32;
        }
        advance_width_exact(text, self.font_size, self.weight, self.family, self.italic)
    }

    /// The width one monospaced cell is drawn at. Drawing rounds every glyph
    /// advance up to a whole pixel, so the cell is the rounded advance.
    fn mono_width(&self) -> f32 {
        mono_advance(self.font_size, self.weight).ceil().max(0.1)
    }
}

/// One drawn run: text placed at `left` on the line it belongs to.
#[derive(Clone, Debug)]
pub struct SelectionRun {
    /// The run's left edge, in window coordinates.
    pub left: f32,
    /// The top of the row the run is drawn on, in window coordinates.
    pub top: f32,
    pub height: f32,
    pub text: String,
    pub metrics: RunMetrics,
}

impl SelectionRun {
    pub fn new(
        left: f32,
        top: f32,
        height: f32,
        text: impl Into<String>,
        metrics: RunMetrics,
    ) -> Self {
        Self {
            left,
            top,
            height,
            text: text.into(),
            metrics,
        }
    }

    /// The x the run's `index`th character is drawn at, relative to the run's
    /// left edge.
    fn char_advance(&self, index: usize) -> f32 {
        let prefix: String = self.text.chars().take(index).collect();
        self.metrics.advance(&prefix)
    }

    /// The character under `offset_x` (distance from the run's left edge).
    fn char_at(&self, offset_x: f32) -> usize {
        let count = self.text.chars().count();
        if count == 0 {
            return 0;
        }
        if self.metrics.family == FontFamily::Mono {
            let width = self.metrics.mono_width();
            return ((offset_x / width).floor().max(0.0) as usize).min(count - 1);
        }
        // The last character whose left edge is at or before the pointer.
        let mut low = 0usize;
        let mut high = count;
        while low < high {
            let mid = (low + high).div_ceil(2);
            if self.char_advance(mid) <= offset_x {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        low.saturating_sub(1).min(count - 1)
    }
}

/// One visual line: the runs drawn on the same row, in reading order.
#[derive(Clone, Debug)]
pub struct SelectableLine {
    pub left: f32,
    pub top: f32,
    pub height: f32,
    pub runs: Vec<SelectionRun>,
}

impl SelectableLine {
    /// The line's text as it was drawn: the runs concatenated.
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    pub fn char_count(&self) -> usize {
        self.runs.iter().map(|run| run.text.chars().count()).sum()
    }

    /// The x of `column`, relative to the line's left edge. A column past the
    /// line's end is its end.
    pub fn x_for_column(&self, column: usize) -> f32 {
        let mut seen = 0usize;
        for run in &self.runs {
            let count = run.text.chars().count();
            if column < seen + count {
                return run.left - self.left + run.char_advance(column - seen);
            }
            seen += count;
        }
        self.runs
            .last()
            .map(|run| run.left - self.left + run.metrics.advance(&run.text))
            .unwrap_or(0.0)
    }

    /// The x where `column` ends: the right edge of the character itself.
    pub fn x_after_column(&self, column: usize) -> f32 {
        self.x_for_column(column) + self.column_width(column)
    }

    fn column_width(&self, column: usize) -> f32 {
        let mut seen = 0usize;
        for run in &self.runs {
            let count = run.text.chars().count();
            if column < seen + count {
                let index = column - seen;
                let ch: String = run.text.chars().skip(index).take(1).collect();
                return run.metrics.advance(&ch);
            }
            seen += count;
        }
        0.0
    }

    /// The column under `x` (window coordinates).
    pub fn column_at(&self, x: f32) -> usize {
        let mut seen = 0usize;
        let last = self.runs.len().saturating_sub(1);
        for (index, run) in self.runs.iter().enumerate() {
            let count = run.text.chars().count();
            let end = run.left + run.metrics.advance(&run.text);
            // A pointer past the last run's ink belongs to its last character.
            if x < end || index == last {
                return seen + run.char_at((x - run.left).max(0.0));
            }
            seen += count;
        }
        0
    }
}

/// A drag selection over a surface's recorded text.
///
/// The surface records the lines it painted every frame; a press freezes that
/// recording here, so the pointer is read against the text the user pressed on
/// even while the transcript keeps streaming underneath. The selection stays
/// visible after the button comes up (the way grok-build's does) until the next
/// press outside the text clears it.
#[derive(Clone, Debug, Default)]
pub struct TranscriptSelection {
    text: SelectableText,
    anchor: Option<SelectionPoint>,
    cursor: Option<SelectionPoint>,
    /// The position a keyboard selection resumes from: a plain click copies
    /// nothing but still leaves the caret where the user pressed, so Shift+Arrow
    /// selects from there.
    caret: Option<SelectionPoint>,
    dragging: bool,
}

impl TranscriptSelection {
    /// Start a selection over `text` at `point`.
    pub fn begin(&mut self, text: SelectableText, point: SelectionPoint) {
        self.text = text;
        self.anchor = Some(point);
        self.cursor = Some(point);
        self.caret = Some(point);
        self.dragging = true;
    }

    /// Move the end of the live drag to `point`. A selection that is not being
    /// dragged is left alone.
    pub fn extend(&mut self, point: SelectionPoint) {
        if self.dragging {
            self.cursor = Some(point);
            self.caret = Some(point);
        }
    }

    /// The position under `position` in the frozen recording.
    pub fn point_at(&self, position: Vector2F) -> Option<SelectionPoint> {
        self.text.point_at(position)
    }

    /// The position under `position` only when it is over a recorded line.
    /// This is what a press uses: a press on a terminal block (which records
    /// no app-selectable text) must start no selection rather than snap to the
    /// nearest prose row.
    pub fn point_at_if_over_text(&self, position: Vector2F) -> Option<SelectionPoint> {
        self.text.point_at_if_over_text(position)
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Move the frozen text with content that scrolled under the pointer. The
    /// selection's anchor and cursor stay on the same characters; only the
    /// coordinates the band is painted at move. Autoscroll calls this for the
    /// exact delta the scroll region travelled, so newly revealed rows (which
    /// are already in the recording) answer the pointer at their new place.
    pub fn translate(&mut self, dy: f32) {
        if dy == 0.0 {
            return;
        }
        for line in &mut self.text.lines {
            line.top += dy;
            for run in &mut line.runs {
                run.top += dy;
            }
        }
    }

    pub fn has_selection(&self) -> bool {
        self.anchor.is_some() && self.cursor.is_some()
    }

    /// Where the selection ends (or where a plain click left the caret).
    pub fn cursor(&self) -> Option<SelectionPoint> {
        self.cursor.or(self.caret)
    }

    /// The frozen text the selection was made over.
    pub fn text(&self) -> &SelectableText {
        &self.text
    }

    /// The selected text, if the gesture covers more than one character. This
    /// is the clipboard body; unlike [`finish`](Self::finish) it does not end
    /// the gesture, so Cmd/Ctrl+C keeps the highlight in place.
    pub fn selected_text(&self) -> Option<String> {
        let (anchor, cursor) = (self.anchor?, self.cursor?);
        if anchor == cursor {
            return None;
        }
        let text = self.text.text_between(anchor, cursor);
        (!text.is_empty()).then_some(text)
    }

    /// Start a keyboard selection at `point` over `text`, replacing any pointer
    /// drag in progress. The anchor and cursor begin together; the caller then
    /// extends the cursor with the arrow/Home/End keys.
    pub fn begin_keyboard(&mut self, text: SelectableText, point: SelectionPoint) {
        self.text = text;
        self.anchor = Some(point);
        self.cursor = Some(point);
        self.caret = Some(point);
        self.dragging = false;
    }

    /// Move the keyboard selection's end. Unlike [`extend`](Self::extend) this
    /// works whether or not a pointer drag started it, so Shift+Arrow can
    /// continue a drag selection.
    pub fn extend_keyboard(&mut self, point: SelectionPoint) {
        if self.anchor.is_some() {
            self.cursor = Some(point);
            self.caret = Some(point);
        }
    }

    /// Finish the drag. Returns the text to copy when the gesture covered more
    /// than the one character a plain click lands on; a click copies nothing, so
    /// it never replaces the clipboard. The highlight stays until a later press
    /// clears it.
    pub fn finish(&mut self) -> Option<String> {
        self.dragging = false;
        let (anchor, cursor) = (self.anchor?, self.cursor?);
        if anchor == cursor {
            // A click selects one character but copies nothing; it must not
            // leave that character highlighted either. The caret stays where
            // the press landed so Shift+Arrow can select from it.
            self.text.clear();
            self.anchor = None;
            self.cursor = None;
            self.caret = Some(cursor);
            return None;
        }
        self.caret = Some(cursor);
        let text = self.text.text_between(anchor, cursor);
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }

    /// Forget the selection and its highlight.
    pub fn cancel(&mut self) {
        self.text.clear();
        self.anchor = None;
        self.cursor = None;
        self.caret = None;
        self.dragging = false;
    }

    /// The boxes the live selection covers, for the surface to paint.
    pub fn highlight_rects(&self) -> Vec<RectF> {
        match (self.anchor, self.cursor) {
            (Some(anchor), Some(cursor)) => self.text.highlight_rects(anchor, cursor),
            _ => Vec::new(),
        }
    }

    /// The selected glyphs, for the surface to redraw over its highlight in a
    /// contrast colour.
    pub fn selected_fragments(&self) -> Vec<SelectedFragment> {
        match (self.anchor, self.cursor) {
            (Some(anchor), Some(cursor)) => self.text.selected_fragments(anchor, cursor),
            _ => Vec::new(),
        }
    }
}

/// A selected run of glyphs: where it starts on the row it was drawn on, what
/// it spells, and the face it was drawn with. A surface repaints these over
/// its selection band so the characters themselves change colour.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectedFragment {
    pub left: f32,
    pub top: f32,
    pub text: String,
    pub metrics: RunMetrics,
}

/// Every visual line a surface drew this frame, in paint order.
#[derive(Clone, Debug, Default)]
pub struct SelectableText {
    pub lines: Vec<SelectableLine>,
}

impl SelectableText {
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Record one run. Runs drawn on the same row join one line; a run on a new
    /// row starts the next one. Elements paint top to bottom, so the row order
    /// is the order the pointer reads.
    pub fn push_run(&mut self, run: SelectionRun) {
        if let Some(line) = self.lines.last_mut() {
            if (line.top - run.top).abs() < 0.5 {
                line.left = line.left.min(run.left);
                line.height = line.height.max(run.height);
                line.runs.push(run);
                return;
            }
        }
        self.lines.push(SelectableLine {
            left: run.left,
            top: run.top,
            height: run.height,
            runs: vec![run],
        });
    }

    /// The last selectable position in the flow, where a keyboard selection
    /// starts when the user has not clicked anywhere yet.
    pub fn end_point(&self) -> SelectionPoint {
        let Some(last) = self.lines.len().checked_sub(1) else {
            return SelectionPoint::new(0, 0);
        };
        let count = self.lines[last].char_count();
        SelectionPoint::new(last, count.saturating_sub(1))
    }

    /// Clamp a point to a character that exists in this recording. A caret
    /// left over from an earlier frame may name a row or column the new text no
    /// longer has.
    pub fn clamp_point(&self, point: SelectionPoint) -> SelectionPoint {
        if self.lines.is_empty() {
            return SelectionPoint::new(0, 0);
        }
        let line = point.line.min(self.lines.len() - 1);
        let count = self.lines[line].char_count();
        SelectionPoint::new(line, point.column.min(count.saturating_sub(1)))
    }

    /// Move `point` one keyboard step, clamping at the ends of the flow.
    pub fn move_point(&self, point: SelectionPoint, movement: SelectionMove) -> SelectionPoint {
        if self.lines.is_empty() {
            return point;
        }
        let point = self.clamp_point(point);
        let line_count = self.lines[point.line].char_count();
        match movement {
            SelectionMove::Left => {
                if point.column > 0 {
                    SelectionPoint::new(point.line, point.column - 1)
                } else if point.line > 0 {
                    let previous = self.lines[point.line - 1].char_count();
                    SelectionPoint::new(point.line - 1, previous.saturating_sub(1))
                } else {
                    point
                }
            }
            SelectionMove::Right => {
                if point.column + 1 < line_count {
                    SelectionPoint::new(point.line, point.column + 1)
                } else if point.line + 1 < self.lines.len() {
                    SelectionPoint::new(point.line + 1, 0)
                } else {
                    point
                }
            }
            SelectionMove::Up => {
                if point.line > 0 {
                    self.clamp_point(SelectionPoint::new(point.line - 1, point.column))
                } else {
                    point
                }
            }
            SelectionMove::Down => {
                if point.line + 1 < self.lines.len() {
                    self.clamp_point(SelectionPoint::new(point.line + 1, point.column))
                } else {
                    point
                }
            }
            SelectionMove::Home => SelectionPoint::new(point.line, 0),
            SelectionMove::End => {
                SelectionPoint::new(point.line, line_count.saturating_sub(1))
            }
        }
    }

    /// The position under a pointer. A pointer below the last line belongs to
    /// that line's end, and one above the first to its start, so a drag can
    /// run past the text and still select all of it.
    pub fn point_at(&self, position: Vector2F) -> Option<SelectionPoint> {
        let index = self.line_at(position.y)?;
        let line = &self.lines[index];
        Some(SelectionPoint::new(index, line.column_at(position.x)))
    }

    /// The position under a pointer only when the pointer is actually over a
    /// recorded line. A point in the gap between two rows — or over a surface
    /// that draws text without recording it, such as a terminal block — is not
    /// a text position at all.
    ///
    /// A press uses this rather than [`point_at`](Self::point_at), which snaps
    /// to the nearest row: snapping is what makes a drag past the end select
    /// all of it, but it would also start the app's text selection when the
    /// user pressed a terminal block below the transcript's prose. A terminal
    /// owns its own pointer there, so the app selection must stay out of it.
    pub fn point_at_if_over_text(&self, position: Vector2F) -> Option<SelectionPoint> {
        let index = self.lines.iter().position(|line| {
            position.y >= line.top
                && position.y <= line.top + line.height
                && position.x >= line.left
        })?;
        let line = &self.lines[index];
        Some(SelectionPoint::new(index, line.column_at(position.x)))
    }

    fn line_at(&self, y: f32) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        // The row the pointer is on, or the nearest row when it is in the gap
        // between two rows.
        let mut best = 0usize;
        let mut best_distance = f32::INFINITY;
        for (index, line) in self.lines.iter().enumerate() {
            let bottom = line.top + line.height;
            let distance = if y < line.top {
                line.top - y
            } else if y > bottom {
                y - bottom
            } else {
                0.0
            };
            if distance < best_distance {
                best_distance = distance;
                best = index;
            }
            if distance == 0.0 {
                return Some(index);
            }
        }
        Some(best)
    }

    /// The text between two positions, in reading order. Each line's own text
    /// is copied, so a wrapped paragraph comes out as the lines the user saw.
    pub fn text_between(&self, anchor: SelectionPoint, cursor: SelectionPoint) -> String {
        if self.lines.is_empty() {
            return String::new();
        }
        let (start, end) = if anchor <= cursor {
            (anchor, cursor)
        } else {
            (cursor, anchor)
        };
        let last_line = self.lines.len() - 1;
        let end_line = end.line.min(last_line);
        let start_line = start.line.min(end_line);
        let mut out = Vec::with_capacity(end_line - start_line + 1);
        for index in start_line..=end_line {
            let line = &self.lines[index];
            let chars: Vec<char> = line.text().chars().collect();
            if chars.is_empty() {
                out.push(String::new());
                continue;
            }
            let from = if index == start_line {
                start.column.min(chars.len() - 1)
            } else {
                0
            };
            let to = if index == end_line {
                end.column.min(chars.len() - 1)
            } else {
                chars.len() - 1
            };
            if from > to {
                out.push(String::new());
                continue;
            }
            let text: String = chars[from..=to].iter().collect();
            out.push(text.trim_end().to_string());
        }
        out.join("\n")
    }

    /// The boxes a selection covers, in window coordinates, one per line.
    pub fn highlight_rects(&self, anchor: SelectionPoint, cursor: SelectionPoint) -> Vec<RectF> {
        if self.lines.is_empty() {
            return Vec::new();
        }
        let (start, end) = if anchor <= cursor {
            (anchor, cursor)
        } else {
            (cursor, anchor)
        };
        let last_line = self.lines.len() - 1;
        let end_line = end.line.min(last_line);
        let start_line = start.line.min(end_line);
        let mut out = Vec::with_capacity(end_line - start_line + 1);
        for index in start_line..=end_line {
            let line = &self.lines[index];
            let count = line.char_count();
            if count == 0 {
                continue;
            }
            let from = if index == start_line {
                start.column.min(count - 1)
            } else {
                0
            };
            let to = if index == end_line {
                end.column.min(count - 1)
            } else {
                count - 1
            };
            if from > to {
                continue;
            }
            let x = line.left + line.x_for_column(from);
            let right = line.left + line.x_after_column(to);
            out.push(rectf(x, line.top, (right - x).max(1.0), line.height));
        }
        out
    }

    /// The selected glyphs, one fragment per run slice. A surface repaints
    /// these over its highlight band, so selected characters change colour
    /// instead of only gaining a tinted background.
    pub fn selected_fragments(
        &self,
        anchor: SelectionPoint,
        cursor: SelectionPoint,
    ) -> Vec<SelectedFragment> {
        if self.lines.is_empty() {
            return Vec::new();
        }
        let (start, end) = if anchor <= cursor {
            (anchor, cursor)
        } else {
            (cursor, anchor)
        };
        let last_line = self.lines.len() - 1;
        let end_line = end.line.min(last_line);
        let start_line = start.line.min(end_line);
        let mut out = Vec::new();
        for index in start_line..=end_line {
            let line = &self.lines[index];
            let count = line.char_count();
            if count == 0 {
                continue;
            }
            let from = if index == start_line {
                start.column.min(count - 1)
            } else {
                0
            };
            let to = if index == end_line {
                end.column.min(count - 1)
            } else {
                count - 1
            };
            if from > to {
                continue;
            }
            let mut seen = 0usize;
            for run in &line.runs {
                let run_count = run.text.chars().count();
                let run_start = seen;
                seen += run_count;
                if run_count == 0 {
                    continue;
                }
                // The selection is expressed in the line's columns; clip it to
                // this run and redraw only the characters it covers.
                let first = from.max(run_start);
                let last = (to + 1).min(run_start + run_count);
                if first >= last {
                    continue;
                }
                let offset = first - run_start;
                let text: String = run.text.chars().skip(offset).take(last - first).collect();
                out.push(SelectedFragment {
                    left: run.left + run.char_advance(offset),
                    top: run.top,
                    text,
                    metrics: run.metrics,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> RunMetrics {
        RunMetrics::mono(13.0, 1.4)
    }

    fn line(top: f32, text: &str) -> SelectableLine {
        SelectableLine {
            left: 10.0,
            top,
            height: 18.2,
            runs: vec![SelectionRun::new(10.0, top, 18.2, text, metrics())],
        }
    }

    #[test]
    fn a_pointer_selects_the_character_it_is_over() {
        let mut text = SelectableText::default();
        text.push_run(SelectionRun::new(10.0, 0.0, 18.2, "hello", metrics()));
        let width = metrics().mono_width();
        let point = text
            .point_at(Vector2F::new(10.0 + width * 2.5, 5.0))
            .expect("the line is recorded");
        assert_eq!(point, SelectionPoint::new(0, 2));
        let past = text
            .point_at(Vector2F::new(10.0 + width * 40.0, 5.0))
            .expect("past the text is the line's end");
        assert_eq!(past.column, 4);
    }

    #[test]
    fn a_press_between_rows_is_not_over_text() {
        let mut text = SelectableText::default();
        text.lines.push(line(0.0, "one"));
        text.lines.push(line(20.0, "two"));

        assert!(
            text.point_at_if_over_text(Vector2F::new(12.0, 5.0))
                .is_some(),
            "a point on a recorded row is a text position"
        );
        assert!(
            text.point_at_if_over_text(Vector2F::new(12.0, 19.0))
                .is_none(),
            "the gap between two rows is not"
        );
        assert!(
            text.point_at_if_over_text(Vector2F::new(12.0, 80.0))
                .is_none(),
            "neither is a surface below the recording, such as a terminal block"
        );
        assert_eq!(
            text.point_at(Vector2F::new(12.0, 80.0)),
            Some(SelectionPoint::new(1, 0)),
            "the snapping lookup is kept for drags past the text"
        );
    }

    #[test]
    fn a_drag_copies_every_line_it_covers() {
        let mut text = SelectableText::default();
        text.lines.push(line(0.0, "one"));
        text.lines.push(line(20.0, "two"));
        text.lines.push(line(40.0, "three"));
        let copied = text.text_between(SelectionPoint::new(0, 1), SelectionPoint::new(1, 2));
        assert_eq!(copied, "ne\ntwo");
        let all = text.text_between(SelectionPoint::new(0, 0), SelectionPoint::new(2, 4));
        assert_eq!(all, "one\ntwo\nthree");
    }

    #[test]
    fn the_highlight_runs_from_the_first_character_to_the_last() {
        let mut text = SelectableText::default();
        text.lines.push(line(0.0, "hello"));
        let rects = text.highlight_rects(SelectionPoint::new(0, 1), SelectionPoint::new(0, 3));
        assert_eq!(rects.len(), 1);
        let width = metrics().mono_width();
        assert!((rects[0].min().x - (10.0 + width)).abs() < 0.01);
        assert!((rects[0].width() - width * 3.0).abs() < 0.01);
    }

    #[test]
    fn a_selection_reports_the_glyphs_it_covers_on_each_row() {
        let mut text = SelectableText::default();
        text.lines.push(line(0.0, "hello"));
        text.lines.push(line(20.0, "world"));
        let fragments =
            text.selected_fragments(SelectionPoint::new(0, 1), SelectionPoint::new(1, 2));
        assert_eq!(fragments.len(), 2);
        assert_eq!(fragments[0].text, "ello");
        assert_eq!(fragments[0].left, 10.0 + metrics().mono_width());
        assert_eq!(fragments[0].top, 0.0);
        assert_eq!(fragments[1].text, "wor");
        assert_eq!(fragments[1].top, 20.0);
    }

    #[test]
    fn a_selection_splits_a_row_between_the_runs_it_covers() {
        let mut text = SelectableText::default();
        text.push_run(SelectionRun::new(10.0, 0.0, 18.2, "bold ", metrics()));
        text.push_run(SelectionRun::new(50.0, 0.0, 18.2, "plain", metrics()));
        let fragments =
            text.selected_fragments(SelectionPoint::new(0, 4), SelectionPoint::new(0, 7));
        assert_eq!(fragments.len(), 2);
        assert_eq!(fragments[0].text, " ");
        assert_eq!(fragments[1].text, "pla");
        assert_eq!(fragments[1].left, 50.0);
    }

    #[test]
    fn a_click_copies_nothing_and_leaves_no_highlight() {
        let mut text = SelectableText::default();
        text.lines.push(line(0.0, "hello"));
        let mut selection = TranscriptSelection::default();
        selection.begin(text, SelectionPoint::new(0, 2));
        assert_eq!(selection.finish(), None, "a click never copies");
        assert!(!selection.has_selection());
        assert!(selection.highlight_rects().is_empty());
    }

    #[test]
    fn runs_on_one_row_join_the_same_line() {
        let mut text = SelectableText::default();
        text.push_run(SelectionRun::new(10.0, 0.0, 18.2, "bold ", metrics()));
        text.push_run(SelectionRun::new(50.0, 0.0, 18.2, "plain", metrics()));
        assert_eq!(text.lines.len(), 1);
        assert_eq!(text.lines[0].text(), "bold plain");
        assert_eq!(text.lines[0].char_count(), 10);
    }

    #[test]
    fn a_keyboard_move_walks_the_recorded_rows() {
        let mut text = SelectableText::default();
        text.lines.push(line(0.0, "one"));
        text.lines.push(line(20.0, "two"));
        assert_eq!(text.end_point(), SelectionPoint::new(1, 2));
        let start = SelectionPoint::new(0, 0);
        assert_eq!(text.move_point(start, SelectionMove::Right), SelectionPoint::new(0, 1));
        let end_of_first = SelectionPoint::new(0, 2);
        assert_eq!(
            text.move_point(end_of_first, SelectionMove::Right),
            SelectionPoint::new(1, 0)
        );
        assert_eq!(
            text.move_point(SelectionPoint::new(1, 0), SelectionMove::Left),
            SelectionPoint::new(0, 2)
        );
        assert_eq!(
            text.move_point(SelectionPoint::new(1, 1), SelectionMove::End),
            SelectionPoint::new(1, 2)
        );
        assert_eq!(
            text.move_point(SelectionPoint::new(1, 1), SelectionMove::Home),
            SelectionPoint::new(1, 0)
        );
    }
}
