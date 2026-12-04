//! 535/536: the side-panel Browser tab chrome.
//!
//! The composited native webview (WKWebView/WebView2/WebKitGTK) is a platform
//! surface owned outside this element tree; this module draws its chrome and an
//! honest placeholder when the current build has no native view. The URL is
//! per-conversation and lives in app state, so switching conversations keeps
//! each browser where it was.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::{
    AppContext, Border, Container, CrossAxisAlignment, EdgeInsets, Element, Expanded, Fill, Flex,
    Icon, MainAxisSize, Text, TextInput,
};
use goble_ui::theme::ColorToken;
use goble_ui::platform::window::WindowControl;

use super::UiSnapshot;

pub(crate) fn build_browser_tab(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let current_url = state.browser_url.borrow().clone();
    let shown_url = if current_url.trim().is_empty() {
        "https://www.google.com/".to_string()
    } else {
        current_url
    };
    let url = state.browser_url.clone();
    let url_for_field = url.clone();
    let url_for_buttons = url.clone();
    let field = TextInput::new()
        .with_value(shown_url.clone())
        .with_placeholder("https://")
        .with_full_width(true)
        .with_on_change(move |value| *url_for_field.borrow_mut() = value)
        .finish();
    let _ = url_for_buttons;
    let control_back = app.window_control.clone();
    let control_forward = app.window_control.clone();
    let control_reload = app.window_control.clone();
    let control_stop = app.window_control.clone();
    let bar = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(4.0)
        .with_child(TooltipButton::new(app, "arrow-left", "Back", move || {
            control_back.browser_back()
        }))
        .with_child(TooltipButton::new(app, "arrow-right", "Forward", move || {
            control_forward.browser_forward()
        }))
        .with_child(TooltipButton::new(app, "refresh", "Reload", move || {
            control_reload.browser_reload()
        }))
        .with_child(TooltipButton::new(app, "x", "Stop", move || {
            control_stop.browser_reload()
        }))
        .with_child(Expanded::new(field).finish())
        .with_child(TooltipButton::new(app, "external-link", "Open in browser", || {}))
        .finish();
    // Same 36 pt bar as the side-panel tab topbars, not a taller toolbar.
    let bar = goble_ui::elements::ConstrainedBox::new(
        Container::new(bar)
            .with_padding(EdgeInsets::new(6.0, 3.0, 6.0, 3.0))
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .finish(),
    )
    .with_height(36.0)
    .finish();
    let placeholder = Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Icon::new("globe")
                    .with_size(28.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Text::new("Native web view unavailable in this build")
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Text::new("The URL and browser state are preserved per conversation.")
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_size(11.0)
                    .finish(),
            )
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
    .finish();
    let column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(bar)
        .with_child(
            Container::new(
                Expanded::new(
                    BrowserSurface::new(placeholder, app.window_control.clone(), shown_url.clone())
                        .finish(),
                )
                .finish(),
            )
            .finish(),
        )
        .finish();
    // 557: the page area is edge-to-edge; no frame, border, margin or inset.
    column
}

/// 717: the page viewport. Painting it records the exact native-view bounds for
/// the winit loop, which owns the composited Wry WebView.
struct BrowserSurface {
    child: Box<dyn Element>,
    window_control: WindowControl,
    url: String,
    size: Option<goble_ui::geometry::Vector2F>,
    origin: Option<goble_ui::elements::Point>,
}

impl BrowserSurface {
    fn new(child: Box<dyn Element>, window_control: WindowControl, url: String) -> Self {
        Self {
            child,
            window_control,
            url,
            size: None,
            origin: None,
        }
    }
    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for BrowserSurface {
    fn layout(
        &mut self,
        constraint: goble_ui::elements::SizeConstraint,
        ctx: &mut goble_ui::elements::LayoutContext,
        app: &AppContext,
    ) -> goble_ui::geometry::Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }
    fn paint(
        &mut self,
        origin: goble_ui::geometry::Vector2F,
        ctx: &mut goble_ui::elements::PaintContext,
        app: &AppContext,
    ) {
        self.origin = Some(goble_ui::elements::Point::from_vec2f(origin, Default::default()));
        self.child.paint(origin, ctx, app);
        if let Some(size) = self.size {
            self.window_control.show_browser(
                &self.url,
                goble_ui::geometry::rectf(origin.x, origin.y, size.x, size.y),
            );
        }
    }
    fn size(&self) -> Option<goble_ui::geometry::Vector2F> {
        self.size
    }
    fn origin(&self) -> Option<goble_ui::elements::Point> {
        self.origin
    }
    fn dispatch_event(
        &mut self,
        event: &goble_ui::event::DispatchedEvent,
        ctx: &mut goble_ui::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

struct TooltipButton {
    inner: Box<dyn Element>,
}

impl TooltipButton {
    fn new(
        app: &AppContext,
        icon: &'static str,
        tooltip: &str,
        on_click: impl FnMut() + 'static,
    ) -> Box<dyn Element> {
        let icon = Icon::new(icon)
            .with_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish();
        let button = goble_ui::elements::TopbarButton::new(icon)
            .with_size(24.0)
            .with_corner_radius(6.0)
            .with_on_click(on_click)
            .finish();
        goble_ui::elements::Tooltip::new(button, tooltip.to_string())
            .with_position(goble_ui::elements::TooltipPosition::Below)
            .finish()
    }
}

impl Element for TooltipButton {
    fn layout(
        &mut self,
        constraint: goble_ui::elements::SizeConstraint,
        ctx: &mut goble_ui::elements::LayoutContext,
        app: &AppContext,
    ) -> goble_ui::geometry::Vector2F {
        self.inner.layout(constraint, ctx, app)
    }
    fn paint(
        &mut self,
        origin: goble_ui::geometry::Vector2F,
        ctx: &mut goble_ui::elements::PaintContext,
        app: &AppContext,
    ) {
        self.inner.paint(origin, ctx, app);
    }
    fn dispatch_event(
        &mut self,
        event: &goble_ui::event::DispatchedEvent,
        ctx: &mut goble_ui::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        self.inner.dispatch_event(event, ctx, app)
    }
    fn size(&self) -> Option<goble_ui::geometry::Vector2F> {
        self.inner.size()
    }
    fn origin(&self) -> Option<goble_ui::elements::Point> {
        self.inner.origin()
    }
}
