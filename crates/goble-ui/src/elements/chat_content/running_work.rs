//! The running-work summary that closes an agent's reply: one muted line, in the
//! tool row's own ink, saying how much work is still live — `1 task running`,
//! `2 tasks and 3 subagents running`, `1 subagent running` — and the popover its
//! hover opens with one card per item and the control that stops it.
//!
//! The row belongs to the transcript's closing footer, just above the fork and
//! usage affordances. It draws nothing when nothing is running: an idle
//! conversation pays no height for a count of zero.
//!
//! The popover is an overlay, not a row: it hangs above the summary and is
//! painted by the frame's last layer, so the transcript's scroll clip cannot cut
//! it off. The view keeps the shared panel handle and routes a press on it to
//! the panel before the rows behind it see the event (see
//! `ChatView::dispatch_event`), exactly as the composer's slash card does. The
//! panel is the window's open menu while it is up, so an outside primary press
//! or Escape closes it through the shared menu state.

use std::cell::RefCell;
use std::rc::Rc;

use crate::elements::chat_typography;
use crate::elements::conversation_list_item::truncate_with_ellipsis;
use crate::elements::popover;
use crate::elements::{
    AppContext, Chip, Container, CrossAxisAlignment, EdgeInsets, Element, EventContext, Expanded,
    Fill, Flex, HoverRow, Icon, LayoutContext, MainAxisSize, MenuClose, MenuId, MenuPointer,
    Padding, PaintContext, Point, SizeConstraint, Text, SPINNER_FRAMES,
};
use crate::event::{DispatchedEvent, BUTTON_PRIMARY};
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::{ColorToken, SpacingToken};

/// The gap between the summary and the popover hanging above it. The same air
/// the shared popover scale gives every trigger-anchored panel.
const PANEL_GAP: f32 = popover::GAP;
/// The popover's label in the window's shared open-menu state.
const MENU_ID: MenuId = "chat.running-work";
/// The widest the card list grows: the shared popover scale's ceiling. The
/// cards carry a name, a status, an icon and a Stop on one line, so they take
/// the full band rather than the narrower stat-dialog minimum.
const PANEL_MAX_WIDTH: f32 = 440.0;
/// One card's own padding.
const CARD_PADDING: EdgeInsets = EdgeInsets {
    left: 8.0,
    top: 6.0,
    right: 8.0,
    bottom: 6.0,
};
/// One card's corner radius.
const CARD_RADIUS: f32 = 8.0;
/// The stop control's glyph.
const STOP_ICON_SIZE: f32 = 12.0;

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
    /// The id the stop control carries back: a tool call's id for a task, the
    /// child's conversation id for a subagent.
    pub id: String,
    pub kind: RunningWorkKind,
    /// The row's one-line name: the task's own description or the child's.
    pub name: String,
    /// The state the card states beside the name (`running · 43s`, the child's
    /// activity, `Waiting for response…`).
    pub status: String,
    /// The work's own clock, when the app observed it. The summary's one line
    /// states the longest-running item's time; the card keeps its status text
    /// as the detailed reading.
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
            elapsed: None,
        }
    }

    /// Attach the observed elapsed time, which the summary line draws once.
    pub fn with_elapsed(mut self, elapsed: std::time::Duration) -> Self {
        self.elapsed = Some(elapsed);
        self
    }

    /// The glyph the card leads with: the same marks the side panel's task rows
    /// use for a command and a child.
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
}

impl RunningWorkPanelState {
    /// The open panel at `position`, when its painted rect holds the pointer.
    pub fn panel_at(&self, position: Vector2F) -> Option<Rc<RefCell<Box<dyn Element>>>> {
        let rect = self.rect?;
        rect_contains(rect, position)
            .then(|| self.panel.clone())
            .flatten()
    }

    fn clear(&mut self) {
        self.panel = None;
        self.rect = None;
    }
}

/// The muted summary row and, while the pointer is over it, the floating list
/// of the work it counts.
pub struct RunningWorkSummary {
    items: Vec<RunningWorkItem>,
    trigger: Box<dyn Element>,
    panel: Option<Rc<RefCell<Box<dyn Element>>>>,
    /// The app-owned open flag, so a hover survives the per-frame rebuild.
    open: Rc<RefCell<bool>>,
    /// The view's handle on the panel and its painted rect.
    shared: Rc<RefCell<RunningWorkPanelState>>,
    panel_size: Option<Vector2F>,
    panel_origin: Vector2F,
    panel_rect: Option<RectF>,
    trigger_rect: Option<RectF>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl RunningWorkSummary {
    /// Build the row for `items` and, when the app-owned flag is open, the panel
    /// it hangs above. `on_open`/`on_stop` receive the item's kind and id.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        items: Vec<RunningWorkItem>,
        open: Rc<RefCell<bool>>,
        shared: Rc<RefCell<RunningWorkPanelState>>,
        on_open: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        on_stop: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        spinner_phase: f32,
        animations: bool,
        app: &AppContext,
    ) -> Self {
        let trigger = Self::build_trigger(&items, spinner_phase, animations, app);
        let panel = (*open.borrow()).then(|| {
            Rc::new(RefCell::new(Self::build_panel(
                &items,
                on_open.clone(),
                on_stop.clone(),
                app,
            )))
        });
        Self {
            items,
            trigger,
            panel,
            open,
            shared,
            panel_size: None,
            panel_origin: Vector2F::zero(),
            panel_rect: None,
            trigger_rect: None,
            size: None,
            origin: None,
        }
    }

    /// The muted one-line row: a live spinner, the exact count grammar, the
    /// names of the first few items and the longest-running clock, in the same
    /// quiet ink and type as a tool row, with no band while it rests.
    fn build_trigger(
        items: &[RunningWorkItem],
        spinner_phase: f32,
        animations: bool,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let label = summary_label(items).unwrap_or_default();
        let quiet = chat_typography::chat_ink_quiet(app);
        let count = SPINNER_FRAMES.len();
        let index = (spinner_phase.rem_euclid(1.0) * count as f32) as usize;
        let frame = SPINNER_FRAMES[if animations { index.min(count - 1) } else { 0 }];
        // Names are the count's evidence, not a second list: the first two
        // one-line names, then `+N` for the rest. The popover carries them all.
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
        let mut line = label;
        if !names.is_empty() {
            line.push_str(" · ");
            line.push_str(&names.join(", "));
        }
        if let Some(elapsed) = items.iter().filter_map(|item| item.elapsed).max() {
            line.push_str(" · ");
            line.push_str(&super::format_elapsed(elapsed));
        }
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(chat_typography::GLYPH_GAP)
            .with_child(
                Text::new(frame.to_string())
                    .with_theme_color(ColorToken::Warning, app)
                    .with_font_family(chat_typography::chat_font(app))
                    .with_font_size(chat_typography::ROW_SIZE)
                    .with_line_height(chat_typography::ROW_LH)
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

    /// The floating list: one quiet card per item, each with its icon, name,
    /// status and the control that stops it.
    fn build_panel(
        items: &[RunningWorkItem],
        on_open: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        on_stop: Option<Rc<RefCell<dyn FnMut(RunningWorkKind, String) + 'static>>>,
        app: &AppContext,
    ) -> Box<dyn Element> {
        let mut rows = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(app.theme.spacing_px(SpacingToken::Xs));
        let family = chat_typography::chat_font(app);
        for item in items {
            let icon = Icon::new(item.icon())
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish();
            let name = Text::new(if item.name.trim().is_empty() {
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
            let status = Text::new(item.status.as_str())
                .with_theme_color(ColorToken::Muted, app)
                .with_font_family(family)
                .with_font_size(chat_typography::SMALL_SIZE)
                .with_line_height(chat_typography::SMALL_LH)
                .with_max_lines(1)
                .finish();
            let stop = Chip::flat(
                Padding::new(
                    Flex::row()
                        .with_cross_axis_alignment(CrossAxisAlignment::Center)
                        .with_spacing(4.0)
                        .with_child(
                            Icon::new("stop")
                                .with_size(STOP_ICON_SIZE)
                                .with_theme_color(ColorToken::Error, app)
                                .finish(),
                        )
                        .with_child(
                            Text::new("Stop")
                                .with_theme_color(ColorToken::Error, app)
                                .with_font_family(family)
                                .with_font_size(chat_typography::SMALL_SIZE)
                                .with_line_height(chat_typography::SMALL_LH)
                                .with_max_lines(1)
                                .finish(),
                        )
                        .finish(),
                    EdgeInsets::new(4.0, 2.0, 0.0, 2.0),
                )
                .finish(),
            );
            let stop = match on_stop.clone() {
                Some(callback) => {
                    let kind = item.kind;
                    let id = item.id.clone();
                    stop.with_on_click(move || (callback.borrow_mut())(kind, id.clone()))
                }
                None => stop,
            };
            let line = Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(8.0)
                .with_child(icon)
                .with_child(Expanded::new(name).with_flex(1.0).finish())
                .with_child(status)
                .with_child(stop.finish())
                .finish();
            // The card itself opens the work it names; Stop stays its own
            // trailing control, so stopping never also opens.
            let line: Box<dyn Element> = match on_open.clone() {
                Some(callback) => {
                    let kind = item.kind;
                    let id = item.id.clone();
                    HoverRow::new(line)
                        .with_corner_radius(CARD_RADIUS)
                        .with_hover_token(ColorToken::SurfaceRaised)
                        .with_on_click(move || (callback.borrow_mut())(kind, id.clone()))
                        .finish()
                }
                None => line,
            };
            rows = rows.with_child(
                Container::new(line)
                    .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
                    .with_border(chat_typography::card_border(app))
                    .with_corner_radius(CARD_RADIUS)
                    .with_padding(CARD_PADDING)
                    .finish(),
            );
        }
        Container::new(rows.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_border(chat_typography::card_border(app))
            .with_corner_radius(popover::RADIUS)
            .with_padding(EdgeInsets::uniform(popover::PADDING))
            .finish()
    }

    fn close_handle(&self) -> MenuClose {
        let open = Rc::clone(&self.open);
        let shared = Rc::clone(&self.shared);
        Rc::new(RefCell::new(move || {
            *open.borrow_mut() = false;
            shared.borrow_mut().clear();
        }))
    }

    /// Whether `position` is on the trigger or on the panel, and on the straight
    /// corridor between them: moving up from the row into the card keeps the
    /// popover open.
    fn over_summary(&self, position: Vector2F) -> bool {
        if self
            .trigger_rect
            .is_some_and(|rect| rect_contains(rect, position))
        {
            return true;
        }
        let Some(panel) = self.panel_rect else {
            return false;
        };
        if rect_contains(panel, position) {
            return true;
        }
        let Some(trigger) = self.trigger_rect else {
            return false;
        };
        let left = trigger.min_x().min(panel.min_x());
        let right = trigger.max_x().max(panel.max_x());
        let top = panel.max_y();
        let bottom = trigger.min_y();
        position.x >= left && position.x <= right && position.y >= top && position.y <= bottom
    }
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
            let available = if constraint.max.x.is_finite() {
                constraint.max.x
            } else {
                PANEL_MAX_WIDTH
            };
            let width = available
                .min(PANEL_MAX_WIDTH)
                .max(popover::MIN_WIDTH.min(available));
            let height = if constraint.max.y.is_finite() {
                constraint.max.y.min(popover::MAX_HEIGHT)
            } else {
                popover::MAX_HEIGHT
            };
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

        // The pointer may have left the row and the card between events; a
        // paint closes a popover the pointer is no longer on, so it cannot hang
        // over an idle transcript.
        if *self.open.borrow()
            && ctx.cursor_inside
            && self.panel_rect.is_some()
            && !self.over_summary(ctx.cursor_position)
        {
            *self.open.borrow_mut() = false;
            self.shared.borrow_mut().clear();
        }

        let (Some(panel), Some(panel_size), Some(trigger_rect)) =
            (self.panel.as_ref(), self.panel_size, trigger_rect)
        else {
            self.panel_rect = None;
            self.shared.borrow_mut().clear();
            return;
        };
        if !*self.open.borrow() {
            self.panel_rect = None;
            self.shared.borrow_mut().clear();
            return;
        }
        let mut at = vec2f(
            origin.x + self.panel_origin.x,
            origin.y + self.panel_origin.y,
        );
        if at.y < 0.0 {
            at.y = 0.0;
        }
        let panel_rect = rectf(at.x, at.y, panel_size.x, panel_size.y);
        self.panel_rect = Some(panel_rect);
        *self.shared.borrow_mut() = RunningWorkPanelState {
            panel: Some(Rc::clone(panel)),
            rect: Some(panel_rect),
        };
        app.hover_chips
            .borrow_mut()
            .push_shared(at, Rc::clone(panel));

        // The panel is the window's menu while it is up: an outside primary
        // press or Escape closes it through this handle, and the pointer on it
        // belongs to it rather than to the transcript behind it.
        if app.open_menus.id() != Some(MENU_ID) {
            app.open_menus.open(MENU_ID, self.close_handle());
        }
        app.open_menus.report(
            MENU_ID,
            self.close_handle(),
            vec![panel_rect],
            MenuPointer::Paint,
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
        let Some(position) = pointer else {
            return false;
        };
        if self
            .panel_rect
            .is_some_and(|rect| rect_contains(rect, position))
        {
            if let Some(panel) = self.panel.as_ref() {
                panel.borrow_mut().dispatch_event(event, ctx, app);
            }
            return true;
        }
        let Some(trigger) = self.trigger_rect else {
            return false;
        };
        let inside_trigger = rect_contains(trigger, position);
        match event {
            DispatchedEvent::MouseMove { .. } => {
                if inside_trigger {
                    *self.open.borrow_mut() = true;
                } else if *self.open.borrow() && !self.over_summary(position) {
                    *self.open.borrow_mut() = false;
                    self.shared.borrow_mut().clear();
                }
                // Hover is never consumed: the row under the pointer still sees
                // the move, and the app's frame resolves the paint hover.
                false
            }
            DispatchedEvent::MouseDown { button, .. } | DispatchedEvent::MouseUp { button, .. }
                if *button == BUTTON_PRIMARY && inside_trigger =>
            {
                *self.open.borrow_mut() = true;
                true
            }
            DispatchedEvent::MouseDown {
                button: BUTTON_PRIMARY,
                ..
            } => {
                *self.open.borrow_mut() = false;
                self.shared.borrow_mut().clear();
                false
            }
            _ => false,
        }
    }
}

impl RunningWorkKind {
    /// The one-line word a card's name falls back to.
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

    fn item(kind: RunningWorkKind, id: &str) -> RunningWorkItem {
        RunningWorkItem::new(id, kind, format!("work {id}"), "running")
    }

    /// The summary row itself carries the live spinner, the count line, the
    /// first names and the longest observed clock; the popover's cards carry
    /// the Open and Stop controls. This is the compact end-of-chat reading, not
    /// a second list.
    #[test]
    fn the_summary_states_a_spinner_names_and_the_longest_clock() {
        use crate::elements::EventContext;
        use crate::event::DispatchedEvent;
        use crate::geometry::vec2f;
        use crate::test_util::render_element;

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
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                crate::render::RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| text == "◐"),
            "a live summary leads with the spinner frame: {texts:?}"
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

    /// A press on a card names the work it opens, so the app can open the
    /// subagent's tab or the task's output. Stop remains its own trailing
    /// control.
    #[test]
    fn a_card_press_opens_the_work_it_names() {
        use crate::elements::{Element, EventContext};
        use crate::event::DispatchedEvent;
        use crate::geometry::vec2f;
        use crate::test_util::render_element;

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
            open,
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
        let mut element = crate::elements::Stack::new()
            .with_children(vec![
                summary,
                crate::elements::HoverChipLayer::new().finish(),
            ])
            .finish();
        let commands = render_element(&mut element, vec2f(920.0, 240.0), &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                crate::render::RenderCommand::DrawText { origin, text, .. }
                    if text == "work s1" =>
                {
                    Some(*origin)
                }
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
            "the card reports the child it opens"
        );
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
