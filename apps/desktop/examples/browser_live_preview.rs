//! A real window on the Browser tab, for capturing the native WebView.
//!
//! The normal app entry point restores the owner's store and opens on whatever
//! conversation was last selected. This preview instead mounts the same
//! `RootView` on an in-memory store and opens the right panel directly on a
//! Browser tab. It is a visual-verification tool: run it under Xvfb (or a
//! desktop session), wait for the page, then capture the window. The Wry
//! WebView is a real platform child view, so the screenshot shows the real
//! page, its real title and its real favicon rather than a mock.
//!
//! Usage:
//!   GOBLE_PREVIEW_URL=https://www.google.com/ \
//!   GOBLE_PREVIEW_THEME=dark \
//!   cargo run -p goble-app --features webview --example browser_live_preview
//!
//! `GOBLE_PREVIEW_THEME` is `dark` (the default) or `light`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::AppContext;

use goble_app::root_view::RootView;
use goble_app::state::SideTabKind;

fn main() -> anyhow::Result<()> {
    // MCP/vault actions call `Handle::try_current()` on the UI thread.
    let runtime = tokio::runtime::Runtime::new()?;
    let _runtime_guard = runtime.enter();

    let url = std::env::var("GOBLE_PREVIEW_URL")
        .unwrap_or_else(|_| "https://www.google.com/".to_string());
    let dark = std::env::var("GOBLE_PREVIEW_THEME")
        .map(|theme| theme != "light")
        .unwrap_or(true);

    let dir = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(dir.path())?,
    ));
    let app_context = Rc::new(RefCell::new(AppContext::default()));
    let root = {
        let ctx = app_context.borrow();
        RootView::new(&ctx, &desktop, None).with_app_context(app_context.clone())
    };
    {
        let state = root.state_rc();
        let mut state = state.borrow_mut();
        state.show_workspace_choice = false;
        state.show_llm_key_banner = false;
        state.show_onboarding_tip = false;
        state.onboarding_done = true;
        state.settings_dark_mode = dark;
        state.right_sidebar_open = true;
        state.side_panel_maximized = false;
        state.side_tabs = vec![SideTabKind::Browser];
        state.active_side_tab = 0;
        *state.browser_url.borrow_mut() = url.clone();
        state.browser_meta.borrow_mut().start_page(&url);
    }
    eprintln!(
        "browser_live_preview: url={url} theme={}",
        if dark { "dark" } else { "light" }
    );
    goble_ui::platform::run_with_root(Box::new(root), app_context)
}
