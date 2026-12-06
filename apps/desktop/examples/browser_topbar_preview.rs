//! Dark+light previews for the Browser tab's five-control topbar (1309–1313).
//!
//! Each scene mounts the real `RootView` and opens the side panel on a Browser
//! tab. The shots prove the topbar has exactly Back, Forward, Reload, the
//! editable URL field and Open external, that unavailable history dims both
//! arrows, and that the URL field draws its focus/selection/caret states.
//!
//! Usage: cargo run -p goble-app --example browser_topbar_preview
//! Output: docs/design/previews/browser-topbar-{focus,edited}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::SideTabKind;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;

const WIDTH: f32 = 1380.0;
const HEIGHT: f32 = 920.0;
const SCALE: f32 = 2.0;

#[derive(Clone, Copy)]
enum Scene {
    Focus,
    Edited,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::Focus => "focus",
            Self::Edited => "edited",
        }
    }
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in [Scene::Focus, Scene::Edited] {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(vec2f(WIDTH, HEIGHT));
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            {
                let state = view.state_rc();
                let mut s = state.borrow_mut();
                s.show_workspace_choice = false;
                s.show_llm_key_banner = false;
                s.show_onboarding_tip = false;
                s.onboarding_done = true;
                s.crons_open = false;
                s.sidebar_visible = true;
                s.sidebar_width = 250.0;
                s.side_split_ratio = 0.5;
                s.side_panel_maximized = false;
                s.right_sidebar_open = true;
                s.side_panel_anim = None;
                s.side_tabs = vec![SideTabKind::Browser];
                s.active_side_tab = 0;
                *s.browser_url.borrow_mut() = "https://www.google.com/".to_string();
                s.browser_meta
                    .borrow_mut()
                    .start_page("https://www.google.com/");
                // No native WebView in this headless build: both directions
                // are genuinely unavailable, so the arrows show their disabled
                // state.
                *s.browser_url_focused.borrow_mut() = true;
                match scene {
                    Scene::Focus => {
                        *s.browser_url_draft.borrow_mut() = "https://www.google.com/".to_string();
                        *s.browser_url_caret.borrow_mut() =
                            "https://www.google.com/".chars().count();
                        *s.browser_url_scroll.borrow_mut() = 0.0;
                        *s.browser_url_select_all.borrow_mut() = true;
                    }
                    Scene::Edited => {
                        let draft = "localhost:3000/preview?tab=files";
                        *s.browser_url_draft.borrow_mut() = draft.to_string();
                        *s.browser_url_caret.borrow_mut() = draft.chars().count();
                        *s.browser_url_scroll.borrow_mut() = 0.0;
                        *s.browser_url_select_all.borrow_mut() = false;
                    }
                }
            }
            let mut root: Box<dyn Element> = Box::new(view);
            let path = out.join(format!("browser-topbar-{}-{label}.png", scene.name()));
            raster::render_element_to_png(
                &assets, &app, &mut root, WIDTH, HEIGHT, SCALE, None, &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
