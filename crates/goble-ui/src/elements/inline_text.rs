use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::interactive::{handle_mouse_event, InteractiveState};
use crate::elements::text_selection::{RunMetrics, SelectableText, SelectionRun};
use crate::elements::{
    chat_typography, AppContext, Element, EventContext, IconName, LayoutContext, PaintContext,
    Point, SizeConstraint, FILE_ATTACHMENT_TAG_ICON_GAP, FILE_ATTACHMENT_TAG_RADIUS,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, Vector2F};
use crate::platform::icon_atlas::colored_icon_details;
use crate::platform::text_atlas::{
    advance_width, advance_width_exact, measure_text_family, wrapped_lines, FontWeight,
};
use crate::theme::{ColorToken, FontFamily};

const DEFAULT_FONT_SIZE: f32 = 12.0;
const DEFAULT_LINE_HEIGHT: f32 = 1.2;
/// The room the code chip keeps on each side of its run. Both sides take the
/// same amount: the chip is measured from the run's advances, not from the ink,
/// so a glyph's own side bearing cannot push the box off centre.
const CODE_BG_PAD: f32 = 1.5;
/// The code chip's corner radius. Small enough to read as a highlight rather
/// than a control, rounded enough to match the reference's pill.
const CODE_BG_RADIUS: f32 = 4.0;
/// How far the live Appearance accent is pulled toward the bubble before it
/// becomes a code chip's fill. This is deliberately heavy: the chip is a quiet
/// highlight under readable accent ink, not a second accent surface. The base
/// is the bubble's own background (the user bubble's raised surface, or the
/// assistant's content background), so the tint sits on the surface it is
/// drawn over.
pub const CODE_CHIP_BG_MIX: f32 = crate::elements::accent::CHIP_BG_MIX;
/// The room between an inline glyph and the run it leads.
const ICON_GAP: f32 = 4.0;
/// How far the hover/focus chip reaches outside an inline mention's icon+name.
/// The chip only paints: the inline layout reserves no horizontal room for it,
/// so at rest the mention flows with the same word spaces as the prose around
/// it and hovering never moves the text.
const INLINE_MENTION_CHIP_PAD_X: f32 = 3.0;
/// The vertical inset of the hover/focus chip around the mention's icon+name.
const INLINE_MENTION_CHIP_PAD_Y: f32 = 2.0;

/// The square size of an inline file mention's icon. It tracks the surrounding
/// prose size so the icon and the basename share one visual line.
fn inline_mention_icon_size(font_size: f32, line_h: f32) -> f32 {
    font_size.min(line_h).max(0.0)
}

/// The horizontal room an inline mention spends before its basename: the icon
/// plus the small gap between icon and name. No outer padding is included; the
/// resting mention has no box of its own outside the icon+basename.
fn inline_mention_chrome(font_size: f32, line_h: f32) -> f32 {
    inline_mention_icon_size(font_size, line_h) + FILE_ATTACHMENT_TAG_ICON_GAP
}

/// The tight chip painted around an inline mention on hover/focus.
fn inline_mention_chip_rect(
    base: Vector2F,
    width: f32,
    font_size: f32,
    line_h: f32,
) -> crate::geometry::RectF {
    let icon_size = inline_mention_icon_size(font_size, line_h);
    let optical = chat_typography::text_optical_centre(font_size);
    rectf(
        base.x - INLINE_MENTION_CHIP_PAD_X,
        base.y + optical - icon_size * 0.5 - INLINE_MENTION_CHIP_PAD_Y,
        width.max(1.0) + INLINE_MENTION_CHIP_PAD_X * 2.0,
        icon_size + INLINE_MENTION_CHIP_PAD_Y * 2.0,
    )
}

/// The pointer target of an inline mention: its prose line box widened to the
/// painted chip so entering the chip always hits the mention, even though the
/// chip may paint a point above or below the line box.
fn inline_mention_hit_rect(
    base: Vector2F,
    width: f32,
    font_size: f32,
    line_h: f32,
) -> crate::geometry::RectF {
    let chip = inline_mention_chip_rect(base, width, font_size, line_h);
    let line = rectf(base.x, base.y, width.max(1.0), line_h);
    let min_x = line.min_x().min(chip.min_x());
    let min_y = line.min_y().min(chip.min_y());
    let max_x = line.max_x().max(chip.max_x());
    let max_y = line.max_y().max(chip.max_y());
    rectf(min_x, min_y, max_x - min_x, max_y - min_y)
}

/// A single run of text with a resolved appearance, used by [`InlineText`].
#[derive(Clone)]
pub struct TextSpan {
    pub text: String,
    pub weight: FontWeight,
    pub family: FontFamily,
    pub italic: bool,
    /// Draw a rule under the run. Terminal output carries underline as an SGR
    /// attribute; prose never sets it.
    pub underline: bool,
    /// Draw a rule through the run, as terminal output's strikeout does.
    pub strikeout: bool,
    pub color: ColorU,
    pub background: Option<ColorU>,
    /// A glyph drawn at the run's left edge, inside its background box. A file
    /// mention leads with its file-type icon and a link with the link mark, so
    /// a run of prose names what it points at without a second element.
    pub icon: Option<IconName>,
    /// The glyph's colour. `None` draws it in the run's own colour.
    pub icon_color: Option<ColorU>,
    /// A full-colour file-type icon name (for example `file-rust`) leading a
    /// file mention tag. The mention is painted as one atomic inline tag with
    /// its basename, a plain resting state and a chip on hover/focus.
    pub file_icon: Option<IconName>,
    /// The full workspace path a file mention carries as its accessibility
    /// label (with any `:line` suffix), never in visible prose and never as a
    /// visible hover tooltip.
    pub file_path: Option<String>,
    /// Whether this run (a file mention) has keyboard focus.
    pub focused: bool,
    /// When set, this run is a live hit target: a click on it invokes the
    /// callback. A link carries one so the span the app painted is the thing
    /// the click lands on, not just text styled as a link.
    pub on_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
}

impl TextSpan {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            weight: FontWeight::Regular,
            family: FontFamily::System,
            italic: false,
            underline: false,
            strikeout: false,
            color: ColorU::default(),
            background: None,
            icon: None,
            icon_color: None,
            file_icon: None,
            file_path: None,
            focused: false,
            on_click: None,
        }
    }

    pub fn with_weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn with_italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }

    pub fn with_underline(mut self, underline: bool) -> Self {
        self.underline = underline;
        self
    }

    pub fn with_strikeout(mut self, strikeout: bool) -> Self {
        self.strikeout = strikeout;
        self
    }

    pub fn with_family(mut self, family: FontFamily) -> Self {
        self.family = family;
        self
    }

    pub fn with_color(mut self, color: impl Into<ColorU>) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_background(mut self, color: impl Into<ColorU>) -> Self {
        self.background = Some(color.into());
        self
    }

    /// Lead the run with `icon`, drawn inside the run's background box.
    pub fn with_icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Draw the leading icon in its own colour instead of the run's.
    pub fn with_icon_color(mut self, color: impl Into<ColorU>) -> Self {
        self.icon_color = Some(color.into());
        self
    }

    /// Make this run a full-colour file-type mention tag.
    pub fn with_file_icon(mut self, icon: IconName) -> Self {
        self.file_icon = Some(icon);
        self
    }

    /// Carry the mention's full workspace path as its accessibility label.
    /// It is never painted as a visible tooltip or prose.
    pub fn with_file_path(mut self, path: impl Into<String>) -> Self {
        self.file_path = Some(path.into());
        self
    }

    /// The accessible label of this run: the full path/line for a file
    /// mention, `None` for ordinary prose. Never painted.
    pub fn accessibility_label(&self) -> Option<&str> {
        self.file_path.as_deref()
    }

    /// Paint the file mention as keyboard-focused (chip + focus ring).
    pub fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Make this run a live hit target: a click completed inside its placed
    /// bounds invokes `callback`.
    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }
}

struct PlacedSpan {
    x: f32,
    y: f32,
    /// The room the renderer is given for the run: at least its rounded
    /// advance, so fontdue never wraps inside a run the flow placed whole.
    max_width: f32,
    /// The pen distance the run actually covers. This is the *exact* advance
    /// (the renderer's fractional glyph positions, with no per-glyph rounding),
    /// so the next run starts where the glyphs actually stop instead of a pixel
    /// per character to the right.
    width: f32,
    /// The rounded advance the wrap budget is measured with. Kept beside
    /// `width` so a run merged from several words can still be given the room
    /// fontdue's rounded line breaking expects.
    budget: f32,
    /// A word wider than the paragraph, drawn wrapped inside it. Its `width`
    /// is the wrapped ink, not the single-line pen end, so the exact-end pass
    /// must leave it alone.
    over_wide: bool,
    span: TextSpan,
    /// Pointer-interaction state for this run, tracked only when it is a hit
    /// target. It is reset by the per-frame rebuild, and `handle_mouse_event`
    /// fires a click on any release inside the bounds regardless.
    state: InteractiveState,
}

/// Renders a sequence of [`TextSpan`]s as a single wrapping text flow.
///
/// This is what lets a paragraph mix bold/italic/inline-code/link spans without
/// breaking each span onto its own line the way the old per-fragment bubble did.
pub struct InlineText {
    spans: Vec<TextSpan>,
    font_size: f32,
    line_height: f32,
    /// Draw each run's background as the exact box its advance covers, the way
    /// a terminal paints a cell. Off, a background is the padded code chip
    /// prose wants.
    cell_backgrounds: bool,
    /// Report the flow's own longest line instead of the full constraint: a
    /// user bubble hugs its text instead of stretching to its cap. Assistant
    /// prose keeps the full paragraph width.
    fit_content: bool,
    placed: Vec<PlacedSpan>,
    /// When set, every visual row this flow draws is recorded here so a
    /// surface can select and copy the text. See [`SelectableText`].
    selection: Option<Rc<RefCell<SelectableText>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl InlineText {
    pub fn new(spans: Vec<TextSpan>) -> Self {
        Self {
            spans,
            font_size: DEFAULT_FONT_SIZE,
            line_height: DEFAULT_LINE_HEIGHT,
            cell_backgrounds: false,
            fit_content: false,
            placed: Vec::new(),
            selection: None,
            size: None,
            origin: None,
        }
    }

    /// Record each visual row this flow draws into `selection`, so a pointer can
    /// select the paragraph and copy it.
    pub fn with_text_selection(mut self, selection: Rc<RefCell<SelectableText>>) -> Self {
        self.selection = Some(selection);
        self
    }

    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    pub fn with_line_height(mut self, line_height: f32) -> Self {
        self.line_height = line_height;
        self
    }

    /// Paint run backgrounds as exact cell fills: no padding and no corner, and
    /// blank runs included. This is how a terminal draws a background-coloured
    /// cell, where the spaces are part of the band.
    pub fn with_cell_backgrounds(mut self, cell: bool) -> Self {
        self.cell_backgrounds = cell;
        self
    }

    /// Size the flow to its longest drawn line (capped by the constraint)
    /// rather than claiming the constraint's full width. A user message is a
    /// bubble that hugs its words; the agent's prose keeps the full column.
    pub fn with_fit_content(mut self, fit: bool) -> Self {
        self.fit_content = fit;
        self
    }

    /// The paragraph broken into the units a line may break between: each run of
    /// non-whitespace, plus the whitespace that follows it. The run carries the
    /// index of the span it came from, so the style is read once and each unit
    /// stays cheap to hold.
    ///
    /// Every whitespace character becomes a space: the rasterizer breaks a run
    /// on a hard line break it finds in it, at a place the flow that placed the
    /// run never accounted for.
    fn atoms(&self) -> Vec<(usize, String, bool)> {
        let mut atoms = Vec::new();
        for (index, span) in self.spans.iter().enumerate() {
            let mut run = String::new();
            let mut run_is_space = false;
            for character in span.text.chars() {
                let is_space = character.is_whitespace();
                if !run.is_empty() && is_space != run_is_space {
                    atoms.push((index, std::mem::take(&mut run), run_is_space));
                }
                run_is_space = is_space;
                run.push(if is_space { ' ' } else { character });
            }
            if !run.is_empty() {
                atoms.push((index, run, run_is_space));
            }
        }
        atoms
    }
}

/// Both runs are drawn the same way, so a line of them is one drawn run.
fn same_style(a: &TextSpan, b: &TextSpan) -> bool {
    a.weight == b.weight
        && a.family == b.family
        && a.italic == b.italic
        && a.underline == b.underline
        && a.strikeout == b.strikeout
        && a.color == b.color
        && a.background == b.background
        && a.icon == b.icon
        && a.icon_color == b.icon_color
        && a.file_icon == b.file_icon
        && a.file_path == b.file_path
        && a.focused == b.focused
        && match (&a.on_click, &b.on_click) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
}

/// The wrap width a drawn run is given: the space left on its line.
fn drawn_width(max_width: f32, cursor_x: f32) -> f32 {
    max_width - cursor_x
}

/// The wrap width of a run the flow has already decided fits on its line: as
/// [`drawn_width`], but never less than the run's own advance. fontdue breaks a
/// run whose advances overrun the width it was given, and it breaks on the sum
/// of the rounded advances, so a width a fraction of a pixel short of that sum
/// drops the run's last word onto a line the flow never reserved for it.
fn drawn_run_width(max_width: f32, cursor_x: f32, advance: f32) -> f32 {
    drawn_width(max_width, cursor_x).max(advance)
}

/// Add a run to the flow, appending it to the previous run when the two are
/// adjacent on the same line and styled alike. A line of one style then draws
/// as one run — one underline, one colour — rather than one per word.
fn push_chunk(placed: &mut Vec<PlacedSpan>, chunk: PlacedSpan, max_width: f32) {
    // An inline glyph or a file mention tag is its own placed run: merging a
    // word into it would move its background and its click target.
    if chunk.span.icon.is_some() || chunk.span.file_icon.is_some() {
        placed.push(chunk);
        return;
    }
    if let Some(last) = placed.last_mut() {
        let adjacent =
            (last.y - chunk.y).abs() < 0.5 && (last.x + last.width - chunk.x).abs() < 0.5;
        if adjacent
            && last.span.icon.is_none()
            && last.span.file_icon.is_none()
            && same_style(&last.span, &chunk.span)
        {
            last.span.text.push_str(&chunk.span.text);
            last.width += chunk.width;
            last.budget += chunk.budget;
            last.over_wide |= chunk.over_wide;
            // The merged run needs room for the rounded advances it now holds,
            // which is what its own wrap width has to cover.
            last.max_width = drawn_run_width(max_width, last.x, last.budget);
            return;
        }
    }
    placed.push(chunk);
}

/// Start a new run at the exact end of the run before it.
///
/// The flow budgets wrapped words with `advance_width`, whose per-glyph
/// rounding keeps fontdue from breaking a run it was told fits. The renderer
/// still draws each glyph at its fractional position, so chaining a bold run
/// onto a plain one with that rounded advance leaves up to a pixel per
/// character of extra gap — read as a doubled space at an ordinary
/// plain/bold boundary. A run of one style is merged into a single placed
/// chunk and drawn whole, so only the start of a *different* style needs the
/// exact correction.
fn align_after_last_run(
    placed: &mut [PlacedSpan],
    cursor_x: &mut f32,
    cursor_budget: &mut f32,
    y: f32,
    font_size: f32,
    render_scale: f32,
    next: &TextSpan,
) {
    let Some(last) = placed.last_mut() else {
        return;
    };
    if (last.y - y).abs() >= 0.5
        || last.span.icon.is_some()
        || last.span.text.is_empty()
        || same_style(&last.span, next)
    {
        return;
    }
    if last.span.file_icon.is_some() {
        // The mention's placed width already includes its icon and padding;
        // the following run starts at its supplied end, not at the end of the
        // bare label glyphs.
        *cursor_x = last.x + last.width;
        *cursor_budget = last.x + last.budget;
        return;
    }
    // A mention's icon starts where a normal next word after the same space
    // starts on the prose line. The renderer lays the run out at the frame's
    // device scale and rounds glyph advances to physical pixels there, so a
    // mention boundary measures the preceding run at that same physical size
    // and divides back rather than using the 1x budget.
    let exact = if next.file_icon.is_some() {
        advance_width(
            &last.span.text,
            font_size * render_scale,
            last.span.weight,
            last.span.family,
            last.span.italic,
        ) / render_scale
    } else {
        advance_width_exact(
            &last.span.text,
            font_size,
            last.span.weight,
            last.span.family,
            last.span.italic,
        )
    };
    last.width = exact;
    *cursor_x = last.x + exact;
    // The wrap budget stays on the rounded pen so a following word is never
    // placed where fontdue's own line breaking would break it. The previous
    // run keeps the room it was already given for its own draw call.
    *cursor_budget = last.x + last.budget;
}

impl Default for InlineText {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Element for InlineText {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let _ = ctx;
        let max_width = if constraint.max.x.is_finite() && constraint.max.x > 0.0 {
            constraint.max.x
        } else {
            f32::INFINITY
        };
        let line_h = self.font_size * self.line_height;
        let render_scale = app.render_scale().max(f32::EPSILON);

        let mut cursor_x = 0.0;
        // The rounded-advance pen, kept beside the exact one. A run is only
        // allowed to hold what fontdue's rounded line breaking will draw on
        // this line; the exact pen then places those same glyphs where they
        // land, without the rounding drift reaching the next run.
        let mut cursor_budget = 0.0;
        let mut cursor_y = 0.0;
        // Whether the line under the cursor already holds a word. An empty line
        // never breaks, so the first word of a line is placed even when it is
        // wider than the paragraph.
        let mut line_has_word = false;
        // The whitespace before the word being placed, held back until that word
        // is known to land on the current line: a break drops the space instead
        // of leaving a gap at the end of the line.
        let mut pending_space: Option<(usize, String, f32, f32)> = None;
        let mut placed: Vec<PlacedSpan> = Vec::with_capacity(self.spans.len());
        let mut bottom = 0.0;
        // Each span's leading glyph is placed once, in front of its first word,
        // so a run that wraps keeps its glyph on the word's first line.
        let mut pending_icons: Vec<bool> =
            self.spans.iter().map(|span| span.icon.is_some()).collect();

        // Words, not whole spans, are what a line breaks between: filling a line
        // to its edge is what makes a paragraph read as one column of text. A
        // span placed whole into the space left on a line would make the rest of
        // the paragraph a second, narrow column beside it.
        for (index, text, is_space) in self.atoms() {
            let span = self.spans[index].clone();
            // The advance, not the measurement: the measurement is the extent
            // of the ink, which is a side bearing narrower than the room the
            // run takes up, and the renderer lays the run out by its advances.
            // Whitespace above all measures as nothing at all. This is the
            // rounded advance fontdue budgets with; the exact glyph end is
            // applied only where a style boundary starts a new run (see
            // `align_after_last_run`), which is cheap and leaves the wrap
            // budget alone.
            let advance =
                advance_width(&text, self.font_size, span.weight, span.family, span.italic);
            let budget = advance;

            if is_space {
                // A terminal paints a cell's background for every column it
                // covers, blank ones included, so a styled space is placed where
                // it stands instead of held back for the word after it.
                if self.cell_backgrounds && span.background.is_some() {
                    let mut space_span = span;
                    space_span.text = text;
                    push_chunk(
                        &mut placed,
                        PlacedSpan {
                            x: cursor_x,
                            y: cursor_y,
                            max_width: drawn_run_width(max_width, cursor_x, budget),
                            width: advance,
                            budget,
                            over_wide: false,
                            span: space_span,
                            state: InteractiveState::default(),
                        },
                        max_width,
                    );
                    cursor_x += advance;
                    cursor_budget += budget;
                } else {
                    pending_space = Some((index, text, advance, budget));
                }
                continue;
            }

            let is_mention = span.file_icon.is_some();
            let mention_chrome = if is_mention {
                inline_mention_chrome(self.font_size, line_h)
            } else {
                0.0
            };
            // The mention's basename is prose: it uses the paragraph's own font
            // size and family, so it shares the line's baseline and cap band.
            // Its exact pen ends where the glyphs stop, while the wrap budget
            // keeps the rounded advance fontdue's line breaking expects.
            let mention_budget = if is_mention {
                advance + mention_chrome
            } else {
                advance
            };
            let mention_width = if is_mention {
                // The renderer lays the basename out at the frame's device
                // scale and rounds each glyph's advance to a physical pixel.
                // Measure the basename at that same physical size and divide
                // back so the icon+basename occupy exactly the room the drawn
                // glyphs take, keeping the following word space normal.
                advance_width(
                    &text,
                    self.font_size * render_scale,
                    span.weight,
                    span.family,
                    span.italic,
                ) / render_scale
                    + mention_chrome
            } else {
                advance
            };
            let gap = pending_space.as_ref().map(|(_, _, _, b)| *b).unwrap_or(0.0);
            let icon_advance = if pending_icons[index] {
                self.font_size + ICON_GAP
            } else {
                0.0
            };
            // A single word wider than the paragraph is drawn wrapped inside it,
            // and the flow restarts under the lines that word took. What it then
            // occupies is those lines, not the one width it asked for.
            let wide_advance = mention_budget;
            let over_wide = !is_mention && budget > max_width;
            if line_has_word && cursor_budget + gap + icon_advance + wide_advance > max_width {
                // Break to a new line and drop the space that was held back.
                cursor_y += line_h;
                cursor_x = 0.0;
                cursor_budget = 0.0;
                pending_space = None;
            }

            if let Some((space_index, space_text, space_advance, space_budget)) =
                pending_space.take()
            {
                // The space in front of an over-wide word is dropped: that word
                // is drawn wrapped inside the full width and starts at the left
                // edge, so a space before it would only shift its wrap.
                if !over_wide && cursor_budget + space_budget <= max_width {
                    let mut space_span = self.spans[space_index].clone();
                    space_span.text = space_text;
                    push_chunk(
                        &mut placed,
                        PlacedSpan {
                            x: cursor_x,
                            y: cursor_y,
                            max_width: drawn_run_width(max_width, cursor_x, space_budget),
                            width: space_advance,
                            budget: space_budget,
                            over_wide: false,
                            span: space_span,
                            state: InteractiveState::default(),
                        },
                        max_width,
                    );
                    cursor_x += space_advance;
                    cursor_budget += space_budget;
                }
            }

            if pending_icons[index] {
                pending_icons[index] = false;
                let mut icon_span = self.spans[index].clone();
                icon_span.text.clear();
                push_chunk(
                    &mut placed,
                    PlacedSpan {
                        x: cursor_x,
                        y: cursor_y,
                        max_width: drawn_run_width(max_width, cursor_x, icon_advance),
                        width: icon_advance,
                        budget: icon_advance,
                        over_wide: false,
                        span: icon_span,
                        state: InteractiveState::default(),
                    },
                    max_width,
                );
                cursor_x += icon_advance;
                cursor_budget += icon_advance;
            }

            if is_mention {
                let mut mention_span = span;
                mention_span.text = text;
                mention_span.icon = None;
                mention_span.icon_color = None;
                mention_span.background = None;
                align_after_last_run(
                    &mut placed,
                    &mut cursor_x,
                    &mut cursor_budget,
                    cursor_y,
                    self.font_size,
                    render_scale,
                    &mention_span,
                );
                let run_width = drawn_run_width(max_width, cursor_x, mention_budget);
                push_chunk(
                    &mut placed,
                    PlacedSpan {
                        x: cursor_x,
                        y: cursor_y,
                        max_width: run_width,
                        width: mention_width,
                        budget: mention_budget,
                        over_wide: false,
                        span: mention_span,
                        state: InteractiveState::default(),
                    },
                    max_width,
                );
                cursor_x += mention_width;
                cursor_budget += mention_budget;
                line_has_word = true;
                bottom = cursor_y + line_h;
                continue;
            }

            let (width, height) = if over_wide {
                let wrapped = measure_text_family(
                    &text,
                    self.font_size,
                    self.line_height,
                    max_width,
                    span.weight,
                    span.family,
                    span.italic,
                );
                (wrapped.x, wrapped.y)
            } else {
                (advance, line_h)
            };
            // A run the flow placed whole on its line is given at least its own
            // rounded advance; the over-wide one is given the space left on the
            // line, which is narrower than its advance because it is to break
            // there.
            let run_width = if over_wide {
                drawn_width(max_width, cursor_x)
            } else {
                drawn_run_width(max_width, cursor_x, budget)
            };
            let mut word_span = span;
            word_span.text = text;
            // The glyph belongs to the run's first placed piece; the word it
            // leads is an ordinary run that can merge with the words after it.
            word_span.icon = None;
            word_span.icon_color = None;
            // A new style starts exactly where the previous run's glyphs stop,
            // not a rounded-up pixel per character later. Runs of one style
            // merge and keep their shared origin, so this costs one exact
            // measurement per style boundary rather than one per word.
            align_after_last_run(
                &mut placed,
                &mut cursor_x,
                &mut cursor_budget,
                cursor_y,
                self.font_size,
                render_scale,
                &word_span,
            );
            push_chunk(
                &mut placed,
                PlacedSpan {
                    x: cursor_x,
                    y: cursor_y,
                    max_width: run_width,
                    width,
                    budget,
                    over_wide,
                    span: word_span,
                    state: InteractiveState::default(),
                },
                max_width,
            );
            bottom = cursor_y + height;

            if over_wide {
                cursor_y += height;
                cursor_x = 0.0;
                cursor_budget = 0.0;
                line_has_word = false;
            } else {
                cursor_x += width;
                cursor_budget += budget;
                line_has_word = true;
            }
        }

        // The last run on each line has no following style to start, so the
        // exact-end correction above never ran for it. Give it its own exact
        // pen width too: the row's intrinsic width, a code chip's box and a
        // selection band all describe what the glyphs really cover, and a
        // bubble that hugs its text must not budget a rounded-up pixel per
        // character it does not use.
        for index in 0..placed.len() {
            let last_on_line = placed
                .get(index + 1)
                .is_none_or(|next| (next.y - placed[index].y).abs() >= 0.5);
            let run = &mut placed[index];
            if last_on_line
                && !run.over_wide
                && run.span.icon.is_none()
                && run.span.file_icon.is_none()
                && !run.span.text.is_empty()
            {
                run.width = advance_width_exact(
                    &run.span.text,
                    self.font_size,
                    run.span.weight,
                    run.span.family,
                    run.span.italic,
                );
            }
        }

        let height = if placed.is_empty() { line_h } else { bottom };
        let intrinsic = placed
            .iter()
            .map(|chunk| chunk.x + chunk.width)
            .fold(0.0_f32, f32::max);
        self.placed = placed;
        let width = if self.fit_content {
            intrinsic.min(max_width)
        } else {
            max_width
        };
        let size = vec2f(width.min(f32::INFINITY).max(0.0), height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or_default();
        if let Some(renderer) = ctx.renderer.as_ref() {
            // A flow scrolled out of its viewport paints nothing, and
            // contributes nothing to the text atlas. Selection still records
            // the rows so a drag that autoscrolls has them under the pointer
            // before they are painted.
            if !renderer.visible(crate::geometry::rectf(origin.x, origin.y, size.x, size.y)) {
                self.record_selection(origin);
                return;
            }
        } else {
            self.record_selection(origin);
            return;
        }
        let line_h = self.font_size * self.line_height;
        for placed in &mut self.placed {
            let base = vec2f(origin.x + placed.x, origin.y + placed.y);
            let is_mention = placed.span.file_icon.is_some();
            let mention_bounds = if is_mention {
                inline_mention_hit_rect(base, placed.width, self.font_size, line_h)
            } else {
                rectf(base.x, base.y, placed.width.max(1.0), line_h)
            };
            let hovered = is_mention && ctx.hovered(mention_bounds);
            let pressed = (placed.state.pressed || app.pointer_down.get())
                && (hovered || placed.state.hover);
            let focused = placed.span.focused;
            let active_mention = is_mention && (hovered || pressed || focused);
            let Some(renderer) = ctx.renderer.as_mut() else {
                continue;
            };
            if active_mention {
                let chip_bounds =
                    inline_mention_chip_rect(base, placed.width, self.font_size, line_h);
                let fill = if pressed {
                    app.theme.color(ColorToken::Selected)
                } else {
                    app.theme.color(ColorToken::Hover)
                };
                renderer.fill_rounded_rect(
                    chip_bounds,
                    fill,
                    FILE_ATTACHMENT_TAG_RADIUS,
                );
                renderer.stroke_rect(
                    chip_bounds,
                    app.theme.color(ColorToken::Border),
                    1.0,
                    FILE_ATTACHMENT_TAG_RADIUS,
                );
                if focused {
                    renderer.stroke_rect(
                        chip_bounds,
                        app.theme.color(ColorToken::Focus),
                        2.0,
                        FILE_ATTACHMENT_TAG_RADIUS,
                    );
                }
            }
            if let Some(bg) = placed.span.background {
                if self.cell_backgrounds {
                    renderer.fill_rect(rectf(base.x, base.y, placed.width, line_h), bg);
                } else if !placed.span.text.trim().is_empty() || placed.span.icon.is_some() {
                    // Whitespace only pads a run out to the next word; it
                    // carries no box of its own. A glyph leads its run and sits
                    // inside the same box.
                    //
                    // The chip is a snug box around the run: the text's own
                    // height (with a small optical margin) centred on the
                    // line, so it neither wraps past the glyphs nor drops
                    // below them.
                    let height = (self.font_size * 1.2).min(line_h);
                    renderer.fill_rounded_rect(
                        rectf(
                            base.x - CODE_BG_PAD,
                            base.y,
                            placed.width + CODE_BG_PAD * 2.0,
                            height,
                        ),
                        bg,
                        CODE_BG_RADIUS,
                    );
                }
            }
            if let Some(file_icon) = placed.span.file_icon {
                let icon_size = inline_mention_icon_size(self.font_size, line_h);
                let optical = chat_typography::text_optical_centre(self.font_size);
                let icon_rect = rectf(
                    base.x,
                    base.y + optical - icon_size * 0.5,
                    icon_size,
                    icon_size,
                );
                if let Some(icon) = colored_icon_details(file_icon) {
                    renderer.draw_image(
                        icon_rect,
                        format!("file-type:{}", file_icon),
                        icon.width,
                        icon.height,
                        1,
                        icon.data,
                    );
                }
            } else if let Some(icon) = placed.span.icon {
                let icon_size = self.font_size;
                let glyph_y = base.y + (line_h - icon_size) / 2.0;
                renderer.draw_icon(
                    vec2f(base.x, glyph_y),
                    crate::elements::icon_atlas_name(icon),
                    icon_size,
                    placed.span.icon_color.unwrap_or(placed.span.color),
                );
            }
            let (text_origin, text_max_width, text_font_size, text_line_height) =
                if is_mention {
                    let chrome = inline_mention_chrome(self.font_size, line_h);
                    let label_width = (placed.max_width - chrome).max(1.0);
                    (
                        vec2f(base.x + chrome, base.y),
                        label_width,
                        self.font_size,
                        self.line_height,
                    )
                } else {
                    (base, placed.max_width, self.font_size, self.line_height)
                };
            renderer.draw_text_with_font(
                text_origin,
                placed.span.text.clone(),
                text_font_size,
                placed.span.color,
                text_max_width,
                text_line_height,
                placed.span.weight,
                placed.span.family,
                placed.span.italic,
            );
            if placed.span.underline {
                let thickness = 1.0;
                let baseline = text_origin.y + text_font_size * text_line_height - thickness;
                renderer.fill_rect(
                    rectf(text_origin.x, baseline, text_max_width, thickness),
                    placed.span.color,
                );
            }
            if placed.span.strikeout {
                let thickness = 1.0;
                let middle = text_origin.y + text_font_size * text_line_height * 0.55;
                renderer.fill_rect(
                    rectf(text_origin.x, middle, text_max_width, thickness),
                    placed.span.color,
                );
            }
        }

        self.record_selection(origin);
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
        ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let origin = match self.origin {
            Some(origin) => origin.xy(),
            None => return false,
        };
        let line_h = self.font_size * self.line_height;
        for placed in &mut self.placed {
            let callback = match placed.span.on_click.clone() {
                Some(callback) => callback,
                None => continue,
            };
            if placed.span.focused {
                if let DispatchedEvent::KeyDown { key, .. } = event {
                    if matches!(key.as_str(), "Enter" | "Space") {
                        (callback.borrow_mut())();
                        return true;
                    }
                }
            }
            let base = vec2f(origin.x + placed.x, origin.y + placed.y);
            let bounds = if placed.span.file_icon.is_some() {
                inline_mention_hit_rect(base, placed.width, self.font_size, line_h)
            } else {
                rectf(base.x, base.y, placed.width.max(1.0), line_h)
            };
            let mut on_click = move || (callback.borrow_mut())();
            if handle_mouse_event(&mut placed.state, event, bounds, ctx, &mut on_click) {
                return true;
            }
        }
        false
    }
}

impl InlineText {
    /// The full-path accessibility label of every file mention run, in reading
    /// order. None of these paths is painted or shown as a hover tooltip.
    pub fn mention_accessibility_labels(&self) -> Vec<&str> {
        self.spans
            .iter()
            .filter_map(|span| span.file_path.as_deref())
            .collect()
    }

    /// Append every visual row this flow laid out to the shared selection
    /// recording. Rows outside the clip are recorded too: the transcript's
    /// autoscroll reads them as they come into view, and the frozen copy a drag
    /// takes at the press must already contain what the pointer will travel
    /// over.
    fn record_selection(&self, origin: Vector2F) {
        let Some(selection) = &self.selection else {
            return;
        };
        let mut selection = selection.borrow_mut();
        for placed in &self.placed {
            if placed.span.text.is_empty() {
                continue;
            }
            let is_mention = placed.span.file_icon.is_some();
            let font_size = self.font_size;
            let line_height = self.line_height;
            let metrics = RunMetrics::new(
                font_size,
                line_height,
                placed.span.family,
                placed.span.weight,
                placed.span.italic,
            );
            let line_h = self.font_size * self.line_height;
            let (run_x, run_y, run_width) = if is_mention {
                (
                    origin.x + placed.x + inline_mention_chrome(font_size, line_h),
                    origin.y + placed.y,
                    (placed.width - inline_mention_chrome(font_size, line_h)).max(1.0),
                )
            } else {
                (origin.x + placed.x, origin.y + placed.y, placed.max_width)
            };
            let rows = wrapped_lines(
                &placed.span.text,
                font_size,
                line_height,
                run_width,
                placed.span.weight,
                placed.span.family,
                placed.span.italic,
            );
            for row in rows {
                selection.push_run(SelectionRun::new(
                    run_x,
                    run_y + row.top,
                    row.height,
                    row.text,
                    metrics,
                ));
            }
        }
    }

}

/// The fill a code chip draws on `surface`: the live Appearance accent pulled
/// heavily toward the surface the chip sits on. The result keeps the accent's
/// hue while losing most of its saturation, which is what makes the chip read
/// as a tint rather than a grey band. A custom accent from Settings follows
/// through the same call.
pub fn code_chip_background(app: &AppContext, surface: ColorU) -> ColorU {
    crate::elements::accent::chip_fill(app, surface)
}

/// The ink a code chip draws over `surface`: the live accent when it is already
/// readable on the chip's tinted fill, otherwise the smallest mix toward the
/// theme's text that reaches AA contrast. The hue stays in the accent family.
pub fn code_chip_ink(app: &AppContext, surface: ColorU) -> ColorU {
    crate::elements::accent::readable_accent(app, code_chip_background(app, surface))
}

/// Resolve an inline span's style to a renderable [`TextSpan`] using theme colors.
/// `italic` selects the oblique face; `is_link` is true when the span is a
/// hyperlink (rendered in the accent color).
pub fn resolve_span(
    text: String,
    bold: bool,
    italic: bool,
    is_code: bool,
    is_link: bool,
    app: &AppContext,
) -> TextSpan {
    let weight = if bold {
        FontWeight::Bold
    } else {
        FontWeight::Regular
    };
    let (family, color, background) = if is_code {
        // Code is the live accent's chip: mono glyphs in a readable accent ink
        // on an accent tint pulled heavily toward the surface beneath it. A
        // plain colour made a path look like a link; the tint is what makes it
        // a chip.
        let surface = app.theme.color(ColorToken::ContentBg);
        let fill = code_chip_background(app, surface);
        (FontFamily::Mono, code_chip_ink(app, surface), Some(fill))
    } else if is_link {
        (FontFamily::System, app.theme.live_accent(), None)
    } else {
        (FontFamily::System, app.theme.color(ColorToken::Text), None)
    };
    TextSpan {
        text,
        weight,
        family,
        italic,
        underline: false,
        strikeout: false,
        color,
        background,
        icon: None,
        icon_color: None,
        file_icon: None,
        file_path: None,
        focused: false,
        on_click: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::RenderCommand;

    #[test]
    fn a_recorded_paragraph_covers_its_visual_rows() {
        let app = AppContext::default();
        let recording = Rc::new(RefCell::new(SelectableText::default()));
        let mut element: Box<dyn Element> = Box::new(
            InlineText::new(vec![TextSpan::plain(
                "alpha beta gamma delta epsilon zeta eta theta",
            )])
            .with_font_size(12.0)
            .with_text_selection(recording.clone()),
        );
        crate::test_util::render_element(&mut element, vec2f(120.0, 400.0), &app);

        let text = recording.borrow();
        assert!(text.lines.len() > 1, "the narrow box wraps the paragraph");
        assert!(
            text.lines.iter().any(|line| line.text().contains("theta")),
            "the last row is recorded too"
        );
        assert!(
            text.lines.iter().all(|line| !line.text().is_empty()),
            "no empty row is recorded"
        );
    }

    /// Lay the spans out at `width` and paint them, returning the box and the
    /// commands: what the paragraph reserves and what it actually draws.
    fn painted(width: f32, spans: Vec<TextSpan>) -> (Vector2F, Vec<RenderCommand>) {
        let app = AppContext::default();
        let mut element: Box<dyn Element> = Box::new(InlineText::new(spans).with_font_size(12.0));
        let commands = crate::test_util::render_element(&mut element, vec2f(width, 4000.0), &app);
        let size = element.size().expect("the paragraph lays out");
        (size, commands)
    }

    /// Every drawn run of `commands`, as (origin, text, size, line height, wrap
    /// width).
    fn drawn_runs(commands: &[RenderCommand]) -> Vec<(Vector2F, String, f32, f32, f32)> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    font_size,
                    line_height,
                    max_width,
                    ..
                } => Some((*origin, text.clone(), *font_size, *line_height, *max_width)),
                _ => None,
            })
            .collect()
    }

    /// The space between two runs of different style is drawn, and the run after
    /// it starts one advance past the run before: budgeting by the measured ink
    /// instead leaves every following word a bearing too close.
    #[test]
    fn inline_text_keeps_the_spaces_between_runs() {
        let (_, commands) = painted(
            400.0,
            vec![
                TextSpan::plain("see "),
                TextSpan::plain("Goble").with_weight(FontWeight::Bold),
                TextSpan::plain(" for details"),
            ],
        );
        let runs = drawn_runs(&commands);
        let drawn: String = runs.iter().map(|(_, text, ..)| text.as_str()).collect();
        assert_eq!(
            drawn, "see Goble for details",
            "the spaces between the runs are part of the paragraph"
        );
        let (origin, ..) = runs
            .iter()
            .find(|(_, text, ..)| text == "Goble")
            .expect("the bold run is drawn");
        assert_eq!(
            origin.x,
            advance_width_exact("see ", 12.0, FontWeight::Regular, FontFamily::System, false),
            "the bold run starts where the plain glyphs actually stop"
        );
    }

    /// A bold run mid-sentence and before punctuation starts exactly where
    /// the plain run's glyphs stop and the plain run after it starts exactly
    /// where the bold glyphs stop. There is no rounded-up pixel per glyph and
    /// no doubled space at either boundary.
    #[test]
    fn inline_text_bold_boundaries_match_the_drawn_glyphs() {
        let (_, commands) = painted(
            400.0,
            vec![
                TextSpan::plain("This is "),
                TextSpan::plain("bold").with_weight(FontWeight::Bold),
                TextSpan::plain(", and that is "),
                TextSpan::plain("bold.").with_weight(FontWeight::Bold),
            ],
        );
        let runs = drawn_runs(&commands);
        let drawn: String = runs.iter().map(|(_, text, ..)| text.as_str()).collect();
        assert_eq!(
            drawn, "This is bold, and that is bold.",
            "the sentence keeps its punctuation tight and its single spaces"
        );

        let regular = FontWeight::Regular;
        let bold = FontWeight::Bold;
        let system = FontFamily::System;
        let first = runs
            .iter()
            .find(|(_, text, ..)| text == "This is ")
            .expect("the leading plain run is drawn");
        let bold_run = runs
            .iter()
            .find(|(_, text, ..)| text == "bold")
            .expect("the mid-sentence bold run is drawn");
        let after = runs
            .iter()
            .find(|(_, text, ..)| text == ", and that is ")
            .expect("the punctuation after the bold run is drawn");
        let bold_punctuation = runs
            .iter()
            .find(|(_, text, ..)| text == "bold.")
            .expect("the bold run ending in punctuation is drawn");

        let leading_advance = advance_width_exact("This is ", 12.0, regular, system, false);
        assert!(
            (bold_run.0.x - (first.0.x + leading_advance)).abs() < 0.01,
            "the bold run starts where the plain glyphs stop: {} vs {}",
            bold_run.0.x,
            first.0.x + leading_advance
        );
        let bold_advance = advance_width_exact("bold", 12.0, bold, system, false);
        assert!(
            (after.0.x - (bold_run.0.x + bold_advance)).abs() < 0.01,
            "the plain run after the bold starts at the bold glyphs' end: {} vs {}",
            after.0.x,
            bold_run.0.x + bold_advance
        );
        assert!(
            bold_punctuation.0.x > after.0.x,
            "the punctuation run is placed before the second bold run"
        );
        let punctuation_advance =
            advance_width_exact(", and that is ", 12.0, regular, system, false);
        let bold_punctuation_advance = advance_width_exact("bold.", 12.0, bold, system, false);
        assert!(
            (bold_punctuation.0.x - (after.0.x + punctuation_advance)).abs() < 0.01,
            "the bold run with punctuation starts exactly after its plain neighbour"
        );
        assert!(
            bold_punctuation_advance > bold_advance,
            "the punctuation is part of the second bold run"
        );
    }

    /// A run of several spaces is a run of several spaces: nothing collapses it
    /// to one, and nothing drops it.
    #[test]
    fn inline_text_keeps_a_run_of_spaces() {
        let (_, commands) = painted(400.0, vec![TextSpan::plain("a  b   c")]);
        let runs = drawn_runs(&commands);
        let drawn: String = runs.iter().map(|(_, text, ..)| text.as_str()).collect();
        assert_eq!(drawn, "a  b   c");
        assert_eq!(runs.len(), 1, "one style draws as one run, got {runs:?}");
        let (origin, _, _, _, max_width) = runs[0];
        assert_eq!(origin.x, 0.0);
        assert!(
            max_width
                >= advance_width(
                    "a  b   c",
                    12.0,
                    FontWeight::Regular,
                    FontFamily::System,
                    false
                ),
            "the run is given room for every space it holds, got {max_width}"
        );
    }

    /// No drawn run may leave the paragraph's box: each is measured at the width
    /// it is drawn at, so a run the flow placed on one line stays on that line
    /// instead of wrapping inside its own quad and spilling over the line below.
    #[test]
    fn inline_text_draws_every_run_inside_the_paragraph() {
        let paragraph = "The agent wrote a long paragraph of prose that has to reflow on every resize and it keeps going";
        for width in [120.0_f32, 200.0, 240.0, 300.0, 360.0] {
            let (size, commands) = painted(width, vec![TextSpan::plain(paragraph)]);
            let runs = drawn_runs(&commands);
            assert!(!runs.is_empty(), "the paragraph draws at {width}");
            for (origin, text, font_size, line_height, max_width) in &runs {
                let drawn = measure_text_family(
                    text,
                    *font_size,
                    *line_height,
                    *max_width,
                    FontWeight::Regular,
                    FontFamily::System,
                    false,
                );
                assert!(
                    origin.x + drawn.x <= width + 0.5,
                    "the run {text:?} at x={} is drawn past the {width} wide paragraph, ends at {}",
                    origin.x,
                    origin.x + drawn.x
                );
                assert!(
                    origin.y + font_size * line_height <= size.y + 0.5,
                    "the run {text:?} at y={} is placed past the paragraph's {} of lines",
                    origin.y,
                    size.y
                );
                assert!(
                    drawn.y <= (font_size * line_height).ceil() + 0.5,
                    "the run {text:?} is drawn over more than its one line box: {}",
                    drawn.y
                );
            }
        }
    }

    /// A narrower constraint re-wraps the paragraph, and the run widths it draws
    /// with come down with it.
    #[test]
    fn inline_text_rewraps_and_narrows_when_the_constraint_shrinks() {
        let spans = || {
            vec![TextSpan::plain(
                "one two three four five six seven eight nine",
            )]
        };
        let (wide_size, wide_commands) = painted(400.0, spans());
        let (narrow_size, narrow_commands) = painted(150.0, spans());
        let widest = |commands: &[RenderCommand]| {
            drawn_runs(commands)
                .iter()
                .map(|(_, _, _, _, max_width)| *max_width)
                .fold(0.0_f32, f32::max)
        };
        assert!(
            narrow_size.y > wide_size.y,
            "the paragraph takes more lines at 150 than at 400"
        );
        assert!(
            widest(&narrow_commands) <= 150.0 + 0.5,
            "no run is drawn with room past the narrower constraint"
        );
        assert!(
            widest(&wide_commands) > widest(&narrow_commands),
            "the drawn runs come down with the constraint"
        );
    }

    /// A code chip is the line box the words beside it sit on: its top and
    /// bottom are the line's, its centre is the line's centre, its ink is the
    /// live accent made readable on the chip's fill, and its fill is that
    /// accent pulled heavily toward the bubble. Both a paragraph's words and
    /// its chips share one baseline. Default and custom accents both resolve.
    #[test]
    fn a_code_chip_sits_on_the_text_line_in_accent_ink_and_tint() {
        for base in [crate::theme::Theme::dark(), crate::theme::Theme::light()] {
            for accent in [None, Some(ColorU::hex(0x8b5cf6))] {
                let mut theme = base.clone();
                theme.custom_accent = accent;
                let app = AppContext {
                    theme,
                    ..AppContext::default()
                };
                let expected_fill =
                    code_chip_background(&app, app.theme.color(ColorToken::ContentBg));
                let expected_ink = code_chip_ink(&app, app.theme.color(ColorToken::ContentBg));
                assert!(
                    expected_ink.contrast_ratio(&expected_fill)
                        >= crate::elements::accent::MIN_ACCENT_CONTRAST,
                    "{}: the chip ink is readable on its fill",
                    app.theme.name
                );
                let spans = vec![
                    TextSpan::plain("Run "),
                    resolve_span("cargo test".into(), false, false, true, false, &app),
                    TextSpan::plain(", then open "),
                    resolve_span("src/main.rs:42".into(), false, false, true, false, &app),
                    TextSpan::plain(" — punctuation, done."),
                ];
                let mut inline = InlineText::new(spans)
                    .with_font_size(14.0)
                    .with_line_height(24.0 / 14.0);
                inline.layout(
                    SizeConstraint::loose(vec2f(800.0, 200.0)),
                    &mut LayoutContext::default(),
                    &app,
                );
                let line_h = 14.0 * (24.0 / 14.0);
                let line_y = inline.placed.first().expect("the paragraph is placed").y;
                let code = inline
                    .placed
                    .iter()
                    .find(|placed| placed.span.text == "cargo test")
                    .expect("the code run is placed");
                let (code_x, code_width, code_color, code_background) =
                    (code.x, code.width, code.span.color, code.span.background);
                assert_eq!(code.y, line_y, "the chip's text shares the line top");
                assert_eq!(
                    code_color, expected_ink,
                    "the chip's text is the readable live-accent ink"
                );
                assert_eq!(
                    code_background,
                    Some(expected_fill),
                    "the chip's fill is the accent tint over the content background"
                );
                for placed in &inline.placed {
                    assert_eq!(
                        placed.y, line_y,
                        "a one-line paragraph keeps every run on the same line"
                    );
                }

                let mut element: Box<dyn Element> = Box::new(inline);
                let commands =
                    crate::test_util::render_element(&mut element, vec2f(800.0, 200.0), &app);
                let (rect, radius) = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::FillRect {
                            rect,
                            color,
                            corner_radius,
                        } if *color == expected_fill => Some((*rect, *corner_radius)),
                        _ => None,
                    })
                    .expect("the chip paints its tinted fill");
                assert_eq!(radius, CODE_BG_RADIUS, "the chip is rounded");
                assert_eq!(
                    rect.min_y(),
                    line_y,
                    "the chip starts on the text line's own top edge"
                );
                assert!(
                    rect.min_y() >= line_y - 0.01 && rect.max_y() <= line_y + line_h + 0.01,
                    "the chip never drops below its line: {rect:?} against {line_y}..{}",
                    line_y + line_h
                );
                assert!(
                    rect.height() < line_h,
                    "the chip is snug around the text, not the whole line box: {rect:?}"
                );
                assert_eq!(
                    rect.center().x,
                    code_x + code_width / 2.0,
                    "the chip keeps symmetric room on both sides of the run"
                );
                assert_eq!(
                    rect.width(),
                    code_width + CODE_BG_PAD * 2.0,
                    "the chip hugs the run with the same inset on each side"
                );
                let text_origin = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::DrawText { origin, text, .. } if text == "cargo test" => {
                            Some(*origin)
                        }
                        _ => None,
                    })
                    .expect("the code run draws");
                assert_eq!(
                    text_origin.x,
                    rect.min_x() + CODE_BG_PAD,
                    "the glyphs keep the same inset from the chip's left edge"
                );
            }
        }
    }

    #[test]
    fn inline_text_layouts_non_zero() {
        let app = AppContext::default();
        let mut inline = InlineText::new(vec![TextSpan::plain("hello world")]);
        let size = inline.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(size.x > 0.0);
        assert!(size.y > 0.0);
    }

    #[test]
    fn inline_text_wraps_at_max_width() {
        let app = AppContext::default();
        let mut inline = InlineText::new(vec![TextSpan::plain("one two three four five")]);
        let single = inline.layout(
            SizeConstraint::loose(vec2f(100000.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let wide = inline.layout(
            SizeConstraint::loose(vec2f(20.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        // Wrapping to a narrow column makes the text taller.
        assert!(wide.y > single.y);
    }

    /// The right edge of each flow line, in order.
    fn line_right_edges(inline: &InlineText) -> Vec<f32> {
        let mut edges: Vec<(f32, f32)> = Vec::new();
        for placed in &inline.placed {
            match edges.last_mut() {
                Some((y, right)) if (*y - placed.y).abs() < 0.5 => {
                    *right = right.max(placed.x + placed.width);
                }
                _ => edges.push((placed.y, placed.x + placed.width)),
            }
        }
        edges.into_iter().map(|(_, right)| right).collect()
    }

    /// A paragraph whose second run does not fit on the first line fills that
    /// line with the words that do fit, instead of dropping the whole run into
    /// the space left over — which drew a second, narrow column of text beside
    /// the first line and then restarted underneath it.
    #[test]
    fn inline_text_does_not_draw_a_second_narrow_column() {
        let app = AppContext::default();
        let width = 320.0;
        let mut inline = InlineText::new(vec![
            TextSpan::plain("Nested "),
            TextSpan::plain("code causes a bug where the text does not continue on the line and instead forms a narrow")
                .with_weight(FontWeight::Bold),
        ]);
        inline.layout(
            SizeConstraint::loose(vec2f(width, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );

        assert!(
            !inline.placed.is_empty(),
            "the paragraph places at least one run"
        );
        for placed in &inline.placed {
            assert!(
                placed.x + placed.width <= width + 0.5,
                "a run is drawn past the paragraph width: {placed_x} + {placed_w}",
                placed_x = placed.x,
                placed_w = placed.width
            );
            // A run that does not start at the left edge sits on a line that
            // already holds text, so it can only be one line tall. A run placed
            // whole into the space left on a line is drawn wrapped inside that
            // space — the narrow column.
            let line_h = inline.font_size * inline.line_height;
            let height = measure_text_family(
                &placed.span.text,
                inline.font_size,
                inline.line_height,
                placed.max_width,
                placed.span.weight,
                placed.span.family,
                placed.span.italic,
            )
            .y;
            assert!(
                placed.x == 0.0 || height <= line_h.ceil() + 0.5,
                "the run at x={} is drawn wrapped in the space left on its line: {:?}",
                placed.x,
                placed.span.text
            );
        }
        let edges = line_right_edges(&inline);
        assert!(edges.len() >= 2, "the paragraph takes several lines");
        for (line, right) in edges.iter().enumerate().take(edges.len() - 1) {
            assert!(
                *right > width * 0.6,
                "line {line} stops at {right} of {width}: the words that fit are not packed onto it"
            );
        }
    }

    /// A single run with no break in it — a URL, a path — is drawn in the full
    /// width, wrapped inside it, and the flow continues below the lines it took.
    #[test]
    fn inline_text_keeps_a_word_wider_than_the_line_in_the_flow() {
        let app = AppContext::default();
        let width = 120.0;
        let mut inline = InlineText::new(vec![
            TextSpan::plain("see "),
            TextSpan::plain("a-very-long-unbreakable-path-that-is-wider-than-the-paragraph"),
            TextSpan::plain(" above"),
        ]);
        let size = inline.layout(
            SizeConstraint::loose(vec2f(width, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );

        for placed in &inline.placed {
            assert!(
                placed.x + placed.width <= width + 0.5,
                "a run is drawn past the paragraph width: {placed_x} + {placed_w}",
                placed_x = placed.x,
                placed_w = placed.width
            );
        }
        let edges = line_right_edges(&inline);
        assert!(
            edges.len() >= 3,
            "the wide run takes several lines of its own and the flow continues after it"
        );
        // The block is as tall as the lines its runs occupy: the flow's height
        // covers the wrapped wide run rather than the single line it started on.
        let line_h = inline.font_size * inline.line_height;
        assert!(
            size.y > line_h * 2.0,
            "the wrapped run's lines are counted in the paragraph height"
        );
    }


    /// The prose companion a mention flows in: its basename, family, weight and
    /// size are the paragraph's, with only the icon leading it.
    fn mention_spans(mention: TextSpan, before: &str, after: &str) -> Vec<TextSpan> {
        vec![
            TextSpan::plain(before),
            mention,
            TextSpan::plain(after),
        ]
    }

    fn paint_inline_with_cursor(
        inline: &mut InlineText,
        app: &AppContext,
        cursor: Option<Vector2F>,
    ) -> (Vector2F, Vec<RenderCommand>) {
        let size = inline
            .size()
            .expect("the paragraph lays out before it is painted");
        let mut ctx = PaintContext::new(crate::render::Renderer::new());
        if let Some(cursor) = cursor {
            ctx.cursor_inside = true;
            ctx.cursor_position = cursor;
        }
        inline.paint(vec2f(0.0, 0.0), &mut ctx, app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        (size, commands)
    }

    /// At rest an inline file mention flows as prose: no outer padding around
    /// the icon+basename, so the word space before the icon and after the
    /// basename is the same normal space the paragraph puts between two words,
    /// and the mention adds no line height of its own.
    #[test]
    fn inline_mention_flows_with_normal_word_spaces_and_no_outer_padding() {
        let app = AppContext::default();
        let font_size = 14.0;
        let line_h = 24.0;
        let line_height = line_h / font_size;
        let regular = FontWeight::Regular;
        let system = FontFamily::System;
        let mention = TextSpan::plain("lib.rs")
            .with_file_icon("file-rust")
            .with_file_path("crates/goble-ui/src/lib.rs:42");
        let mut inline = InlineText::new(mention_spans(mention, "See ", " for the seam"))
            .with_font_size(font_size)
            .with_line_height(line_height);
        let size = inline.layout(
            SizeConstraint::loose(vec2f(800.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            (size.y - line_h).abs() < 0.01,
            "the mention adds no line height: {} vs {line_h}",
            size.y
        );
        let mention_index = inline
            .placed
            .iter()
            .position(|placed| placed.span.file_icon.is_some())
            .expect("the mention is placed");
        let mention = &inline.placed[mention_index];
        let before = &inline.placed[mention_index - 1];
        let after = &inline.placed[mention_index + 1];
        assert_eq!(before.y, 0.0);
        assert_eq!(mention.y, 0.0);
        assert_eq!(after.y, 0.0);

        let icon_chrome = inline_mention_chrome(font_size, line_h);
        let render_scale = app.render_scale();
        let label_pen = advance_width(
            "lib.rs",
            font_size * render_scale,
            regular,
            system,
            false,
        ) / render_scale;
        assert!(
            (inline_mention_icon_size(font_size, line_h) - font_size).abs() < 0.01,
            "the inline icon tracks the prose em size"
        );
        assert!(
            (mention.width - (icon_chrome + label_pen)).abs() < 0.05,
            "the mention's width is icon+gap+basename with no outer padding: {} vs {}",
            mention.width,
            icon_chrome + label_pen
        );

        // The mention starts exactly where the next word after the same normal
        // "See " prefix starts when the prose is rasterized at the frame's
        // device scale: no margin or padding is inserted in front of the icon.
        let normal_prefix_end = advance_width(
            "See ",
            font_size * render_scale,
            regular,
            system,
            false,
        ) / render_scale;
        let prefix_end = before.x + before.width;
        assert!(
            (mention.x - prefix_end).abs() < 0.01
                && (mention.x - normal_prefix_end).abs() < 0.01,
            "the icon starts at the normal next-word position after the word space: \
             mention={} prefix_end={} normal={}",
            mention.x,
            prefix_end,
            normal_prefix_end
        );

        // After the basename the following prose run starts at the glyph end
        // and keeps its one leading space (the same normal word space a plain
        // run puts between words), so there is no trailing margin or padding.
        let label_end = mention.x + mention.width;
        assert!(
            (after.x - label_end).abs() < 0.05,
            "the following prose starts at the basename's glyph end: {} vs {label_end}",
            after.x
        );
        assert!(
            after.span.text.starts_with(' ') && !after.span.text.starts_with("  "),
            "the prose keeps exactly one normal separating space: {:?}",
            after.span.text
        );
    }

    /// The mention icon and basename sit on the surrounding prose line: the
    /// basename keeps the paragraph's font size and line height so it shares
    /// the baseline, and the icon is centred on the text's optical (cap) centre
    /// rather than floating on the line box's geometric centre.
    #[test]
    fn inline_mention_icon_and_label_align_on_the_prose_line() {
        let font_size = 14.0;
        let line_h = 24.0;
        let line_height = line_h / font_size;
        let app = AppContext::default();
        let mention = TextSpan::plain("lib.rs")
            .with_file_icon("file-rust")
            .with_file_path("crates/goble-ui/src/lib.rs:42");
        let mut inline = InlineText::new(mention_spans(mention, "See ", " for the seam"))
            .with_font_size(font_size)
            .with_line_height(line_height);
        inline.layout(
            SizeConstraint::loose(vec2f(800.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let (_, commands) = paint_inline_with_cursor(&mut inline, &app, None);
        let prose = drawn_runs(&commands)
            .into_iter()
            .find(|(_, text, ..)| text == "See ")
            .expect("the prose run before the mention draws");
        let label = drawn_runs(&commands)
            .into_iter()
            .find(|(_, text, ..)| text == "lib.rs")
            .expect("the mention basename draws");
        let icon = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawImage { source, rect, .. }
                    if source == "file-type:file-rust" =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the real rust icon draws");

        assert_eq!(
            label.0.y, prose.0.y,
            "the basename shares the prose line top (and baseline)"
        );
        assert_eq!(label.2, prose.2, "the basename uses the prose font size");
        assert_eq!(
            label.3, prose.3,
            "the basename uses the prose line height, adding no extra line"
        );
        let optical = crate::elements::chat_typography::text_optical_centre(font_size);
        assert!(
            (icon.center().y - (prose.0.y + optical)).abs() < 0.01,
            "the icon centre {} sits on the text's optical centre {}",
            icon.center().y,
            prose.0.y + optical
        );
        assert!(
            (icon.center().y - (prose.0.y + line_h * 0.5)).abs() > 0.5,
            "the icon is aligned to the text cap centre, not the geometric line-box centre"
        );
        assert!(
            icon.min_y() >= prose.0.y - 0.01 && icon.max_y() <= prose.0.y + line_h + 0.01,
            "the icon stays within the prose line box: {icon:?}"
        );
        assert!(
            (label.0.x - (icon.max_x() + FILE_ATTACHMENT_TAG_ICON_GAP)).abs() < 0.01,
            "the basename starts one icon gap after the icon, with no outer left pad"
        );
    }

    /// Hovering or focusing paints a tight chip symmetrically around icon+name
    /// without moving the icon, the basename, the paragraph height, or the gap
    /// to the neighbouring words: only the painted surface changes.
    #[test]
    fn inline_mention_hover_chip_is_tight_and_never_shifts_the_line() {
        for base in [crate::theme::Theme::dark(), crate::theme::Theme::light()] {
            let app = AppContext {
                theme: base,
                ..AppContext::default()
            };
            let font_size = 14.0;
            let line_h = 24.0;
            let line_height = line_h / font_size;
            let mention = TextSpan::plain("lib.rs")
                .with_color(app.theme.color(crate::theme::ColorToken::Text))
                .with_file_icon("file-rust")
                .with_file_path("crates/goble-ui/src/lib.rs:42");
            let mut inline = InlineText::new(mention_spans(mention, "See ", " for the seam"))
                .with_font_size(font_size)
                .with_line_height(line_height);
            assert_eq!(
                inline.mention_accessibility_labels(),
                vec!["crates/goble-ui/src/lib.rs:42"],
                "{}: the mention keeps its full path/line as an accessibility label",
                app.theme.name
            );
            let layout_size = inline.layout(
                SizeConstraint::loose(vec2f(800.0, 200.0)),
                &mut LayoutContext::default(),
                &app,
            );
            let placed_snapshot = inline
                .placed
                .iter()
                .map(|placed| (placed.x, placed.y, placed.width, placed.budget))
                .collect::<Vec<_>>();
            let mention_chrome = inline_mention_chrome(font_size, line_h);
            let mention_width = inline
                .placed
                .iter()
                .find(|placed| placed.span.file_icon.is_some())
                .expect("the mention is placed")
                .width;

            let (rest_size, rest) = paint_inline_with_cursor(&mut inline, &app, None);
            let rest_icon = rest
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawImage { source, rect, .. }
                        if source == "file-type:file-rust" =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("rest icon");
            let rest_label = drawn_runs(&rest)
                .into_iter()
                .find(|(_, text, ..)| text == "lib.rs")
                .expect("rest label");
            assert_eq!(
                rest_size, layout_size,
                "{}: painting at rest keeps the measured height",
                app.theme.name
            );
            let chip_fill = app.theme.color(crate::theme::ColorToken::Hover);
            assert!(
                !rest.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { color, .. } if *color == chip_fill
                )),
                "{}: no chip paints at rest",
                app.theme.name
            );

            let cursor = rest_icon.center();
            let (hover_size, hover) = paint_inline_with_cursor(
                &mut inline,
                &app,
                Some(vec2f(cursor.x, cursor.y)),
            );
            assert!(
                app.hover_chips.borrow().is_empty(),
                "{}: hovering a mention queues no path tooltip",
                app.theme.name
            );
            assert!(
                drawn_runs(&hover)
                    .iter()
                    .all(|(_, text, ..)| !text.contains("crates/goble-ui")
                        && !text.contains(':')),
                "{}: hover draws no path or line suffix: {hover:?}",
                app.theme.name
            );
            let hover_icon = hover
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawImage { source, rect, .. }
                        if source == "file-type:file-rust" =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("hover icon");
            let hover_label = drawn_runs(&hover)
                .into_iter()
                .find(|(_, text, ..)| text == "lib.rs")
                .expect("hover label");
            assert_eq!(
                rest_size, hover_size,
                "{}: hover keeps the paragraph height",
                app.theme.name
            );
            assert_eq!(
                inline.size(),
                Some(layout_size),
                "{}: hover does not re-layout the paragraph",
                app.theme.name
            );
            assert_eq!(
                hover_icon, rest_icon,
                "{}: hover does not move the icon",
                app.theme.name
            );
            assert_eq!(
                hover_label, rest_label,
                "{}: hover does not move the basename",
                app.theme.name
            );
            assert_eq!(
                inline
                    .placed
                    .iter()
                    .map(|placed| (placed.x, placed.y, placed.width, placed.budget))
                    .collect::<Vec<_>>(),
                placed_snapshot,
                "{}: hover keeps every placed run where it was",
                app.theme.name
            );

            let chip = hover
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color,
                        corner_radius,
                    } if *color == chip_fill
                        && (*corner_radius - FILE_ATTACHMENT_TAG_RADIUS).abs() < 0.01 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{}: hover paints the chip", app.theme.name));
            assert!(
                chip.height() < line_h,
                "{}: the chip hugs the mention, not the whole line box: {chip:?}",
                app.theme.name
            );
            assert!(
                (chip.min_y() - (rest_icon.min_y() - INLINE_MENTION_CHIP_PAD_Y)).abs() < 0.01
                    && (chip.max_y() - (rest_icon.max_y() + INLINE_MENTION_CHIP_PAD_Y)).abs()
                        < 0.01,
                "{}: the chip keeps the same small vertical inset above and below the icon: {chip:?}",
                app.theme.name
            );
            assert!(
                (chip.center().y - rest_icon.center().y).abs() < 0.01,
                "{}: the chip is vertically centred on the icon+text",
                app.theme.name
            );
            let icon_x = rest_icon.min_x();
            let label_end = icon_x + mention_width;
            assert!(
                (icon_x - chip.min_x() - INLINE_MENTION_CHIP_PAD_X).abs() < 0.01
                    && (chip.max_x() - label_end - INLINE_MENTION_CHIP_PAD_X).abs() < 0.01,
                "{}: the chip insets icon+name symmetrically left and right: {chip:?}",
                app.theme.name
            );
            assert!(
                (hover_label.0.x - (icon_x + mention_chrome)).abs() < 0.01,
                "{}: the basename starts right after the icon+gap, with no outer padding",
                app.theme.name
            );
        }
    }

    /// A mention at the end of a line wraps whole to the next line (dropping its
    /// leading space) while attached punctuation stays tight against the
    /// basename; several mentions in one sentence each wrap as one unit without
    /// overflowing the paragraph.
    #[test]
    fn inline_mentions_wrap_at_line_edges_and_in_multiples() {
        let font_size = 14.0;
        let line_h = 24.0;
        let line_height = line_h / font_size;
        let app = AppContext::default();
        let regular = FontWeight::Regular;
        let system = FontFamily::System;

        // Measure one mention and the rounded prefix budget to choose a width
        // where the mention cannot stay on the first line.
        let mut mention_only = InlineText::new(vec![TextSpan::plain("lib.rs")
            .with_file_icon("file-rust")
            .with_file_path("crates/goble-ui/src/lib.rs:42")])
            .with_font_size(font_size)
            .with_line_height(line_height);
        mention_only.layout(
            SizeConstraint::loose(vec2f(800.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mention_width = mention_only.placed[0].width;
        let mention_budget = mention_only.placed[0].budget;
        let prefix_budget = advance_width("See", font_size, regular, system, false)
            + advance_width(" ", font_size, regular, system, false);
        let wrap_width = (prefix_budget + mention_budget - 0.5).max(mention_width + 1.0);

        let spans = || {
            vec![
                TextSpan::plain("See "),
                TextSpan::plain("lib.rs")
                    .with_file_icon("file-rust")
                    .with_file_path("crates/goble-ui/src/lib.rs:42"),
                TextSpan::plain("."),
            ]
        };
        let mut wrapped = InlineText::new(spans())
            .with_font_size(font_size)
            .with_line_height(line_height);
        wrapped.layout(
            SizeConstraint::loose(vec2f(wrap_width, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mention = wrapped
            .placed
            .iter()
            .find(|placed| placed.span.file_icon.is_some())
            .expect("mention placed");
        let before = wrapped
            .placed
            .iter()
            .find(|placed| placed.span.text.starts_with("See"))
            .expect("prefix placed");
        let punctuation = wrapped
            .placed
            .iter()
            .find(|placed| placed.span.text == ".")
            .expect("punctuation placed");
        assert_eq!(before.y, 0.0, "the prefix stays on the first line");
        assert_eq!(
            mention.x, 0.0,
            "the wrapped mention starts at the next line's left edge"
        );
        assert!(
            (mention.y - line_h).abs() < 0.01,
            "the wrapped mention moves to the next line, got y={}",
            mention.y
        );
        assert!(
            (punctuation.y - line_h).abs() < 0.01
                && (punctuation.x - (mention.x + mention.width)).abs() < 0.05,
            "attached punctuation follows the wrapped basename tightly: punctuation=({}, {}, {}) mention=({}, {}, {})",
            punctuation.x,
            punctuation.y,
            punctuation.width,
            mention.x,
            mention.y,
            mention.width
        );
        assert!(
            mention.x + mention.width <= wrap_width + 0.5,
            "the wrapped mention fits its line: {} <= {wrap_width}",
            mention.x + mention.width
        );

        // A width with one point of slack keeps the mention on the prefix line.
        let mut fitting = InlineText::new(spans())
            .with_font_size(font_size)
            .with_line_height(line_height);
        fitting.layout(
            SizeConstraint::loose(vec2f(wrap_width + 1.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let fitting_mention = fitting
            .placed
            .iter()
            .find(|placed| placed.span.file_icon.is_some())
            .expect("fitting mention placed");
        assert_eq!(
            fitting_mention.y, 0.0,
            "the mention stays on the first line when it fits"
        );

        // Several mentions in one sentence: each wraps as a whole unit, no run
        // crosses the paragraph width, and commas stay tight to the preceding
        // basename with no outer padding.
        let mut multiple = InlineText::new(vec![
            TextSpan::plain("The work touches "),
            TextSpan::plain("file_attachment.rs")
                .with_file_icon("file-rust")
                .with_file_path("crates/goble-ui/src/elements/file_attachment.rs"),
            TextSpan::plain(", "),
            TextSpan::plain("inline_text.rs")
                .with_file_icon("file-rust")
                .with_file_path("crates/goble-ui/src/elements/inline_text.rs"),
            TextSpan::plain(", and "),
            TextSpan::plain("file_mention.rs")
                .with_file_icon("file-rust")
                .with_file_path("crates/goble-ui/src/elements/chat_content/file_mention.rs"),
            TextSpan::plain("."),
        ])
        .with_font_size(font_size)
        .with_line_height(line_height);
        let width = 240.0;
        multiple.layout(
            SizeConstraint::loose(vec2f(width, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mention_runs: Vec<&PlacedSpan> = multiple
            .placed
            .iter()
            .filter(|placed| placed.span.file_icon.is_some())
            .collect();
        assert_eq!(mention_runs.len(), 3, "all three mentions are placed");
        for placed in &multiple.placed {
            assert!(
                placed.x >= -0.01 && placed.x + placed.width <= width + 0.5,
                "a run overflows the {width}-wide paragraph: x={} width={} {:?}",
                placed.x,
                placed.width,
                placed.span.text
            );
        }
        let mention_lines: std::collections::BTreeSet<u32> = mention_runs
            .iter()
            .map(|placed| placed.y.round() as u32)
            .collect();
        assert!(
            mention_lines.len() >= 2,
            "the mentions wrap across lines: lines={mention_lines:?}"
        );
        // Every placed run after a mention that starts with a comma starts at
        // the basename's end (no trailing padding).
        for window in multiple.placed.windows(2) {
            if window[0].span.file_icon.is_some()
                && window[1].span.text.starts_with(',')
                && (window[1].y - window[0].y).abs() < 0.5
            {
                assert!(
                    (window[1].x - (window[0].x + window[0].width)).abs() < 0.05,
                    "comma sits right at the basename end: comma x={} vs mention end={} ({:?})",
                    window[1].x,
                    window[0].x + window[0].width,
                    window[1].span.text
                );
            }
        }
    }
}
