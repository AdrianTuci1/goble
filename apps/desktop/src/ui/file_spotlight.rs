//! 849–851: the side panel's "Open File" spotlight.
//!
//! The launcher opens a centered overlay over the shell — no tree surface — with
//! a real query field and the workspace's files, newest first. The first four
//! rows are drawn until the muted "Show N more…" row expands the list; choosing
//! a row opens it in a side-panel file tab with the tree beside it and closes
//! the overlay. Escape or an outside press dismisses it.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::conversation_list_item::sidebar_relative_time;
use goble_ui::elements::{
    AppContext, Border, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element, Empty,
    EventContext, Expanded, Fill, Flex, HoverRow, Icon, KeyHandler, LayoutContext, MainAxisSize,
    PaintContext, Point, Scrollable, SizeConstraint, Text, TextInput,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::{UiActions, UiSnapshot};

/// How many rows are drawn before the list is expanded.
const FOLDED_ROWS: usize = 4;
/// One result row's height.
const ROW_HEIGHT: f32 = 36.0;
/// The card's radius and padding, matching the app's other centered surfaces.
const CARD_RADIUS: f32 = 10.0;

/// The spotlight's actions, dispatched from its own controls and keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSpotlightAction {
    Open,
    Close,
    Query(String),
    Move(i32),
    /// Choose a row of the filtered list; `None` uses the keyboard selection.
    Activate(Option<usize>),
    ToggleExpanded,
}

/// Build the whole-layer spotlight. It is inert while closed.
pub fn build_file_spotlight(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    window: Vector2F,
) -> Box<dyn Element> {
    if !state.file_spotlight_open {
        return Empty::new().finish();
    }
    let dispatch = actions.on_file_spotlight.clone();
    let close = dispatch.clone();
    let scrim = Scrim::new(window, move || (close.borrow_mut())(FileSpotlightAction::Close));

    let width = (window.x * 0.46).clamp(460.0, 720.0);
    let x = (window.x - width) * 0.5;
    let y = (window.y * 0.16).max(56.0);
    let available_height = (window.y - y - 24.0).max(180.0);
    let card = build_card(app, state, actions, width, available_height);

    // The card paints above the transparent outside-press catcher; an outside
    // press closes without dimming the shell.
    let stack = goble_ui::elements::Stack::new()
        .with_children(vec![scrim.finish()])
        .with_overlay(card, vec2f(x, y));

    let keys = dispatch.clone();
    KeyHandler::new(stack.finish(), move |key: &str, modifiers| {
        if modifiers.command || modifiers.ctrl || modifiers.alt {
            return false;
        }
        match key {
            "ArrowDown" => {
                (keys.borrow_mut())(FileSpotlightAction::Move(1));
                true
            }
            "ArrowUp" => {
                (keys.borrow_mut())(FileSpotlightAction::Move(-1));
                true
            }
            "Enter" => {
                (keys.borrow_mut())(FileSpotlightAction::Activate(None));
                true
            }
            "Escape" => {
                (keys.borrow_mut())(FileSpotlightAction::Close);
                true
            }
            _ => false,
        }
    })
    .finish()
}

fn build_card(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    width: f32,
    available_height: f32,
) -> Box<dyn Element> {
    let dispatch = actions.on_file_spotlight.clone();
    let query_dispatch = dispatch.clone();
    let submit_dispatch = dispatch.clone();
    let colors = app.theme.color(ColorToken::Border);

    let title = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Icon::new("file")
                .with_size(15.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            Text::new("Open File")
                .with_font_size(14.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(Expanded::new(Empty::new().finish()).finish())
        .with_child(
            Text::new("Recent files")
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();

    let search = TextInput::new()
        .with_value(state.file_spotlight_query.clone())
        .with_placeholder("Search recent files…")
        .with_font_size(13.0)
        .with_full_width(true)
        .with_focused(true)
        .with_on_change(move |value| {
            (query_dispatch.borrow_mut())(FileSpotlightAction::Query(value))
        })
        .with_on_submit(move || {
            (submit_dispatch.borrow_mut())(FileSpotlightAction::Activate(None))
        })
        .finish();

    let header = Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(8.0)
            .with_child(title)
            .with_child(search)
            .finish(),
    )
    .with_padding(EdgeInsets::new(12.0, 10.0, 12.0, 10.0))
    .finish();

    let separator = Container::new(Empty::new().with_size(vec2f(width - 2.0, 1.0)).finish())
        .with_background(Fill::Solid(colors))
        .finish();

    let body = build_results(app, state, actions, available_height);
    ConstrainedBox::new(
        Container::new(
            Flex::column()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_child(header)
                .with_child(separator)
                .with_child(body)
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(colors))
        .with_corner_radius(CARD_RADIUS)
        .finish(),
    )
    .with_width(width)
    .finish()
}

fn build_results(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    available_height: f32,
) -> Box<dyn Element> {
    let dispatch = actions.on_file_spotlight.clone();
    let all = crate::state::filter_recent_files(&state.recent_files, &state.file_spotlight_query);
    let folded = !state.file_spotlight_expanded && all.len() > FOLDED_ROWS;
    let shown = if folded { FOLDED_ROWS } else { all.len() };
    let remaining = all.len().saturating_sub(FOLDED_ROWS);

    let mut rows = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(1.0);
    let mut extra_row = false;
    if all.is_empty() {
        let message = if state.recent_files_loading {
            "Reading recent files…".to_string()
        } else if state.file_spotlight_query.trim().is_empty() {
            "No recent files in this workspace yet.".to_string()
        } else {
            format!(
                "No recent files match “{}”.",
                state.file_spotlight_query.trim()
            )
        };
        rows = rows.with_child(
            Container::new(
                Text::new(message)
                    .with_font_size(13.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(14.0, 12.0, 14.0, 12.0))
            .finish(),
        );
    } else {
        for (index, file) in all.iter().take(shown).enumerate() {
            let selected = index == state.file_spotlight_selected;
            let choose = dispatch.clone();
            rows = rows.with_child(result_row(
                app,
                &file.name,
                &file.display_path,
                &sidebar_relative_time(&file.modified_at),
                selected,
                move || {
                    (choose.borrow_mut())(FileSpotlightAction::Activate(Some(index)))
                },
            ));
        }
        if folded {
            extra_row = true;
            let more = dispatch.clone();
            rows = rows.with_child(fold_row(
                app,
                format!("Show {remaining} more…"),
                move || (more.borrow_mut())(FileSpotlightAction::ToggleExpanded),
            ));
        } else if state.file_spotlight_expanded && remaining > 0 {
            extra_row = true;
            let less = dispatch.clone();
            rows = rows.with_child(fold_row(
                app,
                "Show less".to_string(),
                move || (less.borrow_mut())(FileSpotlightAction::ToggleExpanded),
            ));
        }
    }

    let rows_height = if all.is_empty() {
        46.0
    } else {
        (shown as f32 * ROW_HEIGHT + if extra_row { 28.0 } else { 0.0 })
            .min((available_height - 96.0).max(ROW_HEIGHT))
    };
    ConstrainedBox::new(
        Scrollable::new(rows.finish(), goble_ui::elements::Axis::Vertical)
            .with_state(state.file_spotlight_scroll.clone())
            .finish(),
    )
    .with_height(rows_height)
    .finish()
}

fn result_row(
    app: &AppContext,
    name: &str,
    path: &str,
    when: &str,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            crate::ui::reviewer::FileTypeIcon::new(
                crate::ui::reviewer::file_type_icon(name),
                16.0,
            )
            .finish(),
        )
        .with_child(
            Text::new(name.to_string())
                .with_font_size(13.0)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Text, app)
                .with_max_lines(1)
                .finish(),
        )
        .with_child(
            Expanded::new(
                Text::new(path.to_string())
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish(),
        );
    if !when.is_empty() {
        row = row.with_child(
            Text::new(when.to_string())
                .with_font_size(11.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    let band = Container::new(row.finish())
        .with_padding(EdgeInsets::new(12.0, 5.0, 12.0, 5.0))
        .with_corner_radius(6.0);
    let band = if selected {
        band.with_background(Fill::Solid(app.theme.color(ColorToken::Selected)))
    } else {
        band
    };
    ConstrainedBox::new(
        HoverRow::new(band.finish())
            .with_hover_token(ColorToken::Selected)
            .with_corner_radius(6.0)
            .with_on_click(on_click)
            .finish(),
    )
    .with_height(ROW_HEIGHT)
    .finish()
}

fn fold_row(
    app: &AppContext,
    label: String,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    HoverRow::new(
        Container::new(
            Text::new(label)
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_padding(EdgeInsets::new(12.0, 5.0, 12.0, 5.0))
        .finish(),
    )
    .with_hover_token(ColorToken::Selected)
    .with_corner_radius(6.0)
    .with_on_click(on_click)
    .finish()
}

/// The spotlight's outside-press catcher: full-window, paints nothing, takes
/// the pointer and closes on a press.
struct Scrim {
    size: Option<Vector2F>,
    origin: Option<Point>,
    window: Vector2F,
    on_close: Rc<RefCell<dyn FnMut()>>,
}

impl Scrim {
    fn new(window: Vector2F, on_close: impl FnMut() + 'static) -> Self {
        Self {
            size: None,
            origin: None,
            window,
            on_close: Rc::new(RefCell::new(on_close)),
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for Scrim {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        self.size = Some(self.window.min(constraint.max));
        self.window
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
        match event {
            DispatchedEvent::MouseDown { .. } => {
                (self.on_close.borrow_mut())();
                true
            }
            DispatchedEvent::MouseMove { .. }
            | DispatchedEvent::MouseUp { .. }
            | DispatchedEvent::Scroll { .. } => true,
            _ => false,
        }
    }
}
