//! Q2/Q6 per-frame models: cached sidebar maps, lazy closed composer menus,
//! shared settings state, cached slash commands and spotlight result rows.

use super::*;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{ConversationStatus, LayoutContext, SizeConstraint};
use goble_ui::geometry::vec2f;
use goble_ui::Element;

/// Drive one real frame through the root so its rebuild runs.
fn frame(view: &mut RootView, app: &AppContext) {
    let constraint = SizeConstraint::loose(vec2f(1024.0, 768.0));
    let mut ctx = LayoutContext::default();
    let _ = view.layout(constraint, &mut ctx, app);
}

fn root_view() -> (RootView, tempfile::TempDir) {
    let app = AppContext::default();
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    let view = RootView::new(&app, &desktop, None);
    {
        let state = view.state_rc();
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.onboarding_open = false;
        s.right_sidebar_open = false;
        s.sidebar_visible = true;
    }
    (view, dir)
}

fn entry(id: &str, name: &str, folder: &str, directory: &str) -> goble_ui::elements::ConversationEntry {
    goble_ui::elements::ConversationEntry::new(id, name, "last reply", "10:00")
        .with_folder(folder)
        .with_directory(directory)
        .with_status(ConversationStatus::Success)
        .with_has_agent_reply(true)
}

#[test]
fn sidebar_model_is_cached_across_frames_and_rebuilt_on_change() {
    let app = AppContext::default();
    let (mut view, _dir) = root_view();
    {
        let state = view.state_rc();
        let mut s = state.borrow_mut();
        s.conversations = vec![
            entry("c1", "Alpha", "project-a", "/tmp/a"),
            entry("c2", "Beta", "project-b", "/tmp/b"),
            entry("c3", "Gamma", "project-a", "/tmp/c"),
        ];
        s.starred_conversations.insert("c1".to_string());
    }
    frame(&mut view, &app);
    let builds = view.sidebar_model_builds();
    let model = view.sidebar_cache.model.clone();
    assert_eq!(model.visible_ids.as_slice().len(), 3);
    assert_eq!(
        model.directories.get("c2").map(String::as_str),
        Some("/tmp/b")
    );
    assert!(model.starred.contains("c1"));

    // Two unchanged frames reuse the exact model allocation.
    frame(&mut view, &app);
    frame(&mut view, &app);
    assert_eq!(view.sidebar_model_builds(), builds);
    assert!(Rc::ptr_eq(
        &view.sidebar_cache.model.visible_ids,
        &model.visible_ids
    ));

    // Starring a conversation invalidates the model and updates the shared
    // starred map, while the visible order recomputes from it.
    {
        let state = view.state_rc();
        state
            .borrow_mut()
            .starred_conversations
            .insert("c2".to_string());
    }
    frame(&mut view, &app);
    assert!(view.sidebar_model_builds() > builds);
    assert!(view.sidebar_cache.model.starred.contains("c2"));
}

#[test]
fn composer_menus_are_lazy_while_closed() {
    let app = AppContext::default();
    let (mut view, _dir) = root_view();
    // All menus start closed: building frames must not build any menu rows or
    // row-action closures.
    frame(&mut view, &app);
    frame(&mut view, &app);
    assert_eq!(
        view.composer_menu_builds(),
        (0, 0, 0),
        "closed composer menus build nothing per frame"
    );

    let active = {
        let state = view.state_rc();
        let active = state.borrow().active_pane_id;
        let mut s = state.borrow_mut();
        let controls = s.pane_controls_mut(active);
        *controls.harness_menu_open.borrow_mut() = true;
        *controls.dir_menu_open.borrow_mut() = true;
        *controls.branch_menu_open.borrow_mut() = true;
        active
    };
    let _ = active;
    frame(&mut view, &app);
    let (ssh, dir, branch) = view.composer_menu_builds();
    assert_eq!(
        (ssh, dir, branch),
        (1, 1, 1),
        "opening each menu builds its rows exactly on the open frame"
    );
}

#[test]
fn settings_state_is_shared_across_frames_without_deep_clones() {
    use crate::ui::settings::SharedSettings;

    let app = AppContext::default();
    let (mut view, _dir) = root_view();
    let state = view.state_rc();
    frame(&mut view, &app);
    SharedSettings::reset_deep_clone_count();
    let before = state.borrow().settings.ptr_addr();
    frame(&mut view, &app);
    frame(&mut view, &app);
    assert_eq!(
        state.borrow().settings.ptr_addr(),
        before,
        "a settings frame shares the same SettingsUiState allocation"
    );
    assert_eq!(
        SharedSettings::deep_clone_count(),
        0,
        "unchanged settings frames perform no deep SettingsUiState clones"
    );

    // A mutation while a snapshot still holds the old state copies on write,
    // preserving the old handle's contents.
    let frozen = state.borrow().settings.clone();
    let frozen_ptr = frozen.ptr_addr();
    state.borrow_mut().settings.page = crate::ui::SettingsCategory::Providers;
    assert_ne!(state.borrow().settings.ptr_addr(), frozen_ptr);
    assert_eq!(frozen.page, crate::ui::SettingsCategory::General);
    assert_eq!(
        state.borrow().settings.page,
        crate::ui::SettingsCategory::Providers
    );
}

#[test]
fn slash_command_menu_is_cached_until_the_draft_or_catalog_changes() {
    let app = AppContext::default();
    let (mut view, _dir) = root_view();
    {
        let state = view.state_rc();
        let active = state.borrow().active_pane_id;
        state
            .borrow_mut()
            .pane_sessions
            .entry(active)
            .or_default()
            .draft = "/".to_string();
    }
    frame(&mut view, &app);
    let (commands, filters) = view.slash_cache_builds();
    assert!(commands >= 1, "the first slash frame builds the command list");
    assert!(filters >= 1, "the first slash frame builds its filtered rows");

    frame(&mut view, &app);
    frame(&mut view, &app);
    assert_eq!(
        view.slash_cache_builds(),
        (commands, filters),
        "unchanged slash frames reuse the cached commands and rows"
    );

    // Narrowing the query rebuilds only the filtered rows.
    {
        let state = view.state_rc();
        let active = state.borrow().active_pane_id;
        state
            .borrow_mut()
            .pane_sessions
            .entry(active)
            .or_default()
            .draft = "/s".to_string();
    }
    frame(&mut view, &app);
    let (commands_after_filter, filters_after_filter) = view.slash_cache_builds();
    assert_eq!(
        commands_after_filter, commands,
        "a new query reuses the same command list"
    );
    assert!(filters_after_filter > filters);

    // A state input that changes an action closure rebuilds the list.
    let dark_mode = view.state_rc().borrow().settings_dark_mode;
    view.state_rc().borrow_mut().settings_dark_mode = !dark_mode;
    frame(&mut view, &app);
    assert!(view.slash_cache_builds().0 > commands_after_filter);
}

#[test]
fn spotlight_results_are_cached_while_open() {
    let app = AppContext::default();
    let (mut view, _dir) = root_view();
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.conversations = vec![
            entry("c1", "Alpha report", "project-a", "/tmp/a"),
            entry("c2", "Beta report", "project-b", "/tmp/b"),
        ];
        s.spotlight.open = true;
        s.spotlight.query = "report".to_string();
        s.spotlight.scope = crate::ui::spotlight::SpotlightScope::Conversations;
    }
    frame(&mut view, &app);
    let builds = state.borrow().spotlight.cache_builds();
    assert!(builds >= 1);
    let rows = state
        .borrow()
        .spotlight
        .conversation_rows(&state.borrow().conversations);
    assert_eq!(rows.len(), 2, "the cached query still finds both rows");

    frame(&mut view, &app);
    frame(&mut view, &app);
    assert_eq!(
        state.borrow().spotlight.cache_builds(),
        builds,
        "an unchanged open spotlight reuses its result rows"
    );

    state.borrow_mut().spotlight.query = "nothing-matches".to_string();
    frame(&mut view, &app);
    assert!(state.borrow().spotlight.cache_builds() > builds);
    assert!(state
        .borrow()
        .spotlight
        .conversation_rows(&state.borrow().conversations)
        .is_empty());
}
