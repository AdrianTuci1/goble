//! The Create Project dialog and the app state behind it.
//!
//! One modal, two tabs: **This Computer** selects local folders through the
//! platform picker, **Remote** offers the cloud resources the reference lists
//! (uploaded files, Google Drive, GitHub). The dialog is the reference's
//! centred 16pt-radius card with a 1px border, its title, its close X and the
//! capsule segmented control at the top.
//!
//! The dialog is rebuilt every frame, so its open flag, tab, target and resource
//! tray live in [`NewProjectDialog`], owned by `UiState` and carried on the
//! snapshot. Every gesture is one [`NewProjectAction`] to the host: the host
//! owns the picker, the project update and the "not connected" notice.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::interactive::{handle_mouse_event, InteractiveState};
use goble_ui::elements::settings::SettingsSegmented;
use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, Dialog, EdgeInsets, Element, EventContext, Expanded,
    Fill, Flex, Icon, LayoutContext, MainAxisAlignment, MainAxisSize, Padding, PaintContext, Point,
    PopupMenu, PopupMenuItem, PopupMenuPosition, SizeConstraint, Text, TopbarButton,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use super::UiActions;
use crate::state::UiState;

/// The modal's width: the reference's card at 512pt.
pub const NEW_PROJECT_DIALOG_WIDTH: f32 = 512.0;
/// The card's own inset from its edge to every control.
const PANEL_PADDING: f32 = 18.0;
/// The widest a control gets inside the card.
pub const NEW_PROJECT_CONTENT_WIDTH: f32 = NEW_PROJECT_DIALOG_WIDTH - PANEL_PADDING * 2.0;
const BUTTON_HEIGHT: f32 = 36.0;
const SKIP_HEIGHT: f32 = 30.0;
const SEGMENT_HEIGHT: f32 = 30.0;

/// The tab the dialog last showed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewProjectTab {
    #[default]
    Local,
    Remote,
}

/// Where completing the dialog should put the chosen project.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewProjectTarget {
    /// The composer project pill: bind the active conversation's folder.
    #[default]
    Composer,
    /// The Conversations "+" menu: start a conversation in the chosen folder.
    Conversations,
    /// The Workspaces "+" menu: adopt the chosen folder as a workspace.
    Projects,
}

/// A Remote resource row. Upload Files opens the platform's file picker; the
/// two providers have no connection path in this build and report so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewProjectResource {
    UploadFiles,
    GoogleDrive,
    GitHub,
}

impl NewProjectResource {
    pub fn label(self) -> &'static str {
        match self {
            Self::UploadFiles => "Upload Files",
            Self::GoogleDrive => "Google Drive",
            Self::GitHub => "GitHub",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::UploadFiles => "file",
            Self::GoogleDrive => "google-drive",
            Self::GitHub => "github",
        }
    }
}

/// Every gesture the dialog reports to the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewProjectAction {
    /// Open the dialog in `target`, on the Local tab and with the resource tray
    /// closed.
    Open(NewProjectTarget),
    Close,
    SelectTab(NewProjectTab),
    /// The Local tab's Add Folder (or a completed Remote Add Resource): the
    /// host opens the platform picker and then completes the project.
    AddPath,
    /// A Remote resource row was chosen.
    SelectResource(NewProjectResource),
    /// The hint band's documentation link.
    LearnMore,
}

/// The dialog's app-owned state: whether it is up, which tab, where a completed
/// pick lands, and the Remote resource tray's open flag. The tray flag is a
/// shared cell because the menu owns the click that toggles it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewProjectDialog {
    pub open: bool,
    pub tab: NewProjectTab,
    pub target: NewProjectTarget,
    pub resources_open: Rc<RefCell<bool>>,
}

impl NewProjectDialog {
    pub fn showing(target: NewProjectTarget) -> Self {
        Self {
            open: true,
            tab: NewProjectTab::Local,
            target,
            resources_open: Rc::new(RefCell::new(false)),
        }
    }

    /// Move to a tab; the resource tray belongs to Remote and closes on a tab
    /// change.
    pub fn select_tab(&mut self, tab: NewProjectTab) {
        self.tab = tab;
        *self.resources_open.borrow_mut() = false;
    }
}

/// The callback the builder reports each gesture through.
pub type NewProjectCallback = Rc<RefCell<dyn FnMut(NewProjectAction)>>;

/// Build the window-level modal. A closed dialog is a zero-size inert element,
/// so mounting it every frame costs no layout and takes no input.
pub fn build_new_project_dialog(
    app: &AppContext,
    state: &crate::ui::UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let callback: NewProjectCallback = actions.on_new_project.clone();
    build_dialog(app, &state.new_project, callback)
}

/// Build the dialog for a state and callback. Kept public for the preview and
/// the tests, which mount the modal without a whole `UiActions`.
pub fn build_dialog(
    app: &AppContext,
    dialog: &NewProjectDialog,
    on_action: NewProjectCallback,
) -> Box<dyn Element> {
    if !dialog.open {
        return Dialog::new(goble_ui::elements::Empty::new().finish())
            .with_open(false)
            .finish();
    }
    let close = on_action.clone();
    let panel = build_panel(app, dialog, on_action);
    Dialog::new(panel)
        .with_open(true)
        .with_width(NEW_PROJECT_DIALOG_WIDTH)
        .with_close_on_escape(true)
        .with_on_close(move || (close.borrow_mut())(NewProjectAction::Close))
        .finish()
}

fn build_panel(
    app: &AppContext,
    dialog: &NewProjectDialog,
    on_action: NewProjectCallback,
) -> Box<dyn Element> {
    // Title row: the reference's 16pt semibold title on the left, the 28pt
    // circular-hover X on the right.
    let close_action = on_action.clone();
    let close = TopbarButton::new(
        Icon::new("close")
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(28.0)
    .with_corner_radius(14.0)
    .with_on_click(move || (close_action.borrow_mut())(NewProjectAction::Close))
    .finish();
    let title = Text::new("Create Project")
        .with_theme_color(ColorToken::Text, app)
        .with_font_size(16.0)
        .with_weight(FontWeight::SemiBold)
        .with_max_lines(1)
        .finish();
    let title_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(Expanded::new(title).finish())
        .with_child(close)
        .finish();

    // The segmented tab control: a 30pt capsule, the selected half a 13pt
    // raised pill inside it.
    let select = on_action.clone();
    let tabs = SettingsSegmented::new(["This Computer", "Remote"])
        .with_icons(["environment-computer", "cloud"])
        .with_width(NEW_PROJECT_CONTENT_WIDTH)
        .with_height(SEGMENT_HEIGHT)
        .with_segment_radii(SEGMENT_HEIGHT / 2.0, (SEGMENT_HEIGHT - 4.0) / 2.0)
        .with_label_size(14.0)
        .with_icon_size(16.0)
        .with_selected(match dialog.tab {
            NewProjectTab::Local => 0,
            NewProjectTab::Remote => 1,
        })
        .with_on_change(move |index| {
            let tab = if index == 0 {
                NewProjectTab::Local
            } else {
                NewProjectTab::Remote
            };
            (select.borrow_mut())(NewProjectAction::SelectTab(tab));
        })
        .finish();

    let body = match dialog.tab {
        NewProjectTab::Local => local_body(app, on_action.clone()),
        NewProjectTab::Remote => remote_body(app, dialog, on_action.clone()),
    };

    // Every section is placed by its own padding so the vertical rhythm matches
    // the reference: title, 16, capsule, 16, label, 8, control.
    let content = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_main_axis_size(MainAxisSize::Min)
        .with_child(title_row)
        .with_child(pad_bottom(16.0, tabs))
        .with_child(body)
        .finish();

    Container::new(content)
        .with_padding(EdgeInsets::uniform(PANEL_PADDING))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(app.theme.color(ColorToken::Border).into())
        .with_corner_radius(16.0)
        .finish()
}

/// `child` with `amount` of space under it.
fn pad_bottom(amount: f32, child: Box<dyn Element>) -> Box<dyn Element> {
    Padding::new(child, EdgeInsets::new(0.0, 0.0, 0.0, amount)).finish()
}

fn section_label(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text.to_string())
        .with_theme_color(ColorToken::Text, app)
        .with_font_size(14.0)
        .with_max_lines(1)
        .finish()
}

fn local_body(app: &AppContext, on_action: NewProjectCallback) -> Box<dyn Element> {
    let add_action = on_action.clone();
    let add = NewProjectButton::new("Add Folder")
        .with_icon("plus")
        .with_width(NEW_PROJECT_CONTENT_WIDTH)
        .with_height(BUTTON_HEIGHT)
        .with_radius(10.0)
        .with_fill(ColorToken::Hover)
        .with_hover_fill(ColorToken::Selected)
        .with_on_click(move || (add_action.borrow_mut())(NewProjectAction::AddPath));

    let skip = skip_button(NewProjectAction::Close, on_action.clone());
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_main_axis_size(MainAxisSize::Min)
        .with_child(pad_bottom(16.0, section_label(app, "Select Folder(s)")))
        .with_child(pad_bottom(8.0, add.finish()))
        .with_child(pad_bottom(18.0, skip))
        .finish()
}

fn remote_body(
    app: &AppContext,
    dialog: &NewProjectDialog,
    on_action: NewProjectCallback,
) -> Box<dyn Element> {
    // The Add Resource control is the tray's trigger. Its panel is the shared
    // popup casing (12pt radius, 1px border), widened to this control and drawn
    // above the hint band by a deferred wrapper.
    let select = on_action.clone();
    let trigger = NewProjectButton::new("Add Resource")
        .with_icon("plus")
        .with_width(NEW_PROJECT_CONTENT_WIDTH)
        .with_height(BUTTON_HEIGHT)
        .with_radius(10.0)
        .with_fill(ColorToken::Hover)
        .with_hover_fill(ColorToken::Selected)
        .finish_unboxed();
    let resources = vec![
        PopupMenuItem::new(NewProjectResource::UploadFiles.label())
            .with_icon(NewProjectResource::UploadFiles.icon()),
        PopupMenuItem::new(NewProjectResource::GoogleDrive.label())
            .with_icon(NewProjectResource::GoogleDrive.icon())
            .with_trailing("Not connected")
            .with_separator_before(),
        PopupMenuItem::new(NewProjectResource::GitHub.label())
            .with_icon(NewProjectResource::GitHub.icon())
            .with_trailing("Not connected")
            .with_separator_before(),
    ];
    let menu = PopupMenu::new(trigger, resources)
        .with_open(Rc::clone(&dialog.resources_open))
        .with_position(PopupMenuPosition::Below)
        .with_corner_radius(12.0)
        .with_max_width(NEW_PROJECT_CONTENT_WIDTH)
        .with_row_height(34.0)
        .with_icon_size(16.0)
        .with_label_size(14.0)
        .with_on_select(move |index| {
            let resource = match index {
                0 => NewProjectResource::UploadFiles,
                1 => NewProjectResource::GoogleDrive,
                _ => NewProjectResource::GitHub,
            };
            (select.borrow_mut())(NewProjectAction::SelectResource(resource));
        })
        .finish();
    let menu = MenuOverlay::new(menu, Rc::clone(&dialog.resources_open)).finish();

    // The hint band under the Add Resource control, as the reference draws it:
    // the muted sentence and the blue Learn more row.
    let learn = on_action.clone();
    let hint_text =
        Text::new("Uploaded files and connected resources are mounted in your cloud environment.")
            .with_theme_color(ColorToken::Muted, app)
            .with_font_size(12.0)
            .with_max_lines(2)
            .finish();
    let learn_more = NewProjectTextLink::new("Learn more")
        .with_on_click(move || (learn.borrow_mut())(NewProjectAction::LearnMore))
        .finish();
    let hint = Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(4.0)
            .with_child(hint_text)
            .with_child(learn_more)
            .finish(),
    )
    .with_padding(EdgeInsets::new(14.0, 10.0, 14.0, 10.0))
    .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
    .with_border(app.theme.color(ColorToken::Border).into())
    .with_corner_radius(10.0)
    .finish();

    let skip = skip_button(NewProjectAction::Close, on_action.clone());
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_main_axis_size(MainAxisSize::Min)
        .with_child(pad_bottom(16.0, section_label(app, "Select Resource(s)")))
        .with_child(pad_bottom(8.0, menu))
        .with_child(pad_bottom(8.0, hint))
        .with_child(pad_bottom(18.0, skip))
        .finish()
}

fn skip_button(action: NewProjectAction, on_action: NewProjectCallback) -> Box<dyn Element> {
    let skip = NewProjectButton::new("Skip")
        .with_width(56.0)
        .with_height(SKIP_HEIGHT)
        .with_radius(SKIP_HEIGHT / 2.0)
        .with_fill(ColorToken::Selected)
        .with_hover_fill(ColorToken::Border)
        .with_on_click(move || (on_action.borrow_mut())(action.clone()))
        .finish_unboxed();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::End)
        .with_child(skip)
        .finish()
}

/// A full-width filled button: the reference's `Add Folder` / `Add Resource`
/// band and the compact Skip pill. The icon and label are built at layout time,
/// where the theme is in hand; the fill covers the whole width the column gives
/// it.
struct NewProjectButton {
    icon: Option<&'static str>,
    label: String,
    width: Option<f32>,
    height: f32,
    radius: f32,
    fill: ColorToken,
    hover_fill: ColorToken,
    on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    text: Option<Box<dyn Element>>,
    icon_element: Option<Box<dyn Element>>,
    state: InteractiveState,
    content_size: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl NewProjectButton {
    fn new(label: &str) -> Self {
        Self {
            icon: None,
            label: label.to_string(),
            width: None,
            height: BUTTON_HEIGHT,
            radius: 10.0,
            fill: ColorToken::Hover,
            hover_fill: ColorToken::Selected,
            on_click: None,
            text: None,
            icon_element: None,
            state: InteractiveState::default(),
            content_size: Vector2F::zero(),
            size: None,
            origin: None,
        }
    }

    fn with_icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    fn with_width(mut self, width: f32) -> Self {
        self.width = Some(width.max(0.0));
        self
    }

    fn with_height(mut self, height: f32) -> Self {
        self.height = height.max(0.0);
        self
    }

    fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    fn with_fill(mut self, fill: ColorToken) -> Self {
        self.fill = fill;
        self
    }

    fn with_hover_fill(mut self, fill: ColorToken) -> Self {
        self.hover_fill = fill;
        self
    }

    fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn finish_unboxed(self) -> Box<dyn Element> {
        Box::new(self)
    }

    fn ensure_children(&mut self, app: &AppContext) {
        if self.text.is_some() {
            return;
        }
        self.text = Some(
            Text::new(self.label.clone())
                .with_theme_color(ColorToken::Text, app)
                .with_font_size(14.0)
                .with_weight(FontWeight::Medium)
                .with_max_lines(1)
                .finish(),
        );
        self.icon_element = self.icon.map(|icon| {
            Icon::new(icon)
                .with_size(15.0)
                .with_theme_color(ColorToken::Text, app)
                .finish()
        });
    }

    fn layout_children(&mut self, app: &AppContext) {
        self.ensure_children(app);
        let icon_size = if let Some(icon) = self.icon_element.as_mut() {
            icon.layout(
                SizeConstraint::loose(vec2f(15.0, 15.0)),
                &mut LayoutContext::default(),
                app,
            )
        } else {
            Vector2F::zero()
        };
        let text_size = self
            .text
            .as_mut()
            .map(|text| {
                text.layout(
                    SizeConstraint::loose(vec2f(f32::INFINITY, self.height)),
                    &mut LayoutContext::default(),
                    app,
                )
            })
            .unwrap_or_default();
        let gap = if self.icon.is_some() { 8.0 } else { 0.0 };
        self.content_size = vec2f(
            icon_size.x + gap + text_size.x,
            text_size.y.max(icon_size.y),
        );
    }
}

impl Element for NewProjectButton {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.layout_children(app);
        let natural = self.content_size.x + 24.0;
        let width = self
            .width
            .unwrap_or(natural)
            .min(constraint.max.x.max(0.0))
            .max(0.0);
        let size = vec2f(width, self.height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(rect);
        if let Some(renderer) = ctx.renderer.as_mut() {
            let fill = if hovered {
                app.theme.color(self.hover_fill)
            } else {
                app.theme.color(self.fill)
            };
            renderer.fill_rounded_rect(rect, fill, self.radius);
        }
        self.layout_children(app);
        let gap = if self.icon.is_some() { 8.0 } else { 0.0 };
        let group_width = self.content_size.x;
        let mut x = origin.x + (size.x - group_width).max(0.0) / 2.0;
        if let Some(icon) = self.icon_element.as_mut() {
            let icon_size = icon.size().unwrap_or(Vector2F::zero());
            icon.paint(
                vec2f(x, origin.y + (size.y - icon_size.y).max(0.0) / 2.0),
                ctx,
                app,
            );
            x += icon_size.x + gap;
        }
        if let Some(text) = self.text.as_mut() {
            let text_size = text.size().unwrap_or(Vector2F::zero());
            text.paint(
                vec2f(x, origin.y + (size.y - text_size.y).max(0.0) / 2.0),
                ctx,
                app,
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
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let mut clicked = false;
        if let Some(callback) = self.on_click.as_ref() {
            let mut action = || clicked = true;
            let handled = handle_mouse_event(&mut self.state, event, bounds, ctx, &mut action);
            if clicked {
                (callback.borrow_mut())();
            }
            return handled;
        }
        let _ = app;
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut || {})
    }
}

/// A small text-only action in the reference's focus blue (`Learn more`).
struct NewProjectTextLink {
    label: String,
    on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    text: Option<Box<dyn Element>>,
    state: InteractiveState,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl NewProjectTextLink {
    fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
            on_click: None,
            text: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for NewProjectTextLink {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        if self.text.is_none() {
            self.text = Some(
                Text::new(self.label.clone())
                    .with_theme_color(ColorToken::Focus, app)
                    .with_font_size(12.0)
                    .with_max_lines(1)
                    .finish(),
            );
        }
        let size = self.text.as_mut().unwrap().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(text) = self.text.as_mut() {
            text.paint(origin, ctx, app);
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
        _app: &AppContext,
    ) -> bool {
        let Some(bounds) = self.bounds() else {
            return false;
        };
        let mut clicked = false;
        let handled =
            handle_mouse_event(&mut self.state, event, bounds, ctx, &mut || clicked = true);
        if clicked {
            if let Some(callback) = self.on_click.as_ref() {
                (callback.borrow_mut())();
            }
        }
        handled
    }
}

/// A child whose open popup must paint above the rest of the dialog. The
/// immediate-mode tree paints in child order, so the resource tray would be
/// covered by the hint band and Skip row below it; while it is open this
/// wrapper queues the same element into the frame's last-painted layer.
struct MenuOverlay {
    inner: Rc<RefCell<Box<dyn Element>>>,
    open: Rc<RefCell<bool>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl MenuOverlay {
    fn new(child: Box<dyn Element>, open: Rc<RefCell<bool>>) -> Self {
        Self {
            inner: Rc::new(RefCell::new(child)),
            open,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for MenuOverlay {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.inner.borrow_mut().layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.inner.borrow_mut().paint(origin, ctx, app);
        if *self.open.borrow() {
            app.hover_chips
                .borrow_mut()
                .push_shared(origin, Rc::clone(&self.inner));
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
        self.inner.borrow_mut().dispatch_event(event, ctx, app)
    }
}

impl UiState {
    /// Open Create Project from `target`, on the Local tab.
    pub fn open_new_project_dialog(&mut self, target: NewProjectTarget) {
        self.new_project = NewProjectDialog::showing(target);
    }

    /// Put the dialog away without changing any project.
    pub fn close_new_project_dialog(&mut self) {
        self.new_project = NewProjectDialog::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_ui::elements::{EventContext, LayoutContext};
    use goble_ui::event::DispatchedEvent;
    use goble_ui::geometry::vec2f;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;

    fn frame(dark: bool) -> AppContext {
        AppContext {
            theme: if dark {
                goble_ui::theme::Theme::dark()
            } else {
                goble_ui::theme::Theme::light()
            },
            ..AppContext::default()
        }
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

    fn text_origin(commands: &[RenderCommand], needle: &str) -> Option<Vector2F> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
            _ => None,
        })
    }

    fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut EventContext::default(), app);
        }
    }

    fn local() -> NewProjectDialog {
        NewProjectDialog::showing(NewProjectTarget::Composer)
    }

    #[test]
    fn the_local_tab_matches_the_reference_card() {
        let app = frame(true);
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&log);
        let callback: NewProjectCallback = Rc::new(RefCell::new(move |action| {
            sink.borrow_mut().push(action);
        }));
        let mut root = build_dialog(&app, &local(), callback);
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let labels = texts(&commands);
        for label in [
            "Create Project",
            "This Computer",
            "Remote",
            "Select Folder(s)",
            "Add Folder",
            "Skip",
        ] {
            assert!(
                labels.iter().any(|text| text == label),
                "draws {label:?}: {labels:?}"
            );
        }
        assert!(
            !labels.iter().any(|text| text == "Add Resource"),
            "the local tab has no resource control: {labels:?}"
        );

        // The card is the reference's 16pt rounded, 1px bordered panel.
        let card = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - 16.0).abs() < 0.01 => Some(*rect),
                _ => None,
            })
            .expect("the card paints its rounded surface");
        assert!(
            card.width() > 400.0,
            "the card is the modal width: {card:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { width, corner_radius, .. }
                    if (*width - 1.0).abs() < 0.01 && (*corner_radius - 16.0).abs() < 0.01
            )),
            "the card has the 1px border: {commands:?}"
        );

        // The segmented control switches tab, and Add Folder reports the pick.
        let remote = text_origin(&commands, "Remote").expect("the Remote segment");
        click(&mut root, &app, remote + vec2f(8.0, 6.0));
        assert_eq!(
            log.borrow().last(),
            Some(&NewProjectAction::SelectTab(NewProjectTab::Remote))
        );
        let add = text_origin(&commands, "Add Folder").expect("the Add Folder label");
        click(&mut root, &app, add + vec2f(2.0, 4.0));
        assert!(
            log.borrow().contains(&NewProjectAction::AddPath),
            "Add Folder asks the host for the picker: {:?}",
            log.borrow()
        );
    }

    #[test]
    fn the_remote_tab_draws_the_hint_and_the_resource_popover() {
        let app = frame(false);
        let mut dialog = local();
        dialog.select_tab(NewProjectTab::Remote);
        *dialog.resources_open.borrow_mut() = true;
        let mut root = build_dialog(&app, &dialog, Rc::new(RefCell::new(|_| {})));
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let labels = texts(&commands);
        for label in [
            "Select Resource(s)",
            "Add Resource",
            "Uploaded files and connected resources are mounted in your cloud environment.",
            "Learn more",
            "Upload Files",
            "Google Drive",
            "GitHub",
        ] {
            assert!(
                labels.iter().any(|text| text == label),
                "draws {label:?}: {labels:?}"
            );
        }
        assert_eq!(
            labels
                .iter()
                .filter(|text| text.as_str() == "Not connected")
                .count(),
            2,
            "both providers name their disconnected state: {labels:?}"
        );
        let icons: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        for icon in ["file", "google-drive", "github"] {
            assert!(
                icons.contains(&icon),
                "the resource rows draw {icon:?}: {icons:?}"
            );
        }
    }

    #[test]
    fn skip_and_the_close_x_ask_the_host_to_close_without_a_project() {
        let app = frame(true);
        let log = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&log);
        let callback: NewProjectCallback = Rc::new(RefCell::new(move |action| {
            sink.borrow_mut().push(action);
        }));
        let mut root = build_dialog(&app, &local(), callback);
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let skip = text_origin(&commands, "Skip").expect("the Skip label");
        click(&mut root, &app, skip + vec2f(2.0, 4.0));
        assert_eq!(log.borrow().last(), Some(&NewProjectAction::Close));

        let x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. } if name == "close" => Some(*origin),
                _ => None,
            })
            .expect("the close X");
        click(&mut root, &app, x + vec2f(4.0, 4.0));
        assert_eq!(log.borrow().last(), Some(&NewProjectAction::Close));
    }

    #[test]
    fn a_closed_dialog_takes_no_space_and_no_clicks() {
        let app = frame(true);
        let mut root = build_dialog(
            &app,
            &NewProjectDialog::default(),
            Rc::new(RefCell::new(|_| {})),
        );
        let size = root.layout(
            SizeConstraint::loose(vec2f(1200.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size, Vector2F::zero());
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        assert!(texts(&commands).is_empty());
    }
}
