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
/// The URL field's minimum height inside that bar: the standard 32 pt control.
pub(crate) const BROWSER_URL_MIN_HEIGHT: f32 = 32.0;
/// The Browser topbar's five controls, in order. The URL field is the middle
/// one; the four icon-only controls share the side-panel topbar's 26 pt box.
#[allow(dead_code)] // quoted by the topbar acceptance test.
pub(crate) const BROWSER_TOPBAR_CONTROLS: [&str; 5] =
    ["Back", "Forward", "Reload", "URL", "Open external"];
/// The side-panel topbar's icon-control box and glyph, matching the Terminal
/// and Files tab controls.
const BROWSER_CONTROL_SIZE: f32 = 26.0;
const BROWSER_CONTROL_ICON: f32 = 14.0;
const BROWSER_CONTROL_RADIUS: f32 = 6.0;
const BROWSER_CONTROL_SPACING: f32 = 2.0;
const BROWSER_BAR_SPACING: f32 = 6.0;

/// Commit an address typed into the Browser URL field. A bare host becomes
/// `https://host`; localhost (and the loopback literals) keep `http://` because
/// that is what a local dev server serves; an explicit scheme is left alone so
/// `file:`/`about:` reach the WebView unchanged; paths, ports, queries and
/// fragments are preserved. `None` for an empty field.
pub(crate) fn normalize_browser_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    // `localhost:3000` is a host and port, not a `localhost:` scheme; any
    // other explicit scheme (about:, file:, data:) is a real URL already.
    if explicit_scheme(&lower) {
        return Some(trimmed.to_string());
    }
    let authority = lower.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .strip_prefix('[')
        .map(|rest| rest.split(']').next().unwrap_or(rest))
        .unwrap_or_else(|| authority.split(':').next().unwrap_or(authority));
    let local =
        host == "localhost" || host == "127.0.0.1" || host == "::1" || host.ends_with(".localhost");
    let scheme = if local { "http" } else { "https" };
    Some(format!("{scheme}://{trimmed}"))
}

/// Whether `url` starts with an explicit URI scheme. A host:port such as
/// `localhost:3000` or `example.com:8080` is not a scheme (the part after the
/// colon starts with a digit), so it still receives the bare-host prefix.
fn explicit_scheme(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    if !chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
        return false;
    }
    !rest.chars().next().is_some_and(|ch| ch.is_ascii_digit())
}

/// Enter in the URL field: normalize the draft, make it the live URL (which is
/// what loads the native page on the next paint), and leave the field at rest.
fn commit_browser_url(
    live: &Rc<RefCell<String>>,
    draft: &Rc<RefCell<String>>,
    focused: &Rc<RefCell<bool>>,
    select_all: &Rc<RefCell<bool>>,
    caret: &Rc<RefCell<usize>>,
    scroll: &Rc<RefCell<f32>>,
) {
    let Some(next) = normalize_browser_url(&draft.borrow()) else {
        *focused.borrow_mut() = false;
        return;
    };
    *caret.borrow_mut() = next.chars().count();
    *scroll.borrow_mut() = 0.0;
    *select_all.borrow_mut() = false;
    *draft.borrow_mut() = next.clone();
    *live.borrow_mut() = next;
    *focused.borrow_mut() = false;
}

/// The honest copy behind the Browser's chrome when no native page covers it.
///
/// `compiled` says whether this binary included the optional `webview`
/// feature; `reason` is the platform loop's runtime failure (missing WebView2
/// Runtime, no X11 display, ...). These are different failures and the user
/// must be able to tell them apart.
pub(crate) fn browser_fallback_copy(compiled: bool, reason: Option<&str>) -> (String, String) {
    if !compiled {
        (
            "Native web view unavailable in this build".to_string(),
            "The URL and browser state are preserved per conversation.".to_string(),
        )
    } else if let Some(reason) = reason {
        (
            "Native web view unavailable".to_string(),
            reason.to_string(),
        )
    } else {
        (
            "Native web view loading…".to_string(),
            "The URL and browser state are preserved per conversation.".to_string(),
        )
    }
}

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
    let caret = state.browser_url_caret.clone();
    let scroll = state.browser_url_scroll.clone();
    let select_all = state.browser_url_select_all.clone();
    // Keep the draft in step with the live URL whenever the field is not being
    // edited (a new tab, back/forward, a restored conversation). The caret
    // follows that resting value so the next focus lands at its end.
    if !*focused.borrow() {
        let resting = shown_url.clone();
        if *draft.borrow() != resting {
            *draft.borrow_mut() = resting.clone();
        }
        *caret.borrow_mut() = resting.chars().count();
        *scroll.borrow_mut() = 0.0;
        *select_all.borrow_mut() = false;
    }
    let draft_for_change = draft.clone();
    let select_for_change = select_all.clone();
    let focus_for_change = focused.clone();
    let select_for_focus = select_all.clone();
    let draft_for_submit = draft.clone();
    let live_for_submit = url.clone();
    let focus_for_submit = focused.clone();
    let select_for_submit = select_all.clone();
    let caret_for_submit = caret.clone();
    let scroll_for_submit = scroll.clone();
    let caret_for_change = caret.clone();
    let scroll_for_change = scroll.clone();
    let select_for_caret = select_all.clone();
    // Enter commits the draft: the live URL changes, which makes the native
    // view load it; typing itself never navigates.
    let field = TextInput::new()
        .with_value(draft.borrow().clone())
        .with_placeholder("https://")
        .with_plain(true)
        .with_full_width(true)
        .with_line_scroll(true)
        .with_caret(*caret.borrow())
        .with_scroll(*scroll.borrow())
        .with_select_all(*select_all.borrow())
        .with_font_size(13.0)
        .with_focused(*focused.borrow())
        .with_on_change(move |value| {
            *draft_for_change.borrow_mut() = value;
            *select_for_change.borrow_mut() = false;
        })
        .with_on_caret_change(move |next_caret, next_scroll, selected| {
            *caret_for_change.borrow_mut() = next_caret;
            *scroll_for_change.borrow_mut() = next_scroll;
            *select_for_caret.borrow_mut() = selected;
        })
        .with_on_focus_change(move |gained| {
            *focus_for_change.borrow_mut() = gained;
            // A URL bar selects its whole value when it takes focus, so the
            // first typed character replaces the old address.
            *select_for_focus.borrow_mut() = gained;
        })
        .with_on_submit(move || {
            commit_browser_url(
                &live_for_submit,
                &draft_for_submit,
                &focus_for_submit,
                &select_for_submit,
                &caret_for_submit,
                &scroll_for_submit,
            );
        })
        .finish();
    let (can_go_back, can_go_forward) = {
        // The element tree and the native WebView share one page record; the
        // winit loop writes Wry's history availability into it after a frame.
        let meta = app.window_control.browser_meta_handle();
        let meta = meta.borrow();
        (meta.can_go_back, meta.can_go_forward)
    };
    let control_back = app.window_control.clone();
    let control_forward = app.window_control.clone();
    let control_reload = app.window_control.clone();
    let external_url = url.clone();
    let left = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(BROWSER_CONTROL_SPACING)
        .with_child(TooltipButton::new(
            app,
            "arrow-left",
            "Back",
            !can_go_back,
            move || control_back.browser_back(),
        ))
        .with_child(TooltipButton::new(
            app,
            "arrow-right",
            "Forward",
            !can_go_forward,
            move || control_forward.browser_forward(),
        ))
        .with_child(TooltipButton::new(
            app,
            "refresh",
            "Reload",
            false,
            move || control_reload.browser_reload(),
        ))
        .finish();
    let focused_now = *focused.borrow();
    // The standard field casing: 32 pt, 8 pt radius, 1 px hairline that turns
    // to the focus token while the field owns the keyboard. The address itself
    // is a bare, scrolling one-line TextInput inside it.
    let url_field = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(Expanded::new(field).finish())
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_border(Border::all(1.0).with_border_color(if focused_now {
        app.theme.color(ColorToken::Focus)
    } else {
        app.theme.color(ColorToken::Border)
    }))
    .with_corner_radius(app.theme.radius_px())
    .with_padding(EdgeInsets::new(10.0, 0.0, 10.0, 0.0))
    .finish();
    let url_field = goble_ui::elements::ConstrainedBox::new(url_field)
        .with_height(BROWSER_URL_MIN_HEIGHT)
        .finish();
    let external = TooltipButton::new(app, "link", "Open external", false, move || {
        let current = external_url.borrow().clone();
        if current.trim().is_empty() {
            return;
        }
        if let Err(error) = crate::state::open_external_url(&current) {
            log::warn!("Browser external open refused {current}: {error}");
        }
    });
    let bar = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(BROWSER_BAR_SPACING)
        .with_child(left)
        .with_child(Expanded::new(url_field).finish())
        .with_child(external)
        .finish();
    let bar = Container::new(bar)
        .with_padding(EdgeInsets::new(10.0, 2.0, 10.0, 2.0))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .finish();
    let bar = goble_ui::elements::ConstrainedBox::new(bar)
        .with_height(BROWSER_BAR_HEIGHT)
        .finish();
    let (native_available, unavailable_reason) = {
        let meta = app.window_control.browser_meta_handle();
        let meta = meta.borrow();
        (meta.native_available, meta.unavailable_reason.clone())
    };
    let (fallback_headline, fallback_detail) = browser_fallback_copy(
        goble_ui::platform::native_webview_compiled(),
        if native_available {
            None
        } else {
            unavailable_reason.as_deref()
        },
    );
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
                Text::new(fallback_headline)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Text::new(fallback_detail)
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
        disabled: bool,
        on_click: impl FnMut() + 'static,
    ) -> Box<dyn Element> {
        // Enabled controls use primary ink; an unavailable Back/Forward dims
        // to the muted token and takes no press, exactly like the app's other
        // icon-only topbar controls.
        let color = if disabled {
            ColorToken::Muted
        } else {
            ColorToken::Text
        };
        let icon = Icon::new(icon)
            .with_size(BROWSER_CONTROL_ICON)
            .with_theme_color(color, app)
            .finish();
        let button = goble_ui::elements::TopbarButton::new(icon)
            .with_size(BROWSER_CONTROL_SIZE)
            .with_corner_radius(BROWSER_CONTROL_RADIUS)
            .with_disabled(disabled)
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
    use std::sync::Arc;

    use goble_core::store::Store;
    use goble_desktop_service::{DesktopState, ThreadStore};
    use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::geometry::{vec2f, Vector2F};
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;

    use crate::root_view::RootView;
    use crate::state::SideTabKind;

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
    fn the_browser_chrome_is_thin_with_a_standard_url_field() {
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

    #[test]
    fn a_bare_host_becomes_https_and_paths_survive() {
        assert_eq!(
            normalize_browser_url("example.com").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            normalize_browser_url("  example.com/docs?q=1#top  ").as_deref(),
            Some("https://example.com/docs?q=1#top")
        );
        assert_eq!(
            normalize_browser_url("www.example.com:8443/a").as_deref(),
            Some("https://www.example.com:8443/a")
        );
    }

    #[test]
    fn localhost_keeps_http_and_an_explicit_scheme_is_untouched() {
        assert_eq!(
            normalize_browser_url("localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            normalize_browser_url("localhost:3000/preview").as_deref(),
            Some("http://localhost:3000/preview")
        );
        assert_eq!(
            normalize_browser_url("127.0.0.1:8080/x").as_deref(),
            Some("http://127.0.0.1:8080/x")
        );
        assert_eq!(
            normalize_browser_url("http://localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            normalize_browser_url("HTTPS://Example.COM/a").as_deref(),
            Some("HTTPS://Example.COM/a")
        );
        assert_eq!(
            normalize_browser_url("about:blank").as_deref(),
            Some("about:blank")
        );
        assert_eq!(normalize_browser_url("   "), None);
    }

    #[test]
    fn enter_commits_the_normalized_url_and_rests_the_field() {
        let live = Rc::new(RefCell::new(String::new()));
        let draft = Rc::new(RefCell::new("example.com/a".to_string()));
        let focused = Rc::new(RefCell::new(true));
        let select_all = Rc::new(RefCell::new(true));
        let caret = Rc::new(RefCell::new(4));
        let scroll = Rc::new(RefCell::new(12.0));
        commit_browser_url(&live, &draft, &focused, &select_all, &caret, &scroll);
        assert_eq!(*live.borrow(), "https://example.com/a");
        assert_eq!(*draft.borrow(), "https://example.com/a");
        assert!(!*focused.borrow());
        assert!(!*select_all.borrow());
        assert_eq!(*caret.borrow(), "https://example.com/a".chars().count());
        assert_eq!(*scroll.borrow(), 0.0);
    }

    #[test]
    fn wry_history_availability_reaches_the_shared_page_record() {
        let control = WindowControl::default();
        let meta = control.browser_meta_handle();
        assert!(!meta.borrow().can_go_back);
        assert!(!meta.borrow().can_go_forward);
        control.note_browser_history(true, false);
        assert!(meta.borrow().can_go_back);
        assert!(!meta.borrow().can_go_forward);
        control.note_browser_history(false, true);
        assert!(!meta.borrow().can_go_back);
        assert!(meta.borrow().can_go_forward);
    }

    /// The Browser tab's own topbar has exactly the five controls in order:
    /// Back, Forward, Reload, the editable URL, and Open external. The four
    /// icons are 26 pt side-panel topbar controls; unavailable history dims.
    #[test]
    fn the_browser_topbar_is_exactly_five_controls_in_order() {
        assert_eq!(BROWSER_TOPBAR_CONTROLS.len(), 5);
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.5;
            s.side_tabs = vec![SideTabKind::Browser];
            s.active_side_tab = 0;
            *s.browser_url.borrow_mut() = "https://www.google.com/".to_string();
            *s.browser_url_draft.borrow_mut() = "https://www.google.com/".to_string();
            *s.browser_url_focused.borrow_mut() = false;
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1400.0, 900.0), &app);

        let url_origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "https://www.google.com/" =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the URL field draws the current URL: {commands:?}"));

        // The browser bar's own band: the URL run is vertically centred in the
        // 36 pt bar, so a tight band around it holds only that bar's icons.
        let mut icons: Vec<(f32, String, goble_ui::color::ColorU)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name,
                    origin,
                    color,
                    ..
                } if (origin.y - url_origin.y).abs() <= 14.0
                    && origin.x >= url_origin.x - 150.0 =>
                {
                    Some((origin.x, name.clone(), *color))
                }
                _ => None,
            })
            .collect();
        icons.sort_by(|left, right| left.0.total_cmp(&right.0));
        let names: Vec<&str> = icons.iter().map(|(_, name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            vec!["arrow-left", "arrow-right", "refresh", "link"],
            "the topbar's four icon-only controls, in order"
        );
        // Exactly five controls: the four icons plus the URL field, and nothing
        // else in the bar (no stop/download/translate/screenshot or extra menu).
        assert_eq!(
            BROWSER_TOPBAR_CONTROLS,
            ["Back", "Forward", "Reload", "URL", "Open external"]
        );
        assert!(
            icons
                .windows(2)
                .all(|pair| pair[1].0 - pair[0].0 >= BROWSER_CONTROL_SIZE),
            "each icon is a 26 pt control"
        );
        let url_x = url_origin.x;
        assert!(
            icons[2].0 < url_x && url_x < icons[3].0,
            "the URL sits between Reload and Open external"
        );

        // Both history directions are unavailable in this frame: Back and
        // Forward dim to muted ink (Reload stays primary ink).
        let muted = app.theme.color(ColorToken::Muted);
        let text = app.theme.color(ColorToken::Text);
        assert_eq!(icons[0].2, muted, "unavailable Back is dimmed");
        assert_eq!(icons[1].2, muted, "unavailable Forward is dimmed");
        assert_eq!(icons[2].2, text, "Reload stays available");
        assert_eq!(icons[3].2, text, "Open external stays available");

        // A real Wry history update lights the Back control up.
        app.window_control.note_browser_history(true, false);
        let commands = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        let url_origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "https://www.google.com/" =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the URL field is drawn");
        let back = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name,
                    origin,
                    color,
                    ..
                } if name == "arrow-left" && (origin.y - url_origin.y).abs() <= 14.0 => {
                    Some(*color)
                }
                _ => None,
            })
            .expect("Back is drawn");
        assert_eq!(back, text, "available Back uses primary ink");
    }

    /// The URL field is a real editable field: a press focuses it and selects
    /// the whole current URL, typing replaces that selection, and Enter
    /// normalizes the draft and makes it the live URL (which loads the page).
    #[test]
    fn the_url_field_focuses_selects_types_and_commits_on_enter() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.5;
            s.side_tabs = vec![SideTabKind::Browser];
            s.active_side_tab = 0;
            *s.browser_url.borrow_mut() = "https://www.google.com/".to_string();
            *s.browser_url_draft.borrow_mut() = "https://www.google.com/".to_string();
            *s.browser_url_focused.borrow_mut() = false;
            *s.browser_url_select_all.borrow_mut() = false;
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        let url_origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "https://www.google.com/" =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the URL is drawn");
        let mut ctx = goble_ui::elements::EventContext::default();
        let press = goble_ui::event::DispatchedEvent::MouseDown {
            position: vec2f(url_origin.x + 2.0, url_origin.y + 6.0),
            button: goble_ui::event::BUTTON_PRIMARY,
        };
        assert!(root.dispatch_event(&press, &mut ctx, &app));
        assert!(*state.borrow().browser_url_focused.borrow());
        assert!(
            *state.borrow().browser_url_select_all.borrow(),
            "focusing the URL selects the whole address"
        );

        // The next frame paints that selection, then typing replaces it.
        let commands = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        let selection = app.theme.color(ColorToken::Selection);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == selection
            )),
            "the focused URL paints its selected run"
        );
        for key in "localhost:3000".chars() {
            let typed = goble_ui::event::DispatchedEvent::KeyDown {
                key: key.to_string(),
                modifiers: Default::default(),
            };
            root.dispatch_event(&typed, &mut ctx, &app);
        }
        assert_eq!(
            state.borrow().browser_url_draft.borrow().as_str(),
            "localhost:3000"
        );
        assert!(!*state.borrow().browser_url_select_all.borrow());

        let enter = goble_ui::event::DispatchedEvent::KeyDown {
            key: "Enter".to_string(),
            modifiers: Default::default(),
        };
        root.dispatch_event(&enter, &mut ctx, &app);
        assert_eq!(
            state.borrow().browser_url.borrow().as_str(),
            "http://localhost:3000",
            "Enter normalizes localhost for the native view to load"
        );
        assert_eq!(
            state.borrow().browser_url_draft.borrow().as_str(),
            "http://localhost:3000"
        );
        assert!(!*state.borrow().browser_url_focused.borrow());
    }

    #[test]
    fn fallback_copy_separates_build_gate_from_missing_runtime() {
        assert_eq!(
            goble_ui::platform::native_webview_compiled(),
            cfg!(feature = "webview")
        );
        let (headline, detail) = browser_fallback_copy(false, None);
        assert_eq!(headline, "Native web view unavailable in this build");
        assert_eq!(
            detail,
            "The URL and browser state are preserved per conversation."
        );

        let (headline, detail) =
            browser_fallback_copy(true, Some("WebView2 Runtime is not installed"));
        assert_eq!(headline, "Native web view unavailable");
        assert_eq!(detail, "WebView2 Runtime is not installed");

        let (headline, _) = browser_fallback_copy(true, None);
        assert!(headline.contains("loading"));
    }

    #[cfg(feature = "webview")]
    #[test]
    fn a_missing_runtime_reason_is_drawn_in_the_browser_surface() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        app.window_control
            .note_browser_unavailable("WebView2 Runtime is not installed");
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.5;
            s.side_tabs = vec![SideTabKind::Browser];
            s.active_side_tab = 0;
            *s.browser_url.borrow_mut() = "https://www.google.com/".to_string();
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.contains(&"Native web view unavailable"),
            "the runtime-failure headline is drawn: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|text| text.contains("WebView2 Runtime is not installed")),
            "the concrete runtime reason is drawn: {texts:?}"
        );
    }

    #[cfg(not(feature = "webview"))]
    #[test]
    fn a_default_build_draws_the_build_gated_unavailable_surface() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Browser];
            s.active_side_tab = 0;
            *s.browser_url.borrow_mut() = "https://www.google.com/".to_string();
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let commands = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.contains(&"Native web view unavailable in this build"),
            "a build without the feature explains the build gate: {texts:?}"
        );
        // RootView installs the app's guarded external opener for page popups.
        assert!(app.window_control.open_external("javascript:alert(1)"));
    }

    #[test]
    fn the_configured_download_folder_reaches_the_window_control() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let downloads = tempfile::tempdir().expect("temp downloads dir");
        let configured = downloads.path().join("browser-downloads");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Browser];
            s.active_side_tab = 0;
            s.settings
                .set_browser_download_dir(configured.to_string_lossy().to_string());
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let _ = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        assert_eq!(
            app.window_control.browser_download_dir(),
            configured.to_string_lossy()
        );
    }

    #[test]
    fn a_committed_page_url_updates_the_live_url_and_address_bar() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Browser];
            s.active_side_tab = 0;
            *s.browser_url.borrow_mut() = "https://www.google.com/".to_string();
            *s.browser_url_draft.borrow_mut() = "https://www.google.com/".to_string();
            *s.browser_url_focused.borrow_mut() = false;
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let _ = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        // Simulate the native WebView committing a redirect/link click.
        app.window_control
            .note_browser_committed("https://example.com/landing");
        let commands = render_element(&mut root, vec2f(1400.0, 900.0), &app);
        assert_eq!(
            state.borrow().browser_url.borrow().as_str(),
            "https://example.com/landing"
        );
        assert_eq!(
            state.borrow().browser_url_draft.borrow().as_str(),
            "https://example.com/landing"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "https://example.com/landing"
            )),
            "the address bar paints the committed URL"
        );
    }
}
