//! Headless previews for the rounded CSV/table card.
//!
//! Renders the real element tree in both themes:
//!
//! * `chat-table-fit-{dark,light}.png` — a short CSV table in the chat.
//! * `chat-table-wide-{dark,light}.png` — a wide, scrolling table in the
//!   chat.
//! * `markdown-table-preview-{dark,light}.png` — the side panel's formatted
//!   Markdown artifact view with a GFM table.
//!
//! Usage: `cargo run -p goble-app --example table_rounding_preview`
//! Output: `docs/design/previews/chat-table-*-{dark,light}.png` and
//!         `docs/design/previews/markdown-table-preview-{dark,light}.png`.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::chat_content::{ChatFragment, ChatMessage, ChatRole};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{vec2f, ChatView, Vector2F};

fn window() -> Vector2F {
    vec2f(1600.0, 1000.0)
}

fn table_message(header: &[&str], rows: &[&[&str]]) -> Vec<ChatMessage> {
    vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::table(
            header.iter().map(|cell| cell.to_string()).collect(),
            rows.iter()
                .map(|row| row.iter().map(|cell| cell.to_string()).collect())
                .collect(),
        )],
    )]
}

fn chat_view(messages: Vec<ChatMessage>) -> Box<dyn Element> {
    ChatView::new()
        .without_composer()
        .with_messages(messages)
        .with_tool_fold(Rc::new(RefCell::new(HashMap::new())))
        .with_tool_hover(Rc::new(RefCell::new(None)))
        .with_on_review_changes(|| {})
        .finish()
}

/// A side-panel file tab opened on a real Markdown document whose only block
/// is a GFM table, with the formatted preview selected.
fn markdown_preview(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    root: &Path,
) -> Box<dyn Element> {
    let view = RootView::new(app, desktop, None);
    let state: Rc<RefCell<UiState>> = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        s.side_split_ratio = 0.55;
        s.set_active_pane_path(root.to_string_lossy().to_string());
        s.open_file_tab(
            root.join("docs")
                .join("table.md")
                .to_string_lossy()
                .to_string(),
        );
        s.side_file_tree_open = false;
        s.side_file_formatted = true;
        s.active_side_tab = s
            .side_tabs
            .iter()
            .position(|tab| *tab == SideTabKind::FileTab)
            .unwrap_or(0);
        s.ensure_pane_controls();
    }
    Box::new(view)
}

fn workspace() -> anyhow::Result<PathBuf> {
    let root = PathBuf::from("/tmp/goble-work/table-rounding-preview");
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    std::fs::create_dir_all(root.join("docs"))?;
    std::fs::write(
        root.join("docs").join("table.md"),
        "# Closed-loop results\n\n| Deployment target environment | Runtime container image | Model artifact checkpoint | Evaluation job name |\n| --- | --- | --- | --- |\n| modal-l4-l40s-eu-west | carlasim/carla:0.9.15-vulkan-headless | policy_best_checkpoint_0042.pt | closed-loop-baseline-video-eval |\n| modal-a100-us-east | carlasim/carla:0.9.15-vulkan-server | policy_next_checkpoint_0043.pt | dagger-plus-ppo-final-eval |\n| modal-h100-eu-central | carlasim/carla:0.9.15-vulkan-server | policy_final_checkpoint.pt | robustness-sweep |\n",
    )?;
    Ok(root)
}

fn main() -> anyhow::Result<()> {
    let mut out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            if let Some(value) = args.next() {
                out = PathBuf::from(value);
            }
        }
    }
    std::fs::create_dir_all(&out)?;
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

    let fit_header = ["File", "Summary", "Notes"];
    let fit_rows = [
        &["src/main.rs", "entry point", "kept"][..],
        &["src/table.rs", "grid and widths", "changed"][..],
    ];
    let wide_header = [
        "Deployment target environment",
        "Runtime container image",
        "Model artifact checkpoint",
        "Evaluation job name",
    ];
    let wide_rows = [
        &[
            "modal-l4-l40s-eu-west",
            "carlasim/carla:0.9.15-vulkan-headless",
            "policy_best_checkpoint_0042.pt",
            "closed-loop-baseline-video-eval",
        ][..],
        &[
            "modal-a100-us-east",
            "carlasim/carla:0.9.15-vulkan-server",
            "policy_next_checkpoint_0043.pt",
            "dagger-plus-ppo-final-eval",
        ][..],
        &[
            "modal-h100-eu-central",
            "carlasim/carla:0.9.15-vulkan-server",
            "policy_final_checkpoint.pt",
            "robustness-sweep",
        ][..],
    ];

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let mut fit = chat_view(table_message(&fit_header, &fit_rows));
        let path = out.join(format!("chat-table-fit-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut fit, 900.0, 360.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        let mut wide = chat_view(table_message(&wide_header, &wide_rows));
        let path = out.join(format!("chat-table-wide-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut wide, 700.0, 360.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        let mut preview = markdown_preview(&app, &desktop, &root);
        let _ = raster::render_commands(&mut preview, window(), &app);
        let path = out.join(format!("markdown-table-preview-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut preview,
            window().x,
            window().y,
            2.0,
            None,
            &path,
        )?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
