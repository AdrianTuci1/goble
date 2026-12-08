//! Space/tab helpers shared by the action groups.

use super::*;

/// Bring the window's environment selector onto the tab at `index`.
///
/// A space carries the medium it was opened on, but the sidebar filter and the
/// topbar's selector read the window's selected medium. Without this, a switch
/// onto a local tab would keep listing the previous tab's environment and the
/// local conversations would stay out of sight.
pub(super) fn adopt_space_medium(
    state: &mut UiState,
    media: &Rc<RefCell<MediaState>>,
    index: usize,
) {
    let Some(medium_id) = state.spaces.get(index).map(|space| space.medium.clone()) else {
        return;
    };
    if !medium_id.trim().is_empty() {
        let _ = media.borrow_mut().select_medium(&medium_id);
    }
}

/// Complete the Create Project dialog for `target`: the composer binds the
/// active conversation, Conversations starts a new one, and Projects adopts the
/// folder as a workspace. All three persist the chosen directory.
pub(super) fn complete_new_project(
    state: &mut UiState,
    desktop: Option<&Arc<DesktopState>>,
    media: &Rc<RefCell<MediaState>>,
    target: NewProjectTarget,
    path: String,
) {
    state.leave_content_pages();
    match target {
        NewProjectTarget::Composer => {
            state.set_active_pane_path(path.clone());
            if let (Some(chat), Some(desktop)) = (
                state.pane_conversation_id(state.active_pane_id),
                desktop.as_ref(),
            ) {
                if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                    log::warn!("set_chat_working_dir failed: {e}");
                }
            }
        }
        NewProjectTarget::Conversations => {
            create_conversation_space(state, media, desktop, NEW_CONVERSATION_TITLE, None);
            let pane = state.active_pane_id;
            state.set_active_pane_path(path.clone());
            if let (Some(chat), Some(desktop)) =
                (state.pane_conversation_id(pane), desktop.as_ref())
            {
                if let Err(e) = desktop.set_chat_working_dir(&chat, &path) {
                    log::warn!("set_chat_working_dir failed: {e}");
                }
            }
        }
        NewProjectTarget::Projects => {
            let _ = state.add_workspace(&path, desktop.map(|desktop| &**desktop));
        }
    }
}

/// Open a new space holding one agent pane over a conversation of its own,
/// titled `title`, in `medium` (or the environment currently selected when
/// none is named).
///
/// The tab is left unnamed — its label derives from the conversation it holds —
/// and the conversation belongs to the selected environment, so its card lands
/// in the matching sidebar folder. Shared by the sidebar's "New conversation"
/// row (with the subject typed there) and the topbar menu's "New Agent" (with
/// the placeholder): both open the same surface.
pub(super) fn create_conversation_space(
    state: &mut UiState,
    media: &Rc<RefCell<MediaState>>,
    desktop: Option<&Arc<DesktopState>>,
    title: &str,
    medium: Option<&str>,
) {
    let desktop_state: Option<&DesktopState> = desktop.map(|desktop| &**desktop);
    let medium_id = match medium {
        Some(medium_id) => medium_id.to_string(),
        None => media.borrow().selected_medium_id().to_string(),
    };
    let routing = crate::media::medium_routing(&medium_id);
    // A space opened on a named environment brings that environment with it,
    // so the sidebar lists the conversations that belong to the new tab.
    let _ = media.borrow_mut().select_medium(&medium_id);
    let id = state.next_pane_id;
    state.next_pane_id += 1;
    // An unnamed space: its tab derives its label from what it holds — here the
    // conversation bound to its pane, so the tab reads `New Agent` until that
    // conversation has a subject.
    state.spaces.push(
        Space::unnamed(Pane::Leaf {
            id,
            kind: PaneKind::Chat,
        })
        .with_medium(medium_id.clone()),
    );
    state.active_space = state.spaces.len() - 1;
    state.active_pane_id = id;
    state.workspace_routing = Some(WorkspaceRouting::from_routing(routing));
    ensure_pane_hover(state, id);
    // A new conversation starts unbound: the project is chosen explicitly from
    // the composer's project pill, so it lands in the home workspace until
    // then (1346). A workspace row's New session sets its path immediately
    // after, overriding the fallback.
    let project_id = media.borrow().default_project_for_medium(&medium_id);
    let path = if title == NEW_CONVERSATION_TITLE {
        home_workspace_path()
    } else {
        default_pane_path(&project_id, desktop_state)
    };
    state.set_active_pane_path(path.clone());
    state.bind_pane_new_conversation_titled(id, title, desktop_state);
    if let Some(conversation_id) = state.pane_conversation_id(id) {
        // The conversation belongs to the selected environment — so its card
        // lands in the matching sidebar folder — and starts where its pane does,
        // which is what the card's directory says.
        if let Some(desktop) = desktop_state {
            if let Err(e) = desktop.set_chat_workspace_routing(&conversation_id, Some(routing)) {
                log::warn!("set_chat_workspace_routing failed: {e}");
            }
            if !path.trim().is_empty() {
                if let Err(e) = desktop.set_chat_working_dir(&conversation_id, &path) {
                    log::warn!("set_chat_working_dir failed: {e}");
                }
            }
        }
        // Bind it to the active pane (the new one) and load its empty
        // transcript, so the tab starts on a clean thread.
        state.bind_active_pane_conversation(conversation_id, desktop_state);
    }
    // A space opened on an environment whose conversations run on a worker holds
    // a viewer pane from the start: the conversation's shell is the worker's, so
    // the pane is never given a local terminal it would only have to be torn out
    // of (and never a pty process it should not have spawned). A local
    // environment keeps the agent pane it always had.
    if let Some(desktop) = desktop_state {
        state.adopt_routing(id, Some(WorkspaceRouting::from_routing(routing)), desktop);
    }
    open_pane_harness(state, id, desktop);
    state.refresh_space_labels();
    state.sync_active_view();
    if let Some(desktop) = desktop_state {
        state.refresh_from_desktop(desktop);
        state.save_panes(desktop);
    }
}

/// Open a new space whose default environment is `medium_id`: a fresh PTY pane
/// scoped to that medium's default project. The workspace has no conversation
/// until an agent turn runs in it. Shared by the topbar "+" menu and by the
/// remote-setup dialog, which opens the space after it configures the
/// environment the space asked for.
pub(super) fn add_space_with_medium(
    state: &mut UiState,
    media: &Rc<RefCell<MediaState>>,
    desktop: Option<&DesktopState>,
    medium_id: &str,
) {
    let routing = crate::media::medium_routing(medium_id);
    let id = state.next_pane_id;
    state.next_pane_id += 1;
    state.spaces.push(
        Space::unnamed(Pane::Leaf {
            id,
            kind: PaneKind::Terminal,
        })
        .with_medium(medium_id.to_string()),
    );
    state.active_space = state.spaces.len() - 1;
    state.active_pane_id = id;
    state.workspace_routing = Some(WorkspaceRouting::from_routing(routing));
    // Make the chosen environment the active medium so the new space's turns
    // run there and the sidebar shows that environment's folders.
    let _ = media.borrow_mut().select_medium(medium_id);
    ensure_pane_hover(state, id);
    // No conversation is created here: the thread appears only once an agent
    // turn runs in the pane, so a new tab never leaves an empty "New
    // conversation" row behind.
    let project_id = media.borrow().default_project_for_medium(medium_id);
    let path = default_pane_path(&project_id, desktop);
    state.set_active_pane_path(path);
    state.refresh_space_labels();
    state.sync_active_view();
    if let Some(desktop) = desktop {
        state.save_panes(desktop);
    }
}

/// Fall back to the tab's environment for the turn route when the pane did not
/// name one of its own. A conversation's persisted routing is the pane's own
/// choice and wins; a tab whose fresh pane has no conversation yet routes where
/// the tab was opened.
pub(super) fn adopt_space_routing(state: &mut UiState, index: usize) {
    if state.workspace_routing.is_some() {
        return;
    }
    let Some(medium_id) = state.spaces.get(index).map(|space| space.medium.clone()) else {
        return;
    };
    if !medium_id.trim().is_empty() {
        state.workspace_routing = Some(WorkspaceRouting::from_routing(
            crate::media::medium_routing(&medium_id),
        ));
    }
}
