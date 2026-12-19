//! The right side panel's tab strip and the swipe wrapper around its content.
//!
//! The strip is built from [`UiSnapshot::side_tabs`], so every chip is a real
//! control over app state: a click selects, the hover "x" closes, and the "+"
//! menu adds one of the pane surfaces. The content wrapper turns a horizontal
//! scroll gesture into a tab step while leaving vertical travel to whatever it
//! wraps.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    AppContext, CrossAxisAlignment, Element, EventContext, Flex, Icon, LayoutContext, MainAxisSize,
    PaintContext, Point, SizeConstraint, Text,
};
use goble_ui::event::{DispatchedEvent, BUTTON_PRIMARY};
use goble_ui::geometry::{rectf, vec2f, PointF, RectF, Size2F, Vector2F};
use goble_ui::platform::text_atlas::{advance_width, FontWeight};
use goble_ui::platform::BrowserFavicon;
use goble_ui::theme::{ColorToken, FontFamily};

use crate::state::{SideTabAction, SideTabKind};
use crate::ui::browser::{browser_tab_label, FaviconIcon};
use crate::ui::{UiActions, UiSnapshot};

/// A chip's glyph and label sizes. The strip is chrome-scale: it sits in the
/// 43 pt side section, not in the panel body.
pub const TAB_ICON_SIZE: f32 = 14.0;
pub const TAB_FONT_SIZE: f32 = 12.5;
pub const TAB_PADDING_X: f32 = 8.0;
pub const TAB_PADDING_Y: f32 = 5.0;
/// 1317: every chip (rest, selected, hover, agent) is the same height, and the
/// `+` control matches it, so the whole strip reads as one row on the topbar's
/// centreline. The chip's own content is centred inside this box.
pub const TAB_CHIP_HEIGHT: f32 = 28.0;
pub const TAB_GAP: f32 = 6.0;
/// 1679: the widest a chip can grow, whatever its label. A long page title or
/// file name is ellipsized inside this cap instead of widening the chip and
/// crowding the `+` and the window controls off the strip. The cap is a chip
/// property, not a viewport property: a tab keeps the same width as the panel
/// narrows and the strip scrolls, so the close x stays on the chip and the
/// other chips do not move under the pointer.
pub const TAB_MAX_WIDTH: f32 = 200.0;
/// The gap the strip leaves between two chips.
pub const TAB_STRIP_SPACING: f32 = 4.0;
/// The close control's circular hover surface. The "x" overlays the trailing
/// label: it is painted only on hover and reserves no width, so the chip is
/// exactly as wide with or without a close control. The hit test is clipped at
/// the chip's midpoint, so a click on the chip centre always selects.
pub const TAB_CLOSE_SIZE: f32 = 14.0;
/// The outer diameter of the radial dissolve centred directly under the close
/// X. The solid core matches the close circle (`TAB_CLOSE_SIZE`), so the fade
/// starts exactly at the button edge and eases to transparent over the trailing
/// label, dissolving it into the chip's own fill instead of hard-clipping it at
/// the X. The paint stays clipped to the label box inside the pill, so the
/// circle never spills past the pill or leaves a seam on a selected chip.
pub const TAB_CLOSE_RADIAL: f32 = 44.0;

/// Cut `text` to one line that fits `max_width` in the face the chip draws
/// (Medium), ending in an ellipsis when anything had to go. Measuring with the
/// Regular face used to let the Medium run wrap or spill past the trailing
/// edge of the chip; the clip in `paint` is the hard backstop.
fn truncate_chip_label(text: &str, max_width: f32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if !max_width.is_finite() {
        return text.to_string();
    }
    let width = |run: &str| {
        advance_width(
            run,
            TAB_FONT_SIZE,
            FontWeight::Medium,
            FontFamily::System,
            false,
        )
    };
    if width(text) <= max_width {
        return text.to_string();
    }
    let mut kept = String::new();
    for ch in text.chars() {
        let mut candidate = kept.clone();
        candidate.push(ch);
        candidate.push('…');
        if width(&candidate) > max_width {
            break;
        }
        kept.push(ch);
    }
    kept.push('…');
    kept
}

/// The natural width of a chip whose label measures `label_width`. The close
/// control sits inside the trailing padding, so it never adds width. A label
/// longer than the chip cap is measured as if it were already ellipsized to it:
/// the element and the chrome strip both use this function, so their geometry
/// cannot drift apart.
pub(crate) fn chip_natural_width(label_width: f32) -> f32 {
    (TAB_PADDING_X * 2.0 + TAB_ICON_SIZE + TAB_GAP + label_width).min(TAB_MAX_WIDTH)
}

/// The distance from a chip's trailing edge to the close surface's leading
/// edge. The close surface is inset by the chip's own trailing padding.
pub(crate) fn close_inset_from_right() -> f32 {
    TAB_PADDING_X + TAB_CLOSE_SIZE
}
/// How far a horizontal gesture must travel before it steps a tab. One wheel
/// notch is 40 logical points (`PIXELS_PER_WHEEL_LINE`), so a single
/// horizontal notch counts as a completed swipe; a trackpad's precise deltas
/// accumulate to the same distance.
const SWIPE_THRESHOLD: f32 = 40.0;

/// The side panel's tab strip: one chip per tab, the selected one filled, in
/// strip order. The strip is a flex row so the chips keep their natural width
/// while the panel's section gives the row the remaining space.
pub fn build_tab_strip(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(TAB_STRIP_SPACING);
    for (index, kind) in state.side_tabs.iter().enumerate() {
        // Overview is the panel's home surface, not a strip chip: the strip is
        // empty while it is the only surface, and every real tab (Terminal,
        // Side Question, Files, ...) is the one that gets a chip.
        if matches!(*kind, SideTabKind::Overview | SideTabKind::NewTab) {
            continue;
        }
        let on_select = actions.on_side_tab.clone();
        let on_close = actions.on_side_tab.clone();
        let selected = index == state.active_side_tab;
        // 1016: the Browser chip names the live page, not the substrate.
        let (label, favicon) = if *kind == SideTabKind::Browser {
            (
                Some(browser_tab_label(state)),
                state.browser_favicon.clone(),
            )
        } else if *kind == SideTabKind::SubAgent {
            // The chip names the child it shows: the live description, or the
            // child id when no record is held. The robot glyph is the kind's.
            (
                state.side_sub_agent_view.as_ref().map(|view| {
                    view.row
                        .as_ref()
                        .map(|row| {
                            if row.description.trim().is_empty() {
                                row.subagent_type.clone()
                            } else {
                                row.description.clone()
                            }
                        })
                        .unwrap_or_else(|| view.child_id.clone())
                }),
                None,
            )
        } else if *kind == SideTabKind::FileTab {
            (
                state
                    .side_file_tab
                    .as_deref()
                    .map(|path| path.rsplit('/').next().unwrap_or(path).to_string()),
                None,
            )
        } else if let Some(id) = kind.preview_id() {
            (
                state
                    .preview_tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .map(|tab| tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string()),
                None,
            )
        } else {
            (None, None)
        };
        // Every chip, the Terminal tab included, carries the same hover close
        // control. Closing the Terminal chip terminates the terminal it shows:
        // while another terminal is still live the tab stays and reattaches to
        // it, and closing the last terminal removes the tab and selects its
        // neighbour.
        let closeable = true;
        let chip = SideTabChip::new(
            app,
            *kind,
            label,
            favicon,
            selected,
            closeable,
            move || (on_select.borrow_mut())(SideTabAction::Select(index)),
            move || (on_close.borrow_mut())(SideTabAction::Close(index)),
        )
        .finish();
        // 1359: the File tab itself is one of the open file's surfaces, so a
        // secondary press on its chip offers the same path actions as the
        // topbar and the tree.
        let context_path = if *kind == SideTabKind::FileTab {
            state.side_file_tab.clone()
        } else if let Some(id) = kind.preview_id() {
            state
                .preview_tabs
                .iter()
                .find(|tab| tab.id == id)
                .map(|tab| tab.path.clone())
        } else {
            None
        };
        // 1359: every file-like chip (the FileTab and the native photo/video
        // previews) offers the same path actions on a secondary press.
        let chip = match context_path {
            Some(path) => {
                let on_menu = actions.on_file_menu.clone();
                crate::ui::file_menu::context_click(
                    chip,
                    Rc::new(RefCell::new(move |at| {
                        (on_menu.borrow_mut())(path.clone(), path.clone(), at);
                    })),
                )
            }
            None => chip,
        };
        row = row.with_child(chip);
    }
    row.finish()
}

/// Preview-only constructor for the real side-panel chip, so the committed
/// component catalog draws the product chip instead of a mock.
#[doc(hidden)]
pub fn build_side_tab_chip_preview(
    app: &AppContext,
    kind: SideTabKind,
    label: Option<&str>,
    selected: bool,
    closeable: bool,
) -> Box<dyn Element> {
    SideTabChip::new(
        app,
        kind,
        label.map(str::to_string),
        None,
        selected,
        closeable,
        || {},
        || {},
    )
    .finish()
}

/// Wrap side-panel content so a horizontal scroll gesture steps the tab strip.
/// Vertical travel is delegated to the wrapped surface unchanged, which is what
/// keeps the Overview's own list scrolling inside the panel.
pub fn swipe_content(
    child: Box<dyn Element>,
    on_side_tab: Rc<RefCell<dyn FnMut(SideTabAction)>>,
    accum: Rc<RefCell<f32>>,
) -> Box<dyn Element> {
    SwipeContent {
        child,
        on_step: Rc::new(RefCell::new(move |step: i32| {
            (on_side_tab.borrow_mut())(SideTabAction::Cycle(step))
        })),
        accum,
        pointer_inside: false,
        size: None,
        origin: None,
    }
    .finish()
}

/// One tab chip. The close "x" is painted only while the pointer is over the
/// chip. It overlays the trailing end of the label inside a circular hover
/// surface and reserves no width, so the chip is the same size at rest and on
/// hover. The whole chip selects; only the trailing close surface closes.
struct SideTabChip {
    icon: Box<dyn Element>,
    label: Box<dyn Element>,
    /// The untruncated label. `Text` only hard-clips, so `layout` replaces it
    /// with an ellipsized run when the strip gives the chip less than its
    /// natural width (1018).
    label_text: String,
    /// The ellipsized run currently in the `label` element, so a width change
    /// in either direction (narrow -> wide) refreshes the drawn text.
    label_shown: String,
    label_token: ColorToken,
    close: Box<dyn Element>,
    closeable: bool,
    selected: bool,
    on_select: Rc<RefCell<dyn FnMut()>>,
    on_close: Rc<RefCell<dyn FnMut()>>,
    pressed: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
    icon_size: Vector2F,
    label_size: Vector2F,
    close_size: Vector2F,
}

impl SideTabChip {
    fn new(
        app: &AppContext,
        kind: SideTabKind,
        label: Option<String>,
        favicon: Option<BrowserFavicon>,
        selected: bool,
        closeable: bool,
        on_select: impl FnMut() + 'static,
        on_close: impl FnMut() + 'static,
    ) -> Self {
        let token = if selected {
            ColorToken::Text
        } else {
            ColorToken::Muted
        };
        let label_text = label.unwrap_or_else(|| kind.title().to_string());
        let icon: Box<dyn Element> = if kind == SideTabKind::Browser {
            FaviconIcon::new(app, favicon, TAB_ICON_SIZE, token).finish()
        } else if kind == SideTabKind::FileTab {
            // 1287: a file tab wears the file's own type glyph, the same
            // multi-colour asset the Files tree draws for that name, instead
            // of the generic tab icon.
            crate::ui::reviewer::FileTypeIcon::new(
                crate::ui::reviewer::file_type_icon(&label_text),
                TAB_ICON_SIZE,
            )
            .finish()
        } else if kind.is_preview() {
            // A preview wears its typed glyph (photo / film), not the generic
            // file document: the chip says at a glance what the tab is.
            Icon::new(kind.icon())
                .with_size(TAB_ICON_SIZE)
                .with_theme_color(token, app)
                .finish()
        } else {
            Icon::new(kind.icon())
                .with_size(TAB_ICON_SIZE)
                .with_theme_color(token, app)
                .finish()
        };
        let label = Text::new(label_text.clone())
            .with_font_size(TAB_FONT_SIZE)
            .with_weight(FontWeight::Medium)
            .with_theme_color(token, app)
            .with_max_lines(1)
            .finish();
        let close = Icon::new("x")
            .with_size(TAB_CLOSE_SIZE - 2.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish();
        let label_shown = label_text.clone();
        Self {
            icon,
            label,
            label_text,
            label_shown,
            label_token: token,
            close,
            closeable,
            selected,
            on_select: Rc::new(RefCell::new(on_select)),
            on_close: Rc::new(RefCell::new(on_close)),
            pressed: false,
            size: None,
            origin: None,
            icon_size: Vector2F::zero(),
            label_size: Vector2F::zero(),
            close_size: Vector2F::zero(),
        }
    }

    /// The close surface for this chip, in window coordinates. It sits at the
    /// chip's inner trailing edge, over the end of the label.
    fn close_bounds(&self) -> Option<RectF> {
        if !self.closeable {
            return None;
        }
        let origin = self.origin.map(|p| vec2f(p.x(), p.y()))?;
        let size = self.size?;
        Some(rectf(
            origin.x + size.x - close_inset_from_right(),
            origin.y + (size.y - TAB_CLOSE_SIZE) / 2.0,
            TAB_CLOSE_SIZE,
            TAB_CLOSE_SIZE,
        ))
    }

    /// The clickable part of the close surface. A short label puts the circle
    /// close to the chip's middle, so the left edge is clipped at the midpoint:
    /// the centre of every chip always selects instead of closing. The normal
    /// case leaves the whole circle clickable.
    fn close_hit_bounds(&self) -> Option<RectF> {
        let close = self.close_bounds()?;
        let origin = self.origin.map(|p| vec2f(p.x(), p.y()))?;
        let size = self.size?;
        let min_x = close.min_x().max(origin.x + size.x / 2.0 + 0.5);
        if min_x >= close.max_x() {
            return None;
        }
        Some(rectf(
            min_x,
            close.min_y(),
            close.max_x() - min_x,
            close.height(),
        ))
    }
}

impl Element for SideTabChip {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // The close "x" overlays the trailing label; it reserves no width.
        // The trailing padding is part of both the closeable and plain chip,
        // so their only difference is whether a close surface is painted.
        let trailing = TAB_PADDING_X;
        let leading = TAB_PADDING_X + TAB_ICON_SIZE + TAB_GAP;
        // 1679: a chip is capped at `TAB_MAX_WIDTH`, so even a very long page
        // title or file name leaves the close x inside the chip and the strip's
        // neighbours at a stable width. The constraint can make it narrower
        // still when a caller lays the chip out in a tight box, but the strip
        // itself measures chips at their capped natural width.
        let chip_cap = TAB_MAX_WIDTH.min(constraint.max.x.max(0.0));
        let max_label_width = (chip_cap - leading - trailing).max(0.0);
        self.icon_size = self.icon.layout(
            SizeConstraint::tight(vec2f(TAB_ICON_SIZE, TAB_ICON_SIZE)),
            ctx,
            app,
        );
        // 1018/1679: a long page title ends in an ellipsis rather than a hard
        // clip or a wrapped second line.
        let shown = truncate_chip_label(&self.label_text, max_label_width);
        if shown != self.label_shown {
            self.label = Text::new(shown.clone())
                .with_font_size(TAB_FONT_SIZE)
                .with_weight(FontWeight::Medium)
                .with_theme_color(self.label_token, app)
                .with_max_lines(1)
                .finish();
            self.label_shown = shown;
        }
        self.label_size = self.label.layout(
            SizeConstraint::new(
                Vector2F::zero(),
                vec2f(max_label_width, constraint.max.y.max(0.0)),
            ),
            ctx,
            app,
        );
        self.close_size = if self.closeable {
            self.close.layout(
                SizeConstraint::tight(vec2f(TAB_CLOSE_SIZE, TAB_CLOSE_SIZE)),
                ctx,
                app,
            )
        } else {
            Vector2F::zero()
        };
        let width = chip_natural_width(self.label_size.x).min(chip_cap);
        // 1317: one fixed pill height. A label's fractional line box used to
        // make a chip 25 pt tall while the selected/hover fill, the agent chip
        // and the 28 pt `+` sat on different boxes; the fixed height centres
        // every one of them on the same line.
        let content = self.label_size.y.max(TAB_ICON_SIZE).max(if self.closeable {
            TAB_CLOSE_SIZE
        } else {
            0.0
        });
        let height = TAB_CHIP_HEIGHT.max(content + TAB_PADDING_Y * 2.0);
        let size = vec2f(width.max(constraint.min.x.min(constraint.max.x)), height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let bounds = RectF::new(PointF::new(origin.x, origin.y), Size2F::new(size.x, size.y));
        let hovered = ctx.hovered(bounds);
        let background = if self.selected {
            Some(ColorToken::Selected)
        } else if hovered {
            Some(ColorToken::Hover)
        } else {
            None
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            if let Some(token) = background {
                // 746: pill chip.
                renderer.fill_rounded_rect(bounds, app.theme.color(token), size.y / 2.0);
            }
        }
        let middle = origin.y + size.y / 2.0;
        self.icon.paint(
            vec2f(origin.x + TAB_PADDING_X, middle - self.icon_size.y / 2.0),
            ctx,
            app,
        );
        let leading = TAB_PADDING_X + TAB_ICON_SIZE + TAB_GAP;
        let label_origin = vec2f(origin.x + leading, middle - self.label_size.y / 2.0);
        // Clip the label strictly to its one-line box inside the chip. Even a
        // run the text layout wraps (an unbreakable word or a face slightly
        // wider than measured) can never paint past the chip, over a
        // neighbouring chip, or outside its pill.
        let label_clip = rectf(
            label_origin.x,
            label_origin.y,
            (size.x - leading - TAB_PADDING_X).max(0.0),
            self.label_size.y.max(0.0),
        );
        let label_visible = ctx
            .renderer
            .as_ref()
            .is_none_or(|renderer| renderer.visible(label_clip));
        if label_visible {
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.clip_rect(label_clip);
            }
            self.label.paint(label_origin, ctx, app);
            if hovered {
                if let Some(close) = self.close_bounds() {
                    if let Some(renderer) = ctx.renderer.as_mut() {
                        // 747/2395/2400: the close surface overlays the trailing
                        // label. A radial dissolve centred directly under the X
                        // masks the label into the chip's own fill: solid
                        // through the close circle, then easing to transparent
                        // over the trailing label (TAB_CLOSE_RADIAL diameter).
                        // The patch is drawn inside the label clip, which sits
                        // well inside the pill, so it dissolves the glyphs
                        // without touching the pill edge, the leading icon or a
                        // neighbouring chip, and it cannot leave a seam on a
                        // selected pill. Unlike the old linear band it has no
                        // leading edge to streak across a short or long chip.
                        let chip_fill = app.theme.color(background.unwrap_or(ColorToken::Surface));
                        let radial_diameter = TAB_CLOSE_RADIAL.max(close.height());
                        let radial = rectf(
                            close.min_x() + (close.width() - radial_diameter) / 2.0,
                            close.min_y() + (close.height() - radial_diameter) / 2.0,
                            radial_diameter,
                            radial_diameter,
                        );
                        renderer.fill_rect_radial(radial, chip_fill, 0.0, TAB_CLOSE_SIZE / 2.0);
                    }
                }
            }
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.pop_clip();
            }
        }
        // The "x" is a hover reveal, not permanent chrome: the selected fill
        // alone says which tab is in front, and the close control appears when
        // the pointer is on the chip it would close.
        if hovered {
            if let Some(close) = self.close_bounds() {
                if let Some(renderer) = ctx.renderer.as_mut() {
                    // The circle is an ink overlay on the chip's own fill, not
                    // `SurfaceRaised`: that token equals `Hover` in the light
                    // theme and is invisible on an unselected hovered chip.
                    let chip_fill = app.theme.color(background.unwrap_or(ColorToken::Surface));
                    let circle = chip_fill.mix(&app.theme.color(ColorToken::Text), 0.16);
                    renderer.fill_rounded_rect(close, circle, close.height() / 2.0);
                }
                self.close.paint(
                    vec2f(close.min_x(), middle - self.close_size.y / 2.0),
                    ctx,
                    app,
                );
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
        event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        match event {
            DispatchedEvent::MouseDown { position, button } if *button == BUTTON_PRIMARY => {
                if contains(bounds, *position) {
                    self.pressed = true;
                    return true;
                }
                false
            }
            DispatchedEvent::MouseUp { position, button } if *button == BUTTON_PRIMARY => {
                // The tree is rebuilt every frame, so an element-local
                // `pressed` flag does not survive between the press and the
                // release: a hover/repaint in between would swallow the click.
                // A release inside the chip is the click.
                if !contains(bounds, *position) {
                    return false;
                }
                let close = self
                    .close_hit_bounds()
                    .is_some_and(|close| contains(close, *position));
                if close {
                    (self.on_close.borrow_mut())();
                } else {
                    (self.on_select.borrow_mut())();
                }
                true
            }
            _ => false,
        }
    }
}

/// A transparent pass-through around side-panel content. It reads the pointer
/// at paint time (the tree is rebuilt every frame) and turns a horizontal
/// scroll into one tab step per completed [`SWIPE_THRESHOLD`] of travel.
struct SwipeContent {
    child: Box<dyn Element>,
    on_step: Rc<RefCell<dyn FnMut(i32)>>,
    accum: Rc<RefCell<f32>>,
    pointer_inside: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for SwipeContent {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        self.pointer_inside = ctx.hovered(bounds);
        self.child.paint(origin, ctx, app);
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
        if let DispatchedEvent::Scroll { delta, .. } = event {
            if self.pointer_inside {
                // A vertical gesture is the wrapped surface's own: the event
                // goes through unchanged so the Overview list, a transcript or
                // a terminal keeps its scroll. Only a horizontal-dominant
                // gesture is the tab strip's.
                if delta.x.abs() > delta.y.abs() && delta.x != 0.0 {
                    let mut accum = self.accum.borrow_mut();
                    // Reversing direction starts a new gesture instead of
                    // cancelling travel the user already made.
                    if *accum != 0.0 && accum.signum() != delta.x.signum() {
                        *accum = 0.0;
                    }
                    *accum += delta.x;
                    if accum.abs() >= SWIPE_THRESHOLD {
                        // Positive scroll pulls content right, which walks the
                        // strip back to the previous tab; negative travel is a
                        // left swipe to the next one.
                        let step = if *accum > 0.0 { -1 } else { 1 };
                        *accum = 0.0;
                        drop(accum);
                        (self.on_step.borrow_mut())(step);
                        return true;
                    }
                    return true;
                }
                // Vertical travel leaves no half-swipe behind.
                *self.accum.borrow_mut() = 0.0;
            }
        }
        self.child.dispatch_event(event, ctx, app)
    }
}

/// The icon a work item draws in the Task output tab.
fn work_icon(kind: crate::state::PaneWorkKind) -> &'static str {
    match kind {
        crate::state::PaneWorkKind::Task => "terminal-input",
        crate::state::PaneWorkKind::SubAgent => "message-plus-square",
    }
}

/// The Task output tab's list: one row per live work item of the active pane,
/// with the item's own description and its kind. The rows are the pane's real
/// work, not a static sample; an idle pane says so.
pub fn build_task_output(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let items = state
        .pane_live_work
        .get(&state.active_pane_id)
        .cloned()
        .unwrap_or_default();
    let mut rows = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0);
    if items.is_empty() {
        rows = rows.with_child(
            Text::new("No work in this pane")
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    } else {
        for item in items {
            let text = if item.description.trim().is_empty() {
                item.kind.label().to_string()
            } else {
                item.description
            };
            rows = rows.with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(8.0)
                    .with_child(
                        Icon::new(work_icon(item.kind))
                            .with_size(13.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_child(
                        Text::new(text)
                            .with_font_size(12.0)
                            .with_theme_color(ColorToken::Text, app)
                            .with_max_lines(1)
                            .finish(),
                    )
                    .finish(),
            );
        }
    }
    rows.finish()
}

/// The Files tab's honest empty state. It is shown when the active pane has no
/// file open, instead of a view of a file that is not there.
pub fn no_file_message(app: &AppContext) -> Box<dyn Element> {
    Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(4.0)
        .with_child(
            Text::new("Open a file from Explorer")
                .with_font_size(12.5)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(
            Text::new("The active pane is not showing a file.")
                .with_font_size(11.5)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    use goble_ui::elements::{EventContext, LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::render::{RenderCommand, Renderer};

    use crate::state::{SideTabAction, UiState};

    fn state_with(tabs: &[SideTabKind], active: usize) -> UiState {
        let mut state = UiState::mock();
        state.side_tabs = tabs.to_vec();
        state.active_side_tab = active;
        state
    }

    /// 294: a fresh panel opens on the Start surface and reopens on the tab
    /// that was up when it was collapsed.
    #[test]
    fn the_side_panel_starts_on_start_and_reopens_on_its_last_tab() {
        let mut state = UiState::mock();
        assert!(state.side_tabs.is_empty());
        assert_eq!(state.active_side_tab, 0);
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Overview);

        state.add_side_tab(SideTabKind::Terminal);
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Terminal);
        state.open_side_panel();
        assert_eq!(
            state.active_side_tab_kind(),
            SideTabKind::Terminal,
            "opening the panel keeps the tab that was showing"
        );
    }

    /// The plus menu adds one tab per kind and shows the existing one instead of
    /// stacking a duplicate.
    #[test]
    fn adding_a_tab_selects_it_once() {
        let mut state = UiState::mock();
        state.add_side_tab(SideTabKind::Agent);
        assert_eq!(state.side_tabs, vec![SideTabKind::Agent]);
        assert_eq!(state.active_side_tab, 0);
        state.add_side_tab(SideTabKind::Files);
        state.add_side_tab(SideTabKind::Agent);
        assert_eq!(
            state.side_tabs,
            vec![SideTabKind::Agent, SideTabKind::Files],
            "Agent is not added twice"
        );
        assert_eq!(state.active_side_tab, 0, "the existing Agent tab is shown");
    }

    /// Closing the active tab selects its next neighbour, or the previous one
    /// when it was the last; closing the only tab returns to Start.
    #[test]
    fn closing_tabs_selects_a_neighbour_and_returns_to_start() {
        let mut state = state_with(
            &[
                SideTabKind::Overview,
                SideTabKind::Agent,
                SideTabKind::Files,
                SideTabKind::Terminal,
            ],
            2,
        );
        state.close_side_tab(2);
        assert_eq!(state.active_side_tab, 2, "the next tab takes the slot");
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Terminal);

        state.close_side_tab(2);
        assert_eq!(
            state.active_side_tab_kind(),
            SideTabKind::Agent,
            "closing the last tab selects the previous neighbour"
        );

        let mut only = state_with(&[SideTabKind::Agent], 0);
        only.close_side_tab(0);
        assert!(only.side_tabs.is_empty());
        assert_eq!(only.active_side_tab, 0);
        assert_eq!(only.active_side_tab_kind(), SideTabKind::Overview);
    }

    /// A horizontal swipe steps the strip and wraps at both ends.
    #[test]
    fn cycling_tabs_wraps() {
        let mut state = state_with(
            &[
                SideTabKind::Overview,
                SideTabKind::Agent,
                SideTabKind::Terminal,
            ],
            0,
        );
        state.cycle_side_tab(1);
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Agent);
        state.cycle_side_tab(-1);
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Overview);
        state.cycle_side_tab(-1);
        assert_eq!(
            state.active_side_tab_kind(),
            SideTabKind::Terminal,
            "the step wraps backwards"
        );
        state.cycle_side_tab(1);
        assert_eq!(state.active_side_tab_kind(), SideTabKind::Overview);
    }

    fn laid_out_chip_of(
        app: &AppContext,
        kind: SideTabKind,
        label: Option<&str>,
        selected: bool,
        closeable: bool,
        select: Rc<Cell<usize>>,
        close: Rc<Cell<usize>>,
    ) -> SideTabChip {
        let mut chip = SideTabChip::new(
            app,
            kind,
            label.map(ToString::to_string),
            None,
            selected,
            closeable,
            move || select.set(select.get() + 1),
            move || close.set(close.get() + 1),
        );
        let size = chip.layout(
            SizeConstraint::loose(vec2f(300.0, 40.0)),
            &mut LayoutContext::default(),
            app,
        );
        assert!(
            size.x > TAB_CLOSE_SIZE && size.y > 0.0,
            "chip laid out: {size:?}"
        );
        chip
    }

    fn laid_out_chip(
        app: &AppContext,
        selected: bool,
        select: Rc<Cell<usize>>,
        close: Rc<Cell<usize>>,
    ) -> SideTabChip {
        laid_out_chip_of(app, SideTabKind::Agent, None, selected, true, select, close)
    }

    fn paint_chip(
        chip: &mut SideTabChip,
        app: &AppContext,
        cursor: Option<Vector2F>,
    ) -> Vec<RenderCommand> {
        let mut ctx = PaintContext::new(Renderer::new());
        if let Some(position) = cursor {
            ctx.cursor_inside = true;
            ctx.cursor_position = position;
        } else {
            ctx.cursor_inside = false;
        }
        chip.paint(vec2f(0.0, 0.0), &mut ctx, app);
        ctx.renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    fn chip_pill(commands: &[RenderCommand], size: Vector2F) -> Option<(RectF, f32)> {
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (rect.width() - size.x).abs() < 0.01 && (rect.height() - size.y).abs() < 0.01 => {
                Some((*rect, *corner_radius))
            }
            _ => None,
        })
    }

    /// 1317: every tab chip is the same 28 pt pill, so a selected, plain,
    /// hovered or agent chip cannot sit on a different line than its neighbours
    /// (the `+` control is built at the same height).
    #[test]
    fn every_tab_chip_is_the_same_height() {
        let app = AppContext::default();
        for kind in [
            SideTabKind::Agent,
            SideTabKind::Files,
            SideTabKind::Terminal,
            SideTabKind::TaskOutput,
            SideTabKind::Review,
            SideTabKind::Browser,
            SideTabKind::FileTab,
        ] {
            for selected in [false, true] {
                let chip = laid_out_chip_of(
                    &app,
                    kind,
                    None,
                    selected,
                    true,
                    Rc::new(Cell::new(0)),
                    Rc::new(Cell::new(0)),
                );
                let size = chip.size.expect("the laid-out chip");
                assert!(
                    (size.y - TAB_CHIP_HEIGHT).abs() < 0.01,
                    "{kind:?} selected={selected} is {} pt, expected {TAB_CHIP_HEIGHT}",
                    size.y
                );
            }
        }
    }

    /// Clicking a chip selects it; the trailing close square closes it instead.
    #[test]
    fn a_chip_clicks_and_its_hover_x_closes() {
        let app = AppContext::default();
        let select = Rc::new(Cell::new(0));
        let close = Rc::new(Cell::new(0));
        let mut chip = laid_out_chip(&app, true, select.clone(), close.clone());
        let size = chip.size.unwrap();
        let mut paint = PaintContext::new(Renderer::new());
        paint.cursor_inside = false;
        chip.paint(vec2f(0.0, 0.0), &mut paint, &app);
        let mut ctx = EventContext::default();

        let in_the_label = vec2f(12.0, size.y / 2.0);
        chip.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: in_the_label,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        chip.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: in_the_label,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        assert_eq!(select.get(), 1, "the label selects the tab");
        assert_eq!(close.get(), 0);

        let on_the_x = vec2f(size.x - TAB_PADDING_X - TAB_CLOSE_SIZE / 2.0, size.y / 2.0);
        chip.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: on_the_x,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        chip.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: on_the_x,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        assert_eq!(close.get(), 1, "the trailing x closes the tab");
        assert_eq!(select.get(), 1, "and does not also select it");
    }

    /// 747/750: the closeable and plain chips have exactly the same layout
    /// width, and the chip's true centre selects rather than closing. The
    /// previous overlay attempt shrank the chip but left the gesture tests
    /// aiming at the label's centre, which the overlay x can cover on a short
    /// label.
    #[test]
    fn a_closeable_chip_is_the_same_width_as_a_plain_one_and_its_centre_selects() {
        let app = AppContext::default();
        let mut plain = laid_out_chip_of(
            &app,
            SideTabKind::Files,
            None,
            false,
            false,
            Rc::new(Cell::new(0)),
            Rc::new(Cell::new(0)),
        );
        let select = Rc::new(Cell::new(0));
        let close = Rc::new(Cell::new(0));
        let mut closeable = laid_out_chip_of(
            &app,
            SideTabKind::Files,
            None,
            false,
            true,
            select.clone(),
            close.clone(),
        );
        assert_eq!(
            plain.size.expect("plain chip"),
            closeable.size.expect("closeable chip"),
            "the close x reserves no width"
        );

        let size = closeable.size.unwrap();
        let centre = vec2f(size.x / 2.0, size.y / 2.0);
        // Hover first, so the close surface and its x are on screen exactly as
        // they are when a person clicks the chip's middle.
        let commands = paint_chip(&mut closeable, &app, Some(centre));
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == "x-close")),
            "the hovered chip shows its x"
        );
        assert_eq!(closeable.size.expect("hovered chip"), size);

        let mut ctx = EventContext::default();
        closeable.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: centre,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        closeable.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: centre,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        assert_eq!(select.get(), 1, "a centre click selects the chip");
        assert_eq!(close.get(), 0, "a centre click never closes the chip");
    }

    /// 747/2395: the hover reveal is a pill chip, a circular close surface and
    /// a radial dissolve centred under the X that masks the trailing label,
    /// with the chip's own icon still drawn. Rest and hover are the same pill
    /// and there is no linear fade left.
    #[test]
    fn a_hovered_chip_is_a_pill_with_a_circle_fade_and_its_icon() {
        let app = AppContext::default();
        let mut chip = laid_out_chip_of(
            &app,
            SideTabKind::Files,
            None,
            true,
            true,
            Rc::new(Cell::new(0)),
            Rc::new(Cell::new(0)),
        );
        let size = chip.size.unwrap();
        let rest = paint_chip(&mut chip, &app, None);
        let close_centre = vec2f(size.x - TAB_PADDING_X - TAB_CLOSE_SIZE / 2.0, size.y / 2.0);
        let hover = paint_chip(&mut chip, &app, Some(close_centre));

        for (state, commands) in [("rest", &rest), ("hover", &hover)] {
            let (pill, radius) = chip_pill(commands, size)
                .unwrap_or_else(|| panic!("the {state} chip's pill background"));
            assert_eq!(pill.width(), size.x, "{state} pill width");
            assert_eq!(pill.height(), size.y, "{state} pill height");
            assert!(
                (radius - size.y / 2.0).abs() < 0.01,
                "{state} chip is a full pill: radius {radius} for height {}",
                size.y
            );
            assert!(
                commands
                    .iter()
                    .any(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == SideTabKind::Files.icon())),
                "{state} chip keeps its leading icon"
            );
            assert!(
                commands
                    .iter()
                    .any(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Files")),
                "{state} chip keeps its label"
            );
        }
        assert!(
            !rest
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == "x-close")),
            "no close x at rest"
        );
        assert!(
            !rest.iter().any(|command| matches!(
                command,
                RenderCommand::FillRectFadeLeft { .. } | RenderCommand::FillRectRadial { .. }
            )),
            "no label fade or radial patch at rest"
        );

        let close = chip.close_bounds().expect("the hovered close surface");
        let radial_index = hover
            .iter()
            .position(|command| matches!(command, RenderCommand::FillRectRadial { .. }))
            .expect("the hovered radial close patch");
        let (radial, radial_color, solid_radius) = match &hover[radial_index] {
            RenderCommand::FillRectRadial {
                rect,
                color,
                solid_radius,
                ..
            } => (*rect, *color, *solid_radius),
            _ => unreachable!(),
        };
        let close_centre = vec2f(
            close.min_x() + close.width() / 2.0,
            close.min_y() + close.height() / 2.0,
        );
        let radial_centre = vec2f(
            radial.min_x() + radial.width() / 2.0,
            radial.min_y() + radial.height() / 2.0,
        );
        assert!(
            (radial_centre.x - close_centre.x).abs() < 0.01
                && (radial_centre.y - close_centre.y).abs() < 0.01,
            "the radial patch is centred directly under the X: radial {radial_centre:?}, close {close_centre:?}"
        );
        assert!(
            (radial.width() - TAB_CLOSE_RADIAL).abs() < 0.01
                && (radial.height() - TAB_CLOSE_RADIAL).abs() < 0.01,
            "the radial patch spans TAB_CLOSE_RADIAL: radial {radial:?}"
        );
        assert!(
            (solid_radius - TAB_CLOSE_SIZE / 2.0).abs() < 0.01,
            "the radial solid core matches the close circle: solid radius {solid_radius}, close radius {}",
            TAB_CLOSE_SIZE / 2.0
        );
        let radial_clip_index = hover[..radial_index]
            .iter()
            .rposition(|command| matches!(command, RenderCommand::ClipRect(_)))
            .expect("the radial patch is clipped");
        let radial_clip = match &hover[radial_clip_index] {
            RenderCommand::ClipRect(rect) => *rect,
            _ => unreachable!(),
        };
        let radial_pop_index = hover[radial_index..]
            .iter()
            .position(|command| matches!(command, RenderCommand::PopClip))
            .map(|offset| radial_index + offset)
            .expect("the radial clip is popped");
        assert!(
            radial_clip.min_x() > 0.0
                && radial_clip.max_x() <= size.x - TAB_PADDING_X + 0.01
                && radial_clip.min_y() >= 0.0
                && radial_clip.max_y() <= size.y + 0.01,
            "the radial patch stays inside the label box inside the pill: clip {radial_clip:?}, chip {size:?}"
        );
        assert_eq!(
            radial_color,
            app.theme.color(ColorToken::Selected),
            "the radial patch wears the selected chip's own fill"
        );
        assert!(
            !hover
                .iter()
                .any(|command| matches!(command, RenderCommand::FillRectFadeLeft { .. })),
            "the old linear fade is gone"
        );

        let (circle, radius) = hover
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (rect.width() - TAB_CLOSE_SIZE).abs() < 0.01
                    && (rect.height() - TAB_CLOSE_SIZE).abs() < 0.01 =>
                {
                    Some((*rect, *corner_radius))
                }
                _ => None,
            })
            .expect("the circular close surface");
        assert_eq!(circle, close, "the circle sits on the close bounds");
        assert!(
            (radius - TAB_CLOSE_SIZE / 2.0).abs() < 0.01,
            "the close background is a circle: radius {radius}"
        );
        let circle_index = hover
            .iter()
            .position(|command| {
                matches!(command, RenderCommand::FillRect { rect, .. } if (rect.width() - TAB_CLOSE_SIZE).abs() < 0.01
                    && (rect.height() - TAB_CLOSE_SIZE).abs() < 0.01)
            })
            .expect("the circular close surface index");
        let x_index = hover
            .iter()
            .position(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == "x-close"))
            .expect("the hovered chip draws its x");
        assert!(
            radial_clip_index < radial_index
                && radial_index < radial_pop_index
                && radial_pop_index < circle_index
                && circle_index < x_index,
            "paint order is label clip, radial patch, pop clip, close circle, x: clip {radial_clip_index}, radial {radial_index}, pop {radial_pop_index}, circle {circle_index}, x {x_index}"
        );
        // The label is bracketed by a clip command so even a long title cannot
        // paint past the chip.
        let label_index = hover
            .iter()
            .position(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Files"))
            .expect("the chip label");
        let clip_before = hover[..label_index]
            .iter()
            .rev()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect) => Some(*rect),
                RenderCommand::PopClip => None,
                _ => None,
            })
            .expect("the label has a clip rect");
        assert!(
            clip_before.min_x() > 0.0 && clip_before.max_x() <= size.x + 0.01,
            "the label clip sits inside the chip: clip {clip_before:?}, chip {size:?}"
        );
        assert!(
            clip_before.min_y() >= -0.01 && clip_before.max_y() <= size.y + 0.01,
            "the label clip stays inside the chip vertically: clip {clip_before:?}, chip {size:?}"
        );
        assert!(
            hover[label_index..]
                .iter()
                .any(|command| matches!(command, RenderCommand::PopClip)),
            "the label clip is popped"
        );
    }

    /// 2395: the radial close patch matches the unselected hover fill and the
    /// label is still clipped on a hovered long chip.
    #[test]
    fn the_hover_radial_patch_matches_each_chip_background() {
        for (theme_name, theme) in [
            ("dark", goble_ui::theme::Theme::dark()),
            ("light", goble_ui::theme::Theme::light()),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            for selected in [false, true] {
                let mut chip = SideTabChip::new(
                    &app,
                    SideTabKind::Browser,
                    Some(
                        "A page title long enough to require clipping inside the tab chip"
                            .to_string(),
                    ),
                    Some(browser_favicon()),
                    selected,
                    true,
                    || {},
                    || {},
                );
                let size = chip.layout(
                    SizeConstraint::loose(vec2f(300.0, 40.0)),
                    &mut LayoutContext::default(),
                    &app,
                );
                let close_centre =
                    vec2f(size.x - TAB_PADDING_X - TAB_CLOSE_SIZE / 2.0, size.y / 2.0);
                let commands = paint_chip(&mut chip, &app, Some(close_centre));
                let (radial_color, solid_radius) = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::FillRectRadial {
                            color,
                            solid_radius,
                            ..
                        } => Some((*color, *solid_radius)),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{theme_name}/{selected}: the hover radial patch"));
                let expected = if selected {
                    ColorToken::Selected
                } else {
                    ColorToken::Hover
                };
                assert_eq!(
                    radial_color,
                    app.theme.color(expected),
                    "{theme_name}/selected={selected}: radial patch wears the chip fill"
                );
                assert!(
                    (solid_radius - TAB_CLOSE_SIZE / 2.0).abs() < 0.01,
                    "{theme_name}/selected={selected}: radial fade starts at the close circle edge"
                );
                assert!(
                    !commands
                        .iter()
                        .any(|command| matches!(command, RenderCommand::FillRectFadeLeft { .. })),
                    "{theme_name}/selected={selected}: no linear fade remains"
                );
            }
        }
    }

    /// 2400-2402: selected, hovered and normal pills each wear the correct
    /// radial close-X fade in dark and light. The selected pill's patch uses
    /// `Selected`, the hovered pill's uses `Hover`, and a normal resting pill
    /// paints no patch at all. Every patch is clipped to the label box inside
    /// the pill so the selected fill cannot leave a hard seam on the pill edge,
    /// and the solid core matches the close circle so the dissolve reaches the
    /// X instead of hard-clipping before it.
    #[test]
    fn selected_hover_and_normal_fade_match_each_pill_state_in_dark_and_light() {
        let long =
            "Quarterly reliability review and failover rehearsal notes for the desktop redesign";
        for (theme_name, theme) in [
            ("dark", goble_ui::theme::Theme::dark()),
            ("light", goble_ui::theme::Theme::light()),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            for (state, selected, label, hovered) in [
                ("selected-long-hover", true, long, true),
                ("hover-long", false, long, true),
                ("normal-rest", false, "Side Question", false),
                ("selected-rest", true, "Side Question", false),
                ("short-selected-hover", true, "Files", true),
            ] {
                let mut chip = SideTabChip::new(
                    &app,
                    SideTabKind::Browser,
                    Some(label.to_string()),
                    Some(browser_favicon()),
                    selected,
                    true,
                    || {},
                    || {},
                );
                let size = chip.layout(
                    SizeConstraint::loose(vec2f(300.0, 40.0)),
                    &mut LayoutContext::default(),
                    &app,
                );
                let close_centre =
                    vec2f(size.x - TAB_PADDING_X - TAB_CLOSE_SIZE / 2.0, size.y / 2.0);
                let cursor = hovered.then_some(close_centre);
                let commands = paint_chip(&mut chip, &app, cursor);

                let pill = chip_pill(&commands, size);
                let radial = commands
                    .iter()
                    .position(|command| matches!(command, RenderCommand::FillRectRadial { .. }));
                let label_index = commands
                    .iter()
                    .position(|command| {
                        matches!(command, RenderCommand::DrawText { font_size, .. } if (*font_size - TAB_FONT_SIZE).abs() < 0.01)
                    })
                    .unwrap_or_else(|| panic!("{theme_name}/{state}: label drawn"));
                assert!(
                    commands
                        .iter()
                        .any(|command| matches!(command, RenderCommand::FillRectFadeLeft { .. }))
                        == false,
                    "{theme_name}/{state}: the old linear fade is gone"
                );

                // Label clip stays inside the chip in every state.
                let label_clip = commands[..label_index]
                    .iter()
                    .rposition(|command| matches!(command, RenderCommand::ClipRect(_)))
                    .and_then(|index| match &commands[index] {
                        RenderCommand::ClipRect(rect) => Some(*rect),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{theme_name}/{state}: label clip"));
                assert!(
                    label_clip.min_x() > 0.0
                        && label_clip.max_x() <= size.x - TAB_PADDING_X + 0.01
                        && label_clip.min_y() > 0.0
                        && label_clip.max_y() < size.y - 0.01,
                    "{theme_name}/{state}: label clip inside the pill: {label_clip:?}, chip {size:?}"
                );

                let expected_fill = if selected {
                    Some(ColorToken::Selected)
                } else if hovered {
                    Some(ColorToken::Hover)
                } else {
                    None
                };
                match expected_fill {
                    Some(token) => {
                        let (pill_rect, radius) =
                            pill.unwrap_or_else(|| panic!("{theme_name}/{state}: pill fill"));
                        assert!(
                            (radius - size.y / 2.0).abs() < 0.01,
                            "{theme_name}/{state}: pill radius"
                        );
                        assert_eq!(pill_rect.width(), size.x);
                        assert_eq!(pill_rect.height(), size.y);
                        assert!(
                            commands.iter().any(|command| matches!(
                                command,
                                RenderCommand::FillRect { color, .. }
                                    if *color == app.theme.color(token)
                            )),
                            "{theme_name}/{state}: pill wears {token:?}"
                        );
                    }
                    None => assert!(
                        pill.is_none(),
                        "{theme_name}/{state}: a normal resting pill has no fill"
                    ),
                }

                match (hovered, expected_fill) {
                    (true, Some(token)) => {
                        let radial_index =
                            radial.unwrap_or_else(|| panic!("{theme_name}/{state}: radial patch"));
                        let (rect, color, solid) = match &commands[radial_index] {
                            RenderCommand::FillRectRadial {
                                rect,
                                color,
                                solid_radius,
                                ..
                            } => (*rect, *color, *solid_radius),
                            _ => unreachable!(),
                        };
                        assert_eq!(
                            color,
                            app.theme.color(token),
                            "{theme_name}/{state}: radial patch matches its pill fill"
                        );
                        assert!(
                            (solid - TAB_CLOSE_SIZE / 2.0).abs() < 0.01,
                            "{theme_name}/{state}: radial solid core matches close circle"
                        );
                        assert!(
                            (rect.width() - TAB_CLOSE_RADIAL).abs() < 0.01
                                && (rect.height() - TAB_CLOSE_RADIAL).abs() < 0.01,
                            "{theme_name}/{state}: radial bounds: {rect:?}"
                        );
                        let centre = vec2f(
                            rect.min_x() + rect.width() / 2.0,
                            rect.min_y() + rect.height() / 2.0,
                        );
                        assert!(
                            (centre.x - close_centre.x).abs() < 0.01
                                && (centre.y - close_centre.y).abs() < 0.01,
                            "{theme_name}/{state}: radial centred under X: {centre:?} vs {close_centre:?}"
                        );
                        // The radial patch is painted inside the label clip,
                        // which is inset from every pill edge: no seam.
                        let clip_index = commands[..radial_index]
                            .iter()
                            .rposition(|command| matches!(command, RenderCommand::ClipRect(_)))
                            .expect("radial clip");
                        let pop_index = commands[radial_index..]
                            .iter()
                            .position(|command| matches!(command, RenderCommand::PopClip))
                            .map(|offset| radial_index + offset)
                            .expect("radial clip popped");
                        assert!(
                            clip_index < radial_index && radial_index < pop_index,
                            "{theme_name}/{state}: radial is clipped to the label box"
                        );
                        let clip = match &commands[clip_index] {
                            RenderCommand::ClipRect(rect) => *rect,
                            _ => unreachable!(),
                        };
                        assert_eq!(
                            clip, label_clip,
                            "{theme_name}/{state}: radial clip is the label box"
                        );
                        assert!(
                            commands.iter().any(|command| matches!(
                                command,
                                RenderCommand::DrawIcon { name, .. } if *name == "x-close"
                            )),
                            "{theme_name}/{state}: the close X is painted"
                        );
                    }
                    (false, _) => {
                        assert!(
                            radial.is_none(),
                            "{theme_name}/{state}: no radial patch without hover"
                        );
                        assert!(
                            !commands.iter().any(|command| matches!(
                                command,
                                RenderCommand::DrawIcon { name, .. } if *name == "x-close"
                            )),
                            "{theme_name}/{state}: no close X at rest"
                        );
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    /// 2396: normal and long titles are ellipsized to the chip's content width
    /// in the Medium face the chip draws and the label carries a clip rect
    /// strictly inside the chip, so no glyph can spill past the pill or over a
    /// neighbour. Covers normal/narrow slots, dark/light, spaced and unbroken
    /// titles.
    #[test]
    fn long_titles_are_ellipsized_and_clipped_inside_normal_and_narrow_chips() {
        let long_spaced =
            "Google Translate - A very long document title that cannot fit the side panel chip";
        let long_unbroken =
            "super_long_unbroken_file_name_without_spaces_that_must_not_spill_out_of_the_chip.rs";
        for (theme_name, theme) in [
            ("dark", goble_ui::theme::Theme::dark()),
            ("light", goble_ui::theme::Theme::light()),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            for label in [long_spaced, long_unbroken, "Short name"] {
                for slot in [300.0_f32, 150.0, 100.0, 72.0] {
                    let mut chip = SideTabChip::new(
                        &app,
                        SideTabKind::Browser,
                        Some(label.to_string()),
                        Some(browser_favicon()),
                        false,
                        true,
                        || {},
                        || {},
                    );
                    let constraint = if slot >= 300.0 {
                        SizeConstraint::loose(vec2f(slot, 40.0))
                    } else {
                        SizeConstraint::tight(vec2f(slot, TAB_CHIP_HEIGHT))
                    };
                    let size = chip.layout(constraint, &mut LayoutContext::default(), &app);
                    assert!(
                        size.x <= slot + 0.01,
                        "{theme_name}: chip stays in its {slot} pt slot: {size:?}"
                    );
                    assert!(
                        (size.y - TAB_CHIP_HEIGHT).abs() < 0.01,
                        "{theme_name}: chip height fixed: {size:?}"
                    );
                    let close_centre =
                        vec2f(size.x - TAB_PADDING_X - TAB_CLOSE_SIZE / 2.0, size.y / 2.0);
                    let commands = paint_chip(&mut chip, &app, Some(close_centre));
                    let label_index = commands
                        .iter()
                        .position(|command| {
                            matches!(command, RenderCommand::DrawText { font_size, .. } if (*font_size - TAB_FONT_SIZE).abs() < 0.01)
                        })
                        .unwrap_or_else(|| panic!("{theme_name}/{label:?}/{slot}: label drawn"));
                    let (text, origin, max_width) = match &commands[label_index] {
                        RenderCommand::DrawText {
                            text,
                            origin,
                            max_width,
                            ..
                        } => (text.clone(), *origin, *max_width),
                        _ => unreachable!(),
                    };
                    let leading = TAB_PADDING_X + TAB_ICON_SIZE + TAB_GAP;
                    let available_for_text =
                        (TAB_MAX_WIDTH.min(slot) - leading - TAB_PADDING_X).max(0.0);
                    let natural = advance_width(
                        label,
                        TAB_FONT_SIZE,
                        FontWeight::Medium,
                        FontFamily::System,
                        false,
                    );
                    if natural > available_for_text + 0.01 {
                        assert!(
                            text.ends_with('…'),
                            "{theme_name}/{label:?}/{slot}: overflowing label is ellipsized, got {text:?}"
                        );
                    } else {
                        assert_eq!(
                            text, label,
                            "{theme_name}/{label:?}/{slot}: fitting label is untouched"
                        );
                    }
                    let drawn_advance = advance_width(
                        &text,
                        TAB_FONT_SIZE,
                        FontWeight::Medium,
                        FontFamily::System,
                        false,
                    );
                    assert!(
                        drawn_advance <= available_for_text + 0.01,
                        "{theme_name}/{label:?}/{slot}: ellipsized run fits the content width: {drawn_advance} > {available_for_text} ({text:?})"
                    );
                    assert!(
                        max_width <= available_for_text + 0.01,
                        "{theme_name}/{label:?}/{slot}: label layout width stays inside chip: {max_width} > {available_for_text}"
                    );
                    let clip = commands[..label_index]
                        .iter()
                        .rev()
                        .find_map(|command| match command {
                            RenderCommand::ClipRect(rect) => Some(*rect),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            panic!("{theme_name}/{label:?}/{slot}: label clip rect")
                        });
                    assert!(
                        clip.min_x() >= origin.x - 0.01,
                        "{theme_name}: clip starts at the label: clip {clip:?}, origin {origin:?}"
                    );
                    assert!(
                        clip.max_x() <= size.x - TAB_PADDING_X + 0.01
                            && clip.max_x() <= size.x + 0.01,
                        "{theme_name}/{label:?}/{slot}: label clip stays inside the chip: clip {clip:?}, chip {size:?}"
                    );
                    assert!(
                        clip.min_y() >= -0.01 && clip.max_y() <= size.y + 0.01,
                        "{theme_name}/{label:?}/{slot}: label clip stays inside chip vertically: clip {clip:?}, chip {size:?}"
                    );
                    let ink = goble_ui::platform::text_atlas::measure_text_family(
                        &text,
                        TAB_FONT_SIZE,
                        1.2,
                        f32::INFINITY,
                        FontWeight::Medium,
                        FontFamily::System,
                        false,
                    )
                    .x;
                    assert!(
                        ink <= clip.width() + 0.01,
                        "{theme_name}/{label:?}/{slot}: drawn run fits inside its clip: ink {ink}, clip {clip:?} ({text:?})"
                    );
                    assert!(
                        commands[label_index..]
                            .iter()
                            .any(|command| matches!(command, RenderCommand::PopClip)),
                        "{theme_name}: label clip is popped after painting"
                    );
                }
            }
        }
    }

    /// 2396: a chip whose slot narrows and then widens restores the full
    /// (still width-fitting) label instead of keeping an earlier ellipsis.
    #[test]
    fn a_chip_restores_its_label_when_its_slot_widens_again() {
        let app = AppContext::default();
        let label = "A moderately long title";
        let mut chip = SideTabChip::new(
            &app,
            SideTabKind::Browser,
            Some(label.to_string()),
            Some(browser_favicon()),
            false,
            true,
            || {},
            || {},
        );
        let narrow = chip.layout(
            SizeConstraint::tight(vec2f(100.0, TAB_CHIP_HEIGHT)),
            &mut LayoutContext::default(),
            &app,
        );
        let narrow_commands = paint_chip(&mut chip, &app, None);
        let narrow_text = narrow_commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("narrow label");
        assert!(
            narrow_text.ends_with('…') && narrow_text != label,
            "the narrow slot ellipsizes: {narrow_text:?}"
        );
        let wide = chip.layout(
            SizeConstraint::loose(vec2f(300.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            wide.x > narrow.x,
            "the wider slot lets the chip grow: narrow {narrow:?}, wide {wide:?}"
        );
        let wide_commands = paint_chip(&mut chip, &app, None);
        let wide_text = wide_commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("wide label");
        assert_eq!(wide_text, label, "the widened slot restores the full label");
    }

    /// 750: every real tab kind still paints its own leading icon, even with
    /// the hover overlay present.
    #[test]
    fn every_side_tab_chip_draws_its_icon() {
        let app = AppContext::default();
        for kind in [
            SideTabKind::Agent,
            SideTabKind::Files,
            SideTabKind::Terminal,
            SideTabKind::TaskOutput,
            SideTabKind::Review,
            SideTabKind::Browser,
            SideTabKind::FileTab,
        ] {
            let mut chip = laid_out_chip_of(
                &app,
                kind,
                None,
                false,
                true,
                Rc::new(Cell::new(0)),
                Rc::new(Cell::new(0)),
            );
            let size = chip.size.unwrap();
            let commands = paint_chip(&mut chip, &app, Some(vec2f(size.x / 2.0, size.y / 2.0)));
            if kind == SideTabKind::FileTab {
                // 1287: a file tab shows the file's own type asset instead of
                // the generic tab glyph.
                assert!(
                    commands.iter().any(|command| matches!(
                        command,
                        RenderCommand::DrawImage { source, .. }
                            if source.starts_with("file-type:")
                    )),
                    "{kind:?} draws its file-type asset"
                );
            } else {
                assert!(
                    commands.iter().any(
                        |command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == kind.icon())
                    ),
                    "{kind:?} keeps its {} icon",
                    kind.icon()
                );
            }
        }
    }

    /// The close "x" is painted only while the pointer is over the chip.
    #[test]
    fn the_close_x_is_a_hover_reveal() {
        let app = AppContext::default();
        let select = Rc::new(Cell::new(0));
        let close = Rc::new(Cell::new(0));
        let mut chip = laid_out_chip(&app, false, select, close);
        let size = chip.size.unwrap();

        let mut away = PaintContext::new(Renderer::new());
        away.cursor_inside = true;
        away.cursor_position = vec2f(0.0, 400.0);
        chip.paint(vec2f(0.0, 0.0), &mut away, &app);
        assert!(
            !away
                .renderer
                .as_ref()
                .unwrap()
                .commands()
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == "x-close")),
            "no x away from the chip"
        );

        let mut over = PaintContext::new(Renderer::new());
        over.cursor_inside = true;
        over.cursor_position = vec2f(size.x / 2.0, size.y / 2.0);
        chip.paint(vec2f(0.0, 0.0), &mut over, &app);
        assert!(
            over
                .renderer
                .as_ref()
                .unwrap()
                .commands()
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawIcon { name, .. } if *name == "x-close")),
            "the hovered chip reveals its x"
        );
    }

    /// A small element that records the scroll events the swipe wrapper lets
    /// through.
    struct ScrollProbe {
        deltas: Rc<RefCell<Vec<Vector2F>>>,
        size: Option<Vector2F>,
        origin: Option<Point>,
    }

    impl Element for ScrollProbe {
        fn layout(
            &mut self,
            _constraint: SizeConstraint,
            _ctx: &mut LayoutContext,
            _app: &AppContext,
        ) -> Vector2F {
            let size = vec2f(200.0, 200.0);
            self.size = Some(size);
            size
        }

        fn paint(&mut self, origin: Vector2F, _ctx: &mut PaintContext, _app: &AppContext) {
            self.origin = Some(Point::from_vec2f(origin, Default::default()));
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
            if let DispatchedEvent::Scroll { delta, .. } = event {
                self.deltas.borrow_mut().push(*delta);
                return true;
            }
            false
        }
    }

    fn swipe_harness() -> (
        Box<dyn Element>,
        Rc<RefCell<Vec<Vector2F>>>,
        Rc<Cell<usize>>,
        Rc<RefCell<f32>>,
    ) {
        let app = AppContext::default();
        let deltas = Rc::new(RefCell::new(Vec::new()));
        let steps = Rc::new(Cell::new(0));
        let accum = Rc::new(RefCell::new(0.0));
        let on_tab: Rc<RefCell<dyn FnMut(SideTabAction)>> = {
            let steps = steps.clone();
            Rc::new(RefCell::new(move |action| {
                if matches!(action, SideTabAction::Cycle(_)) {
                    steps.set(steps.get() + 1);
                }
            }))
        };
        let child: Box<dyn Element> = ScrollProbe {
            deltas: deltas.clone(),
            size: None,
            origin: None,
        }
        .finish();
        let wrapper = swipe_content(child, on_tab, accum.clone());
        (wrapper, deltas, steps, accum)
    }

    fn paint_inside(wrapper: &mut Box<dyn Element>, app: &AppContext) {
        let _ = wrapper.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(50.0, 50.0);
        wrapper.paint(vec2f(0.0, 0.0), &mut ctx, app);
    }

    /// Vertical travel reaches the wrapped surface; a horizontal wheel notch
    /// steps one tab and is consumed; a precise trackpad swipe accumulates to
    /// the same threshold.
    #[test]
    fn a_swipe_steps_the_strip_and_vertical_scroll_passes_through() {
        let app = AppContext::default();
        let (mut wrapper, deltas, steps, accum) = swipe_harness();
        paint_inside(&mut wrapper, &app);
        let mut ctx = EventContext::default();

        let vertical = vec2f(0.0, -80.0);
        let consumed = wrapper.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vertical,
                precise: true,
                position: None,
            },
            &mut ctx,
            &app,
        );
        let _ = consumed;
        assert_eq!(*deltas.borrow(), vec![vertical]);
        assert_eq!(steps.get(), 0);

        // One wheel notch (40 pt) is a completed horizontal swipe.
        let consumed = wrapper.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(-40.0, 0.0),
                precise: false,
                position: None,
            },
            &mut ctx,
            &app,
        );
        assert!(consumed, "the horizontal notch is the strip's");
        assert_eq!(steps.get(), 1);
        assert_eq!(*deltas.borrow(), vec![vertical], "the child never saw it");
        assert_eq!(*accum.borrow(), 0.0, "the gesture resets after a step");

        // A trackpad's small precise deltas accumulate to the same distance.
        for _ in 0..4 {
            wrapper.dispatch_event(
                &DispatchedEvent::Scroll {
                    delta: vec2f(-10.0, 0.0),
                    precise: true,
                    position: None,
                },
                &mut ctx,
                &app,
            );
        }
        assert_eq!(steps.get(), 2, "four 10 pt precise deltas are one swipe");
        assert_eq!(*deltas.borrow(), vec![vertical]);
    }

    /// The swipe needs the pointer over the panel: a horizontal wheel elsewhere
    /// in the window is not the side panel's.
    #[test]
    fn a_swipe_outside_the_content_is_left_alone() {
        let app = AppContext::default();
        let (mut wrapper, deltas, steps, _accum) = swipe_harness();
        let _ = wrapper.layout(
            SizeConstraint::loose(vec2f(400.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = EventContext::default();
        wrapper.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(-100.0, 0.0),
                precise: false,
                position: None,
            },
            &mut ctx,
            &app,
        );
        assert_eq!(steps.get(), 0, "no pointer, no swipe");
        assert_eq!(*deltas.borrow(), vec![vec2f(-100.0, 0.0)]);
    }

    /// The clean empty state is not a fake file body.
    #[test]
    fn the_files_empty_state_is_honest() {
        let app = AppContext::default();
        let mut message = no_file_message(&app);
        let size = message.layout(
            SizeConstraint::loose(vec2f(320.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        message.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let texts: Vec<String> = ctx
            .renderer
            .as_ref()
            .unwrap()
            .commands()
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(size.y > 0.0);
        assert!(texts.iter().any(|text| text == "Open a file from Explorer"));
    }
    fn browser_favicon() -> BrowserFavicon {
        BrowserFavicon {
            source: "https://www.google.com/favicon.ico".to_string(),
            width: 14,
            height: 14,
            frame_seq: 1,
            data: std::sync::Arc::from(vec![255u8; 14 * 14 * 4].into_boxed_slice()),
        }
    }

    /// 1016/1017: the Browser chip draws the page title and the page favicon,
    /// not the static "Browser" substrate label.
    #[test]
    fn a_browser_chip_draws_the_page_title_and_favicon() {
        let app = AppContext::default();
        let mut chip = SideTabChip::new(
            &app,
            SideTabKind::Browser,
            Some("Google".to_string()),
            Some(browser_favicon()),
            true,
            true,
            || {},
            || {},
        );
        let size = chip.layout(
            SizeConstraint::loose(vec2f(300.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let commands = paint_chip(&mut chip, &app, None);
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Google")),
            "the chip names the page: {commands:?}"
        );
        let image = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawImage {
                    rect,
                    source,
                    width,
                    height,
                    ..
                } if source.starts_with("browser-favicon:") => Some((*rect, *width, *height)),
                _ => None,
            })
            .expect("the chip draws the page favicon");
        assert_eq!((image.1, image.2), (14, 14));
        assert_eq!(image.0.width(), 14.0, "the favicon is 14 pt wide");
        assert_eq!(image.0.height(), 14.0, "the favicon is 14 pt tall");
        assert_eq!(
            image.0.min_y(),
            (size.y - 14.0) / 2.0,
            "the favicon is centred in the chip"
        );
        assert!(
            !commands.iter().any(|command| matches!(command, RenderCommand::FillRect { rect, .. } if (*rect == image.0))),
            "the favicon has no white plate behind it"
        );
    }

    /// 1287: an active file tab draws the file's own multi-colour type glyph
    /// (the same asset the Files tree uses), not the generic tab icon.
    #[test]
    fn a_file_chip_draws_the_files_own_type_icon() {
        for (theme_name, theme) in [
            ("dark", goble_ui::theme::Theme::dark()),
            ("light", goble_ui::theme::Theme::light()),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            for (name, source) in [
                ("lib.rs", "file-type:file-rust"),
                ("README.md", "file-type:file-markdown"),
                ("widget.tsx", "file-type:file-typescript"),
            ] {
                let mut chip = SideTabChip::new(
                    &app,
                    SideTabKind::FileTab,
                    Some(name.to_string()),
                    None,
                    true,
                    true,
                    || {},
                    || {},
                );
                let size = chip.layout(
                    SizeConstraint::loose(vec2f(300.0, 40.0)),
                    &mut LayoutContext::default(),
                    &app,
                );
                let commands = paint_chip(&mut chip, &app, None);
                let image = commands.iter().find_map(|command| match command {
                    RenderCommand::DrawImage { rect, source, .. } if source == source => {
                        Some((*rect, source))
                    }
                    _ => None,
                });
                let (rect, drawn) = image.unwrap_or_else(|| panic!("{name}: {commands:?}"));
                assert_eq!(drawn, source);
                assert_eq!(rect.width(), TAB_ICON_SIZE);
                assert_eq!(rect.height(), TAB_ICON_SIZE);
                assert_eq!(rect.min_y(), (size.y - TAB_ICON_SIZE) / 2.0);
                assert!(
                    !commands.iter().any(|command| matches!(
                        command,
                        RenderCommand::DrawIcon { name, .. } if name == "file"
                    )),
                    "{theme_name}/{name} does not fall back to the generic file glyph"
                );
            }
        }
    }

    /// 1017: a page with no favicon yet keeps the globe, so the chip never
    /// reserves the icon space with nothing in it.
    #[test]
    fn a_browser_chip_without_an_icon_falls_back_to_the_globe() {
        let app = AppContext::default();
        let mut chip = SideTabChip::new(
            &app,
            SideTabKind::Browser,
            Some("example.com".to_string()),
            None,
            true,
            true,
            || {},
            || {},
        );
        let _ = chip.layout(
            SizeConstraint::loose(vec2f(300.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let commands = paint_chip(&mut chip, &app, None);
        assert!(commands.iter().any(
            |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == "globe")
        ));
    }

    /// 1018: a page title that does not fit the strip ends in an ellipsis; the
    /// chip does not hard-clip the run mid-glyph.
    #[test]
    fn a_long_page_title_ellipsizes_in_the_chip() {
        let app = AppContext::default();
        let long =
            "Google Translate - A very long document title that cannot fit the side panel chip";
        let mut chip = SideTabChip::new(
            &app,
            SideTabKind::Browser,
            Some(long.to_string()),
            Some(browser_favicon()),
            true,
            true,
            || {},
            || {},
        );
        let size = chip.layout(
            SizeConstraint::loose(vec2f(150.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(size.x <= 150.0);
        let commands = paint_chip(&mut chip, &app, None);
        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("the chip draws its label");
        assert_ne!(label, long, "the long title is shortened");
        assert!(
            label.ends_with('…'),
            "the shortened title is ellipsized: {label:?}"
        );
    }

    /// 1679: a long label is capped at the chip's maximum width instead of
    /// growing without bound. The close x stays inside the chip and the label
    /// is one ellipsized run.
    #[test]
    fn a_long_label_chip_is_capped_and_keeps_the_close_inside_it() {
        let app = AppContext::default();
        let long = "A page title that is far longer than any side-panel chip should ever be";
        let mut chip = SideTabChip::new(
            &app,
            SideTabKind::Browser,
            Some(long.to_string()),
            Some(browser_favicon()),
            true,
            true,
            || {},
            || {},
        );
        let size = chip.layout(
            SizeConstraint::new(Vector2F::zero(), vec2f(f32::INFINITY, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            size.x <= TAB_MAX_WIDTH && size.x > TAB_MAX_WIDTH - 10.0,
            "the chip is capped at {TAB_MAX_WIDTH} pt, got {size:?}"
        );
        assert!(
            (size.y - TAB_CHIP_HEIGHT).abs() < 0.01,
            "one fixed chip height: {size:?}"
        );

        // Lay the same label out in a narrower box: the cap is a chip property,
        // so the chip keeps the same width instead of shrinking with the strip.
        let mut same = SideTabChip::new(
            &app,
            SideTabKind::Browser,
            Some(long.to_string()),
            Some(browser_favicon()),
            true,
            true,
            || {},
            || {},
        );
        let same_size = same.layout(
            SizeConstraint::loose(vec2f(300.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(
            same_size.x, size.x,
            "the same tab keeps a stable width in a wider box"
        );

        let close_centre = vec2f(size.x - TAB_PADDING_X - TAB_CLOSE_SIZE / 2.0, size.y / 2.0);
        let commands = paint_chip(&mut chip, &app, Some(close_centre));
        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("the chip draws its label");
        assert!(
            label.ends_with('…'),
            "the capped label is ellipsized: {label:?}"
        );
        let close = chip.close_bounds().expect("the hovered close surface");
        assert!(
            close.max_x() <= size.x + 0.01,
            "the close stays inside the chip: close {close:?}, chip {size:?}"
        );
        assert!(
            close.min_x() >= size.x / 2.0,
            "the close stays on the trailing half: close {close:?}, chip {size:?}"
        );
    }

    /// 1679: when the strip is narrow enough to squeeze a chip, the label stays
    /// on one line and ellipsizes instead of wrapping or pushing the close x.
    #[test]
    fn a_narrow_chip_ellipsizes_without_wrapping_or_moving_its_close() {
        let app = AppContext::default();
        let long = "A very long side-panel tab label";
        let mut chip = SideTabChip::new(
            &app,
            SideTabKind::Browser,
            Some(long.to_string()),
            Some(browser_favicon()),
            true,
            true,
            || {},
            || {},
        );
        let size = chip.layout(
            SizeConstraint::tight(vec2f(120.0, TAB_CHIP_HEIGHT)),
            &mut LayoutContext::default(),
            &app,
        );
        assert!(
            size.x <= 120.0 + 0.01,
            "the chip stays inside the slot: {size:?}"
        );
        assert!((size.y - TAB_CHIP_HEIGHT).abs() < 0.01);

        let close_centre = vec2f(size.x - TAB_PADDING_X - TAB_CLOSE_SIZE / 2.0, size.y / 2.0);
        let commands = paint_chip(&mut chip, &app, Some(close_centre));
        let label_command = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text, max_width, ..
                } => Some((text.clone(), *max_width)),
                _ => None,
            })
            .expect("the chip draws its label");
        assert!(
            label_command.0.ends_with('…'),
            "the narrow label is ellipsized: {label_command:?}"
        );
        assert!(
            label_command.1 <= 120.0,
            "the label is laid out in one line of the slot: {label_command:?}"
        );
        let close = chip.close_bounds().expect("the hovered close surface");
        assert!(
            close.max_x() <= size.x + 0.01,
            "the close is not pushed out of the chip: close {close:?}, chip {size:?}"
        );
    }
}
