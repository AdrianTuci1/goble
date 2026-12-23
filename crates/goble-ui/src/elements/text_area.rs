use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::{
    caret, vec2f, AppContext, CaretShape, Code, Container, CrossAxisAlignment, Element, Empty,
    EventContext, Flex, LayoutContext, MainAxisSize, PaintContext, Point, ScrollState,
    SizeConstraint, Stack, Text, TextSpan,
};
use crate::event::{printable_key_text, DispatchedEvent, ModifiersState};
use crate::geometry::{rectf, PointF, RectF, Vector2F};
use crate::platform::text_atlas::{
    advance_width, measure_text_family, mono_advance, row_starts, wrapped_lines, FontWeight,
    WrappedLine,
};
use crate::syntax::HighlightedLine;
use crate::theme::{ColorToken, FontFamily};
use crate::vim::{Clipboard, VimBuffer, VimOutcome, VimState};

/// The size the field's own text is drawn at, matching the `Text` elements the
/// row is built from: a click is turned into a character index by measuring
/// prefixes at the very size they are painted.
const TEXT_FONT_SIZE: f32 = 12.0;
const TEXT_LINE_HEIGHT: f32 = 1.2;

/// How many rows a windowed multi-line buffer draws before its region has
/// reported a viewport to size itself against. The first frame has no
/// measurement, so it draws a screenful for the tallest pane; the frame after
/// draws what fits.
const FIRST_FRAME_ROWS: usize = 64;
/// The rows a window keeps beyond the region's viewport, so a buffer scrolled to
/// a line that is not its first still fills, top and bottom.
const WINDOW_SLACK: usize = 4;

/// The syntax runs a multi-line buffer's lines are drawn with.
///
/// A run set belongs to the text it was highlighted from, so the host resolves
/// the mapping itself: per line of the buffer, the run set that still spells
/// that line. A line with none — one the buffer has changed, or a file whose
/// type resolved no language at all — is drawn in the plain text colour;
/// painting a stale set would colour characters the runs were never about.
#[derive(Clone)]
pub struct LineRuns {
    /// The run sets, one per line of the text they were highlighted from.
    pub lines: Rc<Vec<HighlightedLine>>,
    /// One entry per line of the buffer, in order: the index in [`Self::lines`]
    /// of the run set that spells that line, or `None` for a plain line.
    pub sources: Vec<Option<usize>>,
}

pub struct TextArea {
    /// Shared so a host that holds a large buffer — the review pane's inline
    /// editors — does not copy it into a new field on every frame. Edits take
    /// the string out of the shared handle only when they change it.
    value: Rc<String>,
    placeholder: String,
    focused: bool,
    min_height: f32,
    masked: bool,
    /// The size the field's text is drawn at. The composer's editor draws 14pt;
    /// the smaller inline editors (the review pane's, the approval card's) keep
    /// the default body size.
    font_size: f32,
    /// Where the insertion beam sits, as a character index into the value.
    /// Shared with the host when the host owns the state (the composer does:
    /// the element is rebuilt every frame, so an index kept here would reset to
    /// the start on every one of them).
    caret: Option<Rc<RefCell<usize>>>,
    /// The index used when no shared one was handed over.
    local_caret: usize,
    /// Whether the field holds a multi-line buffer: the value is drawn one row
    /// per line, `Up`/`Down` walk lines and `Home`/`End` hold a line's own
    /// ends. Off by default, so every single-line field is unchanged.
    multiline: bool,
    /// How many monospace digits a multi-line row's line number is padded to,
    /// drawn in the muted colour in front of the text. `0` draws no gutter.
    line_numbers: usize,
    /// One line box's height, as a multiple of the font size.
    line_height: f32,
    /// The region the host scrolls this buffer in, when it put the field in one.
    /// The buffer then lays out only the rows that region's viewport can show,
    /// and stands the rest in as spacers (see [`TextArea::drawn_rows`]). `None`
    /// — every single-line field, and every multi-line field the host draws
    /// whole — lays out every row, as before.
    scroll: Option<Rc<RefCell<ScrollState>>>,
    /// Where this buffer's first row sits inside the scroll region's content.
    /// A host that stacks several buffers in one region — the review pane's
    /// files — hands each one its own top, so every buffer reads the region's
    /// offset against its own rows instead of against the whole list.
    scroll_bias: f32,
    /// The syntax runs the buffer's lines are drawn with, when the host
    /// resolved them — see [`LineRuns`].
    line_runs: Option<Rc<LineRuns>>,
    /// Where a shift-selection began, as a character index; `None` is the
    /// steady state. Shared with the host the way the caret is, so a selection
    /// survives the per-frame rebuild.
    anchor: Option<Rc<RefCell<Option<usize>>>>,
    /// Whether a press outside the field drops its focus. The terminal pane's
    /// rich input keeps it: it is the only place a command can be typed, so a
    /// click on the output above it must not take the keyboard away.
    blur_on_outside_click: bool,
    /// Whether the field claims the whole width it is given, so a press on the
    /// empty tail of its line still lands in it. Off by default: a field that
    /// shares a row with something else must not cover it.
    full_width: bool,
    /// Modal (vim) editing, when the host turned it on. The state lives beside
    /// the host's own, because this element is rebuilt every frame.
    vim: Option<Rc<RefCell<VimState>>>,
    /// The system clipboard the engine's `"+`/`"*` registers reach, when the
    /// host supplies one.
    clipboard: Option<Rc<RefCell<dyn Clipboard>>>,
    on_change: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_focus_change: Option<Rc<RefCell<dyn FnMut(bool) + 'static>>>,
    on_submit: Option<Rc<RefCell<dyn FnMut(ModifiersState) + 'static>>>,
    /// Whether a plain Enter submits instead of inserting a newline. When
    /// false, only Cmd/Ctrl+Enter submits and plain Enter is a newline (the
    /// Send message: Cmd+Enter preference).
    enter_submits: bool,
    /// Whether a one-line field folds its text at its own width instead of
    /// running past it. Off by default: a search or a rename field is one line
    /// by definition. The rich input turns it on, so a long draft stays inside
    /// the bar and its caret stays on the row the index lands in.
    wrapping: bool,
    /// The width the line last wrapped at. The single-line drawing places its
    /// caret over the very rows the drawn `Text` breaks into, and that break
    /// depends on this width; the field records it in `layout` so `rebuild` can
    /// read the same rows.
    wrap_width: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
    root: Option<Box<dyn Element>>,
}

/// One visual row of a wrapped multi-line buffer: a character range of one
/// logical line. Every wrapped row is one line box tall, so the scroll height
/// and the windowed layout stay simple.
#[derive(Clone, Copy, Debug)]
struct WrappedRow {
    line: usize,
    line_start: usize,
    line_end: usize,
    start: usize,
    end: usize,
    first: bool,
}

/// Split one logical line into visual rows at `max_width`, keeping every
/// character (the space at a soft break stays on the row before it). Breaks at
/// the last space that fits when one exists, otherwise mid-word.
fn wrap_chunks(line: &str, max_width: f32, font_size: f32) -> Vec<(usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return vec![(0, 0)];
    }
    if !max_width.is_finite() || max_width <= 0.0 {
        return vec![(0, chars.len())];
    }
    let cell = mono_advance(font_size, FontWeight::Regular).ceil().max(0.0);
    if cell <= 0.0 {
        return vec![(0, chars.len())];
    }
    let mut rows = Vec::new();
    let mut start = 0usize;
    let mut last_space: Option<usize> = None;
    let mut width = 0.0f32;
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        let advance = if ch == '\t' {
            cell * 4.0
        } else if ch.is_control() {
            0.0
        } else {
            cell
        };
        if width + advance > max_width && index > start {
            let break_at = last_space
                .filter(|space| *space >= start)
                .map(|space| space + 1)
                .unwrap_or(index);
            let break_at = break_at.max(start + 1).min(index);
            rows.push((start, break_at));
            start = break_at;
            index = start;
            width = 0.0;
            last_space = None;
            continue;
        }
        width += advance;
        if ch == ' ' {
            last_space = Some(index);
        }
        index += 1;
    }
    if start < chars.len() || rows.is_empty() {
        rows.push((start, chars.len()));
    }
    rows
}

/// Lay every logical line of `text` out into visual rows at `wrap_width`.
fn wrapped_visual_rows(text: &str, wrap_width: f32, font_size: f32) -> Vec<WrappedRow> {
    let mut rows = Vec::new();
    let mut line_start = 0usize;
    for (line_index, line) in text.split('\n').enumerate() {
        let line_len = line.chars().count();
        let chunks = wrap_chunks(line, wrap_width, font_size);
        for (chunk_index, (start, end)) in chunks.into_iter().enumerate() {
            rows.push(WrappedRow {
                line: line_index,
                line_start,
                line_end: line_start + line_len,
                start,
                end,
                first: chunk_index == 0,
            });
        }
        line_start += line_len + 1;
    }
    if rows.is_empty() {
        rows.push(WrappedRow {
            line: 0,
            line_start: 0,
            line_end: 0,
            start: 0,
            end: 0,
            first: true,
        });
    }
    rows
}

/// The slice of `runs` covering character columns `start..end`, keeping each
/// run's colour, weight and italic.
fn slice_runs(runs: &[TextSpan], start: usize, end: usize) -> Vec<TextSpan> {
    let mut out = Vec::new();
    let mut cursor = 0usize;
    for run in runs {
        let count = run.text.chars().count();
        let run_start = cursor;
        let run_end = cursor + count;
        cursor = run_end;
        let lo = start.max(run_start);
        let hi = end.min(run_end);
        if lo >= hi {
            continue;
        }
        let text: String = run
            .text
            .chars()
            .skip(lo - run_start)
            .take(hi - lo)
            .collect();
        if text.is_empty() {
            continue;
        }
        let mut span = run.clone();
        span.text = text;
        out.push(span);
    }
    out
}

impl TextArea {
    pub fn new() -> Self {
        Self {
            value: Rc::new(String::new()),
            placeholder: String::new(),
            focused: false,
            min_height: 80.0,
            masked: false,
            font_size: TEXT_FONT_SIZE,
            caret: None,
            local_caret: 0,
            multiline: false,
            line_numbers: 0,
            line_height: TEXT_LINE_HEIGHT,
            scroll: None,
            scroll_bias: 0.0,
            line_runs: None,
            anchor: None,
            blur_on_outside_click: true,
            full_width: false,
            vim: None,
            clipboard: None,
            on_change: None,
            on_focus_change: None,
            on_submit: None,
            enter_submits: true,
            wrapping: false,
            wrap_width: f32::INFINITY,
            size: None,
            origin: None,
            root: None,
        }
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Rc::new(value.into());
        self
    }

    /// Take a buffer the host already holds: the field shares it instead of
    /// copying the whole text into a new `String` on every rebuild.
    pub fn with_shared_value(mut self, value: Rc<String>) -> Self {
        self.value = value;
        self
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn with_min_height(mut self, height: f32) -> Self {
        self.min_height = height;
        self
    }

    /// The size the field's own text is drawn at (default
    /// [`TEXT_FONT_SIZE`]). The composer's editor asks for 14pt; a compact
    /// inline editor stays at the default.
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size.max(1.0);
        self
    }

    /// Share the insertion point with the host, so the beam survives the
    /// per-frame rebuild of the element tree.
    pub fn with_caret(mut self, caret: Rc<RefCell<usize>>) -> Self {
        self.caret = Some(caret);
        self
    }

    /// Draw a multi-line buffer: one row per line, with the arrow keys walking
    /// lines, `Home`/`End` holding the caret's own line's ends, and `Shift`
    /// with any arrow extending a selection from where the first one started.
    /// A line longer than the field is not folded; the pane that scrolls it
    /// cuts it instead, so a line keeps its columns.
    pub fn with_multiline(mut self, multiline: bool) -> Self {
        self.multiline = multiline;
        self
    }

    /// Pad every multi-line row's line number to `digits` monospace digits and
    /// draw it, muted, in front of the text; `0` draws none.
    pub fn with_line_numbers(mut self, digits: usize) -> Self {
        self.line_numbers = digits;
        self
    }

    /// How tall one line box is, as a multiple of the font size. Every row and
    /// the caret are drawn at it, so a row's height never depends on whether
    /// the caret is in it.
    pub fn with_line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    /// The region the host scrolls this buffer in — the same [`ScrollState`] the
    /// [`Scrollable`](crate::elements::Scrollable) around the field was given.
    ///
    /// A multi-line buffer handed one draws only the rows that region's viewport
    /// can show and stands the rest in as spacers of the same height, so the
    /// text costs a screenful per frame instead of the whole buffer — the region
    /// keeps the whole buffer's scroll range, and the caret is brought into view
    /// when it moves off it. A buffer without one is drawn whole.
    pub fn with_scroll_state(mut self, scroll: Rc<RefCell<ScrollState>>) -> Self {
        self.scroll = Some(scroll);
        self
    }

    /// Where this buffer's first row sits inside the scroll region's content.
    ///
    /// A host that stacks several buffers in one region hands each one its own
    /// top; the buffer then reads the region's offset against its own rows, so
    /// a list of files scrolls as one continuous document while every buffer
    /// still lays out only the rows its share of the viewport can show. Zero
    /// (the default) is a buffer that owns the whole region.
    pub fn with_scroll_bias(mut self, bias: f32) -> Self {
        self.scroll_bias = bias;
        self
    }

    /// The syntax runs the buffer's lines are drawn with, one entry per line of
    /// the buffer — see [`LineRuns`].
    pub fn with_line_runs(mut self, runs: Option<Rc<LineRuns>>) -> Self {
        self.line_runs = runs;
        self
    }

    /// Share the shift-selection's anchor with the host, so a selection
    /// survives the per-frame rebuild of the element tree.
    pub fn with_anchor(mut self, anchor: Rc<RefCell<Option<usize>>>) -> Self {
        self.anchor = Some(anchor);
        self
    }

    /// Fold a one-line field's text at its own width, so a long draft wraps
    /// inside the field instead of running past it. The caret follows the row
    /// it lands in.
    pub fn with_wrapping(mut self, wrapping: bool) -> Self {
        self.wrapping = wrapping;
        self
    }

    /// [`Self::with_anchor`] for a host that already holds an `Option`.
    pub fn with_anchor_opt(mut self, anchor: Option<Rc<RefCell<Option<usize>>>>) -> Self {
        self.anchor = anchor;
        self
    }

    /// Render the typed value as a masked (bullet) string while keeping the real
    /// value intact — used for credential/secret fields.
    pub fn with_masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Claim the whole width the field is given, so a press to the right of the
    /// text is still a press in the field (the beam then lands at the end of the
    /// line). Leave it off when the field shares a row with a control beside it.
    pub fn with_full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    pub fn with_on_change<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Turn on modal (vim) editing for this field: the host's [`VimState`] owns
    /// the mode, so it survives the per-frame rebuild.
    pub fn with_vim(mut self, vim: Rc<RefCell<VimState>>) -> Self {
        self.vim = Some(vim);
        self
    }

    /// The system clipboard the `"+`/`"*` registers read and write.
    pub fn with_clipboard(mut self, clipboard: Rc<RefCell<dyn Clipboard>>) -> Self {
        self.clipboard = Some(clipboard);
        self
    }

    /// [`Self::with_vim`] for a host that already holds an `Option`, so a
    /// composer can pass its own setting straight through.
    pub fn with_vim_opt(mut self, vim: Option<Rc<RefCell<VimState>>>) -> Self {
        self.vim = vim;
        self
    }

    /// [`Self::with_clipboard`] for a host that already holds an `Option`.
    pub fn with_clipboard_opt(mut self, clipboard: Option<Rc<RefCell<dyn Clipboard>>>) -> Self {
        self.clipboard = clipboard;
        self
    }

    /// Whether a press outside the field blurs it (the default). A host that
    /// owns the keyboard with this field — the terminal pane's rich input —
    /// turns it off, so a click elsewhere in the pane leaves the caret in place.
    pub fn with_blur_on_outside_click(mut self, blur: bool) -> Self {
        self.blur_on_outside_click = blur;
        self
    }

    pub fn with_on_focus_change<F: FnMut(bool) + 'static>(mut self, callback: F) -> Self {
        self.on_focus_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// When set, pressing Enter fires the callback instead of inserting a
    /// newline. The callback receives the modifiers of the Enter key event so
    /// the host can tell a plain Enter (terminal command) from Cmd/Ctrl+Enter
    /// (submit to agent).
    pub fn with_on_submit<F: FnMut(ModifiersState) + 'static>(mut self, callback: F) -> Self {
        self.on_submit = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// When false, plain Enter inserts a newline and only Cmd/Ctrl+Enter
    /// submits; default true keeps Enter as the submit key.
    pub fn with_enter_submits(mut self, enter_submits: bool) -> Self {
        self.enter_submits = enter_submits;
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    fn set_focused(&mut self, focused: bool) {
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        if focused {
            // A fresh focus never inherits a stale selection: the caret is the
            // insertion point until a press or Shift+arrow starts one.
            if let Some(anchor) = self.anchor.as_ref() {
                *anchor.borrow_mut() = None;
            }
        }
        if let Some(cb) = self.on_focus_change.as_ref() {
            (cb.borrow_mut())(focused);
        }
    }

    /// The string the field draws: the value itself, one bullet per character
    /// when the field is masked, and the placeholder when there is nothing of
    /// the user's own to draw.
    fn display(&self) -> String {
        if self.value.is_empty() {
            self.placeholder.clone()
        } else if self.masked {
            "•".repeat(self.value.chars().count())
        } else {
            (*self.value).clone()
        }
    }

    fn rebuild(&mut self, app: &AppContext) {
        if self.multiline {
            self.rebuild_multiline(app);
            return;
        }
        let scale = app.render_scale();
        let empty = self.value.is_empty();
        let display = self.display();
        // An empty field draws its placeholder in the muted colour, so a guide
        // never reads as text the user typed.
        let color = if empty {
            ColorToken::Muted
        } else {
            ColorToken::Text
        };

        // Transparent: no background/border or internal padding so the textarea
        // reads as part of the surrounding rich-input bar.
        let mut row = Flex::row().with_cross_axis_alignment(CrossAxisAlignment::Center);
        if !self.focused {
            row = row.with_child(
                Text::new(display)
                    .with_theme_color(color, app)
                    .with_font_size(self.font_size)
                    .with_line_height(self.line_height)
                    .with_render_scale(scale)
                    .finish(),
            );
        } else if empty {
            // A placeholder is only a guide: the insertion point leads it as a
            // thin beam painted under the guide's first letter.
            row = row.with_child(caret::caret_beam(app)).with_child(
                Text::new(display)
                    .with_theme_color(color, app)
                    .with_font_size(self.font_size)
                    .with_line_height(self.line_height)
                    .with_render_scale(scale)
                    .finish(),
            );
        } else {
            // The text is drawn whole, and the caret is placed on the wrapped
            // row the index falls in, on that row's own advances. Cutting the
            // line at the caret re-rasterized the tail as its own run; a tail
            // that started with a glyph carrying a negative left bearing was
            // blitted a pixel to the right, so every character after the caret
            // jumped as the caret crossed that letter. Reading the wrap the
            // drawn run makes is what keeps a draft long enough to fold from
            // leaving its caret at the first row's end, past the field's edge.
            let at = self.caret_index();
            let len = display.chars().count();
            // Modal editing draws the caret in the mode's own shape and paints
            // the character a visual selection covers; the plain field draws
            // the bar a text input draws, over the shift-selection it keeps.
            let (shape, selection) = match self.vim.as_ref() {
                Some(vim) => {
                    let vim = vim.borrow();
                    (caret_shape(vim.mode()), vim.selection(at, len))
                }
                None => (CaretShape::Bar, self.selection()),
            };
            let lines = text_lines(
                &display,
                self.font_size,
                self.line_height,
                if self.wrapping {
                    self.wrap_width
                } else {
                    f32::INFINITY
                },
                scale,
            );
            // Where each wrapped row starts, in characters of the value: the
            // caret and the selection are placed against the very rows the run
            // breaks into, so neither drifts past a fold.
            let starts = row_starts(&lines, &display);
            // The row and column a character index falls on. An index on a fold
            // belongs to the row it opens.
            let row_at = |index: usize| -> (usize, usize) {
                for (row, start) in starts.iter().enumerate() {
                    let count = lines[row].text.chars().count();
                    if index <= start + count {
                        return (row, index - start);
                    }
                }
                // Past the last row's drawn text: the spaces a draft ends
                // with belong to that row, so the column is the index's own
                // distance from the row's start.
                let last = lines.len().saturating_sub(1);
                let column = starts
                    .get(last)
                    .map_or(0, |start| index.saturating_sub(*start));
                (last, column)
            };
            let (caret_row, caret_column) = row_at(at);
            // The row's characters as the value holds them: the rendered run
            // drops the whitespace a soft break folds on and the spaces a
            // draft ends with, and those still move the beam. Reading only the
            // drawn text would leave the caret standing still while the user
            // types spaces.
            let caret_chars = row_chars(&starts, caret_row, &display);
            let advances = char_advances(
                &caret_chars.iter().collect::<String>(),
                self.font_size,
                FontWeight::Regular,
                FontFamily::System,
                false,
                scale,
            );
            // The caret's left edge is the sum of the advances before it: the
            // very pen the run draws that character at.
            let x: f32 = advances[..caret_column.min(advances.len())].iter().sum();
            let caret_top = lines.get(caret_row).map_or(0.0, |line| line.top);
            let height = lines
                .iter()
                .map(|line| line.top + line.height)
                .fold(caret::CARET_HEIGHT, f32::max);
            let mut children: Vec<Box<dyn Element>> = Vec::new();
            // The room the rows take, whether or not they have ink in them.
            children.push(Empty::new().with_size(vec2f(0.0, height)).finish());
            if let Some(selected) = &selection {
                for (row, line) in lines.iter().enumerate() {
                    let start = starts[row];
                    // The row's own characters, whitespace the run leaves out
                    // included: a selection over those spaces is still a
                    // selection.
                    let row_text: String = row_chars(&starts, row, &display).into_iter().collect();
                    let from = selected.start.max(start);
                    let to = selected.end.min(start + row_text.chars().count());
                    if from == to {
                        continue;
                    }
                    let row_advances = char_advances(
                        &row_text,
                        self.font_size,
                        FontWeight::Regular,
                        FontFamily::System,
                        false,
                        scale,
                    );
                    let pen = |index: usize| -> f32 {
                        row_advances[..index.min(row_advances.len())].iter().sum()
                    };
                    children.push(
                        SelectionUnderlay::new(
                            pen(from - start),
                            pen(to - start),
                            caret::CARET_HEIGHT,
                            app.theme.color(ColorToken::Selected),
                        )
                        .with_top(line.top)
                        .finish(),
                    );
                }
            }
            let cell = caret_cell(shape, &advances, caret_column, caret::CARET_CELL_WIDTH);
            // The character the block covers, in the face this line is drawn
            // in: the run is a plain `Text` at the field's own size, weight and
            // family.
            let glyph = block_glyph(
                shape,
                caret_chars.get(caret_column).copied(),
                self.font_size,
                FontFamily::System,
                FontWeight::Regular,
                false,
            );
            // A block's fill goes in before the run, and the character it covers
            // is redrawn inverted just after it, so the letter under the caret is
            // the background colour on the caret's own cell. A bar and a rule go
            // over the run, where nothing hides them. The fill is placed on the
            // caret's own wrapped row, like the underlays above it.
            if shape == CaretShape::Block {
                children.push(
                    SelectionUnderlay::new(
                        x,
                        x + cell,
                        caret::CARET_HEIGHT,
                        app.theme.color(ColorToken::Focus),
                    )
                    .with_top(caret_top)
                    .finish(),
                );
            }
            children.push(
                Text::new(display)
                    .with_theme_color(color, app)
                    .with_font_size(self.font_size)
                    .with_line_height(self.line_height)
                    .with_render_scale(scale)
                    .finish(),
            );
            let mut stack = Stack::new().with_children(children);
            if shape != CaretShape::Block {
                stack = stack.with_overlay(
                    caret::caret_overlay(app, shape, x, cell, caret::CARET_HEIGHT),
                    vec2f(0.0, caret_top),
                );
            }
            if let Some(glyph) = glyph {
                stack = stack.with_overlay(
                    caret::caret_ink(app, x, cell, caret::CARET_HEIGHT, glyph),
                    vec2f(0.0, caret_top),
                );
            }
            if self.wrapping && self.wrap_width.is_finite() {
                // The row was measuring this run unconstrained, so a draft ran
                // past the field's edge. Handing the stack its own width is what
                // makes the run fold, and the caret above is placed on those
                // rows.
                row = row.with_child(
                    crate::elements::ConstrainedBox::new(stack.finish())
                        .with_max_width(self.wrap_width)
                        .finish(),
                );
            } else {
                row = row.with_child(stack.finish());
            }
        }
        self.root = Some(Container::new(row.finish()).finish());
    }

    /// The multi-line buffer: one row per line, the line's gutter in front of
    /// its text and the caret inside the line it sits on.
    ///
    /// Every row is built from the same pieces — a run-painted [`Code`] per
    /// segment, and the caret as a beam exactly one line box tall — so all the
    /// rows are one height and the text below the caret never moves as the
    /// caret moves.
    ///
    /// Only the rows [`TextArea::drawn_rows`] gives are built; the rest of the
    /// buffer is two spacers, so the content the host's region measures is still
    /// the whole buffer's.
    fn rebuild_multiline(&mut self, app: &AppContext) {
        // A multi-line field with nothing typed yet still shows its
        // placeholder, one muted line, exactly like the single-line input. The
        // real value (and every edit) stays empty.
        let showing_placeholder = self.value.is_empty() && !self.placeholder.is_empty();
        let display = if showing_placeholder {
            self.placeholder.clone()
        } else {
            (*self.value).clone()
        };
        if self.wrapping && self.wrap_width.is_finite() {
            self.rebuild_multiline_wrapped(app, &display, showing_placeholder);
            return;
        }
        let lines = display.matches('\n').count() + 1;
        let window = self.drawn_rows(lines);
        let mut column = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Start);
        // A buffer the region has scrolled entirely past builds no rows and
        // takes no pass over its text: one spacer gives the region its height.
        if window.is_empty() {
            column = column.with_child(row_spacer(lines, self.line_box()));
            self.root = Some(Container::new(column.finish()).finish());
            return;
        }
        let chars: Vec<char> = display.chars().collect();
        let caret = self.caret_index();
        let selection = self.selection();
        let plain = app.theme.color(if showing_placeholder {
            ColorToken::Muted
        } else {
            ColorToken::Text
        });
        if window.start > 0 {
            column = column.with_child(row_spacer(window.start, self.line_box()));
        }
        let mut start = 0usize;
        let mut index = 0usize;
        loop {
            let end = chars[start..]
                .iter()
                .position(|ch| *ch == '\n')
                .map(|at| start + at)
                .unwrap_or(chars.len());
            if index >= window.start && index < window.end {
                let line: String = chars[start..end].iter().collect();
                column = column
                    .with_child(self.line_row(app, index, &line, start, caret, &selection, plain));
            }
            index += 1;
            if end >= chars.len() {
                break;
            }
            start = end + 1;
        }
        if window.end < lines {
            column = column.with_child(row_spacer(lines - window.end, self.line_box()));
        }
        self.root = Some(Container::new(column.finish()).finish());
    }

    /// The wrapped multi-line buffer: each logical line is laid out as the
    /// visual rows that fit `wrap_width`, every row one line box tall. The
    /// line number sits in the first visual row; continuation rows draw a blank
    /// gutter of the same width so the code column stays aligned. Syntax runs
    /// and find/selection colours are sliced per visual row so the full line
    /// stays readable and coloured across the fold.
    fn rebuild_multiline_wrapped(
        &mut self,
        app: &AppContext,
        display: &str,
        showing_placeholder: bool,
    ) {
        let rows = wrapped_visual_rows(display, self.wrap_width, self.font_size);
        let total = rows.len();
        let window = self.drawn_rows(total);
        let mut column = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Start);
        if window.is_empty() {
            column = column.with_child(row_spacer(total, self.line_box()));
            self.root = Some(Container::new(column.finish()).finish());
            return;
        }
        let chars: Vec<char> = display.chars().collect();
        let caret = self.caret_index();
        let selection = self.selection();
        let plain = app.theme.color(if showing_placeholder {
            ColorToken::Muted
        } else {
            ColorToken::Text
        });
        if window.start > 0 {
            column = column.with_child(row_spacer(window.start, self.line_box()));
        }
        for row in &rows[window.clone()] {
            let line: String = chars[row.line_start..row.line_end].iter().collect();
            let line_runs = self.line_runs_for(row.line, &line, plain);
            let chunk_runs = slice_runs(&line_runs, row.start, row.end);
            let advances = line_advances(&chunk_runs, self.font_size, app.render_scale());
            let row_abs_start = row.line_start + row.start;
            let row_abs_end = row.line_start + row.end;
            let line_len = row.line_end - row.line_start;
            let selected = selection.as_ref().and_then(|selection| {
                let from = selection.start.max(row_abs_start);
                let to = selection.end.min(row_abs_end);
                (to > from).then(|| (from - row_abs_start)..(to - row_abs_start))
            });
            let caret_column = (self.focused
                && caret >= row_abs_start
                && (caret < row_abs_end || (caret == row_abs_end && row.end == line_len)))
                .then(|| (caret - row_abs_start).min(row.end - row.start));
            let gutter = (self.line_numbers > 0).then(|| {
                let label = if row.first {
                    format!(
                        "{:>width$} ",
                        row.line + 1,
                        width = self.line_numbers
                    )
                } else {
                    format!("{:>width$} ", "", width = self.line_numbers)
                };
                vec![TextSpan::plain(label).with_color(app.theme.color(ColorToken::Muted))]
            });
            column = column.with_child(self.assemble_row(
                app,
                gutter,
                chunk_runs,
                &advances,
                selected,
                caret_column,
            ));
        }
        if window.end < total {
            column = column.with_child(row_spacer(total - window.end, self.line_box()));
        }
        self.root = Some(Container::new(column.finish()).finish());
    }

    /// Build one row's gutter, selection underlay, syntax runs and caret from
    /// already-resolved advances and local column ranges.
    #[allow(clippy::too_many_arguments)]
    fn assemble_row(
        &self,
        app: &AppContext,
        gutter: Option<Vec<TextSpan>>,
        runs: Vec<TextSpan>,
        advances: &[f32],
        selected: Option<std::ops::Range<usize>>,
        caret_column: Option<usize>,
    ) -> Box<dyn Element> {
        let mut row = Flex::row().with_cross_axis_alignment(CrossAxisAlignment::Start);
        if let Some(gutter) = gutter {
            row = row.with_child(runs_code(self.font_size, self.line_height, gutter));
        }

        let mut children: Vec<Box<dyn Element>> = Vec::new();
        if let Some(range) = &selected {
            let left: f32 = advances[..range.start.min(advances.len())].iter().sum();
            let right: f32 = advances[..range.end.min(advances.len())].iter().sum();
            children.push(
                SelectionUnderlay::new(
                    left,
                    right,
                    self.line_box(),
                    app.theme.color(ColorToken::Selected),
                )
                .finish(),
            );
        }
        let mut caret = caret_column.map(|column| {
            let shape = self.caret_shape();
            let x: f32 = advances[..column.min(advances.len())].iter().sum();
            let cell = caret_cell(
                shape,
                advances,
                column,
                (mono_advance(self.font_size * app.render_scale(), FontWeight::Regular)
                    / app.render_scale())
                .ceil()
                .max(1.0),
            );
            let glyph = run_char(&runs, column).and_then(|(ch, weight, italic)| {
                block_glyph(
                    shape,
                    Some(ch),
                    self.font_size,
                    FontFamily::Mono,
                    weight,
                    italic,
                )
            });
            let ink = glyph.map(|glyph| caret::caret_ink(app, x, cell, self.line_box(), glyph));
            (
                shape,
                caret::caret_overlay(app, shape, x, cell, self.line_box()),
                ink,
            )
        });
        let line_view = match caret.take() {
            Some((CaretShape::Block, fill, ink)) => {
                children.push(fill);
                children.push(runs_code(self.font_size, self.line_height, runs));
                if let Some(ink) = ink {
                    children.push(ink);
                }
                Stack::new().with_children(children)
            }
            other => {
                children.push(runs_code(self.font_size, self.line_height, runs));
                match other {
                    Some((_, overlay, _)) => Stack::new()
                        .with_children(children)
                        .with_overlay(overlay, vec2f(0.0, 0.0)),
                    None => Stack::new().with_children(children),
                }
            }
        };
        row = row.with_child(line_view.finish());
        row.finish()
    }

    /// The rows of the buffer this frame lays out.
    ///
    /// Every line of a multi-line buffer is an element of the frame and the tree
    /// is rebuilt every frame, so a buffer that draws all of itself lays out
    /// every line of it on every frame, whatever changed — a two-thousand-line
    /// file costs a two-thousand-row layout per frame to show forty of them.
    /// When the host put the field in a scroll region ([`Self::with_scroll_state`]),
    /// the region's own viewport bounds the window; without one the whole buffer
    /// is the window.
    ///
    /// The rows outside it are not dropped: [`Self::rebuild_multiline`] stands
    /// them in as spacers of the same height, so the offset the host keeps still
    /// means the same line and the scroll range is still the whole buffer's.
    fn drawn_rows(&self, lines: usize) -> std::ops::Range<usize> {
        let Some(scroll) = self.scroll.as_ref() else {
            return 0..lines;
        };
        let (outer, viewport) = {
            let scroll = scroll.borrow();
            (scroll.offset(), scroll.viewport())
        };
        let line_box = self.line_box();
        // A stacked buffer that is entirely outside the region's window lays
        // out no rows at all. Without this, every file below the viewport would
        // still draw its own screenful; with it, the list costs the files in
        // view. The rows it stands in still give the region the file's full
        // height, so the scroll range is unchanged.
        if viewport > 0.0
            && (self.scroll_bias >= outer + viewport
                || self.scroll_bias + lines as f32 * line_box <= outer)
        {
            return 0..0;
        }
        let offset = (outer - self.scroll_bias).max(0.0);
        let first = ((offset / line_box).floor().max(0.0) as usize).min(lines.saturating_sub(1));
        let rows = if viewport > 0.0 {
            (viewport / line_box).ceil() as usize
        } else {
            FIRST_FRAME_ROWS
        };
        first..(first + rows + WINDOW_SLACK).min(lines)
    }

    /// Bring the row the caret sits on into the field's own viewport, when the
    /// host put the field in a scroll region.
    ///
    /// Called when the caret moves rather than on every frame: a buffer scrolled
    /// by hand must not be pulled back to a caret the user left behind. A caret
    /// already inside the window is left where it is, so a move within the pane
    /// scrolls nothing.
    fn reveal_caret(&self) {
        let Some(scroll) = self.scroll.as_ref() else {
            return;
        };
        let (offset, viewport) = {
            let scroll = scroll.borrow();
            (
                (scroll.offset() - self.scroll_bias).max(0.0),
                scroll.viewport(),
            )
        };
        if viewport <= 0.0 {
            return;
        }
        let line_box = self.line_box();
        let caret = self.caret_index();
        let line = if self.wrapping && self.wrap_width.is_finite() {
            let rows = wrapped_visual_rows(&self.value, self.wrap_width, self.font_size);
            rows.iter()
                .rposition(|row| {
                    let start = row.line_start + row.start;
                    let end = row.line_start + row.end;
                    let line_len = row.line_end - row.line_start;
                    caret >= start && (caret < end || (caret == end && row.end == line_len))
                })
                .or_else(|| {
                    rows.iter()
                        .rposition(|row| caret >= row.line_start && caret <= row.line_end)
                })
                .unwrap_or(0)
        } else {
            self.value
                .chars()
                .take(caret)
                .filter(|ch| *ch == '\n')
                .count()
        };
        let first = (offset / line_box).floor().max(0.0) as usize;
        let rows = (viewport / line_box).ceil() as usize;
        let target = if line < first {
            line as f32 * line_box
        } else if line >= first + rows {
            (line + 1) as f32 * line_box - viewport
        } else {
            return;
        };
        // The region's own offset counts from the start of its content, which
        // is this buffer's top minus its bias.
        scroll
            .borrow_mut()
            .scroll_by(target + self.scroll_bias - offset);
    }

    /// One line of the buffer: the padded line number, the line's runs drawn
    /// whole, a selection painted under it and the caret over it.
    #[allow(clippy::too_many_arguments)]
    fn line_row(
        &self,
        app: &AppContext,
        index: usize,
        line: &str,
        start: usize,
        caret: usize,
        selection: &Option<std::ops::Range<usize>>,
        plain: ColorU,
    ) -> Box<dyn Element> {
        let length = line.chars().count();
        let caret_column =
            (self.focused && caret >= start && caret <= start + length).then(|| caret - start);
        let selected = selection.as_ref().and_then(|selection| {
            let from = selection.start.max(start);
            let to = selection.end.min(start + length);
            (to > from).then(|| (from - start)..(to - start))
        });
        let runs = self.line_runs_for(index, line, plain);
        let scale = app.render_scale();
        let advances = line_advances(&runs, self.font_size, scale);
        let gutter = (self.line_numbers > 0).then(|| {
            vec![TextSpan::plain(format!(
                "{:>width$} ",
                index + 1,
                width = self.line_numbers
            ))
            .with_color(app.theme.color(ColorToken::Muted))]
        });
        self.assemble_row(app, gutter, runs, &advances, selected, caret_column)
    }

    /// The caret shape this field draws: modal editing's own shape, or the
    /// block that covers the character the insertion point sits before.
    fn caret_shape(&self) -> CaretShape {
        match self.vim.as_ref() {
            Some(vim) => caret_shape(vim.borrow().mode()),
            None => CaretShape::Block,
        }
    }

    /// One line's height: what every row of a multi-line buffer is drawn at,
    /// the caret's own row included.
    fn line_box(&self) -> f32 {
        (self.font_size * self.line_height).ceil()
    }

    /// The runs the line `index` of the buffer is drawn from: the run set the
    /// host still maps to it when that set spells the line, or one plain run.
    fn line_runs_for(&self, index: usize, line: &str, plain: ColorU) -> Vec<TextSpan> {
        let runs = self.line_runs.as_ref().and_then(|runs| {
            let source = runs.sources.get(index).copied().flatten()?;
            let runs = runs.lines.get(source)?;
            runs_spell(runs, line).then(|| runs.clone())
        });
        runs.unwrap_or_else(|| vec![TextSpan::plain(line.to_string()).with_color(plain)])
    }

    /// The selection the buffer holds: from the anchor to the caret, or `None`
    /// when nothing is selected.
    fn selection(&self) -> Option<std::ops::Range<usize>> {
        let anchor = (*self.anchor.as_ref()?.borrow())?;
        let caret = self.caret_index();
        let (start, end) = if anchor <= caret {
            (anchor, caret)
        } else {
            (caret, anchor)
        };
        (start != end).then_some(start..end)
    }

    /// Move the insertion point, starting a selection when `extend` is set —
    /// from where the caret was when the first `Shift`+arrow arrived — and
    /// dropping the selection when it is not.
    fn move_caret(&mut self, index: usize, extend: bool) {
        if let Some(anchor) = self.anchor.as_ref() {
            if extend {
                if anchor.borrow().is_none() {
                    *anchor.borrow_mut() = Some(self.caret_index());
                }
            } else {
                *anchor.borrow_mut() = None;
            }
        }
        self.set_caret_index(index);
    }

    /// The index one line up or down from the caret, keeping the column it sits
    /// in where the line it lands on is long enough.
    fn vertical_index(&self, chars: &[char], caret: usize, up: bool) -> usize {
        let (start, end) = line_bounds(chars, caret);
        let column = caret - start;
        if up {
            if start == 0 {
                return caret;
            }
            let (previous_start, previous_end) = line_bounds(chars, start - 1);
            return (previous_start + column).min(previous_end);
        }
        if end >= chars.len() {
            return caret;
        }
        let next_start = end + 1;
        let (_, next_end) = line_bounds(chars, next_start);
        (next_start + column).min(next_end)
    }

    /// One key against a multi-line buffer: `None` when the key is not the
    /// field's at all, otherwise whether it changed the text (a move reports
    /// `false`). A key the field does not model is left to the rest of the app,
    /// so a pane never swallows a shortcut it does not answer.
    fn multiline_key(&mut self, key: &str, modifiers: &ModifiersState) -> Option<bool> {
        let chars: Vec<char> = self.value.chars().collect();
        let caret = self.caret_index();
        let extend = modifiers.shift;
        match key {
            "ArrowLeft" => {
                let index = match self.selection() {
                    Some(range) if !extend => range.start,
                    _ => caret.saturating_sub(1),
                };
                self.move_caret(index, extend);
                Some(false)
            }
            "ArrowRight" => {
                let index = match self.selection() {
                    Some(range) if !extend => range.end,
                    _ => (caret + 1).min(chars.len()),
                };
                self.move_caret(index, extend);
                Some(false)
            }
            "ArrowUp" | "ArrowDown" => {
                let index = self.vertical_index(&chars, caret, key == "ArrowUp");
                self.move_caret(index, extend);
                Some(false)
            }
            "Home" => {
                let (start, _) = line_bounds(&chars, caret);
                self.move_caret(start, extend);
                Some(false)
            }
            "End" => {
                let (_, end) = line_bounds(&chars, caret);
                self.move_caret(end, extend);
                Some(false)
            }
            "Backspace" => {
                if self.replace_selection() {
                    return Some(true);
                }
                if caret == 0 {
                    return Some(false);
                }
                remove_char(Rc::make_mut(&mut self.value), caret - 1);
                self.set_caret_index(caret - 1);
                Some(true)
            }
            "Delete" => {
                if self.replace_selection() {
                    return Some(true);
                }
                if caret >= chars.len() {
                    return Some(false);
                }
                remove_char(Rc::make_mut(&mut self.value), caret);
                Some(true)
            }
            "Enter" => {
                // 436: Shift+Enter is always a newline, even when the host
                // wired a submit callback.
                if !modifiers.shift {
                    if let Some(cb) = self.on_submit.as_ref() {
                        (cb.borrow_mut())(*modifiers);
                        return Some(false);
                    }
                }
                self.replace_selection();
                let caret = self.caret_index();
                insert_char(Rc::make_mut(&mut self.value), caret, '\n');
                self.set_caret_index(caret + 1);
                Some(true)
            }
            _ => {
                // A chord is a shortcut the buffer does not model. Ctrl+Alt is
                // AltGr on Windows/Linux layouts: its character is printable
                // text, not a chord, so it takes the text path.
                let command = modifiers.command
                    || (modifiers.ctrl && !(modifiers.alt && !modifiers.command));
                if command {
                    return None;
                }
                let text = printable_key_text(key)?;
                self.replace_selection();
                let caret = self.caret_index();
                insert_str(Rc::make_mut(&mut self.value), caret, text);
                self.set_caret_index(caret + text.chars().count());
                Some(true)
            }
        }
    }

    /// Replace the selected characters with nothing, leaving the caret where
    /// the selection began — what typing over a selection and a Backspace or
    /// Delete on one both mean. Reports whether there was a selection.
    fn replace_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            return false;
        };
        remove_range(Rc::make_mut(&mut self.value), range.start, range.end);
        self.move_caret(range.start, false);
        true
    }

    /// The character index a press at `position` falls on in a multi-line
    /// buffer: the line the press is in, then the character boundary nearest it
    /// in that line. A press past the end of a line puts the caret at its end.
    fn index_at_point(&self, position: Vector2F, left: f32, top: f32, scale: f32) -> usize {
        let row = (((position.y - top) / self.line_box()).floor().max(0.0)) as usize;
        if self.wrapping && self.wrap_width.is_finite() {
            let rows = wrapped_visual_rows(&self.value, self.wrap_width, self.font_size);
            if rows.is_empty() {
                return 0;
            }
            let row = row.min(rows.len() - 1);
            let wrapped = rows[row];
            let chars: Vec<char> = self.value.chars().collect();
            let line: String = chars[wrapped.line_start..wrapped.line_end]
                .iter()
                .collect();
            let chunk: String = line
                .chars()
                .skip(wrapped.start)
                .take(wrapped.end - wrapped.start)
                .collect();
            let offset = position.x - left - self.gutter_width();
            let column = index_in(&chunk, offset, self.font_size, FontFamily::Mono, scale)
                .min(wrapped.end - wrapped.start);
            return wrapped.line_start + wrapped.start + column;
        }
        let chars: Vec<char> = self.value.chars().collect();
        let mut start = 0usize;
        for _ in 0..row {
            match chars[start..].iter().position(|ch| *ch == '\n') {
                Some(at) => start = start + at + 1,
                // Past the last line: the press stays on it.
                None => break,
            }
        }
        let end = chars[start..]
            .iter()
            .position(|ch| *ch == '\n')
            .map(|at| start + at)
            .unwrap_or(chars.len());
        let line: String = chars[start..end].iter().collect();
        let offset = position.x - left - self.gutter_width();
        start + index_in(&line, offset, self.font_size, FontFamily::Mono, scale).min(end - start)
    }

    /// The width a multi-line row's line-number gutter takes, which is what a
    /// press on that row steps over before it reaches the text.
    fn gutter_width(&self) -> f32 {
        if self.line_numbers == 0 {
            return 0.0;
        }
        measure_text_family(
            &format!("{:>width$} ", 0, width = self.line_numbers),
            self.font_size,
            self.line_height,
            f32::INFINITY,
            FontWeight::Regular,
            FontFamily::Mono,
            false,
        )
        .x
    }

    /// The insertion point, clamped to the value's length.
    fn caret_index(&self) -> usize {
        let index = match self.caret.as_ref() {
            Some(caret) => *caret.borrow(),
            None => self.local_caret,
        };
        index.min(self.value.chars().count())
    }

    fn set_caret_index(&mut self, index: usize) {
        let index = index.min(self.value.chars().count());
        match self.caret.as_ref() {
            Some(caret) => *caret.borrow_mut() = index,
            None => self.local_caret = index,
        }
    }

    /// The character index the pointer at `position` names, read against the
    /// field's own bounds: the character boundary nearest it on the row it
    /// reaches. A pointer past the field still names the nearest character, so
    /// a drag that leaves the bar keeps selecting.
    fn index_for_position(&self, position: Vector2F, bounds: RectF, scale: f32) -> usize {
        if self.multiline {
            self.index_at_point(position, bounds.min_x(), bounds.min_y(), scale)
        } else if self.wrapping {
            self.index_at_folded_point(
                position.x - bounds.min_x(),
                position.y - bounds.min_y(),
                scale,
            )
        } else {
            self.index_at_offset(position.x - bounds.min_x(), scale)
        }
    }

    /// The character index a press `offset` pixels from the field's left edge
    /// falls on: the character boundary nearest the press, measured at the very
    /// size the text is drawn at. A press past the end of the line puts the beam
    /// at the end, where the next character typed joins on.
    fn index_at_offset(&self, offset: f32, scale: f32) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        index_in(
            &self.display(),
            offset,
            self.font_size,
            FontFamily::System,
            scale,
        )
        .min(self.value.chars().count())
    }

    /// The character index a press on a folded one-line field falls on: the row
    /// the pointer's height reaches, and the character boundary nearest its
    /// column on that row.
    fn index_at_folded_point(&self, x: f32, y: f32, scale: f32) -> usize {
        let display = self.display();
        if display.is_empty() {
            return 0;
        }
        let lines = text_lines(
            &display,
            self.font_size,
            self.line_height,
            self.wrap_width,
            scale,
        );
        let row = lines.iter().rposition(|line| y >= line.top).unwrap_or(0);
        if row >= lines.len() {
            return 0;
        }
        let starts = row_starts(&lines, &display);
        let start = starts.get(row).copied().unwrap_or(0);
        let row_text: String = row_chars(&starts, row, &display).into_iter().collect();
        let column = index_in(&row_text, x, self.font_size, FontFamily::System, scale);
        (start + column).min(self.value.chars().count())
    }

    /// Hand one key to the modal engine, writing its buffer back when the engine
    /// moved the insertion point or edited the text. The engine owns the mode
    /// and the registers; the field owns the text and the caret.
    fn vim_key(
        &mut self,
        vim: &Rc<RefCell<VimState>>,
        key: &str,
        modifiers: &ModifiersState,
    ) -> VimOutcome {
        let mut buffer = VimBuffer::new((*self.value).clone(), self.caret_index());
        // The clipboard handle is cloned out of `self` first: the engine holds
        // it across the call, and the field's own value/caret are written back
        // right after.
        let clipboard = self.clipboard.clone();
        let mut clipboard_borrow: Option<std::cell::RefMut<'_, dyn Clipboard>> =
            match clipboard.as_ref() {
                Some(cell) => Some(cell.borrow_mut()),
                None => None,
            };
        let outcome = match clipboard_borrow.as_mut() {
            Some(clip) => vim
                .borrow_mut()
                .handle(key, modifiers, &mut buffer, Some(&mut **clip)),
            None => vim.borrow_mut().handle(key, modifiers, &mut buffer, None),
        };
        match outcome {
            VimOutcome::Moved => self.set_caret_index(buffer.caret),
            VimOutcome::Edited => {
                self.value = Rc::new(buffer.text);
                self.set_caret_index(buffer.caret);
            }
            VimOutcome::Passthrough | VimOutcome::Consumed => {}
        }
        self.reveal_caret();
        outcome
    }

    /// One clipboard chord, when the host gave the field a system clipboard:
    /// `C` copies the selection, `X` cuts it, `V` pastes at the beam and `A`
    /// selects the whole value. Reports whether the value changed; `None` is a
    /// key the field does not answer, which the app keeps.
    fn clipboard_key(&mut self, key: &str) -> Option<bool> {
        let cell = self.clipboard.clone()?;
        match key.to_ascii_lowercase().as_str() {
            "c" => {
                if let Some(range) = self.selection() {
                    let text = text_range(&self.value, range);
                    if !text.is_empty() {
                        cell.borrow_mut().write(&text);
                    }
                }
                Some(false)
            }
            "x" => {
                let Some(range) = self.selection() else {
                    return Some(false);
                };
                let text = text_range(&self.value, range.clone());
                if !text.is_empty() {
                    cell.borrow_mut().write(&text);
                }
                remove_range(Rc::make_mut(&mut self.value), range.start, range.end);
                self.move_caret(range.start, false);
                Some(true)
            }
            "v" => {
                let Some(mut text) = cell.borrow_mut().read() else {
                    return Some(false);
                };
                // A one-line field keeps one line: the draft is a single prompt,
                // and a newline in it would submit the message.
                if !self.multiline {
                    text = text.replace(['\n', '\r'], " ");
                }
                if text.is_empty() {
                    return Some(false);
                }
                self.replace_selection();
                let caret = self.caret_index();
                insert_str(Rc::make_mut(&mut self.value), caret, &text);
                self.set_caret_index(caret + text.chars().count());
                Some(true)
            }
            "a" => {
                let len = self.value.chars().count();
                if let Some(anchor) = self.anchor.as_ref() {
                    *anchor.borrow_mut() = Some(0);
                }
                self.set_caret_index(len);
                Some(false)
            }
            _ => None,
        }
    }
}

/// The room `rows` rows take in a windowed buffer without any of them being laid
/// out: what a line the buffer is not drawing stands in as, so the content its
/// scroll region measures is still the whole buffer's height.
fn row_spacer(rows: usize, line_box: f32) -> Box<dyn Element> {
    Empty::new()
        .with_size(vec2f(0.0, rows as f32 * line_box))
        .finish()
}

/// The caret shape a vim mode draws: a block over the character the insertion
/// point sits before while typing or reading, and an underline for replace.
/// The block covers the character it is in front of, so the caret always names
/// the next character the way the reference's editor cursor does.
fn caret_shape(mode: crate::vim::VimMode) -> CaretShape {
    use crate::vim::VimMode;
    match mode {
        VimMode::Insert | VimMode::Normal | VimMode::Visual(_) => CaretShape::Block,
        VimMode::Replace => CaretShape::Underline,
    }
}

/// The byte offset of the `index`-th character, or the end of the string.
fn char_offset(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(offset, _)| offset)
}

/// The characters of `text` before its `index`-th one.
#[cfg(test)]
fn text_prefix(text: &str, index: usize) -> &str {
    &text[..char_offset(text, index)]
}

/// The width of the cell a caret covers the character after it with.
///
/// A block and an underline take the covered character's own advance, from the
/// same pass over the line the text is drawn from, so the cell is exactly the
/// room that character occupies. At the end of the line — and over a control
/// character, which the row gives no cell — the cell is `fallback` wide: a
/// fixed slot in the rich input, one mono cell in a document row.
fn caret_cell(shape: CaretShape, advances: &[f32], at: usize, fallback: f32) -> f32 {
    if shape == CaretShape::Bar {
        return 0.0;
    }
    advances
        .get(at)
        .copied()
        .filter(|advance| *advance > 0.0)
        .unwrap_or(fallback)
}

/// The character a block caret redraws inverted, when the caret is a block and
/// the cell covers a glyph with ink.
///
/// A space, a tab and a control character have no ink to invert, so redrawing
/// them would buy no colour and cost a run: the cell stays a plain fill. The
/// face is the one the row draws the character in, so the redrawn glyph lands
/// back on its own slot — a fresh run of its own is anchored on that slot now,
/// which is what makes the redraw safe.
fn block_glyph(
    shape: CaretShape,
    ch: Option<char>,
    font_size: f32,
    family: FontFamily,
    weight: FontWeight,
    italic: bool,
) -> Option<caret::CaretGlyph> {
    if shape != CaretShape::Block {
        return None;
    }
    ch.filter(|ch| !ch.is_whitespace() && !ch.is_control())
        .map(|ch| caret::CaretGlyph {
            ch,
            family,
            size: font_size,
            weight,
            italic,
        })
}

/// The character of a row drawn from `runs` at `column`, with the weight and
/// italic of the run it belongs to. The family is the row's own: [`Code`] draws
/// every run in the mono face, whatever family its span names.
fn run_char(runs: &[TextSpan], column: usize) -> Option<(char, FontWeight, bool)> {
    let mut start = 0usize;
    for run in runs {
        let end = start + run.text.chars().count();
        if column < end {
            return run
                .text
                .chars()
                .nth(column - start)
                .map(|ch| (ch, run.weight, run.italic));
        }
        start = end;
    }
    None
}

/// A selection painted under an intact run of text: one rectangle, from the
/// column the selection starts at to the column it ends before.
struct SelectionUnderlay {
    left: f32,
    right: f32,
    top: f32,
    height: f32,
    color: ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl SelectionUnderlay {
    fn new(left: f32, right: f32, height: f32, color: ColorU) -> Self {
        Self {
            left,
            right,
            top: 0.0,
            height,
            color,
            size: None,
            origin: None,
        }
    }

    /// The row this run sits on, for a value drawn over several wrapped rows:
    /// the selection is one rectangle per row.
    fn with_top(mut self, top: f32) -> Self {
        self.top = top;
        self
    }
}

impl Element for SelectionUnderlay {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.right.max(0.0), self.height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let width = self.right - self.left;
        if width > 0.0 {
            renderer.fill_rect(
                rectf(
                    origin.x + self.left,
                    origin.y + self.top,
                    width,
                    self.height,
                ),
                self.color,
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// Where the pen is after `text`: how far past its own origin the character
/// drawn next starts.
///
/// The sum of the glyph advances is the position the renderer's own layout
/// gives that character, including a prefix that ends in whitespace: a run
/// reports the extent of its ink, which has no room for a trailing space, so a
/// caret placed by the ink would sit on the space instead of after it.
#[cfg(test)]
fn pen_width(text: &str) -> f32 {
    advance_width(
        text,
        TEXT_FONT_SIZE,
        FontWeight::Regular,
        FontFamily::System,
        false,
    )
}

fn insert_char(text: &mut String, index: usize, ch: char) {
    let offset = char_offset(text, index);
    text.insert(offset, ch);
}

/// Remove the character that begins at `index`, if there is one.
fn remove_char(text: &mut String, index: usize) {
    let offset = char_offset(text, index);
    if let Some(ch) = text[offset..].chars().next() {
        text.replace_range(offset..offset + ch.len_utf8(), "");
    }
}

/// Remove the characters `start..end` from `text`.
fn remove_range(text: &mut String, start: usize, end: usize) {
    if end <= start {
        return;
    }
    let from = char_offset(text, start);
    let to = char_offset(text, end);
    text.replace_range(from..to, "");
}

/// The characters `start..end` of `text`, as their own string — what a copy or
/// a cut carries to the clipboard.
fn text_range(text: &str, range: std::ops::Range<usize>) -> String {
    let from = char_offset(text, range.start);
    let to = char_offset(text, range.end);
    text[from..to].to_string()
}

/// Insert a whole string at the `index`-th character, which is what a paste
/// adds at the beam.
fn insert_str(text: &mut String, index: usize, insert: &str) {
    let offset = char_offset(text, index);
    text.insert_str(offset, insert);
}

/// The characters of the line the `index`-th character sits in: where the line
/// starts, and the index of the `\n` that ends it (or the end of the buffer).
fn line_bounds(chars: &[char], index: usize) -> (usize, usize) {
    let index = index.min(chars.len());
    let start = chars[..index]
        .iter()
        .rposition(|ch| *ch == '\n')
        .map(|at| at + 1)
        .unwrap_or(0);
    let end = chars[index..]
        .iter()
        .position(|ch| *ch == '\n')
        .map(|at| index + at)
        .unwrap_or(chars.len());
    (start, end)
}

/// The character index in `line` that a pointer `offset` pixels from its start
/// is nearest to. A press past the end of the line puts the index at the end,
/// where the next character typed joins on.
fn index_in(line: &str, offset: f32, font_size: f32, family: FontFamily, scale: f32) -> usize {
    if line.is_empty() || offset <= 0.0 {
        return 0;
    }
    let mut nearest = (0usize, offset.abs());
    let mut boundary = String::new();
    for (index, ch) in line.chars().enumerate() {
        boundary.push(ch);
        // The pen after the prefix, not its ink extent: a prefix ending in a
        // space has no extra ink, and its boundary still has to advance. The
        // prefix is measured at the size the renderer rasterizes it at and
        // divided back, so the boundary is the physical glyph boundary the
        // click sees, not the 1x approximation.
        let end = advance_width(
            &boundary,
            font_size * scale,
            FontWeight::Regular,
            family,
            false,
        ) / scale;
        let distance = (end - offset).abs();
        if distance < nearest.1 {
            nearest = (index + 1, distance);
        }
        if end >= offset {
            break;
        }
    }
    nearest.0
}

/// Whether the runs spell exactly `line`. A run set belongs to the text it was
/// highlighted from, so a line the buffer has changed must not be drawn in the
/// colours of the line that used to be there.
fn runs_spell(runs: &[TextSpan], line: &str) -> bool {
    let mut rest = line;
    for run in runs {
        match rest.strip_prefix(run.text.as_str()) {
            Some(tail) => rest = tail,
            None => return false,
        }
    }
    // The highlighter drops a line ending; a CRLF buffer keeps the `\r` on the
    // line it splits, so the carriage return is not a mismatch.
    rest.is_empty() || rest == "\r"
}

/// The advance of every character of a line, in column order: where each
/// character's cell starts, measured from the line's own origin.
///
/// The renderer lays a run's glyphs out with `ceil` advances, so a character's
/// column starts at the sum of the advances of the characters before it. One
/// pass answers the caret, the selection and every other column of the line, so
/// they are all placed on the very advances the text is drawn with and none of
/// them can drift inside a word.
/// The characters wrapped row `row` covers in the value: its drawn text, the
/// whitespace a soft break folded on, and — on the last row — the spaces the
/// run leaves out at the end. Those characters still move the beam.
fn row_chars(starts: &[usize], row: usize, text: &str) -> Vec<char> {
    let chars: Vec<char> = text.chars().collect();
    let start = starts.get(row).copied().unwrap_or(0).min(chars.len());
    let end = starts
        .get(row + 1)
        .copied()
        .unwrap_or(chars.len())
        .min(chars.len());
    chars[start..end.max(start)].to_vec()
}

/// The visual lines a run breaks into at the device scale it is rasterized at.
///
/// The renderer passes `font_size * scale` and `max_width * scale` to fontdue,
/// so a 1x `wrapped_lines` answer can put more characters on a row than the
/// drawn run really does. The lines here are the drawn run's own, with their
/// tops and heights divided back into logical points for the caret and the
/// selection underlays. `scale` is the frame's device-pixel ratio.
fn text_lines(
    text: &str,
    font_size: f32,
    line_height: f32,
    max_width: f32,
    scale: f32,
) -> Vec<WrappedLine> {
    let mut lines = wrapped_lines(
        text,
        font_size * scale,
        line_height,
        max_width * scale,
        FontWeight::Regular,
        FontFamily::System,
        false,
    );
    if scale != 1.0 {
        for line in &mut lines {
            line.top /= scale;
            line.height /= scale;
        }
    }
    lines
}

fn char_advances(
    text: &str,
    font_size: f32,
    weight: FontWeight,
    family: FontFamily,
    italic: bool,
    scale: f32,
) -> Vec<f32> {
    let mut advances = Vec::with_capacity(text.chars().count());
    let mut buffer = [0u8; 4];
    for ch in text.chars() {
        // Per character, through the same face selection the run is drawn
        // with: a fallback glyph (an emoji, a CJK character) advances by its own
        // metric, which is not the cell of the primary face. A control
        // character — a tab, a carriage return — advances nothing, as it does
        // when the renderer lays the run out.
        //
        // The renderer rasterizes the run at `font_size * scale` and fontdue
        // rounds each glyph's advance up to a whole device pixel. Measuring at
        // the logical size sums `ceil(advance)` instead of
        // `ceil(advance * scale) / scale`, which is up to half a point early
        // per glyph: over a typed line the caret walks away from the text end.
        // Measuring at the physical size and dividing back puts the beam on
        // the glyph boundary the rasterizer really used.
        advances.push(if ch.is_control() {
            0.0
        } else {
            advance_width(
                ch.encode_utf8(&mut buffer),
                font_size * scale,
                weight,
                family,
                italic,
            ) / scale
        });
    }
    advances
}

/// The advance of every character of a highlighted line, in column order.
///
/// `Code` places each run by its own advance and lays the glyphs inside a run
/// out with `ceil` advances, so a character's column starts at the sum of the
/// advances of the characters before it, whatever run boundaries it crosses.
/// The selection and the caret are placed with that same sum.
fn line_advances(runs: &[TextSpan], font_size: f32, scale: f32) -> Vec<f32> {
    let mut advances = Vec::new();
    let last_run = runs.len().saturating_sub(1);
    for (index, run) in runs.iter().enumerate() {
        // `Code` paints every highlighted run in the mono face, whatever family
        // its span names. It places each run by its logical advance, so a run's
        // origin is the 1x pen; inside the run the renderer rasterizes at the
        // device scale and rounds each glyph up there.
        //
        // A caret at a run boundary belongs on the *next* run's origin, which
        // `Code` computed from the previous run's logical advance, so every run
        // but the line's last carries the difference between its logical width
        // and its physical pen on its last character. The last run ends the
        // line: there is no next origin, and its physical pen end is where the
        // drawn text really stops.
        let physical = char_advances(
            &run.text,
            font_size,
            run.weight,
            FontFamily::Mono,
            run.italic,
            scale,
        );
        let count = physical.len();
        let physical_sum: f32 = physical.iter().sum();
        advances.extend(physical);
        if index < last_run && count > 0 {
            let logical = advance_width(
                &run.text,
                font_size,
                run.weight,
                FontFamily::Mono,
                run.italic,
            );
            let last = advances.len() - 1;
            advances[last] += logical - physical_sum;
        }
    }
    advances
}

/// One row's piece of text, painted from the runs it is made of by the same
/// [`Code`] element the file pane draws its read-only lines with. Every row of
/// a multi-line buffer is built this way — the gutter, the plain lines and the
/// caret's own line — so all of them are exactly one line box tall.
fn runs_code(font_size: f32, line_height: f32, runs: Vec<TextSpan>) -> Box<dyn Element> {
    Code::new("")
        .with_font_size(font_size)
        .with_line_height(line_height)
        .with_highlighted_lines(vec![runs])
        .finish()
}

impl Default for TextArea {
    fn default() -> Self {
        Self::new()
    }
}

impl Element for TextArea {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // Rebuild every layout so externally-driven value/focus changes render.
        // The width comes first: the single-line drawing reads the wrap the
        // drawn run is about to make at this very width.
        if !self.multiline {
            self.wrap_width = constraint.max.x;
        } else if self.wrapping {
            self.wrap_width = if constraint.max.x.is_finite() {
                (constraint.max.x - self.gutter_width()).max(1.0)
            } else {
                f32::INFINITY
            };
        }
        self.rebuild(app);
        let mut inner_constraint = constraint;
        inner_constraint.min.y = inner_constraint.min.y.max(self.min_height);
        let mut size = self
            .root
            .as_mut()
            .unwrap()
            .layout(inner_constraint, ctx, app);
        // The root is transparent, so keep the reported/hit area at least the
        // requested minimum: the whole composer bar row stays clickable even
        // when the displayed text is empty.
        size.x = size.x.max(inner_constraint.min.x);
        size.y = size.y.max(inner_constraint.min.y);
        // When the field claims its line, the hit area is the whole bounded
        // width rather than the text extent, so a press to the right of the
        // text reaches the field and moves the beam to the end.
        if self.full_width && inner_constraint.max.x.is_finite() {
            size.x = size.x.max(inner_constraint.max.x);
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.root.as_mut().unwrap().paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        _ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        match event {
            DispatchedEvent::MouseDown { position, .. } => {
                if let Some(bounds) = self.bounds() {
                    if bounds.contains(PointF::new(position.x, position.y)) {
                        self.set_focused(true);
                        // The press moves the beam as well as the focus: the
                        // press is turned into the character boundary nearest
                        // it, so the beam lands under the pointer instead of
                        // staying where the last keystroke left it. A press
                        // drops whatever was selected.
                        let index = self.index_for_position(*position, bounds, app.render_scale());
                        self.move_caret(index, false);
                        // The press leaves the anchor where the beam landed:
                        // a drag that follows selects from here, and a press
                        // that moves nowhere selects nothing.
                        if let Some(anchor) = self.anchor.as_ref() {
                            *anchor.borrow_mut() = Some(index);
                        }
                        self.reveal_caret();
                        return true;
                    }
                    if self.blur_on_outside_click {
                        self.set_focused(false);
                    }
                    // A press somewhere else ends this field's selection, so
                    // a drag that crosses into the bar does not extend an old
                    // one.
                    if let Some(anchor) = self.anchor.as_ref() {
                        *anchor.borrow_mut() = None;
                    }
                }
                false
            }
            // With the button down, the pointer extends the selection to
            // whatever character sits under it, even when it runs past the
            // field's edge. The button's state lives on the app context
            // because this element is rebuilt every frame; the anchor the
            // press wrote is what says the press started here.
            DispatchedEvent::MouseMove { position } => {
                if !app.pointer_down.get() || !self.focused || self.anchor.is_none() {
                    return false;
                }
                let Some(bounds) = self.bounds() else {
                    return false;
                };
                let index = self.index_for_position(*position, bounds, app.render_scale());
                self.move_caret(index, true);
                self.reveal_caret();
                true
            }
            DispatchedEvent::KeyDown { key, modifiers } => {
                if !self.focused {
                    return false;
                }
                // The clipboard chords belong to the field while it has the
                // focus: a copy takes what is selected, a paste writes what the
                // system holds at the beam. A chord the field does not answer
                // stays a shortcut for the rest of the app.
                if (modifiers.command || modifiers.ctrl) && !modifiers.alt && !modifiers.shift {
                    if let Some(changed) = self.clipboard_key(key) {
                        self.reveal_caret();
                        if changed {
                            if let Some(cb) = self.on_change.as_ref() {
                                (cb.borrow_mut())((*self.value).clone());
                            }
                        }
                        return true;
                    }
                }
                if let Some(vim) = self.vim.clone() {
                    match self.vim_key(&vim, key, modifiers) {
                        VimOutcome::Passthrough => {}
                        VimOutcome::Consumed => return true,
                        VimOutcome::Moved => return true,
                        VimOutcome::Edited => {
                            if let Some(cb) = self.on_change.as_ref() {
                                (cb.borrow_mut())((*self.value).clone());
                            }
                            return true;
                        }
                    }
                }
                if self.multiline {
                    // A chorded key is a shortcut the buffer does not model:
                    // its own handling stops here, so the "s" of Cmd+S saves
                    // the file instead of being typed into it as well.
                    if (modifiers.command || modifiers.ctrl) && !modifiers.alt {
                        return false;
                    }
                    return match self.multiline_key(key, modifiers) {
                        Some(changed) => {
                            self.reveal_caret();
                            if changed {
                                if let Some(cb) = self.on_change.as_ref() {
                                    (cb.borrow_mut())((*self.value).clone());
                                }
                            }
                            true
                        }
                        None => false,
                    };
                }
                let caret = self.caret_index();
                let length = self.value.chars().count();
                // Shift with an arrow or Home/End starts a selection from where
                // the beam was, the way a one-line input selects; a press
                // without Shift drops it. A copy, a cut and a paste then work on
                // what is selected.
                let extend = modifiers.shift;
                match key.as_str() {
                    // Moving the beam changes nothing about the value, so it is
                    // consumed without reporting a change.
                    "ArrowLeft" => {
                        let index = match self.selection() {
                            Some(range) if !extend => range.start,
                            _ => caret.saturating_sub(1),
                        };
                        self.move_caret(index, extend);
                        return true;
                    }
                    "ArrowRight" => {
                        let index = match self.selection() {
                            Some(range) if !extend => range.end,
                            _ => (caret + 1).min(length),
                        };
                        self.move_caret(index, extend);
                        return true;
                    }
                    "Home" => {
                        self.move_caret(0, extend);
                        return true;
                    }
                    "End" => {
                        self.move_caret(length, extend);
                        return true;
                    }
                    "Backspace" => {
                        if !self.replace_selection() && caret > 0 {
                            remove_char(Rc::make_mut(&mut self.value), caret - 1);
                            self.set_caret_index(caret - 1);
                        }
                    }
                    "Delete" => {
                        if !self.replace_selection() && caret < length {
                            remove_char(Rc::make_mut(&mut self.value), caret);
                        }
                    }
                    "Enter" => {
                        let command_enter = modifiers.command || modifiers.ctrl;
                        let submits = if self.enter_submits {
                            !modifiers.shift
                        } else {
                            command_enter && !modifiers.shift
                        };
                        if submits {
                            if let Some(cb) = self.on_submit.as_ref() {
                                (cb.borrow_mut())(*modifiers);
                                return true;
                            }
                        }
                        insert_char(Rc::make_mut(&mut self.value), caret, '\n');
                        self.set_caret_index(caret + 1);
                    }
                    // One typed character — or a composed / IME / dead-key
                    // text run — is inserted where the beam is, not appended:
                    // a named key the editor does not model is left to the
                    // rest of the app.
                    _ => {
                        // A chorded key is a shortcut the field does not model:
                        // the "s" of Cmd+S saves the file instead of being
                        // typed into the line as well. Enter stays the
                        // field's: Cmd/Ctrl+Enter is a submit the host routes
                        // (a new conversation), and it must reach the arm
                        // above with its modifiers intact. Ctrl+Alt is AltGr
                        // on Windows/Linux layouts and produces printable text.
                        let command = modifiers.command
                            || (modifiers.ctrl && !(modifiers.alt && !modifiers.command));
                        if command {
                            return false;
                        }
                        let Some(text) = printable_key_text(key) else {
                            return false;
                        };
                        self.replace_selection();
                        let caret = self.caret_index();
                        insert_str(Rc::make_mut(&mut self.value), caret, text);
                        self.set_caret_index(caret + text.chars().count());
                    }
                }
                if let Some(cb) = self.on_change.as_ref() {
                    (cb.borrow_mut())((*self.value).clone());
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::vec2f;

    fn app() -> AppContext {
        AppContext::default()
    }

    #[test]
    fn enter_fires_submit_instead_of_newline() {
        let app = app();
        let submitted = Rc::new(RefCell::new(0));
        let submitted_clone = submitted.clone();
        let mut area = TextArea::new()
            .with_value("hello")
            .with_focused(true)
            .with_on_submit(move |_mods| *submitted_clone.borrow_mut() += 1);
        area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        let handled = area.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Enter".to_string(),
                modifiers: Default::default(),
            },
            &mut event_ctx,
            &app,
        );
        assert!(handled, "Enter should be handled when focused");
        assert_eq!(*submitted.borrow(), 1, "submit callback should fire");
        assert_eq!(
            area.value(),
            "hello",
            "Enter should not insert a newline when submitting"
        );
    }

    /// A placeholder is a guide, not text: the beam leads it, and the first
    /// character the user types opens the line at the start.
    #[test]
    fn the_beam_leads_a_placeholder_and_typing_starts_the_line() {
        let app = app();
        let mut area = TextArea::new()
            .with_placeholder("Ask anything...")
            .with_focused(true);
        area.layout(
            SizeConstraint::loose(Vector2F::new(300.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        for key in ["l", "s"] {
            area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: Default::default(),
                },
                &mut event_ctx,
                &app,
            );
        }
        assert_eq!(
            area.value(),
            "ls",
            "the guide never becomes part of the value the user typed"
        );
    }

    /// The beam is a position in the value, not a mark at its end: the arrow
    /// keys move it and the next character lands where it sits.
    #[test]
    fn the_beam_moves_with_the_arrows_and_typing_lands_where_it_sits() {
        let app = app();
        let caret = Rc::new(RefCell::new(0));
        let mut area = TextArea::new()
            .with_value("abcd")
            .with_focused(true)
            .with_caret(caret.clone());
        let mut event_ctx = EventContext::default();
        let mut press = |area: &mut TextArea, key: &str| {
            area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: Default::default(),
                },
                &mut event_ctx,
                &app,
            )
        };

        // The beam starts where the host left it, then walks left twice.
        press(&mut area, "End");
        assert_eq!(*caret.borrow(), 4, "End puts the beam after the value");
        press(&mut area, "ArrowLeft");
        press(&mut area, "ArrowLeft");
        assert_eq!(*caret.borrow(), 2, "two lefts move the beam two places");
        press(&mut area, "X");
        assert_eq!(
            area.value(),
            "abXcd",
            "the character lands where the beam sits, not at the end"
        );
        assert_eq!(
            *caret.borrow(),
            3,
            "the beam advances over what it inserted"
        );

        // Backspace takes the character before the beam, not the last one.
        press(&mut area, "Home");
        press(&mut area, "ArrowRight");
        press(&mut area, "Backspace");
        assert_eq!(area.value(), "bXcd", "Backspace deletes behind the beam");
        assert_eq!(*caret.borrow(), 0, "and the beam stays at the start");
    }

    #[test]
    fn mouse_down_fires_focus_change() {
        let app = app();
        let focus_changes = Rc::new(RefCell::new(Vec::new()));
        let changes_clone = focus_changes.clone();
        // The textarea is transparent, so the clickable area is the text
        // extent; a placeholder gives it a real hit box at (10, 10).
        let mut area = TextArea::new()
            .with_placeholder("Type a message")
            .with_on_focus_change(move |focused| {
                changes_clone.borrow_mut().push(focused);
            });
        area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        area.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(10.0, 10.0),
                button: 0,
            },
            &mut event_ctx,
            &app,
        );
        assert_eq!(
            *focus_changes.borrow(),
            vec![true],
            "clicking inside should report gaining focus"
        );

        area.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(500.0, 500.0),
                button: 0,
            },
            &mut event_ctx,
            &app,
        );
        assert_eq!(
            *focus_changes.borrow(),
            vec![true, false],
            "clicking outside should report losing focus"
        );
    }

    /// With vim on, Escape leaves insert mode and the next key is a command the
    /// engine runs on the field's own text; `u` puts the edit back.
    #[test]
    fn vim_commands_edit_the_field_and_undo_restores_it() {
        let app = app();
        let vim = Rc::new(RefCell::new(VimState::new()));
        let mut area = TextArea::new()
            .with_value("abc")
            .with_focused(true)
            .with_vim(vim.clone());
        area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut event_ctx = EventContext::default();
        let mut press = |area: &mut TextArea, key: &str| {
            area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: Default::default(),
                },
                &mut event_ctx,
                &app,
            )
        };

        press(&mut area, "Escape");
        assert_eq!(
            vim.borrow().mode(),
            crate::vim::VimMode::Normal,
            "Escape leaves insert mode"
        );
        assert_eq!(vim.borrow().selection(0, 3), None);

        press(&mut area, "x");
        assert_eq!(
            area.value(),
            "bc",
            "x deletes the character under the caret"
        );
        press(&mut area, "u");
        assert_eq!(area.value(), "abc", "u puts the deleted character back");
    }

    /// The field's own keys still work with vim on: an arrow in insert mode is
    /// the engine's passthrough, and the plain caret handling moves the beam.
    #[test]
    fn arrows_still_move_the_caret_with_vim_on() {
        let app = app();
        let vim = Rc::new(RefCell::new(VimState::new()));
        let caret = Rc::new(RefCell::new(3));
        let mut area = TextArea::new()
            .with_value("abc")
            .with_focused(true)
            .with_caret(caret.clone())
            .with_vim(vim);
        area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut event_ctx = EventContext::default();
        let handled = area.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "ArrowLeft".to_string(),
                modifiers: Default::default(),
            },
            &mut event_ctx,
            &app,
        );
        assert!(handled, "the arrow is still the field's key");
        assert_eq!(*caret.borrow(), 2, "insert mode keeps the plain arrow move");
    }

    /// A visual selection is the engine's, and the field renders it: the layout
    /// must accept the highlighted run without dropping a character.
    #[test]
    fn a_visual_selection_renders_without_losing_text() {
        let app = app();
        let vim = Rc::new(RefCell::new(VimState::new()));
        let mut area = TextArea::new()
            .with_value("hello")
            .with_focused(true)
            .with_vim(vim.clone());
        let mut event_ctx = EventContext::default();
        let mut press = |area: &mut TextArea, key: &str| {
            area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: Default::default(),
                },
                &mut event_ctx,
                &app,
            )
        };
        press(&mut area, "Escape");
        press(&mut area, "v");
        press(&mut area, "l");
        press(&mut area, "l");
        assert!(
            vim.borrow().selection(2, 5).is_some(),
            "the selection covers the beam's run"
        );
        area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 100.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        assert_eq!(area.value(), "hello", "selection changes no text");
    }

    /// A press in the field moves the beam: it lands on the character boundary
    /// nearest the press, so a click between two letters puts it between them
    /// rather than at the end of the line.
    #[test]
    fn a_press_puts_the_beam_where_the_pointer_is() {
        let app = app();
        let caret = Rc::new(RefCell::new(0));
        let mut area = TextArea::new()
            .with_value("abcd")
            .with_focused(true)
            .with_full_width(true)
            .with_caret(caret.clone());
        area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let after_two = measure_text_family(
            "ab",
            TEXT_FONT_SIZE,
            TEXT_LINE_HEIGHT,
            f32::INFINITY,
            FontWeight::Regular,
            FontFamily::System,
            false,
        )
        .x;
        let mut event_ctx = EventContext::default();
        let mut click = |area: &mut TextArea, x: f32| {
            area.dispatch_event(
                &DispatchedEvent::MouseDown {
                    position: vec2f(x, 10.0),
                    button: 0,
                },
                &mut event_ctx,
                &app,
            )
        };

        assert!(click(&mut area, after_two), "the press is the field's");
        assert_eq!(*caret.borrow(), 2, "the beam lands between b and c");

        // Past the end of the line the beam clamps to the end, where the next
        // character typed joins on.
        assert!(click(&mut area, 190.0));
        assert_eq!(
            *caret.borrow(),
            4,
            "a press in the empty tail ends the line"
        );

        assert!(click(&mut area, 0.0));
        assert_eq!(
            *caret.borrow(),
            0,
            "a press at the left edge leads the line"
        );

        assert!(
            !click(&mut area, 400.0),
            "a press outside the field is not its own"
        );
        assert_eq!(*caret.borrow(), 0, "and it leaves the beam where it was");
    }

    /// A field that does not claim its line keeps its hit box at the text, so a
    /// control sharing the row keeps its own clicks.
    #[test]
    fn a_field_that_does_not_claim_its_line_keeps_its_hit_box_at_the_text() {
        let app = app();
        let mut area = TextArea::new().with_value("a");
        let size = area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            size.x < 200.0,
            "the hit box is the text extent, not the whole line, got {}",
            size.x
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        assert!(
            !area.dispatch_event(
                &DispatchedEvent::MouseDown {
                    position: vec2f(150.0, 10.0),
                    button: 0,
                },
                &mut event_ctx,
                &app,
            ),
            "a press right of the text belongs to whatever sits beside the field"
        );
    }

    /// A block caret is a terminal's cursor, not a highlight: a filled cell in
    /// the focus blue painted *behind* the line's own text, with the character
    /// it covers redrawn *over* the run in the background colour, at the pen
    /// and in the face the line draws it with. Nothing the line draws moves.
    #[test]
    fn the_block_caret_fills_its_cell_and_inverts_the_letter_under_it() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let bg = app.theme.color(ColorToken::Bg);
        let vim = Rc::new(RefCell::new(VimState::new()));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value("hello")
                .with_focused(true)
                .with_vim(vim.clone()),
        );
        let mut event_ctx = EventContext::default();
        area.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut event_ctx,
            &app,
        );
        assert_eq!(vim.borrow().mode(), crate::vim::VimMode::Normal);

        let commands = render_element(&mut area, vec2f(200.0, 40.0), &app);
        // The line, drawn once as one run at its own origin, and then the
        // letter the cell covers, redrawn inverted on the pen the row gives it.
        let runs: Vec<(&str, Vector2F, ColorU)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    color,
                    ..
                } => Some((text.as_str(), *origin, *color)),
                _ => None,
            })
            .collect();
        assert_eq!(
            runs,
            vec![
                ("hello", vec2f(0.0, 0.0), app.theme.color(ColorToken::Text)),
                ("h", vec2f(0.0, 0.0), bg),
            ],
            "the line is one run at its own origin, and the letter the block \
             covers is the only other run: the same glyph, in the background \
             colour, at the same pen"
        );
        let (cell_at, cell) = commands
            .iter()
            .enumerate()
            .find_map(|(index, command)| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == focus => {
                    Some((index, *rect))
                }
                _ => None,
            })
            .expect("the focused field paints its block");
        let run_at = commands
            .iter()
            .position(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "hello"))
            .expect("the line is drawn");
        let ink_at = commands
            .iter()
            .position(
                |command| matches!(command, RenderCommand::DrawText { text, .. } if text == "h"),
            )
            .expect("the covered letter is redrawn inverted");
        assert!(
            cell_at < run_at,
            "the block is filled before the line is drawn, so the glyph it \
             covers is painted over it"
        );
        assert!(
            run_at < ink_at,
            "the covered letter is redrawn after the line, so the block reads \
             as an inverted cell and not as a shade behind the text"
        );
        assert!(
            (cell.min_x() - pen_width("")).abs() < 0.5
                && (cell.width() - pen_width("h")).abs() < 0.5,
            "the block covers the letter at the insertion point, the `h` it sits \
             before: {cell:?}"
        );
        assert_eq!(
            runs[1].1,
            vec2f(cell.min_x(), cell.min_y()),
            "the inverted glyph keeps the cell's own pen and row: {cell:?}"
        );
    }

    /// The caret never cuts the line: the text is one run at its own origin,
    /// and the block covers exactly the character after the insertion point.
    #[test]
    fn the_block_caret_covers_the_letter_after_it_without_moving_the_text() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let caret = Rc::new(RefCell::new(3));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value("abcdef")
                .with_focused(true)
                .with_caret(Rc::clone(&caret)),
        );
        let commands = render_element(&mut area, vec2f(200.0, 40.0), &app);

        // The line is one run, not a prefix/suffix pair around the caret, and
        // the only run the caret adds is the covered letter redrawn inverted.
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec!["abcdef", "d"],
            "the caret leaves the line whole and redraws only the letter it covers"
        );

        let before = pen_width("abc");
        let (cell_at, cell) = commands
            .iter()
            .enumerate()
            .find_map(|(index, command)| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == focus => {
                    Some((index, *rect))
                }
                _ => None,
            })
            .expect("the focused field paints its block");
        assert!(
            (cell.min_x() - before).abs() < 0.5,
            "the cell starts where the characters before it end: {before} against {}",
            cell.min_x()
        );
        let advance = advance_width(
            "d",
            TEXT_FONT_SIZE,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        assert!(
            (cell.width() - advance).abs() < 0.5,
            "the cell covers the letter after it ({advance}): {cell:?}"
        );
        let run = commands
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
                } if text == "abcdef" => Some((
                    *origin,
                    *font_size,
                    *font_weight,
                    *font_family,
                    *font_italic,
                )),
                _ => None,
            })
            .expect("the line is drawn");
        let ink = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    color,
                    font_size,
                    font_weight,
                    font_family,
                    font_italic,
                    ..
                } if text == "d" => Some((
                    *origin,
                    *color,
                    *font_size,
                    *font_weight,
                    *font_family,
                    *font_italic,
                )),
                _ => None,
            })
            .expect("the covered letter is redrawn inverted");
        assert_eq!(
            ink.1,
            app.theme.color(ColorToken::Bg),
            "the covered letter is drawn in the background colour, so the cell \
             reads as inverted"
        );
        assert!(
            (ink.0.x - before).abs() < 0.5 && (ink.0.x - cell.min_x()).abs() < 0.5,
            "the inverted glyph sits on the cell's own pen ({before}): {ink:?}"
        );
        assert!(
            (ink.0.y - run.0.y).abs() < 0.5,
            "the inverted glyph keeps the row's own line: {:?} against {:?}",
            ink.0,
            run.0
        );
        assert_eq!(
            (ink.2, ink.3, ink.4, ink.5),
            (run.1, run.2, run.3, run.4),
            "the inverted glyph is drawn in the face the run uses: size, \
             weight, family and italic"
        );
        let run_at = commands
            .iter()
            .position(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "abcdef"))
            .expect("the line is drawn");
        let ink_at = commands
            .iter()
            .position(
                |command| matches!(command, RenderCommand::DrawText { text, .. } if text == "d"),
            )
            .expect("the covered letter is redrawn");
        assert!(cell_at < run_at, "the fill is behind the line");
        assert!(
            run_at < ink_at,
            "the inverted letter is drawn over the line, after the run it is \
             cut from"
        );
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "def"
            )),
            "the text after the caret is not cut into a run of its own"
        );
    }

    /// Every command a frame draws except the caret's own marks, as the
    /// renderer receives it: the block's fill and the character it redraws in
    /// the background colour inside that cell. Two frames with the same list
    /// draw the same pixels under the caret, whatever the caret's index is: no
    /// origin may depend on it.
    fn frame_without_the_caret(
        commands: &[crate::render::RenderCommand],
        focus: ColorU,
        bg: ColorU,
    ) -> Vec<String> {
        let cell = commands.iter().find_map(|command| match command {
            crate::render::RenderCommand::FillRect { rect, color, .. } if *color == focus => {
                Some(*rect)
            }
            _ => None,
        });
        commands
            .iter()
            .filter(|command| match command {
                crate::render::RenderCommand::FillRect { color, .. } => *color != focus,
                // The inverted glyph is the caret's own mark as well: the
                // background colour, drawn inside the cell the fill names.
                crate::render::RenderCommand::DrawText { origin, color, .. } => {
                    !(*color == bg
                        && cell.is_some_and(|cell| {
                            origin.x >= cell.min_x()
                                && origin.x <= cell.max_x()
                                && origin.y >= cell.min_y()
                                && origin.y <= cell.max_y()
                        }))
                }
                _ => true,
            })
            .map(|command| format!("{command:?}"))
            .collect()
    }

    /// The invariant the caret exists under: for a fixed buffer and width, the
    /// commands that draw the text are identical at every caret index, so the
    /// line is perfectly still as the caret moves. Only the caret's own marks
    /// may differ — its fill and the inverted character in its cell — and
    /// exactly one fill is drawn.
    ///
    /// The line walks over the glyphs a cut or a redraw used to shift: letters
    /// whose ink overhangs its cell (`j`, `f`, `i`, `l`, `t`), the space that
    /// has no ink to measure, the tab the row gives no cell, and a wide
    /// character from a fallback face.
    #[test]
    fn the_prose_line_is_drawn_the_same_at_every_caret_index() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let bg = app.theme.color(ColorToken::Bg);
        let value = "if jolt\tA\u{4e16}a b";
        let frames: Vec<Vec<String>> = (0..=value.chars().count())
            .map(|at| {
                let caret = Rc::new(RefCell::new(at));
                let mut area: Box<dyn Element> = Box::new(
                    TextArea::new()
                        .with_value(value)
                        .with_focused(true)
                        .with_caret(caret),
                );
                let commands = render_element(&mut area, vec2f(400.0, 40.0), &app);
                let fills = commands
                    .iter()
                    .filter(|command| {
                        matches!(command, RenderCommand::FillRect { color, .. } if *color == focus)
                    })
                    .count();
                assert_eq!(
                    fills, 1,
                    "the caret at {at} paints one fill and nothing else of its \
                     own: {commands:?}"
                );
                frame_without_the_caret(&commands, focus, bg)
            })
            .collect();
        for (at, frame) in frames.iter().enumerate().skip(1) {
            assert_eq!(
                frame, &frames[0],
                "the caret at {at} draws the line exactly as the caret at 0 does"
            );
        }
    }

    /// The same invariant over a document row: the syntax runs are drawn at the
    /// same origins at every caret index, the run that starts with a
    /// negative-bearing letter and the oblique run included, and the block is a
    /// fill painted before them with the covered glyph inverted after them.
    #[test]
    fn a_document_row_is_drawn_the_same_at_every_caret_index() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let bg = app.theme.color(ColorToken::Bg);
        let text = app.theme.color(ColorToken::Text);
        let value = "let jolt = 1;\nif xf{}\t\u{4e16}";
        let runs = Rc::new(LineRuns {
            lines: Rc::new(vec![
                vec![
                    TextSpan::plain("let ").with_color(text),
                    TextSpan::plain("jolt").with_color(text).with_italic(true),
                    TextSpan::plain(" = 1;").with_color(text),
                ],
                vec![
                    TextSpan::plain("if ").with_color(text),
                    TextSpan::plain("xf{}").with_color(text).with_italic(true),
                    TextSpan::plain("\t\u{4e16}").with_color(text),
                ],
            ]),
            sources: vec![Some(0), Some(1)],
        });
        let frames: Vec<Vec<String>> = (0..=value.chars().count())
            .map(|at| {
                let caret = Rc::new(RefCell::new(at));
                let mut area: Box<dyn Element> = Box::new(
                    TextArea::new()
                        .with_value(value)
                        .with_multiline(true)
                        .with_line_numbers(3)
                        .with_line_height(1.35)
                        .with_focused(true)
                        .with_line_runs(Some(Rc::clone(&runs)))
                        .with_caret(caret),
                );
                let commands = render_element(&mut area, vec2f(400.0, 200.0), &app);
                let fills = commands
                    .iter()
                    .filter(|command| {
                        matches!(command, RenderCommand::FillRect { color, .. } if *color == focus)
                    })
                    .count();
                assert_eq!(
                    fills, 1,
                    "the caret at {at} paints one fill and nothing else of its \
                     own: {commands:?}"
                );
                // The fill is behind the row it sits in, so the row's glyph is
                // what the cell covers; the inverted redraw comes after it.
                let fill_at = commands
                    .iter()
                    .position(|command| {
                        matches!(command, RenderCommand::FillRect { color, .. } if *color == focus)
                    })
                    .expect("the field paints its caret");
                assert!(
                    commands[fill_at + 1..]
                        .iter()
                        .any(|command| matches!(command, RenderCommand::DrawText { .. })),
                    "the caret at {at} is filled before the row is drawn"
                );
                frame_without_the_caret(&commands, focus, bg)
            })
            .collect();
        for (at, frame) in frames.iter().enumerate().skip(1) {
            assert_eq!(
                frame, &frames[0],
                "the caret at {at} draws the rows exactly as the caret at 0 does"
            );
        }
    }

    /// Where the caret is does not change where the letters are. The line is
    /// one intact run at every index — the prefix that ends in a space
    /// included — the only run the caret adds is the covered letter inverted in
    /// its own cell, and the cell starts exactly where the pen does.
    #[test]
    fn the_text_keeps_its_columns_wherever_the_caret_sits() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let bg = app.theme.color(ColorToken::Bg);
        let value = "ab cd";
        for at in 0..=value.chars().count() {
            let caret = Rc::new(RefCell::new(at));
            let mut area: Box<dyn Element> = Box::new(
                TextArea::new()
                    .with_value(value)
                    .with_focused(true)
                    .with_caret(Rc::clone(&caret)),
            );
            let commands = render_element(&mut area, vec2f(200.0, 40.0), &app);
            // The line itself, and not the inverted glyph the caret draws in
            // the background colour.
            let runs: Vec<(&str, Vector2F)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        origin,
                        text,
                        color,
                        ..
                    } if *color != bg => Some((text.as_str(), *origin)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                runs,
                vec![(value, vec2f(0.0, 0.0))],
                "the caret at {at} leaves the line one run at its own origin"
            );
            let cell = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. } if *color == focus => Some(*rect),
                    _ => None,
                })
                .expect("the focused field paints its block");
            let prefix = text_prefix(value, at);
            assert!(
                (cell.min_x() - pen_width(prefix)).abs() < 0.5,
                "the cell at {at} starts where the pen is: {} against {}",
                cell.min_x(),
                pen_width(prefix)
            );
            // An inverted glyph is only drawn where the cell covers one, and it
            // sits on the cell's own pen.
            for command in &commands {
                if let RenderCommand::DrawText {
                    origin,
                    color,
                    text,
                    ..
                } = command
                {
                    if *color == bg {
                        assert_eq!(
                            text.chars().count(),
                            1,
                            "the inverted glyph is one character at {at}: {text:?}"
                        );
                        assert!(
                            (origin.x - cell.min_x()).abs() < 0.5,
                            "the inverted glyph at {at} keeps the cell's pen: \
                             {} against {}",
                            origin.x,
                            cell.min_x()
                        );
                    }
                }
            }
        }
    }

    /// A block caret on a space is a cell the space's own advance wide: a space
    /// has no ink to measure, so a cell sized by what the character draws would
    /// vanish and pull the characters after it across the line.
    #[test]
    fn the_block_caret_on_a_space_covers_it_and_keeps_the_columns() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let caret = Rc::new(RefCell::new(1));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value("a b")
                .with_focused(true)
                .with_caret(Rc::clone(&caret)),
        );

        let space = advance_width(
            " ",
            TEXT_FONT_SIZE,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        assert!(space > 0.0, "a space advances the pen: {space}");

        let commands = render_element(&mut area, vec2f(200.0, 40.0), &app);
        let cell = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == focus => Some(*rect),
                _ => None,
            })
            .expect("the block caret is a filled cell");
        assert!(
            (cell.min_x() - pen_width("a")).abs() < 1.0,
            "the cell starts where the space does: {} against {}",
            cell.min_x(),
            pen_width("a")
        );
        assert!(
            (cell.width() - space).abs() < 1.0,
            "the cell is the space's own advance ({space}): {cell:?}"
        );
        // The line is still one intact run: the `b` after the space is not a
        // run of its own, and its place is the end of the space's cell.
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, vec!["a b"]);
        let b_at = pen_width("a ");
        assert!(
            (cell.max_x() - b_at).abs() < 1.0,
            "the character after the space starts where its cell ends: {} against {}",
            cell.max_x(),
            b_at
        );
    }

    /// The insertion point is the focus blue — the colour the reference's
    /// editor cursor carries — and a blurred field draws no caret at all.
    #[test]
    fn the_focused_field_paints_its_block_in_the_focus_blue() {
        use crate::elements::caret::CARET_HEIGHT;
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let advance = advance_width(
            "h",
            TEXT_FONT_SIZE,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );

        let mut area: Box<dyn Element> =
            Box::new(TextArea::new().with_value("hi").with_focused(true));
        let commands = render_element(&mut area, vec2f(200.0, 40.0), &app);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == focus
                        && (rect.width() - advance).abs() < 0.5
                        && (rect.height() - CARET_HEIGHT).abs() < 0.5
            )),
            "the focused field draws its block in the focus blue: {commands:?}"
        );

        let mut blurred: Box<dyn Element> = Box::new(TextArea::new().with_value("hi"));
        let commands = render_element(&mut blurred, vec2f(200.0, 40.0), &app);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == focus
            )),
            "a blurred field draws no caret: {commands:?}"
        );
    }

    /// A multi-line field is one row per line of its buffer, with a padded line
    /// number in front of each and a block exactly one mono cell wide and one
    /// line box tall, so the rows below the caret never move as it moves.
    #[test]
    fn a_multiline_field_draws_one_row_per_line_with_its_own_caret() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let focus = app.theme.color(ColorToken::Focus);
        let caret = Rc::new(RefCell::new(0));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value("fn main() {\n    run();\n}")
                .with_multiline(true)
                .with_line_numbers(5)
                .with_line_height(1.35)
                .with_caret(Rc::clone(&caret))
                .with_focused(true),
        );
        let commands = render_element(&mut area, vec2f(400.0, 200.0), &app);
        let line_box = (TEXT_FONT_SIZE * 1.35).ceil();
        let cell = mono_advance(TEXT_FONT_SIZE, FontWeight::Regular)
            .ceil()
            .max(1.0);
        let block = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == focus => Some(*rect),
                _ => None,
            })
            .expect("the focused field paints its caret");
        assert!(
            (block.width() - cell).abs() < 0.5 && (block.height() - line_box).abs() < 0.5,
            "the caret covers one mono cell in one line box: {block:?} against {cell} and {line_box}"
        );
        for (line, number) in [
            ("fn main() {", "    1 "),
            ("    run();", "    2 "),
            ("}", "    3 "),
        ] {
            assert!(
                commands.iter().any(
                    |command| matches!(command, RenderCommand::DrawText { text, .. } if text == line)
                ),
                "the line {line:?} is drawn"
            );
            assert!(
                commands.iter().any(
                    |command| matches!(command, RenderCommand::DrawText { text, .. } if text == number)
                ),
                "the line's number {number:?} is drawn"
            );
        }
    }

    /// A glyph with a negative left bearing (`j` at 12px has `xmin = -0.38`)
    /// used to make the tail jump: the field cut the line at the caret, the
    /// suffix was rasterized as a run of its own, and the atlas shifted that
    /// run one pixel right to fit the overhang. The line is one run at every
    /// caret now — the caret's inverted glyph is the only run it adds, and it
    /// draws on the cell — so the tail never moves.
    #[test]
    fn a_negative_bearing_letter_does_not_move_the_tail() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let bg = app.theme.color(ColorToken::Bg);
        let value = "ajb";
        for at in 0..=value.chars().count() {
            let caret = Rc::new(RefCell::new(at));
            let mut area: Box<dyn Element> = Box::new(
                TextArea::new()
                    .with_value(value)
                    .with_focused(true)
                    .with_caret(caret),
            );
            let commands = render_element(&mut area, vec2f(200.0, 40.0), &app);
            let runs: Vec<&str> = commands
                .iter()
                .filter_map(|command| match command {
                    // Not the caret's own inverted glyph, which is the field's
                    // background colour.
                    RenderCommand::DrawText { text, color, .. } if *color != bg => {
                        Some(text.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                runs,
                vec![value],
                "the line stays one run with the caret at {at}, before a glyph \
                 whose ink overhangs its cell to the left"
            );
        }
    }

    /// The file editor keeps its syntax runs intact at every caret position,
    /// the run that starts with a negative-bearing letter included. The caret
    /// is placed on the mono grid, one cell per character.
    #[test]
    fn a_document_line_is_not_cut_at_the_caret() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let text = app.theme.color(ColorToken::Text);
        let value = "if jan { }";
        let runs = Rc::new(LineRuns {
            lines: Rc::new(vec![vec![
                TextSpan::plain("if ").with_color(text),
                TextSpan::plain("jan").with_color(text),
                TextSpan::plain(" { }").with_color(text),
            ]]),
            sources: vec![Some(0)],
        });
        let cell = mono_advance(TEXT_FONT_SIZE, FontWeight::Regular)
            .ceil()
            .max(1.0);
        let bg = app.theme.color(ColorToken::Bg);
        for at in 0..=value.chars().count() {
            let caret = Rc::new(RefCell::new(at));
            let mut area: Box<dyn Element> = Box::new(
                TextArea::new()
                    .with_value(value)
                    .with_multiline(true)
                    .with_focused(true)
                    .with_line_runs(Some(Rc::clone(&runs)))
                    .with_caret(caret),
            );
            let commands = render_element(&mut area, vec2f(400.0, 200.0), &app);
            let texts: Vec<&str> = commands
                .iter()
                .filter_map(|command| match command {
                    // The caret's inverted glyph belongs to the block, not to
                    // the row's run set.
                    RenderCommand::DrawText { text, color, .. } if *color != bg => {
                        Some(text.as_str())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                texts,
                vec!["if ", "jan", " { }"],
                "the caret at {at} leaves the syntax runs whole"
            );
            let block = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == app.theme.color(ColorToken::Focus) =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the focused document draws its caret");
            assert!(
                (block.min_x() - at as f32 * cell).abs() < 0.5,
                "the caret at {at} sits on the mono grid: {} against {}",
                block.min_x(),
                at as f32 * cell
            );
        }
    }

    /// A visual selection is a background under the intact line, not a cut in
    /// it: the letters keep the run they were drawn in while the selection
    /// starts and ends inside it.
    #[test]
    fn a_selection_is_painted_under_the_whole_line() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let selected = app.theme.color(ColorToken::Selected);
        let vim = Rc::new(RefCell::new(VimState::new()));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value("abcd")
                .with_focused(true)
                .with_vim(vim.clone()),
        );
        let mut event_ctx = EventContext::default();
        for key in ["Escape", "v", "l", "l"] {
            area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: Default::default(),
                },
                &mut event_ctx,
                &app,
            );
        }
        assert!(
            vim.borrow().selection(2, 4).is_some(),
            "a selection is live"
        );

        let commands = render_element(&mut area, vec2f(200.0, 40.0), &app);
        let bg = app.theme.color(ColorToken::Bg);
        let runs: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                // The block's own inverted glyph is not part of the line.
                RenderCommand::DrawText { text, color, .. } if *color != bg => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            runs,
            vec!["abcd"],
            "the selection leaves the line in one run"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == selected
            )),
            "the selection is a rectangle under the text: {commands:?}"
        );
    }

    /// The keys a multi-line buffer answers: a character lands where the beam
    /// is, Enter opens a line, Backspace and Delete join one, and the arrows
    /// walk lines rather than the whole buffer.
    #[test]
    fn a_multiline_buffer_takes_characters_enter_and_the_editing_keys() {
        let app = app();
        let value = Rc::new(RefCell::new(String::new()));
        let reported = Rc::clone(&value);
        let caret = Rc::new(RefCell::new(5));
        let anchor = Rc::new(RefCell::new(None));
        let mut area = TextArea::new()
            .with_value("ab\ncd")
            .with_multiline(true)
            .with_focused(true)
            .with_caret(Rc::clone(&caret))
            .with_anchor(Rc::clone(&anchor))
            .with_on_change(move |text| *reported.borrow_mut() = text);
        let mut event_ctx = EventContext::default();
        let mut press = |area: &mut TextArea, key: &str| {
            area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: Default::default(),
                },
                &mut event_ctx,
                &app,
            )
        };

        press(&mut area, "End");
        assert_eq!(*caret.borrow(), 5, "End is the end of the caret's own line");
        press(&mut area, "X");
        assert_eq!(area.value(), "ab\ncdX", "the character lands at the beam");
        assert_eq!(*value.borrow(), "ab\ncdX", "and the host is told the text");

        press(&mut area, "Home");
        assert_eq!(
            *caret.borrow(),
            3,
            "Home is the start of the caret's own line"
        );
        press(&mut area, "Enter");
        assert_eq!(area.value(), "ab\n\ncdX", "Enter opens a line at the beam");
        assert_eq!(*caret.borrow(), 4, "and the beam leads the new line");

        press(&mut area, "Backspace");
        assert_eq!(area.value(), "ab\ncdX", "Backspace closes the line again");
        press(&mut area, "Delete");
        assert_eq!(
            area.value(),
            "ab\ndX",
            "Delete takes the character after the beam"
        );
        assert_eq!(*caret.borrow(), 3, "and leaves the beam where it was");

        press(&mut area, "ArrowRight");
        press(&mut area, "ArrowRight");
        assert_eq!(
            *caret.borrow(),
            5,
            "the beam walks to the end of the last line"
        );
        press(&mut area, "ArrowUp");
        assert_eq!(
            *caret.borrow(),
            2,
            "Up lands on the line above, in the same column"
        );
        press(&mut area, "ArrowDown");
        assert_eq!(*caret.borrow(), 5, "and Down comes back to the same column");
    }

    /// Shift+arrows select: the field remembers where the selection began, and
    /// a key that replaces the selection takes all of it at once.
    #[test]
    fn shift_arrows_select_and_a_key_replaces_the_selection() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let caret = Rc::new(RefCell::new(4));
        let anchor = Rc::new(RefCell::new(None));
        let value = Rc::new(RefCell::new(String::new()));
        let reported = Rc::clone(&value);
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value("ab\ncd")
                .with_multiline(true)
                .with_focused(true)
                .with_caret(Rc::clone(&caret))
                .with_anchor(Rc::clone(&anchor))
                .with_on_change(move |text| *reported.borrow_mut() = text),
        );
        let mut event_ctx = EventContext::default();
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        area.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "ArrowRight".to_string(),
                modifiers: shift,
            },
            &mut event_ctx,
            &app,
        );
        assert_eq!(*caret.borrow(), 5, "the shift-extended beam moves");
        assert_eq!(
            *anchor.borrow(),
            Some(4),
            "and the selection began where it was"
        );

        let commands = render_element(&mut area, vec2f(400.0, 200.0), &app);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. }
                    if *color == app.theme.color(ColorToken::Selected)
            )),
            "the selected character is drawn over its band: {commands:?}"
        );

        // A character typed over a selection replaces all of it.
        area.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Z".to_string(),
                modifiers: Default::default(),
            },
            &mut event_ctx,
            &app,
        );
        assert_eq!(*value.borrow(), "ab\ncZ", "the selection was replaced");
        assert_eq!(*anchor.borrow(), None, "and the selection is over");
    }

    /// A chord is a shortcut, not a character: a key that arrives with the
    /// command or control key held is left to the app, so Cmd+S saves the file
    /// instead of typing an `s` into it.
    #[test]
    fn a_chorded_key_is_never_typed_into_a_multiline_buffer() {
        let app = app();
        let caret = Rc::new(RefCell::new(5));
        let mut area = TextArea::new()
            .with_value("ab\ncd")
            .with_multiline(true)
            .with_focused(true)
            .with_caret(caret);
        let mut event_ctx = EventContext::default();
        for modifiers in [
            ModifiersState {
                command: true,
                ..Default::default()
            },
            ModifiersState {
                ctrl: true,
                ..Default::default()
            },
        ] {
            let handled = area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "s".to_string(),
                    modifiers,
                },
                &mut event_ctx,
                &app,
            );
            assert!(!handled, "the field leaves the chord to the app");
            assert_eq!(area.value(), "ab\ncd", "and types nothing");
        }
    }

    /// A blurred field is nobody's: it takes no key at all, so a pane that is
    /// not the focused one never swallows what its neighbour needs.
    #[test]
    fn a_blurred_multiline_field_takes_no_key() {
        let app = app();
        let mut area = TextArea::new()
            .with_value("ab\ncd")
            .with_multiline(true)
            .with_focused(false);
        let mut event_ctx = EventContext::default();
        for key in [
            "x",
            "Backspace",
            "Delete",
            "Enter",
            "ArrowLeft",
            "Home",
            "End",
        ] {
            assert!(
                !area.dispatch_event(
                    &DispatchedEvent::KeyDown {
                        key: key.to_string(),
                        modifiers: Default::default(),
                    },
                    &mut event_ctx,
                    &app,
                ),
                "{key} is left to the app"
            );
        }
        assert_eq!(area.value(), "ab\ncd", "and nothing was typed");
    }
    /// A multi-line buffer the host put in a scroll region, as a file pane does:
    /// the field and the region share one `ScrollState`, and the buffer is
    /// `lines` lines long.
    fn windowed_field(
        lines: usize,
        caret: Rc<RefCell<usize>>,
    ) -> (Box<dyn Element>, Rc<RefCell<ScrollState>>) {
        use crate::elements::{Axis, Scrollable};

        let value: String = (0..lines).map(|line| format!("line {line}\n")).collect();
        let scroll = Rc::new(RefCell::new(ScrollState::default()));
        let field = TextArea::new()
            .with_value(value)
            .with_multiline(true)
            .with_line_numbers(5)
            .with_line_height(1.35)
            .with_min_height(0.0)
            .with_focused(true)
            .with_caret(caret)
            .with_scroll_state(Rc::clone(&scroll));
        (
            Box::new(
                Scrollable::new(field.finish(), Axis::Vertical).with_state(Rc::clone(&scroll)),
            ),
            scroll,
        )
    }

    /// One frame of `root`, as the commands it drew.
    fn frame_of(
        root: &mut Box<dyn Element>,
        app: &AppContext,
        size: Vector2F,
    ) -> Vec<crate::render::RenderCommand> {
        let _ = root.layout(
            SizeConstraint::loose(size),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(crate::render::Renderer::new());
        root.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    /// The line numbers the frame drew in the gutter, in order.
    fn drawn_line_numbers(commands: &[crate::render::RenderCommand]) -> Vec<usize> {
        commands
            .iter()
            .filter_map(|command| match command {
                crate::render::RenderCommand::DrawText { text, .. } => {
                    let padded = text.strip_suffix(' ')?;
                    // The gutter is right-aligned, so a small number carries
                    // leading spaces that `parse` would reject.
                    (padded.len() == 5 && padded.trim().chars().all(|ch| ch.is_ascii_digit()))
                        .then(|| padded.trim().parse().ok())?
                }
                _ => None,
            })
            .collect()
    }

    /// A multi-line buffer is laid out at most a screenful at a time: a buffer of
    /// two thousand lines costs the rows the field's own region can show, not the
    /// whole buffer, while the region still measures the whole buffer's height —
    /// the lines outside the window stand in as spacers.
    #[test]
    fn a_windowed_buffer_lays_out_only_the_rows_its_viewport_shows() {
        let app = app();
        let lines = 2_000usize;
        let caret = Rc::new(RefCell::new(0));
        let (mut root, scroll) = windowed_field(lines, caret);
        let size = vec2f(600.0, 2_000.0);
        let line_box = (TEXT_FONT_SIZE * 1.35).ceil();

        // The first frame has no viewport measured yet, so it draws a screenful.
        let first = frame_of(&mut root, &app, size);
        assert_eq!(
            drawn_line_numbers(&first).len(),
            FIRST_FRAME_ROWS + WINDOW_SLACK,
            "the frame with no viewport yet draws a screenful, not the buffer"
        );

        let second = frame_of(&mut root, &app, size);
        let drawn = drawn_line_numbers(&second);
        let (viewport, max_offset) = {
            let scroll = scroll.borrow();
            (scroll.viewport(), scroll.max_offset())
        };
        assert!(viewport > 0.0, "the region measured a viewport");
        let rows = (viewport / line_box).ceil() as usize;
        assert_eq!(
            drawn.len(),
            rows,
            "the frame with a viewport draws its own rows, {rows} rows in \
             {viewport} points"
        );
        assert_eq!(drawn[0], 1, "and starts at the top of the buffer");
        // The buffer's value ends in a newline, so it has one more line than it
        // has newlines: a last, empty one.
        let scroll_range = (lines + 1) as f32 * line_box - viewport;
        assert_eq!(
            max_offset, scroll_range,
            "the rows outside the window stand in at their own height, so the region \
             still scrolls through the whole buffer"
        );
    }

    /// A buffer stacked under another in one scroll region reads the region's
    /// offset against its own top: the bias is the rows above it, so a list of
    /// files scrolls as one document while each buffer still draws only its own
    /// share of the viewport.
    #[test]
    fn a_biased_buffer_reads_the_regions_offset_against_its_own_top() {
        use crate::elements::{Axis, Scrollable};

        let app = app();
        let lines = 200usize;
        let value: String = (0..lines).map(|line| format!("line {line}\n")).collect();
        let scroll = Rc::new(RefCell::new(ScrollState::default()));
        let bias = 170.0;
        let field = TextArea::new()
            .with_value(value)
            .with_multiline(true)
            .with_line_numbers(5)
            .with_line_height(1.35)
            .with_min_height(0.0)
            .with_focused(false)
            .with_scroll_state(Rc::clone(&scroll))
            .with_scroll_bias(bias);
        let mut root: Box<dyn Element> = Box::new(
            Scrollable::new(field.finish(), Axis::Vertical).with_state(Rc::clone(&scroll)),
        );
        let size = vec2f(600.0, 200.0);
        let _ = frame_of(&mut root, &app, size);
        let line_box = (TEXT_FONT_SIZE * 1.35).ceil();
        scroll.borrow_mut().scroll_by(bias + 10.0 * line_box);
        let drawn = drawn_line_numbers(&frame_of(&mut root, &app, size));
        let first_visible = (scroll.borrow().offset() / line_box).floor() as usize + 1;
        assert_eq!(
            drawn[0], first_visible,
            "the buffer starts at the row under the region's offset: {drawn:?}"
        );
    }

    /// The caret is brought into view when it moves off the window — and only
    /// then: a buffer scrolled by hand keeps the place the user put it, even
    /// though the caret is left outside the window.
    #[test]
    fn the_caret_is_brought_into_view_only_when_it_moves_off_the_window() {
        let app = app();
        let lines = 2_000usize;
        let value: String = (0..lines).map(|line| format!("line {line}\n")).collect();
        // The first character of the line 1_500 of the buffer.
        let far = value
            .match_indices('\n')
            .nth(1_499)
            .map(|(offset, _)| offset + 1)
            .expect("the buffer has that many lines");
        let caret = Rc::new(RefCell::new(far));
        let (mut root, scroll) = windowed_field(lines, Rc::clone(&caret));
        let size = vec2f(600.0, 2_000.0);
        let line_box = (TEXT_FONT_SIZE * 1.35).ceil();

        let _ = frame_of(&mut root, &app, size);
        let commands = frame_of(&mut root, &app, size);
        let drawn = drawn_line_numbers(&commands);
        assert_eq!(drawn[0], 1, "the buffer opens at its first line");
        assert!(
            !drawn.contains(&1_501),
            "and the caret's own row is outside the window: {drawn:?}"
        );
        assert_eq!(scroll.borrow().offset(), 0.0, "nothing scrolled it");

        // A key that moves the caret brings its row into the window.
        let mut ctx = EventContext::default();
        assert!(root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "ArrowUp".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        ));
        let commands = frame_of(&mut root, &app, size);
        let drawn = drawn_line_numbers(&commands);
        assert!(
            drawn.contains(&1_500),
            "the caret's row is in the window after the move: {drawn:?}"
        );
        let (offset, viewport) = {
            let scroll = scroll.borrow();
            (scroll.offset(), scroll.viewport())
        };
        let rows = (viewport / line_box).ceil() as usize;
        let first = (offset / line_box).floor() as usize;
        assert!(
            (1_499..1_500).all(|line| line >= first && line < first + rows),
            "the caret's own row 1500 sits inside the rows the pane shows: \
             {first}..{} against the caret's line",
            first + rows
        );
        assert!(
            drawn[0] > 1,
            "the window followed the caret down the buffer: {drawn:?}"
        );
        let moved = caret.borrow().to_owned();
        assert!(
            value[moved..].starts_with("line 1499\n"),
            "and the key moved the caret to the head of the line above"
        );

        // A move inside the window scrolls nothing.
        let before = scroll.borrow().offset();
        assert!(root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "ArrowUp".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        ));
        assert_eq!(
            scroll.borrow().offset(),
            before,
            "a move within the window leaves the region where it was"
        );

        // Scrolling the buffer by hand is not undone by the caret it leaves
        // outside the window.
        scroll.borrow_mut().reset();
        let _ = frame_of(&mut root, &app, size);
        let commands = frame_of(&mut root, &app, size);
        assert_eq!(
            scroll.borrow().offset(),
            0.0,
            "the buffer is back at its top"
        );
        assert_eq!(
            drawn_line_numbers(&commands)[0],
            1,
            "and the window is drawn from the top again"
        );
    }

    /// A host clipboard for the tests: the text lives in this cell instead of
    /// on the system's.
    struct FakeClipboard(Rc<RefCell<String>>);

    impl FakeClipboard {
        fn new(text: &str) -> Self {
            Self(Rc::new(RefCell::new(text.to_string())))
        }

        fn handle(&self) -> Rc<RefCell<dyn Clipboard>> {
            Rc::new(RefCell::new(FakeClipboard(self.0.clone())))
        }

        fn text(&self) -> String {
            self.0.borrow().clone()
        }

        fn set(&self, text: &str) {
            *self.0.borrow_mut() = text.to_string();
        }
    }

    impl Clipboard for FakeClipboard {
        fn read(&mut self) -> Option<String> {
            Some(self.0.borrow().clone())
        }

        fn write(&mut self, text: &str) {
            *self.0.borrow_mut() = text.to_string();
        }
    }

    fn chord(modifiers: ModifiersState, key: &str) -> DispatchedEvent {
        DispatchedEvent::KeyDown {
            key: key.to_string(),
            modifiers,
        }
    }

    fn command_key(key: &str) -> DispatchedEvent {
        chord(
            ModifiersState {
                command: true,
                ..ModifiersState::default()
            },
            key,
        )
    }

    fn shift_key(key: &str) -> DispatchedEvent {
        chord(
            ModifiersState {
                shift: true,
                ..ModifiersState::default()
            },
            key,
        )
    }

    /// A draft that wraps keeps its caret on the row the index falls in: the
    /// field used to place it at the end of the first row, past its own edge,
    /// once the text folded.
    #[test]
    fn the_caret_follows_a_wrapped_draft_onto_its_own_row() {
        use crate::render::{RenderCommand, Renderer};

        let app = app();
        // Wide enough for a few words, narrow enough that eight of them fold
        // over several rows.
        let width = 120.0;
        let value = "one two three four five six seven eight nine ten";
        let caret = Rc::new(RefCell::new(value.chars().count()));
        let mut area = TextArea::new()
            .with_value(value)
            .with_focused(true)
            .with_wrapping(true)
            .with_caret(caret);
        let mut paint = PaintContext::new(Renderer::new());
        area.layout(
            SizeConstraint::loose(Vector2F::new(width, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut paint, &app);
        let commands = paint
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let wrappers = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    max_width, origin, ..
                } if *max_width == width => Some(*origin),
                _ => None,
            })
            .count();
        assert!(
            wrappers > 0,
            "the run is drawn wrapped at the field's width"
        );
        let cell = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, .. } if rect.size.height == caret::CARET_HEIGHT => {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the field paints its caret cell");
        assert!(
            cell.origin.y > 0.0,
            "the caret is on the row the end of the draft folded onto: {cell:?}"
        );
        assert!(
            cell.origin.x <= width,
            "and inside the field, not past its edge: {cell:?}"
        );
    }

    /// A fold consumes the space it breaks on, and the caret still counts it:
    /// the first character of the row the fold opens takes a caret at that
    /// row's own left edge, not one character in.
    #[test]
    fn a_caret_after_a_fold_stands_at_the_row_it_opens() {
        use crate::platform::text_atlas::{advance_width, row_starts, wrapped_lines};
        use crate::render::{RenderCommand, Renderer};

        let app = app();
        let value = "one two three four five";
        // Wide enough for the first four words, too narrow for the fifth.
        let width = advance_width(
            "one two three four",
            TEXT_FONT_SIZE,
            FontWeight::Regular,
            FontFamily::System,
            false,
        ) + 8.0;
        let at = value.chars().count() - "five".chars().count();
        let caret = Rc::new(RefCell::new(at));
        let mut area = TextArea::new()
            .with_value(value)
            .with_focused(true)
            .with_wrapping(true)
            .with_caret(caret);
        let mut paint = PaintContext::new(Renderer::new());
        area.layout(
            SizeConstraint::loose(Vector2F::new(width, 120.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut paint, &app);
        let commands = paint
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();

        let lines = wrapped_lines(
            value,
            TEXT_FONT_SIZE,
            TEXT_LINE_HEIGHT,
            width,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        assert!(lines.len() > 1, "the draft folds at {width}: {lines:?}");
        assert_eq!(
            row_starts(&lines, value)[1],
            at,
            "the fold's space is one character of the value"
        );
        let cell = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, .. } if rect.size.height == caret::CARET_HEIGHT => {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the field paints its caret cell");
        assert_eq!(
            (cell.origin.x, cell.origin.y),
            (0.0, lines[1].top),
            "the caret stands at the first character of the second row"
        );
    }

    /// A press starts the selection and a drag with the button still down
    /// extends it to whatever the pointer reaches; a move with the button up
    /// is a hover and selects nothing.
    #[test]
    fn a_drag_selects_between_the_press_and_the_pointer() {
        let app = app();
        let caret = Rc::new(RefCell::new(0));
        let anchor = Rc::new(RefCell::new(None));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value("abcd")
                .with_focused(true)
                .with_full_width(true)
                .with_caret(caret.clone())
                .with_anchor(anchor.clone()),
        );
        area.layout(
            SizeConstraint::loose(Vector2F::new(200.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let mut event_ctx = EventContext::default();
        let pen = |text: &str| {
            measure_text_family(
                text,
                TEXT_FONT_SIZE,
                TEXT_LINE_HEIGHT,
                f32::INFINITY,
                FontWeight::Regular,
                FontFamily::System,
                false,
            )
            .x
        };

        assert!(area.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(pen("a"), 10.0),
                button: 0,
            },
            &mut event_ctx,
            &app,
        ));
        assert_eq!(*anchor.borrow(), Some(1), "the press anchors the selection");
        assert_eq!(*caret.borrow(), 1);

        app.pointer_down.set(true);
        assert!(area.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(pen("abc"), 10.0),
            },
            &mut event_ctx,
            &app,
        ));
        assert_eq!(
            (*anchor.borrow(), *caret.borrow()),
            (Some(1), 3),
            "the drag with the button down selects a..c"
        );

        app.pointer_down.set(false);
        assert!(
            !area.dispatch_event(
                &DispatchedEvent::MouseMove {
                    position: vec2f(pen("abcd"), 10.0),
                },
                &mut event_ctx,
                &app,
            ),
            "a move after the button came up is a hover"
        );
        assert_eq!(*caret.borrow(), 3, "and leaves the selection alone");
    }

    /// Cmd/Ctrl+Enter is a submit the host routes (a new conversation, at a
    /// shell's bar): it reaches the submit with its modifiers intact.
    #[test]
    fn cmd_enter_reaches_the_submit_with_its_modifiers() {
        let app = app();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        let mut area = TextArea::new()
            .with_value("hello")
            .with_focused(true)
            .with_on_submit(move |mods| sink.borrow_mut().push(mods.command));
        let mut event_ctx = EventContext::default();
        assert!(area.dispatch_event(&command_key("Enter"), &mut event_ctx, &app));
        assert_eq!(*seen.borrow(), vec![true]);
        assert_eq!(area.value(), "hello", "the submit leaves the draft alone");
    }

    /// A chorded letter the field does not answer stays the app's: the `s` of
    /// Cmd+S is not typed into the line.
    #[test]
    fn a_chorded_letter_is_not_typed_into_the_line() {
        let app = app();
        let mut area = TextArea::new().with_value("a").with_focused(true);
        let mut event_ctx = EventContext::default();
        assert!(!area.dispatch_event(&command_key("s"), &mut event_ctx, &app));
        assert_eq!(area.value(), "a");
    }

    /// Every space of the draft moves the beam, including the ones a run draws
    /// no ink for: a draft ending in several spaces used to leave the caret
    /// standing at the last visible character.
    #[test]
    fn the_caret_counts_the_spaces_the_run_leaves_out() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = app();
        let value = "ab   ";
        let pen = |text: &str| {
            advance_width(
                text,
                TEXT_FONT_SIZE,
                FontWeight::Regular,
                FontFamily::System,
                false,
            )
        };
        assert!(
            pen(value) > pen("ab"),
            "the trailing spaces advance the pen"
        );

        for at in [2usize, 5] {
            let caret = Rc::new(RefCell::new(at));
            let mut area: Box<dyn Element> = Box::new(
                TextArea::new()
                    .with_value(value)
                    .with_focused(true)
                    .with_wrapping(true)
                    .with_caret(caret),
            );
            let commands = render_element(&mut area, vec2f(300.0, 40.0), &app);
            let cell = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, .. }
                        if rect.size.height == caret::CARET_HEIGHT =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the field paints its caret cell");
            let expected = pen(&value.chars().take(at).collect::<String>());
            assert!(
                (cell.origin.x - expected).abs() < 0.5,
                "the caret after {at} characters sits at {expected}: {cell:?}"
            );
        }
    }

    /// On a 2x display the pen is summed from `ceil(advance * 2) / 2`, not from
    /// `ceil(advance)`: the latter is short by up to half a point per glyph, so
    /// a typed line leaves the caret walking away from the text end. The caret
    /// must sit on the physical glyph boundary the renderer rasterizes at every
    /// index of a long draft, spaces included.
    #[test]
    fn the_caret_matches_the_physical_run_advance_at_device_scale_two() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let mut app = app();
        app.set_render_scale(2.0);
        let focus = app.theme.color(ColorToken::Focus);
        let value = "The quick  brown fox jumps over the lazy dog, then  two  more  spaces 100%";
        let caret = Rc::new(RefCell::new(0));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value(value)
                .with_focused(true)
                .with_wrapping(true)
                .with_font_size(15.0)
                .with_line_height(1.4)
                .with_caret(caret.clone()),
        );

        for at in 0..=value.chars().count() {
            *caret.borrow_mut() = at;
            let commands = render_element(&mut area, vec2f(3000.0, 60.0), &app);
            let run_x = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { origin, text, .. } if text == value => Some(origin.x),
                    _ => None,
                })
                .expect("the draft is drawn as one run");
            let bar = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. } if *color == focus => Some(*rect),
                    _ => None,
                })
                .expect("the focused field paints its caret");
            let prefix: String = value.chars().take(at).collect();
            let expected = advance_width(
                &prefix,
                15.0 * 2.0,
                FontWeight::Regular,
                FontFamily::System,
                false,
            ) / 2.0;
            assert!(
                (bar.min_x() - (run_x + expected)).abs() < 0.5,
                "the caret after {at} characters is at {}; the physical pen is at {}",
                bar.min_x(),
                run_x + expected
            );
        }
    }

    /// A selection's trailing edge is the caret's own pen, at the physical
    /// boundary: a selected line from the anchor to the end has to shade up to
    /// the glyph boundary the caret sits on.
    #[test]
    fn a_selections_edge_matches_the_physical_pen_at_device_scale_two() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let mut app = app();
        app.set_render_scale(2.0);
        let selected = app.theme.color(ColorToken::Selected);
        let value = "select this  run  to the end";
        let caret = Rc::new(RefCell::new(value.chars().count()));
        let anchor = Rc::new(RefCell::new(Some(0)));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value(value)
                .with_focused(true)
                .with_wrapping(true)
                .with_caret(caret)
                .with_anchor(anchor),
        );
        let commands = render_element(&mut area, vec2f(900.0, 40.0), &app);
        let underlay = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == selected => Some(*rect),
                _ => None,
            })
            .expect("the selection shades the line");
        let expected = advance_width(
            value,
            12.0 * 2.0,
            FontWeight::Regular,
            FontFamily::System,
            false,
        ) / 2.0;
        assert!(
            (underlay.max_x() - expected).abs() < 0.5,
            "the selection ends at {}; the physical pen is at {expected}",
            underlay.max_x()
        );
    }

    /// A long, unwrapped line keeps its caret on the pen past the visible edge:
    /// a host scrolls the field, it does not re-measure the caret, so the beam
    /// must be at the physical end of the run the scrolled viewport shows.
    #[test]
    fn a_long_unwrapped_line_keeps_the_caret_on_the_physical_pen() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let mut app = app();
        app.set_render_scale(2.0);
        let focus = app.theme.color(ColorToken::Focus);
        let value =
            "one long command with  several  spaces and then a tail that runs past the edge";
        let caret = Rc::new(RefCell::new(value.chars().count()));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value(value)
                .with_focused(true)
                .with_caret(caret),
        );
        let commands = render_element(&mut area, vec2f(140.0, 40.0), &app);
        let bar = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == focus => Some(*rect),
                _ => None,
            })
            .expect("the focused field paints its caret");
        let expected = advance_width(
            value,
            12.0 * 2.0,
            FontWeight::Regular,
            FontFamily::System,
            false,
        ) / 2.0;
        assert!(
            bar.min_x() > 140.0,
            "the caret is past the field's visible edge: {}",
            bar.min_x()
        );
        assert!(
            (bar.min_x() - expected).abs() < 0.5,
            "the scrolled caret is at {}; the physical pen is at {expected}",
            bar.min_x()
        );
    }

    /// The same physical boundary past a fold: at 2x the renderer can fit more
    /// characters on a row than a 1x measurement says, so the caret has to read
    /// its row and its pen from the wrapped run the rasterizer actually draws.
    #[test]
    fn a_folded_caret_stays_on_the_physical_pen_at_device_scale_two() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let mut app = app();
        app.set_render_scale(2.0);
        let focus = app.theme.color(ColorToken::Focus);
        let value = "one two three four five six seven eight nine ten  and  trailing  ";
        let caret = Rc::new(RefCell::new(0));
        let at = value.chars().count();
        *caret.borrow_mut() = at;
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value(value)
                .with_focused(true)
                .with_wrapping(true)
                .with_font_size(15.0)
                .with_line_height(1.4)
                .with_caret(caret),
        );
        let commands = render_element(&mut area, vec2f(180.0, 200.0), &app);
        let bar = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == focus => Some(*rect),
                _ => None,
            })
            .expect("the focused field paints its caret");

        let lines = text_lines(value, 15.0, 1.4, 180.0, 2.0);
        assert!(lines.len() > 1, "the draft folds over several rows");
        let starts = row_starts(&lines, value);
        let last = lines.len() - 1;
        let last_text: String = row_chars(&starts, last, value).into_iter().collect();
        let expected = advance_width(
            &last_text,
            15.0 * 2.0,
            FontWeight::Regular,
            FontFamily::System,
            false,
        ) / 2.0;
        assert!(
            (bar.min_x() - expected).abs() < 0.5,
            "the folded caret is at {}; the last row's physical pen is at {expected}",
            bar.min_x()
        );
        assert!(
            (bar.min_y() - lines[last].top).abs() < 0.5,
            "the caret is on the last row: {} against {}",
            bar.min_y(),
            lines[last].top
        );
    }

    /// A multi-line document row is painted by `Code`, which places the run at
    /// its logical origin and lets the renderer round the glyphs inside it at
    /// the device scale. The caret at the row's end must land on that physical
    /// pen, not on the logical sum of rounded glyphs.
    #[test]
    fn a_multiline_caret_matches_the_physical_mono_pen_at_device_scale_two() {
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let mut app = app();
        app.set_render_scale(2.0);
        let focus = app.theme.color(ColorToken::Focus);
        let value = "let label = format!(\"value: {alpha}  /  {beta}\")";
        let caret = Rc::new(RefCell::new(value.chars().count()));
        let mut area: Box<dyn Element> = Box::new(
            TextArea::new()
                .with_value(value)
                .with_focused(true)
                .with_multiline(true)
                .with_font_size(12.0)
                .with_line_height(1.2)
                .with_caret(caret),
        );
        let commands = render_element(&mut area, vec2f(900.0, 60.0), &app);
        let cell = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. } if *color == focus => Some(*rect),
                _ => None,
            })
            .expect("the document row paints its block caret");
        let expected = advance_width(
            value,
            12.0 * 2.0,
            FontWeight::Regular,
            FontFamily::Mono,
            false,
        ) / 2.0;
        assert!(
            (cell.min_x() - expected).abs() < 0.5,
            "the document caret is at {}; the physical mono pen is at {expected}",
            cell.min_x()
        );
    }

    /// A press on a folded field lands on the row under the pointer: the row
    /// the press reaches is the row the beam enters, at its own column.
    #[test]
    fn a_press_on_a_folded_field_lands_on_the_row_under_the_pointer() {
        use crate::platform::text_atlas::{row_starts, wrapped_lines};

        let app = app();
        let width = 120.0;
        let value = "one two three four five six seven eight nine ten";
        let caret = Rc::new(RefCell::new(0));
        let mut area = TextArea::new()
            .with_value(value)
            .with_focused(true)
            .with_wrapping(true)
            .with_full_width(true)
            .with_caret(caret.clone());
        area.layout(
            SizeConstraint::loose(Vector2F::new(width, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        area.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);
        let lines = wrapped_lines(
            value,
            TEXT_FONT_SIZE,
            TEXT_LINE_HEIGHT,
            width,
            FontWeight::Regular,
            FontFamily::System,
            false,
        );
        assert!(
            lines.len() > 1,
            "the draft folds over several rows: {value:?}"
        );
        // The break consumed the space between the rows, so the second row
        // starts after it: the press lands on the row's first character.
        let second = row_starts(&lines, value)[1];
        let mut event_ctx = EventContext::default();
        assert!(area.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(0.0, lines[1].top + 4.0),
                button: 0,
            },
            &mut event_ctx,
            &app,
        ));
        assert_eq!(
            *caret.borrow(),
            second,
            "a press at the left edge of the second row puts the beam at its \
             first character"
        );
    }

    /// A paste writes what the system holds at the beam, and a copy or a cut
    /// takes the selected characters: the chords a text input answers.
    #[test]
    fn copy_cut_and_paste_read_and_write_the_host_clipboard() {
        let app = app();
        let clipboard = FakeClipboard::new(" there");
        let caret = Rc::new(RefCell::new(5));
        let anchor = Rc::new(RefCell::new(None));
        let mut area = TextArea::new()
            .with_value("hello world")
            .with_focused(true)
            .with_caret(caret.clone())
            .with_anchor(anchor.clone())
            .with_clipboard(clipboard.handle());
        let mut ctx = EventContext::default();

        assert!(area.dispatch_event(&command_key("v"), &mut ctx, &app));
        assert_eq!(
            area.value(),
            "hello there world",
            "the paste lands where the beam was"
        );
        assert_eq!(*caret.borrow(), 11, "and the beam moves past it");

        // Shift+Home selects back to the start: a copy takes that range, a cut
        // takes it out of the draft.
        assert!(area.dispatch_event(&shift_key("Home"), &mut ctx, &app));
        assert_eq!(
            *anchor.borrow(),
            Some(11),
            "the selection starts at the beam"
        );
        assert_eq!(*caret.borrow(), 0, "and runs to the start of the line");
        assert!(area.dispatch_event(&command_key("c"), &mut ctx, &app));
        assert_eq!(
            clipboard.text(),
            "hello there",
            "the copy took the selection"
        );
        assert_eq!(area.value(), "hello there world", "and changed nothing");

        assert!(area.dispatch_event(&command_key("x"), &mut ctx, &app));
        assert_eq!(
            clipboard.text(),
            "hello there",
            "the cut carries the same text"
        );
        assert_eq!(area.value(), " world", "and takes it out of the draft");
        assert_eq!(*caret.borrow(), 0, "leaving the beam where it began");
    }

    /// Select-all then copy is how a whole draft leaves the field, and a paste
    /// into a one-line field keeps one line.
    #[test]
    fn select_all_copies_the_whole_draft_and_a_paste_stays_one_line() {
        let app = app();
        let clipboard = FakeClipboard::new("first\nsecond");
        let caret = Rc::new(RefCell::new(0));
        let anchor = Rc::new(RefCell::new(None));
        let mut area = TextArea::new()
            .with_value("first")
            .with_focused(true)
            .with_caret(caret.clone())
            .with_anchor(anchor.clone())
            .with_clipboard(clipboard.handle());
        let mut ctx = EventContext::default();

        assert!(area.dispatch_event(&command_key("a"), &mut ctx, &app));
        assert_eq!(*anchor.borrow(), Some(0), "select-all anchors at the start");
        assert_eq!(*caret.borrow(), 5, "and puts the beam at the end");
        assert!(area.dispatch_event(&command_key("c"), &mut ctx, &app));
        assert_eq!(clipboard.text(), "first", "the whole draft is copied");

        // The system holds a two-line draft when the paste arrives.
        clipboard.set("first\nsecond");
        assert!(area.dispatch_event(&command_key("v"), &mut ctx, &app));
        assert_eq!(
            area.value(),
            "first second",
            "a multi-line paste into a one-line field keeps one line"
        );
    }

    /// With no clipboard wired, the chords stay the app's: a field never
    /// swallows a shortcut it does not answer.
    #[test]
    fn a_field_without_a_clipboard_leaves_the_chords_to_the_app() {
        let app = app();
        let mut area = TextArea::new().with_value("draft").with_focused(true);
        let mut ctx = EventContext::default();
        assert!(!area.dispatch_event(&command_key("v"), &mut ctx, &app));
        assert_eq!(area.value(), "draft");
    }

    /// Every printable character the platform can produce reaches the draft:
    /// letters, Unicode scalars, composed dead-key text and an IME commit are
    /// inserted whole at the beam; named keys and control characters are not.
    #[test]
    fn printable_text_including_unicode_and_composed_runs_lands_at_the_beam() {
        let app = app();
        let caret = Rc::new(RefCell::new(0));
        let mut area = TextArea::new()
            .with_focused(true)
            .with_caret(caret.clone());
        let mut ctx = EventContext::default();
        let mut press = |area: &mut TextArea, key: &str, modifiers| {
            area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers,
                },
                &mut ctx,
                &app,
            )
        };
        for key in ["e", "é", "ñ", "中", "😀"] {
            assert!(press(&mut area, key, Default::default()), "inserts {key:?}");
        }
        // A dead-key fallback can deliver the dead character plus the base in
        // one OS text run; an IME commit likewise delivers a whole word.
        assert!(press(&mut area, "´e", Default::default()));
        assert!(press(&mut area, "你好", Default::default()));
        assert_eq!(area.value(), "eéñ中😀´e你好");
        assert_eq!(*caret.borrow(), 9, "the beam advances by characters");
        assert!(
            !press(&mut area, "Tab", Default::default()),
            "a named navigation key is not text"
        );
        assert!(
            !press(&mut area, "\u{7}", Default::default()),
            "a control character is not printable text"
        );
        assert_eq!(area.value(), "eéñ中😀´e你好", "neither changed the draft");
    }

    /// AltGr reports Ctrl+Alt on Windows/Linux while producing a printable
    /// character; the character lands in the draft rather than being dropped
    /// as a chord.
    #[test]
    fn altgr_printable_text_is_inserted_while_chords_stay_shortcuts() {
        let app = app();
        let mut area = TextArea::new().with_focused(true);
        let mut ctx = EventContext::default();
        let altgr = ModifiersState {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        assert!(area.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "€".to_string(),
                modifiers: altgr,
            },
            &mut ctx,
            &app,
        ));
        assert_eq!(area.value(), "€");
        assert!(
            !area.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "s".to_string(),
                    modifiers: ModifiersState {
                        ctrl: true,
                        ..Default::default()
                    },
                },
                &mut ctx,
                &app,
            ),
            "Ctrl+S stays a shortcut"
        );
        assert_eq!(area.value(), "€");
    }

    /// A Unicode / multi-line paste keeps its characters and lands at the beam
    /// in a one-line draft (folded to spaces), replacing a selection.
    #[test]
    fn unicode_paste_replaces_the_selection_at_the_shared_caret() {
        let app = app();
        let clipboard = FakeClipboard::new("héllo\n世界");
        let caret = Rc::new(RefCell::new(2));
        let anchor = Rc::new(RefCell::new(Some(0)));
        let mut area = TextArea::new()
            .with_value("abcd")
            .with_focused(true)
            .with_caret(caret.clone())
            .with_anchor(anchor.clone())
            .with_clipboard(clipboard.handle());
        let mut ctx = EventContext::default();
        assert!(area.dispatch_event(&command_key("v"), &mut ctx, &app));
        assert_eq!(area.value(), "héllo 世界cd", "the paste replaces the selection");
        assert_eq!(*caret.borrow(), 8, "the beam lands after the pasted chars");
    }

    /// Wrapping a multi-line buffer folds a long line into visual rows, keeps
    /// the gutter number only on the first row and keeps every character.
    #[test]
    fn a_wrapped_multiline_buffer_folds_long_lines_and_keeps_the_gutter() {
        let app = app();
        let value = "alpha_token beta_token gamma_token delta_token epsilon_token zeta_token eta_token theta_token";
        let render = |wrap: bool| -> Vec<crate::render::RenderCommand> {
            let mut area: Box<dyn Element> = Box::new(
                TextArea::new()
                    .with_value(value)
                    .with_multiline(true)
                    .with_line_numbers(5)
                    .with_wrapping(wrap)
                    .with_font_size(12.0)
                    .with_line_height(1.35)
                    .with_min_height(0.0),
            );
            crate::test_util::render_element(&mut area, vec2f(180.0, 200.0), &app)
        };
        let commands = render(true);
        let row_y = |needle: &str| -> Option<f32> {
            commands.iter().find_map(|command| match command {
                crate::render::RenderCommand::DrawText { text, origin, .. }
                    if text.contains(needle) =>
                {
                    Some(origin.y)
                }
                _ => None,
            })
        };
        let alpha_y = row_y("alpha_token").expect("wrapped start is drawn");
        let theta_y = row_y("theta_token").expect("wrapped end is drawn");
        assert!(
            theta_y > alpha_y + 1.0,
            "the long line folds across rows: {alpha_y} -> {theta_y}"
        );
        let numbers = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    crate::render::RenderCommand::DrawText { text, .. } if text.trim() == "1"
                )
            })
            .count();
        assert_eq!(numbers, 1, "the line number is drawn once");
        let joined: String = commands
            .iter()
            .filter_map(|command| match command {
                crate::render::RenderCommand::DrawText { text, .. }
                    if text.contains("alpha_token")
                        || text.contains("theta_token")
                        || text.contains("gamma_token") =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        for token in ["alpha_token", "gamma_token", "theta_token"] {
            assert!(joined.contains(token), "the wrapped content keeps {token:?}");
        }
        let unwrapped = render(false);
        let y_of = |needle: &str| -> Option<f32> {
            unwrapped.iter().find_map(|command| match command {
                crate::render::RenderCommand::DrawText { text, origin, .. }
                    if text.contains(needle) =>
                {
                    Some(origin.y)
                }
                _ => None,
            })
        };
        assert_eq!(
            y_of("alpha_token"),
            y_of("theta_token"),
            "turning wrapping off returns the line to one row"
        );
    }

    /// Typing over a selection replaces it in a one-line field too, the same
    /// as it does in a multi-line buffer.
    #[test]
    fn typing_over_a_selection_replaces_it_in_a_single_line_field() {
        let app = app();
        let caret = Rc::new(RefCell::new(4));
        let anchor = Rc::new(RefCell::new(Some(1)));
        let mut area = TextArea::new()
            .with_value("abcd")
            .with_focused(true)
            .with_caret(caret.clone())
            .with_anchor(anchor.clone());
        let mut ctx = EventContext::default();
        assert!(area.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "X".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        ));
        assert_eq!(area.value(), "aX");
        assert_eq!(*caret.borrow(), 2);
    }
}
