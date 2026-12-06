//! 848: a side-panel file tab is the file tree beside the file.
//!
//! Every path that opens a file in the side panel — a Review rail row, the diff
//! header, the project tree, a link — lands in this surface: one tree column on
//! the left, the viewer on the right, and the tab's existing topbar above both.
//! The divider between them is a real drag handle, and the topbar's tree control
//! folds the column away.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    AppContext, Container, EdgeInsets, Element, EventContext, Fill, LayoutContext, PaintContext,
    Point, SizeConstraint,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::window::CursorKind;
use goble_ui::theme::ColorToken;

use super::{UiActions, UiSnapshot};

/// The tree column's narrowest width: enough for a filename and its indent.
const TREE_MIN_WIDTH: f32 = 150.0;
/// The viewer keeps this much of the panel for itself; the drag stops here.
const VIEWER_MIN_WIDTH: f32 = 190.0;
/// The tree column never grows past this, so a wide panel still reads as a
/// tree beside a file rather than two equal columns.
const TREE_MAX_WIDTH: f32 = 420.0;
/// The drag band either side of the divider.
const HANDLE_HALF: f32 = 3.0;

/// Build a side-panel file surface: the tree beside the viewer when the tree is
/// open, the viewer alone when it is collapsed.
pub(crate) fn build_side_file_surface(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    pane_id: u64,
    path: &str,
) -> Box<dyn Element> {
    // 1299/1300: the Find bar sits between the tab's own topbar and the code.
    // The search is derived from the lines the snapshot read, and a pending
    // next/previous step moves the viewer's scroll before the rows it draws
    // are chosen.
    let find = state
        .file_find_open
        .then(|| super::file_find::evaluate(state));
    if let Some(view) = find.as_ref() {
        super::file_find::reveal_current(state, view);
    }
    let viewer = if state.side_file_formatted && crate::state::is_markdown_file(path) {
        super::file_view::build_artifact_view(app, state, actions, pane_id, path)
    } else {
        // The tab's topbar is the one header; the file surface must not draw a
        // second breadcrumb row under it, and 937 removes its wrapper inset so
        // the viewer fills the tab flush to the edges.
        super::file_view::build_side_file_view(app, state, actions, pane_id, path, find.as_ref())
    };
    let content: Box<dyn Element> = if !state.side_file_tree_open {
        viewer
    } else {
        // 1289: the tree column is part of the file page, so it shares the app
        // `Bg` the viewer paints instead of the shell's grey `Surface`.
        let tree = Container::new(super::explorer::build_explorer(app, state, actions))
            .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
            .finish();
        FileTreeSplit {
            tree,
            viewer,
            width: state.side_file_tree_width.clone(),
            resizing: state.side_file_tree_resizing.clone(),
            size: None,
            origin: None,
            available_width: 0.0,
            tree_width: 0.0,
        }
        .finish()
    };
    match find.as_ref() {
        Some(view) => super::file_find::with_find_bar(app, state, actions, content, view),
        None => content,
    }
}

/// The tree and the viewer in one row, split by a draggable divider. The width
/// lives in app state, so a drag survives the per-frame rebuild; the divider
/// itself paints the one 1 pt rule between the columns.
struct FileTreeSplit {
    tree: Box<dyn Element>,
    viewer: Box<dyn Element>,
    width: Rc<RefCell<f32>>,
    resizing: Rc<RefCell<bool>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    available_width: f32,
    tree_width: f32,
}

impl FileTreeSplit {
    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn max_tree_width(&self) -> f32 {
        (self.available_width - VIEWER_MIN_WIDTH)
            .max(TREE_MIN_WIDTH)
            .min(TREE_MAX_WIDTH)
    }

    fn resolved_width(&self) -> f32 {
        self.width
            .borrow()
            .clamp(TREE_MIN_WIDTH, self.max_tree_width())
    }

    fn handle_bounds(&self) -> Option<goble_ui::geometry::RectF> {
        let origin = self.origin?;
        let size = self.size?;
        Some(rectf(
            origin.x() + (size.x - self.tree_width) - HANDLE_HALF,
            origin.y(),
            HANDLE_HALF * 2.0,
            size.y,
        ))
    }

    fn request_cursor(&self, ctx: &PaintContext, app: &AppContext) {
        let over_handle = ctx.cursor_inside
            && self
                .handle_bounds()
                .is_some_and(|bounds| contains(bounds, ctx.cursor_position));
        if *self.resizing.borrow() || over_handle {
            app.window_control.set_cursor(CursorKind::EwResize);
        }
    }
}

impl Element for FileTreeSplit {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let width = constraint.max.x.max(0.0);
        let height = constraint.max.y.max(0.0);
        self.available_width = width;
        self.tree_width = self.resolved_width();
        // The tree is the RIGHT column: the viewer gets the left width, then
        // the 1 px divider and the tree span the remainder.
        let divider_x = (width - self.tree_width).max(0.0);
        let tree_span = (self.tree_width - 1.0).max(0.0);
        let _ = self.viewer.layout(
            SizeConstraint::new(vec2f(divider_x, height), vec2f(divider_x, height)),
            ctx,
            app,
        );
        let _ = self.tree.layout(
            SizeConstraint::new(vec2f(tree_span, height), vec2f(tree_span, height)),
            ctx,
            app,
        );
        self.size = Some(vec2f(width, height));
        vec2f(width, height)
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.viewer.paint(origin, ctx, app);
        let divider_x = self.size.map(|size| size.x - self.tree_width).unwrap_or(0.0);
        if let (Some(renderer), Some(size)) = (ctx.renderer.as_mut(), self.size) {
            renderer.fill_rect(
                rectf(origin.x + divider_x, origin.y, 1.0, size.y),
                app.theme.color(ColorToken::Border),
            );
        }
        self.tree.paint(origin + vec2f(divider_x + 1.0, 0.0), ctx, app);
        // Requested after the children paint, so the resize cursor wins over a
        // cursor a child asked for inside the band.
        self.request_cursor(ctx, app);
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
        if *self.resizing.borrow() {
            match event {
                DispatchedEvent::MouseMove { position } => {
                    if let Some(origin) = self.origin {
                        let next = (self.size.map(|size| size.x).unwrap_or(0.0)
                            - (position.x - origin.x()))
                        .clamp(TREE_MIN_WIDTH, self.max_tree_width());
                        *self.width.borrow_mut() = next;
                        self.tree_width = next;
                    }
                    return true;
                }
                DispatchedEvent::MouseUp { .. } => {
                    *self.resizing.borrow_mut() = false;
                    return true;
                }
                _ => {}
            }
        }
        if let DispatchedEvent::MouseDown { position, .. } = event {
            if self
                .handle_bounds()
                .is_some_and(|bounds| contains(bounds, *position))
            {
                *self.resizing.borrow_mut() = true;
                return true;
            }
        }
        if self.viewer.dispatch_event(event, ctx, app) {
            return true;
        }
        self.tree.dispatch_event(event, ctx, app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_ui::elements::{Empty, LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::event::DispatchedEvent;

    fn split(width: f32) -> FileTreeSplit {
        FileTreeSplit {
            tree: Empty::new().with_size(vec2f(10.0, 10.0)).finish(),
            viewer: Empty::new().with_size(vec2f(10.0, 10.0)).finish(),
            width: Rc::new(RefCell::new(width)),
            resizing: Rc::new(RefCell::new(false)),
            size: None,
            origin: None,
            available_width: 0.0,
            tree_width: 0.0,
        }
    }

    /// 848: the divider is a real drag handle. The width follows the pointer,
    /// stays above the tree's minimum, and leaves the viewer its own minimum.
    #[test]
    fn dragging_the_divider_resizes_the_tree_and_clamps_both_columns() {
        let app = AppContext::default();
        let width = Rc::new(RefCell::new(200.0f32));
        let resizing = Rc::new(RefCell::new(false));
        let mut element = FileTreeSplit {
            tree: Empty::new().with_size(vec2f(10.0, 10.0)).finish(),
            viewer: Empty::new().with_size(vec2f(10.0, 10.0)).finish(),
            width: width.clone(),
            resizing: resizing.clone(),
            size: None,
            origin: None,
            available_width: 0.0,
            tree_width: 0.0,
        };
        let _ = element.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let _ = element.paint(
            vec2f(0.0, 0.0),
            &mut PaintContext::default(),
            &app,
        );

        let tree_x = element.tree.origin().expect("tree painted").x();
        assert!(
            (tree_x - 401.0).abs() < 0.5,
            "the tree is the flush right column after the 1 px divider: {tree_x}"
        );
        // The divider sits at the right column's left edge.
        assert!(element.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(400.0, 100.0),
                button: 0,
            },
            &mut EventContext::default(),
            &app,
        ));
        assert!(*resizing.borrow(), "the drag starts on the divider");
        let _ = element.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(300.0, 100.0),
            },
            &mut EventContext::default(),
            &app,
        );
        assert!((*width.borrow() - 300.0).abs() < 0.01, "{:?}", width.borrow());
        // 600 - VIEWER_MIN_WIDTH is the widest the tree may be.
        let _ = element.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(-9999.0, 100.0),
            },
            &mut EventContext::default(),
            &app,
        );
        assert!(
            (*width.borrow() - (600.0 - VIEWER_MIN_WIDTH)).abs() < 0.01,
            "the viewer keeps its minimum: {:?}",
            width.borrow()
        );
        let _ = element.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: vec2f(-9999.0, 100.0),
                button: 0,
            },
            &mut EventContext::default(),
            &app,
        );
        assert!(!*resizing.borrow(), "the release ends the drag");
    }

    /// A press away from the divider is not a resize; the tree and viewer get
    /// it unchanged.
    #[test]
    fn a_press_away_from_the_divider_is_not_a_drag() {
        let app = AppContext::default();
        let width = Rc::new(RefCell::new(200.0f32));
        let root = split(200.0);
        let mut element = FileTreeSplit {
            width: width.clone(),
            ..root
        };
        let _ = element.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let _ = element.paint(
            vec2f(0.0, 0.0),
            &mut PaintContext::default(),
            &app,
        );
        let _ = element.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(80.0, 100.0),
                button: 0,
            },
            &mut EventContext::default(),
            &app,
        );
        assert!(!*element.resizing.borrow());
        assert!((*width.borrow() - 200.0).abs() < 0.01);
    }
}
