//! The one project picker shared by the Conversations "+", the Projects "+"
//! and the composer's project pill. Each surface only changes the context: which
//! selection is checked and what New Project / No Project do.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::PopupMenuItem;

use super::actions::UiActions;
use super::new_project::{NewProjectAction, NewProjectTarget};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectMenuContext {
    Conversations,
    Projects,
    Composer,
}

/// The menu rows for `context`. The sidebar's Add workspace menu (Projects)
/// is exactly two plain rows: New project and SSH host, neither with a submenu
/// or a trailing chevron. The conversation/composer picker keeps Remote and
/// SSH Host as submenu parents, New Project in the second group, and the
/// checked No Project default for conversation surfaces.
pub(crate) fn items(
    actions: &UiActions,
    context: ProjectMenuContext,
    no_project_selected: bool,
) -> Vec<PopupMenuItem> {
    if context == ProjectMenuContext::Projects {
        return vec![
            PopupMenuItem::new("New project").with_icon("folder"),
            PopupMenuItem::new("SSH host").with_icon("terminal-input"),
        ];
    }
    let remote = actions.on_setup_remote_with_agent.clone();
    let ssh = actions.on_open_ssh_target.clone();
    let mut rows = vec![
        PopupMenuItem::new("Remote")
            .with_icon("environment-cloud")
            .with_children(vec![PopupMenuItem::new("Set up Remote…")
                .with_on_select(move || (remote.borrow_mut())())]),
        PopupMenuItem::new("SSH Host")
            .with_icon("terminal-input")
            .with_children(vec![
                PopupMenuItem::new("Choose SSH Host…").with_on_select(move || (ssh.borrow_mut())())
            ]),
        PopupMenuItem::new("New Project")
            .with_icon("folder")
            .with_separator_before(),
    ];
    if context != ProjectMenuContext::Projects {
        rows.push(PopupMenuItem {
            selected: no_project_selected,
            ..PopupMenuItem::new("No Project")
                .with_icon("folder-off")
                .with_separator_before()
        });
    }
    rows
}

/// Run the selected row for `context`.
pub(crate) fn on_select(actions: &UiActions, context: ProjectMenuContext, index: usize) {
    if context == ProjectMenuContext::Projects {
        match index {
            0 => (actions.on_new_project.borrow_mut())(NewProjectAction::Open(
                NewProjectTarget::Projects,
            )),
            1 => (actions.on_open_ssh_target.borrow_mut())(),
            _ => {}
        }
        return;
    }
    match (context, index) {
        // New Project is the same modal on every surface: the dialog chooses
        // the folder or resource, and its target says whether the pick binds
        // the composer's conversation, starts a conversation or adds a
        // workspace.
        (_, 2) => {
            let target = match context {
                ProjectMenuContext::Projects => NewProjectTarget::Projects,
                ProjectMenuContext::Conversations => NewProjectTarget::Conversations,
                ProjectMenuContext::Composer => NewProjectTarget::Composer,
            };
            (actions.on_new_project.borrow_mut())(NewProjectAction::Open(target));
        }
        (ProjectMenuContext::Conversations, 3) => (actions.on_create_submit.borrow_mut())(),
        (ProjectMenuContext::Composer, 3) => (actions.on_clear_project.borrow_mut())(),
        _ => {}
    }
}

/// A menu open flag that closes its sibling surfaces, so only one project
/// picker can be up at a time.
pub(crate) fn close_siblings(open: &Rc<RefCell<bool>>, siblings: &[Rc<RefCell<bool>>]) {
    if !*open.borrow() {
        for sibling in siblings {
            *sibling.borrow_mut() = false;
        }
    }
}
