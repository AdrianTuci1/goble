//! Root-view acceptance for real agent notifications: live backend events
//! reach the installed OS backend once, and the platform Focus event updates
//! the suppression state used by the notification policy.

use super::*;

use crate::notifications::NotificationKind;

#[test]
fn live_agent_events_reach_the_os_backend_once_and_focus_suppresses() {
    let (mut root, bus, _dir) = root_with_bus();
    let state = root.state_rc();
    let recorder = state.borrow_mut().install_recording_backend();
    {
        let mut s = state.borrow_mut();
        s.pane_sessions
            .get_mut(&1)
            .expect("the default pane session exists")
            .conversation_id = "conv-1".to_string();
        s.set_window_focused(false);
    }

    bus.emit(
        "chat:turn_finished",
        serde_json::json!({ "chat_id": "conv-1", "status": "success" }),
    );
    root.drain_events();
    let sent = recorder.notifications();
    assert_eq!(sent.len(), 1, "a finished turn notifies the OS backend");
    assert_eq!(sent[0].kind, NotificationKind::TurnFinished);
    assert_eq!(sent[0].app_name, "Goble");
    assert_eq!(sent[0].title, "Agent turn finished");
    assert!(sent[0].body.contains("conv-1"));

    // The following duplicate action/error style event for the same
    // conversation and kind is not sent twice.
    bus.emit(
        "chat:turn_finished",
        serde_json::json!({ "chat_id": "conv-1", "status": "success" }),
    );
    root.drain_events();
    assert_eq!(recorder.notification_count(), 1);

    // An approval event is action-needed and reaches the backend.
    bus.emit(
        "chat:command_proposed",
        serde_json::json!({
            "chat_id": "conv-1",
            "id": "call-1",
            "candidates": ["git status"],
            "cwd": "/workspace",
        }),
    );
    root.drain_events();
    let sent = recorder.notifications();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].kind, NotificationKind::ActionNeeded);
    assert_eq!(sent[1].title, "Command needs approval");

    // A Focus event for the visible conversation updates the shared state so
    // the next alert for it is suppressed.
    {
        let mut s = state.borrow_mut();
        s.clear_command_proposal(1, "call-1");
        s.ack_all();
        s.notification_policy.clear();
        s.visible_conversation_ids();
    }
    root.dispatch_event(
        &DispatchedEvent::Focus { gained: true },
        &mut EventContext::default(),
        &AppContext::default(),
    );
    assert!(state.borrow().is_window_focused());
    recorder.clear();
    bus.emit(
        "chat:turn_finished",
        serde_json::json!({ "chat_id": "conv-1", "status": "success" }),
    );
    root.drain_events();
    assert_eq!(
        recorder.notification_count(),
        0,
        "focused visible conversation suppresses the OS notification"
    );
}
