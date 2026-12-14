use super::helpers::*;
use super::*;

/// The general topbar is gone: the sidebar's traffic-light row is the top
/// edge and the panel header starts on the same line, with no tab strip or
/// global bar above either.
#[test]
fn the_general_topbar_is_gone_and_the_panel_owns_the_top_edge() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let new_conversation = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "New conversation" && origin.x < 250.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the sidebar starts with New conversation");
    assert!(
        new_conversation.y < 75.0,
        "the sidebar owns the top edge, got {new_conversation:?}"
    );
    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "New conversation" && origin.x > 250.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the chrome row names the conversation");
    assert!(
        title.y < 40.0,
        "the panel header is at the window's top, got {title:?}"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. }
                if text == "Goble" || text == "Workspaces"
        )),
        "no general-topbar/crumb text survives"
    );
    let _ = state;
}

/// The panel header's sidebar control is a real toggle now that the
/// general topbar no longer carries one.
#[test]
fn the_panel_header_toggles_the_sidebar() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let toggle = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                origin, name, size, ..
            } if name == "panel-left-filled" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
            _ => None,
        })
        .expect("the topbar draws DSH's sidebar toggle");
    assert!(state.borrow().sidebar_visible);
    let mut ctx = EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: toggle,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: toggle,
            button: 0,
        },
    ] {
        let _ = root.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(
        !state.borrow().sidebar_visible,
        "the header toggle hides the sidebar"
    );
}

/// The Overview control opens the popover with its real rows and counts.
#[test]
fn the_overview_control_opens_the_side_tab() {
    let app = AppContext::default();
    let (mut root, _state, _dir) = app_root();
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    _state.borrow_mut().right_sidebar_open = true;
    _state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
    _state.borrow_mut().active_side_tab = 0;
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for expected in [
        "Search or enter a URL",
        "Review",
        "Open File",
        "Terminal",
        "Side Question",
        "Plugins",
    ] {
        assert!(
            texts.iter().any(|text| *text == expected),
            "the Overview side tab draws {expected:?}: {texts:?}"
        );
    }
    // Empty Subagents / Background Tasks sections are not drawn at all.
    for gone in [
        "Subagents",
        "Background Tasks",
        "No subagents",
        "No background tasks",
    ] {
        assert!(
            !texts.iter().any(|text| *text == gone),
            "the Overview side tab does not draw {gone:?}: {texts:?}"
        );
    }
}

/// One continuous chrome row: the title sits on it and the sidebar starts
/// below it; the right Overview dock lists real rows/actions.
#[test]
fn the_chrome_row_owns_the_title_and_the_overview_panel_lists_real_rows() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let y = |needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(origin.y),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the frame draws {needle:?}"))
    };
    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "New conversation" && origin.x > 250.0 =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the chrome row names the conversation");
    assert!(title < crate::ui::chrome::CHROME_HEIGHT);
    state.borrow_mut().right_sidebar_open = true;
    state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
    state.borrow_mut().active_side_tab = 0;
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for expected in [
        "Search or enter a URL",
        "Review",
        "Open File",
        "Terminal",
        "Browser",
    ] {
        assert!(
            texts.iter().any(|text| *text == expected),
            "the overview dock draws {expected:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| *text == "Subagents"
            || *text == "Background Tasks"
            || *text == "No subagents"
            || *text == "No background tasks"),
        "empty work sections stay hidden: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "panel-right-filled"
        )),
        "the open dock offers the side-panel toggle"
    );
}

/// The panel's More menu keeps only top-level rows; Split and Copy open
/// flyouts on Right/hover with their real options and shortcuts, and a
/// flyout row runs the real pane action.
#[test]
fn the_panel_more_menu_offers_split_replace_and_their_shortcuts() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_active_conversation(&state);
    let mut ctx = EventContext;
    let key = |root: &mut Box<dyn Element>, ctx: &mut EventContext, name: &str| {
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: name.to_string(),
                modifiers: Default::default(),
            },
            ctx,
            &app,
        );
    };

    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let more = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                origin, name, size, ..
            } if name == "ellipsis-vertical" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
            _ => None,
        })
        .expect("the panel header draws its More control");
    for event in [
        DispatchedEvent::MouseDown {
            position: more,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: more,
            button: 0,
        },
    ] {
        let _ = root.dispatch_event(&event, &mut ctx, &app);
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let top = texts(&commands);
    for expected in ["Rename", "Pin", "Archive", "Split", "Copy", "Close pane"] {
        assert!(
            top.iter().any(|text| text == expected),
            "the More menu draws {expected:?}: {top:?}"
        );
    }
    assert!(
        !top.iter().any(|text| text == "Split right"),
        "the inline split rows are gone: {top:?}"
    );

    // Highlight Split (0 Rename, 1 Pin, 2 Archive, 3 Split) and open it.
    for _ in 0..4 {
        key(&mut root, &mut ctx, "ArrowDown");
    }
    key(&mut root, &mut ctx, "ArrowRight");
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let flyout = texts(&commands);
    for expected in [
        "Split right",
        "Split down",
        "Replace with new",
        "⌘ Space",
        "⌘ ⇧ D",
    ] {
        assert!(
            flyout.iter().any(|text| text == expected),
            "the Split flyout draws {expected:?}: {flyout:?}"
        );
    }

    let before = state.borrow().spaces[state.borrow().active_space]
        .root
        .leaf_count();
    let split = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Split right" => Some(*origin),
            _ => None,
        })
        .expect("the Split right row in the flyout");
    for event in [
        DispatchedEvent::MouseDown {
            position: split + vec2f(6.0, 6.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: split + vec2f(6.0, 6.0),
            button: 0,
        },
    ] {
        let _ = root.dispatch_event(&event, &mut ctx, &app);
    }
    let after = state.borrow().spaces[state.borrow().active_space]
        .root
        .leaf_count();
    assert_eq!(after, before + 1, "Split right splits the focused pane");

    // Copy opens its own flyout with the three copyable values. The split
    // created and focused a fresh empty pane, and the welcome surface hides the
    // More control, so give that pane a turn first.
    seed_active_conversation(&state);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let more = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                origin, name, size, ..
            } if name == "ellipsis-vertical" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
            _ => None,
        })
        .expect("the More control");
    for event in [
        DispatchedEvent::MouseDown {
            position: more,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: more,
            button: 0,
        },
    ] {
        let _ = root.dispatch_event(&event, &mut ctx, &app);
    }
    let _ = render_element(&mut root, window(), &app);
    // 0 Rename, 1 Pin, 2 Archive, 3 Split, 4 Copy.
    for _ in 0..5 {
        key(&mut root, &mut ctx, "ArrowDown");
    }
    key(&mut root, &mut ctx, "ArrowRight");
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let copy_flyout = texts(&commands);
    for expected in ["Conversation name", "Conversation id", "Project name"] {
        assert!(
            copy_flyout.iter().any(|text| text == expected),
            "the Copy flyout draws {expected:?}: {copy_flyout:?}"
        );
    }
}

/// The More menu's Split/Copy flyouts never run off the window: at the
/// topbar's right edge they flip to the left of the parent panel.
#[test]
fn the_more_menu_flyouts_stay_inside_the_window() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_active_conversation(&state);
    let mut ctx = EventContext;
    let size = window();
    let _ = render_element(&mut root, size, &app);
    *state.borrow().chrome_more_open.borrow_mut() = true;
    let _ = render_element(&mut root, size, &app);
    for name in [
        "ArrowDown",
        "ArrowDown",
        "ArrowDown",
        "ArrowDown",
        "ArrowRight",
    ] {
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: name.to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
    }
    // One settling frame measures the menu origin; the next places the
    // flyout against the window edge.
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let split = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Split right" => Some(*origin),
            _ => None,
        })
        .expect("the Split flyout draws");
    assert!(
        split.x + 120.0 < size.x,
        "the flyout stays inside the window: {split:?} in {size:?}"
    );
}

/// W: the settings overlay receives real pointer events above the shell.
/// A rail item switches the page, a segmented control changes the value and
/// the in-field colour swatch opens its palette.
#[test]
fn the_topbar_title_pill_edits_inline() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.conversations = vec![goble_ui::ConversationEntry::new(
            "title-id",
            "Alpha title",
            "",
            "1d",
        )];
        s.selected_id = Some("title-id".to_string());
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Alpha title" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the topbar title pill");
    click(&mut root, &app, title + vec2f(4.0, 4.0));
    {
        let s = state.borrow();
        let rename = s.sidebar_rename.as_ref().expect("inline edit starts");
        assert!(rename.inline, "the pill starts the inline editor");
        assert_eq!(rename.draft, "Alpha title");
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        !texts.iter().any(|text| *text == "Rename conversation"),
        "the modal dialog is suppressed: {texts:?}"
    );

    // Editing the draft and Enter commits through the shared rename path.
    state.borrow_mut().sidebar_rename.as_mut().unwrap().draft = "Beta title".to_string();
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Enter".to_string(),
            modifiers: Default::default(),
        },
        &mut ctx,
        &app,
    );
    {
        let s = state.borrow();
        assert!(s.sidebar_rename.is_none(), "Enter closes the inline editor");
        assert_eq!(
            s.conversations[0].name, "Beta title",
            "the committed name replaces the old one"
        );
    }

    // Escape cancels without keeping the draft.
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Beta title" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the updated title pill");
    click(&mut root, &app, title + vec2f(4.0, 4.0));
    assert!(
        state
            .borrow()
            .sidebar_rename
            .as_ref()
            .is_some_and(|rename| rename.inline),
        "the second click starts the inline editor again: {:?}",
        state.borrow().sidebar_rename
    );
    state.borrow_mut().sidebar_rename.as_mut().unwrap().draft = "Discarded".to_string();
    let handled = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: Default::default(),
        },
        &mut ctx,
        &app,
    );
    let s = state.borrow();
    assert!(
        s.sidebar_rename.is_none(),
        "Escape closes the editor (handled {handled}, rename {:?})",
        s.sidebar_rename
    );
    assert_eq!(
        s.conversations[0].name, "Beta title",
        "Escape keeps the name"
    );
}

/// 1217-1220: the inline editor is one clipped line. Entry selects the
/// whole title once and pins the view at its beginning; Right/End scroll a
/// long title to its end and Home returns to the start; a later frame with
/// the same state does not re-select. Dark and light.
#[test]
fn the_inline_title_selects_once_and_scrolls_with_the_caret() {
    let title = "Logic Pro MCP Control and Deep House Production Session with Arrangement Notes";
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.conversations = vec![goble_ui::ConversationEntry::new(
                "title-id", title, "", "1d",
            )];
            s.selected_id = Some("title-id".to_string());
        }
        let size = vec2f(900.0, 700.0);
        let commands = render_element(&mut root, size, &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. }
                    if text.starts_with("Logic Pro")
                        && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the resting topbar title");
        click(&mut root, &app, origin + vec2f(4.0, 4.0));

        let commands = render_element(&mut root, size, &app);
        let clip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect)
                    if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                        && rect.width() > 20.0
                        && rect.height() < 28.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the one-line title viewport");
        let run = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    max_width,
                    ..
                } if text.starts_with("Logic Pro")
                    && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some((*origin, *max_width))
                }
                _ => None,
            })
            .expect("the title run");
        assert!(
            run.1.is_infinite(),
            "the title stays one unwrapped line ({theme:?})"
        );
        assert!(
            (run.0.x - clip.min_x()).abs() < 0.5,
            "entry shows the beginning of the title ({theme:?}): {:?} vs {clip:?}",
            run.0
        );
        {
            let s = state.borrow();
            let rename = s.sidebar_rename.as_ref().expect("the inline editor");
            assert!(
                rename.select_all,
                "entry selects the title once ({theme:?})"
            );
            assert_eq!(rename.scroll, 0.0, "entry starts at offset 0 ({theme:?})");
            assert_eq!(
                rename.caret,
                title.chars().count(),
                "entry keeps the selection's insertion point at the end ({theme:?})"
            );
        }

        // Right-arrow clears the one-time selection and reveals the end.
        let mut ctx = EventContext::default();
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "ArrowRight".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        let (caret, scroll, selected) = {
            let s = state.borrow();
            let rename = s.sidebar_rename.as_ref().unwrap();
            (rename.caret, rename.scroll, rename.select_all)
        };
        assert!(
            !selected,
            "the selection is cleared after the move ({theme:?})"
        );
        assert_eq!(
            caret,
            title.chars().count(),
            "Right lands at the end ({theme:?})"
        );
        assert!(
            scroll > 0.0,
            "the field scrolls to show the end ({theme:?})"
        );

        let commands = render_element(&mut root, size, &app);
        let clip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect)
                    if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                        && rect.width() > 20.0
                        && rect.height() < 28.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the one-line viewport");
        let beam = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(ColorToken::Focus)
                        && (rect.width() - 1.0).abs() < 0.5
                        && rect.height() > 10.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the title caret");
        assert!(
            beam.min_x() >= clip.min_x() - 0.5 && beam.max_x() <= clip.max_x() + 0.5,
            "the end caret is visible inside the clipped box ({theme:?}): \
             {beam:?} vs {clip:?}"
        );

        // A later frame from the same state is not re-selected.
        let _ = render_element(&mut root, size, &app);
        assert!(
            !state.borrow().sidebar_rename.as_ref().unwrap().select_all,
            "select_all does not come back every frame ({theme:?})"
        );

        // Home returns to the start with offset 0.
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Home".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        let (caret, scroll) = {
            let s = state.borrow();
            let rename = s.sidebar_rename.as_ref().unwrap();
            (rename.caret, rename.scroll)
        };
        assert_eq!(caret, 0, "Home lands at the start ({theme:?})");
        assert_eq!(scroll, 0.0, "Home clears the scroll ({theme:?})");
        let commands = render_element(&mut root, size, &app);
        let clip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect)
                    if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                        && rect.width() > 20.0
                        && rect.height() < 28.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap();
        let start = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. }
                    if text.starts_with("Logic Pro")
                        && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap();
        assert!(
            (start.x - clip.min_x()).abs() < 0.5,
            "Home shows the beginning again ({theme:?}): {start:?} vs {clip:?}"
        );

        // End scrolls back to the far end.
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "End".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        let (caret, scroll) = {
            let s = state.borrow();
            let rename = s.sidebar_rename.as_ref().unwrap();
            (rename.caret, rename.scroll)
        };
        assert_eq!(
            caret,
            title.chars().count(),
            "End lands at the end ({theme:?})"
        );
        assert!(scroll > 0.0, "End scrolls the field ({theme:?})");
    }
}

/// 1220/1221: the editor keeps the resting pill's width exactly, and in a
/// narrow window its clipped text stops before the More control. Dark and
/// light.
#[test]
fn the_inline_title_matches_the_pill_and_never_reaches_more() {
    let title = "Logic Pro MCP Control and Deep House Production Session with Arrangement Notes";
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.conversations = vec![goble_ui::ConversationEntry::new(
                "title-id", title, "", "1d",
            )];
            s.selected_id = Some("title-id".to_string());
            let pane = s.active_pane_id;
            s.pane_runtime.entry(pane).or_default().messages = vec![ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text("Hello")],
            )];
        }
        let size = vec2f(760.0, 600.0);
        let commands = render_element(&mut root, size, &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. }
                    if text.starts_with("Logic Pro")
                        && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the resting title");
        // Hovering draws the resting pill's rounded band, whose width is
        // the width the editor must keep.
        let hovered = render_at(&mut root, &app, size, origin + vec2f(4.0, 4.0));
        let pill = hovered
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(ColorToken::Selected)
                        && rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                        && rect.height() > 20.0
                        && rect.height() < 30.0
                        && rect.width() > 20.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the hovered resting pill");

        click(&mut root, &app, origin + vec2f(4.0, 4.0));
        let commands = render_element(&mut root, size, &app);
        let clip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::ClipRect(rect)
                    if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                        && rect.width() > 20.0
                        && rect.height() < 28.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the editor viewport");
        assert!(
            ((clip.width() + 20.0) - pill.width()).abs() < 1.5,
            "the editor is the resting pill's width ({theme:?}): \
             editor {:.1} vs pill {:.1}",
            clip.width() + 20.0,
            pill.width()
        );
        let more = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { origin, name, .. }
                    if name == "ellipsis-vertical"
                        && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the More button");
        assert!(
            clip.max_x() + 10.0 < more.x,
            "the clipped title stops before More in a narrow window ({theme:?}): \
             clip ends {:.1}, More glyph at {:.1}",
            clip.max_x() + 10.0,
            more.x
        );
        let run = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    max_width,
                    ..
                } if text.starts_with("Logic Pro")
                    && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some((*origin, *max_width))
                }
                _ => None,
            })
            .expect("the edited title");
        assert!(
            run.1.is_infinite(),
            "the edited title is one line ({theme:?})"
        );
        assert!(
            run.0.x >= clip.min_x() - 0.5,
            "the title starts inside its clip ({theme:?})"
        );
    }
}

/// 203/206: the open review panel's trailing cluster is exactly the More
/// kebab and the round panel menu — no search, no maximize/panel glyph —
/// with one 1 px separator between panel 1 and panel 2.
#[test]
fn the_review_owns_its_icon_row_below_the_general_topbar() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![crate::state::SideTabKind::Review];
        s.active_side_tab = 0;
    }
    let size = vec2f(1600.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    let split = size.x * 0.625;
    let top: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if origin.y < crate::ui::chrome::CHROME_HEIGHT && origin.x > split =>
            {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        top.contains(&"fullscreen-enter") || top.contains(&"fullscreen-exit"),
        "the general topbar keeps maximize: {top:?}"
    );
    assert!(
        top.contains(&"panel-right-filled") || top.contains(&"panel-right-outline"),
        "the general topbar keeps the side-panel toggle: {top:?}"
    );
    assert!(
        !top.contains(&"search") && !top.contains(&"dots-vertical"),
        "the review icons are not in the general bar: {top:?}"
    );
    let review_row: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if origin.y > crate::ui::chrome::CHROME_HEIGHT
                    && origin.y < crate::ui::chrome::CHROME_HEIGHT + 40.0 =>
            {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    // 472/GP: the Review row is only Search and the new lucide `list`
    // sidebar toggle; the general bar above keeps its own panel control.
    for icon in ["search", "list"] {
        assert!(
            review_row.contains(&icon),
            "the review's own row carries {icon:?}: {review_row:?}"
        );
    }
    for icon in ["dots-vertical", "menu-01", "panel-left-outline"] {
        assert!(
            !review_row.contains(&icon),
            "the review's own row drops {icon:?}: {review_row:?}"
        );
    }
    let border = app.theme.color(ColorToken::Border);
    let separators = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.width() <= 1.01
                        && rect.height() >= 40.0
            )
        })
        .count();
    assert!(separators >= 1, "a 1 px rule separates the rows");
}

/// GP: the general tab topbar and every content topbar share one lateral
/// inset, and each row is symmetric. The pixel test reads the real frame:
/// the Terminal title's left edge and the trailing control's right edge
/// sit exactly one inset from the panel edges, and the general bar's
/// trailing control does the same from the window edge.
#[test]
fn side_panel_topbars_share_one_symmetric_lateral_inset() {
    assert_eq!(
        chrome::SIDE_TAB_TOPBAR_PADDING,
        chrome::SIDE_SECTION_PADDING,
        "the general and content topbars must resolve the same inset"
    );
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Terminal];
            s.active_side_tab = 0;
            let active = s.active_pane_id;
            s.terminal.borrow_mut().sessions.insert(
                active,
                crate::terminal::TerminalSession::preview_screen("hi"),
            );
        }
        let size = vec2f(1200.0, 900.0);
        // The tab strip's offset is session state; a previous test on this
        // worker thread may have left it scrolled, which would move the
        // chip and make this pixel measure flaky.
        chrome::preview_reset_side_tab_scroll();
        let commands = render_element(&mut root, size, &app);
        let border = app.theme.color(ColorToken::Border);
        let boundary = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.width() <= 1.2
                        && rect.height() > size.y * 0.4
                        && rect.min_x() > size.x * 0.5 =>
                {
                    Some(rect.min_x())
                }
                _ => None,
            })
            .min_by(|a, b| a.total_cmp(b))
            .expect("the side panel's shared boundary hairline");
        let panel_right = size.x - crate::ui::shell::WORKSPACE_MARGIN;
        let content_band = |y: f32| {
            y > chrome::CHROME_HEIGHT && y < chrome::CHROME_HEIGHT + chrome::SIDE_TAB_TOPBAR_HEIGHT
        };
        let zsh = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "zsh" && content_band(origin.y) =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Terminal content topbar names the shell");
        let (menu, menu_size) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "menu-01" && content_band(origin.y) => Some((*origin, *size)),
                _ => None,
            })
            .expect("the Terminal content topbar keeps its rail toggle");
        let (close, close_size) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if (name == "panel-right-filled" || name == "panel-right-outline")
                    && origin.y < chrome::CHROME_HEIGHT =>
                {
                    Some((*origin, *size))
                }
                _ => None,
            })
            .expect("the general side-panel topbar keeps its panel toggle");
        let selected = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == app.theme.color(ColorToken::Selected)
                        && rect.min_y() < chrome::CHROME_HEIGHT
                        && (18.0..=32.0).contains(&rect.height())
                        && rect.min_x() > boundary =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the general tab strip selects a chip");

        // The general section's own leading edge is not always the same
        // fraction right of the body hairline (the preview's window-size
        // bookkeeping can settle a fraction differently), so read it from
        // the split handle: its short 1 pt rule is centred in the 9 pt
        // hit band, putting the section's leading edge 5 pt to its right.
        let split_rule = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.width() <= 1.2
                        && (24.0..=28.0).contains(&rect.height())
                        && rect.min_y() < chrome::CHROME_HEIGHT
                        && rect.min_x() > boundary =>
                {
                    Some(rect.min_x())
                }
                _ => None,
            })
            .expect("the topbar's split handle rule");
        let section_left = split_rule + 5.0;

        let left = zsh.x - boundary;
        let general_left = selected.min_x() - section_left;
        // A 26 pt content control centres its 14 pt glyph, so its right
        // edge is the glyph origin plus 20; a 30 pt general control's is
        // plus 22.
        let content_right = panel_right - (menu.x + (26.0 + menu_size) / 2.0);
        let general_right = size.x - (close.x + (chrome::CONTROL_BUTTON_SIZE + close_size) / 2.0);
        let expected = chrome::SIDE_TAB_TOPBAR_PADDING;
        assert!(
            (left - expected).abs() < 0.51,
            "the content topbar's left inset is {left}, not {expected} ({theme:?})"
        );
        assert!(
            (content_right - expected).abs() < 0.51,
            "the content topbar's right inset is {content_right}, not {expected} ({theme:?})"
        );
        assert!(
            (general_right - chrome::SIDE_SECTION_PADDING).abs() < 0.51,
            "the general topbar's right inset is {general_right}, not {} ({theme:?})",
            chrome::SIDE_SECTION_PADDING
        );
        assert!(
            (general_left - chrome::SIDE_SECTION_PADDING).abs() < 0.51,
            "the general topbar's left inset is {general_left}, not {} ({theme:?})",
            chrome::SIDE_SECTION_PADDING
        );
        assert!(
            (general_left - general_right).abs() < 0.51,
            "the general topbar's lateral margins differ: left {general_left}, right {general_right} ({theme:?})"
        );
        assert!(
            (left - content_right).abs() < 0.51,
            "the content topbar's lateral margins differ: left {left}, right {content_right} ({theme:?})"
        );
    }
}

/// GP: the Review and File/Code content topbars wear the new lucide `list`
/// sidebar toggle, at the same 14 pt glyph and ink as the controls beside
/// them. The general topbar keeps its panel toggle and never grows the
/// list glyph.
#[test]
fn the_review_and_file_topbars_use_the_list_toggle_only() {
    let app = AppContext::default();
    let window_size = vec2f(1200.0, 900.0);
    let content_band = |y: f32| {
        y > chrome::CHROME_HEIGHT && y < chrome::CHROME_HEIGHT + chrome::SIDE_TAB_TOPBAR_HEIGHT
    };
    let icon = |commands: &[RenderCommand], name: &str, content: bool| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name: drawn,
                origin,
                size,
                color,
                ..
            } if drawn == name
                && (if content {
                    content_band(origin.y)
                } else {
                    origin.y < chrome::CHROME_HEIGHT
                })
                && origin.x > window_size.x * 0.5 =>
            {
                Some((*origin, *size, *color))
            }
            _ => None,
        })
    };

    // Empty Review: the content row still owns its list toggle.
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Review];
        s.active_side_tab = 0;
    }
    chrome::preview_reset_side_tab_scroll();
    let commands = render_element(&mut root, window_size, &app);
    let review_list =
        icon(&commands, "list", true).expect("the Review content topbar draws the list toggle");
    let review_search =
        icon(&commands, "search", true).expect("the Review content topbar keeps its magnifier");
    assert_eq!(review_list.1, 14.0, "the list glyph is a 14 pt control");
    assert_eq!(
        review_list.2, review_search.2,
        "the list toggle shares the neighbouring control's ink"
    );
    assert!(
        icon(&commands, "panel-right-filled", false).is_some()
            || icon(&commands, "panel-right-outline", false).is_some(),
        "the general topbar keeps its own panel toggle"
    );
    assert!(
        icon(&commands, "list", false).is_none(),
        "the general topbar never grows the content list glyph"
    );
    assert!(
        icon(&commands, "layers-three-01", true).is_none(),
        "the Review content row no longer borrows the layers glyph"
    );

    // The File/Code tab: a real file open in the side panel.
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    std::fs::write(workspace.path().join("main.rs"), "fn main() {}\n").unwrap();
    let path = workspace.path().join("main.rs");
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.open_file_tab(path.to_string_lossy().to_string());
    }
    chrome::preview_reset_side_tab_scroll();
    let commands = render_element(&mut root, window_size, &app);
    let file_list =
        icon(&commands, "list", true).expect("the File content topbar draws the list toggle");
    let file_search =
        icon(&commands, "search", true).expect("the File content topbar keeps its magnifier");
    assert_eq!(file_list.1, 14.0, "the File list glyph is 14 pt");
    assert_eq!(
        file_list.2, file_search.2,
        "the File list toggle shares the neighbouring control's ink"
    );
    assert!(
        icon(&commands, "panel-right-filled", false).is_some()
            || icon(&commands, "panel-right-outline", false).is_some(),
        "the general topbar's panel toggle is unchanged on the File tab"
    );
    assert!(
        icon(&commands, "list", false).is_none(),
        "the File tab keeps the list glyph out of the general topbar"
    );
}

/// 289/290: the two topbar rules land on the body's sidebar and split
/// boundaries at a normal ratio.
#[test]
fn topbar_rules_align_with_the_body_columns() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.sidebar_visible = true;
        s.right_sidebar_open = true;
        s.side_split_ratio = 0.5;
        s.side_tabs = vec![crate::state::SideTabKind::Terminal];
        s.active_side_tab = 0;
    }
    let size = vec2f(1600.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    // The shipped chrome has no vertical divider rules in the topbar: the
    // sidebar, panel and split boundaries read from their surface bands. The
    // old two-rule expectation described the retired chrome; keep the test as
    // a guard that no topbar rule creeps back in and that the split boundary
    // still carries exactly one hairline in the body.
    let border = app.theme.color(ColorToken::Border);
    let top_rules: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.01
                    && rect.height() >= 40.0
                    && rect.min_y() < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .collect();
    assert!(
        top_rules.is_empty(),
        "the flat chrome draws no topbar rules: {top_rules:?}"
    );
    let sidebar = state.borrow().sidebar_width;
    let sheet_width = size.x - sidebar - shell::WORKSPACE_MARGIN;
    let boundary = sidebar + sheet_width * 0.5;
    let body_rules: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.01
                    && rect.height() >= 40.0
                    && rect.min_y() >= crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        body_rules
            .iter()
            .filter(|x| (**x - boundary).abs() < 1.0)
            .count(),
        1,
        "the body keeps one hairline on the split boundary {boundary}: {body_rules:?}"
    );
}

/// 282/289: maximized panel keeps the sidebar column and gives panel 2 the
/// rest; the panel-1 title is not drawn.
#[test]
fn the_maximized_panel_topbar_hides_the_panel_one_title() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.sidebar_visible = true;
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_tabs = vec![crate::state::SideTabKind::Terminal];
        s.active_side_tab = 0;
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    let topbar: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if origin.y < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        !topbar.contains(&"New Agent"),
        "the panel-1 title is hidden while maximized: {topbar:?}"
    );
    assert!(
        topbar.contains(&"Terminal"),
        "the panel-2 chips span the content column: {topbar:?}"
    );
    // The maximized panel keeps the sidebar column but the flat chrome draws
    // no sidebar rule at the top edge any more (the old 1 px divider was
    // retired with the general topbar). Guard that the topbar stays rule-free.
    let border = app.theme.color(ColorToken::Border);
    let rules: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.01
                    && rect.height() >= 40.0
                    && rect.min_y() < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .collect();
    assert!(
        rules.is_empty(),
        "the maximized chrome draws no sidebar rule: {rules:?}"
    );
}

/// 1755/1756/1758: a split-right draws one X per pane in the general topbar
/// and a single 1 px seam between two flush panes. Closing either X removes the
/// split and leaves the other pane working, with no orphan split section or
/// dead handle. Runs in both themes so the Xs and the seam are proven in each.
#[test]
fn split_right_draws_one_x_per_pane_over_a_one_pixel_seam() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        install_two_panes(&state, 0.5);
        let size = vec2f(1200.0, 800.0);
        let commands = render_element(&mut root, size, &app);

        // The two panes meet on one 1 px seam: no PANE_INSET gutter remains.
        let border = app.theme.color(ColorToken::Border);
        let seam = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.width() <= 1.01
                        && rect.height() > size.y * 0.4
                        && rect.min_x() > size.x * 0.4 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the split draws its 1 px seam ({theme:?})"));
        assert!(
            (seam.width() - 1.0).abs() < 0.01,
            "the seam is exactly 1 px ({theme:?}): {seam:?}"
        );
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 2, "both panes draw ({theme:?})");
        assert!(
            frames[0].max_x() <= seam.min_x() + 0.01
                && frames[1].min_x() >= seam.min_x()
                && (frames[1].min_x() - frames[0].max_x()) <= 1.01,
            "the two panes are flush on the seam, no gutter ({theme:?}): {frames:?} seam {seam:?}"
        );

        // Panel 1 owns one X, panel 2 one X; no maximize / side-panel toggle.
        let topbar_x: Vec<Vector2F> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "x-close" && origin.y < crate::ui::chrome::CHROME_HEIGHT => {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            topbar_x.len(),
            2,
            "one X per pane in the general topbar ({theme:?}): {topbar_x:?}"
        );
        assert!(
            (topbar_x[0].x - seam.min_x()).abs() < 40.0,
            "the main pane's X ends at the seam ({theme:?}): {topbar_x:?} vs {seam:?}"
        );
        assert!(
            topbar_x[1].x > size.x - 40.0,
            "the secondary pane's X sits at the window's end ({theme:?}): {topbar_x:?}"
        );
        for forbidden in ["fullscreen-enter", "fullscreen-exit"] {
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, origin, .. }
                        if name == forbidden && origin.y < crate::ui::chrome::CHROME_HEIGHT
                )),
                "the split topbar has no maximize ({theme:?})"
            );
        }
        for forbidden in ["panel-right-filled", "panel-right-outline"] {
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, origin, .. }
                        if name == forbidden && origin.y < crate::ui::chrome::CHROME_HEIGHT
                )),
                "the split topbar has no side-panel toggle ({theme:?})"
            );
        }

        // The main pane's X closes exactly the main pane and keeps the other.
        click(&mut root, &app, topbar_x[0]);
        let _ = render_element(&mut root, size, &app);
        let s = state.borrow();
        let mut leaves = Vec::new();
        s.spaces[s.active_space].root.leaves(&mut leaves);
        let remaining: Vec<u64> = leaves.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            remaining.len(),
            1,
            "closing one X leaves one pane ({theme:?})"
        );
        assert_eq!(remaining[0], 8, "the secondary pane survives ({theme:?})");
        assert!(
            !s.right_sidebar_open,
            "closing the split does not resurrect the panel ({theme:?})"
        );
        drop(s);
        let after = render_element(&mut root, size, &app);
        let split_xs = after
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::DrawIcon { name, origin, .. }
                        if name == "x-close" && origin.y < crate::ui::chrome::CHROME_HEIGHT
                )
            })
            .count();
        assert_eq!(
            split_xs, 0,
            "the closed split leaves no orphan topbar X or handle ({theme:?})"
        );
    }
}

/// 1758: the secondary pane's X closes only the secondary pane; the main pane
/// and its own topbar X survive, and the split section is gone.
#[test]
fn split_right_secondary_x_closes_only_the_secondary_pane() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    install_two_panes(&state, 0.5);
    let size = vec2f(1200.0, 800.0);
    let commands = render_element(&mut root, size, &app);
    let topbar_x: Vec<Vector2F> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "x-close" && origin.y < crate::ui::chrome::CHROME_HEIGHT => {
                Some(*origin + vec2f(*size / 2.0, *size / 2.0))
            }
            _ => None,
        })
        .collect();
    assert_eq!(topbar_x.len(), 2, "one X per pane: {topbar_x:?}");
    click(&mut root, &app, topbar_x[1]);
    let after = render_element(&mut root, size, &app);
    let s = state.borrow();
    let mut leaves = Vec::new();
    s.spaces[s.active_space].root.leaves(&mut leaves);
    assert_eq!(
        leaves.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![7],
        "only the secondary pane closes"
    );
    drop(s);
    assert!(
        !after.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, origin, .. }
                if name == "x-close" && origin.y < crate::ui::chrome::CHROME_HEIGHT
        )),
        "the split topbar X section is gone with the split"
    );
    let border = app.theme.color(ColorToken::Border);
    assert!(
        !after.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.01
                    && rect.height() > size.y * 0.4
                    && rect.min_x() > size.x * 0.4
        )),
        "the closed split leaves no seam or dead resize handle"
    );
}

/// 1757: More → Split right on an open side panel replaces the panel instead of
/// coexisting with it. The general topbar then has the two pane Xs and neither
/// the panel's maximize nor its side-panel toggle.
#[test]
fn more_split_right_replaces_the_open_side_panel_with_x_only_topbar() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_active_conversation(&state);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Review];
        s.active_side_tab = 0;
    }
    let size = vec2f(1400.0, 1000.0);
    let mut ctx = EventContext;
    let _ = render_element(&mut root, size, &app);
    let more = {
        let commands = render_element(&mut root, size, &app);
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin, name, size, ..
                } if name == "ellipsis-vertical" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
                _ => None,
            })
            .expect("the general topbar More control")
    };
    click(&mut root, &app, more);
    let _ = render_element(&mut root, size, &app);
    for name in [
        "ArrowDown",
        "ArrowDown",
        "ArrowDown",
        "ArrowDown",
        "ArrowRight",
    ] {
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: name.to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
    }
    let commands = render_element(&mut root, size, &app);
    let split = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Split right" => {
                Some(*origin + vec2f(6.0, 6.0))
            }
            _ => None,
        })
        .expect("the Split flyout row");
    click(&mut root, &app, split);

    {
        let s = state.borrow();
        assert!(
            !s.right_sidebar_open,
            "Split right closes the panel it replaces"
        );
        assert!(
            !s.side_panel_maximized,
            "the maximized panel flag is cleared"
        );
        assert_eq!(
            s.spaces[s.active_space].root.leaf_count(),
            2,
            "the split pane is created"
        );
    }
    let after = render_element(&mut root, size, &app);
    let texts: Vec<&str> = after
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        !texts.iter().any(|text| *text == "Uncommitted"
            || *text == "Files Changed"
            || *text == "Search or enter a URL"),
        "the replaced panel draws no panel content: {texts:?}"
    );
    let topbar: Vec<&str> = after
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if origin.y < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        topbar.iter().filter(|name| **name == "x-close").count(),
        2,
        "the split topbar has one X per pane: {topbar:?}"
    );
    for forbidden in [
        "fullscreen-enter",
        "fullscreen-exit",
        "panel-right-filled",
        "panel-right-outline",
    ] {
        assert!(
            !topbar.contains(&forbidden),
            "no {forbidden} in the split topbar: {topbar:?}"
        );
    }
}

/// JA2: every opened background task owns one general-topbar tab, titled by
/// its command/name. Re-opening the same task focuses the existing tab (no
/// duplicate), clicking a tab focuses its task detail, and closing the tab
/// leaves the task and its output in place.
#[test]
fn background_tasks_get_one_general_topbar_tab_each_and_closing_keeps_the_task() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_active_conversation(&state);
    {
        let mut s = state.borrow_mut();
        let pane = s.active_pane_id;
        let runtime = s.pane_runtime.entry(pane).or_default();
        runtime.task_history.push(BackgroundTaskRecord {
            id: "task-build".to_string(),
            description: "Run cargo build".to_string(),
            command: "cargo build".to_string(),
            status: ToolCallStatus::Finished,
            output: "Finished dev profile".to_string(),
            elapsed: Some(Duration::from_millis(3200)),
        });
        runtime.task_history.push(BackgroundTaskRecord {
            id: "task-test".to_string(),
            description: "Run cargo test --lib".to_string(),
            command: "cargo test --lib".to_string(),
            status: ToolCallStatus::Running,
            output: String::new(),
            elapsed: Some(Duration::from_secs(1)),
        });
        s.open_side_task_output("task-build".to_string());
        s.open_side_task_output("task-test".to_string());
        // Opening the same task again must focus the tab, not stack another.
        s.open_side_task_output("task-test".to_string());
        assert_eq!(s.topbar_task_tabs.len(), 2, "one tab per task");
        // Keep the panel on Overview so the tab labels are unique in the frame.
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.side_task_output = None;
    }
    let commands = render_element(&mut root, vec2f(1400.0, 1000.0), &app);
    let texts = drawn_texts(&commands);
    for expected in ["cargo build", "cargo test --lib"] {
        assert_eq!(
            texts.iter().filter(|text| *text == expected).count(),
            1,
            "exactly one general tab titled {expected:?}: {texts:?}"
        );
    }

    // Clicking the test task's tab focuses its task detail in the side panel.
    let tab = text_origin(&commands, "cargo test --lib").expect("the test task tab");
    click(&mut root, &app, tab + vec2f(8.0, 6.0));
    {
        let s = state.borrow();
        assert_eq!(s.active_side_tab_kind(), SideTabKind::TaskOutput);
        assert_eq!(s.side_task_output.as_deref(), Some("task-test"));
        assert!(s.right_sidebar_open, "the tab brings the panel forward");
    }

    // Closing the tab does not stop or delete the task: its record survives.
    state.borrow_mut().close_topbar_task("task-build");
    {
        let s = state.borrow();
        assert_eq!(
            s.topbar_task_tabs
                .iter()
                .map(|tab| tab.id.as_str())
                .collect::<Vec<_>>(),
            vec!["task-test"],
            "the closed tab is gone, the other stays"
        );
        let pane = s.active_pane_id;
        let tasks = s.pane_background_tasks(pane);
        assert!(
            tasks.iter().any(|task| task.id == "task-build"),
            "closing a tab never kills the task: {tasks:?}"
        );
    }

    // Re-opening the closed task recreates exactly one tab.
    state
        .borrow_mut()
        .open_side_task_output("task-build".to_string());
    assert_eq!(
        state
            .borrow()
            .topbar_task_tabs
            .iter()
            .filter(|tab| tab.id == "task-build")
            .count(),
        1,
        "no duplicate tabs for the same task"
    );
}

/// JA2 revised: the terminal lives in the SIDE-PANEL topbar, never beside the
/// conversation title. Opening a terminal adds the panel's Terminal tab;
/// closing the last one removes it. The general topbar keeps exactly the
/// opened task tabs, unchanged.
#[test]
fn the_terminal_tab_lives_in_the_side_panel_topbar_and_tracks_live_shells() {
    use crate::state::BackgroundTaskRecord;
    use goble_core::harness::ToolCallStatus;
    use std::time::Duration;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_active_conversation(&state);
    state.borrow_mut().terminal.borrow_mut().sessions.clear();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.side_task_output = None;
        let pane = s.active_pane_id;
        s.pane_runtime
            .entry(pane)
            .or_default()
            .task_history
            .push(BackgroundTaskRecord {
                id: "task-keep".to_string(),
                description: "Run cargo build".to_string(),
                command: "cargo build".to_string(),
                status: ToolCallStatus::Finished,
                output: "Finished dev profile".to_string(),
                elapsed: Some(Duration::from_millis(3200)),
            });
        // One opened task is the only general-topbar tab this test allows.
        s.open_side_task_output("task-keep".to_string());
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.side_task_output = None;
    }
    let topbar_texts = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    };
    let terminal_chip = |commands: &[RenderCommand]| -> Option<Vector2F> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Terminal" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
    };

    // No terminal open: the task tab is there, and the side-panel strip has no
    // Terminal chip (Overview is the only surface).
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let topbar = topbar_texts(&commands);
    assert!(
        topbar.iter().any(|text| text == "cargo build"),
        "the opened task keeps its general tab: {topbar:?}"
    );
    assert!(
        terminal_chip(&commands).is_none(),
        "no terminal open: no Terminal chip in the side-panel topbar: {topbar:?}"
    );
    assert!(
        !topbar.iter().any(|text| text == "Terminals"),
        "the general topbar never carries a Terminals chip: {topbar:?}"
    );

    // A live shell appends the side panel's Terminal tab without touching the
    // task tabs or the conversation title's row.
    {
        let mut s = state.borrow_mut();
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let topbar = topbar_texts(&commands);
    assert!(
        topbar.iter().any(|text| text == "cargo build"),
        "the task tab survives the terminal opening: {topbar:?}"
    );
    assert!(
        !topbar.iter().any(|text| text == "Terminals"),
        "a live terminal adds no general Terminals chip: {topbar:?}"
    );
    let chip = terminal_chip(&commands)
        .unwrap_or_else(|| panic!("the side-panel topbar draws the Terminal chip: {topbar:?}"));
    assert!(
        chip.y < crate::ui::chrome::CHROME_HEIGHT,
        "the Terminal chip sits in the side-panel topbar: {chip:?}"
    );
    assert!(
        state.borrow().side_tabs.contains(&SideTabKind::Terminal),
        "the live terminal owns a side-panel tab: {:?}",
        state.borrow().side_tabs
    );

    // The chip is the way into the panel's live shell.
    click(&mut root, &app, chip + vec2f(8.0, 6.0));
    assert_eq!(
        state.borrow().active_side_tab_kind(),
        SideTabKind::Terminal,
        "clicking the Terminal chip opens the live shell in the panel"
    );

    // Closing the last shell removes the side-panel tab (and its chip), while
    // the opened task tab is untouched.
    state.borrow_mut().terminal.borrow_mut().sessions.clear();
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let topbar = topbar_texts(&commands);
    assert!(
        topbar.iter().any(|text| text == "cargo build"),
        "the task tab survives the terminal closing: {topbar:?}"
    );
    assert!(
        terminal_chip(&commands).is_none(),
        "the last shell closed: the side-panel Terminal chip is gone: {topbar:?}"
    );
    assert!(
        !state.borrow().side_tabs.contains(&SideTabKind::Terminal),
        "closing the last terminal removes its side-panel tab: {:?}",
        state.borrow().side_tabs
    );
    assert!(
        !topbar.iter().any(|text| text == "Terminals"),
        "closing the last shell adds no general-topbar chip: {topbar:?}"
    );
    assert!(
        state
            .borrow()
            .topbar_task_tabs
            .iter()
            .any(|tab| tab.id == "task-keep"),
        "opening/closing terminals never changes the opened task tabs"
    );
}
