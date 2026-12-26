//! Headless dark+light previews of the bottom-right announcement/toast stack.
//!
//! Every scene is the real app tree (`RootView` + production toast stack):
//! - `toast-single-*`: one successful turn announcement bottom-right;
//! - `toast-failure-*`: one failed turn announcement;
//! - `toast-stack2-*`: two live announcements collapsed into the right-aligned stack;
//! - `toast-stack-*`: three live announcements collapsed into the receding stack;
//! - `toast-stack5-*`: five live announcements capped to four collapsed cards
//!   (progressive shrink, the extra card only appears in the hover list);
//! - `toast-sequential-*`: the three-card stack after the oldest card's deadline
//!   leaves it (the stack shrinks to two, one at a time, oldest first);
//! - `toast-list-*`: the three cards expanded into the full vertical list on hover;
//! - `toast-narrow-*`: a long failure wrapped and clamped on a narrow window;
//! - `toast-narrow-stack-*`: three live cards clamped right-aligned on a narrow window.
//!
//! Usage: cargo run -p goble-app --example toast_stack_preview
//! Output: docs/design/previews/toast-*.png (2x pixels).

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::InboxKind;
use goble_app::ui::toast_stack::{TOAST_MARGIN_X, TOAST_MARGIN_Y, TOAST_WIDTH};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole};

const WINDOW_W: f32 = 1180.0;
const WINDOW_H: f32 = 760.0;
const NARROW_W: f32 = 360.0;
const NARROW_H: f32 = 640.0;
const SCALE: f32 = 2.0;

fn seed_chat(s: &mut goble_app::state::UiState) {
    let pane = s.active_pane_id;
    s.pane_sessions.entry(pane).or_default().conversation_id = "toast-preview".to_string();
    s.pane_runtime.entry(pane).or_default().messages = vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Summarize what changed in this release.")],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "The desktop shell, composer and side panel are ready. Every turn report now lands in the bottom-right stack.",
        ),
    ].into();
}

fn raise_stack(s: &mut goble_app::state::UiState) {
    s.raise_inbox(1, "c1", InboxKind::Done, "Turn finished", "2 files changed");
    s.raise_inbox(
        1,
        "c2",
        InboxKind::Error,
        "Turn failed",
        "the model refused the request",
    );
    s.raise_inbox(
        1,
        "c3",
        InboxKind::Done,
        "Release notes updated",
        "4 files changed",
    );
}

fn build_scene(app: &AppContext, desktop: &Arc<DesktopState>, scene: &str) -> Box<dyn Element> {
    let view = RootView::new(app, desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        seed_chat(&mut s);
        match scene {
            "single" => {
                s.raise_inbox(1, "c1", InboxKind::Done, "Turn finished", "2 files changed");
            }
            "failure" => {
                s.raise_inbox(
                    1,
                    "c1",
                    InboxKind::Error,
                    "Turn failed",
                    "the provider refused the request",
                );
            }
            "stack2" => {
                s.raise_inbox(1, "c1", InboxKind::Done, "Turn finished", "2 files changed");
                s.raise_inbox(
                    1,
                    "c2",
                    InboxKind::Error,
                    "Turn failed",
                    "the model refused the request",
                );
            }
            "stack" | "list" | "narrow-stack" => raise_stack(&mut s),
            "stack5" => {
                raise_stack(&mut s);
                s.raise_inbox(1, "c4", InboxKind::Done, "Tests passed", "32 checks green");
                s.raise_inbox(
                    1,
                    "c5",
                    InboxKind::Task,
                    "Docs updated",
                    "previews refreshed",
                );
            }
            "sequential" => {
                raise_stack(&mut s);
                // Let the oldest card's deadline run out first; the stack
                // shrinks one card at a time while the newest stays in front.
                if let Some(oldest) = s.announcements.last_mut() {
                    oldest.until = std::time::Instant::now();
                }
                s.expire_announcement();
            }
            "narrow" => {
                s.raise_inbox(
                    1,
                    "c1",
                    InboxKind::Error,
                    "Turn failed",
                    "the provider returned a very long failure explanation that wraps across several lines inside the narrow window without spilling past the margins",
                );
            }
            _ => {}
        }
    }
    Box::new(view)
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let repo = tempfile::tempdir()?;

    for (theme_label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory()?,
            ThreadStore::new(repo.path())?,
        ));
        for scene in [
            "single",
            "failure",
            "stack2",
            "stack",
            "stack5",
            "sequential",
            "list",
            "narrow",
            "narrow-stack",
        ] {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            let narrow = scene.starts_with("narrow");
            let (width, height) = if narrow {
                (NARROW_W, NARROW_H)
            } else {
                (WINDOW_W, WINDOW_H)
            };
            // Hover the front card near its bottom-right anchor for `list`; the
            // stack now sits on the plain bottom margin over the composer.
            let list_cursor = vec2f(
                WINDOW_W - TOAST_MARGIN_X - TOAST_WIDTH / 2.0,
                WINDOW_H - TOAST_MARGIN_Y - 26.0,
            );
            if scene == "list" {
                app.set_pointer_position(list_cursor);
            }
            let mut root = build_scene(&app, &desktop, scene);
            let path = out.join(format!("toast-{scene}-{theme_label}.png"));
            if scene == "list" {
                raster::render_element_to_png_at(
                    &assets,
                    &app,
                    &mut root,
                    width,
                    height,
                    SCALE,
                    list_cursor,
                    None,
                    &path,
                )?;
            } else {
                raster::render_element_to_png(
                    &assets, &app, &mut root, width, height, SCALE, None, &path,
                )?;
            }
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
