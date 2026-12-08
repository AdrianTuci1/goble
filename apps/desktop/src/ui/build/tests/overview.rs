use super::helpers::*;
use super::*;

/// 639/640: with real side questions and real running tasks the Overview
/// shows both sections with their live counts and only the LAST four rows.
#[test]
fn overview_lists_real_side_questions_and_running_tasks_last_four() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let tasks = seed_overview_live(&state);
    assert_eq!(tasks.len(), 50, "the pane holds fifty running tasks");
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    for expected in [
        "Side Questions",
        "6",
        "Background Tasks",
        "50",
        "Side question 03",
        "Side question 04",
        "Side question 05",
        "Side question 06",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the Overview draws {expected:?}: {texts:?}"
        );
    }
    assert_eq!(
        texts.iter().filter(|text| *text == "Open").count(),
        1,
        "only the current side question is marked Open"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == "Side question 01" || text == "Side question 02"),
        "the section keeps the last four questions only: {texts:?}"
    );
    for task in &tasks[46..] {
        assert!(
            texts.iter().any(|text| text == task),
            "the last-four task {task:?} is drawn: {texts:?}"
        );
    }
    for task in &tasks[..46] {
        assert!(
            !texts.iter().any(|text| text == task),
            "the older task {task:?} is folded away: {texts:?}"
        );
    }
}

/// 1424: See all opens the section's full, scrollable page; Back returns
/// to the launcher with its last-four list intact. The state lives in app
/// state, so the page survives the per-frame rebuild.
#[test]
fn overview_see_all_opens_the_full_page_and_back_returns() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_overview_live(&state);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let see_all = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "See all" => {
                Some((*origin, *origin + vec2f(10.0, 5.0)))
            }
            _ => None,
        })
        .expect("the side-questions See all");
    // Click the first See all (the side questions) to prove the click
    // opens the full list; then open the 50-task section for the scroll
    // assertion, since six questions fit in the panel without scrolling.
    click(&mut root, &app, see_all.1);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Back"),
        "the full page offers a Back control: {texts:?}"
    );
    for question in [
        "Side question 01",
        "Side question 02",
        "Side question 03",
        "Side question 04",
        "Side question 05",
        "Side question 06",
    ] {
        assert!(
            texts.iter().any(|text| text == question),
            "the full page lists every side question ({question:?}): {texts:?}"
        );
    }
    {
        let mut s = state.borrow_mut();
        s.close_overview_section_page();
        s.open_overview_section_page("background-tasks");
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    assert!(
        drawn_texts(&commands)
            .iter()
            .any(|text| text == "Background Tasks"),
        "the fifty-task page is open"
    );
    // The page is scrollable: the wheel over its list moves its offset.
    {
        let mut ctx = EventContext;
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(820.0, 520.0),
            },
            &mut ctx,
            &app,
        );
        assert!(
            root.dispatch_event(
                &DispatchedEvent::Scroll {
                    delta: vec2f(0.0, -180.0),
                    precise: false,
                },
                &mut ctx,
                &app,
            ),
            "the full page owns the wheel"
        );
        assert!(
            state.borrow().overview_scroll.borrow().offset() > 0.0,
            "the full page really scrolled"
        );
    }
    // A second frame with no new click keeps the page open.
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    assert!(
        drawn_texts(&commands).iter().any(|text| text == "Back"),
        "the page persists across the frame rebuild"
    );
    let back = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Back" => {
                Some(*origin + vec2f(10.0, 5.0))
            }
            _ => None,
        })
        .expect("the page's Back control");
    click(&mut root, &app, back);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "See all"),
        "Back returns to the launcher and its See all control: {texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text == "Side question 01" || text == "Side question 02"),
        "the launcher keeps its folded last-four list: {texts:?}"
    );
}

/// 1424: Tab moves the Overview's keyboard focus to See all, Enter opens
/// the same full page, and Escape/Backspace returns.
#[test]
fn overview_see_all_opens_from_the_keyboard() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_overview_live(&state);
    state.borrow_mut().global_search_focused = false;
    let _ = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let mut ctx = EventContext;
    assert!(
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Tab".to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut ctx,
            &app,
        ),
        "Tab focuses the first See all control"
    );
    assert!(
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Enter".to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut ctx,
            &app,
        ),
        "Enter activates the focused See all"
    );
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    assert!(
        drawn_texts(&commands).iter().any(|text| text == "Back"),
        "the keyboard opened the section page"
    );
    let mut ctx = EventContext;
    assert!(
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: ModifiersState::none(),
            },
            &mut ctx,
            &app,
        ),
        "Escape is the page's Back"
    );
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    assert!(
        drawn_texts(&commands).iter().any(|text| text == "See all"),
        "Escape returned to the launcher"
    );
}

/// The Overview and the tasks rail both count the real files, show the
/// last four, and expand through See all. Both themes draw the same rows.
#[test]
fn artifacts_list_real_markdown_last_four_in_overview_and_rail() {
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
        let files: Vec<(String, String)> = (1..=6)
            .map(|index| {
                (
                    format!("artifact-{index:02}.md"),
                    format!("# Artifact {index:02}\n\nBody of document {index:02}.\n"),
                )
            })
            .collect();
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_str()))
            .collect();
        let (_chat_id, workspace) =
            seed_artifact_conversation(&state, &desktop, dir.path(), &files);
        assert_eq!(
            state.borrow().artifacts().len(),
            6,
            "all six real files are discovered"
        );
        assert_eq!(
            state.borrow().artifacts()[0].display_path,
            ".goble/artifact-06.md",
            "the newest row keeps the .goble-relative path"
        );

        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in [
            "Artifacts",
            "6",
            "Artifact 03",
            "Artifact 04",
            "Artifact 05",
            "Artifact 06",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the Overview draws {expected:?}: {texts:?}"
            );
        }
        for folded in ["Artifact 01", "Artifact 02"] {
            assert!(
                !texts.iter().any(|text| text == folded),
                "the Overview folds {folded:?} away: {texts:?}"
            );
        }
        assert!(
            texts.iter().any(|text| text == "See all"),
            "the folded Overview offers See all: {texts:?}"
        );

        let see_all = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "See all" => {
                    Some(*origin + vec2f(10.0, 5.0))
                }
                _ => None,
            })
            .expect("the Artifacts See all control");
        click(&mut root, &app, see_all);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in [
            "Back",
            "Artifact 01",
            "Artifact 02",
            "Artifact 03",
            "Artifact 04",
            "Artifact 05",
            "Artifact 06",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the Artifacts page draws {expected:?}: {texts:?}"
            );
        }
        let back = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Back" => {
                    Some(*origin + vec2f(10.0, 5.0))
                }
                _ => None,
            })
            .expect("the Artifacts page Back control");
        click(&mut root, &app, back);

        // The tasks rail is the third surface: same count and last-four
        // rule; its See all opens the same full page.
        {
            let mut s = state.borrow_mut();
            s.side_tabs = vec![SideTabKind::TaskOutput];
            s.active_side_tab = 0;
            s.side_rail_open = true;
            let active = s.active_pane_id;
            s.terminal.borrow_mut().sessions.insert(
                active,
                crate::terminal::TerminalSession::preview_screen("hi"),
            );
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in ["Artifacts", "6", "Artifact 03", "Artifact 06", "See all"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the tasks rail draws {expected:?}: {texts:?}"
            );
        }
        for folded in ["Artifact 01", "Artifact 02"] {
            assert!(
                !texts.iter().any(|text| text == folded),
                "the tasks rail keeps the last four only, without {folded:?}: {texts:?}"
            );
        }
        let rail_see_all = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "See all" => {
                    Some(*origin + vec2f(10.0, 5.0))
                }
                _ => None,
            })
            .expect("the rail's Artifacts See all control");
        click(&mut root, &app, rail_see_all);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in ["Back", "Artifact 01", "Artifact 02", "Artifact 06"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the tasks rail's See all opens the full page and draws {expected:?}: {texts:?}"
            );
        }
        let _ = workspace;
    }
}

/// 1166/1167: a plan tool call is listed in the side panel's Artifacts
/// section as well as drawn as its own chat card. The shipped plan card is the
/// compact title/description surface (its steps are no longer painted as body
/// rows), so the card's evidence is its title; the row keeps the progress mark.
#[test]
fn a_plan_is_listed_in_the_side_panel_artifacts_section_and_drawn_as_a_card() {
    let mut app = AppContext::default();
    let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
    let (chat_id, _workspace) = seed_artifact_conversation(
        &state,
        &desktop,
        dir.path(),
        &[("notes.md", "# Release notes\n\nThe document body.\n")],
    );
    let store = desktop.store_clone();
    let calls = serde_json::json!([{
        "id": "plan-1",
        "name": "update_plan",
        "arguments": {
            "explanation": "Ship the plan card",
            "plan": [
                { "step": "Record the plan", "status": "completed" },
                { "step": "Render the card", "status": "in_progress" },
                { "step": "Add tests", "status": "pending" }
            ]
        },
        "status": "finished"
    }])
    .to_string();
    store
        .insert_chat_message(
            "plan-assistant",
            &chat_id,
            "assistant",
            "working",
            Some(&calls),
            &chrono::Utc::now().to_rfc3339(),
        )
        .expect("plan row");
    state.borrow_mut().refresh_messages(&desktop);

    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    for expected in [
        // The compact card in the chat draws its title; the steps live in the
        // artifact, not as body rows on the card.
        "Ship the plan card",
        // The Artifacts row's own progress suffix and the document.
        "1/3",
        "Release notes",
    ] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "the side panel and chat draw {expected:?}: {texts:?}"
        );
    }
}

/// Clicking an artifact opens the side panel's file tab and draws the file
/// through the Markdown renderer: headings, lists, code, tables, links and
/// blockquotes keep their shape instead of the source text.
#[test]
fn opening_an_artifact_renders_formatted_markdown() {
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
        let markdown = "# Formatted Guide\n\n\
            Intro paragraph with **bold** text.\n\n\
            ## Checklist\n\n- alpha\n- beta\n\n\
            ```rust\nfn main() {}\n```\n\n\
            | Name | Value |\n| --- | --- |\n| rows | 2 |\n\n\
            > quoted line\n\n\
            [Goble](https://goble.dev)\n";
        let (_chat_id, workspace) =
            seed_artifact_conversation(&state, &desktop, dir.path(), &[("guide.md", markdown)]);
        let path = workspace.join(".goble").join("guide.md");
        state
            .borrow_mut()
            .open_artifact(path.to_string_lossy().into_owned());
        {
            let s = state.borrow();
            assert!(
                s.side_file_formatted,
                "the tab is the formatted artifact view"
            );
            assert!(
                s.side_tabs.contains(&SideTabKind::FileTab),
                "the artifact opens in the side panel's file tab"
            );
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        // Highlighted code arrives as syntax runs, so the formatter's
        // own tokens are the evidence that the block was parsed rather
        // than printed as source.
        for expected in [
            "Formatted Guide",
            "Checklist",
            "alpha",
            "rust",
            "fn",
            "main",
            "{",
            "}",
            "rows",
            "quoted line",
            "Goble",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the formatted artifact draws {expected:?}: {texts:?}"
            );
        }
        for raw in ["# Formatted Guide", "## Checklist", "- alpha"] {
            assert!(
                !texts.iter().any(|text| text == raw),
                "the artifact is not drawn as raw Markdown ({raw:?}): {texts:?}"
            );
        }
    }
}

/// 910/911: search groups by section titles only, with no Commands or
/// Actions section, and a section-name query keeps its heading.
#[test]
fn overview_search_has_section_groups_and_no_commands() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.global_search_query = "report".to_string();
        s.global_search_searched = true;
        s.global_search_rows = vec![crate::ui::SearchRow {
            path: "/tmp/work/report.md".to_string(),
            name: "report.md".to_string(),
            line: None,
            text: "report.md".to_string(),
        }];
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    for expected in ["Documents", "report.md", "/tmp/work/report.md"] {
        assert!(
            texts.iter().any(|text| text == expected),
            "search draws {expected:?}: {texts:?}"
        );
    }
    for absent in ["Commands", "Actions"] {
        assert!(
            !texts.iter().any(|text| text == absent),
            "search has no {absent:?} section: {texts:?}"
        );
    }

    state.borrow_mut().global_search_query = "documents".to_string();
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    assert!(texts.iter().any(|text| text == "Documents"));
    assert!(texts.iter().any(|text| text == "report.md"));

    state.borrow_mut().toggle_overview_section("Documents");
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    assert!(!texts.iter().any(|text| text == "Documents"));
    assert!(!texts.iter().any(|text| text == "report.md"));
}

/// 908/912: the Overview's trailing control opens the ten-row Customize
/// Sections checklist with a header and checked marks.
#[test]
fn customize_sections_lists_every_section_with_a_check() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
    }
    crate::ui::chrome::set_overview_customize_menu_open(true);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    for expected in [
        "Customize Sections",
        "Pull Requests",
        "Subagents",
        "Side Questions",
        "Background Tasks",
        "Goals",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the checklist draws {expected:?}: {texts:?}"
        );
    }
    assert!(
        texts.iter().filter(|text| text.as_str() == "✓").count() >= 5,
        "every section starts checked: {texts:?}"
    );
    crate::ui::chrome::set_overview_customize_menu_open(false);
}

/// No Markdown file means no artifacts: a zero-item section is hidden in
/// both the Overview and the side rail (owner request).
#[test]
fn artifacts_are_hidden_everywhere_when_there_are_none() {
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
        seed_artifact_conversation(&state, &desktop, dir.path(), &[]);
        assert!(state.borrow().artifacts().is_empty());
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for absent in ["Artifacts", "No artifacts yet"] {
            assert!(
                !texts.iter().any(|text| text == absent),
                "the empty Overview hides the whole section: {absent:?}: {texts:?}"
            );
        }
        {
            let mut s = state.borrow_mut();
            s.side_tabs = vec![SideTabKind::TaskOutput];
            s.active_side_tab = 0;
            s.side_rail_open = true;
            let active = s.active_pane_id;
            s.terminal.borrow_mut().sessions.insert(
                active,
                crate::terminal::TerminalSession::preview_screen("hi"),
            );
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            !texts.iter().any(|text| text == "Artifacts"),
            "the empty tasks rail hides the whole Artifacts section: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text == "No artifacts yet"),
            "the empty tasks rail has no Artifacts placeholder: {texts:?}"
        );
        // 1424: the full page is honest about an empty section too.
        state.borrow_mut().open_overview_section_page("artifacts");
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            texts.iter().any(|text| text == "Back"),
            "the empty page still has its Back control: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == "No artifacts"),
            "the empty page states it has no artifacts: {texts:?}"
        );
        state.borrow_mut().close_overview_section_page();
    }
}

/// 640: See all is text only — muted at rest, normal ink under the pointer,
/// with no background band added.
#[test]
fn overview_see_all_turns_to_ink_without_a_background() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_overview_live(&state);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let (origin, rest_color) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == "See all" => Some((*origin, *color)),
            _ => None,
        })
        .expect("the See all control");
    assert_eq!(
        rest_color,
        app.theme.color(ColorToken::Muted),
        "See all is muted at rest"
    );
    let label = rectf(origin.x, origin.y, 40.0, 14.0);
    let fills_at = |commands: &[RenderCommand]| {
        commands
            .iter()
            .filter(|command| match command {
                RenderCommand::FillRect { rect, .. } => {
                    rect.min_x() <= label.min_x()
                        && rect.max_x() >= label.max_x()
                        && rect.min_y() <= label.min_y()
                        && rect.max_y() >= label.max_y()
                }
                _ => false,
            })
            .count()
    };
    let rest_fills = fills_at(&commands);
    let commands = render_at(
        &mut root,
        &app,
        vec2f(1200.0, 1400.0),
        origin + vec2f(10.0, 5.0),
    );
    let (hover_color, hover_fills) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == "See all" => {
                Some((*color, fills_at(&commands)))
            }
            _ => None,
        })
        .expect("the hovered See all control");
    assert_eq!(
        hover_color,
        app.theme.color(ColorToken::Text),
        "See all turns to normal ink under the pointer"
    );
    assert_eq!(
        hover_fills, rest_fills,
        "See all paints no background on hover"
    );
}

/// 641: the search field is the pinned header: scrolling the rows below it
/// leaves the search where it was and only moves the list.
#[test]
fn overview_search_header_stays_pinned_while_the_list_scrolls() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_overview_live(&state);
    {
        let mut s = state.borrow_mut();
        s.overview_expanded_sections
            .insert("side-questions".to_string());
        s.overview_expanded_sections
            .insert("background-tasks".to_string());
    }
    // A short window makes the folded launcher taller than the panel, so
    // the pinned-header behaviour is observable with the last-four lists.
    let list_size = vec2f(1200.0, 560.0);
    let commands = render_element(&mut root, list_size, &app);
    let search_y = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Search or enter a URL" => {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the pinned search field");
    let question_y = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Side question 04" => {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("a list row below the header");
    let mut ctx = EventContext;
    let over_list = vec2f(820.0, 520.0);
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: over_list,
        },
        &mut ctx,
        &app,
    );
    assert!(
        root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, -180.0),
                precise: false,
            },
            &mut ctx,
            &app,
        ),
        "the wheel belongs to the Overview list"
    );
    assert!(
        state.borrow().overview_scroll.borrow().offset() > 0.0,
        "the list really scrolled"
    );
    let commands = render_element(&mut root, list_size, &app);
    let search_after = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Search or enter a URL" => {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the pinned search field after the scroll");
    assert!(
        (search_after - search_y).abs() < 0.01,
        "the search header stays at {search_y}, was {search_after}"
    );
    let question_after = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Side question 04" => {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the same row after the scroll");
    assert!(
        question_after < question_y - 10.0,
        "the list moved under the fixed header ({question_y} -> {question_after})"
    );
}

/// The Overview button opens the anchored popover with its real sections,
/// and the popover paints after the body (the window's last paint layer).
#[test]
fn the_overview_popover_lists_its_sections_and_paints_above_the_body() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        *s.chrome_overview_open.borrow_mut() = true;
    }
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
    for expected in ["Overview", "Review", "Files", "Terminal", "Workflows"] {
        assert!(
            texts.iter().any(|text| *text == expected),
            "the Overview popover draws {expected:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| *text == "Background Tasks"
            || *text == "Subagents"
            || *text == "No background tasks"
            || *text == "No subagents"),
        "empty work groups stay hidden: {texts:?}"
    );
    let review = commands
        .iter()
        .position(
            |command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Review"),
        )
        .expect("the Review row");
    let body = commands
        .iter()
        .position(|command| {
            matches!(command, RenderCommand::DrawText { text, .. } if text == "Search or enter a URL")
        })
        .expect("the side-panel body");
    assert!(
        review > body,
        "the popover paints after the shell body (Review {review}, body {body})"
    );
}

/// Clicking the Overview icon toggles the popover, and its three data
/// groups fold through the app-owned section state.
#[test]
fn the_overview_icon_toggles_and_its_groups_fold() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_active_conversation(&state);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let overview = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "overview" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
            _ => None,
        })
        .expect("the Overview trigger");
    click(&mut root, &app, overview);
    assert!(
        *state.borrow().chrome_overview_open.borrow(),
        "the Overview trigger opens the popover"
    );

    {
        let mut s = state.borrow_mut();
        s.collapsed_sections
            .insert("chrome.overview.subagents".to_string());
        s.collapsed_sections
            .insert("chrome.overview.background-tasks".to_string());
        s.collapsed_sections
            .insert("chrome.overview.workflows".to_string());
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for header in ["Workflows"] {
        assert!(
            texts.iter().any(|text| *text == header),
            "the folded group keeps its header {header:?}: {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|text| *text == "Background Tasks" || *text == "Subagents"),
        "empty work groups are not drawn at all: {texts:?}"
    );
    for empty in ["No background tasks", "No subagents", "No workflows"] {
        assert!(
            !texts.iter().any(|text| *text == empty),
            "a folded group hides its body {empty:?}: {texts:?}"
        );
    }
}

#[test]
fn the_overview_popover_is_the_measured_reference_scale() {
    use goble_ui::elements::popover;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        *s.chrome_overview_open.borrow_mut() = true;
    }
    state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
    state.borrow_mut().active_side_tab = 0;
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);

    let panel = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - popover::RADIUS).abs() < 0.01
                && rect.width() > 300.0
                && rect.width() <= popover::WIDTH + 0.5 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the Overview popover draws its casing");
    assert!(
        (panel.width() - popover::WIDTH).abs() < 0.01,
        "the reference width is measured, not guessed: {panel:?}"
    );
    assert!(
        panel.height() <= popover::max_height(window().y) + 0.5,
        "the popover body never passes the shared height cap: {panel:?}"
    );

    // The shipped popover has no permanently selected row: a row lights up on
    // hover. Hover the Review row and measure the row casing it paints.
    let review = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Review"
                    && origin.x >= panel.min_x()
                    && origin.x <= panel.max_x()
                    && origin.y >= panel.min_y()
                    && origin.y <= panel.max_y() =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Review row label");
    let hovered = render_at(
        &mut root,
        &app,
        vec2f(1200.0, 1400.0),
        review + vec2f(10.0, 2.0),
    );
    let row = hovered
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - popover::ROW_RADIUS).abs() < 0.01
                && rect.height() > 20.0
                && rect.height() < 40.0
                && rect.width() > 300.0
                && rect.width() < panel.width() =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the hovered Overview popover draws its row casing");
    assert!(
        (row.height() - popover::ROW_HEIGHT).abs() < 0.01,
        "the reference row height is the measured 25pt: {row:?}"
    );
    assert!(
        (row.min_x() - (panel.min_x() + popover::PADDING)).abs() < 0.01,
        "the panel's measured inset holds the row: {row:?} in {panel:?}"
    );

    let label = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                font_size,
                origin,
                ..
            } if text == "Review"
                && origin.x >= panel.min_x()
                && origin.x <= panel.max_x()
                && origin.y >= panel.min_y()
                && origin.y <= panel.max_y() =>
            {
                Some(*font_size)
            }
            _ => None,
        })
        .expect("the Review row label");
    assert!((label - popover::LABEL_SIZE).abs() < 0.01);
    let icon = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, size, origin, ..
            } if name == "review-file"
                && origin.x >= panel.min_x()
                && origin.x <= panel.max_x()
                && origin.y >= panel.min_y()
                && origin.y <= panel.max_y() =>
            {
                Some(*size)
            }
            _ => None,
        })
        .expect("the Review row glyph");
    assert!((icon - popover::ICON_SIZE).abs() < 0.01);
}
