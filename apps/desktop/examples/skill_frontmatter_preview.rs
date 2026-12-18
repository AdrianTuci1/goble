//! Headless dark+light previews of a `SKILL.md` opened in the formatted file
//! viewer: parsed YAML front matter rendered as `name`/`description`
//! definition rows above the Markdown body.
//!
//! Usage: cargo run -p goble-app --example skill_frontmatter_preview
//! Output: docs/design/previews/skill-frontmatter-{mcp-app-development,
//!         quoted-folded,missing-frontmatter}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::{vec2f, Vector2F};

const MCP_APP_SKILL: &str =
    include_str!("../../../crates/goble-core/assets/bundled/skills/mcp-app-development/SKILL.md");

const QUOTED_FOLDED_SKILL: &str = "---
name: 'design-review'
description: >-
  Review a pull request's design and accessibility details: spacing, contrast,
  focus states, responsive layout and copy. Use when the user asks for a UI
  review or a visual polish pass before shipping.
metadata:
  icon: eye
  summary: Not shown in the document metadata block.
disable-slash-command: true
---

# Design Review

A short procedure for reviewing interface work before it ships.

## Checklist

- **Spacing and alignment** follow the 4 pt scale.
- **Contrast** meets the theme's text and muted ink ratios.
- **Focus** states are visible for every keyboard control.
- **Responsive layout** keeps primary actions reachable at narrow widths.

```rust
fn review_layout(width: f32) -> bool {
    width >= 320.0
}
```

| Area | Check |
| --- | --- |
| Layout | Spacing, alignment, overflow |
| Colour | Contrast in dark and light |
";

const MISSING_FRONT_MATTER_SKILL: &str = "# Notes to Self

A plain skill with **no YAML front matter** at all. The viewer should render
only the Markdown body — no `name`/`description` metadata block and no raw
delimiters.

## When to use

- Keeping a short checklist beside the workspace.
- Capturing a procedure without a catalog entry yet.

1. Read the task.
2. Write the steps.
3. Verify the result.
";

fn window() -> Vector2F {
    vec2f(1600.0, 1000.0)
}

fn workspace() -> anyhow::Result<PathBuf> {
    let root = std::env::temp_dir().join("goble-work/skill-frontmatter-preview");
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    for (dir, body) in [
        ("mcp-app-development", MCP_APP_SKILL),
        ("quoted-folded", QUOTED_FOLDED_SKILL),
        ("missing-frontmatter", MISSING_FRONT_MATTER_SKILL),
    ] {
        let dir = root.join("skills").join(dir);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("SKILL.md"), body)?;
    }
    std::fs::write(root.join("README.md"), "# Preview workspace\n")?;
    Ok(root)
}

/// Open one skill's `SKILL.md` in the side panel's file tab, formatted.
fn state_for(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    root: &Path,
    path: PathBuf,
) -> (Box<dyn Element>, Rc<RefCell<UiState>>) {
    let view = RootView::new(app, desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        s.side_split_ratio = 0.55;
        s.set_active_pane_path(root.to_string_lossy().to_string());
        s.open_file_side(path.to_string_lossy().to_string());
        // The viewer takes the full side panel width for the metadata rows and
        // wrapped description column.
        s.side_file_tree_open = false;
        s.side_panel_maximized = false;
        s.right_sidebar_open = true;
        s.ensure_pane_controls();
    }
    (Box::new(view), state)
}

fn render(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    element: &mut Box<dyn Element>,
    out: &Path,
) -> anyhow::Result<()> {
    // Settle the previous frame's window size and the snapshot's file read.
    let _ = raster::render_commands(element, window(), app);
    raster::render_element_to_png(assets, app, element, window().x, window().y, 2.0, None, out)?;
    println!("wrote {}", out.display());
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let root = workspace()?;
    let store_dir = tempfile::tempdir()?;
    let desktop = DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store_dir.path())?,
    );

    let scenarios = [
        (
            "mcp-app-development",
            root.join("skills/mcp-app-development/SKILL.md"),
        ),
        ("quoted-folded", root.join("skills/quoted-folded/SKILL.md")),
        (
            "missing-frontmatter",
            root.join("skills/missing-frontmatter/SKILL.md"),
        ),
    ];

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (name, path) in &scenarios {
            let (mut element, state) = state_for(&app, &desktop, &root, path.clone());
            assert!(
                state.borrow().side_file_formatted,
                "{name} opens in the formatted document view"
            );
            let out = out_dir.join(format!("skill-frontmatter-{name}-{label}.png"));
            render(&assets, &app, &mut element, &out)?;
            let _ = (ColorToken::Text, state);
        }
    }
    Ok(())
}
