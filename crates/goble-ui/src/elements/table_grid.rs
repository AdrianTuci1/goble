use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::{
    AppContext, Border, Container, EdgeInsets, Element, EventContext, LayoutContext, PaintContext,
    Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::theme::ColorToken;

/// Hairline of a table's rules, the same weight as
/// [`Divider`](crate::elements::Divider) so a grid reads as the transcript's
/// own rule rather than a widget.
const RULE: f32 = 1.0;

/// One weight per table column, from the longest cell in each.
///
/// The whole table is weighed at once: a column whose cells are longer gets a
/// wider share, and every row is laid out with the same shares, so a cell
/// stands over its header instead of each row splitting its own width. The
/// square root keeps one long cell (a path, a URL) from squeezing the other
/// columns to a sliver.
pub(crate) fn column_weights(header: &[String], rows: &[Vec<String>]) -> Vec<f32> {
    let columns = header
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    (0..columns)
        .map(|index| {
            let longest = std::iter::once(header.get(index))
                .chain(rows.iter().map(|row| row.get(index)))
                .flatten()
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0);
            (longest as f32).sqrt().max(1.0)
        })
        .collect()
}

/// Draws a table as a full grid: an outline around the whole table, a rule
/// between every pair of columns, and a rule between every pair of rows.
///
/// A cell keeps the room [`TableGrid::new`] gives it, so its text never touches
/// a rule; the rules are painted from the cells' own bounds, so a row whose
/// cell wraps to several lines gets a box of its real height.
pub(crate) struct TableGrid {
    padding: EdgeInsets,
}

impl TableGrid {
    /// `gap` is the room between neighbouring cells' text. A rule stands in
    /// the middle, so a cell keeps half of it on each side and the table's edge
    /// is as tight as its middle. A row is tighter than a column because a line
    /// of text already carries its own leading.
    pub(crate) fn new(_gap: f32) -> Self {
        Self {
            // 943: every table cell keeps real breathing room: 12 px sides and
            // 8 px above/below, independent of the gap that sizes the grid.
            padding: EdgeInsets::new(12.0, 8.0, 12.0, 8.0),
        }
    }

    /// A cell holding `weight` of its row's width.
    pub(crate) fn cell(&self, content: Box<dyn Element>, weight: f32) -> TableCell {
        TableCell {
            child: Container::new(content).with_padding(self.padding).finish(),
            weight,
            edges: Rc::new(RefCell::new(Vec::new())),
            size: None,
            origin: None,
        }
    }

    /// One row of the grid. `bottom` is false for the last row, whose bottom
    /// edge is the outline.
    pub(crate) fn row(&self, mut cells: Vec<TableCell>, bottom: bool) -> Box<dyn Element> {
        let edges = Rc::new(RefCell::new(Vec::new()));
        for cell in &mut cells {
            cell.edges = Rc::clone(&edges);
        }
        Box::new(TableRow {
            cells,
            edges,
            bottom,
            size: None,
            origin: None,
        })
    }

    /// The table's outline, drawn around the column of rows.
    ///
    /// The outline is a card: its border is rounded with the app's standard
    /// card radius, and the card paints its own background so the body and
    /// the scroll viewport are clipped to the same rounded shape. A caller
    /// that draws a raised header (the chat table) passes the header's
    /// measured height and fill through [`Self::card`]; this plain outline is
    /// the header-less form the thread view uses.
    pub(crate) fn outline(&self, content: Box<dyn Element>, app: &AppContext) -> Box<dyn Element> {
        let table = TableGridBody {
            child: content,
            size: None,
            origin: None,
        };
        self.card(table.finish(), None, app)
    }

    /// Wrap `content` in the table's rounded card casing.
    ///
    /// `header` is the chat table's raised header: the height an element
    /// measured during layout (so it can be painted behind the scrolled
    /// header cells) and the fill it uses. The header fill is painted by the
    /// card itself, not by a scrolling row, so its top corners stay rounded
    /// even when the table is wider than the card and scrolled sideways.
    pub(crate) fn card(
        &self,
        content: Box<dyn Element>,
        header: Option<(Rc<Cell<f32>>, ColorU)>,
        app: &AppContext,
    ) -> Box<dyn Element> {
        Box::new(TableCard {
            child: content,
            header,
            background: app.theme.color(ColorToken::Bg),
            border: app.theme.color(ColorToken::Border),
            radius: crate::elements::chat_typography::card_radius(app),
            size: None,
            origin: None,
        })
    }

    /// Wrap the header row so the card learns its laid-out height.
    pub(crate) fn measured_header(
        &self,
        content: Box<dyn Element>,
    ) -> (Box<dyn Element>, Rc<Cell<f32>>) {
        let height = Rc::new(Cell::new(0.0));
        (
            Box::new(MeasuredHeight {
                child: content,
                height: Rc::clone(&height),
                size: None,
                origin: None,
            }),
            height,
        )
    }
}

/// A header row that records its laid-out height for [`TableCard`].
struct MeasuredHeight {
    child: Box<dyn Element>,
    height: Rc<Cell<f32>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for MeasuredHeight {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.height.set(size.y);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.child.paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// The table's rounded card casing.
///
/// Everything the table paints — the header fill, the body, the rules and the
/// horizontal scroll viewport — belongs to one rounded card. The card paints
/// its background first, then a fixed raised band behind the header cells
/// (so their fill never moves away from the rounded top corners while the
/// columns scroll), then the scrolling rows, and finally clips the four
/// corners back to the card's radius before drawing the border on top. The
/// corner clip is what removes the square edge a scrolling viewport or a
/// row's vertical rule would otherwise leave in a corner.
struct TableCard {
    child: Box<dyn Element>,
    /// The header's measured height and raised fill.
    header: Option<(Rc<Cell<f32>>, ColorU)>,
    background: ColorU,
    border: ColorU,
    radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TableCard {
    /// Paint the raised header band with a rounded top edge. A rounded fill
    /// of twice the radius already provides both top corners; the square
    /// fill under it extends the same band down to the header's full height
    /// without rounding the bottom edge, which is the header/body seam.
    fn paint_header_band(
        &self,
        rect: RectF,
        height: f32,
        fill: ColorU,
        renderer: &mut crate::render::Renderer,
    ) {
        if height <= 0.0 {
            return;
        }
        let band = rectf(
            rect.min_x(),
            rect.min_y(),
            rect.width(),
            height.min(rect.height()),
        );
        let round_height = (self.radius * 2.0).min(band.height());
        renderer.fill_rounded_rect(
            rectf(band.min_x(), band.min_y(), band.width(), round_height),
            fill,
            self.radius,
        );
        if band.height() > self.radius {
            renderer.fill_rect(
                rectf(
                    band.min_x(),
                    band.min_y() + self.radius,
                    band.width(),
                    band.height() - self.radius,
                ),
                fill,
            );
        }
    }

    /// Cover the four rounded corners' outside wedges with the card's own
    /// background. The renderer clips to rectangles, so a scrolling viewport
    /// is square; these half-point strips restore the radius on top of any
    /// content that crossed it (a header rule, the scrollbar's ends).
    fn paint_corner_clip(&self, rect: RectF, renderer: &mut crate::render::Renderer) {
        let radius = self.radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
        if radius <= 0.0 {
            return;
        }
        let steps = (radius / 0.5).ceil().max(1.0) as u32;
        let step = radius / steps as f32;
        let overlap = 0.25;
        for index in 0..steps {
            let centre = (index as f32 + 0.5) * step;
            let dy = (radius - centre).max(0.0);
            let inset = radius - (radius * radius - dy * dy).max(0.0).sqrt();
            if inset <= 0.0 {
                continue;
            }
            let top = rect.min_y() + index as f32 * step;
            let bottom = rect.max_y() - (index as f32 + 1.0) * step;
            let height = step + overlap;
            renderer.fill_rect(rectf(rect.min_x(), top, inset, height), self.background);
            renderer.fill_rect(
                rectf(rect.max_x() - inset, top, inset, height),
                self.background,
            );
            renderer.fill_rect(rectf(rect.min_x(), bottom, inset, height), self.background);
            renderer.fill_rect(
                rectf(rect.max_x() - inset, bottom, inset, height),
                self.background,
            );
        }
    }
}

impl Element for TableCard {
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
        let Some(size) = self.size else { return };
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(rect, self.background, self.radius);
            if let Some((height, fill)) = self.header.as_ref() {
                self.paint_header_band(rect, height.get(), *fill, renderer);
            }
        }
        self.child.paint(origin, ctx, app);
        if let Some(renderer) = ctx.renderer.as_mut() {
            self.paint_corner_clip(rect, renderer);
            renderer.stroke_rect(rect, self.border, RULE, self.radius);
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
        self.child.dispatch_event(event, ctx, app)
    }
}

/// A table cell: the row's width slice, recorded so the row can stand its
/// vertical rules on the column edges.
pub(crate) struct TableCell {
    child: Box<dyn Element>,
    weight: f32,
    /// The x of the cell's right edge, shared with the cell's row. Filled in
    /// paint order, which is left to right.
    edges: Rc<RefCell<Vec<f32>>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for TableCell {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let mut size = self.child.layout(constraint, ctx, app);
        // The row hands this cell an exact slice of its width. The slice is the
        // cell's even when its text stops short, so the rule that closes it
        // stands on the column edge in every row.
        if constraint.max.x.is_finite() && constraint.min.x == constraint.max.x {
            size.x = constraint.max.x;
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.child.paint(origin, ctx, app);
        if let Some(size) = self.size {
            self.edges.borrow_mut().push(origin.x + size.x);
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
        self.child.dispatch_event(event, ctx, app)
    }
}

/// A table row: shares the row's width between its cells by the grid's weights
/// and paints the rules the row owns — one between each pair of its cells, and
/// one under it unless the outline closes the table there.
struct TableRow {
    cells: Vec<TableCell>,
    edges: Rc<RefCell<Vec<f32>>>,
    bottom: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for TableRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let mut size = Vector2F::zero();
        if self.cells.is_empty() {
            self.size = Some(size);
            return size;
        }
        if constraint.max.x.is_finite() {
            let total: f32 = self.cells.iter().map(|cell| cell.weight).sum();
            for cell in &mut self.cells {
                let width = constraint.max.x * cell.weight / total;
                let cell_size = cell.layout(
                    SizeConstraint::new(vec2f(width, 0.0), vec2f(width, constraint.max.y)),
                    ctx,
                    app,
                );
                size.x += cell_size.x;
                size.y = size.y.max(cell_size.y);
            }
        } else {
            // No width to share: measure each cell at its intrinsic width. The
            // grid lays the rows out again once it knows the table's width.
            for cell in &mut self.cells {
                let cell_size = cell.layout(
                    SizeConstraint::new(Vector2F::zero(), vec2f(f32::INFINITY, constraint.max.y)),
                    ctx,
                    app,
                );
                size.x += cell_size.x;
                size.y = size.y.max(cell_size.y);
            }
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        self.edges.borrow_mut().clear();
        let mut x = origin.x;
        for cell in &mut self.cells {
            let cell_size = cell.size.unwrap_or_default();
            cell.paint(vec2f(x, origin.y), ctx, app);
            x += cell_size.x;
        }

        let color = app.theme.color(ColorToken::Border);
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let right = origin.x + size.x;
        for edge in self.edges.borrow().iter().copied() {
            // The rightmost edge is the table's outline, already drawn.
            if edge < right - 0.5 {
                renderer.fill_rect(rectf(edge, origin.y, RULE, size.y), color);
            }
        }
        if self.bottom && size.y >= RULE {
            renderer.fill_rect(
                rectf(origin.x, origin.y + size.y - RULE, size.x, RULE),
                color,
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
        app: &AppContext,
    ) -> bool {
        for cell in &mut self.cells {
            if cell.dispatch_event(event, ctx, app) {
                return true;
            }
        }
        false
    }
}

/// The column of rows inside the outline.
struct TableGridBody {
    child: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for TableGridBody {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let mut size = self.child.layout(constraint, ctx, app);
        // A table whose parent is unbounded (a thread row sized to its content)
        // has no width to split between its columns, so each row would fall
        // back to its own intrinsic width and the columns would not line up.
        // The widest row is the table's width: lay the rows out again at it so
        // every row shares the same columns.
        if !constraint.max.x.is_finite() && size.x > 0.0 {
            size = self.child.layout(
                SizeConstraint::new(vec2f(size.x, 0.0), vec2f(size.x, constraint.max.y)),
                ctx,
                app,
            );
        }
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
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
        self.child.dispatch_event(event, ctx, app)
    }
}
