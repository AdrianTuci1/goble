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
    Icon, MainAxisSize, PaintContext, Point, SizeConstraint, Text, TextInput,
};
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::browser_meta::page_label;
use goble_ui::platform::window::WindowControl;
use goble_ui::platform::BrowserFavicon;
use goble_ui::theme::ColorToken;

use super::UiSnapshot;

/// 1016: the Browser tab's label. The live page title, then the page's
/// hostname while the title is missing, then `Browser` for a blank address.
pub(crate) fn browser_tab_label(state: &UiSnapshot) -> String {
    page_label(&state.browser_title, &state.browser_url.borrow())
}

/// 1017: a favicon drawn at a fixed square size, with the platform's globe as
/// the fallback. The image's alpha already has rounded corners, so there is no
/// white plate behind it.
pub(crate) struct FaviconIcon {
    favicon: Option<BrowserFavicon>,
    fallback: Box<dyn Element>,
    size: f32,
    measured: Option<Vector2F>,
    origin: Option<Point>,
}

impl FaviconIcon {
    pub(crate) fn new(
        app: &AppContext,
        favicon: Option<BrowserFavicon>,
        size: f32,
        token: ColorToken,
    ) -> Self {
        let fallback = Icon::new("globe")
            .with_size(size)
            .with_theme_color(token, app)
            .finish();
        Self {
            favicon,
            fallback,
            size,
            measured: None,
            origin: None,
        }
    }
    pub(crate) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for FaviconIcon {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut goble_ui::elements::LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.size, self.size);
        let _ = self
            .fallback
            .layout(SizeConstraint::tight(size), ctx, app);
        let measured = vec2f(
            size.x.min(constraint.max.x).max(constraint.min.x),
            size.y.min(constraint.max.y).max(constraint.min.y),
        );
        self.measured = Some(measured);
        measured
    }
    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.measured else {
            return;
        };
        if let Some(favicon) = &self.favicon {
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.draw_image(
                    rectf(origin.x, origin.y, size.x, size.y),
                    format!("browser-favicon:{}", favicon.source),
                    favicon.width,
                    favicon.height,
                    favicon.frame_seq,
                    favicon.data.clone(),
                );
            }
        } else {
            self.fallback.paint(origin, ctx, app);
        }
    }
    fn size(&self) -> Option<Vector2F> {
        self.measured
    }
    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// 1007: the Browser tab's single thin chrome bar.
pub(crate) const BROWSER_BAR_HEIGHT: f32 = 36.0;
/// The URL pill's minimum height inside that bar.
pub(crate) const BROWSER_URL_MIN_HEIGHT: f32 = 32.0;

pub(crate) fn build_browser_tab(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let current_url = state.browser_url.borrow().clone();
    let shown_url = if current_url.trim().is_empty() {
        "https://www.google.com/".to_string()
    } else {
        current_url
    };
    let url = state.browser_url.clone();
    let draft = state.browser_url_draft.clone();
    let focused = state.browser_url_focused.clone();
    // Keep the draft in step with the live URL whenever the field is not being
    // edited (a new tab, back/forward, a restored conversation).
    if !*focused.borrow() {
        *draft.borrow_mut() = shown_url.clone();
    }
    let draft_for_change = draft.clone();
    let focus_for_change = focused.clone();
    let draft_for_submit = draft.clone();
    let live_for_submit = url.clone();
    let focus_for_submit = focused.clone();
    // Enter commits the draft: the live URL changes, which makes the native
    // view load it; typing itself never navigates.
    let field = TextInput::new()
        .with_value(draft.borrow().clone())
        .with_placeholder("https://")
        .with_plain(true)
        .with_full_width(true)
        .with_font_size(13.0)
        .with_focused(*focused.borrow())
        .with_on_change(move |value| *draft_for_change.borrow_mut() = value)
        .with_on_focus_change(move |gained| *focus_for_change.borrow_mut() = gained)
        .with_on_submit(move || {
            let next = draft_for_submit.borrow().clone();
            *live_for_submit.borrow_mut() = next;
            *focus_for_submit.borrow_mut() = false;
        })
        .finish();
    let control_back = app.window_control.clone();
    let control_forward = app.window_control.clone();
    let control_reload = app.window_control.clone();
    let left = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(TooltipButton::new(app, "arrow-left", "Back", move || {
            control_back.browser_back()
        }))
        .with_child(TooltipButton::new(app, "arrow-right", "Forward", move || {
            control_forward.browser_forward()
        }))
        .with_child(TooltipButton::new(app, "refresh", "Reload", move || {
            control_reload.browser_reload()
        }))
        .finish();
    // One rounded field: sliders mark + plain input, single 1 px casing.
    let url_pill = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(
                Icon::new("sliders-two")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(Expanded::new(field).finish())
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(BROWSER_URL_MIN_HEIGHT / 2.0)
    .with_padding(EdgeInsets::new(12.0, 0.0, 12.0, 0.0))
    .finish();
    let url_pill = goble_ui::elements::ConstrainedBox::new(url_pill)
        .with_height(BROWSER_URL_MIN_HEIGHT)
        .finish();
    let right = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(TooltipButton::new(app, "archive-arrow-down", "Download", || {}))
        .with_child(TooltipButton::new(app, "globe", "Translate", || {}))
        .with_child(TooltipButton::new(app, "image", "Screenshot", || {}))
        .with_child(TooltipButton::new(app, "link", "Open in browser", || {}))
        .finish();
    let bar = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(left)
        .with_child(Expanded::new(url_pill).finish())
        .with_child(right)
        .finish();
    let bar = Container::new(bar)
        .with_padding(EdgeInsets::new(10.0, 2.0, 10.0, 2.0))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .finish();
    let bar = goble_ui::elements::ConstrainedBox::new(bar)
        .with_height(BROWSER_BAR_HEIGHT)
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
        // 1008: the native page owns the ENTIRE tab client area. The child is
        // laid out tight to the offered rect (not at its intrinsic content
        // width), so the recorded Wry bounds are the painted tab bounds.
        let offered = if constraint.max.x.is_finite() && constraint.max.y.is_finite() {
            goble_ui::elements::SizeConstraint::new(constraint.max, constraint.max)
        } else {
            constraint
        };
        let _ = self.child.layout(offered, ctx, app);
        // The native view owns the offered tab rect even when the placeholder
        // child is narrower than it; otherwise Wry is pinned to the child's
        // intrinsic width and leaves a black unused region beside the page.
        let size = offered.max;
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

#[cfg(test)]
mod tests {
    use super::*;
    use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::geometry::{vec2f, Vector2F};

    /// A child that fills whatever box the browser surface offers, so the test
    /// reads the surface's own recorded native-view bounds rather than a
    /// child's intrinsic size.
    struct Fill;
    impl Element for Fill {
        fn layout(
            &mut self,
            constraint: SizeConstraint,
            _ctx: &mut LayoutContext,
            _app: &AppContext,
        ) -> Vector2F {
            constraint.max
        }
        fn paint(&mut self, _o: Vector2F, _ctx: &mut PaintContext, _app: &AppContext) {}
        fn size(&self) -> Option<Vector2F> {
            None
        }
        fn origin(&self) -> Option<goble_ui::elements::Point> {
            None
        }
    }

    #[test]
    fn the_browser_chrome_is_thin_with_a_minimum_url_pill() {
        assert_eq!(BROWSER_BAR_HEIGHT, 36.0);
        assert_eq!(BROWSER_URL_MIN_HEIGHT, 32.0);
    }

    /// 1008/1010: the native view records the tab's whole client rect, with no
    /// inset around the page area.
    #[test]
    fn the_browser_surface_records_the_whole_tab_rect_edge_to_edge() {
        let app = AppContext::default();
        let control = WindowControl::default();
        let mut surface = BrowserSurface::new(Box::new(Fill), control.clone(), "https://x".into());
        let area = vec2f(620.0, 410.0);
        let size = surface.layout(
            SizeConstraint::loose(area),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size, area);
        surface.paint(vec2f(11.0, 47.0), &mut PaintContext::default(), &app);
        let request = control.take_browser_request();
        assert!(request.visible);
        let rect = request.rect.expect("the native view bounds");
        assert_eq!(rect.min_x(), 11.0);
        assert_eq!(rect.min_y(), 47.0);
        assert_eq!(rect.width(), area.x);
        assert_eq!(rect.height(), area.y);
    }
}
