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
    let section_y = |title: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == title => Some(origin.y),
            _ => None,
        })
    };
    let side_questions_y = section_y("Side Questions").expect("the Side Questions header");
    let background_tasks_y = section_y("Background Tasks").unwrap_or(f32::INFINITY);
    // Target the Side Questions section's See all explicitly: the first
    // See all can belong to another populated section (Artifacts).
    let see_all = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "See all"
                    && origin.y > side_questions_y
                    && origin.y < background_tasks_y =>
            {
                Some((*origin, *origin + vec2f(10.0, 5.0)))
            }
            _ => None,
        })
        .expect("the Side Questions See all");
    // Click the Side Questions See all to prove the click opens that full
    // list; then open the 50-task section for the scroll assertion, since six
    // questions fit in the panel without scrolling.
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

/// HO: the side-panel search header is not pinned. The wheel scrolls the
/// whole launcher, so the search row travels with the list instead of
/// staying fixed at the top of the panel.
#[test]
fn overview_search_header_scrolls_with_the_list() {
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
    // A short window makes the launcher taller than the panel, so the
    // scrolling header is observable with the last-four lists.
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
        .expect("the search field");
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
    let search_after = commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. } if text == "Search or enter a URL" => {
            Some(origin.y)
        }
        _ => None,
    });
    assert!(
        search_after.is_none_or(|after| after < search_y - 10.0),
        "the search header scrolls with the list instead of staying at {search_y}: {search_after:?}"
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
        "the list moved with the wheel ({question_y} -> {question_after})"
    );
}

/// The Overview button opens the anchored popover with its real sections,
/// and the popover paints after the body (the window's last paint layer).
#[test]
fn the_overview_popover_lists_its_sections_and_paints_above_the_body() {
    let app = AppContext::default();
    let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
    // The fixture now has a real artifact; only the sections with nothing to
    // show are omitted, while the populated Artifacts section renders.
    seed_artifact_conversation(
        &state,
        &desktop,
        dir.path(),
        &[(
            "populated.md",
            "# Populated overview artifact\n\nThe document body.\n",
        )],
    );
    *state.borrow_mut().chrome_overview_open.borrow_mut() = true;
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    for expected in [
        "Overview",
        "Review",
        "Files",
        "Terminal",
        "Artifacts",
        "Populated overview artifact",
    ] {
        assert!(
            texts.iter().any(|text| *text == expected),
            "the Overview popover draws {expected:?}: {texts:?}"
        );
    }
    for absent in [
        "Workflows",
        "Subagents",
        "Background Tasks",
        "Side Questions",
        "No workflows",
        "No subagents",
        "No background tasks",
        "No side questions",
        "No artifacts",
    ] {
        assert!(
            !texts.iter().any(|text| *text == absent),
            "the genuinely empty section/placeholder {absent:?} is omitted: {texts:?}"
        );
    }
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
    seed_overview_sections(&state);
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
    for header in [
        "Workflows",
        "Subagents",
        "Artifacts",
        "Side Questions",
        "Background Tasks",
    ] {
        assert!(
            texts.iter().any(|text| *text == header),
            "the folded group keeps its header {header:?}: {texts:?}"
        );
    }
    for empty in ["No background tasks", "No subagents", "No workflows"] {
        assert!(
            !texts.iter().any(|text| *text == empty),
            "a folded group hides its body {empty:?}: {texts:?}"
        );
    }
}

#[test]
fn the_overview_popover_is_the_measured_reference_scale() {
    use goble_ui::elements::conversation_list_item::{
        SIDEBAR_LEADING_SLOT_W, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_RADIUS, SIDEBAR_TITLE_SIZE,
    };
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
            } if (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01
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
        (row.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
        "the row is the sidebar conversation card's 32pt: {row:?}"
    );
    assert!(
        (row.min_x() - (panel.min_x() + popover::PADDING + 3.0)).abs() < 0.01,
        "the panel inset plus the sidebar card's 3pt paint inset holds the row: {row:?} in {panel:?}"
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
    assert!((label - SIDEBAR_TITLE_SIZE).abs() < 0.01);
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
    assert!((icon - SIDEBAR_LEADING_SLOT_W).abs() < 0.01);
}

/// HK: the popover is the main Overview menu. Every section is present when
/// it has content, each preceded by its own horizontal rule, and the rows are
/// the sidebar conversation card's 32pt/radius-12 cards with 14pt labels.
#[test]
fn overview_popover_sections_use_sidebar_cards_and_rules() {
    use goble_ui::elements::conversation_list_item::{
        SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_RADIUS, SIDEBAR_TITLE_SIZE,
    };
    use goble_ui::elements::popover;

    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, _dir) = app_root_for(&app);
        seed_overview_sections(&state);
        *state.borrow().chrome_overview_open.borrow_mut() = true;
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
            .expect("the Overview popover casing");
        let in_panel = |origin: Vector2F| {
            origin.x >= panel.min_x()
                && origin.x <= panel.max_x()
                && origin.y >= panel.min_y()
                && origin.y <= panel.max_y()
        };
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if in_panel(*origin) => {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        for expected in [
            "Workflows",
            "Subagents",
            "Artifacts",
            "Side Questions",
            "Background Tasks",
        ] {
            assert!(
                texts.iter().any(|text| *text == expected),
                "the populated popover draws its {expected:?} section: {texts:?}"
            );
        }
        // One rule per section, and none when a section is absent.
        let rules = commands
            .iter()
            .filter(|command| match command {
                RenderCommand::FillRect { rect, .. } => {
                    rect.height() <= 1.5
                        && rect.width() > 250.0
                        && rect.min_x() >= panel.min_x()
                        && rect.max_x() <= panel.max_x()
                        && rect.min_y() > panel.min_y()
                        && rect.max_y() < panel.max_y()
                }
                _ => false,
            })
            .count();
        assert_eq!(rules, 5, "one horizontal rule precedes each section");

        // A hover on the Review row paints the sidebar card band: 32 pt tall,
        // radius 12. The label itself is the sidebar's 14 pt title.
        let review = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    font_size,
                    origin,
                    ..
                } if text == "Review" && in_panel(*origin) => Some((*origin, *font_size)),
                _ => None,
            })
            .expect("the Review row");
        assert!(
            (review.1 - SIDEBAR_TITLE_SIZE).abs() < 0.01,
            "the row label is the sidebar's 14pt: {}",
            review.1
        );
        let hovered = render_at(
            &mut root,
            &app,
            vec2f(1200.0, 1400.0),
            review.0 + vec2f(12.0, 8.0),
        );
        let row = hovered
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01
                    && (rect.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01
                    && rect.min_x() <= review.0.x
                    && rect.max_x() >= review.0.x =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the Review card band: light={light}"));
        assert!(
            row.width() > 250.0,
            "the card spans the popover content, not a bespoke row: {row:?}"
        );
    }
}

/// HK: an empty section is omitted entirely — no title, no rule and no
/// placeholder line. Each section can be empty on its own while the others
/// stay.
#[test]
fn overview_popover_omits_each_empty_section() {
    use goble_ui::elements::popover;

    let headers = [
        "Workflows",
        "Subagents",
        "Artifacts",
        "Side Questions",
        "Background Tasks",
    ];
    for missing in headers {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        seed_overview_sections(&state);
        {
            let mut s = state.borrow_mut();
            match missing {
                "Workflows" => s.workflows.clear(),
                "Subagents" => {
                    let active = s.active_pane_id;
                    if let Some(runtime) = s.pane_runtime.get_mut(&active) {
                        runtime.sub_agents.clear();
                    }
                }
                "Artifacts" => s.conversation_artifacts.clear(),
                "Side Questions" => {
                    if let Some(runtime) = s.pane_runtime.get_mut(&crate::state::SIDE_AGENT_PANE_ID)
                    {
                        runtime.messages.clear();
                    }
                }
                "Background Tasks" => {
                    let active = s.active_pane_id;
                    if let Some(runtime) = s.pane_runtime.get_mut(&active) {
                        runtime.in_flight_tools.clear();
                    }
                }
                _ => {}
            }
            *s.chrome_overview_open.borrow_mut() = true;
        }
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
            .expect("the Overview popover casing");
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x >= panel.min_x()
                        && origin.x <= panel.max_x()
                        && origin.y >= panel.min_y()
                        && origin.y <= panel.max_y() =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(
            !texts.iter().any(|text| *text == missing),
            "the empty {missing:?} section is omitted: {texts:?}"
        );
        for present in headers.iter().filter(|header| **header != missing) {
            assert!(
                texts.iter().any(|text| text == present),
                "{present:?} stays while {missing:?} is empty: {texts:?}"
            );
        }
        for placeholder in [
            "No workflows",
            "No artifacts",
            "No background tasks",
            "No side questions",
        ] {
            assert!(
                !texts.iter().any(|text| *text == placeholder),
                "an empty section draws no placeholder {placeholder:?}: {texts:?}"
            );
        }
    }
}

/// HK: section titles are muted at rest and turn to normal Text under the
/// pointer. Only the title changes: no band is painted. The Overview heading
/// itself stays normal ink throughout.
#[test]
fn overview_section_titles_are_muted_then_ink_without_a_band() {
    use goble_ui::elements::popover;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_overview_sections(&state);
    *state.borrow().chrome_overview_open.borrow_mut() = true;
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
        .expect("the Overview popover casing");
    let in_panel = |origin: Vector2F| {
        origin.x >= panel.min_x()
            && origin.x <= panel.max_x()
            && origin.y >= panel.min_y()
            && origin.y <= panel.max_y()
    };
    let title_origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == "Workflows" && in_panel(*origin) => Some((*origin, *color)),
            _ => None,
        })
        .expect("the Workflows title");
    assert_eq!(
        title_origin.1,
        app.theme.color(ColorToken::Muted),
        "section titles are muted at rest"
    );
    let overview_title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == "Overview" && in_panel(*origin) => Some((*origin, *color)),
            _ => None,
        })
        .expect("the Overview heading");
    assert_eq!(
        overview_title.1,
        app.theme.color(ColorToken::Text),
        "the Overview heading keeps the normal title ink"
    );
    let title_rect = rectf(title_origin.0.x, title_origin.0.y, 60.0, 15.0);
    let fills_at = |commands: &[RenderCommand]| {
        commands
            .iter()
            .filter(|command| match command {
                RenderCommand::FillRect { rect, .. } => {
                    rect.min_x() <= title_rect.min_x()
                        && rect.max_x() >= title_rect.max_x()
                        && rect.min_y() <= title_rect.min_y()
                        && rect.max_y() >= title_rect.max_y()
                }
                _ => false,
            })
            .count()
    };
    let rest_fills = fills_at(&commands);
    let hovered = render_at(
        &mut root,
        &app,
        vec2f(1200.0, 1400.0),
        title_origin.0 + vec2f(10.0, 6.0),
    );
    let (hover_color, hover_fills) = hovered
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == "Workflows" && in_panel(*origin) => Some((*color, fills_at(&hovered))),
            _ => None,
        })
        .expect("the hovered Workflows title");
    assert_eq!(
        hover_color,
        app.theme.color(ColorToken::Text),
        "a section title turns to normal ink under the pointer"
    );
    assert_eq!(hover_fills, rest_fills, "the title paints no band on hover");
}

/// HK: a very long artifact, side-question or task name stays on one line,
/// is cut with an ellipsis and never grows the 32 pt card or reaches the
/// trailing meta.
#[test]
fn overview_long_names_stay_on_one_ellipsized_line() {
    use goble_ui::elements::conversation_list_item::SIDEBAR_ROW_HEIGHT;

    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, _dir) = app_root_for(&app);
        seed_overview_sections(&state);
        *state.borrow().chrome_overview_open.borrow_mut() = true;
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let panel = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - 12.0).abs() < 0.01
                    && rect.width() > 300.0
                    && rect.width() <= 344.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the Overview popover casing");
        let in_panel = |origin: Vector2F| {
            origin.x >= panel.min_x()
                && origin.x <= panel.max_x()
                && origin.y >= panel.min_y()
                && origin.y <= panel.max_y()
        };
        for (label, fixture) in [
            (
                "Q4 reliability review",
                "Q4 reliability review: incident timelines, mitigation notes and the deployment gate checklist for the desktop redesign",
            ),
            (
                "Cross-region failover",
                "Cross-region failover rehearsal — validation matrix for primary and secondary promotion, rollback boundaries and operator notes",
            ),
        ] {
            let drawn = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        font_size,
                        ..
                    } if text.starts_with(label) && in_panel(*origin) => {
                        Some((*origin, *font_size, text.clone()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the artifact row {label:?}: light={light}"));
            assert!(
                drawn.2.ends_with('…') && drawn.2 != fixture,
                "the long name is ellipsized on one line: {drawn:?}"
            );
            assert!(
                !drawn.2.contains('\n'),
                "the row label never wraps: {drawn:?}"
            );
            assert!(
                (drawn.1 - 14.0).abs() < 0.01,
                "the truncated label keeps the 14pt card title: {}",
                drawn.1
            );
            let hovered = render_at(
                &mut root,
                &app,
                vec2f(1200.0, 1400.0),
                drawn.0 + vec2f(8.0, 8.0),
            );
            let row = hovered
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        corner_radius,
                        ..
                    } if (*corner_radius - 12.0).abs() < 0.01
                        && (rect.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01
                        && rect.min_x() <= drawn.0.x
                        && rect.max_x() >= drawn.0.x =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the 32pt card under {label:?}: light={light}"));
            assert!(
                (row.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "a long name never makes the row taller: {row:?}"
            );
        }
    }
}

/// HK/HL: the right side-panel Overview carries the same five conditional
/// sections, rules and sidebar-card rows, with the same one-line truncation.
#[test]
fn side_panel_overview_sections_match_the_popover_cards() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_overview_sections(&state);
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts = drawn_texts(&commands);
    for expected in [
        "Workflows",
        "Subagents",
        "Artifacts",
        "Side Questions",
        "Background Tasks",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the side-panel Overview draws {expected:?}: {texts:?}"
        );
    }
    for (label, fixture) in [
        (
            "Q4 reliability review",
            "Q4 reliability review: incident timelines, mitigation notes and the deployment gate checklist for the desktop redesign",
        ),
        (
            "Cross-region failover",
            "Cross-region failover rehearsal — validation matrix for primary and secondary promotion, rollback boundaries and operator notes",
        ),
    ] {
        let drawn = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, .. } if text.starts_with(label) => {
                    Some(text.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the side-panel artifact row {label:?}"));
        assert!(
            drawn.ends_with('…') && drawn != fixture,
            "the side panel ellipsizes the long artifact name: {drawn:?}"
        );
        assert!(!drawn.contains('\n'), "the side panel row never wraps");
    }
    for empty in ["No workflows", "No artifacts", "No background tasks"] {
        assert!(
            !texts.iter().any(|text| text == empty),
            "no section invents an empty placeholder {empty:?}: {texts:?}"
        );
    }
    // The side panel's headings use the same muted -> ink rule as the popover.
    let title = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == "Workflows" => Some((*origin, *color)),
            _ => None,
        })
        .expect("the side-panel Workflows heading");
    assert_eq!(
        title.1,
        app.theme.color(ColorToken::Muted),
        "the side-panel heading is muted at rest"
    );
    let hovered = render_at(
        &mut root,
        &app,
        vec2f(1200.0, 1400.0),
        title.0 + vec2f(8.0, 6.0),
    );
    let hover_color = hovered
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                ..
            } if text == "Workflows" && *origin == title.0 => Some(*color),
            _ => None,
        })
        .expect("the hovered side-panel heading");
    assert_eq!(
        hover_color,
        app.theme.color(ColorToken::Text),
        "the side-panel heading turns to normal ink under the pointer"
    );
}

/// The section rule nearest above `origin`: both surfaces draw the same
/// divider before their section title.
fn overview_rule_above(commands: &[RenderCommand], origin: Vector2F) -> RectF {
    // Both surfaces may overlap in the test's narrow window and their rows
    // share one rhythm, so two section rules can sit at almost the same y.
    // The rule that belongs to this title is the one whose left edge is the
    // title's own small header inset away; the y is the tie-breaker.
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, .. }
                if rect.height() <= 1.5
                    && rect.width() >= 120.0
                    && rect.min_x() <= origin.x
                    && rect.max_x() >= origin.x
                    && rect.max_y() <= origin.y + 0.5 =>
            {
                let inset = origin.x - rect.min_x();
                Some((*rect, inset))
            }
            _ => None,
        })
        .min_by(|(left_rect, left_inset), (right_rect, right_inset)| {
            left_inset
                .total_cmp(right_inset)
                .then_with(|| right_rect.max_y().total_cmp(&left_rect.max_y()))
        })
        .map(|(rect, _)| rect)
        .expect("a section rule above the label")
}

/// The sidebar-card band under `origin`, read from a hover frame.
fn overview_card_at(commands: &[RenderCommand], origin: Vector2F) -> Option<RectF> {
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            corner_radius,
            ..
        } if (*corner_radius - 12.0).abs() < 0.01
            && (rect.height() - 32.0).abs() < 0.01
            && rect.min_x() <= origin.x
            && rect.max_x() >= origin.x
            && rect.min_y() <= origin.y
            && rect.max_y() >= origin.y =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

/// HM: the right side-panel Overview is the SAME section component as the
/// Overview popover, just at a different width. The two surfaces are rendered
/// together so their five titles, counts, rules, row rhythm, card anatomy and
/// one-line truncation can be compared side by side, in dark and light.
#[test]
fn side_panel_overview_and_popover_share_one_section_component() {
    use goble_ui::elements::conversation_list_item::{
        SIDEBAR_MUTED_SIZE, SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_RADIUS, SIDEBAR_TITLE_SIZE,
    };
    use goble_ui::elements::popover;
    use goble_ui::platform::text_atlas::FontWeight;

    type Label = (Vector2F, f32, FontWeight);
    let size = vec2f(1200.0, 1400.0);
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, _dir) = app_root_for(&app);
        seed_overview_sections(&state);
        *state.borrow().chrome_overview_open.borrow_mut() = true;
        let commands = render_element(&mut root, size, &app);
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
            .expect("the Overview popover casing");
        let in_panel = |origin: Vector2F| {
            origin.x >= panel.min_x()
                && origin.x <= panel.max_x()
                && origin.y >= panel.min_y()
                && origin.y <= panel.max_y()
        };
        let labels = |text: &str| -> Vec<Label> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text: drawn,
                        origin,
                        font_size,
                        font_weight,
                        ..
                    } if drawn == text => Some((*origin, *font_size, *font_weight)),
                    _ => None,
                })
                .collect()
        };
        // One copy comes from the popover, the other from the side panel; the
        // popover is the copy inside the measured casing.
        let pair = |text: &str| -> (Label, Label) {
            let mut found = labels(text);
            assert_eq!(
                found.len(),
                2,
                "both surfaces draw {text:?}: light={light}, {found:?}"
            );
            found.sort_by(|left, right| left.0.x.total_cmp(&right.0.x));
            let popover = found
                .iter()
                .position(|label| in_panel(label.0))
                .unwrap_or_else(|| panic!("the popover copy of {text:?}: {found:?}"));
            let other = if popover == 0 { 1 } else { 0 };
            (found[popover].clone(), found[other].clone())
        };

        // HN: the Overview title is the header size/weight reference. Every
        // collapsible section title must be that same type, not the old small
        // 11 pt caption.
        let overview_title = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    font_weight,
                    ..
                } if text == "Overview" && in_panel(*origin) => Some((*font_size, *font_weight)),
                _ => None,
            })
            .expect("the Overview title");
        assert!(
            (overview_title.0 - SIDEBAR_TITLE_SIZE).abs() < 0.01,
            "the Overview title keeps the sidebar title size: {}",
            overview_title.0
        );

        let surfaces = ["popover", "side panel"];
        for title in [
            "Workflows",
            "Subagents",
            "Artifacts",
            "Side Questions",
            "Background Tasks",
        ] {
            let (popover, side) = pair(title);
            for (surface, (origin, font_size, weight)) in surfaces.into_iter().zip([popover, side])
            {
                assert!(
                    (font_size - overview_title.0).abs() < 0.01,
                    "the {surface} section title has the Overview title's {}pt: {font_size} (light={light})",
                    overview_title.0
                );
                assert_eq!(
                    weight, overview_title.1,
                    "the {surface} section title keeps the Overview title's weight (light={light})"
                );
                let rule = overview_rule_above(&commands, origin);
                let inset = origin.x - rule.min_x();
                if surface == "popover" {
                    // The same header inset inside its section column.
                    let (_, side) = pair(title);
                    let side_rule = overview_rule_above(&commands, side.0);
                    assert!(
                        (inset - (side.0.x - side_rule.min_x())).abs() < 0.01,
                        "the side-panel {title:?} title keeps the popover's header inset: \
                         {inset} vs {} (light={light})",
                        side.0.x - side_rule.min_x()
                    );
                }
            }
        }

        // The heading's count is the same sidebar muted line in both surfaces.
        for (surface, (origin, _, _)) in surfaces.into_iter().zip({
            let (popover, side) = pair("Workflows");
            [popover, side]
        }) {
            let count = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin: at,
                        font_size,
                        ..
                    } if text == "2" && (at.y - origin.y).abs() < 4.0 && at.x > origin.x => {
                        Some(*font_size)
                    }
                    _ => None,
                })
                .min_by(|left, right| left.total_cmp(right))
                .unwrap_or_else(|| panic!("the {surface} Workflows count: light={light}"));
            assert!(
                (count - SIDEBAR_MUTED_SIZE).abs() < 0.01,
                "the {surface} section count uses the sidebar's {SIDEBAR_MUTED_SIZE}pt muted type: {count}"
            );
        }

        // The two card rows keep the popover's 32pt/radius-12 card, 14pt label,
        // 2pt row gap and the same header-to-row rhythm in both surfaces.
        let (first_popover, first_side) = pair("Nightly reliability digest");
        let (second_popover, second_side) = pair("Release readiness sweep");
        let (header_popover, header_side) = pair("Workflows");
        let mut paddings = Vec::new();
        let mut section_to_row = Vec::new();
        for (surface, first, second, header) in [
            ("popover", first_popover, second_popover, header_popover),
            ("side panel", first_side, second_side, header_side),
        ] {
            assert!(
                (first.1 - SIDEBAR_TITLE_SIZE).abs() < 0.01,
                "the {surface} row label is the sidebar's {}pt: {}",
                SIDEBAR_TITLE_SIZE,
                first.1
            );
            let row_gap = second.0.y - first.0.y;
            assert!(
                (row_gap - (SIDEBAR_ROW_HEIGHT + popover::ROW_SPACING)).abs() < 0.01,
                "the {surface} row gap is the popover's {}pt: {row_gap} (light={light})",
                SIDEBAR_ROW_HEIGHT + popover::ROW_SPACING
            );
            section_to_row.push(first.0.y - header.0.y);
            let hovered = render_at(&mut root, &app, size, first.0 + vec2f(10.0, 10.0));
            let card = overview_card_at(&hovered, first.0)
                .unwrap_or_else(|| panic!("the {surface} card under the first row: light={light}"));
            assert!(
                (card.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "the {surface} row is the sidebar card's 32pt: {card:?}"
            );
            paddings.push(first.0.x - card.min_x());
        }
        assert!(
            (paddings[0] - paddings[1]).abs() < 0.01,
            "both surfaces keep the same row padding: {paddings:?} (light={light})"
        );
        assert!(
            (section_to_row[0] - section_to_row[1]).abs() < 0.01,
            "both surfaces keep the same title-to-first-row rhythm: {section_to_row:?} (light={light})"
        );

        // The long artifact name truncates to one ellipsized line at the same
        // 14pt title in both surfaces, and its hovered card never grows.
        let long: Vec<(String, f32, Vector2F)> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if text.starts_with("Q4 reliability review") => {
                    Some((text.clone(), *font_size, *origin))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            long.len(),
            2,
            "both surfaces draw the long artifact row: light={light}"
        );
        for (surface, (text, font_size, origin)) in surfaces.into_iter().zip(long) {
            assert!(
                text.ends_with('…') && !text.contains('\n'),
                "the {surface} truncates the long name on one line: {text:?}"
            );
            assert!(
                (font_size - SIDEBAR_TITLE_SIZE).abs() < 0.01,
                "the {surface} truncated label keeps the 14pt card title: {font_size}"
            );
            let hovered = render_at(&mut root, &app, size, origin + vec2f(8.0, 8.0));
            let card = overview_card_at(&hovered, origin)
                .unwrap_or_else(|| panic!("the {surface} long-name card: light={light}"));
            assert!(
                (card.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
                "a long name never makes the {surface} row taller: {card:?}"
            );
            let radius = hovered.iter().find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01
                    && rect.min_x() <= origin.x
                    && rect.max_x() >= origin.x
                    && rect.min_y() <= origin.y
                    && rect.max_y() >= origin.y =>
                {
                    Some(*corner_radius)
                }
                _ => None,
            });
            assert_eq!(
                radius,
                Some(SIDEBAR_ROW_RADIUS),
                "the {surface} long-name card keeps the sidebar's radius"
            );
        }
    }
}

/// HN: every collapsible Overview section header reads left to right as
/// TEXT -> CHEVRON -> COUNT CHIP, the chip is compact and centred on the
/// header line, and both the popover and the side panel draw the same order.
#[test]
fn overview_section_headers_put_text_then_chevron_then_count_chip() {
    use goble_ui::elements::conversation_list_item::SIDEBAR_MUTED_SIZE;
    use goble_ui::elements::popover;
    use goble_ui::platform::text_atlas::advance_width;

    let size = vec2f(1200.0, 1400.0);
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, _dir) = app_root_for(&app);
        seed_overview_sections(&state);
        *state.borrow().chrome_overview_open.borrow_mut() = true;
        let commands = render_element(&mut root, size, &app);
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
            .expect("the Overview popover casing");
        let in_panel = |origin: Vector2F| {
            origin.x >= panel.min_x()
                && origin.x <= panel.max_x()
                && origin.y >= panel.min_y()
                && origin.y <= panel.max_y()
        };

        for (title, expected_count) in [
            ("Workflows", "2"),
            ("Subagents", "1"),
            ("Artifacts", "2"),
            ("Side Questions", "3"),
            ("Background Tasks", "2"),
        ] {
            let headers: Vec<_> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        font_size,
                        font_weight,
                        font_family,
                        font_italic,
                        line_height,
                        ..
                    } if text == title => Some((
                        *origin,
                        *font_size,
                        *font_weight,
                        *font_family,
                        *font_italic,
                        *line_height,
                    )),
                    _ => None,
                })
                .collect();
            assert_eq!(
                headers.len(),
                2,
                "the popover and the side panel both draw {title:?}: light={light}"
            );
            for (origin, font_size, weight, family, italic, line_height) in headers {
                let surface = if in_panel(origin) {
                    "popover"
                } else {
                    "side panel"
                };
                let text_advance = advance_width(title, font_size, weight, family, italic);
                let chevrons: Vec<_> = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawIcon {
                            origin: at,
                            name,
                            size,
                            ..
                        } if matches!(name.as_str(), "chevron-down" | "chevron-right")
                            && (at.y - origin.y).abs() <= 10.0
                            && (at.x - (origin.x + text_advance)).abs() <= 14.0 =>
                        {
                            Some((*at, *size))
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    chevrons.len(),
                    1,
                    "one disclosure chevron sits immediately after the {surface} {title:?} text: {chevrons:?} (light={light})"
                );
                let (chevron, chevron_size) = chevrons[0];
                assert!(
                    chevron.x >= origin.x + text_advance - 0.5,
                    "the {surface} {title:?} chevron follows the text: text ends at {}, chevron at {} (light={light})",
                    origin.x + text_advance,
                    chevron.x
                );

                let counts: Vec<_> = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawText {
                            text,
                            origin: at,
                            font_size: count_size,
                            ..
                        } if text == expected_count
                            && (at.y - origin.y).abs() <= 10.0
                            && at.x >= chevron.x + chevron_size =>
                        {
                            Some((*at, *count_size))
                        }
                        _ => None,
                    })
                    .collect();
                let (count_origin, count_size) = counts
                    .into_iter()
                    .min_by(|left, right| left.0.x.total_cmp(&right.0.x))
                    .unwrap_or_else(|| {
                        panic!(
                            "the {surface} {title:?} count chip follows its chevron: light={light}"
                        )
                    });
                assert!(
                    (count_size - SIDEBAR_MUTED_SIZE).abs() < 0.01,
                    "the {surface} {title:?} count keeps the sidebar's {SIDEBAR_MUTED_SIZE}pt muted size: {count_size}"
                );

                let chip = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::FillRect {
                            rect,
                            color,
                            corner_radius,
                        } if *color == app.theme.color(ColorToken::Hover)
                            && (*corner_radius - 6.0).abs() < 0.01
                            && rect.height() <= 20.0
                            && rect.width() <= 48.0
                            && rect.min_x() <= count_origin.x
                            && rect.max_x() >= count_origin.x
                            && rect.min_y() <= count_origin.y
                            && rect.max_y() >= count_origin.y =>
                        {
                            Some(*rect)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        panic!(
                            "the compact chip behind the {surface} {title:?} count: light={light}"
                        )
                    });
                assert!(
                    chip.min_x() >= chevron.x + chevron_size,
                    "the {surface} {title:?} chip is immediately after the chevron: {chip:?} vs {chevron:?} (light={light})"
                );
                assert!(
                    chip.min_x() - (chevron.x + chevron_size) <= 10.0,
                    "no gap opens between the {surface} {title:?} chevron and its chip: {chip:?} vs {chevron:?} (light={light})"
                );
                // `line_height` is the Text element's multiplier, so the
                // header line is `font_size * line_height` tall.
                let text_centre = origin.y + (line_height * font_size) / 2.0;
                let chip_centre = chip.min_y() + chip.height() / 2.0;
                assert!(
                    (text_centre - chip_centre).abs() <= 1.0,
                    "the {surface} {title:?} chip is centred on the header line: {chip_centre} vs {text_centre} (light={light})"
                );
            }
        }
    }
}

/// A full root frame with the pointer published, so a popup can record that
/// the wheel is over its own surface.
fn render_root_with_cursor(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    size: Vector2F,
    cursor: Vector2F,
) -> Vec<RenderCommand> {
    use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::render::Renderer;

    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    ctx.cursor_position = cursor;
    ctx.cursor_inside = true;
    root.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

/// The popover takes a window-relative cap (70% / the room below its anchor)
/// and keeps its title pinned while the body scrolls.
#[test]
fn overview_popover_caps_to_the_window_and_pins_its_header() {
    use goble_ui::elements::popover;

    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    seed_overview_live(&state);
    seed_overview_sections(&state);
    {
        let mut s = state.borrow_mut();
        *s.chrome_overview_open.borrow_mut() = true;
        s.overview_scroll.borrow_mut().reset();
    }
    let size = vec2f(1100.0, 520.0);
    let commands = render_element(&mut root, size, &app);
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
        .expect("the Overview popover casing");
    assert!(
        panel.height() <= popover::max_height(size.y) + 0.01,
        "the panel takes at most the window share: {panel:?}"
    );
    assert!(
        panel.max_y() <= size.y - popover::EDGE_MARGIN + 0.01,
        "the panel stays inside the window: {panel:?}"
    );
    let in_panel = |origin: Vector2F| {
        origin.x >= panel.min_x()
            && origin.x <= panel.max_x()
            && origin.y >= panel.min_y()
            && origin.y <= panel.max_y()
    };
    let find = |commands: &[RenderCommand], needle: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == needle && in_panel(*origin) => {
                Some(*origin)
            }
            _ => None,
        })
    };
    let title = find(&commands, "Overview").expect("the popover title");
    let terminal = find(&commands, "Terminal").expect("a body row below the title");
    assert!(
        title.y < terminal.y,
        "the pinned title starts above the rows: {title:?} vs {terminal:?}"
    );

    // Scroll the body: the title stays put and the rows move under it.
    let mut ctx = EventContext;
    let over_panel = vec2f(
        panel.min_x() + panel.width() / 2.0,
        panel.min_y() + panel.height() / 2.0,
    );
    // The panel records whether the pointer is inside it while it paints; that
    // is the frame the wheel is routed by.
    let _ = render_root_with_cursor(&mut root, &app, size, over_panel);
    assert!(
        root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, -60.0),
                precise: false,
            },
            &mut ctx,
            &app,
        ),
        "the wheel belongs to the Overview body"
    );
    let commands = render_element(&mut root, size, &app);
    let title_after = find(&commands, "Overview").expect("the title after the scroll");
    let terminal_after = find(&commands, "Terminal").expect("the body row after the scroll");
    assert!(
        (title_after.y - title.y).abs() < 0.01,
        "the title is pinned: {} -> {}",
        title.y,
        title_after.y
    );
    assert!(
        terminal_after.y < terminal.y - 10.0,
        "the rows scroll under the pinned title: {} -> {}",
        terminal.y,
        terminal_after.y
    );
}

/// HP: the right side-panel Overview/list is on the sidebar conversation row's
/// type scale, not a bespoke one. Its row labels and section titles are the
/// sidebar's 14 pt/20 pt label, and every muted cell (row meta, section count,
/// See all, empty hint) is the sidebar's muted 12 pt/16 pt description type.
/// The sidebar and the side panel are rendered together, so the comparison is
/// between the two live surfaces in the same frame, in dark and light.
#[test]
fn side_panel_overview_type_matches_the_sidebar_label_and_muted_scale() {
    use goble_ui::elements::conversation_list_item::{
        SIDEBAR_MUTED_LINE, SIDEBAR_MUTED_SIZE, SIDEBAR_TITLE_LINE, SIDEBAR_TITLE_SIZE,
    };
    use goble_ui::platform::text_atlas::FontWeight;

    type Label = (Vector2F, f32, FontWeight, f32);
    let size = vec2f(1200.0, 1400.0);
    let sidebar_width = crate::ui::SIDEBAR_WIDTH;
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, _dir) = app_root_for(&app);
        seed_overview_sections(&state);
        {
            let mut s = state.borrow_mut();
            // A real sidebar conversation row plus a stored workspace with no
            // sessions: the frame carries the row label and the muted hint the
            // side panel must match.
            s.conversations = vec![goble_ui::elements::ConversationEntry::new(
                "type-parity-1",
                "Fix checkout totals",
                "both fixes in",
                "4min",
            )
            .with_folder("Conversations")];
            s.conversations_expanded = true;
            s.sidebar_workspaces = vec![crate::state::SidebarWorkspace::new(
                "/tmp/sideoverviewtype-empty-workspace",
            )];
            // More than four side questions so the section draws its See all
            // line, the last muted cell in the launcher.
            let side = s
                .pane_runtime
                .entry(crate::state::SIDE_AGENT_PANE_ID)
                .or_default();
            for question in ["Fifth question", "Sixth question"] {
                side.messages.push(goble_ui::ChatMessage::new(
                    goble_ui::ChatRole::User,
                    vec![goble_ui::ChatFragment::text(question)],
                ));
            }
        }
        let commands = render_element(&mut root, size, &app);
        let labels = |text: &str| -> Vec<Label> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText {
                        text: drawn,
                        origin,
                        font_size,
                        line_height,
                        font_weight,
                        ..
                    } if drawn == text => Some((*origin, *font_size, *font_weight, *line_height)),
                    _ => None,
                })
                .collect()
        };
        let in_sidebar = |label: &Label| label.0.x < sidebar_width;
        let in_side_panel = |label: &Label| label.0.x > sidebar_width;
        let one = |text: &str, region: &dyn Fn(&Label) -> bool| -> Label {
            let mut found: Vec<Label> = labels(text).into_iter().filter(|l| region(l)).collect();
            assert_eq!(
                found.len(),
                1,
                "one {text:?} label: {found:?} (light={light})"
            );
            found.remove(0)
        };

        // The sidebar conversation row's label: 14/20 regular. The sidebar's
        // section header is the same type.
        let sidebar_row = one("Fix checkout totals", &in_sidebar);
        let sidebar_section = one("Projects", &in_sidebar);
        for (what, label) in [("row", sidebar_row), ("section", sidebar_section)] {
            assert!(
                (label.1 - SIDEBAR_TITLE_SIZE).abs() < 0.01,
                "the sidebar {what} label is {SIDEBAR_TITLE_SIZE}pt: {} (light={light})",
                label.1
            );
            assert!(
                (label.3 - SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE).abs() < 0.001,
                "the sidebar {what} label keeps the {SIDEBAR_TITLE_LINE}pt line: {} (light={light})",
                label.3
            );
            assert_eq!(label.2, FontWeight::Regular, "the sidebar {what} weight");
        }

        // Sidebar muted description/hint: the stored workspace's empty row.
        let sidebar_muted = one("No conversations yet", &in_sidebar);
        assert!(
            (sidebar_muted.1 - SIDEBAR_MUTED_SIZE).abs() < 0.01,
            "the sidebar hint is {SIDEBAR_MUTED_SIZE}pt: {} (light={light})",
            sidebar_muted.1
        );
        assert!(
            (sidebar_muted.3 - SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE).abs() < 0.001,
            "the sidebar hint keeps the {SIDEBAR_MUTED_LINE}pt line: {} (light={light})",
            sidebar_muted.3
        );

        // Every side-panel label/section title uses the sidebar row's label
        // type; no smaller section caption remains.
        let workflows = one("Workflows", &in_side_panel);
        let side_row = one("Nightly reliability digest", &in_side_panel);
        for (what, label) in [("section title", workflows), ("row label", side_row)] {
            assert!(
                (label.1 - sidebar_row.1).abs() < 0.01,
                "the side-panel {what} is the sidebar row's {}pt: {} (light={light})",
                sidebar_row.1,
                label.1
            );
            assert!(
                (label.3 - sidebar_row.3).abs() < 0.001,
                "the side-panel {what} keeps the sidebar's {}pt line: {} (light={light})",
                sidebar_row.3,
                label.3
            );
            assert_eq!(
                label.2, sidebar_row.2,
                "the side-panel {what} keeps the sidebar row's weight (light={light})"
            );
        }

        // The muted cells are the sidebar's muted type, not a smaller caption:
        // the card's "Open" meta, the section count and See all.
        let open = one("Open", &in_side_panel);
        let count = labels("2")
            .into_iter()
            .filter(|label| label.0.x > workflows.0.x && (label.0.y - workflows.0.y).abs() < 4.0)
            .min_by(|left, right| left.0.x.total_cmp(&right.0.x))
            .unwrap_or_else(|| panic!("the Workflows count: light={light}"));
        let see_all = one("See all", &in_side_panel);
        for (what, label) in [
            ("card meta", open),
            ("section count", count),
            ("See all", see_all),
        ] {
            assert!(
                (label.1 - sidebar_muted.1).abs() < 0.01,
                "the side-panel {what} is the sidebar muted {}pt: {} (light={light})",
                sidebar_muted.1,
                label.1
            );
            assert!(
                (label.3 - sidebar_muted.3).abs() < 0.001,
                "the side-panel {what} keeps the sidebar muted {}pt line: {} (light={light})",
                sidebar_muted.3,
                label.3
            );
            assert_eq!(
                label.2, sidebar_muted.2,
                "the side-panel {what} keeps the sidebar muted weight (light={light})"
            );
        }

        // The empty-hint line on a section's full page is the same muted type
        // as the sidebar hint, never a caption.
        {
            let mut s = state.borrow_mut();
            s.conversation_artifacts.clear();
            s.open_overview_section_page("artifacts");
        }
        let commands = render_element(&mut root, size, &app);
        let empty = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    line_height,
                    font_weight,
                    ..
                } if text == "No artifacts" && origin.x > sidebar_width => {
                    Some((*font_size, *font_weight, *line_height))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the empty Artifacts hint: light={light}"));
        assert!(
            (empty.0 - sidebar_muted.1).abs() < 0.01 && (empty.2 - sidebar_muted.3).abs() < 0.001,
            "the side-panel empty hint is the sidebar muted type: {empty:?} vs {sidebar_muted:?} \
             (light={light})"
        );
        assert_eq!(
            empty.1, sidebar_muted.2,
            "the side-panel empty hint keeps the sidebar muted weight (light={light})"
        );
    }
}

/// HQ: every side-panel Overview header folds and unfolds from a click on the
/// header row itself, not only from the tiny title/chevron target. The count
/// chip sits on the same row and is one of the clicks exercised here.
#[test]
fn side_panel_overview_section_headers_toggle_on_click() {
    // The header label, a distinctive fragment of its first live row, and the
    // shared fold key.
    const SECTIONS: [(&str, &str, &str); 5] = [
        (
            "Workflows",
            "Nightly reliability digest",
            "chrome.overview.workflows",
        ),
        (
            "Subagents",
            "Audit the desktop overview card geometry",
            "chrome.overview.subagents",
        ),
        (
            "Artifacts",
            "Q4 reliability review",
            "chrome.overview.artifacts",
        ),
        (
            "Side Questions",
            "How do I reconcile the desktop workspace state",
            "chrome.overview.side-questions",
        ),
        (
            "Background Tasks",
            "Render the overview with every live section",
            "chrome.overview.background-tasks",
        ),
    ];
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, _dir) = app_root_for(&app);
        seed_overview_sections(&state);
        for (header, row, key) in SECTIONS {
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            assert!(
                texts.iter().any(|text| text.contains(row)),
                "the expanded {header} section draws {row:?}: {texts:?} (light={light})"
            );
            // The count chip is the first text cell to the right of the header
            // label on the same line: clicking it is a click on the header row.
            let header_x = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == header => Some(*origin),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {header} header (light={light})"));
            let count = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { origin, .. }
                        if origin.x > header_x.x && (origin.y - header_x.y).abs() < 8.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .min_by(|left, right| left.x.total_cmp(&right.x))
                .unwrap_or_else(|| panic!("the {header} count chip (light={light})"));

            click(&mut root, &app, count + vec2f(1.0, 1.0));
            assert!(
                state.borrow().collapsed_sections.contains(key),
                "clicking the {header} header row folds it (light={light})"
            );
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            assert!(
                texts.iter().any(|text| text == header),
                "the folded {header} keeps its header: {texts:?} (light={light})"
            );
            assert!(
                !texts.iter().any(|text| text.contains(row)),
                "the folded {header} hides {row:?}: {texts:?} (light={light})"
            );

            // The same row click expands it again.
            let count = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { origin, .. }
                        if origin.x > header_x.x && (origin.y - header_x.y).abs() < 8.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .min_by(|left, right| left.x.total_cmp(&right.x))
                .unwrap_or_else(|| panic!("the folded {header} count chip (light={light})"));
            click(&mut root, &app, count + vec2f(1.0, 1.0));
            assert!(
                !state.borrow().collapsed_sections.contains(key),
                "the second {header} header-row click expands it (light={light})"
            );
            let texts = drawn_texts(&render_element(&mut root, vec2f(1200.0, 1400.0), &app));
            assert!(
                texts.iter().any(|text| text.contains(row)),
                "the expanded {header} draws {row:?} again: {texts:?} (light={light})"
            );
        }
    }
}

/// HQ: a section with no items is omitted from the side-panel Overview too;
/// Workflows must not render its header or rule when there is no workflow.
#[test]
fn side_panel_overview_omits_empty_workflows() {
    for light in [false, true] {
        let mut app = AppContext::default();
        if light {
            app.theme = goble_ui::theme::Theme::light();
        }
        let (mut root, state, _dir) = app_root_for(&app);
        seed_overview_sections(&state);
        state.borrow_mut().workflows.clear();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            !texts.iter().any(|text| text == "Workflows"),
            "the empty Workflows header is omitted: {texts:?} (light={light})"
        );
        assert!(
            !texts
                .iter()
                .any(|text| text.contains("Nightly reliability digest")),
            "the empty Workflows body is omitted: {texts:?} (light={light})"
        );
        for present in [
            "Subagents",
            "Artifacts",
            "Side Questions",
            "Background Tasks",
        ] {
            assert!(
                texts.iter().any(|text| text == present),
                "{present} still draws while Workflows is empty: {texts:?} (light={light})"
            );
        }
    }
}
