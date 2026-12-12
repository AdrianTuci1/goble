//! The running-work summary that closes an agent's reply: one muted line, in the
//! tool row's own ink, saying how much work is still live — `1 task running`,
//! `2 tasks and 3 subagents running`, `1 subagent running` — and the popover its
//! click opens with one row per item and the affordance that opens it in the
//! side panel.
//!
//! The row belongs to the transcript's closing footer, just above the fork and
//! usage affordances. It draws nothing when nothing is running: an idle
//! conversation pays no height for a count of zero. While the popover is open a
//! finished run keeps a settled row (`All work finished`) so the popover can
//! state its empty list; the next dismissal removes the row, which is IF's own
//! "it disappears when they finish".
//!
//! The popover is an overlay, not a row: it hangs above the summary and is
//! painted by the frame's last layer, so the transcript's scroll clip cannot cut
//! it off. The view keeps the shared panel handle and routes a press on it to
//! the panel before the rows behind it see the event (see
//! `ChatView::dispatch_event`), exactly as the composer's slash card does. The
//! panel is the window's open menu while it is up, so an outside primary press
//! or Escape closes it through the shared menu state.
//!
//! Its height is clamped to the room above the summary (never below it, so the
//! composer is never covered) and to the window's popover ceiling. A long list
//! scrolls inside the panel; a short one sizes to its rows.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::chat_typography;
use crate::elements::conversation_list_item::truncate_with_ellipsis;
use crate::elements::popover;
use crate::elements::{
    AppContext, Axis, Container, CrossAxisAlignment, EdgeInsets, Element, EventContext, Expanded,
    Fill, Flex, HoverRow, LayoutContext, MainAxisSize, MenuClose, MenuId, MenuPointer, Padding,
    PaintContext, Point, ScrollState, Scrollable, SizeConstraint, Text,
};
use crate::event::{DispatchedEvent, BUTTON_PRIMARY};
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::ColorToken;

use super::{StatusMark, StatusMarkKind};

/// The gap between the summary and the popover hanging above it. The same air
/// the shared popover scale gives every trigger-anchored panel.
const PANEL_GAP: f32 = popover::GAP;
/// The room the panel keeps from the window's edges.
const PANEL_EDGE: f32 = popover::EDGE_MARGIN;
/// The popover's label in the window's shared open-menu state.
const MENU_ID: MenuId = "chat.running-work";
/// The widest the row list grows: wider than the standard menu because a row
/// carries a mark, a title, an elapsed reading and an open affordance.
const PANEL_MAX_WIDTH: f32 = 440.0;
/// One row's own padding.
const ROW_PADDING: EdgeInsets = EdgeInsets {
    left: 8.0,
    top: 6.0,
    right: 8.0,
    bottom: 6.0,
};
/// One row's hover band radius.
const ROW_RADIUS: f32 = popover::ROW_RADIUS;
/// A group heading's type size.
const SECTION_FONT_SIZE: f32 = popover::SECTION_SIZE;
/// The settled line the summary states when the last item finishes while the
/// popover is open.
const SETTLED_LABEL: &str = "All work finished";
/// The empty list's one line.
const EMPTY_LABEL: &str = "Nothing running";

/// The row's status mark, mapped onto the shared [`StatusMarkKind`] so the
/// transcript footer, this popover, the side-panel strip and the Overview menu
/// draw the same real glyph for the same state.
///
/// `Running` is the kind-derived default: a live task is a running terminal, a
/// live child is the robot. The explicit variants exist for the states a
/// record can report — a finished terminal, a timer, paused, seen, failed —
/// and for tests/previews that need every mark in one list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunningWorkStatus {
    #[default]
    Running,
    Paused,
    Seen,
    TerminalRunning,
    TerminalFinished,
    Timer,
    Thinking,
    Failed,
}

impl RunningWorkStatus {
    /// The shared mark this status paints for `kind`.
    pub fn mark(self, kind: RunningWorkKind) -> StatusMarkKind {
        match self {
            Self::Running => match kind {
                RunningWorkKind::Task => StatusMarkKind::TerminalRunning,
                RunningWorkKind::SubAgent => StatusMarkKind::SubAgent,
            },
            Self::Paused => StatusMarkKind::Paused,
            Self::Seen => StatusMarkKind::Seen,
            Self::TerminalRunning => StatusMarkKind::TerminalRunning,
            Self::TerminalFinished => StatusMarkKind::TerminalFinished,
            Self::Timer => StatusMarkKind::Timer,
            Self::Thinking => StatusMarkKind::Thinking,
            Self::Failed => StatusMarkKind::Failed,
        }
    }
}

/// The two kinds of work the summary counts. The transcript and the pane's
/// work dock share these words, so a count and the rows it opens name the same
/// thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunningWorkKind {
    /// An in-flight tool call belonging to the pane's turn.
    Task,
    /// A sub-agent child the pane spawned that is still running.
    SubAgent,
}

/// One piece of live work the summary counts and the popover lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunningWorkItem {
    /// The id the open/stop controls carry back: a tool call's id for a task,
    /// the child's conversation id for a subagent.
    pub id: String,
    pub kind: RunningWorkKind,
    /// The row's one-line name: the task's own description or the child's.
    pub name: String,
    /// The state the row states under the name (`running · 43s`, the child's
    /// activity, `Waiting for response…`).
    pub status: String,
    /// The row's status mark.
    pub mark: RunningWorkStatus,
    /// The work's own clock, when the app observed it. The summary's one line
    /// states the longest-running item's time; the row states its own clock at
    /// the trailing edge.
    pub elapsed: Option<std::time::Duration>,
}

impl RunningWorkItem {
    pub fn new(
        id: impl Into<String>,
        kind: RunningWorkKind,
        name: impl Into<String>,
        status: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            name: name.into(),
            status: status.into(),
            mark: RunningWorkStatus::Running,
            elapsed: None,
        }
    }

    /// Attach the observed elapsed time, which the summary line draws once and
    /// the popover row draws at its trailing edge.
    pub fn with_elapsed(mut self, elapsed: std::time::Duration) -> Self {
        self.elapsed = Some(elapsed);
        self
    }

    /// Attach the status mark the row leads with (running by default).
    pub fn with_mark(mut self, mark: RunningWorkStatus) -> Self {
        self.mark = mark;
        self
    }

    /// The glyph a task or subagent row falls back to.
    pub fn icon(&self) -> &'static str {
        self.kind.icon()
    }
}

/// The summary's exact grammar. `None` when nothing runs, so the caller can
/// leave the row out entirely.
///
/// The counts are grouped: tasks first, then subagents, with `running` stated
/// once at the end of the line. Each noun takes its own plural.
pub fn summary_label(items: &[RunningWorkItem]) -> Option<String> {
    let tasks = items
        .iter()
        .filter(|item| item.kind == RunningWorkKind::Task)
        .count();
    let subagents = items
        .iter()
        .filter(|item| item.kind == RunningWorkKind::SubAgent)
        .count();
    let task_noun = if tasks == 1 { "task" } else { "tasks" };
    let subagent_noun = if subagents == 1 {
        "subagent"
    } else {
        "subagents"
    };
    match (tasks, subagents) {
        (0, 0) => None,
        (tasks, 0) => Some(format!("{tasks} {task_noun} running")),
        (0, subagents) => Some(format!("{subagents} {subagent_noun} running")),
        (tasks, subagents) => Some(format!(
            "{tasks} {task_noun} and {subagents} {subagent_noun} running"
        )),
    }
}

/// What the view needs to route a press on the floating panel to it before the
/// transcript's own rows are tried. The summary writes it at paint; the view
/// holds the same cell.
#[derive(Default)]
pub struct RunningWorkPanelState {
    panel: Option<Rc<RefCell<Box<dyn Element>>>>,
    rect: Option<RectF>,
    /// The trigger's top edge from the last painted frame, in window
    /// coordinates. The next frame's layout reads it to cap the popover to the
    /// room above the summary (never below it, over the composer). It survives
    /// the per-frame reset; the panel itself does not.
    anchor_top: Option<f32>,
}

impl RunningWorkPanelState {
    /// The open panel at `position`, when its painted rect holds the pointer.
    pub fn panel_at(&self, position: Vector2F) -> Option<Rc<RefCell<Box<dyn Element>>>> {
        let rect = self.rect?;
        rect_contains(rect, position)
            .then(|| self.panel.clone())
            .flatten()
    }

    /// The open panel, whether or not the pointer is on it: the view hands it
    /// the wheel so the list's own scroll body moves.
    pub fn panel(&self) -> Option<Rc<RefCell<Box<dyn Element>>>> {
        self.panel.clone()
    }

    /// The panel's painted bounds, in window coordinates.
    pub fn panel_rect(&self) -> Option<RectF> {
        self.rect
    }

    /// The trigger's top edge from the previous painted frame.
    pub fn anchor_top(&self) -> Option<f32> {
        self.anchor_top
    }

    /// Clear this frame's panel and hit rect, keeping the last anchor so the
    /// next layout can still cap the panel before the trigger paints again.
    pub fn begin_frame(&mut self) {
        self.panel = None;
        self.rect = None;
    }

    fn clear(&mut self) {
        self.panel = None;
        self.rect = None;
    }
}

/// The one mark the closing summary leads with. A single item keeps its own
/// real mark; a mixed list leads with the terminal when any task is present,
/// else the robot, and all-seen/all-paused lists keep those marks. Only an
/// explicitly thinking item may animate.
fn summary_mark(items: &[RunningWorkItem]) -> StatusMarkKind {
    let Some(first) = items.first() else {
        return StatusMarkKind::Seen;
    };
    if items.len() == 1 {
        return first.mark.mark(first.kind);
    }
    if items
        .iter()
        .any(|item| item.mark == RunningWorkStatus::Thinking)
    {
        return StatusMarkKind::Thinking;
    }
    if items.iter().all(|item| item.mark == first.mark) {
        return first.mark.mark(first.kind);
    }
    if items.iter().any(|item| item.kind == RunningWorkKind::Task) {
        StatusMarkKind::TerminalRunning
    } else {
        StatusMarkKind::SubAgent
    }
}

/// The muted summary row and, after a click on it, the floating list of the
/// work it counts.
pub struct RunningWorkSummary {
    items: Vec<RunningWorkItem>,
    trigger: Box<dyn Element>,
    panel: Option<Rc<RefCell<Box<dyn Element>>>>,
    /// The app-owned open flag, so the open state survives the per-frame
    /// rebuild.
    open: Rc<RefCell<bool>>,
    /// The view's handle on the panel and its painted rect.
    shared: Rc<RefCell<RunningWorkPanelState>>,
    /// Whether the press that started on the summary is still down, so a press
    /// dragged in from elsewhere does not toggle it.
    pressed: bool,
    panel_size: Option<Vector2F>,
    panel_origin: Vector2F,
    panel_rect: Option<RectF>,
    trigger_rect: Option<RectF>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl RunningWorkSummary {
    /// Build the row for `items` and, when the app-owned flag is open, the panel
    /// it hangs above. `on_open` receives the item's kind and id when a row is
    /// pressed; `_on_stop` is retained for hosts that already wired the earlier
    /// popover's stop callback (the IG surface opens work; stopping stays on the
    /// work dock).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        items: Vec<RunningWorkItem>,
        open: Rc<RefCell<bool>>,
        shared: Rc<RefCell<RunningWorkPanelState>>,
        on_open: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        _on_stop: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        spinner_phase: f32,
        animations: bool,
        app: &AppContext,
    ) -> Self {
        let trigger = Self::build_trigger(&items, spinner_phase, animations, app);
        let panel = (*open.borrow()).then(|| {
            let scroll = running_work_scroll();
            Rc::new(RefCell::new(Self::build_panel(
                &items,
                on_open,
                Rc::clone(&open),
                spinner_phase,
                animations,
                app,
                scroll,
            )))
        });
        Self {
            items,
            trigger,
            panel,
            open,
            shared,
            pressed: false,
            panel_size: None,
            panel_origin: Vector2F::zero(),
            panel_rect: None,
            trigger_rect: None,
            size: None,
            origin: None,
        }
    }

    /// The muted one-line row: the shared status mark, the exact count
    /// grammar, the names of the first few items and the longest-running clock,
    /// in the same quiet ink and type as a tool row, with no band while it
    /// rests. The mark is the real one for the work it leads — a terminal, a
    /// robot, a stopwatch, the grey eye or the pause glyph — and only an
    /// actively-thinking item turns the shared spinner.
    fn build_trigger(
        items: &[RunningWorkItem],
        spinner_phase: f32,
        animations: bool,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let settled = items.is_empty();
        let mark = summary_mark(items);
        let mut line = if settled {
            SETTLED_LABEL.to_string()
        } else {
            summary_label(items).unwrap_or_default()
        };
        if !settled {
            // Names are the count's evidence, not a second list: the first two
            // one-line names, then `+N` for the rest. The popover carries them
            // all.
            const NAME_CAP: usize = 2;
            let mut names: Vec<String> = items
                .iter()
                .take(NAME_CAP)
                .map(|item| {
                    let name = item.name.trim();
                    let name = if name.is_empty() {
                        item.kind.label()
                    } else {
                        name
                    };
                    truncate_with_ellipsis(name, chat_typography::SMALL_SIZE, 1.2, 180.0)
                })
                .collect();
            if items.len() > NAME_CAP {
                names.push(format!("+{}", items.len() - NAME_CAP));
            }
            if !names.is_empty() {
                line.push_str(" · ");
                line.push_str(&names.join(", "));
            }
            if let Some(elapsed) = items.iter().filter_map(|item| item.elapsed).max() {
                line.push_str(" · ");
                line.push_str(&super::format_elapsed(elapsed));
            }
        }
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(chat_typography::GLYPH_GAP)
            .with_child(
                StatusMark::new(mark)
                    .with_phase(if animations { spinner_phase } else { 0.0 })
                    .finish(),
            )
            .with_child(
                Text::new(line)
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(chat_typography::ROW_SIZE)
                    .with_line_height(chat_typography::ROW_LH)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish();
        HoverRow::new(row)
            .with_quiet_hover()
            .with_padding(EdgeInsets::new(0.0, 2.0, 4.0, 2.0))
            .finish()
    }

    /// The floating list: the shared popover casing over a scrolling body. Tasks
    /// and subagents are grouped with muted headings only when both exist.
    fn build_panel(
        items: &[RunningWorkItem],
        on_open: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        open: Rc<RefCell<bool>>,
        spinner_phase: f32,
        animations: bool,
        app: &AppContext,
        scroll: Rc<RefCell<ScrollState>>,
    ) -> Box<dyn Element> {
        let family = chat_typography::chat_font(app);
        let phase = if animations { spinner_phase } else { 0.0 };
        let mut rows = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.0);

        if items.is_empty() {
            rows = rows.with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(8.0)
                    .with_child(StatusMark::new(StatusMarkKind::Seen).finish())
                    .with_child(
                        Text::new(EMPTY_LABEL)
                            .with_theme_color(ColorToken::Muted, app)
                            .with_font_family(family)
                            .with_font_size(chat_typography::ROW_SIZE)
                            .with_line_height(chat_typography::ROW_LH)
                            .with_max_lines(1)
                            .finish(),
                    )
                    .finish(),
            );
        } else {
            let tasks: Vec<&RunningWorkItem> = items
                .iter()
                .filter(|item| item.kind == RunningWorkKind::Task)
                .collect();
            let subagents: Vec<&RunningWorkItem> = items
                .iter()
                .filter(|item| item.kind == RunningWorkKind::SubAgent)
                .collect();
            let grouped = !tasks.is_empty() && !subagents.is_empty();
            if grouped {
                rows = rows.with_child(Self::section_label("Tasks", app));
            }
            for item in tasks {
                rows = rows.with_child(Self::build_row(
                    item,
                    on_open.clone(),
                    Rc::clone(&open),
                    phase,
                    app,
                ));
            }
            if grouped {
                rows = rows.with_child(Self::section_label("Subagents", app));
            }
            for item in subagents {
                rows = rows.with_child(Self::build_row(
                    item,
                    on_open.clone(),
                    Rc::clone(&open),
                    phase,
                    app,
                ));
            }
        }

        // The body scrolls inside the casing once the rows pass the height the
        // panel was given; a short list keeps its own height.
        let body = Scrollable::new(rows.finish(), Axis::Vertical)
            .with_state(scroll)
            .with_fit_content(true)
            .with_scrollbar(true)
            .finish();
        Container::new(body)
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_border(chat_typography::card_border(app))
            .with_corner_radius(popover::RADIUS)
            .with_padding(EdgeInsets::uniform(popover::PADDING))
            .finish()
    }

    /// A muted group heading. It exists only when the panel carries both kinds,
    /// so a list of tasks alone has no redundant "Tasks" band.
    fn section_label(label: &str, app: &AppContext) -> Box<dyn Element> {
        Padding::new(
            Text::new(label.to_string())
                .with_theme_color(ColorToken::Muted, app)
                .with_font_family(chat_typography::chat_font(app))
                .with_font_size(SECTION_FONT_SIZE)
                .with_line_height(chat_typography::SMALL_LH)
                .with_weight(FontWeight::Medium)
                .with_max_lines(1)
                .finish(),
            EdgeInsets::new(8.0, 6.0, 8.0, 2.0),
        )
        .finish()
    }

    /// One row, and only one: the shared status mark, the title and the
    /// elapsed clock, all vertically centred. The old second muted `running`
    /// line and the trailing chevron are gone; a press anywhere on the row is
    /// still the open gesture. Hover is a one-pixel bordered row at the
    /// popover's row radius and inset, never a fill band.
    fn build_row(
        item: &RunningWorkItem,
        on_open: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        open: Rc<RefCell<bool>>,
        phase: f32,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let family = chat_typography::chat_font(app);
        let title = Text::new(if item.name.trim().is_empty() {
            item.kind.label()
        } else {
            item.name.as_str()
        })
        .with_theme_color(ColorToken::Text, app)
        .with_font_family(family)
        .with_font_size(chat_typography::ROW_SIZE)
        .with_line_height(chat_typography::ROW_LH)
        .with_weight(FontWeight::Medium)
        .with_max_lines(1)
        .finish();

        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                StatusMark::new(item.mark.mark(item.kind))
                    .with_phase(phase)
                    .finish(),
            )
            .with_child(Expanded::new(title).with_flex(1.0).finish());
        if let Some(elapsed) = item.elapsed {
            row = row.with_child(
                Text::new(super::format_elapsed(elapsed))
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_family(family)
                    .with_font_size(chat_typography::SMALL_SIZE)
                    .with_line_height(chat_typography::SMALL_LH)
                    .with_max_lines(1)
                    .finish(),
            );
        }
        let line = row.finish();
        match on_open {
            Some(callback) => {
                let kind = item.kind;
                let id = item.id.clone();
                HoverRow::new(line)
                    .with_padding(ROW_PADDING)
                    .with_corner_radius(ROW_RADIUS)
                    .with_quiet_hover()
                    .with_hover_border(ColorToken::Border)
                    .with_on_click(move || {
                        // Opening the work dismisses the popover; the side
                        // panel it opens is the next thing the user looks at.
                        *open.borrow_mut() = false;
                        (callback.borrow_mut())(kind, id.clone());
                    })
                    .finish()
            }
            None => Padding::new(line, ROW_PADDING).finish(),
        }
    }

    fn close_handle(&self) -> MenuClose {
        let open = Rc::clone(&self.open);
        let shared = Rc::clone(&self.shared);
        Rc::new(RefCell::new(move || {
            *open.borrow_mut() = false;
            shared.borrow_mut().clear();
            reset_running_work_scroll();
        }))
    }

    /// The panel's height ceiling: the shared popover cap, shortened to the room
    /// above the summary when the last frame measured it. It never flips below
    /// the summary, so the popover cannot cover the composer.
    fn panel_height_cap(&self, constraint: SizeConstraint, app: &AppContext) -> f32 {
        let mut cap = popover::MAX_HEIGHT;
        if constraint.max.y.is_finite() {
            cap = cap.min(constraint.max.y);
        }
        if let Some(window) = app.window_size() {
            cap = cap
                .min(popover::max_height(window.y))
                .min((window.y - PANEL_EDGE * 2.0).max(0.0));
            if let Some(anchor_top) = self.shared.borrow().anchor_top() {
                cap = cap.min((anchor_top - PANEL_GAP - PANEL_EDGE).max(0.0));
            }
        }
        cap
    }

    /// Document the open state's own jump: a wheel over the popover scrolls it
    /// and never the transcript behind it.
    fn scroll_panel(
        &self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        let Some(panel) = self.panel.as_ref() else {
            return false;
        };
        panel.borrow_mut().dispatch_event(event, ctx, app)
    }
}

/// The popover body's scroll offset. The panel is rebuilt every frame, so the
/// offset the wheel left has to live outside its element; one popover is open
/// at a time, so a single thread-local state is enough.
thread_local! {
    static RUNNING_WORK_SCROLL: Rc<RefCell<ScrollState>> =
        Rc::new(RefCell::new(ScrollState::default()));
}

fn running_work_scroll() -> Rc<RefCell<ScrollState>> {
    RUNNING_WORK_SCROLL.with(Rc::clone)
}

fn reset_running_work_scroll() {
    running_work_scroll().borrow_mut().reset();
}

fn rect_contains(rect: RectF, position: Vector2F) -> bool {
    position.x >= rect.min_x()
        && position.x <= rect.max_x()
        && position.y >= rect.min_y()
        && position.y <= rect.max_y()
}

impl Element for RunningWorkSummary {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let trigger_size = self.trigger.layout(constraint, ctx, app);
        self.size = Some(trigger_size);

        self.panel_size = None;
        if let Some(panel) = self.panel.as_ref() {
            let mut available = if constraint.max.x.is_finite() {
                constraint.max.x
            } else {
                PANEL_MAX_WIDTH
            };
            if let Some(window) = app.window_size() {
                available = available.min((window.x - PANEL_EDGE * 2.0).max(0.0));
            }
            let width = available
                .min(PANEL_MAX_WIDTH)
                .max(popover::MIN_WIDTH.min(available));
            let height = self.panel_height_cap(constraint, app);
            let panel_size = panel.borrow_mut().layout(
                SizeConstraint::new(vec2f(width, 0.0), vec2f(width, height)),
                ctx,
                app,
            );
            self.panel_size = Some(panel_size);
            let x = 0.0_f32.clamp(0.0, (available - panel_size.x).max(0.0));
            self.panel_origin = vec2f(x, -(panel_size.y + PANEL_GAP));
        }
        trigger_size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.trigger.paint(origin, ctx, app);
        let trigger_rect = self
            .size
            .map(|size| rectf(origin.x, origin.y, size.x, size.y));
        self.trigger_rect = trigger_rect;
        if let Some(trigger_rect) = trigger_rect {
            // Remember the summary's top for the next frame's layout, before
            // the panel (if any) is placed.
            self.shared.borrow_mut().anchor_top = Some(trigger_rect.min_y());
        }

        let (Some(panel), Some(panel_size), Some(trigger_rect)) =
            (self.panel.as_ref(), self.panel_size, trigger_rect)
        else {
            self.panel_rect = None;
            self.shared.borrow_mut().clear();
            if !*self.open.borrow() {
                reset_running_work_scroll();
            }
            return;
        };
        if !*self.open.borrow() {
            self.panel_rect = None;
            self.shared.borrow_mut().clear();
            reset_running_work_scroll();
            return;
        }
        // Above the summary, clamped inside the window. The panel is never
        // flipped below the row, so it cannot cover the composer; the layout
        // cap keeps its bottom above the trigger.
        let at = match app.window_size() {
            Some(window) => {
                let max_x = (window.x - PANEL_EDGE - panel_size.x).max(PANEL_EDGE);
                let x = trigger_rect.min_x().clamp(PANEL_EDGE, max_x);
                let y = (trigger_rect.min_y() - PANEL_GAP - panel_size.y)
                    .max(PANEL_EDGE)
                    .min((window.y - PANEL_EDGE - panel_size.y).max(PANEL_EDGE));
                vec2f(x, y)
            }
            None => {
                let mut at = vec2f(
                    origin.x + self.panel_origin.x,
                    origin.y + self.panel_origin.y,
                );
                if at.y < 0.0 {
                    at.y = 0.0;
                }
                at
            }
        };
        let panel_rect = rectf(at.x, at.y, panel_size.x, panel_size.y);
        self.panel_rect = Some(panel_rect);
        {
            let mut shared = self.shared.borrow_mut();
            shared.panel = Some(Rc::clone(panel));
            shared.rect = Some(panel_rect);
        }
        app.hover_chips
            .borrow_mut()
            .push_shared(at, Rc::clone(panel));

        // The panel is the window's menu while it is up: an outside primary
        // press or Escape closes it through this handle, and pointer moves on it
        // belong to it (the scroll body reads them) rather than to the
        // transcript behind it.
        if app.open_menus.id() != Some(MENU_ID) {
            app.open_menus.open(MENU_ID, self.close_handle());
        }
        app.open_menus.report(
            MENU_ID,
            self.close_handle(),
            vec![panel_rect],
            MenuPointer::Events,
        );
        app.open_menus.report_anchor(MENU_ID, trigger_rect);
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
        let pointer = match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. }
            | DispatchedEvent::MouseMove { position } => Some(*position),
            _ => None,
        };
        let open = *self.open.borrow();
        if let Some(position) = pointer {
            let inside_panel = self
                .panel_rect
                .is_some_and(|rect| rect_contains(rect, position));
            if open && inside_panel {
                if let Some(panel) = self.panel.as_ref() {
                    panel.borrow_mut().dispatch_event(event, ctx, app);
                }
                return true;
            }
            let inside_trigger = self
                .trigger_rect
                .is_some_and(|rect| rect_contains(rect, position));
            match event {
                DispatchedEvent::MouseDown {
                    button: BUTTON_PRIMARY,
                    ..
                } if inside_trigger => {
                    self.pressed = true;
                    return true;
                }
                DispatchedEvent::MouseUp {
                    button: BUTTON_PRIMARY,
                    ..
                } if inside_trigger => {
                    let toggled = self.pressed;
                    self.pressed = false;
                    if toggled {
                        let now_open = !*self.open.borrow();
                        *self.open.borrow_mut() = now_open;
                        if !now_open {
                            self.shared.borrow_mut().clear();
                            reset_running_work_scroll();
                        }
                    }
                    return toggled;
                }
                DispatchedEvent::MouseDown {
                    button: BUTTON_PRIMARY,
                    ..
                } => {
                    self.pressed = false;
                    if open {
                        *self.open.borrow_mut() = false;
                        self.shared.borrow_mut().clear();
                        reset_running_work_scroll();
                    }
                    return false;
                }
                DispatchedEvent::MouseUp { .. } => {
                    self.pressed = false;
                    return false;
                }
                // Hover is read while painting; a move only updates the panel's
                // scroll hit-test when it is over the list.
                DispatchedEvent::MouseMove { .. } => {
                    if open {
                        if let Some(panel) = self.panel.as_ref() {
                            panel.borrow_mut().dispatch_event(event, ctx, app);
                        }
                    }
                    return false;
                }
                _ => {}
            }
        };

        match event {
            // Escape closes the popover and goes no further while it is up.
            DispatchedEvent::KeyDown { key, modifiers }
                if open
                    && key == "Escape"
                    && !modifiers.ctrl
                    && !modifiers.command
                    && !modifiers.alt =>
            {
                *self.open.borrow_mut() = false;
                self.shared.borrow_mut().clear();
                reset_running_work_scroll();
                true
            }
            // The wheel over the list moves its body, not the transcript.
            DispatchedEvent::Scroll { .. } if open => self.scroll_panel(event, ctx, app),
            _ => false,
        }
    }
}

impl RunningWorkKind {
    /// The one-line word a row's name falls back to.
    pub fn label(self) -> &'static str {
        match self {
            Self::Task => "Task",
            Self::SubAgent => "Subagent",
        }
    }

    /// The card's leading glyph: the side panel's own marks for a running
    /// command and a running child.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Task => "terminal-input",
            Self::SubAgent => "robot",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elements::EventContext;
    use crate::elements::{Empty, HoverChipLayer, LayoutContext, PaintContext, Stack};
    use crate::event::DispatchedEvent;
    use crate::geometry::vec2f;
    use crate::render::{RenderCommand, Renderer};
    use crate::test_util::render_element;

    fn item(kind: RunningWorkKind, id: &str) -> RunningWorkItem {
        RunningWorkItem::new(id, kind, format!("work {id}"), "running")
    }

    fn open_summary(
        items: Vec<RunningWorkItem>,
        app: &AppContext,
    ) -> (
        Box<dyn Element>,
        Rc<RefCell<bool>>,
        Rc<RefCell<RunningWorkPanelState>>,
    ) {
        let open = Rc::new(RefCell::new(true));
        let shared = Rc::new(RefCell::new(RunningWorkPanelState::default()));
        let summary = RunningWorkSummary::new(
            items,
            Rc::clone(&open),
            Rc::clone(&shared),
            None,
            None,
            0.0,
            true,
            app,
        )
        .finish();
        (summary, open, shared)
    }

    fn framed(summary: Box<dyn Element>) -> Box<dyn Element> {
        Stack::new()
            .with_children(vec![summary, HoverChipLayer::new().finish()])
            .finish()
    }

    fn texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// The summary row itself carries the shared status mark, the count line,
    /// the first names and the longest observed clock. This is the compact
    /// end-of-chat reading, not a second list.
    #[test]
    fn the_summary_states_the_shared_mark_names_and_the_longest_clock() {
        let app = AppContext::default();
        let items = vec![
            RunningWorkItem::new(
                "t1",
                RunningWorkKind::Task,
                "Run cargo test",
                "running · 42s",
            )
            .with_elapsed(std::time::Duration::from_secs(42)),
            RunningWorkItem::new(
                "s1",
                RunningWorkKind::SubAgent,
                "audit the migration",
                "reading · 12s",
            )
            .with_elapsed(std::time::Duration::from_secs(12)),
        ];
        let open = Rc::new(RefCell::new(false));
        let shared = Rc::new(RefCell::new(RunningWorkPanelState::default()));
        let mut summary =
            RunningWorkSummary::new(items, open, shared, None, None, 0.0, true, &app).finish();
        let commands = render_element(&mut summary, vec2f(920.0, 120.0), &app);
        let texts = texts(&commands);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "status-terminal-running"
            )),
            "a live summary leads with the terminal mark, not a spinner: {texts:?}"
        );
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if crate::elements::SPINNER_FRAMES.contains(&text.as_str())
            )),
            "running work never borrows the thinking spinner"
        );
        let line = texts
            .iter()
            .find(|text| text.contains("running"))
            .unwrap_or_else(|| panic!("the summary line is drawn: {texts:?}"));
        assert!(
            line.contains("1 task and 1 subagent running"),
            "the exact grammar is kept: {line:?}"
        );
        assert!(
            line.contains("Run cargo test") && line.contains("audit the migration"),
            "the first names are stated: {line:?}"
        );
        assert!(
            line.ends_with("42s"),
            "the longest observed clock trails the line: {line:?}"
        );
    }

    /// A click toggles the popover; Escape and an outside primary press close
    /// it. Hovering alone never opens it.
    #[test]
    fn a_click_toggles_the_popover_and_escape_or_an_outside_press_closes_it() {
        let app = AppContext::default();
        let items = vec![item(RunningWorkKind::Task, "t1")];
        let open = Rc::new(RefCell::new(false));
        let shared = Rc::new(RefCell::new(RunningWorkPanelState::default()));
        let mut summary = RunningWorkSummary::new(
            items.clone(),
            Rc::clone(&open),
            Rc::clone(&shared),
            None,
            None,
            0.0,
            true,
            &app,
        )
        .finish();
        render_element(&mut summary, vec2f(920.0, 120.0), &app);
        let mut ctx = EventContext::default();
        summary.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(8.0, 8.0),
            },
            &mut ctx,
            &app,
        );
        assert!(!*open.borrow(), "a hover does not open the popover");

        for event in [
            DispatchedEvent::MouseDown {
                position: vec2f(8.0, 8.0),
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: vec2f(8.0, 8.0),
                button: 0,
            },
        ] {
            summary.dispatch_event(&event, &mut ctx, &app);
        }
        assert!(*open.borrow(), "a click opens the popover");

        let (mut opened_popover, open, _) = open_summary(items.clone(), &app);
        render_element(&mut opened_popover, vec2f(920.0, 240.0), &app);
        opened_popover.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert!(!*open.borrow(), "Escape closes the popover");

        let (mut opened_popover, open, _) = open_summary(items, &app);
        render_element(&mut opened_popover, vec2f(920.0, 240.0), &app);
        opened_popover.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(800.0, 300.0),
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(!*open.borrow(), "an outside press closes the popover");
    }

    /// A press on a row names the work it opens, so the app can open the
    /// subagent's tab or the task's output.
    #[test]
    fn a_row_press_opens_the_work_it_names() {
        let app = AppContext::default();
        let item = item(RunningWorkKind::SubAgent, "s1");
        let opened = Rc::new(RefCell::new(Vec::<(RunningWorkKind, String)>::new()));
        let sink = opened.clone();
        let on_open: Rc<RefCell<dyn FnMut(RunningWorkKind, String)>> =
            Rc::new(RefCell::new(move |kind: RunningWorkKind, id: String| {
                sink.borrow_mut().push((kind, id))
            }));
        let open = Rc::new(RefCell::new(true));
        let shared = Rc::new(RefCell::new(RunningWorkPanelState::default()));
        let summary = RunningWorkSummary::new(
            vec![item.clone()],
            Rc::clone(&open),
            shared,
            Some(on_open),
            None,
            0.0,
            true,
            &app,
        )
        .finish();
        // The cards are painted by the frame's hover layer, exactly as the app
        // root mounts them; the test mounts that layer over the summary too.
        let mut element = Stack::new()
            .with_children(vec![summary, HoverChipLayer::new().finish()])
            .finish();
        let commands = render_element(&mut element, vec2f(920.0, 240.0), &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == "work s1" => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the open card draws its name"));
        let mut ctx = EventContext::default();
        for event in [
            DispatchedEvent::MouseDown {
                position: origin + vec2f(2.0, 4.0),
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: origin + vec2f(2.0, 4.0),
                button: 0,
            },
        ] {
            element.dispatch_event(&event, &mut ctx, &app);
        }
        assert_eq!(
            *opened.borrow(),
            vec![(RunningWorkKind::SubAgent, "s1".to_string())],
            "the row reports the child it opens"
        );
        assert!(
            !*open.borrow(),
            "opening the work dismisses the running-work popover"
        );
    }

    /// The panel lists one row per item — mark, title, elapsed — with no
    /// second status line and no trailing chevron; tasks and subagents get
    /// muted headings only together.
    #[test]
    fn the_panel_lists_one_row_per_item_and_groups_only_when_mixed() {
        let app = AppContext::default();
        let tasks_only = vec![
            item(RunningWorkKind::Task, "t1").with_elapsed(std::time::Duration::from_secs(42)),
            item(RunningWorkKind::Task, "t2"),
        ];
        let (summary, _, _) = open_summary(tasks_only, &app);
        let commands = render_element(&mut framed(summary), vec2f(920.0, 300.0), &app);
        let labels = texts(&commands);
        assert!(!labels.iter().any(|text| text == "Tasks"));
        assert!(!labels.iter().any(|text| text == "Subagents"));

        let mixed = vec![
            item(RunningWorkKind::Task, "t1")
                .with_elapsed(std::time::Duration::from_secs(42))
                .with_mark(RunningWorkStatus::Paused),
            item(RunningWorkKind::SubAgent, "s1")
                .with_elapsed(std::time::Duration::from_secs(12))
                .with_mark(RunningWorkStatus::Seen),
            item(RunningWorkKind::SubAgent, "s2"),
        ];
        let (summary, _, _) = open_summary(mixed, &app);
        let commands = render_element(&mut framed(summary), vec2f(920.0, 360.0), &app);
        let labels = texts(&commands);
        for expected in ["Tasks", "Subagents", "work t1", "work s1", "42s", "12s"] {
            assert!(
                labels.iter().any(|text| text == expected),
                "the panel states {expected:?}: {labels:?}"
            );
        }
        for absent in ["chevron-right", "chevron-left", "arrow-up"] {
            assert!(
                !commands.iter().any(
                    |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == absent)
                ),
                "the row carries no trailing {absent:?} affordance"
            );
        }
        assert!(
            !labels.iter().any(|text| text == "running"),
            "the old second muted running line is gone: {labels:?}"
        );
        assert!(
            !labels.iter().any(|text| text == "reading the schema"),
            "the row states the title and clock only: {labels:?}"
        );
        for expected in ["pause", "status-eye", "robot"] {
            assert!(
                commands.iter().any(
                    |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == expected)
                ),
                "the row draws the shared {expected:?} mark"
            );
        }
    }

    /// Every shared mark renders its real glyph on the summary/popover surface:
    /// the two terminal states, the stopwatch, the robot, the grey eye, the
    /// pause glyph and the failure ring. Only the explicit thinking state draws
    /// the shared spinner.
    #[test]
    fn every_shared_mark_renders_its_real_glyph() {
        let cases = [
            (
                RunningWorkKind::Task,
                RunningWorkStatus::TerminalRunning,
                "status-terminal-running",
            ),
            (
                RunningWorkKind::Task,
                RunningWorkStatus::TerminalFinished,
                "status-terminal-finished",
            ),
            (RunningWorkKind::Task, RunningWorkStatus::Timer, "timer"),
            (
                RunningWorkKind::SubAgent,
                RunningWorkStatus::Running,
                "robot",
            ),
            (
                RunningWorkKind::SubAgent,
                RunningWorkStatus::Seen,
                "status-eye",
            ),
            (
                RunningWorkKind::SubAgent,
                RunningWorkStatus::Paused,
                "pause",
            ),
            (
                RunningWorkKind::SubAgent,
                RunningWorkStatus::Failed,
                "circle-x",
            ),
        ];
        for (kind, status, expected) in cases {
            let app = AppContext::default();
            let (summary, _, _) = open_summary(vec![item(kind, "x").with_mark(status)], &app);
            let commands = render_element(&mut framed(summary), vec2f(920.0, 260.0), &app);
            assert!(
                commands.iter().any(
                    |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == expected)
                ),
                "{status:?} draws {expected:?}: {commands:?}"
            );
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawText { text, .. }
                        if crate::elements::SPINNER_FRAMES.contains(&text.as_str())
                )),
                "{status:?} never borrows the thinking spinner"
            );
        }

        let app = AppContext::default();
        let (summary, _, _) = open_summary(
            vec![item(RunningWorkKind::SubAgent, "x").with_mark(RunningWorkStatus::Thinking)],
            &app,
        );
        let commands = render_element(&mut framed(summary), vec2f(920.0, 260.0), &app);
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::DrawIcon { .. })),
            "thinking is the shared ring, not a static icon: {commands:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if color.a == 64
            )),
            "thinking paints the same ring the footer uses"
        );
    }

    /// A hovered popover row is a one-pixel bordered card at the standard row
    /// radius and inset, with no fill band behind it.
    #[test]
    fn a_hovered_row_draws_a_border_and_no_fill_band() {
        let app = AppContext::default();
        app.set_window_size(vec2f(920.0, 620.0));
        let open = Rc::new(RefCell::new(true));
        let shared = Rc::new(RefCell::new(RunningWorkPanelState::default()));
        let on_open: Rc<RefCell<dyn FnMut(RunningWorkKind, String)>> =
            Rc::new(RefCell::new(|_, _| {}));
        let summary =
            RunningWorkSummary::new(
                vec![item(RunningWorkKind::Task, "t1")
                    .with_elapsed(std::time::Duration::from_secs(42))],
                Rc::clone(&open),
                Rc::clone(&shared),
                Some(on_open),
                None,
                0.0,
                true,
                &app,
            )
            .finish();
        let mut element = framed(summary);
        let _ = element.layout(
            SizeConstraint::loose(vec2f(920.0, 620.0)),
            &mut LayoutContext::default(),
            &app,
        );
        // The first paint measures the popover; the second has the pointer on
        // its one row.
        let mut probe = PaintContext::new(Renderer::new());
        element.paint(vec2f(0.0, 0.0), &mut probe, &app);
        let panel = shared.borrow().panel_rect().expect("the popover painted");
        let mut ctx = PaintContext::new(Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = vec2f(
            panel.min_x() + panel.width() * 0.5,
            panel.min_y() + panel.height() * 0.5,
        );
        element.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let border = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    width,
                    corner_radius,
                    ..
                } if (*width - 1.0).abs() < 0.01 && (*corner_radius - ROW_RADIUS).abs() < 0.01 => {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the hovered row draws its 1 px border");
        assert!(
            border.width() > 100.0,
            "the border wraps the row, not a glyph: {border:?}"
        );
        assert!(
            !commands.iter().any(
                |command| matches!(command, RenderCommand::FillRect { rect, .. } if *rect == border)
            ),
            "the border row paints no fill band: {commands:?}"
        );
    }

    /// A long list gets a real internal scroll viewport and the wheel moves it.
    #[test]
    fn many_rows_scroll_inside_the_panel() {
        let app = AppContext::default();
        app.set_window_size(vec2f(600.0, 400.0));
        reset_running_work_scroll();
        let items: Vec<RunningWorkItem> = (0..18)
            .map(|index| {
                item(RunningWorkKind::SubAgent, &format!("s{index}"))
                    .with_elapsed(std::time::Duration::from_secs(20 + index))
            })
            .collect();
        let (summary, _, shared) = open_summary(items, &app);
        render_element(&mut framed(summary), vec2f(600.0, 400.0), &app);
        let panel_rect = shared.borrow().panel_rect().expect("the panel painted");
        let panel = shared.borrow().panel().expect("the panel painted");
        let summary = panel;
        assert!(panel_rect.width() <= 600.0 && panel_rect.height() <= 400.0);
        let scroll = running_work_scroll();
        assert!(
            scroll.borrow().max_offset() > 0.0,
            "eighteen rows overflow the capped panel"
        );

        let mut ctx = EventContext::default();
        summary.borrow_mut().dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(panel_rect.min_x() + 20.0, panel_rect.min_y() + 40.0),
            },
            &mut ctx,
            &app,
        );
        summary.borrow_mut().dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, -120.0),
                precise: false,
            },
            &mut ctx,
            &app,
        );
        assert!(
            scroll.borrow().offset() > 0.0,
            "the wheel scrolls the popover's own body"
        );
    }

    /// The panel is capped to the room above the summary and can never grow
    /// down over the composer.
    #[test]
    fn the_panel_clamps_above_the_summary_inside_the_window() {
        let app = AppContext::default();
        app.set_window_size(vec2f(600.0, 400.0));
        let items: Vec<RunningWorkItem> = (0..12)
            .map(|index| item(RunningWorkKind::Task, &format!("t{index}")))
            .collect();
        let open = Rc::new(RefCell::new(false));
        let shared = Rc::new(RefCell::new(RunningWorkPanelState::default()));
        // First frame: the closed row measures its place near the bottom.
        let mut closed = RunningWorkSummary::new(
            items.clone(),
            Rc::clone(&open),
            Rc::clone(&shared),
            None,
            None,
            0.0,
            true,
            &app,
        )
        .finish();
        let _ = closed.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut paint = PaintContext::new(Renderer::new());
        closed.paint(vec2f(120.0, 340.0), &mut paint, &app);
        assert_eq!(shared.borrow().anchor_top(), Some(340.0));

        *open.borrow_mut() = true;
        let mut opened = RunningWorkSummary::new(
            items,
            Rc::clone(&open),
            Rc::clone(&shared),
            None,
            None,
            0.0,
            true,
            &app,
        )
        .finish();
        let _ = opened.layout(
            SizeConstraint::loose(vec2f(600.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut paint = PaintContext::new(Renderer::new());
        opened.paint(vec2f(120.0, 340.0), &mut paint, &app);
        let panel = shared.borrow().panel_rect().expect("the panel painted");
        assert!(
            panel.min_y() >= PANEL_EDGE,
            "the panel stays inside the window's top edge: {panel:?}"
        );
        assert!(
            panel.max_y() <= 340.0 - PANEL_GAP + 0.01,
            "the panel never covers the summary or the composer below it: {panel:?}"
        );
        assert!(
            panel.max_x() <= 600.0 - PANEL_EDGE + 0.01 && panel.min_x() >= PANEL_EDGE,
            "the panel stays inside the window's sides: {panel:?}"
        );
    }

    /// After the last item finishes with the popover up, the summary settles and
    /// the panel says the list is empty; once dismissed the row is gone.
    #[test]
    fn an_empty_list_settles_the_summary_and_states_nothing_running() {
        let app = AppContext::default();
        let (mut summary, _, _) = open_summary(Vec::new(), &app);
        let commands = render_element(&mut framed(summary), vec2f(920.0, 260.0), &app);
        let labels = texts(&commands);
        for expected in [SETTLED_LABEL, EMPTY_LABEL] {
            assert!(
                labels.iter().any(|text| text == expected),
                "the settled state states {expected:?}: {labels:?}"
            );
        }

        // The transcript drops the row when nothing runs and the popover is
        // closed; that is the IF rule the footer applies.
        let settled = Empty::new().with_size(vec2f(0.0, 0.0)).finish();
        assert!(summary_label(&[]).is_none());
        drop(settled);
    }

    #[test]
    fn the_summary_states_each_form_in_the_exact_grammar() {
        let task = |id: &str| item(RunningWorkKind::Task, id);
        let sub = |id: &str| item(RunningWorkKind::SubAgent, id);

        assert_eq!(summary_label(&[]), None, "nothing running draws nothing");
        assert_eq!(
            summary_label(&[task("t1")]).as_deref(),
            Some("1 task running")
        );
        assert_eq!(
            summary_label(&[task("t1"), task("t2")]).as_deref(),
            Some("2 tasks running")
        );
        assert_eq!(
            summary_label(&[sub("s1")]).as_deref(),
            Some("1 subagent running")
        );
        assert_eq!(
            summary_label(&[sub("s1"), sub("s2")]).as_deref(),
            Some("2 subagents running")
        );
        assert_eq!(
            summary_label(&[task("t1"), sub("s1")]).as_deref(),
            Some("1 task and 1 subagent running")
        );
        assert_eq!(
            summary_label(&[task("t1"), task("t2"), sub("s1"), sub("s2"), sub("s3")]).as_deref(),
            Some("2 tasks and 3 subagents running")
        );
    }
}
