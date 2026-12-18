use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::interactive::{handle_mouse_event, InteractiveState};
use crate::elements::{
    AppContext, EdgeInsets, Element, EventContext, LayoutContext, PaintContext, Point,
    SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::theme::ColorToken;

/// A row of a list or a tree: it highlights under the pointer, marks itself
/// selected, and reports a click.
///
/// The highlight is read from the frame's cursor while painting, so a row of a
/// tree the app rebuilds every frame needs no host-owned hover flag — any number
/// of rows highlight, however the tree changes between frames. Use
/// [`HoverButton`](crate::elements::HoverButton) instead when the *layout*
/// depends on hover (a control that exists only while hovered); this row is for
/// surfaces where only the paint does.
///
/// A row can also *report* its hover, through [`Self::with_hover_key`], for the
/// hosts whose row's own children are coloured by it: those are built before the
/// paint that decides hover, so they need the app to remember it between frames.
pub struct HoverRow {
    content: Box<dyn Element>,
    selected: bool,
    padding: EdgeInsets,
    corner_radius: f32,
    /// The token the pointer's hover band paints. Defaults to
    /// [`ColorToken::Hover`]; a menu row over the raised menu surface passes
    /// [`ColorToken::Selected`] instead, because the plain hover fill and the
    /// raised surface resolve to the same colour there (DSH's menu rows fill
    /// with their interactive-hover step, which is visible on the card).
    hover_token: ColorToken,
    /// An explicit hover fill, used when the hover must be a shift of a
    /// custom surface (the accent Update pill) rather than a theme token.
    hover_color: Option<crate::color::ColorU>,
    /// The room the hover band takes around the row's own bounds, without
    /// changing what the row measures or where its content sits. A tool row
    /// uses it so its hover reads as a card around the words rather than a
    /// band clipped to the text's box.
    hover_inset: EdgeInsets,
    /// Whether the row paints its hover band. A row whose own content changes
    /// under the pointer (a tool row that shows its arrow, say) turns the band
    /// off and carries the hover in its content instead.
    hover_highlight: bool,
    /// A one-pixel border drawn while the pointer is over the row, instead of
    /// (or in addition to) the fill band. The running-work popover uses it so
    /// its hover is a bordered card around the row, not a fill band.
    hover_border: Option<ColorToken>,
    /// Whether the selected row paints its `Selected` band. A sidebar/list row
    /// can drop the grey hover band while keeping the selected fill, so the
    /// pointer only shifts the row's ink and selection still reads.
    selected_highlight: bool,
    /// Take the full width the parent offers (a topbar title pill). The hover
    /// band then spans the slot instead of hugging the text.
    fill_width: bool,
    /// Round only the top corners of the hover band (a card header).
    top_rounded_only: bool,
    /// The app's own cell the row names itself in while the pointer is over it,
    /// and the key it writes there. See [`Self::with_hover_key`].
    hover_key: Option<(Rc<RefCell<Option<String>>>, String)>,
    on_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// The row's own answer to a double click, when it has one: a row that opens
    /// on a click closes again on the second one.
    on_double_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    state: InteractiveState,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl HoverRow {
    pub fn new(content: Box<dyn Element>) -> Self {
        Self {
            content,
            selected: false,
            padding: EdgeInsets::uniform(0.0),
            corner_radius: 0.0,
            hover_token: ColorToken::Hover,
            hover_color: None,
            hover_inset: EdgeInsets::uniform(0.0),
            hover_highlight: true,
            hover_border: None,
            selected_highlight: true,
            fill_width: false,
            top_rounded_only: false,
            hover_key: None,
            on_click: None,
            on_double_click: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    /// Draw the selected background instead of the hover one.
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn with_padding(mut self, padding: EdgeInsets) -> Self {
        self.padding = padding;
        self
    }

    /// Round the highlight's corners. The default band is square, which is what
    /// a row of a list inside a flat surface draws; the project explorer passes
    /// the reference tool's 4pt so the highlight reads as the row's own shape
    /// rather than a slice of the panel.
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Paint the pointer's hover band with `token` instead of
    /// [`ColorToken::Hover`]. A menu row on the raised menu surface uses
    /// [`ColorToken::Selected`]: the plain hover fill resolves to the same
    /// colour as that surface, so the row would show no band at all (DSH's menu
    /// rows fill with their visible interactive-hover step).
    pub fn with_hover_token(mut self, token: ColorToken) -> Self {
        self.hover_token = token;
        self
    }

    /// Grow the hover band `inset` beyond the row's own bounds without moving
    /// its content. The radius rounds the grown band, so the highlight reads as
    /// the card the row becomes under the pointer.
    pub fn with_hover_inset(mut self, inset: EdgeInsets) -> Self {
        self.hover_inset = inset;
        self
    }

    /// Round the hover band's top corners only; the bottom edge stays square.
    pub fn with_top_rounded_hover(mut self) -> Self {
        self.top_rounded_only = true;
        self
    }

    pub fn with_hover_color(mut self, color: crate::color::ColorU) -> Self {
        self.hover_color = Some(color);
        self
    }

    pub fn with_fill_width(mut self) -> Self {
        self.fill_width = true;
        self
    }

    /// Keep the row's hover out of its paint: no hover band and no selected
    /// fill. The row still reports its hover through [`Self::with_hover_key`],
    /// which is what a row whose content itself answers the pointer needs.
    pub fn with_quiet_hover(mut self) -> Self {
        self.hover_highlight = false;
        self.selected_highlight = false;
        self
    }

    /// Drop only the pointer's grey band: a selected row still paints its
    /// `Selected` fill. The rows that answer the pointer by brightening their
    /// own ink pass this so selection remains the one filled state.
    pub fn without_hover_band(mut self) -> Self {
        self.hover_highlight = false;
        self
    }

    /// Draw a one-pixel border in `token` while the pointer is over the row.
    /// The border follows the row's padding, radius and hover inset, so it
    /// reads as the row's own outline rather than a second card. It is usually
    /// paired with [`Self::with_quiet_hover`], which keeps the fill band off.
    pub fn with_hover_border(mut self, token: ColorToken) -> Self {
        self.hover_border = Some(token);
        self
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Answer a double click over the row, for the rows whose click opens
    /// something that the second press closes again.
    pub fn with_on_double_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_double_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Report the row under the pointer into the app's own cell, named `key`.
    ///
    /// For a host whose row is styled by hover (its chevron, icon and label in
    /// the row's own colour): the tree is rebuilt every frame, so those children
    /// are built in `layout` — before the `paint` that is where hover is known.
    /// The app passes one shared cell and a key per row, reads it while building
    /// the next frame's rows, and so styles the row the pointer was over. Pass
    /// the app's own cell, not an element-owned one, or the frame-to-frame
    /// memory is lost with the element.
    ///
    /// A row the pointer has left clears its own key, so the cell never keeps a
    /// row highlighted after the pointer has gone. The styling lags hover by one
    /// frame, which a pointer move covers: the move already asks for the frame
    /// that applies it.
    pub fn with_hover_key(
        mut self,
        cell: Rc<RefCell<Option<String>>>,
        key: impl Into<String>,
    ) -> Self {
        self.hover_key = Some((cell, key.into()));
        self
    }
}

/// The row's bounds grown by `inset` on each side, for the hover band only.
fn hover_bounds(bounds: RectF, inset: EdgeInsets) -> RectF {
    rectf(
        bounds.min_x() - inset.left,
        bounds.min_y() - inset.top,
        bounds.width() + inset.left + inset.right,
        bounds.height() + inset.top + inset.bottom,
    )
}

impl Element for HoverRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let horizontal = self.padding.left + self.padding.right;
        let vertical = self.padding.top + self.padding.bottom;
        let inner = SizeConstraint::new(
            vec2f(
                (constraint.min.x - horizontal).max(0.0),
                (constraint.min.y - vertical).max(0.0),
            ),
            vec2f(
                (constraint.max.x - horizontal).max(0.0),
                (constraint.max.y - vertical).max(0.0),
            ),
        );
        let content = self.content.layout(inner, ctx, app);
        let mut width = content.x + horizontal;
        if self.fill_width && constraint.max.x.is_finite() {
            width = width.max(constraint.max.x);
        }
        let size = vec2f(width, content.y + vertical);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let bounds = self
            .bounds()
            .map(|bounds| hover_bounds(bounds, self.hover_inset));
        let hovered = bounds.is_some_and(|bounds| ctx.hovered(bounds));
        if let Some((cell, key)) = &self.hover_key {
            let mut cell = cell.borrow_mut();
            if hovered {
                *cell = Some(key.clone());
            } else if cell.as_deref() == Some(key.as_str()) {
                *cell = None;
            }
        }
        if let Some(bounds) = bounds {
            let background = if self.selected && self.selected_highlight {
                Some(ColorToken::Selected)
            } else if hovered && self.hover_highlight {
                Some(self.hover_token)
            } else {
                None
            };
            if let Some(token) = background {
                if let Some(renderer) = ctx.renderer.as_mut() {
                    let color = self.hover_color.unwrap_or_else(|| app.theme.color(token));
                    if self.corner_radius > 0.0 {
                        renderer.fill_rounded_rect(bounds, color, self.corner_radius);
                        if self.top_rounded_only {
                            // Square the bottom corners back off.
                            renderer.fill_rect(
                                crate::geometry::rectf(
                                    bounds.min_x(),
                                    bounds.max_y() - self.corner_radius,
                                    bounds.width(),
                                    self.corner_radius,
                                ),
                                color,
                            );
                        }
                    } else {
                        renderer.fill_rect(bounds, color);
                    }
                }
            }
        }
        if let (true, Some(token), Some(bounds)) = (hovered, self.hover_border, bounds) {
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.stroke_rect(bounds, app.theme.color(token), 1.0, self.corner_radius);
            }
        }
        self.content.paint(
            vec2f(origin.x + self.padding.left, origin.y + self.padding.top),
            ctx,
            app,
        );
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
        // A control the row carries — a close button on the right end, say —
        // takes the press before the row does, so pressing it does not also
        // activate the row underneath. Rows without controls see no change:
        // their content never consumes an event.
        if self.content.dispatch_event(event, ctx, app) {
            return true;
        }
        let bounds = match self.bounds() {
            Some(bounds) => bounds,
            None => return false,
        };
        // The double click is the row's own gesture and is answered before the
        // click cycle: the release that completed the second press already ran
        // `on_click`, so a row whose click opened something closes here. A row
        // with no gesture of its own leaves it to the block it sits in.
        if let DispatchedEvent::MouseDoubleClick { position, button } = event {
            if *button == crate::event::BUTTON_PRIMARY
                && crate::elements::interactive::contains(bounds, *position)
            {
                if let Some(cb) = self.on_double_click.as_ref() {
                    (cb.borrow_mut())();
                    return true;
                }
            }
        }
        let cb = self.on_click.clone();
        let mut on_click = move || {
            if let Some(cb) = cb.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut on_click)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::ColorU;
    use crate::elements::Text;
    use crate::geometry::{rectf, vec2f, RectF};
    use crate::render::{RenderCommand, Renderer};

    fn row(child: Box<dyn Element>) -> HoverRow {
        HoverRow::new(child).with_padding(EdgeInsets::new(4.0, 4.0, 4.0, 4.0))
    }

    /// Lay the row out at the pointer's origin and paint it, returning the band
    /// it occupies.
    fn paint(row: &mut HoverRow, ctx: &mut PaintContext, app: &AppContext) -> RectF {
        let size = row.layout(
            SizeConstraint::loose(vec2f(200.0, 40.0)),
            &mut LayoutContext::default(),
            app,
        );
        row.paint(vec2f(0.0, 0.0), ctx, app);
        rectf(0.0, 0.0, size.x, size.y)
    }

    /// The highlight is decided while painting: the row draws a background band
    /// only while the pointer is over it, which is what lets a row of a
    /// per-frame-rebuilt tree highlight without any host-owned hover flag.
    #[test]
    fn the_hover_highlight_is_read_from_the_cursor_while_painting() {
        let app = AppContext::default();
        let bands = |ctx: &PaintContext| -> Vec<RectF> {
            ctx.renderer
                .as_ref()
                .expect("renderer")
                .commands()
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect { rect, .. } => Some(*rect),
                    _ => None,
                })
                .collect()
        };

        let mut away = PaintContext::new(Renderer::new());
        away.cursor_inside = true;
        away.cursor_position = vec2f(0.0, 400.0);
        let band = paint(&mut row(Text::new("src").finish()), &mut away, &app);
        assert!(
            bands(&away).is_empty(),
            "a row the pointer is away from draws no highlight, band {band:?}"
        );

        let mut over = PaintContext::new(Renderer::new());
        over.cursor_inside = true;
        over.cursor_position = vec2f(band.max_x() / 2.0, band.max_y() / 2.0);
        let band = paint(&mut row(Text::new("src").finish()), &mut over, &app);
        assert!(
            bands(&over).contains(&band),
            "the hovered row draws its own band {band:?}: {:?}",
            bands(&over)
        );
    }

    /// A quiet row answers the pointer in its own content: it reports the hover
    /// into the app's cell and paints no band, so a tool row can show its arrow
    /// without the list highlight appearing behind the text.
    #[test]
    fn a_quiet_row_reports_hover_without_painting_a_band() {
        let app = AppContext::default();
        let cell = Rc::new(RefCell::new(None));
        let mut row = row(Text::new("Ran 2 commands").finish())
            .with_quiet_hover()
            .with_hover_key(Rc::clone(&cell), "verb-group:x");

        let mut over = PaintContext::new(Renderer::new());
        over.cursor_inside = true;
        over.cursor_position = vec2f(10.0, 10.0);
        let band = paint(&mut row, &mut over, &app);
        assert_eq!(
            cell.borrow().as_deref(),
            Some("verb-group:x"),
            "the row still names itself while the pointer is over it"
        );
        let fills = over
            .renderer
            .as_ref()
            .expect("renderer")
            .commands()
            .iter()
            .filter(|command| matches!(command, RenderCommand::FillRect { .. }))
            .count();
        assert_eq!(fills, 0, "a quiet row paints no band over {band:?}");
    }

    /// The sidebar rows answer the pointer by brightening their ink, not by
    /// filling a grey band. A selected row still keeps its `Selected` fill, so
    /// selection remains the only painted row state.
    #[test]
    fn a_row_can_drop_the_hover_band_and_keep_the_selected_fill() {
        let app = AppContext::default();
        let fills = |ctx: &PaintContext| -> Vec<crate::color::ColorU> {
            ctx.renderer
                .as_ref()
                .expect("renderer")
                .commands()
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect { color, .. } => Some(*color),
                    _ => None,
                })
                .collect()
        };

        let mut over = PaintContext::new(Renderer::new());
        over.cursor_inside = true;
        over.cursor_position = vec2f(10.0, 10.0);
        let _ = paint(
            &mut row(Text::new("src").finish()).without_hover_band(),
            &mut over,
            &app,
        );
        assert!(
            fills(&over).is_empty(),
            "the hovered row paints no band: {:?}",
            fills(&over)
        );

        let mut selected = PaintContext::new(Renderer::new());
        selected.cursor_inside = true;
        selected.cursor_position = vec2f(10.0, 10.0);
        let _ = paint(
            &mut row(Text::new("src").finish())
                .with_selected(true)
                .without_hover_band(),
            &mut selected,
            &app,
        );
        assert!(
            fills(&selected).contains(&app.theme.color(ColorToken::Selected)),
            "the selected row keeps its fill: {:?}",
            fills(&selected)
        );
    }

    /// A rounded row paints its highlight with the given corner radius, which is
    /// what the project explorer's tree asks for (the reference tree's 4pt): the
    /// band reads as the row's own shape rather than a slice of the panel. A row
    /// that asks for nothing keeps the square band every other list draws.
    #[test]
    fn a_row_with_a_corner_radius_paints_a_rounded_highlight() {
        let app = AppContext::default();
        let radius_of = |ctx: &PaintContext| -> Option<f32> {
            ctx.renderer
                .as_ref()
                .expect("renderer")
                .commands()
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { corner_radius, .. } => Some(*corner_radius),
                    _ => None,
                })
        };
        let hovered = |row: &mut HoverRow, app: &AppContext| -> Option<f32> {
            let mut ctx = PaintContext::new(Renderer::new());
            ctx.cursor_inside = true;
            ctx.cursor_position = vec2f(10.0, 10.0);
            let _ = paint(row, &mut ctx, app);
            radius_of(&ctx)
        };

        assert_eq!(
            hovered(&mut row(Text::new("src").finish()), &app),
            Some(0.0),
            "a plain row's band is square"
        );
        assert_eq!(
            hovered(
                &mut row(Text::new("src").finish()).with_corner_radius(4.0),
                &app
            ),
            Some(4.0),
            "the explorer's row rounds its band"
        );
    }

    /// A menu row over the raised menu surface passes its own hover fill: the
    /// plain `Hover` token resolves to that surface's colour, so the row would
    /// show no band. The band follows the requested token.
    #[test]
    fn a_row_can_pick_the_hover_band_token() {
        let app = AppContext::default();
        let painted = |row: &mut HoverRow, app: &AppContext| -> Vec<ColorU> {
            let mut ctx = PaintContext::new(Renderer::new());
            ctx.cursor_inside = true;
            ctx.cursor_position = vec2f(10.0, 10.0);
            let _ = paint(row, &mut ctx, app);
            ctx.renderer
                .as_ref()
                .expect("renderer")
                .commands()
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect { color, .. } => Some(*color),
                    _ => None,
                })
                .collect()
        };
        let plain = painted(&mut row(Text::new("src").finish()), &app);
        assert!(
            plain.contains(&app.theme.color(ColorToken::Hover)),
            "the default band is the plain hover fill: {plain:?}"
        );
        let menu = painted(
            &mut row(Text::new("src").finish()).with_hover_token(ColorToken::Selected),
            &app,
        );
        assert!(
            menu.contains(&app.theme.color(ColorToken::Selected)),
            "the menu row paints the visible fill instead: {menu:?}"
        );
        assert!(
            !menu.contains(&app.theme.color(ColorToken::Hover)),
            "and not the invisible one: {menu:?}"
        );
    }

    /// A row that is given the app's cell names itself there while the pointer
    /// is over it — and clears its own key when the pointer leaves, so the host
    /// that colours a row from that cell cannot keep one highlighted after the
    /// pointer has gone. The band it paints meanwhile is the rounded one.
    #[test]
    fn a_row_reports_its_hover_through_the_app_cell() {
        let app = AppContext::default();
        let cell = Rc::new(RefCell::new(None));
        let mut row = row(Text::new("src").finish())
            .with_corner_radius(4.0)
            .with_hover_key(Rc::clone(&cell), "src");

        let away = |row: &mut HoverRow, cell: &Rc<RefCell<Option<String>>>| {
            let mut ctx = PaintContext::new(Renderer::new());
            ctx.cursor_inside = true;
            ctx.cursor_position = vec2f(0.0, 400.0);
            let _ = paint(row, &mut ctx, &app);
            assert_eq!(
                *cell.borrow(),
                None,
                "a row the pointer is away from names nothing"
            );
        };
        away(&mut row, &cell);

        let mut over = PaintContext::new(Renderer::new());
        over.cursor_inside = true;
        over.cursor_position = vec2f(10.0, 10.0);
        let _ = paint(&mut row, &mut over, &app);
        assert_eq!(
            cell.borrow().as_deref(),
            Some("src"),
            "the row under the pointer names itself in the app's cell"
        );
        let band = over
            .renderer
            .as_ref()
            .expect("renderer")
            .commands()
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::Hover) => Some((*rect, *corner_radius)),
                _ => None,
            });
        assert_eq!(
            band.map(|(_, radius)| radius),
            Some(4.0),
            "the row that reports its hover paints the rounded band"
        );

        away(&mut row, &cell);
    }

    /// A click anywhere in the row — the indent, the chevron, the label — runs
    /// the row's action, not just a click on the label.
    #[test]
    fn a_click_anywhere_in_the_row_runs_its_action() {
        let app = AppContext::default();
        let clicked = Rc::new(RefCell::new(false));
        let flag = Rc::clone(&clicked);
        let mut row =
            row(Text::new("src").finish()).with_on_click(move || *flag.borrow_mut() = true);
        let band = paint(&mut row, &mut PaintContext::default(), &app);

        let mut ctx = EventContext::default();
        let click = vec2f(band.max_x() - 1.0, band.max_y() - 1.0);
        row.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: click,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        row.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: click,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(*clicked.borrow());
    }

    /// A control the row carries takes the press before the row does: a close
    /// button at the row's end must not also select the row underneath it.
    #[test]
    fn a_control_inside_the_row_takes_the_press_before_the_row() {
        let app = AppContext::default();
        let row_clicked = Rc::new(RefCell::new(false));
        let control_clicked = Rc::new(RefCell::new(false));

        let row_flag = Rc::clone(&row_clicked);
        let control_flag = Rc::clone(&control_clicked);
        let control = crate::elements::TopbarButton::new(
            crate::elements::Icon::new("close").with_size(12.0).finish(),
        )
        .with_size(20.0)
        .with_on_click(move || *control_flag.borrow_mut() = true)
        .finish();
        let mut row = row(control).with_on_click(move || *row_flag.borrow_mut() = true);
        let _band = paint(&mut row, &mut PaintContext::default(), &app);

        let mut ctx = EventContext;
        let press = vec2f(10.0, 10.0);
        row.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: press,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        row.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: press,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(*control_clicked.borrow(), "the control receives the press");
        assert!(
            !*row_clicked.borrow(),
            "the row does not activate under the control"
        );
    }
}
