//! File attachment tags shared by the composer and the transcript.
//!
//! A non-image attachment is shown as a compact tag that names only the file's
//! basename and leads with its real file-type icon from the icon atlas. The full
//! path stays in the tag's accessibility label for screen readers but never
//! appears as visible tag text or as a hover tooltip. Tags share one wrapping row so
//! multiple attachments keep their spacing and wrap cleanly in narrow lanes; a
//! long basename ellipsizes inside its tag instead of pushing the row out.
//!
//! Composer tags are chips at rest. Transcript tags (file attachments above a
//! user bubble and assistant file mentions) rest as plain icon+basename text on
//! the message background and only paint the chip surface while hovered,
//! pressed or keyboard-focused; the box metrics never change between states.
//!
//! Photos keep their own thumbnail/photo-frame path (`photo_attachment`); this
//! module is for every other attachment kind.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::file_icon::file_icon_name;
use crate::elements::interactive::{handle_mouse_event, InteractiveState};
use crate::elements::text::measure_text;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, PointF, RectF, Vector2F};
use crate::platform::icon_atlas::colored_icon_details;
use crate::theme::ColorToken;

/// The tag's fixed height, matching the composer's other compact controls.
pub const FILE_ATTACHMENT_TAG_HEIGHT: f32 = 24.0;
/// The tag label's type size.
pub const FILE_ATTACHMENT_TAG_FONT_SIZE: f32 = 13.0;
/// The tag label's line height.
pub const FILE_ATTACHMENT_TAG_LINE_HEIGHT: f32 = 1.2;
/// The real file-type icon's square size.
pub const FILE_ATTACHMENT_TAG_ICON_SIZE: f32 = 14.0;
/// The tag's corner radius, shared with the composer's controls.
pub const FILE_ATTACHMENT_TAG_RADIUS: f32 = crate::elements::COMPOSER_CONTROL_RADIUS;
/// Horizontal inset inside a tag.
pub const FILE_ATTACHMENT_TAG_PAD_X: f32 = 8.0;
/// Space between the icon and the basename.
pub const FILE_ATTACHMENT_TAG_ICON_GAP: f32 = 6.0;
/// The optional remove control's square size.
pub const FILE_ATTACHMENT_TAG_CLOSE_SIZE: f32 = 14.0;
/// Space between the basename and the remove control.
pub const FILE_ATTACHMENT_TAG_CLOSE_GAP: f32 = 4.0;
/// The widest a single tag grows before its basename ellipsizes.
pub const FILE_ATTACHMENT_TAG_MAX_WIDTH: f32 = 320.0;
/// Gap between tags and between wrapped runs.
pub const FILE_ATTACHMENT_TAG_GAP: f32 = 6.0;

/// The visible name of an attachment: its final path component only.
///
/// Both `/` and `\` are treated as separators so a Windows path stored by a
/// remote or cross-platform host still shows just the file name. A path with
/// no final component falls back to the original string.
pub fn attachment_basename(path: &str) -> String {
    crate::path_util::basename(path).to_string()
}

fn close_dims(removable: bool) -> f32 {
    if removable {
        FILE_ATTACHMENT_TAG_CLOSE_GAP + FILE_ATTACHMENT_TAG_CLOSE_SIZE
    } else {
        0.0
    }
}

/// One file attachment/mention tag: real file-type icon, basename only, optional
/// remove control. The full path is carried by the tag's accessibility label
/// (never by the visible label and never as a hover tooltip).
pub struct FileAttachmentTag {
    path: String,
    label: String,
    icon_name: &'static str,
    on_remove: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// Whether the tag is a chip at rest (the composer's attachment strip) or
    /// plain inline text that only paints its chip on hover/focus (the
    /// transcript's file tags).
    chip_at_rest: bool,
    focused: bool,
    state: InteractiveState,
    shown: String,
    label_width: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl FileAttachmentTag {
    pub fn new(path: impl Into<String>) -> Self {
        let path = path.into();
        let label = attachment_basename(&path);
        // `file_icon_name` reads the extension from the string; passing the
        // basename keeps a directory dot in the path from confusing it.
        let icon_name = file_icon_name(&label);
        Self {
            path,
            label,
            icon_name,
            on_remove: None,
            on_click: None,
            chip_at_rest: true,
            focused: false,
            state: InteractiveState::default(),
            shown: String::new(),
            label_width: 0.0,
            size: None,
            origin: None,
        }
    }

    pub fn with_on_remove<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_remove = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Make the tag clickable as a whole (transcript file tags open their file).
    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The accessible name of this tag: the attachment's full path.
    ///
    /// Screen readers receive the full path while the visible tag shows only
    /// the basename; hovering never reveals the path as a tooltip.
    pub fn accessibility_label(&self) -> &str {
        &self.path
    }

    /// Draw no chip fill or border at rest; hover, press and keyboard focus
    /// paint the compact chip within the exact same box.
    pub fn with_chip_at_rest(mut self, chip_at_rest: bool) -> Self {
        self.chip_at_rest = chip_at_rest;
        self
    }

    /// Paint the focused chip state (the keyboard is on this tag).
    pub fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    fn is_removable(&self) -> bool {
        self.on_remove.is_some()
    }

    fn chrome_width(&self) -> f32 {
        FILE_ATTACHMENT_TAG_PAD_X * 2.0
            + FILE_ATTACHMENT_TAG_ICON_SIZE
            + FILE_ATTACHMENT_TAG_ICON_GAP
            + close_dims(self.is_removable())
    }

    fn close_rect(&self, origin: Vector2F) -> Option<RectF> {
        if !self.is_removable() {
            return None;
        }
        let size = self.size?;
        let x = origin.x + size.x - FILE_ATTACHMENT_TAG_PAD_X - FILE_ATTACHMENT_TAG_CLOSE_SIZE;
        let y = origin.y + (size.y - FILE_ATTACHMENT_TAG_CLOSE_SIZE) * 0.5;
        Some(rectf(
            x,
            y,
            FILE_ATTACHMENT_TAG_CLOSE_SIZE,
            FILE_ATTACHMENT_TAG_CLOSE_SIZE,
        ))
    }
}

impl Element for FileAttachmentTag {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let cap = if constraint.max.x.is_finite() {
            constraint.max.x.max(0.0).min(FILE_ATTACHMENT_TAG_MAX_WIDTH)
        } else {
            FILE_ATTACHMENT_TAG_MAX_WIDTH
        };
        let chrome = self.chrome_width();
        let label_max = (cap - chrome).max(0.0);
        let natural_label = measure_text(
            &self.label,
            FILE_ATTACHMENT_TAG_FONT_SIZE,
            FILE_ATTACHMENT_TAG_LINE_HEIGHT,
            f32::INFINITY,
        );
        if natural_label.x <= label_max {
            self.shown = self.label.clone();
        } else if label_max > 0.0 {
            self.shown = crate::elements::conversation_list_item::truncate_with_ellipsis(
                &self.label,
                FILE_ATTACHMENT_TAG_FONT_SIZE,
                FILE_ATTACHMENT_TAG_LINE_HEIGHT,
                label_max,
            );
        } else {
            self.shown.clear();
        }
        self.label_width = measure_text(
            &self.shown,
            FILE_ATTACHMENT_TAG_FONT_SIZE,
            FILE_ATTACHMENT_TAG_LINE_HEIGHT,
            f32::INFINITY,
        )
        .x
        .min(label_max);
        let width = (chrome + self.label_width).min(cap.max(chrome.min(cap)));
        let size = vec2f(width, FILE_ATTACHMENT_TAG_HEIGHT);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(rect);
        let pressed = (self.state.pressed || app.pointer_down.get()) && hovered;
        let show_chip = self.chip_at_rest || hovered || pressed || self.focused;
        let close_rect = self.close_rect(origin);
        let close_hovered = close_rect.is_some_and(|rect| ctx.hovered(rect));
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        if show_chip {
            let fill = if pressed {
                app.theme.color(ColorToken::Selected)
            } else {
                app.theme.color(ColorToken::Hover)
            };
            renderer.fill_rounded_rect(rect, fill, FILE_ATTACHMENT_TAG_RADIUS);
            renderer.stroke_rect(
                rect,
                app.theme.color(ColorToken::Border),
                1.0,
                FILE_ATTACHMENT_TAG_RADIUS,
            );
            if self.focused {
                renderer.stroke_rect(
                    rect,
                    app.theme.color(ColorToken::Focus),
                    2.0,
                    FILE_ATTACHMENT_TAG_RADIUS,
                );
            }
        }
        let text_color = app.theme.color(ColorToken::Text);
        let muted = app.theme.color(ColorToken::Muted);
        let icon_rect = rectf(
            origin.x + FILE_ATTACHMENT_TAG_PAD_X,
            origin.y + (size.y - FILE_ATTACHMENT_TAG_ICON_SIZE) * 0.5,
            FILE_ATTACHMENT_TAG_ICON_SIZE,
            FILE_ATTACHMENT_TAG_ICON_SIZE,
        );
        let label_x =
            origin.x + FILE_ATTACHMENT_TAG_PAD_X + FILE_ATTACHMENT_TAG_ICON_SIZE + FILE_ATTACHMENT_TAG_ICON_GAP;
        let label_line = FILE_ATTACHMENT_TAG_FONT_SIZE * FILE_ATTACHMENT_TAG_LINE_HEIGHT;
        let label_origin = vec2f(label_x, origin.y + (size.y - label_line) * 0.5);
        if let Some(icon) = colored_icon_details(self.icon_name) {
            renderer.draw_image(
                icon_rect,
                format!("file-type:{}", self.icon_name),
                icon.width,
                icon.height,
                1,
                icon.data,
            );
        }
        if !self.shown.is_empty() {
            renderer.draw_text(
                label_origin,
                self.shown.clone(),
                FILE_ATTACHMENT_TAG_FONT_SIZE,
                text_color,
                self.label_width.max(1.0),
                FILE_ATTACHMENT_TAG_LINE_HEIGHT,
            );
        }
        if let Some(close_rect) = close_rect {
            if close_hovered {
                renderer.fill_rounded_rect(
                    close_rect,
                    app.theme.color(ColorToken::Selected),
                    4.0,
                );
            }
            let icon_size = FILE_ATTACHMENT_TAG_CLOSE_SIZE - 4.0;
            renderer.draw_icon(
                vec2f(
                    close_rect.min_x() + (close_rect.width() - icon_size) * 0.5,
                    close_rect.min_y() + (close_rect.height() - icon_size) * 0.5,
                ),
                "x-close",
                icon_size,
                if close_hovered { text_color } else { muted },
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn accessibility_label(&self) -> Option<&str> {
        Some(&self.path)
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(origin) = self.origin else {
            return false;
        };
        let origin = origin.xy();
        let primary = matches!(
            event,
            DispatchedEvent::MouseDown { button, .. } | DispatchedEvent::MouseUp { button, .. }
                if *button == crate::event::BUTTON_PRIMARY
        );
        if let Some(close_rect) = self.close_rect(origin) {
            if let DispatchedEvent::MouseUp { position, button } = event {
                if *button == crate::event::BUTTON_PRIMARY
                    && close_rect.contains(PointF::new(position.x, position.y))
                {
                    if let Some(on_remove) = self.on_remove.clone() {
                        (on_remove.borrow_mut())();
                    }
                    return true;
                }
            }
            if primary {
                if let DispatchedEvent::MouseDown { position, .. } = event {
                    if close_rect.contains(PointF::new(position.x, position.y)) {
                        return true;
                    }
                }
            }
        }
        if let Some(on_click) = self.on_click.clone() {
            if let DispatchedEvent::KeyDown { key, .. } = event {
                if self.focused && matches!(key.as_str(), "Enter" | "Space") {
                    (on_click.borrow_mut())();
                    return true;
                }
            }
            let Some(bounds) = self.bounds() else {
                return false;
            };
            let mut callback = move || (on_click.borrow_mut())();
            return handle_mouse_event(&mut self.state, event, bounds, ctx, &mut callback);
        }
        false
    }
}

/// A wrapping row of file attachment tags.
///
/// The row owns the same wrapping geometry as [`PhotoGrid`](crate::elements::PhotoGrid):
/// tags flow left to right and wrap onto a new run when the available width is
/// exhausted. Each tag is given at most the row's own width so a long basename
/// ellipsizes inside its tag even in a narrow composer or side panel. Each tag
/// carries its full path as an accessibility label only; hovering paints just
/// the compact chip and never reveals the path visibly.
pub struct FileAttachmentRow {
    items: Vec<(usize, String)>,
    on_remove: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_click: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    chip_at_rest: bool,
    children: Vec<Box<dyn Element>>,
    spacing: f32,
    run_spacing: f32,
    offsets: Vec<Vector2F>,
    sizes: Vec<Vector2F>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl FileAttachmentRow {
    /// Build a row from `(attachment_index, path)` pairs. The index is the
    /// attachment's position in the host-owned list, so a remove control drops
    /// exactly that attachment; a transcript row passes no `on_remove`.
    pub fn new(
        items: Vec<(usize, String)>,
        on_remove: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    ) -> Self {
        Self {
            items,
            on_remove,
            on_click: None,
            chip_at_rest: true,
            children: Vec::new(),
            spacing: FILE_ATTACHMENT_TAG_GAP,
            run_spacing: FILE_ATTACHMENT_TAG_GAP,
            offsets: Vec::new(),
            sizes: Vec::new(),
            size: None,
            origin: None,
        }
    }

    /// Leave the tags plain (no chip fill/border) at rest; hover, press and
    /// focus paint the same compact chip with the same layout box. The composer's
    /// attachment strip keeps the default chip-at-rest appearance.
    pub fn with_plain_at_rest(mut self, plain: bool) -> Self {
        self.chip_at_rest = !plain;
        self
    }

    /// Make every tag clickable, handing the tag's full path to `callback`.
    pub fn with_on_click<F: FnMut(String) + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The full-path accessibility label of every tag, in row order. None of
    /// these paths is painted or shown as a hover tooltip.
    pub fn accessibility_labels(&self) -> Vec<&str> {
        self.items
            .iter()
            .map(|(_, path)| path.as_str())
            .collect()
    }

    pub fn with_spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing.max(0.0);
        self
    }

    pub fn with_run_spacing(mut self, run_spacing: f32) -> Self {
        self.run_spacing = run_spacing.max(0.0);
        self
    }

    fn build_children(&mut self) {
        self.children = self
            .items
            .iter()
            .map(|(index, path)| {
                let mut tag = FileAttachmentTag::new(path.clone())
                    .with_chip_at_rest(self.chip_at_rest);
                if let Some(on_remove) = self.on_remove.as_ref() {
                    let on_remove = Rc::clone(on_remove);
                    let index = *index;
                    tag = tag.with_on_remove(move || (on_remove.borrow_mut())(index));
                }
                if let Some(on_click) = self.on_click.as_ref() {
                    let on_click = Rc::clone(on_click);
                    let path = path.clone();
                    tag = tag.with_on_click(move || (on_click.borrow_mut())(path.clone()));
                }
                tag.finish()
            })
            .collect();
    }

    pub fn finish(mut self) -> Box<dyn Element> {
        self.build_children();
        Box::new(self)
    }
}

impl Element for FileAttachmentRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        if self.children.is_empty() && !self.items.is_empty() {
            self.build_children();
        }
        let available = if constraint.max.x.is_finite() {
            constraint.max.x.max(0.0)
        } else {
            FILE_ATTACHMENT_TAG_MAX_WIDTH
        };
        self.offsets.clear();
        self.sizes.clear();
        let mut x = 0.0_f32;
        let mut y = 0.0_f32;
        let mut row_height = 0.0_f32;
        let mut row_first = 0_usize;
        let mut width = 0.0_f32;
        let child_constraint = SizeConstraint::new(
            Vector2F::zero(),
            vec2f(
                available.min(FILE_ATTACHMENT_TAG_MAX_WIDTH).max(0.0),
                constraint.max.y,
            ),
        );
        for (index, child) in self.children.iter_mut().enumerate() {
            let measured = child.layout(child_constraint, ctx, app);
            let size = vec2f(
                measured.x.max(0.0).min(available),
                measured.y.max(1.0),
            );
            if index > row_first && x + size.x > available {
                y += row_height + self.run_spacing;
                x = 0.0;
                row_height = 0.0;
                row_first = index;
            }
            self.offsets.push(vec2f(x, y));
            self.sizes.push(size);
            x += size.x + self.spacing;
            width = width.max((x - self.spacing).max(0.0));
            row_height = row_height.max(size.y);
        }
        let size = if self.children.is_empty() {
            Vector2F::zero()
        } else {
            vec2f(width, y + row_height)
        };
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        for (index, child) in self.children.iter_mut().enumerate() {
            let offset = self.offsets.get(index).copied().unwrap_or_default();
            child.paint(origin + offset, ctx, app);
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
        for child in &mut self.children {
            if child.dispatch_event(event, ctx, app) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::{EventContext, LayoutContext, PaintContext};
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;
    use crate::theme::ColorToken;

    fn painted_at(row: &mut Box<dyn Element>, app: &AppContext, cursor: Option<Vector2F>) -> Vec<RenderCommand> {
        row.layout(
            SizeConstraint::loose(vec2f(400.0, 80.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(cursor) = cursor {
            ctx.cursor_inside = true;
            ctx.cursor_position = cursor;
        }
        row.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    #[test]
    fn attachment_basename_keeps_only_the_final_component() {
        assert_eq!(attachment_basename("/tmp/workspace/notes.md"), "notes.md");
        assert_eq!(attachment_basename("C:\\work\\notes.md"), "notes.md");
        assert_eq!(attachment_basename("C:\\work\\notes.md\\"), "notes.md");
        assert_eq!(
            attachment_basename("\\\\server\\share\\docs\\report.pdf"),
            "report.pdf"
        );
        assert_eq!(attachment_basename("notes.md"), "notes.md");
        assert_eq!(attachment_basename("/tmp/with space/report.pdf"), "report.pdf");
        assert_eq!(attachment_basename(""), "");
    }

    #[test]
    fn a_short_tag_draws_basename_and_real_type_icon_without_a_path() {
        let app = AppContext::default();
        let row = FileAttachmentRow::new(
            vec![(0, "/tmp/workspace/notes.md".to_string())],
            None,
        );
        let mut element = row.finish();
        let commands = render_element(&mut element, vec2f(400.0, 80.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|text| *text == "notes.md"), "{texts:?}");
        assert!(
            texts.iter().all(|text| !text.contains('/') && !text.contains("tmp")),
            "no path is visible: {texts:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawImage { source, .. } if source == "file-type:file-markdown"
            )),
            "the real markdown icon paints before the name"
        );
    }

    /// A transcript tag is plain icon+basename text at rest (no chip fill or
    /// rounded container), paints the chip when hovered/focused, and keeps the
    /// exact same layout box in both states.
    #[test]
    fn a_transcript_tag_is_plain_at_rest_and_paints_a_chip_on_hover_or_focus() {
        for base in [crate::theme::Theme::dark(), crate::theme::Theme::light()] {
            let app = AppContext {
                theme: base,
                ..AppContext::default()
            };
            let row = FileAttachmentRow::new(
                vec![(0, "/tmp/workspace/notes.md".to_string())],
                None,
            )
            .with_plain_at_rest(true);
            assert_eq!(
                row.accessibility_labels(),
                vec!["/tmp/workspace/notes.md"],
                "{}: the tag keeps its full path as an accessibility label",
                app.theme.name
            );
            let mut row = row.finish();
            row.layout(
                SizeConstraint::loose(vec2f(400.0, 80.0)),
                &mut LayoutContext::default(),
                &app,
            );
            let box_size = row.size().expect("row measured");
            assert_eq!(box_size.y, FILE_ATTACHMENT_TAG_HEIGHT);

            let chip_fill = app.theme.color(ColorToken::Hover);
            let chip_border = app.theme.color(ColorToken::Border);
            let rest = painted_at(&mut row, &app, None);
            assert!(
                !rest.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { color, .. } if *color == chip_fill
                )),
                "{}: no chip fill at rest",
                app.theme.name
            );
            assert!(
                !rest.iter().any(|command| matches!(
                    command,
                    RenderCommand::StrokeRect { color, .. } if *color == chip_border
                )),
                "{}: no chip border at rest",
                app.theme.name
            );
            // No rounded container around the plain text.
            assert!(
                !rest.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { corner_radius, .. } if *corner_radius > 0.0
                )),
                "{}: no rounded chip container at rest",
                app.theme.name
            );

            let hovered = painted_at(&mut row, &app, Some(vec2f(30.0, 12.0)));
            assert_eq!(
                row.size(),
                Some(box_size),
                "hovering must not change the tag's layout box"
            );
            assert!(
                hovered.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect {
                        color,
                        corner_radius,
                        ..
                    } if *color == chip_fill
                        && (*corner_radius - FILE_ATTACHMENT_TAG_RADIUS).abs() < 0.01
                )),
                "{}: hover paints the rounded chip fill",
                app.theme.name
            );
            assert!(
                hovered.iter().any(|command| matches!(
                    command,
                    RenderCommand::StrokeRect { color, .. } if *color == chip_border
                )),
                "{}: hover paints the chip border",
                app.theme.name
            );
            assert!(
                app.hover_chips.borrow().is_empty(),
                "{}: hovering a file tag queues no tooltip",
                app.theme.name
            );
            assert!(
                hovered.iter().all(|command| !matches!(
                    command,
                    RenderCommand::DrawText { text, .. }
                        if text.contains('/') || text.contains("tmp")
                )),
                "{}: hover paints no path text",
                app.theme.name
            );

            // Keyboard focus paints the same chip and a Focus ring, with no
            // path tooltip either.
            let focused_tag = FileAttachmentTag::new("/tmp/workspace/notes.md")
                .with_chip_at_rest(false)
                .with_focused(true);
            assert_eq!(
                focused_tag.accessibility_label(),
                "/tmp/workspace/notes.md",
                "{}: the focused tag keeps the full-path accessibility label",
                app.theme.name
            );
            assert_eq!(
                Element::accessibility_label(&focused_tag),
                Some("/tmp/workspace/notes.md"),
                "{}: the element accessibility API carries the full path",
                app.theme.name
            );
            let mut focused_element: Box<dyn Element> = focused_tag.finish();
            let focused = painted_at(&mut focused_element, &app, None);
            assert!(
                focused.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { color, .. } if *color == chip_fill
                )),
                "{}: focus paints the chip fill",
                app.theme.name
            );
            assert!(
                focused.iter().any(|command| matches!(
                    command,
                    RenderCommand::StrokeRect { color, .. }
                        if *color == app.theme.color(ColorToken::Focus)
                )),
                "{}: focus paints the focus ring",
                app.theme.name
            );
            assert!(
                app.hover_chips.borrow().is_empty(),
                "{}: focusing a file tag queues no tooltip",
                app.theme.name
            );
            assert!(
                focused.iter().all(|command| !matches!(
                    command,
                    RenderCommand::DrawText { text, .. }
                        if text.contains('/') || text.contains("tmp")
                )),
                "{}: focus paints no path text",
                app.theme.name
            );
        }
    }

    /// Hovering a composer or transcript tag paints only its compact chip: no
    /// path tooltip is queued on the frame's chip layer and no path text is
    /// drawn anywhere. The full path remains available via accessibility only.
    #[test]
    fn hovering_a_file_tag_paints_only_the_chip_and_never_a_path_tooltip() {
        use crate::elements::HoverChipLayer;

        for base in [crate::theme::Theme::dark(), crate::theme::Theme::light()] {
            let app = AppContext {
                theme: base,
                ..AppContext::default()
            };
            for plain_at_rest in [false, true] {
                let row = FileAttachmentRow::new(
                    vec![(0, "/tmp/workspace/report.pdf".to_string())],
                    None,
                )
                .with_plain_at_rest(plain_at_rest);
                assert_eq!(
                    row.accessibility_labels(),
                    vec!["/tmp/workspace/report.pdf"],
                    "{}: full path is kept for screen readers",
                    app.theme.name
                );
                let mut element = row.finish();
                let rest = painted_at(&mut element, &app, None);
                let icon = rest
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::DrawImage { source, rect, .. }
                            if source == "file-type:file-pdf" =>
                        {
                            Some(*rect)
                        }
                        _ => None,
                    })
                    .expect("the pdf icon draws");
                let icon_center = icon.center();
                let cursor = vec2f(icon_center.x, icon_center.y);
                let hovered = painted_at(&mut element, &app, Some(cursor));
                assert!(
                    hovered.iter().any(|command| matches!(
                        command,
                        RenderCommand::FillRect {
                            rect,
                            color,
                            corner_radius,
                        } if *color == app.theme.color(ColorToken::Hover)
                            && (*corner_radius - FILE_ATTACHMENT_TAG_RADIUS).abs() < 0.01
                            && rect.contains(crate::geometry::PointF::new(cursor.x, cursor.y))
                    )),
                    "{}: hover paints the compact chip (plain_at_rest={plain_at_rest})",
                    app.theme.name
                );
                assert!(
                    app.hover_chips.borrow().is_empty(),
                    "{}: hover queues no path tooltip (plain_at_rest={plain_at_rest})",
                    app.theme.name
                );
                let mut layer_ctx = PaintContext::default();
                layer_ctx.cursor_inside = true;
                layer_ctx.cursor_position = cursor;
                HoverChipLayer::new().paint(vec2f(0.0, 0.0), &mut layer_ctx, &app);
                let layer = layer_ctx
                    .renderer
                    .take()
                    .map(|renderer| renderer.commands().to_vec())
                    .unwrap_or_default();
                let all_texts: Vec<&str> = hovered
                    .iter()
                    .chain(layer.iter())
                    .filter_map(|command| match command {
                        RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                assert!(
                    layer.is_empty(),
                    "{}: the hover chip layer draws no path popup: {layer:?}",
                    app.theme.name
                );
                assert!(
                    all_texts.iter().all(|text| *text == "report.pdf"),
                    "{}: hover shows only the basename, no path: {all_texts:?}",
                    app.theme.name
                );
            }
        }
    }

    /// Clicking a transcript tag invokes its click callback with the full path
    /// (the accessibility label, never the visible label or a hover tooltip).
    #[test]
    fn a_transcript_tag_click_opens_its_full_path() {
        let app = AppContext::default();
        let clicked = Rc::new(RefCell::new(Vec::<String>::new()));
        let log = Rc::clone(&clicked);
        let mut row = FileAttachmentRow::new(
            vec![(0, "/tmp/workspace/notes.md".to_string())],
            None,
        )
        .with_plain_at_rest(true)
        .with_on_click(move |path| log.borrow_mut().push(path))
        .finish();
        let commands = painted_at(&mut row, &app, None);
        let (origin, size) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    font_size,
                    line_height,
                    ..
                } if text == "notes.md" => Some((
                    *origin,
                    vec2f(40.0, *font_size * *line_height),
                )),
                _ => None,
            })
            .expect("tag label drawn");
        let mut ctx = EventContext::default();
        let pos = origin + vec2f(4.0, size.y * 0.5);
        assert!(row.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: pos,
                button: 0,
            },
            &mut ctx,
            &app
        ));
        assert!(row.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: pos,
                button: 0,
            },
            &mut ctx,
            &app
        ));
        assert_eq!(*clicked.borrow(), vec!["/tmp/workspace/notes.md".to_string()]);
    }

    #[test]
    fn a_long_basename_ellipsizes_inside_the_tag() {
        let app = AppContext::default();
        let long = format!("/tmp/workspace/{}.rs", "very_long_file_name_".repeat(8));
        let row = FileAttachmentRow::new(vec![(0, long)], None);
        let mut element = row.finish();
        let commands = render_element(&mut element, vec2f(220.0, 80.0), &app);
        let text = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("tag label");
        assert!(text.ends_with('…'), "ellipsized: {text:?}");
        assert!(!text.contains('/'), "still no path: {text:?}");
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawImage { source, .. } if source == "file-type:file-rust"
            )),
            "the real rust icon paints"
        );
    }

    #[test]
    fn remove_control_removes_only_its_own_attachment_index() {
        let app = AppContext::default();
        let removed: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&removed);
        let row = FileAttachmentRow::new(
            vec![
                (2, "/tmp/one.md".to_string()),
                (5, "/tmp/two.rs".to_string()),
            ],
            Some(Rc::new(RefCell::new(move |index: usize| {
                log.borrow_mut().push(index)
            }))),
        );
        let mut element = row.finish();
        let commands = render_element(&mut element, vec2f(400.0, 80.0), &app);
        let tag_rect = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect, corner_radius, ..
                } if (*corner_radius - FILE_ATTACHMENT_TAG_RADIUS).abs() < 0.01 => Some(*rect),
                _ => None,
            })
            .nth(1)
            .expect("second tag box");
        let mut ctx = EventContext::default();
        let pos = vec2f(
            tag_rect.max_x() - FILE_ATTACHMENT_TAG_PAD_X - FILE_ATTACHMENT_TAG_CLOSE_SIZE * 0.5,
            tag_rect.min_y() + tag_rect.height() * 0.5,
        );
        assert!(element.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: pos,
                button: 0,
            },
            &mut ctx,
            &app
        ));
        assert_eq!(*removed.borrow(), vec![5]);
    }
}
