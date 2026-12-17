//! Headless previews of the shared status-mark vocabulary: the running and
//! finished terminal, the stopwatch, the robot and the actively-thinking
//! spinner. There is no failed mark: a non-zero exit is an ordinary run. Each row is a real title with the mark alone —
//! no `· running`/`· finished` status word, and only the stopwatch carries a
//! reading. Dark and light.
//!
//! The active plan step's two-bar circle is the plan card's own progress mark,
//! covered by the plan preview set, not a member of this shared status set.
//!
//! Usage: cargo run -p goble-app --example status_marks_preview --no-default-features [-- --out DIR]
//! Output: /tmp/goble-work/out/status-marks-{dark,light}.png (or DIR when `--out` is given)

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};

use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, EdgeInsets, Element, Fill, Flex, MainAxisSize,
    StatusMark, StatusMarkKind, Text,
};
use goble_ui::theme::{ColorToken, Theme};

fn row(
    app: &AppContext,
    kind: StatusMarkKind,
    title: &str,
    meta: Option<&str>,
) -> Box<dyn Element> {
    let mut line = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(StatusMark::new(kind).with_phase(0.0).finish())
        .with_child(
            Text::new(title.to_string())
                .with_theme_color(ColorToken::Text, app)
                .with_font_size(13.0)
                .with_line_height(1.4)
                .with_max_lines(1)
                .finish(),
        );
    if let Some(meta) = meta {
        line = line.with_child(
            Text::new(meta.to_string())
                .with_theme_color(ColorToken::Muted, app)
                .with_font_size(12.0)
                .with_line_height(1.4)
                .with_max_lines(1)
                .finish(),
        );
    }
    line.finish()
}

fn sheet(app: &AppContext) -> Box<dyn Element> {
    let mut rows = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(6.0);
    for (kind, title, meta) in [
        (
            StatusMarkKind::TerminalRunning,
            "Run cargo test -p goble-ui",
            None,
        ),
        (
            StatusMarkKind::TerminalFinished,
            "Run cargo build --release",
            None,
        ),
        (StatusMarkKind::Timer, "Deploy window", Some("1m20s")),
        (StatusMarkKind::SubAgent, "audit the migration", None),
        (StatusMarkKind::Thinking, "Planning the next step", None),
    ] {
        rows = rows.with_child(row(app, kind, title, meta));
    }
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(10.0)
            .with_child(
                Text::new("Shared status marks")
                    .with_theme_color(ColorToken::Text, app)
                    .with_font_size(14.0)
                    .with_line_height(1.4)
                    .finish(),
            )
            .with_child(rows.finish())
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_border(goble_ui::elements::Border::from(
        app.theme.color(ColorToken::Border),
    ))
    .with_corner_radius(10.0)
    .with_padding(EdgeInsets::uniform(14.0))
    .finish()
}

fn main() -> anyhow::Result<()> {
    let mut dir = PathBuf::from("/tmp/goble-work/out");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            if let Some(value) = args.next() {
                dir = PathBuf::from(value);
            }
        }
    }
    std::fs::create_dir_all(&dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut element = sheet(&app);
        let path = dir.join(format!("status-marks-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut element, 440.0, 380.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
