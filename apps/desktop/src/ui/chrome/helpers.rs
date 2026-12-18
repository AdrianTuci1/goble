use super::controls::{
    overview_section_header, overview_section_rule, section_collapsed, HoverInk, OverviewAction,
    OverviewSeeAll,
};
use super::*;

/// The text the Background Task Output tab copies: the selected run's own
/// captured output, or every run's output when nothing is selected. A task
/// that produced no output copies nothing: the detail states `Empty log`
/// instead of inventing text from the row title.
pub(super) fn task_output_text(state: &UiSnapshot) -> String {
    let tasks = state
        .pane_background_tasks
        .get(&state.active_pane_id)
        .cloned()
        .unwrap_or_default();
    if tasks.is_empty() {
        return String::new();
    }
    let selected = state
        .side_task_output
        .as_deref()
        .and_then(|id| tasks.iter().find(|task| task.id == id));
    match selected {
        Some(task) => task.output.clone(),
        None => tasks
            .iter()
            .map(|task| task.output.clone())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}

/// The one task the detail draws: the rail's selected run, or the newest run
/// when nothing is selected.
fn selected_task(state: &UiSnapshot) -> Option<&crate::state::BackgroundTaskRecord> {
    let tasks = state.pane_background_tasks.get(&state.active_pane_id)?;
    state
        .side_task_output
        .as_deref()
        .and_then(|id| tasks.iter().find(|task| task.id == id))
        .or_else(|| tasks.first())
}

thread_local! {
    /// The task detail's scroll offset. The element tree is rebuilt every
    /// frame, so the offset lives beyond the element: a long captured log keeps
    /// the position the user scrolled it to, under the pinned header.
    static TASK_DETAIL_SCROLL: Rc<RefCell<ScrollState>> =
        Rc::new(RefCell::new(ScrollState::default()));
    /// The task the offset belongs to. Selecting another run starts its log at
    /// the top instead of inheriting the previous task's position.
    static TASK_DETAIL_TASK: RefCell<Option<String>> = RefCell::new(None);
}

/// Reset the session-only task-detail scroll state (previews/tests).
#[cfg(test)]
pub(super) fn reset_menu_session_state() {
    TASK_DETAIL_SCROLL.with(|scroll| scroll.borrow_mut().reset());
    TASK_DETAIL_TASK.with(|task| *task.borrow_mut() = None);
}

/// The task detail's scroll state, reset when the selected run changes.
fn task_detail_scroll(task_id: Option<&str>) -> Rc<RefCell<ScrollState>> {
    TASK_DETAIL_TASK.with(|open| {
        let mut open = open.borrow_mut();
        let changed = open.as_deref() != task_id;
        if changed {
            TASK_DETAIL_SCROLL.with(|scroll| scroll.borrow_mut().reset());
            *open = task_id.map(str::to_string);
        }
    });
    TASK_DETAIL_SCROLL.with(Rc::clone)
}

/// Reset the task detail's session-only scroll offset. Preview and test
/// scenes share the process-wide state, so a scene that starts scrolled must
/// be able to put it back before its own measuring frame.
#[doc(hidden)]
pub fn preview_reset_task_detail_scroll() {
    TASK_DETAIL_SCROLL.with(|scroll| scroll.borrow_mut().reset());
    TASK_DETAIL_TASK.with(|open| *open.borrow_mut() = None);
}

/// Move the real task-detail scroll offset to `fraction` of its measured
/// range. Previews use it after the measuring frame to render a long log
/// scrolled under its pinned header, exactly as a wheel would move it.
#[doc(hidden)]
pub fn preview_scroll_task_detail_to(fraction: f32) {
    let scroll = TASK_DETAIL_SCROLL.with(Rc::clone);
    let mut state = scroll.borrow_mut();
    let max = state.max_offset();
    state.scroll_by(max * fraction.clamp(0.0, 1.0));
}

/// The command/title the detail header draws. The call's exact command wins;
/// a task with no command line (a timer, a lookup) is named by its row title.
fn task_detail_command(task: &crate::state::BackgroundTaskRecord) -> String {
    let command = task.command.trim();
    if command.is_empty() {
        if task.description.trim().is_empty() {
            "Background task".to_string()
        } else {
            task.description.clone()
        }
    } else {
        task.command.clone()
    }
}

/// The muted status/elapsed line under the command: `Running · 12s`,
/// `Completed · 3.2s`, or the bare status when the app never saw the start.
fn task_detail_status(task: &crate::state::BackgroundTaskRecord) -> String {
    match task.elapsed {
        Some(elapsed) => format!(
            "{} · {}",
            task.status_label(),
            goble_ui::elements::chat_content::format_elapsed(elapsed)
        ),
        None => task.status_label().to_string(),
    }
}

/// The pinned task-detail header: the exact command (or the task's title when
/// the call had none), its status and measured time, closed by a full-width
/// one-pixel rule. The caller puts this above the scrolling log, so the rule
/// cuts across the header and the log travels beneath it.
fn task_detail_header(
    app: &AppContext,
    task: Option<&crate::state::BackgroundTaskRecord>,
) -> Box<dyn Element> {
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(4.0);
    match task {
        Some(task) => {
            column = column
                .with_child(
                    Text::new(task_detail_command(task))
                        .with_font_family(FontFamily::Mono)
                        .with_font_size(12.5)
                        .with_line_height(1.35)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_child(
                    Text::new(task_detail_status(task))
                        .with_font_family(FontFamily::Mono)
                        .with_font_size(11.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .with_max_lines(1)
                        .finish(),
                );
        }
        None => {
            column = column.with_child(
                Text::new("Background Task Output")
                    .with_font_family(FontFamily::Mono)
                    .with_font_size(12.5)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            );
        }
    }
    column = column.with_child(Divider::horizontal().finish());
    Container::new(column.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_padding(EdgeInsets::new(12.0, 9.0, 12.0, 0.0))
        .finish()
}

/// One parsed output line: either plain captured text, or the terminal's own
/// styled runs for a line that carried SGR escapes.
enum TaskDetailLine {
    Plain(String),
    Ansi(Vec<goble_ui::elements::chat_content::ansi::AnsiRun>),
}

/// Parse the captured log once. Plain output keeps its exact lines as single
/// text runs; an ANSI stream is parsed by the terminal's own line sink, so the
/// colours survive and the escape bytes are never painted literally.
fn task_detail_lines(output: &str) -> Vec<TaskDetailLine> {
    if goble_ui::elements::chat_content::ansi::has_escape(output) {
        goble_ui::elements::chat_content::ansi::parse(output)
            .into_iter()
            .map(TaskDetailLine::Ansi)
            .collect()
    } else {
        output
            .lines()
            .map(|line| TaskDetailLine::Plain(line.to_string()))
            .collect()
    }
}

/// One output line. Plain text stays a single `Text` run; a line carrying SGR
/// escapes is drawn from the terminal's styled runs. Every run is monospace
/// and wraps inside the log column.
fn task_detail_output_line(app: &AppContext, line: &TaskDetailLine) -> Box<dyn Element> {
    match line {
        TaskDetailLine::Plain(line) if line.is_empty() => Text::new(" ")
            .with_font_family(FontFamily::Mono)
            .with_font_size(11.5)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
        TaskDetailLine::Plain(line) => Text::new(line.clone())
            .with_font_family(FontFamily::Mono)
            .with_font_size(11.5)
            .with_line_height(1.42)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
        TaskDetailLine::Ansi(runs) if runs.is_empty() => Text::new(" ")
            .with_font_family(FontFamily::Mono)
            .with_font_size(11.5)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
        TaskDetailLine::Ansi(runs) => {
            let spans: Vec<goble_ui::elements::TextSpan> = runs
                .iter()
                .map(|run| {
                    goble_ui::elements::TextSpan::plain(run.text.clone())
                        .with_family(FontFamily::Mono)
                        .with_color(
                            run.color
                                .unwrap_or_else(|| app.theme.color(ColorToken::Text)),
                        )
                        .with_weight(if run.bold {
                            FontWeight::Bold
                        } else {
                            FontWeight::Regular
                        })
                        .with_italic(run.italic)
                        .with_underline(run.underline)
                        .with_strikeout(run.strikeout)
                })
                .collect();
            goble_ui::elements::InlineText::new(spans)
                .with_font_size(11.5)
                .with_line_height(1.42)
                .finish()
        }
    }
}

/// The task detail's scrolling log: the captured output line by line with a
/// muted number gutter, or the muted `Empty log` state when the run produced
/// nothing. It never falls back to a shell, a prompt or a black terminal.
fn task_detail_body(
    app: &AppContext,
    task: Option<&crate::state::BackgroundTaskRecord>,
) -> Box<dyn Element> {
    let output = task.map(|task| task.output.as_str()).unwrap_or_default();
    let lines = if output.trim().is_empty() {
        Vec::new()
    } else {
        task_detail_lines(output)
    };
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(1.0);
    if lines.is_empty() {
        column = column.with_child(
            Container::new(
                Text::new("Empty log")
                    .with_font_family(FontFamily::Mono)
                    .with_font_size(11.5)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(0.0, 4.0, 0.0, 0.0))
            .finish(),
        );
    } else {
        // A longer log needs a wider gutter, so the number never clips into the
        // text when the run has four or five-digit line numbers.
        let digits = lines.len().to_string().len();
        let gutter = (digits as f32 * 6.8 + 10.0).max(28.0);
        for (index, line) in lines.iter().enumerate() {
            column = column.with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Start)
                    .with_spacing(10.0)
                    .with_child(
                        ConstrainedBox::new(
                            Text::new(format!("{}", index + 1))
                                .with_font_family(FontFamily::Mono)
                                .with_font_size(11.0)
                                .with_theme_color(ColorToken::Muted, app)
                                .finish(),
                        )
                        .with_width(gutter)
                        .finish(),
                    )
                    .with_child(Expanded::new(task_detail_output_line(app, line)).finish())
                    .finish(),
            );
        }
    }
    Container::new(column.finish())
        .with_padding(EdgeInsets::new(10.0, 8.0, 10.0, 12.0))
        .finish()
}

/// IZ2: the Background Task Output body is a TASK DETAIL, not a terminal. A
/// pinned header names the exact command and its status/time over a one-pixel
/// rule; only the captured log scrolls beneath it. There is no PTY, prompt,
/// cursor or input here.
pub(super) fn task_output_view(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let task = selected_task(state);
    let scroll = task_detail_scroll(task.map(|task| task.id.as_str()));
    let header = task_detail_header(app, task);
    let body = Scrollable::new(task_detail_body(app, task), Axis::Vertical)
        .with_state(scroll)
        .with_scrollbar(true)
        .finish();
    goble_ui::elements::PinnedScrollBody::new(header, body).finish()
}

/// AF: Terminal / Task Output body with the shared Terminals + Background Tasks
/// rail on the right, separated by one full-height rule.
pub(super) fn side_body_with_rail(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    body: Box<dyn Element>,
) -> Box<dyn Element> {
    let rail = side_tasks_rail(app, state, actions);
    let rule = ConstrainedBox::new(
        Container::new(
            Flex::column()
                .with_main_axis_size(MainAxisSize::Max)
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::Border)))
        .finish(),
    )
    .with_width(1.0)
    .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(body).finish())
        .with_child(rule)
        .with_child(rail)
        .finish()
}

/// The terminal panes the active space's tree explicitly holds. These are the
/// only sessions the rail may list besides the panel's own terminal: a dock or
/// another space's shell is not a second terminal the panel asked for.
fn active_terminal_leaf_ids(state: &UiSnapshot) -> Vec<u64> {
    let Some(space) = state.spaces.get(state.active_space) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    crate::state::collect_leaf_pane_ids(&space.root, &mut ids);
    ids.retain(|id| space.root.leaf_kind(*id) == Some(&PaneKind::Terminal));
    ids
}

pub(super) fn side_tasks_rail(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    // IC: exactly the panel's one attached terminal, plus any terminal panes
    // the active space explicitly holds. Re-opening Terminal cannot grow this
    // list, and a second entry exists only when the user made a terminal pane.
    let terminal_ids = state.side_terminal_ids.clone();
    let active_index = terminal_ids
        .iter()
        .position(|id| *id == state.side_terminal_pane)
        .unwrap_or(0);
    let previous = terminal_ids
        .get(
            active_index
                .wrapping_sub(1)
                .min(terminal_ids.len().saturating_sub(1)),
        )
        .copied();
    let next = terminal_ids
        .get((active_index + 1) % terminal_ids.len().max(1))
        .copied();
    let on_side = actions.on_side_tab.clone();
    let prev_button = TopbarButton::new(
        Icon::new("chevron-up")
            .with_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(20.0)
    .with_on_click(move || {
        if let Some(id) = previous {
            (on_side.borrow_mut())(SideTabAction::SelectTerminal(id));
        }
    })
    .finish();
    let on_side = actions.on_side_tab.clone();
    let next_button = TopbarButton::new(
        Icon::new("chevron-down")
            .with_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(20.0)
    .with_on_click(move || {
        if let Some(id) = next {
            (on_side.borrow_mut())(SideTabAction::SelectTerminal(id));
        }
    })
    .finish();
    let header = rail_section_heading(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(section_header(app, "Terminals", terminal_ids.len()))
            .with_child(Spacer::new().finish())
            .with_child(prev_button)
            .with_child(next_button)
            .finish(),
    );
    let mut terminals = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(SIDEBAR_ROW_GAP)
        .with_child(header);
    let leaf_ids = active_terminal_leaf_ids(state);
    for id in &terminal_ids {
        // The panel's attached terminal is the shell itself, named like the
        // tab's `zsh` label; a terminal pane keeps its own conversation title.
        let title = if *id == state.side_terminal_pane {
            "zsh".to_string()
        } else {
            state
                .pane_titles
                .get(id)
                .cloned()
                .unwrap_or_else(|| "Terminal".to_string())
        };
        let on_select = actions.on_side_tab.clone();
        let select_id = *id;
        // The terminal card is the background-task card's anatomy: its icon,
        // then the one-line title, with no `running`/elapsed line under it.
        let mut content = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(SIDEBAR_LABEL_GAP)
            .with_child(
                Icon::new("terminal-square")
                    .with_size(16.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Expanded::new(
                    Text::new(title)
                        .with_font_size(SIDEBAR_TITLE_SIZE)
                        .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                        .with_theme_color(ColorToken::Text, app)
                        .with_max_lines(1)
                        .finish(),
                )
                .finish(),
            );
        // Only a real terminal pane owns a pane to close. The panel's own
        // attached shell may be a chat pane's session and must never close
        // that chat when the rail's control is pressed.
        if leaf_ids.contains(id) {
            let on_close = actions.on_close_pane.clone();
            let on_select_close = actions.on_pane_activate.clone();
            let close_id = *id;
            content = content.with_child(
                Tooltip::new(
                    TopbarButton::new(
                        Icon::new("x")
                            .with_size(10.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_size(18.0)
                    .with_on_click(move || {
                        (on_select_close.borrow_mut())(close_id);
                        (on_close.borrow_mut())();
                    })
                    .finish(),
                    "Close terminal",
                )
                .with_position(TooltipPosition::Below)
                .finish(),
            );
        }
        terminals = terminals.with_child(overview_card_row(
            content.finish(),
            *id == state.side_terminal_pane,
            move || (on_select.borrow_mut())(SideTabAction::SelectTerminal(select_id)),
        ));
    }
    // IC: the rail lists only the terminals and the background tasks that have
    // run. It deliberately has no Artifacts (or any other Overview) section.
    let tasks = state
        .pane_background_tasks
        .get(&state.active_pane_id)
        .cloned()
        .unwrap_or_default();
    let mut body = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(SIDEBAR_ROW_GAP)
        .with_child(rail_section_heading(section_header(
            app,
            "Background Tasks",
            tasks.len(),
        )));
    if tasks.is_empty() {
        // IC: an honest empty state when nothing has run, instead of an empty
        // section that looks like a rendering failure.
        body = body.with_child(
            Container::new(muted_line(app, "No background tasks"))
                .with_padding(EdgeInsets::new(12.0, 4.0, 8.0, 4.0))
                .finish(),
        );
    } else {
        let on_side = actions.on_side_tab.clone();
        for task in &tasks {
            // The shared marks: a running terminal or the finished terminal
            // (its own distinct glyph); a non-zero exit is still finished.
            let mark = goble_ui::elements::StatusMark::new(
                goble_ui::elements::StatusMarkKind::for_terminal(
                    task.is_running(),
                    task.status == goble_core::harness::ToolCallStatus::Error,
                ),
            );
            // Cards keep the task's descriptive row name; only the general
            // topbar tab uses the exact command line.
            let label = if task.description.trim().is_empty() {
                task.title().to_string()
            } else {
                task.description.clone()
            };
            let on_side = on_side.clone();
            let id = task.id.clone();
            let selected = state.side_task_output.as_deref() == Some(task.id.as_str());
            // The card is status icon + title only: no `running`, no
            // `finished`, no elapsed seconds and no second line.
            let content = Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(SIDEBAR_LABEL_GAP)
                .with_child(mark.with_size(SIDEBAR_LEADING_SLOT_W).finish())
                .with_child(
                    Expanded::new(
                        Text::new(label)
                            .with_font_size(SIDEBAR_TITLE_SIZE)
                            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                            .with_theme_color(ColorToken::Text, app)
                            .with_max_lines(1)
                            .finish(),
                    )
                    .finish(),
                )
                .finish();
            body = body.with_child(overview_card_row(content, selected, move || {
                (on_side.borrow_mut())(SideTabAction::OpenTaskOutput(id.clone()));
            }));
        }
    }
    let column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(1.0)
        .with_child(terminals.finish())
        .with_child(body.finish());
    let scroll = Scrollable::new(column.finish(), Axis::Vertical).finish();
    let rail = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(scroll).finish())
        .finish();
    ConstrainedBox::new(
        Container::new(rail)
            .with_border(Border::left(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .finish(),
    )
    .with_width(188.0)
    .finish()
}

pub(super) fn panel_row(
    app: &AppContext,
    icon: &'static str,
    label: &str,
    disabled: bool,
    trailing: Option<&'static str>,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Icon::new(icon)
                .with_size(15.0)
                .with_theme_color(
                    if disabled {
                        ColorToken::Border
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .finish(),
        )
        .with_child(
            Text::new(label)
                .with_font_size(SIDEBAR_TITLE_SIZE)
                .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                .with_theme_color(
                    if disabled {
                        ColorToken::Muted
                    } else {
                        ColorToken::Text
                    },
                    app,
                )
                .finish(),
        )
        .with_child(Spacer::new().finish());
    if let Some(trailing) = trailing {
        row = row.with_child(
            Icon::new(trailing)
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    row.finish()
}

/// 1423: one card row inside an Overview section, on exactly the anatomy of a
/// sidebar conversation card: a 32 pt row, the card inset 3 pt from the row box
/// with a 12 pt radius, 9/8 pt inner padding, the 20 pt title line and the
/// sidebar's own Hover/Selected tokens. It has no geometry of its own.
pub(crate) fn overview_card_row(
    content: Box<dyn Element>,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    let vertical = (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0;
    Padding::new(
        HoverRow::new(content)
            .with_padding(EdgeInsets::new(
                SIDEBAR_ROW_PADDING_START,
                vertical,
                SIDEBAR_ROW_PADDING_END,
                vertical,
            ))
            .with_corner_radius(SIDEBAR_ROW_RADIUS)
            .with_fill_width()
            .with_selected(selected)
            .with_on_click(on_click)
            .finish(),
        EdgeInsets::new(SIDEBAR_PAINT_INSET, 0.0, SIDEBAR_PAINT_INSET, 0.0),
    )
    .finish()
}

/// HK: a card title on the conversation card's 14 pt/20 pt line. The label is
/// cut with an ellipsis at the width the card leaves it, so a very long
/// artifact/question/task name never wraps, never pushes the row taller and
/// never reaches the trailing meta or the chevron.
pub(super) struct OverviewCardLabel {
    text: String,
    child: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl OverviewCardLabel {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            child: None,
            size: None,
            origin: None,
        }
    }
}

impl Element for OverviewCardLabel {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let label = truncate_with_ellipsis(
            &self.text,
            SIDEBAR_TITLE_SIZE,
            SIDEBAR_TITLE_LINE,
            constraint.max.x,
        );
        let mut child = Text::new(label)
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish();
        let size = child.layout(constraint, ctx, app);
        self.child = Some(child);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// 1423: the text hierarchy every section card shares with a conversation
/// card: a 14 pt/20 pt title and an optional 10 pt/16 pt trailing meta.
pub(super) fn overview_card_title(_app: &AppContext, text: String) -> Box<dyn Element> {
    Expanded::new(OverviewCardLabel::new(text).finish()).finish()
}

pub(super) fn overview_card_meta(app: &AppContext, text: String) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(SIDEBAR_MUTED_SIZE)
        .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .with_max_lines(1)
        .finish()
}

/// 1423: the three section-card anatomies, all routed through
/// [`overview_card_row`] so the eyebrow/icon/title/meta columns line up with
/// the sidebar's leading slot and label grid.
pub(super) fn overview_icon_card(
    app: &AppContext,
    icon: &'static str,
    title: String,
    meta: Option<String>,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    overview_icon_card_with_leading(
        app,
        Icon::new(icon)
            .with_size(SIDEBAR_LEADING_SLOT_W)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        title,
        meta,
        selected,
        on_click,
    )
}

/// One Overview card whose leading slot is a caller-built mark instead of a
/// static icon. The subagent roster uses it for the small status robot, while
/// every other card keeps its icon.
pub(super) fn overview_icon_card_with_leading(
    app: &AppContext,
    leading: Box<dyn Element>,
    title: String,
    meta: Option<String>,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(SIDEBAR_LABEL_GAP)
        .with_child(
            ConstrainedBox::new(leading)
                .with_width(SIDEBAR_LEADING_SLOT_W)
                .with_height(SIDEBAR_LEADING_SLOT_W)
                .finish(),
        )
        .with_child(overview_card_title(app, title));
    if let Some(meta) = meta {
        row = row.with_child(overview_card_meta(app, meta));
    }
    overview_card_row(row.finish(), selected, on_click)
}

/// 1423/HM: one live Overview section, built by BOTH the popover and the right
/// side panel. The block is the same component at either width: the section's
/// horizontal rule, its muted-until-hovered title and count, then the
/// sidebar-card rows and the optional "See all" on the popover's own 2 pt grid.
/// A section with no content is never built, so an empty section draws neither
/// rule, title nor rows. The fold lives in the shared `collapsed_sections`
/// cell, so a section folded in one surface is folded in the other.
pub(super) fn overview_section_block(
    app: &AppContext,
    state: &UiSnapshot,
    label: &str,
    count: usize,
    collapse_key: &'static str,
    on_toggle: Rc<RefCell<dyn FnMut(String)>>,
    rows: Vec<Box<dyn Element>>,
    see_all: Option<Box<dyn Element>>,
) -> (Box<dyn Element>, OverviewAction) {
    let collapsed = section_collapsed(state, collapse_key);
    let (header, action) =
        overview_section_header(app, label, count, collapsed, collapse_key, on_toggle);
    let mut block = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(popover::ROW_SPACING)
        .with_child(overview_section_rule())
        .with_child(header);
    if !collapsed {
        for row in rows {
            block = block.with_child(row);
        }
        if let Some(see_all) = see_all {
            block = block.with_child(see_all);
        }
    }
    // The section header is one keyboard stop; its whole block is the thing to
    // bring into view when the keyboard lands on it.
    let block = super::controls::track_bounds(block.finish(), action.bounds());
    (block, action)
}

pub(super) fn overview_section_see_all(
    app: &AppContext,
    state: &UiSnapshot,
    section: &str,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let key = section.to_string();
    let focus_key = overview_see_all_focus_key(section);
    let focused = state.overview_focus_key.borrow().as_deref() == Some(focus_key.as_str());
    Padding::new(
        OverviewSeeAll::new(app, move || (on_open.borrow_mut())(key.clone()))
            .with_focused(focused)
            .finish(),
        EdgeInsets::new(
            SIDEBAR_PAINT_INSET
                + SIDEBAR_ROW_PADDING_START
                + SIDEBAR_LEADING_SLOT_W
                + SIDEBAR_LABEL_GAP,
            0.0,
            0.0,
            0.0,
        ),
    )
    .finish()
}

/// JH: one padded wrapper for every heading in the terminal rail, so the
/// Terminals and Background Tasks titles share the same left edge, header
/// height and count-chip treatment instead of growing separate styles.
fn rail_section_heading(content: Box<dyn Element>) -> Box<dyn Element> {
    Container::new(content)
        .with_padding(EdgeInsets::new(12.0, 8.0, 4.0, 2.0))
        .finish()
}

/// HK: a section heading is muted at rest and normal ink only while its own
/// title is under the pointer. The count to its right is a separate cell, so
/// hovering it never recolours the title, and no heading paints a band.
pub(super) fn section_header(app: &AppContext, label: &str, count: usize) -> Box<dyn Element> {
    let title = |color: ColorToken| -> Box<dyn Element> {
        Text::new(label.to_string())
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
            .with_theme_color(color, app)
            .finish()
    };
    Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(
            HoverInk::new(title(ColorToken::Muted), title(ColorToken::Text))
                .with_padding(EdgeInsets::new(0.0, 2.0, 0.0, 2.0))
                .finish(),
        )
        .with_child(
            Container::new(
                Text::new(count.to_string())
                    .with_font_size(SIDEBAR_MUTED_SIZE)
                    .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_corner_radius(9.0)
            .with_padding(EdgeInsets::new(2.0, 6.0, 2.0, 6.0))
            .finish(),
        )
        .finish()
}

pub(super) fn muted_line(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(SIDEBAR_MUTED_SIZE)
        .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .finish()
}
