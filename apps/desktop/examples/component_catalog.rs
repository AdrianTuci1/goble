//! Component catalog contact sheets: real components on the app background,
//! with measurement guides, in dark and light.
//!
//! Every specimen is an instance of the component the app really draws (the
//! Settings primitives, the composer chips, the chat cards, the sidebar rows,
//! the Review/Automations split controls, ...), laid out by the same element
//! code as the product. The guides are painted around the *measured* command
//! bounds of that specimen, and every number printed in a guide comes from the
//! component's own token/constant (the source reference is in
//! `docs/design/component-catalog.md`). Nothing here invents a size.
//!
//! Rendering is the shared headless rasterizer. Output:
//! `docs/design/catalog/{family}-{dark,light}.png`.
//!
//! Usage: cargo run -p goble-app --example component_catalog
//!        cargo run -p goble-app --example component_catalog -- buttons

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;
#[path = "component_catalog/chat.rs"]
mod chat;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_composer::{
    COMPOSER_CARD_INSET, COMPOSER_CARD_RADIUS, COMPOSER_FOOTER_HEIGHT, COMPOSER_INPUT_RADIUS,
};
use goble_ui::elements::chat_content::{
    ChangedFile, ChangedFiles, ChatArtifact, ChatMessage, ChatPlan, ChatRole, PlanStep,
    PlanStepStatus, ToolCall,
};
use goble_ui::elements::conversation_list_item::{
    AgentCardUi, ConversationStatus, SidebarGroupRow, SidebarGroupUi, SidebarSessionRow,
};
use goble_ui::elements::settings::fields::{SETTINGS_BUTTON_HEIGHT, SETTINGS_BUTTON_HEIGHT_LARGE};
use goble_ui::elements::settings::{
    SettingsButton, SettingsKeyChip, SettingsNav, SettingsNavGroup, SettingsNavItem,
    SettingsNotice, SettingsRow, SettingsRowStatus, SettingsSection, SettingsSegmented,
    SettingsSelect, SettingsTextField, SettingsToggle, SETTINGS_CONTROL_HEIGHT,
    SETTINGS_CONTROL_RADIUS, SETTINGS_GROUP_RADIUS, SETTINGS_KEY_CHIP_HEIGHT,
    SETTINGS_KEY_CHIP_TEXT_SIZE, SETTINGS_NAV_ROW_HEIGHT, SETTINGS_NAV_ROW_INSET,
    SETTINGS_NAV_ROW_RADIUS, SETTINGS_ROW_HINT_SIZE, SETTINGS_ROW_H_PADDING,
    SETTINGS_ROW_LABEL_SIZE, SETTINGS_ROW_V_PADDING, SETTINGS_SECTION_HEADER_SIZE,
    SETTINGS_TOGGLE_HEIGHT, SETTINGS_TOGGLE_WIDTH,
};
use goble_ui::elements::{
    caret_beam, AppContext, ApprovalMode, Border, Button, ButtonVariant, ChatComposer,
    ComposerButton, ConstrainedBox, Container, ContextPill, CrossAxisAlignment, EdgeInsets,
    Element, Expanded, Fill, Flex, Icon, LayoutContext, MainAxisAlignment, MainAxisSize, Padding,
    PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuStyle, SearchInput,
    ShortcutHint, SizeConstraint, Spacer, Tab, TabBar, Text, TextInput, TopbarButton,
    CONTEXT_PILL_HEIGHT, CONTEXT_PILL_LABEL_SIZE,
};
use goble_ui::geometry::{rectf, vec2f, RectF, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::{ColorToken, FontFamily, Theme};
use goble_ui::ChatMessageBubble;

const OUT_DIR: &str = "docs/design/catalog";
const SHEET_WIDTH: f32 = 1680.0;
const PAGE_PAD: f32 = 44.0;
const CELL_GAP: f32 = 26.0;
const CONTENT_WIDTH: f32 = SHEET_WIDTH - PAGE_PAD * 2.0;

// ---------------------------------------------------------------------------
// Guide painting
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn from_bounds(b: RectF) -> Self {
        Self {
            x: b.min_x(),
            y: b.min_y(),
            w: b.width(),
            h: b.height(),
        }
    }
    fn left(&self) -> f32 {
        self.x
    }
    fn right(&self) -> f32 {
        self.x + self.w
    }
    fn top(&self) -> f32 {
        self.y
    }
    fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

#[derive(Clone)]
struct Callout {
    x: f32,
    y: f32,
    text: String,
    dx: f32,
    dy: f32,
}

impl Callout {
    fn new(x: f32, y: f32, text: impl Into<String>, dx: f32, dy: f32) -> Self {
        Self {
            x,
            y,
            text: text.into(),
            dx,
            dy,
        }
    }
}

#[derive(Clone, Default)]
struct GuideSpec {
    /// Overall width dimension line.
    width: bool,
    /// Put the width line under the component (for popovers).
    width_below: bool,
    /// Overall height dimension line.
    height: bool,
    /// Horizontal content inset: solid `H-pad` bracket at both sides.
    hpad: Option<f32>,
    /// Vertical content inset.
    vpad: Option<f32>,
    /// `(x1, x2, label)` vertical gap markers relative to the component's left.
    gaps: Vec<(f32, f32, String)>,
    /// Corner radius callout.
    radius: Option<f32>,
    /// Type callout, e.g. ``13 pt / 500``.
    font: Option<String>,
    /// Draw the left/right alignment edges through the component.
    edge: bool,
    /// Free callouts, relative to the component's left/top.
    callouts: Vec<Callout>,
}

impl GuideSpec {
    fn height_only() -> Self {
        Self {
            height: true,
            ..Self::default()
        }
    }
    fn full(font: impl Into<String>) -> Self {
        Self {
            width: true,
            height: true,
            font: Some(font.into()),
            ..Self::default()
        }
    }
    fn with_pad(mut self, h: f32, v: f32) -> Self {
        self.hpad = Some(h);
        self.vpad = Some(v);
        self
    }
    fn with_radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }
    fn with_edge(mut self) -> Self {
        self.edge = true;
        self
    }
    fn with_gap(mut self, x1: f32, x2: f32, label: impl Into<String>) -> Self {
        self.gaps.push((x1, x2, label.into()));
        self
    }
    fn with_callout(mut self, callout: Callout) -> Self {
        self.callouts.push(callout);
        self
    }
}

fn guide_color(app: &AppContext) -> goble_ui::ColorU {
    app.theme
        .color(ColorToken::Focus)
        .mix(&app.theme.color(ColorToken::Bg), 0.42)
}

fn guide_ink(app: &AppContext) -> goble_ui::ColorU {
    app.theme
        .color(ColorToken::Text)
        .mix(&app.theme.color(ColorToken::Focus), 0.55)
}

fn dim_ink(app: &AppContext) -> goble_ui::ColorU {
    app.theme.color(ColorToken::Muted)
}

fn label(renderer: &mut Renderer, app: &AppContext, x: f32, y: f32, text: &str) {
    renderer.draw_text_weighted(
        vec2f(x, y),
        text,
        8.5,
        guide_ink(app),
        f32::INFINITY,
        FontWeight::Medium,
    );
}

fn micro_label(renderer: &mut Renderer, app: &AppContext, x: f32, y: f32, text: &str) {
    renderer.draw_text_with_font(
        vec2f(x, y),
        text,
        8.0,
        guide_color(app),
        f32::INFINITY,
        1.2,
        FontWeight::Regular,
        FontFamily::Mono,
        false,
    );
}

fn hline(renderer: &mut Renderer, app: &AppContext, x: f32, y: f32, w: f32) {
    renderer.fill_rect(rectf(x, y, w.max(0.0), 0.8), guide_color(app));
}

fn vline(renderer: &mut Renderer, app: &AppContext, x: f32, y: f32, h: f32) {
    renderer.fill_rect(rectf(x, y, 0.8, h.max(0.0)), guide_color(app));
}

fn dashed_hline(renderer: &mut Renderer, app: &AppContext, x: f32, y: f32, w: f32) {
    let mut at = x;
    while at < x + w {
        let seg = 3.0f32.min(x + w - at);
        renderer.fill_rect(rectf(at, y, seg, 0.7), guide_color(app));
        at += 6.0;
    }
}

fn dashed_vline(renderer: &mut Renderer, app: &AppContext, x: f32, y: f32, h: f32) {
    let mut at = y;
    while at < y + h {
        let seg = 3.0f32.min(y + h - at);
        renderer.fill_rect(rectf(x, at, 0.7, seg), guide_color(app));
        at += 6.0;
    }
}

fn corner_marks(renderer: &mut Renderer, app: &AppContext, b: Rect) {
    let c = guide_color(app);
    let len = 5.0;
    for (x, y, sx, sy) in [
        (b.left(), b.top(), 1.0, 1.0),
        (b.right(), b.top(), -1.0, 1.0),
        (b.left(), b.bottom(), 1.0, -1.0),
        (b.right(), b.bottom(), -1.0, -1.0),
    ] {
        renderer.fill_rect(rectf(x, y, len * sx, 0.8), c);
        renderer.fill_rect(rectf(x, y, 0.8, len * sy), c);
    }
}

fn paint_guides(renderer: &mut Renderer, app: &AppContext, b: Rect, guides: &GuideSpec) {
    corner_marks(renderer, app, b);

    if guides.width {
        let y = if guides.width_below {
            b.bottom() + 13.0
        } else {
            b.top() - 13.0
        };
        hline(renderer, app, b.left(), y, b.w);
        vline(renderer, app, b.left(), y - 3.0, 6.0);
        vline(renderer, app, b.right(), y - 3.0, 6.0);
        let text = format!("W {:.0} pt", b.w);
        let x = b.left() + (b.w - text.len() as f32 * 4.6).max(0.0) / 2.0;
        label(
            renderer,
            app,
            x,
            if guides.width_below { y + 9.0 } else { y - 4.0 },
            &text,
        );
    }

    if guides.height {
        let x = b.left() - 13.0;
        vline(renderer, app, x, b.top(), b.h);
        hline(renderer, app, x - 3.0, b.top(), 6.0);
        hline(renderer, app, x - 3.0, b.bottom(), 6.0);
        let text = format!("H {:.0}", b.h);
        micro_label(
            renderer,
            app,
            b.left() - 41.0,
            b.top() + b.h / 2.0 + 3.0,
            &text,
        );
    }

    if let Some(pad) = guides.hpad {
        for x in [b.left() + pad, b.right() - pad] {
            dashed_vline(renderer, app, x, b.top() - 2.0, b.h + 4.0);
        }
        let text = format!("pad {pad:.0}");
        micro_label(renderer, app, b.left() + pad + 3.0, b.top() - 3.0, &text);
    }
    if let Some(pad) = guides.vpad {
        for y in [b.top() + pad, b.bottom() - pad] {
            dashed_hline(renderer, app, b.left() - 2.0, y, b.w + 4.0);
        }
        micro_label(
            renderer,
            app,
            b.right() - 44.0,
            b.bottom() - pad - 4.0,
            &format!("v-pad {pad:.0}"),
        );
    }

    for (x1, x2, text) in &guides.gaps {
        for x in [b.left() + x1, b.left() + x2] {
            vline(renderer, app, x, b.top() - 4.0, b.h + 8.0);
        }
        let mid = (b.left() + x1 + b.left() + x2) / 2.0;
        micro_label(renderer, app, mid - 14.0, b.top() - 7.0, text);
    }

    if let Some(radius) = guides.radius {
        let x = b.right();
        let y = b.top();
        renderer.fill_rect(rectf(x - radius, y, radius, 0.8), guide_color(app));
        renderer.fill_rect(rectf(x, y + 2.0, 0.8, radius), guide_color(app));
        label(
            renderer,
            app,
            b.right() + 3.0,
            b.top() - 2.0,
            &format!("r {radius:.0}"),
        );
    }

    if let Some(font) = &guides.font {
        let y = b.top() + b.h * 0.45;
        hline(renderer, app, b.right() + 2.0, y, 15.0);
        label(renderer, app, b.right() + 19.0, y + 3.0, font);
    }

    if guides.edge {
        dashed_vline(renderer, app, b.left(), b.top(), b.h);
        dashed_vline(renderer, app, b.right(), b.top(), b.h);
        micro_label(renderer, app, b.left() - 3.0, b.bottom() + 9.0, "L");
        micro_label(renderer, app, b.right() - 7.0, b.bottom() + 9.0, "R");
    }

    for callout in &guides.callouts {
        let x = b.left() + callout.x;
        let y = b.top() + callout.y;
        let to_x = x + callout.dx;
        let to_y = y + callout.dy;
        let sx = if callout.dx >= 0.0 { 1.0 } else { -1.0 };
        let sy = if callout.dy >= 0.0 { 1.0 } else { -1.0 };
        renderer.fill_rect(
            rectf(x.min(to_x), y, (to_x - x).abs(), 0.8),
            guide_color(app),
        );
        renderer.fill_rect(
            rectf(to_x, y.min(to_y), 0.8, (to_y - y).abs()),
            guide_color(app),
        );
        let tx = if sx > 0.0 { to_x + 3.0 } else { to_x - 80.0 };
        let ty = if sy > 0.0 { to_y + 8.0 } else { to_y - 3.0 };
        label(renderer, app, tx, ty, &callout.text);
    }
}

/// The child's painted bounds (fill/stroke/text/icon, ignoring clips), in
/// window coordinates.
fn command_bounds(commands: &[RenderCommand]) -> Option<RectF> {
    let mut bounds: Option<RectF> = None;
    let mut add = |r: RectF| {
        bounds = Some(match bounds {
            Some(b) => rectf(
                b.min_x().min(r.min_x()),
                b.min_y().min(r.min_y()),
                b.max_x().max(r.max_x()) - b.min_x().min(r.min_x()),
                b.max_y().max(r.max_y()) - b.min_y().min(r.min_y()),
            ),
            None => r,
        });
    };
    for command in commands {
        match command {
            RenderCommand::FillRect { rect, .. }
            | RenderCommand::FillRectFadeRight { rect, .. }
            | RenderCommand::FillRectFadeLeft { rect, .. }
            | RenderCommand::FillRectFadeTop { rect, .. }
            | RenderCommand::FillRectFadeBottom { rect, .. }
            | RenderCommand::StrokeRect { rect, .. }
            | RenderCommand::DrawImage { rect, .. } => add(*rect),
            RenderCommand::DrawText {
                origin,
                font_size,
                line_height,
                text,
                ..
            } => {
                let width = (text.chars().count() as f32 * font_size * 0.56).max(1.0);
                add(rectf(
                    origin.x,
                    origin.y - font_size * line_height.max(0.9),
                    width,
                    font_size * line_height.max(0.9) + 2.0,
                ));
            }
            RenderCommand::DrawIcon { origin, size, .. } => {
                add(rectf(origin.x, origin.y, *size, *size))
            }
            RenderCommand::ClipRect(_) | RenderCommand::PopClip => {}
        }
    }
    bounds
}

// ---------------------------------------------------------------------------
// Specimen cell
// ---------------------------------------------------------------------------

struct Specimen {
    title: String,
    note: String,
    child: Box<dyn Element>,
    width: f32,
    headroom: f32,
    left_pad: f32,
    bottom_reserve: f32,
    guides: GuideSpec,
    /// Use the painted command bounds instead of the layout box (open popovers
    /// paint outside their trigger's box).
    painted_bounds: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
    child_origin: Option<Vector2F>,
    child_size: Option<Vector2F>,
}

impl Specimen {
    fn new(title: impl Into<String>, child: Box<dyn Element>, width: f32) -> Self {
        Self {
            title: title.into(),
            note: String::new(),
            child,
            width,
            headroom: 46.0,
            left_pad: 50.0,
            bottom_reserve: 30.0,
            guides: GuideSpec::default(),
            painted_bounds: false,
            size: None,
            origin: None,
            child_origin: None,
            child_size: None,
        }
    }
    fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }
    fn guides(mut self, guides: GuideSpec) -> Self {
        self.guides = guides;
        self
    }
    fn headroom(mut self, headroom: f32) -> Self {
        self.headroom = headroom;
        self
    }
    fn left_pad(mut self, pad: f32) -> Self {
        self.left_pad = pad;
        self
    }
    fn bottom_reserve(mut self, reserve: f32) -> Self {
        self.bottom_reserve = reserve;
        self
    }
    fn painted_bounds(mut self, painted: bool) -> Self {
        self.painted_bounds = painted;
        self
    }
}

impl Element for Specimen {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let child_max = vec2f(
            (self.width - 96.0).max(40.0),
            (constraint.max.y - 90.0).max(40.0),
        );
        let child = self
            .child
            .layout(SizeConstraint::loose(child_max), ctx, app);
        self.child_size = Some(child);
        let title_h = 16.0;
        let note_h = if self.note.is_empty() { 0.0 } else { 22.0 };
        let h = title_h + 8.0 + self.headroom + child.y + self.bottom_reserve + note_h;
        let size = vec2f(self.width, h.min(constraint.max.y.max(h)));
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let child_origin = vec2f(origin.x + self.left_pad, origin.y + 24.0 + self.headroom);
        self.child_origin = Some(child_origin);
        {
            let Some(renderer) = ctx.renderer.as_mut() else {
                return;
            };
            renderer.draw_text_weighted(
                vec2f(origin.x, origin.y + 11.0),
                self.title.clone(),
                11.0,
                app.theme.color(ColorToken::Text),
                self.width - 4.0,
                FontWeight::SemiBold,
            );
            renderer.fill_rect(
                rectf(origin.x, origin.y + 18.0, self.width - 4.0, 0.7),
                app.theme
                    .color(ColorToken::Border)
                    .mix(&app.theme.color(ColorToken::Bg), 0.2),
            );
        }
        let start = ctx
            .renderer
            .as_ref()
            .map(|r| r.commands().len())
            .unwrap_or(0);
        self.child.paint(child_origin, ctx, app);
        let layout_bounds = self
            .child_size
            .map(|s| rectf(child_origin.x, child_origin.y, s.x, s.y));
        let bounds = if self.painted_bounds {
            ctx.renderer
                .as_ref()
                .and_then(|r| command_bounds(&r.commands()[start..]))
        } else {
            layout_bounds
        }
        .or(layout_bounds);
        let Some(bounds) = bounds else { return };
        let b = Rect::from_bounds(bounds);
        if let Some(renderer) = ctx.renderer.as_mut() {
            paint_guides(renderer, app, b, &self.guides);
            if !self.note.is_empty() {
                renderer.draw_text_weighted(
                    vec2f(
                        origin.x,
                        origin.y + self.size.unwrap_or(Vector2F::zero()).y - 14.0,
                    ),
                    self.note.clone(),
                    9.5,
                    dim_ink(app),
                    self.width - 8.0,
                    FontWeight::Regular,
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
}

fn spec(
    title: impl Into<String>,
    child: Box<dyn Element>,
    width: f32,
    guides: GuideSpec,
) -> Specimen {
    Specimen::new(title, child, width).guides(guides)
}

impl From<Specimen> for Box<dyn Element> {
    fn from(specimen: Specimen) -> Self {
        Box::new(specimen)
    }
}

// Hover injection for one control.
struct CursorHover {
    child: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}
impl CursorHover {
    fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            size: None,
            origin: None,
        }
    }
}
impl Element for CursorHover {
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
        let previous_inside = ctx.cursor_inside;
        let previous_position = ctx.cursor_position;
        if let Some(size) = self.size {
            ctx.cursor_inside = true;
            ctx.cursor_position = vec2f(origin.x + size.x / 2.0, origin.y + size.y / 2.0);
        }
        self.child.paint(origin, ctx, app);
        ctx.cursor_inside = previous_inside;
        ctx.cursor_position = previous_position;
    }
    fn size(&self) -> Option<Vector2F> {
        self.size
    }
    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

// Pointer at a fixed offset inside the child, for hover rows in an open menu.
struct CursorAt {
    child: Box<dyn Element>,
    at: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}
impl CursorAt {
    fn new(child: Box<dyn Element>, at: Vector2F) -> Self {
        Self {
            child,
            at,
            size: None,
            origin: None,
        }
    }
}
impl Element for CursorAt {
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
        let previous_inside = ctx.cursor_inside;
        let previous_position = ctx.cursor_position;
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(origin.x + self.at.x, origin.y + self.at.y);
        self.child.paint(origin, ctx, app);
        ctx.cursor_inside = previous_inside;
        ctx.cursor_position = previous_position;
    }
    fn size(&self) -> Option<Vector2F> {
        self.size
    }
    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

// ---------------------------------------------------------------------------
// Page scaffolding
// ---------------------------------------------------------------------------

fn heading(app: &AppContext, size: f32, weight: FontWeight, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_font_size(size)
        .with_weight(weight)
        .with_theme_color(ColorToken::Text, app)
        .finish()
}
fn muted(app: &AppContext, size: f32, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_font_size(size)
        .with_theme_color(ColorToken::Muted, app)
        .finish()
}

fn section(
    app: &AppContext,
    title: &str,
    note: &str,
    rows: Vec<Box<dyn Element>>,
) -> Box<dyn Element> {
    let mut col = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(12.0)
        .with_child(
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(10.0)
                .with_child(heading(app, 15.0, FontWeight::SemiBold, title))
                .with_child(muted(app, 10.5, note))
                .finish(),
        );
    for row in rows {
        col = col.with_child(row);
    }
    col.finish()
}

fn row<T: Into<Box<dyn Element>>>(cells: Vec<T>) -> Box<dyn Element> {
    Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(CELL_GAP)
        .with_children(cells.into_iter().map(Into::into).collect::<Vec<_>>())
        .finish()
}

fn page(
    app: &AppContext,
    family: &str,
    title: &str,
    intro: &str,
    sections: Vec<Box<dyn Element>>,
    theme_name: &str,
) -> Box<dyn Element> {
    let mut col = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(26.0)
        .with_child(
            Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Start)
                .with_spacing(6.0)
                .with_child(heading(app, 25.0, FontWeight::Bold, title))
                .with_child(muted(app, 12.0, intro))
                .with_child(muted(
                    app,
                    10.0,
                    &format!(
                        "Goble component catalog · {family} · {theme_name} theme · all dimensions in pt · guides drawn on the real painted bounds"
                    ),
                ))
                .finish(),
        );
    for section in sections {
        col = col.with_child(section);
    }
    col = col.with_child(
        muted(
            app,
            9.5,
            "Sources: crates/goble-ui/src/theme.rs, elements/settings/*, elements/context_pill.rs, elements/popover.rs, elements/chat_content/*, apps/desktop/src/ui/{side_tabs,chrome,split_segment,diff_panel}.rs",
        )
    );
    Padding::new(
        col.finish(),
        EdgeInsets::new(PAGE_PAD, 38.0, PAGE_PAD, 44.0),
    )
    .finish()
}

fn render_sheet(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    mut root: Box<dyn Element>,
    width: f32,
    path: &Path,
) -> anyhow::Result<()> {
    let max = vec2f(width, 30000.0);
    let size = root.layout(
        SizeConstraint::loose(max),
        &mut LayoutContext::default(),
        app,
    );
    let canvas = vec2f(width, size.y.max(1.0));
    let commands = raster::render_commands(&mut root, canvas, app);
    raster::rasterize_to_png(assets, app, &commands, canvas, 2.0, None, path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Families
// ---------------------------------------------------------------------------

fn catalogue_buttons(app: &AppContext) -> Box<dyn Element> {
    let h28 = SETTINGS_BUTTON_HEIGHT;
    let h32 = SETTINGS_BUTTON_HEIGHT_LARGE;
    let text13 = "13 pt / 500";
    let primary = SettingsButton::new("Save changes").primary().finish();
    let primary_large = SettingsButton::new("Continue").primary().large().finish();
    let secondary = SettingsButton::new("Cancel").finish();
    let ghost = SettingsButton::new("Skip for now").ghost().finish();
    let destructive = SettingsButton::new("Delete").destructive().finish();
    let disabled = SettingsButton::new("Save changes")
        .primary()
        .with_disabled(true)
        .finish();
    let hover = CursorHover::new(SettingsButton::new("Save changes").primary().finish()).finish();
    let focus = SettingsButton::new("Save changes")
        .primary()
        .with_focused(true)
        .finish();
    let icon = SettingsButton::icon("settings").finish();
    let generic_primary = Button::new(Text::new("Run").with_font_size(12.0).finish())
        .with_variant(ButtonVariant::Primary)
        .finish();
    let generic_secondary = Button::new(Text::new("Run").with_font_size(12.0).finish())
        .with_variant(ButtonVariant::Default)
        .finish();

    let new_split = goble_app::ui::crons::build_new_preview_control(app);
    let commit_split = goble_app::ui::diff_panel::build_commit_preview_control(app, false, None);
    let commit_disabled = goble_app::ui::diff_panel::build_commit_preview_control(
        app,
        true,
        Some("Working tree clean"),
    );

    let section_a = vec![
        spec(
            "Primary",
            primary,
            372.0,
            GuideSpec::full(text13)
                .with_pad(10.0, 0.0)
                .with_radius(8.0)
                .with_edge(),
        )
        .note(format!("{h28:.0} pt")),
        spec(
            "Primary · large",
            primary_large,
            372.0,
            GuideSpec::full(text13).with_pad(10.0, 0.0).with_radius(8.0),
        )
        .note(format!("{h32:.0} pt")),
        spec(
            "Secondary",
            secondary,
            372.0,
            GuideSpec::full(text13).with_pad(10.0, 0.0).with_radius(8.0),
        )
        .note(format!("{h28:.0} pt")),
        spec(
            "Ghost",
            ghost,
            372.0,
            GuideSpec::full(text13).with_pad(10.0, 0.0).with_radius(8.0),
        )
        .note(format!("{h28:.0} pt")),
    ];
    let section_b = vec![
        spec(
            "Destructive",
            destructive,
            372.0,
            GuideSpec::full(text13).with_pad(10.0, 0.0).with_radius(8.0),
        )
        .note(format!("{h28:.0} pt")),
        spec(
            "Disabled",
            disabled,
            372.0,
            GuideSpec::full(text13).with_pad(10.0, 0.0).with_radius(8.0),
        )
        .note("28 pt · muted pair"),
        spec(
            "Hover (pointer-injected)",
            hover,
            372.0,
            GuideSpec::full(text13).with_pad(10.0, 0.0).with_radius(8.0),
        )
        .note(format!("{h28:.0} pt")),
        spec(
            "Focus ring",
            focus,
            372.0,
            GuideSpec::full(text13).with_pad(10.0, 0.0).with_radius(8.0),
        )
        .note("2 pt focus ring · 8 pt radius"),
    ];
    let section_c = vec![
        spec(
            "Icon button",
            icon,
            372.0,
            GuideSpec::full("13 pt glyph")
                .with_pad(0.0, 0.0)
                .with_radius(8.0),
        )
        .note("28 × 28"),
        spec(
            "Button · primary",
            generic_primary,
            372.0,
            GuideSpec::full("12 pt")
                .with_pad(12.0, 8.0)
                .with_radius(8.0),
        )
        .note("theme radius 8"),
        spec(
            "Button · secondary",
            generic_secondary,
            372.0,
            GuideSpec::full("12 pt")
                .with_pad(12.0, 8.0)
                .with_radius(8.0),
        )
        .note("1 pt Border"),
    ];
    let split_guides = GuideSpec::height_only()
        .with_radius(7.0)
        .with_gap(0.0, 0.0, "")
        .with_callout(Callout::new(60.0, 4.0, "label 12.5 / 500", 0.0, -12.0));
    let section_d = vec![
        spec("Automations New · split", new_split, 760.0, split_guides)
            .note("24 pt box · one casing · 1 pt divider · 10/7 pt insets"),
        spec(
            "Review Commit · split",
            commit_split,
            760.0,
            GuideSpec::height_only()
                .with_radius(7.0)
                .with_callout(Callout::new(40.0, 4.0, "accent fill", 0.0, -18.0)),
        )
        .note("live Appearance accent · same geometry as Automations New"),
    ];
    let section_e = vec![spec(
        "Review Commit · disabled",
        commit_disabled,
        760.0,
        GuideSpec::height_only()
            .with_radius(7.0)
            .with_callout(Callout::new(40.0, 4.0, "same shape, dimmed", 0.0, -18.0)),
    )
    .note("reason is kept in the tooltip; the control does not resize")];

    page(
        app,
        "buttons",
        "Buttons",
        "Every button register in the app. Settings uses the compact 28 pt register; the large register is 32 pt. The two split controls are the real Automations New / Review Commit controls at their shared compact 24 pt box.",
        vec![
            section(app, "Settings button registers", "28 / 32 pt · 8 pt radius · 13 pt label", vec![row(section_a), row(section_b)]),
            section(app, "Generic Button", "theme spacing drives padding", vec![row(section_c)]),
            section(app, "Split controls", "real preview builders, not mocks", vec![row(section_d), row(section_e)]),
        ],
        app.theme.name,
    )
}

fn teammate(checked: bool, app: &AppContext) -> Box<dyn Element> {
    goble_ui::elements::TeamworkSwitch::new(checked)
        .with_label("Teamwork")
        .with_label_color(app.theme.color(if checked {
            ColorToken::Text
        } else {
            ColorToken::Muted
        }))
        .finish()
}

fn model_chip(app: &AppContext) -> Box<dyn Element> {
    let row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(
            Text::new("DeepSeek V4 Flash")
                .with_theme_color(ColorToken::Muted, app)
                .with_font_size(CONTEXT_PILL_LABEL_SIZE)
                .with_max_lines(1)
                .finish(),
        )
        .with_child(
            Icon::new("chevron-down")
                .with_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    ComposerButton::new(row)
        .with_height(CONTEXT_PILL_HEIGHT)
        .with_h_pad(8.0)
        .with_radius(6.0)
        .with_outline(false)
        .finish()
}

fn approval_chip(app: &AppContext, mode: ApprovalMode) -> Box<dyn Element> {
    ContextPill::new(mode.icon(), mode.display_label())
        .with_label_color(ColorToken::Text)
        .with_tooltip(format!(
            "Approval mode · {} · shift+tab to cycle",
            mode.display_description()
        ))
        .finish(app)
}

fn catalogue_controls(app: &AppContext) -> Box<dyn Element> {
    let toggle_off = SettingsToggle::new(false).finish();
    let toggle_on = SettingsToggle::new(true).finish();
    let toggle_hover = CursorHover::new(SettingsToggle::new(false).finish()).finish();
    let toggle_focus = SettingsToggle::new(true).with_focused(true).finish();
    let toggle_disabled = SettingsToggle::new(false).with_disabled(true).finish();
    let segmented = SettingsSegmented::new(["Queue", "Send immediately"])
        .with_selected(0)
        .finish();
    let segmented2 = SettingsSegmented::new(["Unified", "Split"])
        .with_selected(1)
        .finish();
    let key_chip = SettingsKeyChip::new(["⌘", "K"]).finish();
    let key_caps = ShortcutHint::new(&["⌘", "K"], "Command menu").caps(app);
    let key_caps2 = ShortcutHint::new(&["⇧", "⏎"], "New line").caps(app);
    let env = ContextPill::new("laptop", "Local")
        .with_tooltip("Where this turn runs")
        .finish(app);
    let project = ContextPill::new("folder", "goble")
        .with_tooltip("Project")
        .finish(app);
    let branch = ContextPill::new("branch", "feat/desktop-redesign")
        .with_tooltip("Git branch")
        .finish(app);
    let no_project = ContextPill::new("folder", "No Project")
        .with_tooltip("Project")
        .without_icon()
        .finish(app);
    let model = model_chip(app);
    let approval = approval_chip(app, ApprovalMode::Manual);

    let toggle_guides = GuideSpec::height_only()
        .with_radius(SETTINGS_TOGGLE_HEIGHT / 2.0)
        .with_callout(Callout::new(0.0, 0.0, "32 × 18", 0.0, 0.0));
    let s1 = row(vec![
        spec("Switch · off", toggle_off, 372.0, toggle_guides.clone())
            .note("32 × 18 · thumb 14, inset 2"),
        spec("Switch · on", toggle_on, 372.0, toggle_guides.clone()).note("live Appearance accent"),
        spec("Switch · hover", toggle_hover, 372.0, toggle_guides.clone())
            .note("track lifts a step"),
        spec("Switch · focus", toggle_focus, 372.0, toggle_guides.clone())
            .note("2 pt Focus ring, 2 pt gap"),
    ]);
    let s2 = row(vec![
        spec(
            "Switch · disabled",
            toggle_disabled,
            372.0,
            toggle_guides.clone(),
        )
        .note("refuses the press"),
        spec(
            "Segmented · 2 options",
            segmented,
            372.0,
            GuideSpec::height_only().with_radius(10.0),
        )
        .note("32 pt · 10 pt casing, 8 pt segment · 2 pt pad/gap"),
        spec(
            "Segmented · selected 2",
            segmented2,
            372.0,
            GuideSpec::height_only().with_radius(10.0),
        )
        .note("segment radius 8 · 2 pt gap"),
        spec(
            "Settings key label",
            key_chip,
            372.0,
            GuideSpec::height_only().with_callout(Callout::new(
                3.0,
                2.0,
                "plain 12 pt text",
                0.0,
                16.0,
            )),
        )
        .note("code: SETTINGS_KEY_CHIP_HEIGHT 24, but the current build draws plain muted text"),
    ]);
    let s3 = row(vec![
        spec(
            "Key chips · composer ShortcutHint",
            key_caps,
            372.0,
            GuideSpec::height_only().with_radius(5.0),
        )
        .note("one cap per key · 2 pt between caps · 4 pt to label"),
        spec(
            "Key chips · ⇧ ⏎",
            key_caps2,
            372.0,
            GuideSpec::full("11 pt"),
        )
        .note("glyph keys come from the icon set"),
        spec(
            "Teamwork · off",
            teammate(false, app),
            372.0,
            GuideSpec::height_only().with_radius(8.0).clone(),
        )
        .note("28 × 16 track · 13 pt label · 6 pt gap"),
        spec(
            "Teamwork · on",
            teammate(true, app),
            372.0,
            GuideSpec::height_only().with_radius(8.0),
        )
        .note("track 50% radius · live accent"),
    ]);
    let chip_guides = GuideSpec::height_only()
        .with_radius(6.0)
        .with_callout(Callout::new(8.0, 0.0, "h 24", 0.0, -14.0));
    let s4 = row(vec![
        spec(
            "Context chip · environment",
            env,
            372.0,
            chip_guides.clone(),
        )
        .note("icon 14 · label 13 · 8 pt gap"),
        spec(
            "Context chip · project",
            project,
            372.0,
            chip_guides.clone(),
        )
        .note("8 pt side inset"),
        spec("Context chip · branch", branch, 372.0, chip_guides.clone())
            .note("13 pt label · 4 pt chevron gap"),
        spec(
            "Context chip · no project",
            no_project,
            372.0,
            chip_guides.clone(),
        )
        .note("no leading glyph"),
    ]);
    let s5 = row(vec![
        spec(
            "Model chip",
            model,
            372.0,
            GuideSpec::height_only()
                .with_radius(6.0)
                .with_callout(Callout::new(8.0, 0.0, "h 24", 0.0, -14.0)),
        )
        .note("13 pt name · 12 pt effort · 6 pt gaps · 8 pt inset"),
        spec(
            "Approval chip",
            approval,
            372.0,
            GuideSpec::height_only().with_radius(6.0),
        )
        .note("Default · 13 pt label · 8 pt inset"),
    ]);

    page(
        app,
        "controls",
        "Controls, switches and chips",
        "The shared switch grammar, segmented control, key chips and the composer's context/model/approval chips. Hover is injected by moving the headless pointer onto the control.",
        vec![
            section(app, "Switches", "SettingsToggle + TeamworkSwitch share one painter", vec![s1, s2]),
            section(app, "Segmented + key chips", "key caps vs the Settings chord", vec![s3]),
            section(app, "Context chips", "real ContextPill on the composer surface", vec![s4, s5]),
        ],
        app.theme.name,
    )
}

fn title_editor(app: &AppContext) -> Box<dyn Element> {
    let input = TextInput::new()
        .with_value("Desktop redesign rollout")
        .with_placeholder("Conversation name")
        .with_focused(true)
        .with_select_all(true)
        .with_plain(true)
        .with_full_width(true)
        .with_line_scroll(true)
        .with_caret(0)
        .with_font_size(14.5)
        .with_font_weight(FontWeight::Regular)
        .finish();
    ConstrainedBox::new(
        Container::new(input)
            .with_padding(EdgeInsets::new(10.0, 1.5, 10.0, 0.0))
            .finish(),
    )
    .with_width(300.0)
    .finish()
}

fn caret_line(app: &AppContext) -> Box<dyn Element> {
    Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(1.0)
        .with_child(
            Text::new("New Agent")
                .with_font_size(14.5)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(caret_beam(app))
        .finish()
}

fn catalogue_inputs(app: &AppContext) -> Box<dyn Element> {
    let field = |value: &str| -> SettingsTextField {
        SettingsTextField::new()
            .with_value(value.to_string())
            .with_width(300.0)
    };
    let rest = field("/Users/ada/Projects/goble").finish();
    let focus = field("/Users/ada/Projects/goble")
        .with_focused(true)
        .finish();
    let error = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(6.0)
        .with_child(field("not a valid path").finish())
        .with_child(SettingsNotice::error("The folder does not exist or is not readable.").finish())
        .finish();
    let search_dense = SearchInput::new()
        .with_placeholder("Search")
        .with_compact(true)
        .with_icon(true)
        .finish();
    let search_sidebar = SearchInput::new()
        .with_placeholder("Search")
        .with_compact(true)
        .with_icon(false)
        .with_text_size(13.0)
        .with_corner_radius(app.theme.radius_px())
        .with_extra_height(4.2)
        .finish();
    let editor = ChatComposer::new()
        .with_value("Refactor the composer footer to use the shared control grammar.")
        .with_placeholder("Ask anything…")
        .with_model_label("DeepSeek V4 Flash")
        .with_dir_label("goble")
        .with_branch_label("feat/desktop-redesign")
        .with_approval_mode(ApprovalMode::Manual)
        .finish();
    let title = title_editor(app);
    let caret = caret_line(app);

    let field_guides = GuideSpec::height_only()
        .with_radius(SETTINGS_CONTROL_RADIUS)
        .with_callout(Callout::new(0.0, 0.0, "h 32", 0.0, -18.0));
    let s1 = row(vec![
        spec("Text field · rest", rest, 372.0, field_guides.clone())
            .note("32 pt · radius 8 · inset 10 · value 13 pt"),
        spec("Text field · focus", focus, 372.0, field_guides.clone())
            .note("1 pt Focus border + caret"),
        spec("Text field · error", error, 372.0, GuideSpec::height_only())
            .note("no error border on the field: validation is a SettingsNotice"),
        spec(
            "Search · default",
            search_dense,
            372.0,
            field_guides.clone(),
        )
        .note("SearchInput default: square box, magnifier, compact 32 pt"),
    ]);
    let s2 = row(vec![
        spec(
            "Search · sidebar",
            search_sidebar,
            372.0,
            field_guides.clone(),
        )
        .note("13 pt · theme radius 8 · extra height 4.2 · no glyph"),
        spec(
            "Caret",
            caret,
            372.0,
            GuideSpec::height_only().with_callout(Callout::new(0.0, 0.0, "1 × 16", 0.0, -18.0)),
        )
        .note("CARET_WIDTH 1 · CARET_HEIGHT 16 · Focus token"),
        spec(
            "Inline title editor",
            title,
            372.0,
            GuideSpec::height_only()
                .with_radius(8.0)
                .with_callout(Callout::new(0.0, 0.0, "h 26", 0.0, -18.0)),
        )
        .note("14.5 pt / 400 · 10 pt side inset · one scrolling line"),
        spec(
            "Title editor · caret",
            {
                let input = TextInput::new()
                    .with_value("Desktop redesign")
                    .with_focused(true)
                    .with_plain(true)
                    .with_full_width(true)
                    .with_line_scroll(true)
                    .with_caret(8)
                    .with_font_size(14.5)
                    .with_font_weight(FontWeight::Regular)
                    .finish();
                ConstrainedBox::new(input).with_width(260.0).finish()
            },
            372.0,
            GuideSpec::height_only(),
        )
        .note("selection only on entry; arrow keys scroll the one line"),
    ]);
    let editor_guides = GuideSpec::height_only()
        .with_radius(COMPOSER_CARD_RADIUS)
        .with_callout(Callout::new(8.0, 8.0, "card radius 26", 0.0, -18.0))
        .with_callout(Callout::new(8.0, 30.0, "input radius 20", 0.0, -10.0));
    let s3 = row(vec![spec("Composer editor", editor, 900.0, editor_guides)
        .note(
            "card inset 6 · input radius 20 · footer 32 · editor min 24 · real ChatComposer",
        )]);

    page(
        app,
        "inputs",
        "Inputs and editors",
        "Settings fields, the sidebar search, the composer card and the inline title editor. The error state is the real validation surface: SettingsTextField has no error border, so the page pairs it with a SettingsNotice.",
        vec![
            section(app, "Fields and search", "32 pt control register", vec![s1, s2]),
            section(app, "Composer", "the live rich input", vec![s3]),
        ],
        app.theme.name,
    )
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../")
        .join(OUT_DIR);
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let only: Option<String> = std::env::args().nth(1);
    if only.as_deref() == Some("chat") {
        return chat::generate(&assets);
    }
    for (theme_name, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let sheets: [(&str, fn(&AppContext) -> Box<dyn Element>); 6] = [
            ("buttons", catalogue_buttons),
            ("controls", catalogue_controls),
            ("inputs", catalogue_inputs),
            ("menus", catalogue_menus),
            ("cards", catalogue_cards),
            ("tabs", catalogue_tabs),
        ];
        for (name, build) in sheets {
            if only.as_deref().is_some_and(|only| only != name) {
                continue;
            }
            let root = build(&app);
            let path = out_dir.join(format!("{name}-{theme_name}.png"));
            render_sheet(&assets, &app, root, SHEET_WIDTH, &path)?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Menus and popovers
// ---------------------------------------------------------------------------

fn menu_states() -> Box<dyn Element> {
    let trigger = SettingsButton::new("Actions").finish();
    let items = vec![
        PopupMenuItem::new("Recent").as_header(),
        PopupMenuItem::new("Open file")
            .with_icon("file")
            .with_shortcut("⌘ O"),
        PopupMenuItem::new("Rename").with_icon("edit"),
        PopupMenuItem::new("Pin session")
            .with_icon("pin-outline")
            .selected(),
        PopupMenuItem::new("Archive session")
            .with_icon("archive")
            .disabled(),
        PopupMenuItem::new("Move to project")
            .with_icon("folder")
            .with_separator_before(),
    ];
    let open = Rc::new(RefCell::new(true));
    let menu = PopupMenu::new(trigger, items)
        .with_open(open)
        .with_position(PopupMenuPosition::Below)
        .finish();
    // Pointer over the third row (header, then Open file at 25 pt, then Rename).
    CursorAt::new(menu, vec2f(52.0, 34.0 + 8.0 + 25.0 + 2.0 + 12.5)).finish()
}

fn menu_submenu() -> Box<dyn Element> {
    let trigger = SettingsButton::new("Open with…").finish();
    let items = vec![
        PopupMenuItem::new("Open with")
            .with_icon("folder")
            .with_children(vec![
                PopupMenuItem::new("Goble").with_icon("message-chat-square"),
                PopupMenuItem::new("Default editor").with_icon("edit"),
                PopupMenuItem::new("Finder").with_icon("folder-open"),
            ]),
        PopupMenuItem::new("Copy path").with_icon("copy"),
    ];
    let open = Rc::new(RefCell::new(true));
    PopupMenu::new(trigger, items)
        .with_open(open)
        .with_position(PopupMenuPosition::Below)
        .with_submenu_state(
            Rc::new(RefCell::new(Some(0))),
            Rc::new(RefCell::new(0)),
            Rc::new(Cell::new(false)),
        )
        .finish()
}

fn model_popover(app: &AppContext) -> Box<dyn Element> {
    use goble_ui::ModelTrayModel;

    let harnesses = vec![
        goble_ui::ModelTrayHarness::new("deepseek", "DeepSeek").with_models(vec![
            ModelTrayModel::new("deepseek-flash", "DeepSeek V4 Flash")
                .with_thinking(vec!["off".into(), "high".into()]),
            ModelTrayModel::new("deepseek-pro", "DeepSeek V4 Pro")
                .with_thinking(vec!["off".into(), "high".into()]),
        ]),
        goble_ui::ModelTrayHarness::new("anthropic", "Anthropic").with_models(vec![
            ModelTrayModel::new("claude-sonnet", "Claude Sonnet 4.5")
                .with_thinking(vec!["low".into(), "high".into()]),
        ]),
    ];
    let open = Rc::new(RefCell::new(true));
    let tray = goble_ui::ModelTrayState::default();
    goble_ui::ComposerModelTray::new(harnesses, Rc::new(RefCell::new(tray)), open)
        .with_current("deepseek-flash", "high")
        .popup(model_chip(app))
}

fn approval_popover(app: &AppContext) -> Box<dyn Element> {
    let open = Rc::new(RefCell::new(true));
    let items = ApprovalMode::DISPLAY_ORDER
        .iter()
        .map(|option| {
            let mut item = PopupMenuItem::new(option.display_label())
                .with_icon(option.icon())
                .with_description(option.display_description());
            if *option == ApprovalMode::Manual {
                item = item.selected();
            }
            item
        })
        .collect();
    ContextPill::new(
        ApprovalMode::Manual.icon(),
        ApprovalMode::Manual.display_label(),
    )
    .with_label_color(ColorToken::Text)
    .with_menu(items, open, |_| {})
    .finish(app)
}

fn catalogue_menus(app: &AppContext) -> Box<dyn Element> {
    let menu = menu_states();
    let submenu = menu_submenu();
    let model = model_popover(app);
    let approval = approval_popover(app);

    let panel_callouts = GuideSpec::default()
        .with_callout(Callout::new(8.0, 34.0, "panel pad 8", 0.0, 10.0))
        .with_callout(Callout::new(8.0, 42.0, "row 25", 0.0, 25.0))
        .with_callout(Callout::new(8.0, 67.0, "gap 2", 0.0, 8.0))
        .with_callout(Callout::new(58.0, 55.0, "12.5 pt / 500", 0.0, -12.0))
        .with_callout(Callout::new(58.0, 82.0, "section 11 pt", 0.0, -12.0))
        .with_callout(Callout::new(300.0, 34.0, "r 12", 18.0, 0.0));
    let menu_guides = GuideSpec {
        width: true,
        width_below: true,
        height: true,
        ..panel_callouts
    };
    let submenu_guides = GuideSpec {
        width: true,
        width_below: true,
        height: true,
        callouts: vec![
            Callout::new(8.0, 34.0, "submenu 12 pt casing", 0.0, 10.0),
            Callout::new(8.0, 58.0, "row 25", 0.0, 25.0),
        ],
        ..GuideSpec::default()
    };
    let model_guides = GuideSpec {
        width: true,
        width_below: true,
        height: true,
        callouts: vec![
            Callout::new(8.0, 70.0, "popover 344 pt wide", 0.0, -12.0),
            Callout::new(300.0, 70.0, "r 12", 18.0, 0.0),
            Callout::new(8.0, 100.0, "row 30 · pad 8", 0.0, 12.0),
        ],
        ..GuideSpec::default()
    };
    let approval_guides = GuideSpec {
        width: true,
        width_below: true,
        height: true,
        callouts: vec![
            Callout::new(8.0, 50.0, "popover casing", 0.0, -12.0),
            Callout::new(300.0, 50.0, "r 12", 18.0, 0.0),
            Callout::new(8.0, 80.0, "row 44 · icon + 2 lines", 0.0, 12.0),
        ],
        ..GuideSpec::default()
    };

    let s1 = row(vec![
        spec("Menu · item states", menu, 560.0, menu_guides)
            .painted_bounds(true)
            .bottom_reserve(360.0)
            .note("rest / hover / selected / disabled / section header / separator / key chip"),
        spec("Menu · hover submenu", submenu, 760.0, submenu_guides)
            .painted_bounds(true)
            .bottom_reserve(190.0)
            .note("flyout opens beside the hovered row; parent + child share the casing scale"),
    ]);
    let s2 = row(vec![
        spec("Model popover", model, 560.0, model_guides)
            .painted_bounds(true)
            .headroom(520.0)
            .left_pad(440.0)
            .bottom_reserve(80.0)
            .note("provider sections + Effort section + check; 14/12 type, 30 pt rows"),
        spec("Approval popover", approval, 560.0, approval_guides)
            .painted_bounds(true)
            .headroom(340.0)
            .bottom_reserve(50.0)
            .note("four modes · row icon + label + description · check on the current mode"),
    ]);

    page(
        app,
        "menus",
        "Menus and popovers",
        "The shared popover grammar from elements/popover.rs: 12 pt casing, 1 pt border, 8 pt inset, 25/30/44 pt rows, 6–8 pt row radius, 12.5/14 pt labels. Hover is injected on the row that owns the flyout.",
        vec![
            section(app, "Popup menu", "one casing, rows are the hit targets", vec![s1]),
            section(app, "Anchored popovers", "model + approval, opened above their triggers", vec![s2]),
        ],
        app.theme.name,
    )
}

// ---------------------------------------------------------------------------
// Cards and rows
// ---------------------------------------------------------------------------

fn settings_card(app: &AppContext) -> Box<dyn Element> {
    let theme_row = SettingsRow::new(
        app,
        "Theme",
        "Follow the system or force a light/dark base.",
    )
    .with_control(
        SettingsSelect::new(["System", "Dark", "Light"])
            .with_selected(0)
            .with_width(160.0)
            .finish(),
    )
    .finish();
    let telemetry_row = SettingsRow::new(
        app,
        "Send anonymous usage",
        "No prompts, code or file contents leave the machine.",
    )
    .with_control(SettingsToggle::new(true).finish())
    .finish();
    let section = SettingsSection::new("General")
        .with_description("This is the section card every Settings page composes.")
        .with_row(theme_row)
        .with_row(telemetry_row)
        .finish();
    ConstrainedBox::new(section).with_width(720.0).finish()
}

fn changed_files_card_for(app: &AppContext) -> Box<dyn Element> {
    let files = ChangedFiles {
        files: vec![
            ChangedFile {
                path: "crates/goble-ui/src/elements/context_pill.rs".into(),
                added: 24,
                removed: 6,
                status: 'M',
            },
            ChangedFile {
                path: "apps/desktop/src/ui/side_tabs.rs".into(),
                added: 58,
                removed: 0,
                status: 'A',
            },
        ],
    };
    let card = goble_ui::build_changed_files_card(
        app,
        &files,
        Rc::new(RefCell::new(true)),
        Rc::new(RefCell::new(|| {})),
        Rc::new(RefCell::new(|_| {})),
    );
    ConstrainedBox::new(card).with_width(720.0).finish()
}

fn artifact_card_for(app: &AppContext) -> Box<dyn Element> {
    let artifact = ChatArtifact::new(
        "/workspace/.goble/release-notes.md",
        "Release notes",
        "The desktop redesign lands the shared control grammar across Settings, the composer and the side panel. The catalog now names every measured value.",
    );
    let card = goble_ui::build_artifact_card(app, &artifact, Rc::new(RefCell::new(|_| {})));
    ConstrainedBox::new(card).with_width(720.0).finish()
}

fn plan_card_for(app: &AppContext) -> Box<dyn Element> {
    let plan = ChatPlan {
        key: "plan-catalog".into(),
        title: "Fsd V15 V2 Blueprint".into(),
        description: "Complete English technical blueprint for FSD-v15 Architecture (Driving Policy V2 Dual-System VLA + Reality View V2), including the distant drone cam pose and the RunPod cost estimate.".into(),
        steps: vec![
            PlanStep::done("Record the plan"),
            PlanStep::in_progress("Render the card"),
            PlanStep::pending("Cover it with tests"),
        ],
    };
    let card = goble_ui::elements::chat_message_bubble::build_plan_card(
        app,
        &plan,
        Rc::new(RefCell::new(|_| {})),
    );
    ConstrainedBox::new(card).with_width(720.0).finish()
}

fn tool_bubble(app: &AppContext, running: bool) -> Box<dyn Element> {
    let call = ToolCall {
        id: "call-catalog".into(),
        name: "run_command".into(),
        arguments: r#"{"command":"cargo test -p goble-ui"}"#.into(),
        status: if running {
            ToolCallStatus::Running
        } else {
            ToolCallStatus::Finished
        },
        result: (!running).then(|| "test result: ok. 214 passed".to_string()),
        diff: None,
        auto_approved_sensitive: false,
    };
    let bubble = ChatMessageBubble::new(ChatRole::Assistant, vec![])
        .with_tool_calls(vec![call])
        .with_turn_running(running)
        .with_animations(false)
        .finish();
    let _ = app;
    ConstrainedBox::new(bubble).with_width(720.0).finish()
}

fn empty_state(app: &AppContext) -> Box<dyn Element> {
    Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_main_axis_alignment(MainAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                Icon::new("message-plus-square")
                    .with_size(26.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Text::new("No customizations yet")
                    .with_font_size(15.0)
                    .with_weight(FontWeight::SemiBold)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Text::new("Add one from a template or build it yourself.")
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish(),
    )
    .with_padding(EdgeInsets::new(24.0, 30.0, 24.0, 30.0))
    .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(12.0)
    .finish()
}

fn catalogue_cards(app: &AppContext) -> Box<dyn Element> {
    let settings = settings_card(app);
    let changed = changed_files_card_for(app);
    let artifact = artifact_card_for(app);
    let plan = plan_card_for(app);
    let running = tool_bubble(app, true);
    let finished = tool_bubble(app, false);
    let empty = empty_state(app);

    let settings_guides = GuideSpec {
        width: true,
        height: true,
        radius: Some(12.0),
        ..GuideSpec::default()
    };
    let changed_guides = GuideSpec {
        width: true,
        height: true,
        radius: Some(12.0),
        ..GuideSpec::default()
    };
    let artifact_guides = GuideSpec {
        width: true,
        height: true,
        radius: Some(12.0),
        ..GuideSpec::default()
    };
    let plan_guides = GuideSpec {
        width: true,
        height: true,
        radius: Some(12.0),
        ..GuideSpec::default()
    };
    let tool_guides = GuideSpec {
        width: true,
        height: true,
        ..GuideSpec::default()
    };

    let s1 = row(vec![
        spec("Settings section + rows", settings, 760.0, settings_guides)
            .note("group card 12 · heading 16/600 · rows 16×12 · hint 12 · control gap 32"),
        spec("Empty state", empty, 760.0, GuideSpec::default())
            .note("page-composed from Text + Icon; no shared EmptyState primitive"),
    ]);
    let s2 = row(vec![
        spec("Changed files · expanded", changed, 760.0, changed_guides)
            .note("header 14/500 · rows 13 · counts right · Review action"),
        spec("Artifact card", artifact, 760.0, artifact_guides)
            .note("title 14/500 · preview 13 · icon 16 · 8 pt gap · 3-line clamp"),
    ]);
    let s3 = row(vec![
        spec("Plan card", plan, 760.0, plan_guides)
            .note("one 12 pt card · title + paragraph share one text column"),
        spec(
            "Tool rows",
            Flex::column()
                .with_spacing(10.0)
                .with_child(running)
                .with_child(finished)
                .finish(),
            760.0,
            tool_guides,
        )
        .note("running tool row above, completed below · same 14/24 type"),
    ]);

    page(
        app,
        "cards",
        "Cards and rows",
        "The Settings group card, the end-of-turn changed-files / artifact / plan cards, a running and a completed tool row, and the empty state. Each card is built by its production builder; empty state is page-composed from the same Text/Icon primitives.",
        vec![
            section(app, "Settings", "section + row anatomy", vec![s1]),
            section(app, "End-of-turn cards", "changed files, artifact, plan", vec![s2, s3]),
        ],
        app.theme.name,
    )
}

// ---------------------------------------------------------------------------
// Tabs and strips
// ---------------------------------------------------------------------------

fn sidebar_session(
    title: &str,
    time: &str,
    selected: bool,
    hovered: bool,
    status: ConversationStatus,
) -> Box<dyn Element> {
    ConstrainedBox::new(
        SidebarSessionRow::new(title, title, time)
            .with_status(status)
            .with_selected(selected)
            .with_hovered(hovered)
            .with_viewport_height(600.0)
            .with_on_quick_pin(|| {})
            .with_on_quick_archive(|| {})
            .with_ui(Rc::new(RefCell::new(AgentCardUi::default())))
            .finish(),
    )
    .with_width(300.0)
    .finish()
}

fn sidebar_group() -> Box<dyn Element> {
    ConstrainedBox::new(
        SidebarGroupRow::new("goble", true)
            .with_active(false)
            .with_ui(Rc::new(RefCell::new(SidebarGroupUi::default())))
            .with_viewport_height(600.0)
            .with_menu_items(vec![
                goble_ui::elements::conversation_list_item::SidebarMenuItem::new(
                    "Rename",
                    "edit",
                    || {},
                ),
            ])
            .with_on_create_session(|| {})
            .finish(),
    )
    .with_width(300.0)
    .finish()
}

fn settings_nav(app: &AppContext) -> Box<dyn Element> {
    let nav = SettingsNav::new(vec![
        SettingsNavGroup::new("").with_items([
            SettingsNavItem::new("General"),
            SettingsNavItem::new("Appearance"),
        ]),
        SettingsNavGroup::new("Models & agents").with_items([
            SettingsNavItem::new("Providers"),
            SettingsNavItem::new("Shortcuts"),
        ]),
    ])
    .with_selected(1)
    .with_search("")
    .finish();
    let _ = app;
    ConstrainedBox::new(nav)
        .with_width(220.0)
        .with_height(240.0)
        .finish()
}

fn tab_plus() -> Box<dyn Element> {
    TopbarButton::new(
        Icon::new("plus")
            .with_size(14.0)
            .with_theme_color(ColorToken::Text, &AppContext::default())
            .finish(),
    )
    .with_size(28.0)
    .with_corner_radius(7.0)
    .finish()
}

fn catalogue_tabs(app: &AppContext) -> Box<dyn Element> {
    let chip = |kind, selected, closeable| {
        goble_app::ui::chrome::build_side_tab_chip_preview(app, kind, None, selected, closeable)
    };
    let rest = chip(goble_app::state::SideTabKind::Terminal, false, true);
    let selected = chip(goble_app::state::SideTabKind::Review, true, true);
    let hover = CursorHover::new(chip(goble_app::state::SideTabKind::Files, false, true)).finish();
    let agent = chip(goble_app::state::SideTabKind::Agent, false, true);
    let strip = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(4.0)
        .with_child(rest)
        .with_child(selected)
        .with_child(chip(goble_app::state::SideTabKind::Files, false, true))
        .with_child(agent)
        .with_child(tab_plus())
        .finish();
    let tab_bar = TabBar::new(
        vec![
            Tab::new("Terminal", false),
            Tab::new("Side Question", true),
            Tab::new("Review", false),
        ],
        1,
        app,
    )
    .finish();

    let chip_guides = GuideSpec::height_only()
        .with_radius(13.0)
        .with_callout(Callout::new(8.0, 0.0, "h 25", 0.0, -14.0));
    let s1 = row(vec![
        spec(
            "Side tab · rest",
            chip(goble_app::state::SideTabKind::Terminal, false, true),
            372.0,
            chip_guides.clone(),
        )
        .note("14 pt icon · 12.5/500 label · 8 pt pad · 6 pt icon gap"),
        spec(
            "Side tab · selected",
            chip(goble_app::state::SideTabKind::Review, true, true),
            372.0,
            chip_guides.clone(),
        )
        .note("Selected fill · label 12.5/500 · pill radius h/2"),
        spec(
            "Side tab · hover + close",
            hover,
            372.0,
            chip_guides.clone(),
        )
        .note("hover reveals the 14 pt x; it overlays the trailing label"),
        spec(
            "Side tab · agent",
            chip(goble_app::state::SideTabKind::Agent, false, true),
            372.0,
            chip_guides.clone(),
        )
        .note("strip gap 4 · chip natural width 16 + 14 + 6 + label"),
    ]);
    let s2 = row(vec![
        spec(
            "Add tab · +",
            tab_plus(),
            372.0,
            GuideSpec::height_only().with_radius(7.0),
        )
        .note("28 × 28 · radius 7 · 14 pt glyph"),
        spec("Tab strip", strip, 760.0, GuideSpec::default())
            .note("real SideTabChip elements in the app strip order; + follows the last tab"),
        spec("Generic TabBar", tab_bar, 440.0, GuideSpec::default())
            .note("goble-ui TabBar: underline-style tabs used by page surfaces"),
    ]);
    let s3 = row(vec![
        spec(
            "Sidebar · conversation",
            sidebar_session(
                "Desktop redesign",
                "2m",
                false,
                false,
                ConversationStatus::Default,
            ),
            372.0,
            GuideSpec::height_only(),
        )
        .note("leading harness mark 16 · title 14 · 12 pt content inset"),
        spec(
            "Sidebar · selected",
            sidebar_session(
                "Component catalog",
                "now",
                true,
                false,
                ConversationStatus::Running,
            ),
            372.0,
            GuideSpec::height_only(),
        )
        .note("Selected fill · running status badge"),
        spec(
            "Sidebar · hover",
            sidebar_session(
                "Settings polish",
                "1h",
                false,
                true,
                ConversationStatus::Waiting,
            ),
            372.0,
            GuideSpec::height_only(),
        )
        .note("hover strip: More / Archive / Pin"),
        spec(
            "Sidebar · project row",
            sidebar_group(),
            372.0,
            GuideSpec::height_only(),
        )
        .note("folder + chevron · label 13/500 · hover actions"),
    ]);
    let s4 = row(vec![spec(
        "Settings rail",
        settings_nav(app),
        372.0,
        GuideSpec::height_only(),
    )
    .note(
        "200 pt rail · 32 pt rows · 8 pt inset · 2 pt gap · selected 14/500",
    )]);

    page(
        app,
        "tabs",
        "Tabs, strips and sidebar rows",
        "The side-panel chip strip (real SideTabChip), the generic TabBar, and the sidebar conversation / project rows. The chip is a fixed 28 pt tall (TAB_CHIP_HEIGHT), centred in the chrome strip's 30 pt row.",
        vec![
            section(app, "Side-panel tab strip", "chip states + add control", vec![s1, s2]),
            section(app, "Sidebar rows", "conversation / selected / hover / project", vec![s3]),
            section(app, "Settings rail", "the same row register in Settings", vec![s4]),
        ],
        app.theme.name,
    )
}
