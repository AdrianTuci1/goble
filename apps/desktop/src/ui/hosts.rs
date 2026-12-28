//! Saved SSH hosts: the Cmd+Shift+N picker and the reconnect offer.
//!
//! The picker lists the entries from `~/.goble/hosts.toml`. A pick opens a
//! terminal pane running that host's `ssh -t` line; the pane keeps the entry's
//! name, so the same list can offer a reconnect after the session ends.
//! Arrow keys move the selection, Enter opens it, Escape and a backdrop click
//! close the picker without opening anything.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::settings::SettingsTextField;
use goble_ui::elements::{
    AppContext, Axis, Border, Button, ButtonVariant, Container, CrossAxisAlignment, Divider,
    EdgeInsets, Element, EventContext, Expanded, Fill, Flex, LayoutContext, MainAxisSize,
    PaintContext, Point, Scrollable, SizeConstraint, Spacer, Text,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::Vector2F;
use goble_ui::theme::{ColorToken, SpacingToken};
use goble_ui::Dialog;

use super::actions::UiActions;
use super::settings::pages::overlay_kit;
use super::snapshot::UiSnapshot;

/// Width of the saved-host picker.
pub const HOST_PICKER_WIDTH: f32 = 520.0;

/// Parsed config hosts shown before the static "more hosts" line. The dialog
/// has no persisted expansion flag in `UiSnapshot`, so the remainder stays an
/// honest count instead of a row that would forget it was open next frame.
const SSH_CONFIG_VISIBLE_HOSTS: usize = 8;

/// Build the Cmd+Shift+N saved-host picker. When it is closed the dialog
/// occupies no space and ignores events.
pub fn build_host_picker(
    _app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let open = state.ssh_host_picker_open;
    let content = HostPickerContent {
        open,
        hosts: state.ssh_host_entries.clone(),
        index: state.ssh_host_picker_index,
        on_move: actions.on_ssh_host_move.clone(),
        on_pick: actions.on_ssh_host_pick.clone(),
        on_close: actions.on_close_ssh_host_picker.clone(),
        root: None,
        size: None,
        origin: None,
    };
    let on_close = actions.on_close_ssh_host_picker.clone();
    Dialog::new(Box::new(content))
        .with_open(open)
        .with_width(HOST_PICKER_WIDTH)
        .with_on_close(move || (on_close.borrow_mut())())
        .finish()
}

struct HostPickerContent {
    open: bool,
    hosts: Vec<goble_core::hosts::HostEntry>,
    index: usize,
    on_move: Rc<RefCell<dyn FnMut(i32)>>,
    on_pick: Rc<RefCell<dyn FnMut(usize)>>,
    on_close: Rc<RefCell<dyn FnMut()>>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl HostPickerContent {
    fn selected(&self) -> usize {
        self.hosts.len().saturating_sub(1).min(self.index)
    }

    fn rebuild(&mut self, app: &AppContext) {
        let sm = app.theme.spacing_px(SpacingToken::Sm);
        let md = app.theme.spacing_px(SpacingToken::Md);
        let selected = self.selected();

        let header = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(sm)
            .with_child(
                Text::new("Saved SSH hosts")
                    .with_font_size(13.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(Spacer::new().finish())
            .with_child(
                Text::new("~/.goble/hosts.toml")
                    .with_font_size(10.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish();

        let mut list = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(4.0);
        if self.hosts.is_empty() {
            list = list.with_child(
                Container::new(
                    Text::new("No saved hosts yet — add a [[hosts]] table to hosts.toml")
                        .with_font_size(12.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_padding(EdgeInsets::uniform(md))
                .finish(),
            );
        } else {
            for (pos, host) in self.hosts.iter().enumerate() {
                let text = format!("{}\t{}", host.name, host.target());
                let variant = if pos == selected {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                };
                let on_pick = self.on_pick.clone();
                let button = Button::new(
                    Text::new(text)
                        .with_font_size(12.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_variant(variant)
                .with_on_click(move || (on_pick.borrow_mut())(pos))
                .finish();
                list = list.with_child(button);
            }
        }

        let column = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(sm)
            .with_child(header)
            .with_child(Divider::horizontal().finish())
            .with_child(
                Expanded::new(Scrollable::new(list.finish(), Axis::Vertical).finish()).finish(),
            )
            .with_child(
                Text::new("Enter opens the host · Esc closes")
                    .with_font_size(10.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        let panel = Container::new(column.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_padding(EdgeInsets::uniform(md))
            .with_corner_radius(app.theme.radius_px());
        self.root = Some(panel.finish());
    }
}

impl Element for HostPickerContent {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = if self.open {
            self.rebuild(app);
            self.root
                .as_mut()
                .expect("the picker rebuilt its panel")
                .layout(constraint, ctx, app)
        } else {
            Vector2F::zero()
        };
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if !self.open {
            return;
        }
        if let Some(root) = &mut self.root {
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
        if !self.open {
            return false;
        }
        match event {
            DispatchedEvent::KeyDown { key, .. } => {
                match key.as_str() {
                    "ArrowDown" => (self.on_move.borrow_mut())(1),
                    "ArrowUp" => (self.on_move.borrow_mut())(-1),
                    "Enter" => {
                        if !self.hosts.is_empty() {
                            (self.on_pick.borrow_mut())(self.selected());
                        }
                    }
                    "Escape" => (self.on_close.borrow_mut())(),
                    _ => {}
                }
                // The picker is modal while it is up: its keys never reach a
                // pane behind it.
                true
            }
            _ => self
                .root
                .as_mut()
                .map(|root| root.dispatch_event(event, ctx, app))
                .unwrap_or(false),
        }
    }
}

/// The reconnect offer a saved-host pane shows when its session ends. Opening
/// it again restarts the pane's shell and runs the saved host's line; the
/// dismiss button (and Escape) leaves the pane on its plain local shell.
pub fn build_reconnect_prompt(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let prompt = state.ssh_reconnect_prompt.clone();
    let open = prompt.is_some();
    let host = prompt
        .as_ref()
        .map(|(_, host)| host.clone())
        .unwrap_or_default();

    let md = app.theme.spacing_px(SpacingToken::Md);
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let reconnect = actions.on_ssh_reconnect.clone();
    let dismiss = actions.on_ssh_reconnect_dismiss.clone();
    let dismiss_close = actions.on_ssh_reconnect_dismiss.clone();
    let dismiss_key = actions.on_ssh_reconnect_dismiss.clone();

    let content = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(sm)
        .with_child(
            Text::new("SSH session ended")
                .with_font_size(13.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(
            Text::new(format!(
                "The connection to {host} ended. Reconnect this pane?"
            ))
            .with_font_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        )
        .with_child(
            Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(sm)
                .with_child(Spacer::new().finish())
                .with_child(
                    Button::new(Text::new("Dismiss").finish())
                        .with_variant(ButtonVariant::Ghost)
                        .with_on_click(move || (dismiss.borrow_mut())())
                        .finish(),
                )
                .with_child(
                    Button::new(Text::new("Reconnect").finish())
                        .with_variant(ButtonVariant::Primary)
                        .with_on_click(move || (reconnect.borrow_mut())())
                        .finish(),
                )
                .finish(),
        );
    let panel = Container::new(content.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
        .with_padding(EdgeInsets::uniform(md))
        .with_corner_radius(app.theme.radius_px());

    Dialog::new(Box::new(EscapeToClose {
        child: panel.finish(),
        on_close: dismiss_key,
    }))
    .with_open(open)
    .with_width(HOST_PICKER_WIDTH)
    .with_on_close(move || (dismiss_close.borrow_mut())())
    .finish()
}

/// A prompt whose `Escape` key dismisses it. The dialog closes on a backdrop
/// click; its panel content owns the key, so the prompt wires both paths to the
/// same handler.
struct EscapeToClose {
    child: Box<dyn Element>,
    on_close: Rc<RefCell<dyn FnMut()>>,
}

impl Element for EscapeToClose {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.child.layout(constraint, ctx, app)
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.child.paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.child.size()
    }

    fn origin(&self) -> Option<Point> {
        self.child.origin()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        if let DispatchedEvent::KeyDown { key, .. } = event {
            if key == "Escape" {
                (self.on_close.borrow_mut())();
                return true;
            }
        }
        self.child.dispatch_event(event, ctx, app)
    }
}

/// The Workspaces "+" menu's "SSH Host…" overlay. It follows the shared
/// centered-overlay design system used by Add model: Surface sheet, 1px
/// Border, 16px radius, 24px padding, 18/600 title, 13/600 labels, pill fields,
/// Cancel + primary Connect, and the same inline error/focus treatment.
pub fn build_ssh_target_overlay(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let open = state.ssh_target_open;
    let on_close = actions.on_close_ssh_target.clone();
    Dialog::new(ssh_target_content(app, state, actions))
        .with_open(open)
        .with_width(overlay_kit::modal_width(state.window_size.x))
        .with_height_fraction(overlay_kit::MODAL_HEIGHT_FRACTION)
        .with_max_height(overlay_kit::MODAL_MAX_HEIGHT)
        .with_top_inset(crate::ui::chrome::TOP_CHROME_HEIGHT)
        .with_close_on_escape(true)
        .with_on_close(move || (on_close.borrow_mut())())
        .finish()
}

fn ssh_target_content(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    use goble_ui::elements::{HoverRow, Icon};

    let close = actions.on_close_ssh_target.clone();
    let mut children: Vec<Box<dyn Element>> = vec![
        overlay_kit::modal_title(app, "Open SSH Host", move || {
            (close.borrow_mut())();
        }),
        overlay_kit::gap(10.0),
        overlay_kit::hint_line(
            app,
            "Enter [user@]host[:port], or pick a host from your SSH config. Then create the project in its window.",
        ),
        overlay_kit::gap(14.0),
    ];

    let on_change = actions.on_ssh_target_change.clone();
    let on_focus = actions.on_ssh_target_focus.clone();
    let on_submit = actions.on_ssh_target_connect.clone();
    let field = SettingsTextField::new()
        .with_value(state.ssh_target_draft.clone())
        .with_placeholder("user@host:port")
        .with_focused(state.ssh_target_focused)
        .with_pill()
        .with_on_change(move |text| (on_change.borrow_mut())(text))
        .with_on_focus_change(move |focused| (on_focus.borrow_mut())(focused))
        .with_on_submit(move || (on_submit.borrow_mut())())
        .finish();
    let can_connect = !state.ssh_target_draft.trim().is_empty();
    let on_connect = actions.on_ssh_target_connect.clone();
    let connect = overlay_kit::primary_button_state(app, "Connect", !can_connect, move || {
        (on_connect.borrow_mut())()
    });
    // Reference layout: the Connect button sits beside the pill input on the
    // same centred content block, not in a separate footer row.
    let input_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(Expanded::new(field).finish())
        .with_child(connect)
        .finish();
    children.push(input_row);
    if let Some(error) = &state.ssh_target_error {
        children.push(overlay_kit::gap(6.0));
        children.push(overlay_kit::error_line(app, error));
    }

    // The single interchangeable status line: while a connection is in
    // progress (or failed) this one line is replaced in place with the
    // current phase — never a checklist or progress card.
    if let Some(progress) = &state.ssh_connect_progress {
        let failed = matches!(progress, crate::ssh_remote::SshConnectionState::Failed(_));
        let icon = if failed { "circle-x" } else { "status-running" };
        let color = if failed {
            ColorToken::Error
        } else {
            ColorToken::Muted
        };
        let status = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(goble_ui::elements::MainAxisAlignment::Start)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                Icon::new(icon)
                    .with_size(12.0)
                    .with_theme_color(color, app)
                    .finish(),
            )
            .with_child(
                Text::new(crate::ssh_remote::ssh_connect_status_message(progress))
                    .with_font_size(12.0)
                    .with_max_lines(2)
                    .with_theme_color(color, app)
                    .finish(),
            )
            .finish();
        children.push(overlay_kit::gap(12.0));
        children.push(status);
    }
    children.push(overlay_kit::gap(14.0));

    // Recent hosts, as in the reference: the persisted aliases chosen before,
    // or an honest empty line when none have been used yet.
    let mut recent = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(4.0)
        .with_child(overlay_kit::field_label(app, "Recent"));
    if state.ssh_recent_hosts.is_empty() {
        recent = recent.with_child(overlay_kit::hint_line(app, "No recent hosts yet."));
    } else {
        for alias in state.ssh_recent_hosts.iter().take(3) {
            let row = Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(10.0)
                .with_child(
                    Icon::new("history")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_child(
                    Text::new(alias.clone())
                        .with_font_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .finish();
            let mut item = HoverRow::new(row)
                .with_padding(EdgeInsets::new(8.0, 6.0, 8.0, 6.0))
                .with_corner_radius(8.0);
            if let Some(index) = state
                .ssh_config_hosts
                .iter()
                .position(|host| &host.alias == alias)
            {
                let pick = actions.on_ssh_pick_config_host.clone();
                item = item.with_on_click(move || (pick.borrow_mut())(index));
            }
            recent = recent.with_child(item.finish());
        }
    }
    children.push(recent.finish());
    children.push(overlay_kit::gap(14.0));

    let config_label = if state.ssh_config_path.ends_with("/.ssh/config") {
        format!("{} (default)", display_tilde(&state.ssh_config_path))
    } else {
        display_tilde(&state.ssh_config_path)
    };
    let choose = actions.on_ssh_choose_config.clone();
    let config_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(
            Text::new(format!("SSH config: {config_label}"))
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(
            HoverRow::new(
                Text::new("Choose File…")
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(6.0, 2.0, 6.0, 2.0))
            .with_corner_radius(6.0)
            .with_on_click(move || (choose.borrow_mut())())
            .finish(),
        )
        .finish();
    children.push(config_row);
    children.push(overlay_kit::gap(12.0));

    let mut list = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0);
    if state.ssh_config_hosts.is_empty() {
        list = list.with_child(overlay_kit::hint_line(
            app,
            "No concrete hosts in this config.",
        ));
    } else {
        for (index, host) in state
            .ssh_config_hosts
            .iter()
            .take(SSH_CONFIG_VISIBLE_HOSTS)
            .enumerate()
        {
            let pick = actions.on_ssh_pick_config_host.clone();
            list = list.with_child(
                HoverRow::new(
                    Flex::row()
                        .with_cross_axis_alignment(CrossAxisAlignment::Center)
                        .with_spacing(10.0)
                        .with_child(
                            // The reference draws the terminal glyph inside a
                            // small rounded square; the atlas has no such icon,
                            // so the square is the icon's own frame.
                            Container::new(
                                Icon::new("terminal-input")
                                    .with_size(10.0)
                                    .with_theme_color(ColorToken::Muted, app)
                                    .finish(),
                            )
                            .with_padding(EdgeInsets::new(3.0, 2.0, 3.0, 2.0))
                            .with_border(
                                Border::all(1.0).with_border_color(app.theme.color(ColorToken::Muted)),
                            )
                            .with_corner_radius(4.0)
                            .finish(),
                        )
                        .with_child(
                            Text::new(host.alias.clone())
                                .with_font_size(14.0)
                                .with_line_height(20.0 / 14.0)
                                .with_theme_color(ColorToken::Text, app)
                                .finish(),
                        )
                        .finish(),
                )
                .with_padding(EdgeInsets::new(8.0, 6.0, 8.0, 6.0))
                .with_corner_radius(8.0)
                .with_on_click(move || (pick.borrow_mut())(index))
                .finish(),
            );
        }
        let hidden = state
            .ssh_config_hosts
            .len()
            .saturating_sub(SSH_CONFIG_VISIBLE_HOSTS);
        if hidden > 0 {
            let plural = if hidden == 1 { "host" } else { "hosts" };
            list = list.with_child(
                Container::new(
                    overlay_kit::hint_line(app, &format!("… {hidden} more {plural} in this file")),
                )
                .with_padding(EdgeInsets::new(8.0, 4.0, 8.0, 4.0))
                .finish(),
            );
        }
    }
    let config_section = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(4.0)
        .with_child(overlay_kit::field_label(app, "SSH Config"))
        .with_child(list.finish())
        .finish();
    children.push(config_section);

    let body = overlay_kit::modal_body(children);
    let close_dispatch = actions.on_close_ssh_target.clone();
    let cancel = overlay_kit::cancel_button("Cancel", move || (close_dispatch.borrow_mut())());
    let footer = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(goble_ui::elements::MainAxisAlignment::End)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(cancel)
            .finish(),
    )
    .with_padding(EdgeInsets::new(
        overlay_kit::MODAL_PADDING,
        0.0,
        overlay_kit::MODAL_PADDING,
        overlay_kit::MODAL_PADDING,
    ))
    .finish();
    overlay_kit::modal_shell(
        app,
        body,
        footer,
        Rc::clone(&state.settings.sheet_scroll),
    )
}

/// `~/.ssh/config` for the home directory, else the path itself.
fn display_tilde(path: &str) -> String {
    match crate::state::home_directory() {
        Some(home) if path.starts_with(&home) => path.replacen(&home, "~", 1),
        _ => path.to_string(),
    }
}
