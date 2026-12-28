//! The custom Linux/Windows title-bar row: app name + File/Edit/View menus on
//! the leading edge, real minimize/maximize/restore/close controls on the
//! trailing edge, and an empty drag surface between them.
//!
//! It sits at the very top of the window, above the existing general chrome
//! row ([`super::build_chrome_row`]). macOS keeps its native transparent
//! titlebar and native menu bar, so this module is compiled only off macOS and
//! `build_ui` mounts no title-bar row there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use goble_ui::color::ColorU;
use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    popover, AppContext, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets, Element, Empty,
    EventContext, Expanded, Fill, Flex, LayoutContext, MainAxisSize, Padding, PaintContext, Point,
    PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuStyle, SizeConstraint, Text, Tooltip,
    TooltipPosition,
};
use goble_ui::event::{DispatchedEvent, BUTTON_PRIMARY};
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::{advance_width, FontWeight};
use goble_ui::platform::window::{clamp_zoom, WindowControl, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP};
use goble_ui::shortcut_platform::ShortcutPlatform;
use goble_ui::theme::{ColorToken, FontFamily};

use super::*;
use crate::ui::UiSnapshot;

/// The three real caption buttons' dimensions: full-height cells flush to the
/// window's trailing edge, like a native Windows/Linux frame.
pub const WINDOW_CONTROL_BUTTON_WIDTH: f32 = 46.0;
pub const WINDOW_CONTROL_BUTTON_HEIGHT: f32 = TITLE_BAR_HEIGHT;
pub const WINDOW_CONTROL_COUNT: usize = 3;
const TITLE_BAR_LEADING_PADDING: f32 = 12.0;
const TITLE_BAR_APP_GAP: f32 = 6.0;
const TITLE_BAR_MENU_GAP: f32 = 2.0;
const TITLE_BAR_MENU_HEIGHT: f32 = 26.0;
const TITLE_BAR_MENU_TEXT_SIZE: f32 = 12.5;
const TITLE_BAR_MENU_PADDING_X: f32 = 9.0;
const TITLE_BAR_APP_TEXT_SIZE: f32 = 12.5;
const WINDOW_CONTROL_ICON: f32 = 14.0;
const WINDOW_CLOSE_HOVER: ColorU = ColorU::new(232, 17, 35, 255);
const WINDOW_CLOSE_PRESSED: ColorU = ColorU::new(197, 15, 31, 255);

/// The three caption actions rendered at the far right of the title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowControlAction {
    Minimize,
    ToggleMaximize,
    Close,
}

impl WindowControlAction {
    fn next(self, backwards: bool) -> Self {
        const ORDER: [WindowControlAction; 3] = [
            WindowControlAction::Minimize,
            WindowControlAction::ToggleMaximize,
            WindowControlAction::Close,
        ];
        let index = ORDER.iter().position(|action| *action == self).unwrap_or(0);
        let next = if backwards {
            (index + ORDER.len() - 1) % ORDER.len()
        } else {
            (index + 1) % ORDER.len()
        };
        ORDER[next]
    }
}

/// The three title-bar menus, each with session-only open/highlight cells so
/// the state survives the per-frame tree rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitleMenuKind {
    File,
    Edit,
    View,
}

impl TitleMenuKind {
    fn menu_id(self) -> MenuId {
        match self {
            TitleMenuKind::File => "titlebar.file",
            TitleMenuKind::Edit => "titlebar.edit",
            TitleMenuKind::View => "titlebar.view",
        }
    }
}

struct TitleMenuCells {
    open: Rc<RefCell<bool>>,
    highlight: Rc<RefCell<Option<usize>>>,
}

impl TitleMenuCells {
    fn new() -> Self {
        Self {
            open: Rc::new(RefCell::new(false)),
            highlight: Rc::new(RefCell::new(None)),
        }
    }

    fn reset(&self) {
        *self.open.borrow_mut() = false;
        *self.highlight.borrow_mut() = None;
    }
}

struct TitleMenuState {
    file: TitleMenuCells,
    edit: TitleMenuCells,
    view: TitleMenuCells,
}

impl TitleMenuState {
    fn new() -> Self {
        Self {
            file: TitleMenuCells::new(),
            edit: TitleMenuCells::new(),
            view: TitleMenuCells::new(),
        }
    }

    fn cells(&self, kind: TitleMenuKind) -> (Rc<RefCell<bool>>, Rc<RefCell<Option<usize>>>) {
        let cells = match kind {
            TitleMenuKind::File => &self.file,
            TitleMenuKind::Edit => &self.edit,
            TitleMenuKind::View => &self.view,
        };
        (Rc::clone(&cells.open), Rc::clone(&cells.highlight))
    }

    fn reset(&self) {
        self.file.reset();
        self.edit.reset();
        self.view.reset();
    }
}

thread_local! {
    static TITLE_MENUS: TitleMenuState = TitleMenuState::new();
    /// Session-only keyboard focus among the three custom window controls.
    /// Clicking a control focuses it; Tab / Left / Right moves within the
    /// group, Enter/Space activates and Escape clears.
    static WINDOW_CONTROL_FOCUS: Cell<Option<WindowControlAction>> =
        const { Cell::new(None) };
}

/// Reset the custom window controls' keyboard focus and the title-bar menus'
/// open/highlight cells (tests/previews).
#[doc(hidden)]
pub fn preview_reset_window_control_focus() {
    WINDOW_CONTROL_FOCUS.with(|focus| focus.set(None));
}

#[cfg(test)]
pub(super) fn reset_menu_session_state() {
    TITLE_MENUS.with(|menus| menus.reset());
    preview_reset_window_control_focus();
}

fn window_control_focused(action: WindowControlAction) -> bool {
    WINDOW_CONTROL_FOCUS.with(|focus| focus.get() == Some(action))
}

fn set_window_control_focused(action: Option<WindowControlAction>) {
    WINDOW_CONTROL_FOCUS.with(|focus| focus.set(action));
}

/// One icon-only custom window control: full-height caption cell flush to its
/// neighbours, hover/pressed/focus states, an accessible name and a real
/// `WindowControl` action. It consumes its press so the surrounding drag
/// surface never starts a window move from a button.
struct WindowControlButton {
    action: WindowControlAction,
    icon: &'static str,
    label: &'static str,
    pressed: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl WindowControlButton {
    fn new(action: WindowControlAction, icon: &'static str, label: &'static str) -> Self {
        Self {
            action,
            icon,
            label,
            pressed: false,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn invoke(&self, app: &AppContext) {
        match self.action {
            WindowControlAction::Minimize => app.window_control.minimize(),
            WindowControlAction::ToggleMaximize => app.window_control.toggle_maximize(),
            WindowControlAction::Close => app.window_control.request_close(),
        }
    }
}

impl Element for WindowControlButton {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(WINDOW_CONTROL_BUTTON_WIDTH, WINDOW_CONTROL_BUTTON_HEIGHT);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(rect);
        let pressed = (self.pressed || app.pointer_down.get()) && hovered;
        let focused = window_control_focused(self.action);
        let close = self.action == WindowControlAction::Close;
        let fill = if close && pressed {
            Some(WINDOW_CLOSE_PRESSED)
        } else if close && hovered {
            Some(WINDOW_CLOSE_HOVER)
        } else if pressed {
            Some(app.theme.color(ColorToken::Selected))
        } else if hovered {
            Some(app.theme.color(ColorToken::Hover))
        } else {
            None
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        if let Some(fill) = fill {
            renderer.fill_rounded_rect(rect, fill, 0.0);
        }
        if focused {
            renderer.stroke_rect(rect, app.theme.color(ColorToken::Focus), 2.0, 0.0);
        }
        let icon_color = if close && (hovered || pressed) {
            ColorU::new(255, 255, 255, 255)
        } else {
            app.theme.color(ColorToken::Text)
        };
        let icon_origin = origin
            + vec2f(
                (size.x - WINDOW_CONTROL_ICON).max(0.0) / 2.0,
                (size.y - WINDOW_CONTROL_ICON).max(0.0) / 2.0,
            );
        renderer.draw_icon(icon_origin, self.icon, WINDOW_CONTROL_ICON, icon_color);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn accessibility_label(&self) -> Option<&str> {
        Some(self.label)
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        _ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        match event {
            DispatchedEvent::MouseDown { position, button } if *button == BUTTON_PRIMARY => {
                let Some(bounds) = self.bounds() else {
                    return false;
                };
                if contains(bounds, *position) {
                    self.pressed = true;
                    set_window_control_focused(Some(self.action));
                    true
                } else {
                    false
                }
            }
            DispatchedEvent::MouseUp { position, button } if *button == BUTTON_PRIMARY => {
                self.pressed = false;
                let Some(bounds) = self.bounds() else {
                    return false;
                };
                if contains(bounds, *position) {
                    set_window_control_focused(Some(self.action));
                    self.invoke(app);
                    true
                } else {
                    false
                }
            }
            // A double-click on a caption button is still a caption-button
            // gesture: consume its reported second release so the title-bar
            // drag surface underneath cannot maximize the window from it.
            DispatchedEvent::MouseDoubleClick { position, .. } => self
                .bounds()
                .is_some_and(|bounds| contains(bounds, *position)),
            DispatchedEvent::KeyDown { key, modifiers }
                if !modifiers.command
                    && !modifiers.ctrl
                    && !modifiers.alt
                    && window_control_focused(self.action) =>
            {
                match key.as_str() {
                    "Enter" | " " => {
                        self.invoke(app);
                        true
                    }
                    "Escape" => {
                        set_window_control_focused(None);
                        true
                    }
                    "Tab" | "ArrowRight" => {
                        set_window_control_focused(Some(self.action.next(modifiers.shift)));
                        true
                    }
                    "ArrowLeft" => {
                        set_window_control_focused(Some(self.action.next(true)));
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

fn window_control_button(
    action: WindowControlAction,
    icon: &'static str,
    label: &'static str,
) -> Box<dyn Element> {
    Tooltip::new(
        WindowControlButton::new(action, icon, label).finish(),
        label,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

/// The trailing minimize, maximize/restore and close lane, icon-only, flush to
/// the window's trailing edge.
fn window_controls_lane(app: &AppContext) -> Box<dyn Element> {
    let maximized = app.window_control.is_maximized();
    let (maximize_icon, maximize_label) = if maximized {
        ("window-restore", "Restore")
    } else {
        ("window-maximize", "Maximize")
    };
    Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(0.0)
        .with_children(vec![
            window_control_button(WindowControlAction::Minimize, "window-minimize", "Minimize"),
            window_control_button(
                WindowControlAction::ToggleMaximize,
                maximize_icon,
                maximize_label,
            ),
            window_control_button(WindowControlAction::Close, "window-close", "Close"),
        ])
        .finish()
}

/// A title-bar menu label. The surrounding [`PopupMenu`] owns the click and
/// the popup; this element draws the label with hover/open/pressed states and
/// reports its accessible name.
struct TitleMenuButton {
    label: &'static str,
    open: Rc<RefCell<bool>>,
    text: Box<dyn Element>,
    width: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TitleMenuButton {
    fn new(label: &'static str, open: Rc<RefCell<bool>>, app: &AppContext) -> Self {
        let width = advance_width(
            label,
            TITLE_BAR_MENU_TEXT_SIZE,
            FontWeight::Medium,
            FontFamily::System,
            false,
        ) + TITLE_BAR_MENU_PADDING_X * 2.0;
        let text = Text::new(label)
            .with_font_size(TITLE_BAR_MENU_TEXT_SIZE)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish();
        Self {
            label,
            open,
            text,
            width,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for TitleMenuButton {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.width, TITLE_BAR_MENU_HEIGHT);
        let _ = self.text.layout(SizeConstraint::loose(size), ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(rect);
        let open = *self.open.borrow();
        let pressed = hovered && app.pointer_down.get();
        let fill = if open || pressed {
            Some(app.theme.color(ColorToken::Selected))
        } else if hovered {
            Some(app.theme.color(ColorToken::Hover))
        } else {
            None
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            if let Some(fill) = fill {
                renderer.fill_rounded_rect(rect, fill, 6.0);
            }
            if open {
                renderer.stroke_rect(rect, app.theme.color(ColorToken::Focus), 1.0, 6.0);
            }
        }
        let text_size = self.text.size().unwrap_or(Vector2F::zero());
        let text_origin = origin
            + vec2f(
                (size.x - text_size.x).max(0.0) / 2.0,
                (size.y - text_size.y).max(0.0) / 2.0,
            );
        self.text.paint(text_origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn accessibility_label(&self) -> Option<&str> {
        Some(self.label)
    }
}

/// The command a title-bar item dispatches. Non-zoom items go through the same
/// app command registry the macOS native menubar uses; the zoom trio matches
/// the native menu handler's zoom commands.
#[derive(Clone, Copy)]
enum TitleMenuCommand {
    App(&'static str),
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

fn run_title_menu_command(
    command: TitleMenuCommand,
    window_control: &WindowControl,
    ui_zoom: &Rc<RefCell<f32>>,
) {
    match command {
        TitleMenuCommand::App(name) => window_control.run_command(name),
        TitleMenuCommand::ZoomIn => {
            let mut zoom = ui_zoom.borrow_mut();
            *zoom = clamp_zoom(*zoom + ZOOM_STEP);
        }
        TitleMenuCommand::ZoomOut => {
            let mut zoom = ui_zoom.borrow_mut();
            *zoom = clamp_zoom(*zoom - ZOOM_STEP);
        }
        TitleMenuCommand::ZoomReset => {
            *ui_zoom.borrow_mut() = 1.0;
        }
    }
}

fn menu_item(label: &str, shortcut: Option<String>, disabled: bool) -> PopupMenuItem {
    let item = PopupMenuItem::new(label);
    let item = if let Some(shortcut) = shortcut {
        item.with_shortcut(shortcut)
    } else {
        item
    };
    if disabled {
        item.disabled()
    } else {
        item
    }
}

/// Build one title-bar menu: the label trigger plus its popup. The popup paints
/// on the window's highest layer, so it is always above the chrome row and the
/// content beneath the title bar.
fn title_menu(
    kind: TitleMenuKind,
    label: &'static str,
    items: Vec<PopupMenuItem>,
    commands: Vec<Option<TitleMenuCommand>>,
    app: &AppContext,
    state: &UiSnapshot,
) -> Box<dyn Element> {
    let (open, highlight) = TITLE_MENUS.with(|menus| menus.cells(kind));
    let trigger = TitleMenuButton::new(label, Rc::clone(&open), app).finish();
    let window_control = app.window_control.clone();
    let ui_zoom = app.ui_zoom.clone();
    let select_open = Rc::clone(&open);
    let select_highlight = Rc::clone(&highlight);
    let close_open = Rc::clone(&open);
    let close_highlight = Rc::clone(&highlight);
    PopupMenu::new(trigger, items)
        .with_open(Rc::clone(&open))
        .with_highlight_index(Rc::clone(&highlight))
        .with_menu_id(kind.menu_id())
        .with_position(PopupMenuPosition::Below)
        .with_style(PopupMenuStyle::popover())
        .with_max_width(popover::WIDTH)
        .with_max_height(popover::max_height(state.window_size.y))
        .with_window_width(state.window_size.x)
        .with_last_layer_panel(true)
        .with_on_select(move |index| {
            if let Some(Some(command)) = commands.get(index) {
                run_title_menu_command(*command, &window_control, &ui_zoom);
            }
            *select_open.borrow_mut() = false;
            *select_highlight.borrow_mut() = None;
        })
        .with_on_close(move || {
            *close_open.borrow_mut() = false;
            *close_highlight.borrow_mut() = None;
        })
        .finish()
}

fn active_pane_exists(state: &UiSnapshot) -> bool {
    state
        .spaces
        .get(state.active_space)
        .is_some_and(|space| space.leaf_kind(state.active_pane_id).is_some())
}

fn file_menu(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let has_pane = active_pane_exists(state);
    let platform = ShortcutPlatform::CURRENT;
    let items = vec![
        menu_item("New Conversation", Some(platform.chord(&["⌘", "N"])), false),
        menu_item("New Space", None, false),
        menu_item("Close Pane", Some(platform.chord(&["⌘", "W"])), !has_pane),
    ];
    let commands = vec![
        Some(TitleMenuCommand::App("new_conversation")),
        Some(TitleMenuCommand::App("new_space")),
        has_pane.then_some(TitleMenuCommand::App("close_pane")),
    ];
    title_menu(TitleMenuKind::File, "File", items, commands, app, state)
}

fn edit_menu(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let has_pane = active_pane_exists(state);
    let has_content = !state.active_conversation_empty;
    let platform = ShortcutPlatform::CURRENT;
    let items = vec![
        menu_item("Copy", Some(platform.chord(&["⌘", "C"])), !has_content),
        menu_item("Clear Transcript", None, !has_content),
        menu_item(
            "Split Right",
            Some(platform.chord(&["⌘", "Space"])),
            !has_pane,
        ),
        menu_item(
            "Split Down",
            Some(platform.chord(&["⌘", "⇧", "D"])),
            !has_pane,
        ),
    ];
    let commands = vec![
        has_content.then_some(TitleMenuCommand::App("copy")),
        has_content.then_some(TitleMenuCommand::App("clear_transcript")),
        has_pane.then_some(TitleMenuCommand::App("split_right")),
        has_pane.then_some(TitleMenuCommand::App("split_down")),
    ];
    title_menu(TitleMenuKind::Edit, "Edit", items, commands, app, state)
}

fn view_menu(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let zoom = *app.ui_zoom.borrow();
    let can_zoom_in = zoom < ZOOM_MAX - 0.001;
    let can_zoom_out = zoom > ZOOM_MIN + 0.001;
    let can_reset_zoom = (zoom - 1.0).abs() > 0.001;
    let platform = ShortcutPlatform::CURRENT;
    let items = vec![
        menu_item("Toggle Fullscreen", Some("F11".to_string()), false),
        menu_item(
            "Toggle Right Sidebar",
            Some(platform.chord(&["⌘", "⇧", "B"])),
            false,
        ),
        menu_item("Zoom In", Some(platform.chord(&["⌘", "+"])), !can_zoom_in),
        menu_item("Zoom Out", Some(platform.chord(&["⌘", "-"])), !can_zoom_out),
        menu_item(
            "Reset Zoom",
            Some(platform.chord(&["⌘", "0"])),
            !can_reset_zoom,
        ),
    ];
    let commands = vec![
        Some(TitleMenuCommand::App("toggle_fullscreen")),
        Some(TitleMenuCommand::App("toggle_right_sidebar")),
        can_zoom_in.then_some(TitleMenuCommand::ZoomIn),
        can_zoom_out.then_some(TitleMenuCommand::ZoomOut),
        can_reset_zoom.then_some(TitleMenuCommand::ZoomReset),
    ];
    title_menu(TitleMenuKind::View, "View", items, commands, app, state)
}

/// The custom title-bar row: app name + File/Edit/View on the leading side,
/// the three real window controls on the trailing side, and a full-width empty
/// drag surface between them. Built only on non-macOS.
pub fn build_title_bar(
    app: &AppContext,
    state: &UiSnapshot,
    _actions: &UiActions,
) -> Box<dyn Element> {
    // The title bar is the top row of the same chrome material as the
    // general chrome row and sidebar beneath it (`Surface`, tinted in SSH
    // windows), so the two top bars read as one continuous surface.
    let chrome_surface = crate::ui::remote_tint::chrome_surface(app, state);
    let app_name = Text::new("Goble")
        .with_font_size(TITLE_BAR_APP_TEXT_SIZE)
        .with_weight(FontWeight::SemiBold)
        .with_theme_color(ColorToken::Text, app)
        .with_max_lines(1)
        .finish();
    let app_name =
        Padding::new(app_name, EdgeInsets::new(0.0, 0.0, TITLE_BAR_APP_GAP, 0.0)).finish();
    let leading = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(TITLE_BAR_MENU_GAP)
        .with_child(app_name)
        .with_child(file_menu(app, state))
        .with_child(edit_menu(app, state))
        .with_child(view_menu(app, state))
        .finish();
    let leading = Container::new(leading)
        .with_padding(EdgeInsets::new(TITLE_BAR_LEADING_PADDING, 0.0, 0.0, 0.0))
        .finish();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(0.0)
        .with_child(leading)
        .with_child(Expanded::new(Empty::new().finish()).finish())
        .with_child(window_controls_lane(app))
        .finish();
    let row = ConstrainedBox::new(row)
        .with_height(TITLE_BAR_HEIGHT)
        .finish();
    let row = Container::new(row)
        .with_background(Fill::Solid(chrome_surface))
        .finish();
    // The empty title-bar surface drags the borderless window; buttons, menus
    // and labels get the event first and consume it, so only the empty area
    // starts a drag or a double-click maximize.
    TitleBarDragSurface::new(row).finish()
}

/// The title bar's empty surface starts the native window drag and, on the
/// non-macOS borderless window, a double click maximizes/restores it. Child
/// elements dispatch first; only an unconsumed press reaches the drag.
struct TitleBarDragSurface {
    child: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TitleBarDragSurface {
    fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            size: None,
            origin: None,
        }
    }
    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for TitleBarDragSurface {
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
        if let DispatchedEvent::MouseDown { position, button } = event {
            if *button == BUTTON_PRIMARY {
                if let (Some(size), Some(origin)) = (self.size, self.origin) {
                    let inside = position.x >= origin.x()
                        && position.x <= origin.x() + size.x
                        && position.y >= origin.y()
                        && position.y <= origin.y() + size.y;
                    if inside {
                        if self.child.dispatch_event(event, ctx, app) {
                            return true;
                        }
                        app.window_control.start_window_drag();
                        return true;
                    }
                }
            }
        }
        if let DispatchedEvent::MouseDoubleClick { position, button } = event {
            if *button == BUTTON_PRIMARY {
                if let (Some(size), Some(origin)) = (self.size, self.origin) {
                    let inside = position.x >= origin.x()
                        && position.x <= origin.x() + size.x
                        && position.y >= origin.y()
                        && position.y <= origin.y() + size.y;
                    if inside {
                        if self.child.dispatch_event(event, ctx, app) {
                            return true;
                        }
                        app.window_control.toggle_maximize();
                        return true;
                    }
                }
            }
        }
        self.child.dispatch_event(event, ctx, app)
    }
}
