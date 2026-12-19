//! The SSH connect overlay/surface: shown in a remote window while the
//! connection is still preparing, installing the runtime, starting the remote
//! Goble server, or has failed (with a clear Retry action).
//!
//! While the window is connected the normal workspace is drawn instead; the
//! sidebar selector/status row keeps showing every phase until then.

use goble_ui::elements::{
    AppContext, Border, Button, ButtonVariant, Container, CrossAxisAlignment, EdgeInsets, Element,
    Expanded, Fill, Flex, Icon, MainAxisAlignment, MainAxisSize, Padding, Text,
};
use goble_ui::theme::{ColorToken, SpacingToken};

use crate::ssh_remote::SshConnectionState;

use super::actions::UiActions;
use super::snapshot::UiSnapshot;

/// Build the connect surface for the remote window, or `None` when the normal
/// workspace should be drawn (connected / local / stopped / switching local).
pub fn build_ssh_connect_surface(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Option<Box<dyn Element>> {
    let ssh = state.ssh_window.as_ref()?;
    let show = matches!(
        ssh.state,
        SshConnectionState::Connecting
            | SshConnectionState::InstallingGoble
            | SshConnectionState::StartingServer
            | SshConnectionState::Failed(_)
    );
    if !show {
        return None;
    }
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let md = app.theme.spacing_px(SpacingToken::Md);

    let error_message = match &ssh.state {
        SshConnectionState::Failed(message) => Some(message.trim().to_string()),
        _ => None,
    };
    let title = if error_message.is_some() {
        format!("Couldn't connect to {}", ssh.host)
    } else {
        format!("Connecting to {}", ssh.host)
    };
    let subtitle = if error_message.is_some() {
        format!("The remote Goble server is not reachable at {}.", ssh.address)
    } else {
        format!("Preparing the remote Goble runtime on {} ({})", ssh.host, ssh.address)
    };

    let mut card = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(sm);

    card = card.with_child(
        Padding::new(
            Icon::new(if error_message.is_some() {
                "circle-x"
            } else {
                "terminal-input"
            })
            .with_size(28.0)
            .with_theme_color(
                if error_message.is_some() {
                    ColorToken::Error
                } else {
                    ColorToken::Text
                },
                app,
            )
            .finish(),
            EdgeInsets::new(0.0, 0.0, 0.0, 4.0),
        )
        .finish(),
    );
    card = card.with_child(
        Text::new(title)
            .with_font_size(20.0)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
    );
    card = card.with_child(
        Text::new(subtitle)
            .with_font_size(12.0)
            .with_max_lines(2)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    );
    if let Some(error) = error_message {
        let error_card = Container::new(
            Flex::column()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Start)
                .with_spacing(6.0)
                .with_child(
                    Text::new("Connection failed")
                        .with_font_size(13.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_child(
                    Text::new(if error.is_empty() {
                        "The remote host did not answer.".to_string()
                    } else {
                        error
                    })
                    .with_font_size(12.0)
                    .with_max_lines(4)
                    .with_theme_color(ColorToken::Error, app)
                    .finish(),
                )
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(app.theme.radius_px())
        .with_padding(EdgeInsets::uniform(md))
        .finish();
        card = card.with_child(error_card);
        let retry = actions.on_ssh_retry.clone();
        let retry_button = Button::new(
            Text::new("Retry")
                .with_font_size(13.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_variant(ButtonVariant::Primary)
        .with_pill_radius()
        .with_primary_color(app.theme.live_accent())
        .with_on_click(move || (retry.borrow_mut())())
        .finish();
        card = card.with_child(Padding::new(retry_button, EdgeInsets::new(0.0, 8.0, 0.0, 0.0)).finish());
        card = card.with_child(
            Text::new("Retry opens a fresh SSH connection.")
                .with_font_size(11.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    } else {
        let phase_index = match ssh.state {
            SshConnectionState::Connecting => 0usize,
            SshConnectionState::InstallingGoble => 1,
            SshConnectionState::StartingServer => 2,
            SshConnectionState::Connected => 3,
            _ => 0,
        };
        let phases = [
            "Preparing SSH connection",
            "Installing Goble to remote host",
            "Starting Goble server on remote...",
            "Connected",
        ];
        let mut steps = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(10.0);
        for (index, label) in phases.iter().enumerate() {
            let done = index < phase_index;
            let active = index == phase_index;
            let icon = if done {
                "check"
            } else if active {
                "status-running"
            } else {
                "circle-x"
            };
            let color = if done {
                ColorToken::Muted
            } else if active {
                ColorToken::Text
            } else {
                ColorToken::Muted
            };
            let row = Flex::row()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(10.0)
                .with_child(
                    Icon::new(icon)
                        .with_size(14.0)
                        .with_theme_color(
                            if active {
                                ColorToken::Text
                            } else if done {
                                ColorToken::Muted
                            } else {
                                ColorToken::Muted
                            },
                            app,
                        )
                        .finish(),
                )
                .with_child(
                    Text::new(*label)
                        .with_font_size(13.0)
                        .with_theme_color(color, app)
                        .finish(),
                )
                .finish();
            steps = steps.with_child(row);
        }
        let progress_card = Container::new(steps.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .with_corner_radius(app.theme.radius_px())
            .with_padding(EdgeInsets::uniform(md))
            .finish();
        card = card.with_child(progress_card);
    }

    // Fill the ONE workspace sheet top-to-bottom. The centered column takes
    // the full available height, so the connect surface owns the whole single
    // pane instead of collapsing to a short top card with an empty pane area
    // below it.
    let centered = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(card.finish())
        .finish();
    let panel = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(Expanded::new(centered).finish())
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
    .with_padding(EdgeInsets::uniform(32.0))
    .finish();
    Some(panel)
}

