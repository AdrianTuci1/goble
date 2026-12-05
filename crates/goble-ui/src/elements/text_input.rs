use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::{
    caret_beam, AppContext, Container, CrossAxisAlignment, EdgeInsets, Element, Empty,
    EventContext, Fill, Flex, LayoutContext, MainAxisSize, PaintContext, Point, SizeConstraint,
    Text, CARET_HEIGHT,
};
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, PointF, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::{ColorToken, SpacingToken};

/// Trailing room after a one-line field's run so an end caret stays visible
/// inside the clip instead of on its edge.
const LINE_TRAIL: f32 = 2.0;

pub struct TextInput {
    value: String,
    placeholder: String,
    focused: bool,
    /// Whether the field claims the whole width it is given, so it spans the
    /// band it sits in instead of hugging its text.
    full_width: bool,
    /// Whether the field draws as a bare prompt line: no surface, border or
    /// focus ring, so it reads as the harness's own input under an arrow.
    plain: bool,
    /// Whether the value is drawn write-only: the text is replaced by one dot
    /// per character, so a secret the field holds is never painted into a
    /// frame. A placeholder is still drawn as written — it is the call site's
    /// sentence, not the value.
    masked: bool,
    /// Optional text styling for the field's own run. A caller that overlays a
    /// field on an existing label passes the label's size/weight so the text
    /// does not change metrics when the field appears.
    font_size: Option<f32>,
    font_weight: Option<FontWeight>,
    /// V: the inline title editor starts with the whole value selected; the
    /// first typed character replaces it and Backspace clears it.
    select_all: bool,
    /// The insertion point as a character index into `value`.
    caret: usize,
    /// The horizontal offset of a one-line field whose value is wider than its
    /// box. Only read when [`Self::line_scroll`] is on.
    scroll: f32,
    /// Draw a one-line field as a clipped horizontal viewport: the value keeps
    /// its natural width (so it never wraps onto a second row) and the field
    /// scrolls it under the caret instead of painting it past its box.
    line_scroll: bool,
    /// Report caret/scroll/selection changes back to the frame's own state, so
    /// a per-frame rebuild does not re-select or reset the insertion point.
    on_caret_change: Option<Rc<RefCell<dyn FnMut(usize, f32, bool) + 'static>>>,
    on_change: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    on_focus_change: Option<Rc<RefCell<dyn FnMut(bool) + 'static>>>,
    on_submit: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    root: Option<Box<dyn Element>>,
}

impl TextInput {
    pub fn new() -> Self {
        Self {
            value: String::new(),
            placeholder: String::new(),
            focused: false,
            full_width: false,
            plain: false,
            masked: false,
            font_size: None,
            font_weight: None,
            select_all: false,
            caret: 0,
            scroll: 0.0,
            line_scroll: false,
            on_caret_change: None,
            on_change: None,
            on_focus_change: None,
            on_submit: None,
            size: None,
            origin: None,
            root: None,
        }
    }

    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self.caret = self.value.chars().count();
        self
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn with_on_change<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set the initial focus state. Useful when the tree is rebuilt every frame
    /// from app state (e.g. hot-reload dev loops) so focus survives a rebuild.
    pub fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Claim the whole width the field is given: the field fills the band it
    /// sits in, and a press to the right of its text is still a press in it.
    /// Leave it off when the field shares a row with another control.
    pub fn with_full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Draw the field as a bare prompt line: no surface, border or focus ring.
    /// The caret still marks the focus, so a harness prompt reads as one line
    /// of text after its arrow rather than as a box the user types into.
    pub fn with_plain(mut self, plain: bool) -> Self {
        self.plain = plain;
        self
    }

    pub fn with_on_focus_change<F: FnMut(bool) + 'static>(mut self, callback: F) -> Self {
        self.on_focus_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Draw the value write-only: one dot per character, never the text. The
    /// placeholder still says what to type, and the caret still moves with the
    /// value the field holds (the mask has the same length).
    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = Some(size);
        self
    }

    pub fn with_font_weight(mut self, weight: FontWeight) -> Self {
        self.font_weight = Some(weight);
        self
    }

    pub fn with_masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Start with the whole value selected: the run is filled with the
    /// selection token and the first typed character replaces it.
    pub fn with_select_all(mut self, select_all: bool) -> Self {
        self.select_all = select_all;
        self
    }

    /// Set the insertion point, for a frame that rebuilds the field from its
    /// own app state. [`Self::with_value`] otherwise puts it at the end.
    pub fn with_caret(mut self, caret: usize) -> Self {
        self.caret = caret;
        self
    }

    /// Set the horizontal scroll offset of a [`Self::with_line_scroll`] field.
    pub fn with_scroll(mut self, scroll: f32) -> Self {
        self.scroll = scroll.max(0.0);
        self
    }

    /// Draw a one-line field as a clipped horizontal viewport. The value is
    /// measured at its natural width (never wrapped), painted through a clip
    /// the width of the field, and shifted by the scroll offset so the caret
    /// stays visible.
    pub fn with_line_scroll(mut self, line_scroll: bool) -> Self {
        self.line_scroll = line_scroll;
        self
    }

    /// Observe the caret after every move or edit, together with the scroll
    /// offset and whether the whole run is still selected. The app stores the
    /// three so the next frame's rebuilt field starts where the user left it.
    pub fn with_on_caret_change<F: FnMut(usize, f32, bool) + 'static>(
        mut self,
        callback: F,
    ) -> Self {
        self.on_caret_change = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_submit<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_submit = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    fn rebuild(&mut self, app: &AppContext) {
        let padding = app.theme.spacing_px(SpacingToken::Md);
        let empty = self.value.is_empty();
        let display = if empty && !self.placeholder.is_empty() {
            self.placeholder.clone()
        } else if self.masked && !empty {
            "\u{2022}".repeat(self.value.chars().count())
        } else {
            self.value.clone()
        };
        let color = if empty {
            ColorToken::Muted
        } else {
            ColorToken::Text
        };
        let make_text = |content: &str| {
            let mut text = Text::new(content.to_string())
                .with_theme_color(color, app)
                .with_max_lines(1);
            if let Some(size) = self.font_size {
                text = text.with_font_size(size);
            }
            if let Some(weight) = self.font_weight {
                text = text.with_weight(weight);
            }
            text.finish()
        };
        let mut row = Flex::row().with_cross_axis_alignment(CrossAxisAlignment::Center);
        // A scrolling line owns its natural width and is clipped by the
        // viewport below; filling the flex would let the text wrap onto a
        // second row inside the narrow title box.
        if self.full_width && !self.line_scroll {
            row = row.with_main_axis_size(MainAxisSize::Max);
        }
        row = row.with_child(Empty::new().with_size(vec2f(0.0, CARET_HEIGHT)).finish());
        if self.focused && empty {
            row = row.with_child(caret_beam(app));
            row = row.with_child(make_text(&display));
        } else if self.focused && self.select_all && !empty {
            row = row.with_child(
                Container::new(make_text(&display))
                    .with_background(Fill::Solid(app.theme.color(ColorToken::Selection)))
                    .finish(),
            );
            // The selection's insertion point is at its end.
            row = row.with_child(caret_beam(app));
        } else if self.focused && !empty {
            // 440: split at the caret so the beam is drawn where typing will
            // land. The beam takes no horizontal advance, so the line's own
            // metrics do not move as the caret moves.
            let count = self.value.chars().count();
            let caret = self.caret.min(count);
            let before: String = self.value.chars().take(caret).collect();
            let after: String = self.value.chars().skip(caret).collect();
            row = row.with_child(make_text(&before));
            row = row.with_child(caret_beam(app));
            row = row.with_child(make_text(&after));
        } else {
            row = row.with_child(make_text(&display));
        }
        // Leave the caret a couple of points of trailing room in a scrolling
        // line: at the very end it must sit inside the clip, not on its edge.
        if self.line_scroll {
            row = row.with_child(
                Empty::new()
                    .with_size(vec2f(LINE_TRAIL, CARET_HEIGHT))
                    .finish(),
            );
        }
        let line: Box<dyn Element> = if self.line_scroll {
            ScrollLine::new(row.finish(), self.scroll, self.full_width).finish()
        } else {
            row.finish()
        };
        let container = if self.plain {
            // A prompt line owns no chrome: only a little vertical padding so
            // the press target is taller than the glyphs it draws.
            Container::new(line).with_padding(EdgeInsets::new(
                0.0,
                padding * 0.5,
                0.0,
                padding * 0.5,
            ))
        } else {
            let container = Container::new(line)
                .with_padding(EdgeInsets::uniform(padding))
                .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)));
            if self.focused {
                container.with_border(app.theme.color(ColorToken::Focus).into())
            } else {
                container.with_border(app.theme.color(ColorToken::Border).into())
            }
        };
        self.root = Some(container.finish());
    }

    /// The font size the glyphs are measured at: the caller's own run size, or
    /// the widget's default when nobody set one.
    fn measured_font_size(&self) -> f32 {
        self.font_size.unwrap_or(12.0)
    }

    /// The text the field draws: its value, or the placeholder while empty.
    fn shown_text(&self) -> String {
        if self.value.is_empty() && !self.placeholder.is_empty() {
            self.placeholder.clone()
        } else if self.masked && !self.value.is_empty() {
            "\u{2022}".repeat(self.value.chars().count())
        } else {
            self.value.clone()
        }
    }

    fn run_width(&self, text: &str) -> f32 {
        crate::elements::text::measure_text(text, self.measured_font_size(), 1.2, f32::INFINITY).x
    }

    /// 440: the character offset nearest a horizontal point in the field.
    fn caret_from_x(&self, x: f32) -> usize {
        let mut best = 0;
        let mut best_distance = x.abs();
        let mut prefix = String::new();
        for (index, ch) in self.value.chars().enumerate() {
            prefix.push(ch);
            let width = self.run_width(&prefix);
            let distance = (width - x).abs();
            if distance < best_distance {
                best_distance = distance;
                best = index + 1;
            }
        }
        best
    }

    /// The horizontal room the scrolling line has: the field's own width less
    /// the padding the container spends around it.
    fn line_viewport(&self) -> f32 {
        let horizontal = if self.plain {
            0.0
        } else {
            // A non-plain field pads uniformly; the scrollable title is plain.
            24.0
        };
        (self.size.map(|size| size.x).unwrap_or(0.0) - horizontal).max(0.0)
    }

    /// Move the scroll offset so the caret stays inside the visible line. A
    /// selected run is pinned at its beginning (the requirement on entry), so
    /// only an actual caret move scrolls the field.
    fn ensure_caret_visible(&mut self) {
        if !self.line_scroll {
            return;
        }
        let viewport = self.line_viewport();
        if viewport <= 0.0 {
            return;
        }
        if self.select_all {
            self.scroll = 0.0;
            return;
        }
        let content = self.run_width(&self.shown_text()) + LINE_TRAIL;
        let max = (content - viewport).max(0.0);
        let caret = self.caret.min(self.value.chars().count());
        let caret_x = self.run_width(&self.value.chars().take(caret).collect::<String>());
        let margin = 2.0f32.min(viewport * 0.5);
        if caret_x < self.scroll + margin {
            self.scroll = (caret_x - margin).max(0.0);
        } else if caret_x > self.scroll + viewport - margin {
            self.scroll = (caret_x + margin - viewport).max(0.0);
        }
        self.scroll = self.scroll.clamp(0.0, max);
    }

    fn notify_caret(&self) {
        if let Some(callback) = self.on_caret_change.as_ref() {
            (callback.borrow_mut())(self.caret, self.scroll, self.select_all);
        }
    }
}

/// A one-line viewport: the line keeps its natural width, is clipped to the
/// field, and is painted shifted by the scroll offset. It is what stops a long
/// title from wrapping to a second row or painting under the trailing controls.
struct ScrollLine {
    child: Option<Box<dyn Element>>,
    offset: f32,
    fill_width: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ScrollLine {
    fn new(child: Box<dyn Element>, offset: f32, fill_width: bool) -> Self {
        Self {
            child: Some(child),
            offset,
            fill_width,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ScrollLine {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let child_size = match self.child.as_mut() {
            Some(child) => child.layout(
                SizeConstraint::new(vec2f(0.0, 0.0), vec2f(f32::INFINITY, constraint.max.y)),
                ctx,
                app,
            ),
            None => Vector2F::zero(),
        };
        let width = if self.fill_width && constraint.max.x.is_finite() {
            constraint.max.x
        } else {
            child_size.x.min(constraint.max.x).max(constraint.min.x)
        };
        let height = child_size.y.min(constraint.max.y).max(constraint.min.y);
        self.offset = self.offset.clamp(0.0, (child_size.x - width).max(0.0));
        let size = vec2f(width, height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or_default();
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.clip_rect(crate::geometry::rectf(origin.x, origin.y, size.x, size.y));
        }
        if let Some(child) = self.child.as_mut() {
            child.paint(vec2f(origin.x - self.offset, origin.y), ctx, app);
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }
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
        app: &AppContext,
    ) -> bool {
        if let Some(child) = self.child.as_mut() {
            child.dispatch_event(event, ctx, app)
        } else {
            false
        }
    }
}

impl Default for TextInput {
    fn default() -> Self {
        Self::new()
    }
}

impl Element for TextInput {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        if self.root.is_none() {
            self.rebuild(app);
        }
        let size = self.root.as_mut().unwrap().layout(constraint, ctx, app);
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
        _app: &AppContext,
    ) -> bool {
        match event {
            DispatchedEvent::MouseDown { position, .. } => {
                if let Some(bounds) = self.bounds() {
                    if bounds.contains(PointF::new(position.x, position.y)) {
                        let was_focused = self.focused;
                        self.focused = true;
                        self.select_all = false;
                        // 440: place the caret at the clicked offset, in the
                        // line's own coordinate space (the viewport's scroll
                        // offset included).
                        let pad = if self.plain { 0.0 } else { 12.0 };
                        let local = position.x - bounds.min_x() - pad + self.scroll;
                        self.caret = self.caret_from_x(local);
                        self.ensure_caret_visible();
                        self.notify_caret();
                        if !was_focused {
                            if let Some(cb) = self.on_focus_change.as_ref() {
                                (cb.borrow_mut())(true);
                            }
                        }
                        return true;
                    }
                    if self.focused {
                        self.focused = false;
                        if let Some(cb) = self.on_focus_change.as_ref() {
                            (cb.borrow_mut())(false);
                        }
                    }
                }
                false
            }
            DispatchedEvent::KeyDown { key, .. } => {
                if !self.focused {
                    return false;
                }
                let count = self.value.chars().count();
                let changed = match key.as_str() {
                    "Enter" => {
                        if let Some(cb) = self.on_submit.as_ref() {
                            (cb.borrow_mut())();
                        }
                        return true;
                    }
                    "ArrowRight" if self.select_all => {
                        self.select_all = false;
                        self.caret = count;
                        false
                    }
                    "ArrowLeft" if self.select_all => {
                        self.select_all = false;
                        self.caret = 0;
                        false
                    }
                    "ArrowRight" => {
                        self.select_all = false;
                        self.caret = (self.caret + 1).min(count);
                        false
                    }
                    "ArrowLeft" => {
                        self.select_all = false;
                        self.caret = self.caret.saturating_sub(1);
                        false
                    }
                    "Home" => {
                        self.select_all = false;
                        self.caret = 0;
                        false
                    }
                    "End" => {
                        self.select_all = false;
                        self.caret = count;
                        false
                    }
                    "Backspace" => {
                        if self.select_all {
                            self.value.clear();
                            self.select_all = false;
                            self.caret = 0;
                            true
                        } else if self.caret > 0 {
                            let mut chars: Vec<char> = self.value.chars().collect();
                            chars.remove(self.caret - 1);
                            self.caret -= 1;
                            self.value = chars.into_iter().collect();
                            true
                        } else {
                            false
                        }
                    }
                    _ if key.chars().count() == 1 => {
                        if self.select_all {
                            self.value.clear();
                            self.select_all = false;
                            self.caret = 0;
                        }
                        let mut chars: Vec<char> = self.value.chars().collect();
                        chars.insert(self.caret.min(chars.len()), key.chars().next().unwrap());
                        self.caret += 1;
                        self.value = chars.into_iter().collect();
                        true
                    }
                    _ => return false,
                };
                if changed {
                    if let Some(cb) = self.on_change.as_ref() {
                        (cb.borrow_mut())(self.value.clone());
                    }
                }
                self.ensure_caret_visible();
                self.notify_caret();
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
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    /// The rect of the insertion beam `commands` paint: the one fill in the
    /// focus blue that is a caret across.
    fn caret_rect(commands: &[RenderCommand], app: &AppContext) -> crate::geometry::RectF {
        use crate::elements::caret::{CARET_HEIGHT, CARET_WIDTH};

        let focus = app.theme.color(ColorToken::Focus);
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == focus
                        && (rect.width() - CARET_WIDTH).abs() < 0.5
                        && (rect.height() - CARET_HEIGHT).abs() < 0.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the focused field draws its beam: {commands:?}"))
    }

    /// The command that draws the run `text`, from which the field's own
    /// position for it is read.
    fn drawn_run<'a>(commands: &'a [RenderCommand], text: &str) -> &'a RenderCommand {
        commands
            .iter()
            .find(|command| {
                matches!(command, RenderCommand::DrawText { text: drawn, .. } if drawn == text)
            })
            .unwrap_or_else(|| panic!("the run {text:?} is drawn: {commands:?}"))
    }

    /// The width the row spends on `drawn`: a text box is as wide as its own
    /// ink, measured at the size and the wrap width the command carries.
    fn run_width(drawn: &RenderCommand) -> f32 {
        use crate::platform::text_atlas::measure_text_family;

        let RenderCommand::DrawText {
            text,
            font_size,
            line_height,
            max_width,
            font_weight,
            font_family,
            ..
        } = drawn
        else {
            panic!("a drawn run is a text command: {drawn:?}");
        };
        measure_text_family(
            text,
            *font_size,
            *line_height,
            *max_width,
            *font_weight,
            *font_family,
            false,
        )
        .x
    }

    /// A focused, empty field draws its beam over the first character of the
    /// placeholder, the way the rich input does: the guide stands where the
    /// user's own text starts, and the beam asks the row for no room, so the
    /// guide keeps its place and its muted colour under it.
    #[test]
    fn an_empty_focused_field_puts_its_beam_on_the_placeholder() {
        let app = AppContext::default();
        let mut field: Box<dyn Element> = Box::new(
            TextInput::new()
                .with_placeholder("New group name")
                .with_focused(true),
        );
        let commands = render_element(&mut field, vec2f(200.0, 40.0), &app);
        let beam = caret_rect(&commands, &app);
        let RenderCommand::DrawText { origin, color, .. } = drawn_run(&commands, "New group name")
        else {
            unreachable!()
        };
        assert_eq!(
            *color,
            app.theme.color(ColorToken::Muted),
            "the placeholder is still the muted guide: {commands:?}"
        );
        assert!(
            (beam.min_x() - origin.x).abs() < 0.5,
            "the beam sits on the first character of the placeholder, got x={} against {}",
            beam.min_x(),
            origin.x
        );
    }

    /// A field with a value in it is unchanged in shape: the whole value is
    /// drawn and the beam trails it at the pen, where the next character lands.
    #[test]
    fn a_field_with_a_value_keeps_its_beam_at_the_end_of_the_text() {
        let app = AppContext::default();
        let mut field: Box<dyn Element> = Box::new(
            TextInput::new()
                .with_value("hi")
                .with_placeholder("New group name")
                .with_focused(true),
        );
        let commands = render_element(&mut field, vec2f(200.0, 40.0), &app);
        let beam = caret_rect(&commands, &app);

        let value = drawn_run(&commands, "hi");
        let RenderCommand::DrawText { origin, .. } = value else {
            unreachable!()
        };
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "New group name"
            )),
            "a field with a value draws no placeholder: {commands:?}"
        );
        assert!(
            (beam.min_x() - (origin.x + run_width(value))).abs() < 0.5,
            "the beam trails the value at the pen, got x={} against {}",
            beam.min_x(),
            origin.x + run_width(value)
        );
    }

    /// The beam is taller than the text it sits beside, so the field reserves
    /// its line box in both states: focusing it paints the beam without
    /// changing the field's height.
    #[test]
    fn focusing_the_field_keeps_its_height() {
        let app = AppContext::default();
        let size = |field: &mut TextInput| {
            field.layout(
                SizeConstraint::loose(vec2f(200.0, 200.0)),
                &mut LayoutContext::default(),
                &app,
            )
        };

        let mut idle = TextInput::new().with_value("hi");
        let mut focused = TextInput::new().with_value("hi").with_focused(true);
        assert_eq!(
            size(&mut idle).y,
            size(&mut focused).y,
            "the focus beam does not grow the field"
        );
    }

    #[test]
    fn text_input_accepts_text() {
        let app = AppContext::default();
        let mut input = TextInput::new();
        input.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        input.paint(vec2f(0.0, 0.0), &mut PaintContext::default(), &app);

        let mut event_ctx = EventContext::default();
        assert!(input.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(5.0, 5.0),
                button: 0,
            },
            &mut event_ctx,
            &app,
        ));
        assert!(input.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "a".to_string(),
                modifiers: Default::default(),
            },
            &mut event_ctx,
            &app,
        ));
        assert_eq!(input.value(), "a");
    }

    /// A focused field draws its insertion beam and its ring in the focus blue,
    /// and neither survives the blur: the beam is gone and the ring is back to
    /// the plain border.
    #[test]
    fn the_focused_field_paints_its_caret_and_ring_in_the_focus_blue() {
        use crate::elements::caret::{CARET_HEIGHT, CARET_WIDTH};
        use crate::render::RenderCommand;
        use crate::test_util::render_element;

        let app = AppContext::default();
        let focus = app.theme.color(ColorToken::Focus);
        let border = app.theme.color(ColorToken::Border);

        let mut field: Box<dyn Element> =
            Box::new(TextInput::new().with_value("hi").with_focused(true));
        let commands = render_element(&mut field, vec2f(200.0, 40.0), &app);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == focus
                        && (rect.width() - CARET_WIDTH).abs() < 0.5
                        && (rect.height() - CARET_HEIGHT).abs() < 0.5
            )),
            "the focused field draws its beam in the focus blue: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { color, .. } if *color == focus
            )),
            "the focused field's ring is the focus blue: {commands:?}"
        );

        let mut blurred: Box<dyn Element> = Box::new(TextInput::new().with_value("hi"));
        let commands = render_element(&mut blurred, vec2f(200.0, 40.0), &app);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == focus
            )),
            "a blurred field draws no caret: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { color, .. } if *color == border
            )),
            "a blurred field keeps the plain border ring: {commands:?}"
        );
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { color, .. } if *color == focus
            )),
            "a blurred field draws no focus ring: {commands:?}"
        );
    }

    /// A full-width field fills the band it is given; a field that asks for
    /// nothing keeps hugging its own text.
    #[test]
    fn a_full_width_field_spans_the_band_it_is_given() {
        let app = AppContext::default();
        let ring_width = |field: &mut Box<dyn Element>| -> f32 {
            render_element(field, vec2f(320.0, 40.0), &app)
                .iter()
                .find_map(|command| match command {
                    RenderCommand::StrokeRect { rect, .. } => Some(rect.width()),
                    _ => None,
                })
                .expect("the field draws its ring")
        };

        let mut hugging: Box<dyn Element> = Box::new(TextInput::new().with_value("hi"));
        assert!(
            ring_width(&mut hugging) < 320.0,
            "a plain field hugs its text"
        );
        let mut spanning: Box<dyn Element> =
            Box::new(TextInput::new().with_value("hi").with_full_width(true));
        assert_eq!(
            ring_width(&mut spanning),
            320.0,
            "a full-width field spans the band"
        );
    }

    /// A plain field is a prompt line: no box, no ring, and the caret is the
    /// only thing that marks the focus.
    #[test]
    fn a_plain_field_draws_a_prompt_line_with_no_chrome() {
        use crate::elements::caret::CARET_WIDTH;

        let app = AppContext::default();
        let focus = app.theme.color(ColorToken::Focus);
        let mut field: Box<dyn Element> = Box::new(
            TextInput::new()
                .with_placeholder("Dispatch a new agent…")
                .with_focused(true)
                .with_plain(true)
                .with_full_width(true),
        );
        let commands = render_element(&mut field, vec2f(320.0, 40.0), &app);
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::StrokeRect { .. })),
            "a plain field draws no border or ring: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == focus
                        && (rect.width() - CARET_WIDTH).abs() < 0.5
            )),
            "the caret still marks the focus: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "Dispatch a new agent…"
            )),
            "the prompt line draws its placeholder: {commands:?}"
        );
    }
}

#[cfg(test)]
mod select_all_tests {
    use super::*;
    use crate::event::DispatchedEvent;
    use crate::geometry::vec2f;
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    /// 440: Right-arrow with all text selected deselects and puts the caret at
    /// the END, so the next character appends instead of replacing the run.
    #[test]
    fn right_arrow_deselects_and_moves_the_caret_to_the_end() {
        let app = AppContext::default();
        let seen: std::rc::Rc<std::cell::RefCell<Vec<String>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = seen.clone();
        let mut input = TextInput::new()
            .with_value("Alpha title")
            .with_focused(true)
            .with_select_all(true)
            .with_on_change(move |value| sink.borrow_mut().push(value))
            .finish();
        let mut ctx = EventContext::default();
        assert!(input.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "ArrowRight".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        ));
        assert!(input.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "!".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        ));
        assert_eq!(seen.borrow().as_slice(), ["Alpha title!"]);
    }

    #[test]
    fn select_all_highlights_the_run_and_typing_replaces_it() {
        let app = AppContext::default();
        let seen: std::rc::Rc<std::cell::RefCell<Vec<String>>> =
            std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = seen.clone();
        let mut input = TextInput::new()
            .with_value("Alpha title")
            .with_focused(true)
            .with_select_all(true)
            .with_on_change(move |value| sink.borrow_mut().push(value))
            .finish();
        let commands = render_element(&mut input, vec2f(400.0, 40.0), &app);
        let selected = app.theme.color(ColorToken::Selection);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, rect, .. }
                    if *color == selected && rect.width() > 40.0 && rect.height() < 30.0
            )),
            "the whole value is highlighted: {commands:?}"
        );
        let mut ctx = EventContext::default();
        assert!(input.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "B".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        ));
        assert_eq!(seen.borrow().as_slice(), ["B"], "typing replaces the run");
    }
}

#[cfg(test)]
mod line_scroll_tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::event::DispatchedEvent;
    use crate::geometry::{vec2f, RectF};
    use crate::render::RenderCommand;
    use crate::test_util::render_element;

    const LONG: &str = "Logic Pro MCP Control and Deep House Production Session";

    fn field_with_state(
        caret: usize,
        scroll: f32,
        select_all: bool,
        seen: Rc<RefCell<Vec<(usize, f32, bool)>>>,
    ) -> Box<dyn Element> {
        Box::new(
            TextInput::new()
                .with_value(LONG)
                .with_focused(true)
                .with_plain(true)
                .with_full_width(true)
                .with_line_scroll(true)
                .with_caret(caret)
                .with_scroll(scroll)
                .with_select_all(select_all)
                .with_font_size(14.5)
                .with_on_caret_change(move |caret, scroll, all| {
                    seen.borrow_mut().push((caret, scroll, all))
                }),
        )
    }

    fn line_field(
        select_all: bool,
        seen: Rc<RefCell<Vec<(usize, f32, bool)>>>,
    ) -> Box<dyn Element> {
        field_with_state(LONG.chars().count(), 0.0, select_all, seen)
    }

    fn line_clip(commands: &[RenderCommand]) -> RectF {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect) => Some(*rect),
                _ => None,
            })
            .expect("a scrolling line clips its viewport")
    }

    fn drawn_run<'a>(commands: &'a [RenderCommand], text: &str) -> &'a RenderCommand {
        commands
            .iter()
            .find(|command| {
                matches!(command, RenderCommand::DrawText { text: drawn, .. } if drawn == text)
            })
            .unwrap_or_else(|| panic!("the run {text:?} is drawn: {commands:?}"))
    }

    fn key(name: &str) -> DispatchedEvent {
        DispatchedEvent::KeyDown {
            key: name.to_string(),
            modifiers: Default::default(),
        }
    }

    /// 1217/1221: entry keeps the value on ONE natural-width line inside a
    /// clipped viewport; it never asks the renderer to wrap it.
    #[test]
    fn a_scrolling_title_stays_one_unwrapped_line() {
        let app = AppContext::default();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut field = line_field(true, seen);
        let commands = render_element(&mut field, vec2f(120.0, 26.0), &app);
        let clip = line_clip(&commands);
        assert!(
            (clip.width() - 120.0).abs() < 0.5,
            "the viewport is the field's own width: {clip:?}"
        );
        let RenderCommand::DrawText {
            origin,
            max_width,
            text,
            ..
        } = drawn_run(&commands, LONG)
        else {
            unreachable!()
        };
        assert_eq!(text, LONG, "the whole title is one run");
        assert!(
            max_width.is_infinite(),
            "the line is measured at its natural width, never wrapped: {max_width}"
        );
        assert!(
            (origin.x - clip.min_x()).abs() < 0.5,
            "entry pins the visible start at the box's left edge: {origin:?} vs {clip:?}"
        );
    }

    /// 1218/1221: typing after deleting the selection starts the new title at
    /// offset 0 and reports the new caret; the run is not re-selected.
    #[test]
    fn typing_after_deleting_the_selection_keeps_the_start_visible() {
        let app = AppContext::default();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut field = line_field(true, seen.clone());
        let mut ctx = EventContext::default();
        let _ = field.dispatch_event(&key("Backspace"), &mut ctx, &app);
        let _ = field.dispatch_event(&key("H"), &mut ctx, &app);
        let _ = field.dispatch_event(&key("i"), &mut ctx, &app);

        let commands = render_element(&mut field, vec2f(120.0, 26.0), &app);
        let clip = line_clip(&commands);
        let RenderCommand::DrawText { origin, text, .. } = drawn_run(&commands, "Hi") else {
            unreachable!()
        };
        assert_eq!(text, "Hi");
        assert!(
            origin.x >= clip.min_x() - 0.5 && origin.x <= clip.max_x(),
            "the new short title starts inside the box: {origin:?} vs {clip:?}"
        );
        let (caret, scroll, all) = *seen.borrow().last().expect("the edit reports its caret");
        assert_eq!(caret, 2, "the caret trails the typed title");
        assert_eq!(scroll, 0.0, "a short title needs no scroll");
        assert!(!all, "typing replaced the one-time selection");
    }

    /// 1219/1221: Right/End reveal the end of the line (a positive scroll),
    /// and Left/Home return to offset 0 without moving the line vertically.
    #[test]
    fn arrows_and_home_end_scroll_the_line_to_keep_the_caret_visible() {
        let app = AppContext::default();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut field = line_field(true, seen.clone());
        let mut ctx = EventContext::default();

        // A selected run starts at the beginning: no scroll yet.
        let _ = render_element(&mut field, vec2f(120.0, 26.0), &app);
        let _ = field.dispatch_event(&key("ArrowRight"), &mut ctx, &app);
        let (caret, scroll, all) = *seen.borrow().last().unwrap();
        // The app rebuilds the field from this state next frame; do the same
        // so the viewport gets the new scroll offset.
        let mut field = field_with_state(caret, scroll, all, seen.clone());
        let commands = render_element(&mut field, vec2f(120.0, 26.0), &app);
        let clip = line_clip(&commands);
        let beam = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(ColorToken::Focus)
                        && (rect.width() - 1.0).abs() < 0.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the caret is drawn");
        assert!(
            beam.min_x() >= clip.min_x() - 0.5 && beam.max_x() <= clip.max_x() + 0.5,
            "Right-arrow scrolls the end caret into view: {beam:?} vs {clip:?}"
        );
        assert_eq!(caret, LONG.chars().count(), "Right-arrow lands at the end");
        assert!(scroll > 0.0, "the line scrolled to show the end: {scroll}");
        assert!(!all, "the selection was cleared once");

        // Home returns to the start with no offset.
        let _ = field.dispatch_event(&key("Home"), &mut ctx, &app);
        let (caret, scroll, all) = *seen.borrow().last().unwrap();
        let mut field = field_with_state(caret, scroll, all, seen.clone());
        let commands = render_element(&mut field, vec2f(120.0, 26.0), &app);
        let clip = line_clip(&commands);
        let RenderCommand::DrawText { origin, .. } = drawn_run(&commands, LONG) else {
            unreachable!()
        };
        assert!(
            (origin.x - clip.min_x()).abs() < 0.5,
            "Home scrolls back to the beginning: {origin:?} vs {clip:?}"
        );
        let line_ys: Vec<f32> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { origin, .. } => Some(origin.y),
                _ => None,
            })
            .collect();
        assert!(
            line_ys
                .windows(2)
                .all(|pair| (pair[0] - pair[1]).abs() < 0.5),
            "the line never jumps to a second row: {line_ys:?}"
        );
        assert_eq!(caret, 0);
        assert_eq!(scroll, 0.0);

        // End returns to the end.
        let _ = field.dispatch_event(&key("End"), &mut ctx, &app);
        let (caret, scroll, all) = *seen.borrow().last().unwrap();
        let mut field = field_with_state(caret, scroll, all, seen.clone());
        let _ = render_element(&mut field, vec2f(120.0, 26.0), &app);
        let (caret, scroll, _) = *seen.borrow().last().unwrap();
        assert_eq!(caret, LONG.chars().count());
        assert!(scroll > 0.0, "End scrolls the field: {scroll}");

        // Left from the selected state lands at the start, not the end.
        let seen_left = Rc::new(RefCell::new(Vec::new()));
        let mut left = line_field(true, seen_left.clone());
        let _ = render_element(&mut left, vec2f(120.0, 26.0), &app);
        let _ = left.dispatch_event(&key("ArrowLeft"), &mut ctx, &app);
        let (caret, scroll, all) = *seen_left.borrow().last().unwrap();
        assert_eq!(caret, 0, "Left-arrow with a selection goes to the start");
        assert_eq!(scroll, 0.0);
        assert!(!all);
    }
}
