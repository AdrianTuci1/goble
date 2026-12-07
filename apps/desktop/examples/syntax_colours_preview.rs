//! Headless preview of the one syntax-highlighting path: Review file cards and
//! chat fenced blocks.
//!
//! The three comparison scenes are the product's [`FileDiffView`], each with a
//! function declaration on a context, a removed and an added row, so the
//! function name is visibly coloured while the change tint stays behind the
//! line. The chat scene mounts the same `ChatView` the transcript uses, with the
//! production fenced-code card builder, so the language label, mention/copy
//! controls and horizontally scrolling body are the shipped components.
//!
//! Usage: cargo run -p goble-app --example syntax_colours_preview
//! Output: docs/design/previews/syntax-{diff-*,chat-code}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};

use goble_ui::elements::diff::{DiffLine, DiffLineKind, FileDiffView, Hunk};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{ChatMessage, ChatRole, ChatView};

fn line(kind: DiffLineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old_line: old,
        new_line: new,
        text: text.to_string(),
    }
}

/// A comparison that names a function on context, removed and added rows and
/// keeps ordinary statements around them. Each language gets its own syntax so
/// the scene is a real file, not a common snippet with one word swapped.
fn language_hunk(path: &str) -> Hunk {
    let (declaration, context, removed, added, more, middle, footer_removed, footer_added) =
        match path.rsplit('.').next().unwrap_or("") {
            "ts" => (
                "export function buildPanes(state: State): Pane[] {",
                "  const panes = collectPanes(state);",
                "  return legacyLayout(panes);",
                "  return layoutPanes(panes);",
                "  markVisible(panes);",
                "  // keep the panes order",
                "  legacyFooter();",
                "  drawReviewer(panes);",
            ),
            "py" => (
                "def build_panes(state):",
                "    panes = collect_panes(state)",
                "    return legacy_layout(panes)",
                "    return layout_panes(panes)",
                "    mark_visible(panes)",
                "    # keep the panes order",
                "    legacy_footer()",
                "    draw_reviewer(panes)",
            ),
            _ => (
                "pub fn build_panes(state: &State) -> Vec<Pane> {",
                "    let panes = collect_panes(state);",
                "    legacy_layout(&panes);",
                "    layout_panes(&panes);",
                "    mark_visible(&panes);",
                "    // keep the panes order",
                "    legacy_footer();",
                "    draw_reviewer(&panes);",
            ),
        };
    let mut lines = vec![
        line(DiffLineKind::Context, Some(40), Some(40), declaration),
        line(DiffLineKind::Context, Some(41), Some(41), context),
        line(DiffLineKind::Removed, Some(42), None, removed),
        line(DiffLineKind::Added, None, Some(42), added),
        line(DiffLineKind::Added, None, Some(43), more),
        line(DiffLineKind::Context, Some(43), Some(44), middle),
        line(DiffLineKind::Removed, Some(44), None, footer_removed),
        line(DiffLineKind::Added, None, Some(45), footer_added),
        line(DiffLineKind::Context, Some(45), Some(46), "}"),
    ];
    if path.ends_with(".py") {
        // Python has no braces: close the function with the same final context
        // row the other scenes draw, without a misleading `}`.
        *lines.last_mut().expect("the scene has a closing row") = line(
            DiffLineKind::Context,
            Some(45),
            Some(46),
            "    return panes",
        );
    }
    Hunk {
        old_start: 40,
        old_count: 6,
        new_start: 40,
        new_count: 7,
        section: declaration.to_string(),
        lines,
    }
}

fn diff_scene(path: &str) -> Box<dyn Element> {
    FileDiffView::new(vec![language_hunk(path)])
        .with_language(path)
        .with_fill_width(true)
        .with_hunk_headers(true)
        .finish()
}

fn chat_scene() -> Box<dyn Element> {
    // The three fence labels the owner asked to read in the preview: a declared
    // bash fence, a bare "text" fence, and Rust with a live function name. The
    // last block is one long line, drawn unwrapped inside the card's horizontal
    // viewport rather than folded at the pane's edge.
    let markdown = "Fenced blocks in a chat answer, one card each:\n\n\
        ```rust\npub fn build_panes(state: &State) -> Vec<Pane> {\n    layout_panes(&state.panes)\n}\n```\n\n\
        ```bash\ncargo test -p goble-ui -- --nocapture\n```\n\n\
        ```\nplain text stays plain; a bare fence is labelled text.\n```\n\n\
        ```rust\npub fn build_panes(state: &State) -> Vec<Pane> { let panes = collect_panes(state); mark_visible(&panes); layout_panes(&panes) }\n```";
    let message = ChatMessage::from_markdown(ChatRole::Assistant, markdown);
    ChatView::new()
        .without_composer()
        .with_messages(vec![message])
        .finish()
}

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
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
        for (name, path, width, height) in [
            (
                "syntax-diff-rust",
                "crates/goble-ui/src/elements/diff/paint.rs",
                1100.0,
                260.0,
            ),
            (
                "syntax-diff-typescript",
                "apps/desktop/src/ui/reviewer.ts",
                1100.0,
                260.0,
            ),
            (
                "syntax-diff-python",
                "scripts/review_diff.py",
                1100.0,
                260.0,
            ),
        ] {
            let mut root = diff_scene(path);
            let out = dir.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut root, width, height, 2.0, None, &out,
            )?;
            println!("wrote {}", out.display());
        }

        let mut chat = chat_scene();
        let out = dir.join(format!("syntax-chat-code-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut chat, 900.0, 610.0, 2.0, None, &out)?;
        println!("wrote {}", out.display());
    }
    Ok(())
}
