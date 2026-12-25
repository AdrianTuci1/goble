//! Photo attachments across the composer and the transcript.
//!
//! One shared decode path backs every surface: the composer's thumbnail strip,
//! the photos above a user message and the enlarged preview overlay all read
//! the app-level image LRU and its worker thread ([`AppContext`]'s image cache),
//! so the first frame paints a calm placeholder and a later frame swaps in the
//! real decoded pixels without blocking the UI.
//!
//! The composer frame is a fixed 72 pt square with a top-right close button.
//! A transcript photo scales to a sensible cap while preserving its aspect
//! ratio; a grid wraps several photos onto as many runs as the lane needs.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use super::chat_message_bubble::image::{
    lookup_local_image, paint_checkerboard, paint_corner_cut, DecodedImage, ImageLookup,
    LOADING_IMAGE_TEXT,
};
use crate::elements::interactive::{handle_mouse_event, InteractiveState};
use crate::elements::{
    AppContext, Border, Container, CrossAxisAlignment, Dialog, EdgeInsets, Element, EventContext,
    Expanded, Fill, Flex, KeyHandler, LayoutContext, MainAxisSize, PaintContext, Point,
    SizeConstraint, Spacer, Stack, Text, Tooltip, TooltipPosition,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::theme::ColorToken;

/// The composer thumbnail/frame size. Fixed so the placeholder and the decoded
/// photo occupy exactly the same box: attaching or decoding never jumps.
pub const COMPOSER_PHOTO_SIZE: f32 = 72.0;
/// The composer photo frame's corner radius, matching the rounded thumbnail.
pub const COMPOSER_PHOTO_RADIUS: f32 = 10.0;
/// The visible close control over the thumbnail's top-right corner.
pub const COMPOSER_PHOTO_CLOSE_SIZE: f32 = 20.0;
/// The gap between two composer photo frames on a run, and between runs.
pub const COMPOSER_PHOTO_GAP: f32 = 8.0;

/// The widest a transcript photo may draw, unless the lane is narrower.
pub const TRANSCRIPT_PHOTO_MAX_WIDTH: f32 = 240.0;
/// The tallest a transcript photo may draw; a tall screenshot shrinks to fit.
pub const TRANSCRIPT_PHOTO_MAX_HEIGHT: f32 = 180.0;
/// The transcript photo frame's corner radius.
pub const TRANSCRIPT_PHOTO_RADIUS: f32 = 12.0;
/// The gap between transcript photos and between wrapped runs.
pub const TRANSCRIPT_PHOTO_GAP: f32 = 8.0;

/// Whether an attachment path names a photo the app's image decoder handles.
///
/// The composer and the stored-message parser share this one rule, so a file
/// shown as a photo frame in the composer is also drawn as a photo above the
/// sent message. Non-image files keep their existing file chip / attachment
/// text representation.
pub fn is_photo_attachment(path: &str) -> bool {
    if super::chat_message_bubble::image::image_extension_supported(path) {
        return true;
    }
    // HEIC/HEIF are photo attachments even though this build's native decoder
    // does not link a HEIC codec yet: they belong in the photo strip as an
    // unavailable placeholder, not in the generic file-chip row.
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "heic" | "heif"))
}

/// The file name shown in a photo tooltip / preview header. A path with no
/// final component falls back to the path itself.
pub fn photo_display_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| path.to_string())
}

/// A single photo frame: a rounded card that decodes `path` through the shared
/// LRU/worker and paints the fitted image (or a calm placeholder while the
/// decode is in flight).
///
/// The composer uses it as the fixed 72 pt thumbnail (its close control is a
/// sibling overlay); the transcript uses it as a fitted, clickable image frame.
pub struct PhotoFrame {
    path: String,
    decoded: Option<Arc<DecodedImage>>,
    failed: bool,
    /// A fixed box (the composer thumbnail). `None` sizes to the decoded aspect
    /// ratio inside [`Self::max_width`] × [`Self::max_height`].
    fixed: Option<Vector2F>,
    max_width: f32,
    max_height: f32,
    radius: f32,
    loading_label: bool,
    clickable: bool,
    on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    state: InteractiveState,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PhotoFrame {
    fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            decoded: None,
            failed: false,
            fixed: None,
            max_width: TRANSCRIPT_PHOTO_MAX_WIDTH,
            max_height: TRANSCRIPT_PHOTO_MAX_HEIGHT,
            radius: TRANSCRIPT_PHOTO_RADIUS,
            loading_label: false,
            clickable: false,
            on_click: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    /// A composer thumbnail: fixed size, rounded corners, calm icon placeholder.
    pub fn thumbnail(path: impl Into<String>) -> Self {
        Self::new(path)
            .with_fixed_size(vec2f(COMPOSER_PHOTO_SIZE, COMPOSER_PHOTO_SIZE))
            .with_radius(COMPOSER_PHOTO_RADIUS)
    }

    /// A transcript photo frame: aspect-fit inside the cap, clickable to open
    /// the larger preview and showing the shared loading text while pending.
    pub fn transcript(path: impl Into<String>) -> Self {
        Self::new(path)
            .with_loading_label(true)
            .with_clickable(true)
    }

    fn with_fixed_size(mut self, size: Vector2F) -> Self {
        self.fixed = Some(size);
        self
    }

    fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    fn with_loading_label(mut self, loading_label: bool) -> Self {
        self.loading_label = loading_label;
        self
    }

    fn with_clickable(mut self, clickable: bool) -> Self {
        self.clickable = clickable;
        self
    }

    pub fn with_max_width(mut self, width: f32) -> Self {
        self.max_width = width.max(1.0);
        self
    }

    pub fn with_max_height(mut self, height: f32) -> Self {
        self.max_height = height.max(1.0);
        self
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn lookup(&mut self, app: &AppContext) {
        if self.decoded.is_some() {
            return;
        }
        match lookup_local_image(&self.path, app) {
            ImageLookup::Ready(decoded) => {
                self.decoded = Some(decoded);
                self.failed = false;
            }
            ImageLookup::Pending => {
                self.failed = false;
            }
            ImageLookup::Failed(_) | ImageLookup::Remote => {
                self.failed = true;
            }
        }
    }

    fn fitted_size(&self, available: Vector2F) -> Vector2F {
        let max_width = available.x.max(0.0).min(self.max_width);
        let max_height = available.y.max(0.0).min(self.max_height);
        if max_width <= 0.0 || max_height <= 0.0 {
            return Vector2F::zero();
        }
        if let Some(decoded) = self.decoded.as_deref() {
            let width = decoded.width as f32;
            let height = decoded.height as f32;
            if width > 0.0 && height > 0.0 {
                let scale = (max_width / width).min(max_height / height).min(1.0);
                return vec2f((width * scale).max(1.0), (height * scale).max(1.0));
            }
        }
        // A calm placeholder at a fixed preferred ratio until the worker
        // answers; the frame's own size settles to the image's aspect when the
        // pixels land.
        let placeholder_width = TRANSCRIPT_PHOTO_MAX_WIDTH.min(max_width);
        let placeholder_height = (placeholder_width * 0.66).min(max_height);
        vec2f(placeholder_width, placeholder_height)
    }

    fn paint_placeholder(
        &self,
        renderer: &mut crate::render::Renderer,
        rect: RectF,
        size: Vector2F,
        app: &AppContext,
    ) {
        let icon = 20.0;
        let label_gap = if self.loading_label && size.y >= 54.0 {
            18.0
        } else {
            0.0
        };
        let centre_y = rect.min_y() + (rect.height() - icon - label_gap) * 0.5;
        let icon_origin = vec2f(
            rect.min_x() + (rect.width() - icon) * 0.5,
            centre_y.max(rect.min_y() + 4.0),
        );
        renderer.draw_icon(
            icon_origin,
            "image",
            icon,
            app.theme.color(ColorToken::Muted),
        );
        if self.loading_label && size.y >= 54.0 {
            let text = if self.failed {
                "Image unavailable"
            } else {
                LOADING_IMAGE_TEXT
            };
            let font = 12.0;
            let approx_width = text.chars().count() as f32 * font * 0.55;
            let x = rect.min_x() + (rect.width() - approx_width).max(0.0) * 0.5;
            renderer.draw_text(
                vec2f(x, icon_origin.y + icon + 6.0),
                text,
                font,
                app.theme.color(ColorToken::Muted),
                rect.width() - 8.0,
                1.2,
            );
        }
    }
}

impl Element for PhotoFrame {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.lookup(app);
        let available = vec2f(
            if constraint.max.x.is_finite() {
                constraint.max.x.max(0.0)
            } else {
                self.max_width
            },
            if constraint.max.y.is_finite() {
                constraint.max.y.max(0.0)
            } else {
                self.max_height
            },
        );
        let size = if let Some(fixed) = self.fixed {
            vec2f(
                fixed.x.min(available.x.max(1.0)).max(0.0),
                fixed.y.min(available.y.max(1.0)).max(0.0),
            )
        } else {
            self.fitted_size(available)
        };
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        let frame_fill = app.theme.color(ColorToken::Bg);
        let border = if self.clickable && ctx.hovered(rect) {
            app.theme.color(ColorToken::Muted)
        } else {
            app.theme.color(ColorToken::Border)
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        renderer.fill_rounded_rect(rect, frame_fill, self.radius);
        if let Some(decoded) = self.decoded.clone() {
            let image_size = if self.fixed.is_some() {
                // The thumbnail frame keeps its fixed box: the image fits inside
                // preserving its aspect ratio (letterboxed on the frame fill).
                let width = decoded.width.max(1) as f32;
                let height = decoded.height.max(1) as f32;
                let scale = (size.x / width).min(size.y / height).min(1.0);
                vec2f((width * scale).max(1.0), (height * scale).max(1.0))
            } else {
                size
            };
            let image_origin = vec2f(
                origin.x + (size.x - image_size.x) * 0.5,
                origin.y + (size.y - image_size.y) * 0.5,
            );
            let image_rect = rectf(image_origin.x, image_origin.y, image_size.x, image_size.y);
            renderer.draw_image(
                image_rect,
                decoded.source.clone(),
                decoded.width,
                decoded.height,
                decoded.frame_seq,
                Arc::clone(&decoded.data),
            );
            let inner_radius = self.radius.min(image_size.x * 0.5).min(image_size.y * 0.5);
            paint_corner_cut(renderer, image_rect, inner_radius, frame_fill);
        } else {
            self.paint_placeholder(renderer, rect, size, app);
        }
        renderer.stroke_rect(rect, border, 1.0, self.radius);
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
        if !self.clickable {
            return false;
        }
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let cb = self.on_click.clone();
        let mut on_click = move || {
            if let Some(cb) = cb.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut on_click)
    }
}

/// The visible circular close button over a composer photo frame (and the
/// enlarged preview's header). Rest, hover, pressed and keyboard-focus states
/// all use theme tokens so it reads on dark and light palettes.
pub struct PhotoCloseButton {
    on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    state: InteractiveState,
    focused: bool,
    diameter: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PhotoCloseButton {
    pub fn new<F: FnMut() + 'static>(on_click: F) -> Self {
        Self {
            on_click: Some(Rc::new(RefCell::new(on_click))),
            state: InteractiveState::default(),
            focused: false,
            diameter: COMPOSER_PHOTO_CLOSE_SIZE,
            size: None,
            origin: None,
        }
    }

    pub fn with_focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn with_diameter(mut self, diameter: f32) -> Self {
        self.diameter = diameter.max(8.0);
        self
    }
}

impl Element for PhotoCloseButton {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.diameter, self.diameter);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(vec2f(self.diameter, self.diameter));
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(rect);
        let pressed = (self.state.pressed || app.pointer_down.get()) && hovered;
        let fill = if pressed {
            app.theme.color(ColorToken::Hover)
        } else if hovered {
            app.theme.color(ColorToken::Selected)
        } else {
            app.theme.color(ColorToken::Bg)
        };
        let icon_size = (size.x * 0.5).clamp(8.0, 14.0);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(rect, fill, size.x * 0.5);
            renderer.stroke_rect(rect, app.theme.color(ColorToken::Border), 1.0, size.x * 0.5);
            if self.focused {
                renderer.stroke_rect(rect, app.theme.color(ColorToken::Focus), 2.0, size.x * 0.5);
            }
            renderer.draw_icon(
                vec2f(
                    origin.x + (size.x - icon_size) * 0.5,
                    origin.y + (size.y - icon_size) * 0.5,
                ),
                "x-close",
                icon_size,
                app.theme.color(ColorToken::Text),
            );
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
        _app: &AppContext,
    ) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let cb = self.on_click.clone();
        let mut on_click = move || {
            if let Some(cb) = cb.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut on_click)
    }
}

/// One composer photo: the fixed thumbnail with the visible X close control
/// over its top-right corner. Clicking the X invokes `on_remove(index)`.
pub fn composer_photo_tile(
    path: &str,
    index: usize,
    focused: bool,
    on_remove: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
) -> Box<dyn Element> {
    let frame = PhotoFrame::thumbnail(path.to_string()).finish();
    let callback = Rc::new(RefCell::new(move || {
        if let Some(on_remove) = on_remove.as_ref() {
            (on_remove.borrow_mut())(index);
        }
    }));
    let close = PhotoCloseButton::new({
        let callback = Rc::clone(&callback);
        move || (callback.borrow_mut())()
    })
    .with_focused(focused)
    .finish();
    let close = Tooltip::new(close, format!("Remove photo: {}", photo_display_name(path)))
        .with_position(TooltipPosition::Above)
        .finish();
    let offset = COMPOSER_PHOTO_SIZE - COMPOSER_PHOTO_CLOSE_SIZE - 2.0;
    Stack::new()
        .with_children(vec![frame])
        .with_overlay(close, vec2f(offset, 2.0))
        .finish()
}

/// The transcript's photo grid above a user message. Each photo is a fitted
/// rounded frame; multiple photos flow left to right and wrap to a new run when
/// the available width is exhausted. Clicking a frame opens the preview.
pub struct PhotoGrid {
    children: Vec<Box<dyn Element>>,
    gap: f32,
    max_width: Option<f32>,
    offsets: Vec<Vector2F>,
    sizes: Vec<Vector2F>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PhotoGrid {
    pub fn new(
        paths: Vec<String>,
        on_open: Option<Rc<RefCell<dyn FnMut(String) + 'static>>>,
    ) -> Self {
        let children = paths
            .into_iter()
            .map(|path| {
                let mut frame = PhotoFrame::transcript(path.clone());
                if let Some(on_open) = on_open.as_ref() {
                    let on_open = Rc::clone(on_open);
                    let opened_path = path.clone();
                    frame =
                        frame.with_on_click(move || (on_open.borrow_mut())(opened_path.clone()));
                } else {
                    frame = frame.with_clickable(false);
                }
                Tooltip::new(
                    frame.finish(),
                    format!("Open photo: {}", photo_display_name(&path)),
                )
                .with_position(TooltipPosition::Above)
                .finish()
            })
            .collect();
        Self {
            children,
            gap: TRANSCRIPT_PHOTO_GAP,
            max_width: None,
            offsets: Vec::new(),
            sizes: Vec::new(),
            size: None,
            origin: None,
        }
    }

    pub fn with_max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width.max(0.0));
        self
    }
}

impl Element for PhotoGrid {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let lane = if constraint.max.x.is_finite() {
            constraint.max.x.max(0.0)
        } else {
            self.max_width.unwrap_or(TRANSCRIPT_PHOTO_MAX_WIDTH * 2.0)
        };
        let available = match self.max_width {
            Some(max) => lane.min(max),
            None => lane,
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
                available.max(1.0).min(TRANSCRIPT_PHOTO_MAX_WIDTH),
                TRANSCRIPT_PHOTO_MAX_HEIGHT,
            ),
        );
        for (index, child) in self.children.iter_mut().enumerate() {
            let measured = child.layout(child_constraint, ctx, app);
            let size = vec2f(
                measured.x.max(1.0).min(available.max(1.0)),
                measured.y.max(1.0),
            );
            if index > row_first && x + size.x > available {
                y += row_height + self.gap;
                x = 0.0;
                row_height = 0.0;
                row_first = index;
            }
            self.offsets.push(vec2f(x, y));
            self.sizes.push(size);
            x += size.x + self.gap;
            width = width.max(x - self.gap);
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

/// The enlarged photo preview's canvas: decodes through the shared LRU/worker,
/// paints a calm placeholder while pending, and fits the decoded photo inside
/// the panel on a checkerboard when it carries alpha.
struct PhotoLightboxCanvas {
    path: String,
    decoded: Option<Arc<DecodedImage>>,
    failed: bool,
    message: Option<Box<dyn Element>>,
    message_size: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PhotoLightboxCanvas {
    fn new(path: String) -> Self {
        Self {
            path,
            decoded: None,
            failed: false,
            message: None,
            message_size: Vector2F::zero(),
            size: None,
            origin: None,
        }
    }

    fn lookup(&mut self, app: &AppContext) {
        if self.decoded.is_some() {
            return;
        }
        match lookup_local_image(&self.path, app) {
            ImageLookup::Ready(decoded) => {
                self.decoded = Some(decoded);
                self.failed = false;
            }
            ImageLookup::Pending => {
                self.failed = false;
            }
            ImageLookup::Failed(_) | ImageLookup::Remote => {
                self.failed = true;
            }
        }
    }

    fn ensure_message(&mut self, app: &AppContext) {
        if self.decoded.is_some() {
            self.message = None;
            return;
        }
        let label = if self.failed {
            "Image unavailable"
        } else {
            LOADING_IMAGE_TEXT
        };
        if self.message.is_none() {
            self.message = Some(
                Text::new(label)
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_size(13.0)
                    .finish(),
            );
        }
    }
}

impl Element for PhotoLightboxCanvas {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.lookup(app);
        self.ensure_message(app);
        let size = vec2f(
            if constraint.max.x.is_finite() {
                constraint.max.x.max(0.0)
            } else {
                480.0
            },
            if constraint.max.y.is_finite() {
                constraint.max.y.max(0.0)
            } else {
                360.0
            },
        );
        if let Some(message) = self.message.as_mut() {
            self.message_size = message.layout(SizeConstraint::loose(size), ctx, app);
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let background = app.theme.color(ColorToken::Bg);
        let viewport = rectf(origin.x, origin.y, size.x, size.y);
        renderer.fill_rounded_rect(viewport, background, 10.0);
        renderer.stroke_rect(viewport, app.theme.color(ColorToken::Border), 1.0, 10.0);
        if let Some(decoded) = self.decoded.clone() {
            let inset = 8.0;
            let avail = vec2f(
                (size.x - inset * 2.0).max(1.0),
                (size.y - inset * 2.0).max(1.0),
            );
            let width = decoded.width.max(1) as f32;
            let height = decoded.height.max(1) as f32;
            let scale = (avail.x / width).min(avail.y / height).max(0.0001);
            let image_size = vec2f((width * scale).max(1.0), (height * scale).max(1.0));
            let image_origin = vec2f(
                origin.x + (size.x - image_size.x) * 0.5,
                origin.y + (size.y - image_size.y) * 0.5,
            );
            let image_rect = rectf(image_origin.x, image_origin.y, image_size.x, image_size.y);
            let dark = app.theme.color(ColorToken::Bg).relative_luminance() < 0.5;
            let (checker_light, checker_dark) = if dark {
                (
                    crate::color::ColorU::new(58, 58, 62, 255),
                    crate::color::ColorU::new(43, 43, 47, 255),
                )
            } else {
                (
                    crate::color::ColorU::new(246, 246, 247, 255),
                    crate::color::ColorU::new(224, 224, 227, 255),
                )
            };
            if decoded.has_alpha {
                paint_checkerboard(renderer, image_rect, checker_light, checker_dark);
            }
            renderer.draw_image(
                image_rect,
                decoded.source.clone(),
                decoded.width,
                decoded.height,
                decoded.frame_seq,
                Arc::clone(&decoded.data),
            );
            paint_corner_cut(renderer, image_rect, 8.0, background);
            renderer.stroke_rect(image_rect, app.theme.color(ColorToken::Border), 1.0, 8.0);
            return;
        }
        if self.message.is_some() {
            let message_origin = vec2f(
                origin.x + (size.x - self.message_size.x) * 0.5,
                origin.y + (size.y - self.message_size.y) * 0.5,
            );
            if let Some(message) = self.message.as_mut() {
                message.paint(message_origin, ctx, app);
            }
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
        _event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        false
    }
}

/// Build the modal photo preview overlay: dimmed backdrop, centred panel with
/// the photo's filename, a visible top-right X close control (with tooltip),
/// enlarged async-decoded photo, Escape/backdrop dismissal and Enter/Space
/// activation of the focused close control.
pub fn photo_lightbox(
    path: &str,
    app: &AppContext,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> Box<dyn Element> {
    let close_for_button = Rc::clone(&on_close);
    let close_button = PhotoCloseButton::new(move || (close_for_button.borrow_mut())())
        .with_diameter(28.0)
        .finish();
    let close_button = Tooltip::new(close_button, "Close photo preview")
        .with_position(TooltipPosition::Below)
        .finish();
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(12.0)
        .with_child(
            Text::new(photo_display_name(path))
                .with_theme_color(ColorToken::Text, app)
                .with_font_size(13.0)
                .with_max_lines(1)
                .finish(),
        )
        .with_child(Spacer::new().finish())
        .with_child(close_button)
        .finish();
    let body = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_main_axis_size(MainAxisSize::Max)
        .with_spacing(10.0)
        .with_child(header)
        .with_child(Expanded::new(PhotoLightboxCanvas::new(path.to_string()).finish()).finish())
        .finish();
    let panel = Container::new(body)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(14.0)
        .with_padding(EdgeInsets::new(14.0, 12.0, 14.0, 12.0))
        .finish();
    let keys_close = Rc::clone(&on_close);
    let keys = KeyHandler::new(panel, move |key, modifiers| {
        let plain = !modifiers.command && !modifiers.ctrl && !modifiers.alt && !modifiers.shift;
        if plain && matches!(key, "Enter" | " " | "Space") {
            (keys_close.borrow_mut())();
            return true;
        }
        false
    })
    .finish();
    Dialog::new(keys)
        .with_open(true)
        .with_width(860.0)
        .with_height_fraction(0.86)
        .with_max_height(700.0)
        .with_close_on_escape(true)
        .with_on_close(move || (on_close.borrow_mut())())
        .finish()
}
