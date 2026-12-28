//! One-line path runs for the side panel.
//!
//! A path is never allowed to wrap onto a second row: a long one loses
//! characters from one end and gets an ellipsis there. Sidebar-style paths
//! ([`ClipSide::Right`]) keep their leading components; the File topbar's
//! breadcrumb fallback ([`ClipSide::Left`]) keeps the tail and therefore the
//! file name. Both forms are right-aligned, so the end of the path always
//! lands on the element's trailing edge instead of running over the controls
//! beside it.

use goble_ui::color::ColorU;
use goble_ui::elements::{
    AppContext, Element, LayoutContext, PaintContext, Point, SizeConstraint, Text,
};
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::{measure_text_family, FontWeight};
use goble_ui::theme::{ColorToken, FontFamily};

/// Which end a path loses characters from when it does not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipSide {
    /// Keep the beginning (`/Users/...`), drop the end: the sidebar-style path.
    Right,
    /// Keep the tail (`.../src/main.rs`), drop the beginning: the breadcrumb
    /// fallback, where the file name has to stay visible.
    Left,
}

/// A one-line path that fills the width it is given. It is a plain text run
/// once measured: the caller's flex/expanded allocation decides the width.
pub(crate) struct PathText {
    text: String,
    font_size: f32,
    line_height: f32,
    weight: FontWeight,
    family: FontFamily,
    clip: ClipSide,
    label: Text,
    label_size: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PathText {
    pub(crate) fn new(
        text: impl Into<String>,
        font_size: f32,
        line_height: f32,
        color: impl Into<ColorU>,
        clip: ClipSide,
    ) -> Self {
        let text = text.into();
        let color = color.into();
        let label = Text::new(text.clone())
            .with_font_size(font_size)
            .with_line_height(line_height)
            .with_color(color)
            .with_max_lines(1);
        Self {
            text,
            font_size,
            line_height,
            weight: FontWeight::Regular,
            family: FontFamily::System,
            clip,
            label,
            label_size: Vector2F::zero(),
            size: None,
            origin: None,
        }
    }

    fn measure(&self, text: &str) -> Vector2F {
        measure_text_family(
            text,
            self.font_size,
            self.line_height,
            f32::INFINITY,
            self.weight,
            self.family,
            false,
        )
    }

    fn shown(&self, width: f32) -> String {
        if width <= 0.0 {
            return String::new();
        }
        if self.measure(&self.text).x <= width + 0.01 {
            return self.text.clone();
        }
        match self.clip {
            ClipSide::Right => self.truncated_right(width),
            ClipSide::Left => self.truncated_left(width),
        }
    }

    fn truncated_right(&self, width: f32) -> String {
        let ellipsis = "…";
        let ellipsis_width = self.measure(ellipsis).x;
        if width <= ellipsis_width {
            return ellipsis.to_string();
        }
        let mut kept = String::new();
        for ch in self.text.chars() {
            let mut candidate = kept.clone();
            candidate.push(ch);
            if self.measure(&candidate).x + ellipsis_width > width {
                break;
            }
            kept = candidate;
        }
        kept.push('…');
        kept
    }

    fn truncated_left(&self, width: f32) -> String {
        let ellipsis = "…";
        let ellipsis_width = self.measure(ellipsis).x;
        if width <= ellipsis_width {
            return ellipsis.to_string();
        }
        // Walk backwards, keeping the longest tail that fits after the
        // ellipsis. The tail is the file name and the folders nearest to it.
        let chars: Vec<char> = self.text.chars().collect();
        let mut tail = String::new();
        for ch in chars.iter().rev() {
            let mut candidate = String::new();
            candidate.push(*ch);
            candidate.push_str(&tail);
            if self.measure(&candidate).x + ellipsis_width > width {
                break;
            }
            tail = candidate;
        }
        // Prefer a component boundary, so the remaining run reads as a path
        // (`…/src/main.rs`) rather than a word cut in the middle.
        if let Some(offset) = tail.find(goble_ui::path_util::is_separator) {
            if offset + 1 < tail.chars().count() {
                tail = tail[offset..].to_string();
            }
        }
        format!("{ellipsis}{tail}")
    }
}

impl Element for PathText {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let natural = self.measure(&self.text);
        let width = if constraint.max.x.is_finite() {
            constraint.max.x.max(0.0)
        } else {
            natural.x
        };
        let shown = self.shown(width);
        self.label = std::mem::take(&mut self.label).with_text(shown);
        self.label_size = self.label.layout(
            SizeConstraint::new(Vector2F::zero(), vec2f(width, constraint.max.y.max(0.0))),
            ctx,
            app,
        );
        let size = vec2f(width, self.label_size.y);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let x = match self.clip {
            ClipSide::Right => origin.x,
            ClipSide::Left => origin.x + (size.x - self.label_size.x).max(0.0),
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.clip_rect(rectf(origin.x, origin.y, size.x, size.y));
        }
        self.label.paint(vec2f(x, origin.y), ctx, app);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.pop_clip();
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// Build a sidebar-style path that keeps its leading components and clips the
/// right end with an ellipsis.
pub(crate) fn right_clipped(
    text: impl Into<String>,
    font_size: f32,
    line_height: f32,
    token: ColorToken,
    app: &AppContext,
) -> Box<dyn Element> {
    Box::new(PathText::new(
        text,
        font_size,
        line_height,
        app.theme.color(token),
        ClipSide::Right,
    ))
}

/// Build a breadcrumb fallback that keeps the tail (the file name) and gets a
/// leading ellipsis.
pub(crate) fn left_clipped(
    text: impl Into<String>,
    font_size: f32,
    line_height: f32,
    token: ColorToken,
    app: &AppContext,
) -> Box<dyn Element> {
    Box::new(PathText::new(
        text,
        font_size,
        line_height,
        app.theme.color(token),
        ClipSide::Left,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::render::{RenderCommand, Renderer};

    fn draw(
        mut element: Box<dyn Element>,
        app: &AppContext,
        width: f32,
    ) -> (Vector2F, Vec<RenderCommand>) {
        let size = element.layout(
            SizeConstraint::loose(vec2f(width, 40.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        element.paint(Vector2F::zero(), &mut ctx, app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        (size, commands)
    }

    fn drawn_text(commands: &[RenderCommand]) -> String {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .expect("the path draws one run")
    }

    /// 1680: a sidebar path that does not fit loses its END, so the drawn run
    /// stays one line and ends in an ellipsis instead of wrapping under the
    /// row.
    #[test]
    fn a_long_sidebar_path_clips_on_the_right() {
        let app = AppContext::default();
        let path = "/Users/adrian/Projects/goble/apps/desktop/src/ui/global_search.rs";
        let (size, commands) = draw(
            right_clipped(path, 11.0, 1.4, ColorToken::Muted, &app),
            &app,
            180.0,
        );
        assert_eq!(size.x, 180.0, "the path takes the width it is given");
        assert!(
            (size.y - 11.0 * 1.4).abs() < 0.01,
            "the path is exactly one line: {size:?}"
        );
        let label = drawn_text(&commands);
        assert!(label.starts_with("/Users/adrian"), "{label:?}");
        assert!(
            label.ends_with('…'),
            "the right end is ellipsized: {label:?}"
        );
        assert_ne!(label, path);
        assert!(
            commands
                .iter()
                .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
                .count()
                == 1,
            "one run, never a wrapped second row: {commands:?}"
        );
    }

    /// 1680: a breadcrumb path that does not fit loses its START and keeps the
    /// file name at the trailing edge, with a leading ellipsis.
    #[test]
    fn a_long_breadcrumb_path_clips_from_the_left() {
        let app = AppContext::default();
        let path = "/Users/adrian/Projects/goble/apps/desktop/src/ui/file_breadcrumbs.rs";
        let (size, commands) = draw(
            left_clipped(path, 12.5, 1.2, ColorToken::Text, &app),
            &app,
            190.0,
        );
        assert_eq!(size.x, 190.0);
        let label = drawn_text(&commands);
        assert!(label.starts_with('…'), "the start is ellipsized: {label:?}");
        assert!(
            label.ends_with("file_breadcrumbs.rs"),
            "the file name stays visible: {label:?}"
        );
        assert_ne!(label, path);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, .. } => Some(*origin),
                _ => None,
            })
            .expect("the path origin");
        let width = measure_text_family(
            &label,
            12.5,
            1.2,
            f32::INFINITY,
            FontWeight::Regular,
            FontFamily::System,
            false,
        )
        .x;
        assert!(
            origin.x + width <= 190.0 + 0.01,
            "the run ends at the right edge: origin {origin:?}, width {width}"
        );
    }

    /// A path that fits is drawn unchanged; only the overflow path is cut.
    #[test]
    fn a_short_path_is_drawn_whole() {
        let app = AppContext::default();
        let path = "/tmp/work/report.md";
        let (_, commands) = draw(
            right_clipped(path, 11.0, 1.4, ColorToken::Muted, &app),
            &app,
            400.0,
        );
        assert_eq!(drawn_text(&commands), path);
    }

    #[test]
    fn a_long_windows_path_clips_on_a_backslash_boundary() {
        let app = AppContext::default();
        let path = r"C:\Users\adrian\Projects\goble\apps\desktop\src\ui\file_breadcrumbs.rs";
        let (_, commands) = draw(
            left_clipped(path, 12.5, 1.2, ColorToken::Text, &app),
            &app,
            190.0,
        );
        let label = drawn_text(&commands);
        assert!(label.starts_with('…'), "{label:?}");
        assert!(label.ends_with("file_breadcrumbs.rs"), "{label:?}");
        assert!(label.contains('\\'), "keeps the Windows boundary: {label:?}");
    }
}
