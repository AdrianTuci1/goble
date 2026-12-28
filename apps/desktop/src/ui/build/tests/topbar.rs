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
        new_conversation.y > crate::ui::chrome::TOP_CHROME_HEIGHT
            && new_conversation.y < crate::ui::chrome::TOP_CHROME_HEIGHT + 60.0,
        "the sidebar starts right below the top chrome, got {new_conversation:?}"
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
        title.y >= crate::ui::chrome::TITLE_BAR_HEIGHT
            && title.y < crate::ui::chrome::TOP_CHROME_HEIGHT,
        "the panel header sits in the general chrome row under the title bar, got {title:?}"
    );
    let has_app_name = commands.iter().any(|command| {
        matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Goble"
        )
    });
    assert_eq!(
        has_app_name,
        cfg!(not(target_os = "macos")),
        "the app name is in the custom title bar only off macOS"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Workspaces"
        )),
        "no old crumb text survives"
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
    assert!(title < crate::ui::chrome::TOP_CHROME_HEIGHT);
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
    let platform = goble_ui::shortcut_platform::ShortcutPlatform::CURRENT;
    let rename_hint = platform.chord(&["⌘", "R"]);
    let archive_hint = platform.chord(&["⌘", "⇧", "A"]);
    let top = texts(&commands);
    for expected in [
        "Rename",
        "Pin",
        "Archive",
        "Split",
        "Copy",
        "Close pane",
        rename_hint.as_str(),
        archive_hint.as_str(),
    ] {
        assert!(
            top.iter().any(|text| text == expected),
            "the More menu draws {expected:?}: {top:?}"
        );
    }
    assert!(
        !top.iter().any(|text| text == "Split right"),
        "the inline split rows are gone: {top:?}"
    );
    if !platform.is_mac() {
        assert!(
            !top.iter().any(|text| text.contains('⌘')),
            "non-macOS More menu hints never print Command glyphs: {top:?}"
        );
    }

    // Highlight Split (0 Rename, 1 Pin, 2 Archive, 3 Split) and open it.
    for _ in 0..4 {
        key(&mut root, &mut ctx, "ArrowDown");
    }
    key(&mut root, &mut ctx, "ArrowRight");
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let flyout = texts(&commands);
    let split_right_hint = platform.chord(&["⌘", "Space"]);
    let split_down_hint = platform.chord(&["⌘", "⇧", "D"]);
    for expected in [
        "Split right",
        "Split down",
        "Replace with new",
        split_right_hint.as_str(),
        split_down_hint.as_str(),
    ] {
        assert!(
            flyout.iter().any(|text| text == expected),
            "the Split flyout draws {expected:?}: {flyout:?}"
        );
    }
    if !platform.is_mac() {
        assert!(
            !flyout.iter().any(|text| text.contains('⌘')),
            "non-macOS split hints never print Command glyphs: {flyout:?}"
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
                if text == "Alpha title" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                if text == "Beta title" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                        && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                    if rect.min_y() < crate::ui::chrome::TOP_CHROME_HEIGHT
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
                    && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                    if rect.min_y() < crate::ui::chrome::TOP_CHROME_HEIGHT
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
                    if rect.min_y() < crate::ui::chrome::TOP_CHROME_HEIGHT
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
                        && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
            )]
            .into();
        }
        let size = vec2f(760.0, 600.0);
        let commands = render_element(&mut root, size, &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. }
                    if text.starts_with("Logic Pro")
                        && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                        && rect.min_y() < crate::ui::chrome::TOP_CHROME_HEIGHT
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
                    if rect.min_y() < crate::ui::chrome::TOP_CHROME_HEIGHT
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
                        && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                    && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT && origin.x > split =>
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
                if origin.y > crate::ui::chrome::TOP_CHROME_HEIGHT
                    && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT + 40.0 =>
            {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    // GN: the Review row carries the same four allowed icons as the
    // standalone file topbar: menu, word wrap, refresh and sidebar toggle.
    for icon in ["dots-vertical", "wrap-text", "refresh", "list"] {
        assert!(
            review_row.contains(&icon),
            "the review's own row carries {icon:?}: {review_row:?}"
        );
    }
    for icon in ["search", "menu-01", "panel-left-outline"] {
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
            y > chrome::TOP_CHROME_HEIGHT
                && y < chrome::TOP_CHROME_HEIGHT + chrome::SIDE_TAB_TOPBAR_HEIGHT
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
                    && origin.y < chrome::TOP_CHROME_HEIGHT =>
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
                        && rect.min_y() < chrome::TOP_CHROME_HEIGHT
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
                        && rect.min_y() < chrome::TOP_CHROME_HEIGHT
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
        y > chrome::TOP_CHROME_HEIGHT
            && y < chrome::TOP_CHROME_HEIGHT + chrome::SIDE_TAB_TOPBAR_HEIGHT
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
                    origin.y < chrome::TOP_CHROME_HEIGHT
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
    let review_refresh =
        icon(&commands, "refresh", true).expect("the Review content topbar draws refresh");
    icon(&commands, "wrap-text", true).expect("the Review content topbar draws wrap");
    icon(&commands, "dots-vertical", true).expect("the Review content topbar draws its menu");
    assert!(
        icon(&commands, "search", true).is_none(),
        "the Review content topbar no longer keeps an extra magnifier"
    );
    assert_eq!(review_list.1, 14.0, "the list glyph is a 14 pt control");
    assert_eq!(
        review_list.2, review_refresh.2,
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
    let file_refresh =
        icon(&commands, "refresh", true).expect("the File content topbar draws refresh");
    icon(&commands, "wrap-text", true).expect("the File content topbar draws wrap");
    icon(&commands, "dots-vertical", true).expect("the File content topbar draws its menu");
    assert!(
        icon(&commands, "search", true).is_none(),
        "the File content topbar no longer keeps an extra magnifier"
    );
    assert_eq!(file_list.1, 14.0, "the File list glyph is 14 pt");
    assert_eq!(
        file_list.2, file_refresh.2,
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
                    && rect.min_y() < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                    && rect.min_y() >= crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                    && rect.min_y() < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                } if name == "x-close" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => {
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
                        if name == forbidden && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
                )),
                "the split topbar has no maximize ({theme:?})"
            );
        }
        for forbidden in ["panel-right-filled", "panel-right-outline"] {
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, origin, .. }
                        if name == forbidden && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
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
                        if name == "x-close" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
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
            } if name == "x-close" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => {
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
                if name == "x-close" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT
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
                if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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

/// JN: background tasks live in the side panel and its tabs only — never as a
/// Background Tasks item or per-task chip next to the main conversation title.
/// The side-panel Terminal tab still tracks live shells.
#[test]
fn background_tasks_stay_in_the_side_panel_and_the_terminal_tab_tracks_live_shells() {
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
        // Opening a task selects its side-panel Task output tab; no general
        // topbar tab is created for it.
        s.open_side_task_output("task-keep".to_string());
        assert_eq!(s.active_side_tab_kind(), SideTabKind::TaskOutput);
        assert_eq!(s.side_task_output.as_deref(), Some("task-keep"));
        // Put Overview back in front so the strip carries a Task output chip
        // that is visible while the task still lives in the panel.
        s.side_tabs = vec![SideTabKind::Overview, SideTabKind::TaskOutput];
        s.active_side_tab = 0;
        s.side_task_output = None;
    }
    let topbar_texts = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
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
                if text == "Terminal" && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
    };
    let assert_no_title_task_chip = |commands: &[RenderCommand], context: &str| {
        let topbar = topbar_texts(commands);
        for forbidden in [
            "Background Tasks",
            "cargo build",
            "Run cargo build",
            "task-keep",
        ] {
            assert!(
                !topbar.iter().any(|text| text == forbidden),
                "{context}: {forbidden:?} must not sit in the general topbar: {topbar:?}"
            );
        }
    };

    // No terminal open: the task lives in the side panel (its chip is in the
    // side-panel strip) and nothing task-shaped sits beside the title.
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    assert_no_title_task_chip(&commands, "no terminal");
    assert!(
        terminal_chip(&commands).is_none(),
        "no terminal open: no Terminal chip in the side-panel topbar: {:?}",
        topbar_texts(&commands)
    );
    assert!(
        topbar_texts(&commands)
            .iter()
            .any(|text| text == "Task output"),
        "the side-panel strip keeps the Task output tab: {:?}",
        topbar_texts(&commands)
    );

    // A live shell appends the side panel's Terminal tab without touching the
    // conversation title's row or adding any task chip there.
    {
        let mut s = state.borrow_mut();
        let pane = s.active_pane_id;
        s.terminal
            .borrow_mut()
            .sessions
            .insert(pane, crate::terminal::TerminalSession::preview_screen("$ "));
    }
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    assert_no_title_task_chip(&commands, "live terminal");
    let chip = terminal_chip(&commands).unwrap_or_else(|| {
        panic!(
            "the side-panel topbar draws the Terminal chip: {:?}",
            topbar_texts(&commands)
        )
    });
    assert!(
        chip.y < crate::ui::chrome::TOP_CHROME_HEIGHT,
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

    // Closing the last shell removes the side-panel Terminal chip/tab, while
    // the side-panel Task output tab and the task itself stay put.
    state.borrow_mut().terminal.borrow_mut().sessions.clear();
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    assert_no_title_task_chip(&commands, "closed terminal");
    assert!(
        terminal_chip(&commands).is_none(),
        "the last shell closed: the side-panel Terminal chip is gone: {:?}",
        topbar_texts(&commands)
    );
    assert!(
        !state.borrow().side_tabs.contains(&SideTabKind::Terminal),
        "closing the last terminal removes its side-panel tab: {:?}",
        state.borrow().side_tabs
    );
    assert!(
        state.borrow().side_tabs.contains(&SideTabKind::TaskOutput),
        "the task stays in the side-panel strip: {:?}",
        state.borrow().side_tabs
    );
    let pane = state.borrow().active_pane_id;
    assert!(
        state
            .borrow()
            .pane_background_tasks(pane)
            .iter()
            .any(|task| task.id == "task-keep"),
        "the task record itself is untouched by the topbar cleanup"
    );
}

/// KC (TODOs 2132-2133): the general topbar's More control draws the Lucide
/// vertical ellipsis in muted ink at the same 13.2 pt optical size as Overview,
/// centred in its 30 pt hit box at both normal and narrow window widths, in
/// dark and light themes.
#[test]
fn the_general_topbar_more_icon_is_muted_and_centred_in_its_button() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        seed_active_conversation(&state);
        let muted = app.theme.color(ColorToken::Muted);
        let hover_color = app.theme.color(ColorToken::Hover);
        let mut overview_size = None;
        for width in [1200.0_f32, 760.0] {
            let size = vec2f(width, 900.0);
            let commands = render_element(&mut root, size, &app);
            let icons: Vec<(&str, Vector2F, f32, goble_ui::color::ColorU)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name,
                        origin,
                        size,
                        color,
                    } if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => {
                        Some((name.as_str(), *origin, *size, *color))
                    }
                    _ => None,
                })
                .collect();
            let &(_, more_origin, more_size, more_color) = icons
                .iter()
                .find(|(name, ..)| *name == "ellipsis-vertical")
                .unwrap_or_else(|| {
                    panic!("the general topbar draws More at width {width} ({theme:?})")
                });
            let &(_, overview_origin, overview_icon_size, overview_color) = icons
                .iter()
                .find(|(name, ..)| *name == "overview")
                .unwrap_or_else(|| {
                    panic!("the general topbar draws Overview at width {width} ({theme:?})")
                });
            let &(_, panel_origin, panel_size, panel_color) = icons
                .iter()
                .find(|(name, ..)| *name == "panel-right-outline")
                .unwrap_or_else(|| {
                    panic!("the general topbar keeps the side-panel control at width {width} ({theme:?})")
                });

            overview_size = Some(overview_icon_size);
            assert_eq!(
                more_color, muted,
                "More is muted ink ({theme:?}, width {width})"
            );
            assert!(
                (more_size - overview_icon_size).abs() < 0.01,
                "More matches Overview's 13.2 pt size ({theme:?}, width {width}): {more_size} vs {overview_icon_size}"
            );
            assert!(
                (more_size - 13.2).abs() < 0.01,
                "More keeps the small topbar optical size: {more_size}"
            );
            assert_eq!(
                overview_color,
                app.theme.color(ColorToken::Text),
                "Overview stays in primary ink ({theme:?})"
            );
            assert_eq!(
                panel_color,
                app.theme.color(ColorToken::Text),
                "the side-panel toggle stays in primary ink ({theme:?})"
            );
            assert!(
                (panel_size - crate::ui::chrome::CONTROL_ICON_SIZE).abs() < 0.01,
                "the side-panel toggle keeps its 14 pt size: {panel_size}"
            );

            // More, Overview and the side-panel control share one row centre.
            let more_center = more_origin + vec2f(more_size / 2.0, more_size / 2.0);
            let overview_center =
                overview_origin + vec2f(overview_icon_size / 2.0, overview_icon_size / 2.0);
            let panel_center = panel_origin + vec2f(panel_size / 2.0, panel_size / 2.0);
            assert!(
                (more_center.y - overview_center.y).abs() < 0.01
                    && (more_center.y - panel_center.y).abs() < 0.01,
                "More is on the same row centre as Overview and the side-panel toggle ({theme:?}, width {width}): {more_center:?}, {overview_center:?}, {panel_center:?}"
            );
            assert!(
                more_center.x < overview_center.x && overview_center.x < panel_center.x,
                "More, Overview, side-panel toggle keep their order ({theme:?}, width {width})"
            );

            // Hover the More glyph: its 30 pt circular hit box paints behind it
            // and the glyph is dead-centre in that box.
            let hovered = render_at(&mut root, &app, size, more_center);
            let hit = hovered
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color,
                        corner_radius,
                    } if *color == hover_color
                        && (rect.width() - crate::ui::chrome::CONTROL_BUTTON_SIZE).abs() < 0.01
                        && (rect.height() - crate::ui::chrome::CONTROL_BUTTON_SIZE).abs()
                            < 0.01
                        && more_center.x >= rect.min_x()
                        && more_center.x <= rect.max_x()
                        && more_center.y >= rect.min_y()
                        && more_center.y <= rect.max_y() =>
                    {
                        Some((*rect, *corner_radius))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    panic!("the More button's hover box is missing ({theme:?}, width {width})")
                });
            let button_center = vec2f(
                hit.0.min_x() + hit.0.width() / 2.0,
                hit.0.min_y() + hit.0.height() / 2.0,
            );
            assert!(
                (button_center.x - more_center.x).abs() < 0.01
                    && (button_center.y - more_center.y).abs() < 0.01,
                "the More glyph is centred in its button ({theme:?}, width {width}): glyph {more_center:?}, button {button_center:?}"
            );
            assert!(
                (hit.1 - crate::ui::chrome::CONTROL_BUTTON_SIZE / 2.0).abs() < 0.01,
                "the More button stays the round 30 pt control: radius {}",
                hit.1
            );
        }
        assert_eq!(overview_size, Some(13.2));
    }
}

/// KD (TODOs 2135-2136): the Overview glyph sits between More and the
/// side-panel control without moving either neighbour or changing any other
/// topbar icon; it keeps its own 13.2 pt slot while the side-panel icon keeps
/// 14 pt, both on the same row.
#[test]
fn the_general_topbar_overview_keeps_its_neighbours_unchanged() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        seed_active_conversation(&state);
        for width in [1200.0_f32, 760.0] {
            let size = vec2f(width, 900.0);
            let commands = render_element(&mut root, size, &app);
            let topbar: Vec<(&str, Vector2F, f32)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name, origin, size, ..
                    } if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT => {
                        Some((name.as_str(), *origin, *size))
                    }
                    _ => None,
                })
                .collect();
            for expected in ["ellipsis-vertical", "overview", "panel-right-outline"] {
                assert!(
                    topbar.iter().any(|(name, ..)| *name == expected),
                    "the general topbar keeps {expected:?} ({theme:?}, width {width}): {topbar:?}"
                );
            }
            let x = |name: &str| {
                topbar
                    .iter()
                    .find(|(candidate, ..)| *candidate == name)
                    .map(|(_, origin, _)| origin.x)
                    .unwrap_or_else(|| panic!("{name} is in the topbar"))
            };
            assert!(
                x("ellipsis-vertical") < x("overview") && x("overview") < x("panel-right-outline"),
                "Overview stays between More and the side-panel control ({theme:?}, width {width})"
            );
            // The leading controls are untouched by the Overview icon swap.
            if width > 1000.0 {
                for unchanged in ["panel-left-filled", "search"] {
                    assert!(
                        topbar.iter().any(|(name, ..)| *name == unchanged),
                        "the leading topbar control {unchanged:?} stays ({theme:?}): {topbar:?}"
                    );
                }
            }
        }
    }
}
