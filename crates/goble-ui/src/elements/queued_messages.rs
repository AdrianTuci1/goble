//! The queued-messages card drawn directly above the composer.
//!
//! It is one card, matched to the composer's width, that lists the prompts the
//! user sent while the agent was working. The header says what the queue is and
//! how many rows it holds; the rows read the prompt's own words, one line each
//! with an ellipsis, and reveal their send-now / edit / delete controls under
//! the pointer (or on the row the keyboard focused). The card only reads the
//! queue: the host owns the prompts, their order and what each action means.

use std::cell::RefCell;
use std::rc::Rc;

use crate::color::ColorU;
use crate::elements::conversation_list_item::clamp_to_lines;
use crate::elements::{
    AppContext, Border, Container, CrossAxisAlignment, EdgeInsets, Element, Empty, EventContext,
    Expanded, Fill, Flex, Icon, IconButton, LayoutContext, MainAxisSize, PaintContext, Point,
    SizeConstraint, Text, Tooltip, TooltipPosition,
};
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, Vector2F};
use crate::platform::text_atlas::FontWeight;
use crate::theme::{ColorToken, FontFamily, SpacingToken};

use super::chat_composer::COMPOSER_CARD_RADIUS;

/// One queued row's height: the single-line text's box plus the row's inset.
pub const QUEUED_ROW_HEIGHT: f32 = 28.0;
/// The width reserved for the three trailing actions, so revealing them never
/// moves or covers the prompt's text.
pub const QUEUED_ACTIONS_WIDTH: f32 = 70.0;
const ACTION_SIZE: f32 = 22.0;
const ACTION_GAP: f32 = 2.0;
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const ROW_PAD_X: f32 = 6.0;
const ROW_PAD_Y: f32 = 3.0;
const ROW_RADIUS: f32 = 6.0;
const CHIP_RADIUS: f32 = 7.0;

/// The queued prompts card: header, count chip, the "sends after" line and one
/// row per prompt.
pub struct QueuedMessagesCard {
    messages: Vec<String>,
    expanded: bool,
    /// The row under the pointer. App-owned so it survives the per-frame
    /// rebuild; written by each row's mouse move, read by the next frame.
    hover: Rc<RefCell<Option<usize>>>,
    /// The row the keyboard is on. App-owned like [`Self::hover`].
    focus: Rc<RefCell<Option<usize>>>,
    on_toggle: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    on_send: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_edit: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    on_delete: Option<Rc<RefCell<dyn FnMut(usize) + 'static>>>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl QueuedMessagesCard {
    pub fn new(messages: Vec<String>) -> Self {
        Self {
            messages,
            expanded: true,
            hover: Rc::new(RefCell::new(None)),
            focus: Rc::new(RefCell::new(None)),
            on_toggle: None,
            on_send: None,
            on_edit: None,
            on_delete: None,
            root: None,
            size: None,
            origin: None,
        }
    }

    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn with_hover(mut self, hover: Rc<RefCell<Option<usize>>>) -> Self {
        self.hover = hover;
        self
    }

    pub fn with_focus(mut self, focus: Rc<RefCell<Option<usize>>>) -> Self {
        self.focus = focus;
        self
    }

    pub fn with_on_toggle<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_toggle = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_send<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_send = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_edit<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_edit = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_delete<F: FnMut(usize) + 'static>(mut self, callback: F) -> Self {
        self.on_delete = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn action(&self, index: usize, kind: QueuedAction) {
        let callback = match kind {
            QueuedAction::Send => self.on_send.as_ref(),
            QueuedAction::Edit => self.on_edit.as_ref(),
            QueuedAction::Delete => self.on_delete.as_ref(),
        };
        if let Some(callback) = callback {
            (callback.borrow_mut())(index);
            *self.focus.borrow_mut() = None;
        }
    }

    fn build(&self, app: &AppContext) -> Box<dyn Element> {
        let md = app.theme.spacing_px(SpacingToken::Sm);
        let family = crate::elements::chat_typography::chat_font(app);
        let mut header = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(md)
            .with_child(
                Text::new("Queued Messages")
                    .with_font_family(family)
                    .with_font_size(13.0)
                    .with_line_height(1.35)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(self.count_chip(app, family))
            .with_child(
                Expanded::new(
                    EllipsisLine::new(
                        "Sends after agent finishes working".to_string(),
                        12.0,
                        1.5,
                        FontWeight::Regular,
                        family,
                        app.theme.color(ColorToken::Muted),
                    )
                    .finish(),
                )
                .finish(),
            );
        let toggle = {
            let callback = self.on_toggle.clone();
            move || {
                if let Some(callback) = callback.as_ref() {
                    (callback.borrow_mut())();
                }
            }
        };
        let chevron = IconButton::new(
            Icon::new(if self.expanded {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        )
        .with_size(vec2f(20.0, 20.0))
        .with_on_click({
            let toggle = toggle.clone();
            move || toggle()
        })
        .finish();
        header = header.with_child(
            Tooltip::new(
                chevron,
                if self.expanded {
                    "Collapse queue"
                } else {
                    "Expand queue"
                },
            )
            .with_position(TooltipPosition::Above)
            .finish(),
        );
        let header = super::HoverRow::new(header.finish())
            .with_fill_width()
            .with_corner_radius(ROW_RADIUS)
            .with_on_click(toggle)
            .finish();

        let mut body = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_main_axis_size(MainAxisSize::Min)
            .with_spacing(2.0)
            .with_child(header);
        if self.expanded {
            for (index, message) in self.messages.iter().enumerate() {
                body = body.with_child(self.row(app, family, index, message));
            }
        }

        Container::new(body.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_border(
                Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)),
            )
            .with_corner_radius(COMPOSER_CARD_RADIUS)
            .with_padding(EdgeInsets::new(PAD_X, PAD_Y, PAD_X, PAD_Y))
            .finish()
    }

    fn count_chip(&self, app: &AppContext, family: FontFamily) -> Box<dyn Element> {
        Container::new(
            Text::new(self.messages.len().to_string())
                .with_font_family(family)
                .with_font_size(11.0)
                .with_line_height(1.4)
                .with_weight(FontWeight::Medium)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::Hover)))
        .with_corner_radius(CHIP_RADIUS)
        .with_padding(EdgeInsets::new(6.0, 1.0, 6.0, 1.0))
        .finish()
    }

    fn row(
        &self,
        app: &AppContext,
        family: FontFamily,
        index: usize,
        message: &str,
    ) -> Box<dyn Element> {
        let hovered = *self.hover.borrow() == Some(index);
        let focused = *self.focus.borrow() == Some(index);
        let actions: Box<dyn Element> = if hovered || focused {
            let mut row = Flex::row()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(ACTION_GAP);
            row = row
                .with_child(self.action_button(
                    app,
                    QueuedAction::Send,
                    "arrow-up",
                    "Send now",
                    index,
                ))
                .with_child(self.action_button(
                    app,
                    QueuedAction::Edit,
                    "pencil",
                    "Edit message",
                    index,
                ))
                .with_child(self.action_button(
                    app,
                    QueuedAction::Delete,
                    "trash",
                    "Delete message",
                    index,
                ));
            row.finish()
        } else {
            Empty::new()
                .with_size(vec2f(QUEUED_ACTIONS_WIDTH, 1.0))
                .finish()
        };

        let content = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Expanded::new(
                    EllipsisLine::new(
                        message.to_string(),
                        13.0,
                        1.35,
                        FontWeight::Regular,
                        family,
                        app.theme.color(ColorToken::Text),
                    )
                    .finish(),
                )
                .finish(),
            )
            .with_child(actions)
            .finish();
        let background = if focused {
            Fill::Solid(app.theme.color(ColorToken::Selected))
        } else if hovered {
            Fill::Solid(app.theme.color(ColorToken::Hover))
        } else {
            Fill::None
        };
        let content = Container::new(content)
            .with_background(background)
            .with_corner_radius(ROW_RADIUS)
            .with_padding(EdgeInsets::new(ROW_PAD_X, ROW_PAD_Y, ROW_PAD_X, ROW_PAD_Y))
            .finish();
        QueuedRow::new(
            content,
            index,
            Rc::clone(&self.hover),
            Rc::clone(&self.focus),
        )
        .finish()
    }

    fn action_button(
        &self,
        app: &AppContext,
        kind: QueuedAction,
        icon: &'static str,
        label: &'static str,
        index: usize,
    ) -> Box<dyn Element> {
        let callback = match kind {
            QueuedAction::Send => self.on_send.clone(),
            QueuedAction::Edit => self.on_edit.clone(),
            QueuedAction::Delete => self.on_delete.clone(),
        };
        let focus = Rc::clone(&self.focus);
        let button = IconButton::new(
            Icon::new(icon)
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_size(vec2f(ACTION_SIZE, ACTION_SIZE))
        .with_on_click(move || {
            if let Some(callback) = callback.as_ref() {
                (callback.borrow_mut())(index);
            }
            *focus.borrow_mut() = None;
        })
        .finish();
        Tooltip::new(button, label)
            .with_position(TooltipPosition::Above)
            .finish()
    }
}

#[derive(Clone, Copy)]
enum QueuedAction {
    Send,
    Edit,
    Delete,
}

impl Element for QueuedMessagesCard {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let root = match self.root.as_mut() {
            Some(root) => root,
            None => {
                self.root = Some(self.build(app));
                self.root.as_mut().expect("queued card root")
            }
        };
        let size = root.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(root) = self.root.as_mut() {
            root.paint(origin, ctx, app);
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
        // The keyboard acts on the row a click focused. Up/Down and Tab move
        // through the queue, Enter sends the row, E edits it, Delete/Backspace
        // removes it and Escape puts the queue's focus away.
        if let DispatchedEvent::KeyDown { key, modifiers } = event {
            if !modifiers.ctrl && !modifiers.command && !modifiers.alt {
                let focused = *self.focus.borrow();
                if let Some(index) = focused {
                    let len = self.messages.len();
                    match key.as_str() {
                        "ArrowDown" | "Tab" if !modifiers.shift => {
                            *self.focus.borrow_mut() = Some((index + 1) % len.max(1));
                            return true;
                        }
                        "ArrowUp" | "Tab" if modifiers.shift => {
                            *self.focus.borrow_mut() = Some(index.saturating_sub(1));
                            return true;
                        }
                        "Enter" => {
                            self.action(index, QueuedAction::Send);
                            return true;
                        }
                        "e" | "E" => {
                            self.action(index, QueuedAction::Edit);
                            return true;
                        }
                        "Delete" | "Backspace" => {
                            self.action(index, QueuedAction::Delete);
                            return true;
                        }
                        "Escape" => {
                            *self.focus.borrow_mut() = None;
                            return true;
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Some(root) = self.root.as_mut() {
            root.dispatch_event(event, ctx, app)
        } else {
            false
        }
    }
}

/// A prompt's one-line text: measured at the width it is actually given, cut
/// with an ellipsis before it paints, so a long message never spills under the
/// trailing actions or onto a second row.
struct EllipsisLine {
    text: String,
    font_size: f32,
    line_height: f32,
    weight: FontWeight,
    family: FontFamily,
    color: ColorU,
    rendered: Option<Text>,
    rendered_text: String,
    display: String,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl EllipsisLine {
    fn new(
        text: String,
        font_size: f32,
        line_height: f32,
        weight: FontWeight,
        family: FontFamily,
        color: ColorU,
    ) -> Self {
        Self {
            text,
            font_size,
            line_height,
            weight,
            family,
            color,
            rendered: None,
            rendered_text: String::new(),
            display: String::new(),
            size: None,
            origin: None,
        }
    }

    fn build_text(&self) -> Text {
        Text::new(self.display.clone())
            .with_font_size(self.font_size)
            .with_line_height(self.line_height)
            .with_weight(self.weight)
            .with_font_family(self.family)
            .with_color(self.color)
            .with_max_lines(1)
    }
}

impl Element for EllipsisLine {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // The line budget is one and the width is the box the row gives the
        // text. Both the cut and the draw use that width, so the ellipsis is
        // where the visible text really stops.
        let width = constraint.max.x.max(0.0);
        if self.rendered.is_none() || self.display != self.text {
            self.display = clamp_to_lines(&self.text, self.font_size, self.line_height, width, 1);
        }
        if self.rendered.is_none() || self.rendered_text != self.display {
            self.rendered_text = self.display.clone();
            self.rendered = Some(self.build_text());
        }
        let size = self
            .rendered
            .as_mut()
            .expect("ellipsis text")
            .layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(child) = self.rendered.as_mut() {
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

/// One row of the card: it reports the pointer's row and the keyboard's row to
/// the app-owned cells, then behaves as a focusable row. The action controls are
/// its children and take their own presses first.
struct QueuedRow {
    content: Box<dyn Element>,
    index: usize,
    hover: Rc<RefCell<Option<usize>>>,
    focus: Rc<RefCell<Option<usize>>>,
    pressed: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl QueuedRow {
    fn new(
        content: Box<dyn Element>,
        index: usize,
        hover: Rc<RefCell<Option<usize>>>,
        focus: Rc<RefCell<Option<usize>>>,
    ) -> Self {
        Self {
            content,
            index,
            hover,
            focus,
            pressed: false,
            size: None,
            origin: None,
        }
    }
}

impl Element for QueuedRow {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.content.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.content.paint(origin, ctx, app);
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
        if let DispatchedEvent::MouseMove { position } = event {
            let inside = self
                .bounds()
                .is_some_and(|bounds| crate::elements::interactive::contains(bounds, *position));
            let mut hover = self.hover.borrow_mut();
            if inside {
                *hover = Some(self.index);
            } else if *hover == Some(self.index) {
                *hover = None;
            }
        }
        if self.content.dispatch_event(event, ctx, app) {
            return true;
        }
        let Some(bounds) = self.bounds() else {
            return false;
        };
        match event {
            DispatchedEvent::MouseDown { position, button } => {
                if *button == crate::event::BUTTON_PRIMARY
                    && crate::elements::interactive::contains(bounds, *position)
                {
                    self.pressed = true;
                    return true;
                }
                false
            }
            DispatchedEvent::MouseUp { position, button } => {
                if *button == crate::event::BUTTON_PRIMARY
                    && self.pressed
                    && crate::elements::interactive::contains(bounds, *position)
                {
                    self.pressed = false;
                    *self.focus.borrow_mut() = Some(self.index);
                    *self.hover.borrow_mut() = Some(self.index);
                    return true;
                }
                self.pressed = false;
                false
            }
            _ => false,
        }
    }
}

/// The card's action row, re-exported for tests that assert the three controls
/// are present without reaching into the private element tree.
pub fn queued_action_widths() -> (f32, f32) {
    (ACTION_SIZE, QUEUED_ACTIONS_WIDTH)
}
