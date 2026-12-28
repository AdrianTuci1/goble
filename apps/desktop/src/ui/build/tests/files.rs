use super::helpers::*;
use super::*;
use goble_ui::theme::Theme;

/// 322: the workspace Explorer reads its tree and a file row opens that
/// file in the side panel.
#[test]
fn the_workspace_explorer_lists_real_rows_and_opens_a_file_sideways() {
    let app = AppContext::default();
    let (mut root, state, dir) = app_root();
    let file = dir.path().join("alpha.txt");
    std::fs::write(&file, "hello").expect("seed explorer file");
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.spaces[0].set_leaf_kind(1, crate::state::PaneKind::Explorer);
        s.pane_sessions.entry(1).or_default().path = dir.path().to_string_lossy().to_string();
    }
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "alpha.txt" => Some(*origin),
            _ => None,
        })
        .expect("the explorer lists the real file");
    click(&mut root, &app, origin + vec2f(10.0, 5.0));
    assert_eq!(
        state.borrow().side_file.as_deref(),
        Some(file.to_string_lossy().as_ref()),
        "the file row opens the file in the side panel"
    );
    assert!(
        state.borrow().right_sidebar_open,
        "opening a file reveals the side panel"
    );
}

/// 1323/1324/1327: the root row is `tmp`, never `/tmp/...`, at the same
/// 28pt row pitch and 14pt label as the entries under it, with its folder
/// glyph at the shared 16pt icon size.
#[test]
fn the_files_tree_root_row_is_the_folder_name_with_the_shared_row_style() {
    let app = AppContext::default();
    let (mut root, _state, _workspace, work) = files_tree_fixture(&app);
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);

    let root_label = tree_label(&commands, "tmp");
    let child_label = tree_label(&commands, "folder_00");
    assert!(
        root_label.x > 0.0,
        "the root row keeps the tree's side padding: {root_label:?}"
    );
    assert!(
        root_label.x < child_label.x,
        "the root row sits above its indented children: {root_label:?} {child_label:?}"
    );
    let pitch = child_label.y - root_label.y;
    assert!(
        (pitch - 28.0).abs() < 0.5,
        "the root row is the same 28pt row as the entries: pitch {pitch}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, size, origin, .. }
                if name == "folder"
                    && (*size - 16.0).abs() < 0.01
                    && (origin.y - root_label.y).abs() < 20.0
        )),
        "the root row carries the shared 16pt folder glyph"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, size, origin, .. }
                if name == "chevron-right"
                    && (*size - 12.0).abs() < 0.01
                    && (origin.y - root_label.y).abs() < 20.0
        )),
        "the root row carries its own disclosure chevron"
    );
    let absolute = work.to_string_lossy().to_string();
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == &absolute
        )),
        "the tree never draws the absolute working-directory path"
    );
}

/// 1325/1327: a press on the root row expands every folder; the trailing
/// collapse-all control folds them all again, and a single folder row still
/// toggles only itself.
#[test]
fn the_files_tree_root_row_folds_every_folder_and_the_control_collapses_all() {
    let app = AppContext::default();
    let (mut root, state, _workspace, work) = files_tree_fixture(&app);
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    click(
        &mut root,
        &app,
        tree_label(&commands, "tmp") + vec2f(2.0, 2.0),
    );

    let expanded = state.borrow().explorer_expanded.clone();
    for dir in ["src", "nested", "nested/deep"] {
        assert!(
            expanded.contains(&work.join(dir).to_string_lossy().to_string()),
            "the root row opens {dir}: {expanded:?}"
        );
    }
    assert!(
        expanded.len() > 60,
        "the root row opens the whole tree, not just one level: {}",
        expanded.len()
    );

    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let collapse = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == "chevrons-up-down" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the root row carries the collapse-all control");
    click(&mut root, &app, collapse + vec2f(6.0, 6.0));
    assert!(
        state.borrow().explorer_expanded.is_empty(),
        "the trailing control collapses every folder"
    );

    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    click(
        &mut root,
        &app,
        tree_label(&commands, "folder_00") + vec2f(2.0, 2.0),
    );
    let expanded = state.borrow().explorer_expanded.clone();
    assert_eq!(
        expanded,
        HashSet::from([work.join("folder_00").to_string_lossy().to_string()]),
        "an individual folder still toggles only itself"
    );
}

/// 1326/1327: the root row stays at the same window position while the
/// list under it scrolls. It is drawn above the scroll region, flush on it,
/// so no scrolled row can paint through a gap.
#[test]
fn the_files_tree_root_row_is_pinned_while_the_list_scrolls() {
    let app = AppContext::default();
    let (mut root, state, _workspace, _work) = files_tree_fixture(&app);
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let before = tree_label(&commands, "tmp");

    let scroll = state.borrow().explorer_scroll.clone();
    let max = scroll.borrow().max_offset();
    assert!(max > 100.0, "the fixture's tree scrolls: max {max}");
    scroll.borrow_mut().scroll_by(max);

    assert!(
        scroll.borrow().offset() > 100.0,
        "the list's offset really moved: {}",
        scroll.borrow().offset()
    );
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    let after = tree_label(&commands, "tmp");
    assert_eq!(
        after, before,
        "the root row is pinned at the tree's top while the list moves"
    );
    let last = tree_label(&commands, "folder_59");
    assert!(
        last.y > after.y,
        "a scrolled row paints below the pinned row: {last:?} {after:?}"
    );
}

/// AG: Escape hides the topmost floating file window; the pane docks back
/// into the layout instead of disappearing from the tree.
#[test]
fn escape_docks_the_floating_file_window() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let pane = {
        let mut s = state.borrow_mut();
        assert!(s.open_file_in_floating("/tmp/float.rs".to_string(), None));
        s.active_pane_id
    };
    assert!(state.borrow().spaces[0].is_floating_overlay(pane));
    let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
    assert_eq!(
        commands
            .iter()
            .filter(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "float.rs"
            ))
            .count(),
        1,
        "the floating file window has exactly one title/breadcrumb bar"
    );
    let mut ctx = EventContext;
    let handled = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: Default::default(),
        },
        &mut ctx,
        &app,
    );
    assert!(handled);
    assert!(!state.borrow().spaces[0].is_floating_overlay(pane));
}

/// 861/864: the markdown viewer adds one 6 px inset, not the old outer +
/// inner double pad. The file topbar's path starts at 8 px, so a heading
/// starting 6 px from the same edge can differ from it by at most a couple
/// of points; a doubled pad would put it ~14 px farther in.
#[test]
fn a_markdown_file_view_has_one_six_pixel_inset() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("report.md");
    std::fs::write(&path, "# PPO training report\n\nBody.\n").expect("write");
    let path = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::FileTab];
        s.active_side_tab = 0;
        s.side_file = Some(path.clone());
        s.side_file_tab = Some(path);
        s.side_file_formatted = true;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let x = |predicate: &dyn Fn(&str) -> bool| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if predicate(text) => Some(origin.x),
                _ => None,
            })
            .expect("text is drawn")
    };
    let heading = x(&|text| text == "PPO training report");
    let path_x = x(&|text| text.starts_with('/') || text.starts_with('…'));
    let panel_left = side_panel_content_left(&commands, &app, vec2f(1200.0, 1400.0));
    let inset = heading - panel_left;
    assert!(
        (5.0..=7.0).contains(&inset),
        "one 6 px inset from the tab edge: heading {heading}, tab {panel_left}, \n             inset {inset} (path at {path_x})"
    );
}

/// 1289: the side-panel file page paints the app `Bg` across both the tree
/// column and the viewer, not the shell `Surface` and not the panel's
/// `ContentBg`. A custom background makes the three tones distinguishable.
#[test]
fn a_side_file_tab_paints_the_app_background() {
    let bg = ColorU::hex(0x20262e);
    let theme = goble_ui::theme::Theme::dark().with_overrides(None, None, None, Some(bg), None);
    let app = AppContext {
        theme,
        ..AppContext::default()
    };
    let (mut root, state, _dir, _desktop) = app_root_for_with_desktop(&app);
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n").unwrap();
    {
        let mut s = state.borrow_mut();
        s.open_file_tab(dir.path().join("src/lib.rs").to_string_lossy().to_string());
        s.side_file_tree_open = true;
        *s.side_file_tree_width.borrow_mut() = 220.0;
    }
    let size = vec2f(1200.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    let background = app.theme.color(ColorToken::Bg);
    let surface = app.theme.color(ColorToken::Surface);
    let content = app.theme.color(ColorToken::ContentBg);
    assert_eq!(background, bg);
    assert_ne!(background, surface, "the test can tell Bg from Surface");
    assert_eq!(content, bg, "ContentBg follows Bg unless overridden");
    for point in [vec2f(size.x - 150.0, 400.0), vec2f(size.x - 360.0, 400.0)] {
        assert_eq!(
            topmost_fill(&commands, point),
            Some(background),
            "the file panel paints Bg at {point:?}"
        );
    }
}

/// 1611: a file opened from chat draws one chip named for the file, never a
/// generic "Files" chip. The second file from chat updates that same chip to
/// its own name.
#[test]
fn a_file_opened_from_chat_draws_only_its_filename_chip() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let dir = tempfile::tempdir().expect("temp dir");
    let first = dir.path().join("first.rs");
    let second = dir.path().join("second.rs");
    std::fs::write(&first, "fn first() {}\n").expect("write");
    std::fs::write(&second, "fn second() {}\n").expect("write");
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Agent, SideTabKind::Files];
        s.active_side_tab = 1;
        s.set_active_pane_path(dir.path().to_string_lossy().to_string());
        s.open_file_from_chat(first.to_string_lossy().to_string());
    }
    let strip_texts = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.y >= crate::ui::chrome::TITLE_BAR_HEIGHT
                        && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    };
    let commands = render_element(&mut root, vec2f(1200.0, 1000.0), &app);
    let strip = strip_texts(&commands);
    assert!(
        strip.iter().any(|text| text == "first.rs"),
        "the chip names the file: {strip:?}"
    );
    assert!(
        !strip.iter().any(|text| text == "Files"),
        "no generic Files chip: {strip:?}"
    );

    state
        .borrow_mut()
        .open_file_from_chat(second.to_string_lossy().to_string());
    let commands = render_element(&mut root, vec2f(1200.0, 1000.0), &app);
    let strip = strip_texts(&commands);
    assert!(
        strip.iter().any(|text| text == "second.rs"),
        "the second file updates the file chip: {strip:?}"
    );
    assert!(
        !strip.iter().any(|text| text == "first.rs"),
        "the file chip no longer names the first file: {strip:?}"
    );
    assert!(
        !strip.iter().any(|text| text == "Files"),
        "still no generic Files chip: {strip:?}"
    );
}

/// 1299/1300: the file tab's topbar magnifier opens the Find band under
/// that topbar; typing a query highlights every match in the code and the
/// label names the first of them.
#[test]
fn the_file_find_bar_opens_from_the_topbar_and_highlights_every_match() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let path = _dir.path().join("find_me.txt");
    std::fs::write(&path, "value one\nvalue_two\nvalued\nother\n").expect("write");
    {
        let mut s = state.borrow_mut();
        s.open_file_tab(path.to_string_lossy().to_string());
        s.side_file_tree_open = false;
        s.active_side_tab = s
            .side_tabs
            .iter()
            .position(|tab| *tab == SideTabKind::FileTab)
            .unwrap_or(0);
    }
    let size = vec2f(1200.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    // The side panel's file topbar ellipsis opens the actions menu; Find is a
    // menu row there now.
    let topbar_top = crate::ui::chrome::TOP_CHROME_HEIGHT;
    let topbar_bottom = topbar_top + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT;
    let menu = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if *name == "dots-vertical"
                    && origin.x > size.x * 0.55
                    && origin.y >= topbar_top
                    && origin.y < topbar_bottom =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the file topbar draws its menu control");
    click(&mut root, &app, menu + vec2f(6.0, 6.0));
    let commands = render_element(&mut root, size, &app);
    let find = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Find in file" => Some(*origin),
            _ => None,
        })
        .expect("the file actions menu draws Find in file");
    click(&mut root, &app, find + vec2f(12.0, 6.0));

    let commands = render_element(&mut root, size, &app);
    let opened = drawn_texts(&commands);
    for text in ["Find", "Aa", "ab", ".*", "No Results"] {
        assert!(
            opened.iter().any(|drawn| drawn == text),
            "the open Find band draws {text:?}: {opened:?}"
        );
    }

    state.borrow_mut().set_file_find_query("value".to_string());
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "1 of 3"),
        "the query names the first of its three matches: {texts:?}"
    );
    let selection = app.theme.color(ColorToken::Selection);
    let accent = goble_ui::elements::live_accent(&app);
    let active = accent.mix(&app.theme.color(ColorToken::Bg), 0.80);
    let bands = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect {
                    color,
                    corner_radius,
                    ..
                } if *color == selection && (*corner_radius - 2.0).abs() < 0.01
            )
        })
        .count();
    let current = commands
        .iter()
        .filter(
            |command| matches!(command, RenderCommand::FillRect { color, .. } if *color == active),
        )
        .count();
    assert_eq!(bands, 2, "the two non-current matches get selection bands");
    assert_eq!(current, 1, "the current match gets the stronger band");
    assert!(
        texts.iter().any(|text| text.contains("value_two")),
        "the code is still drawn under the bands: {texts:?}"
    );
}

/// 1299/1300: `Aa`, `ab` and `.*` rerun the search, and a query with no
/// match says No Results.
#[test]
fn the_file_find_toggles_rerun_and_report_no_results() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let path = _dir.path().join("find_toggles.txt");
    std::fs::write(&path, "value one\nvalue_two\nvalued\nother\n").expect("write");
    {
        let mut s = state.borrow_mut();
        s.open_file_tab(path.to_string_lossy().to_string());
        s.side_file_tree_open = false;
        s.open_file_find();
        s.set_file_find_query("VALUE".to_string());
    }
    let size = vec2f(1200.0, 1000.0);
    let label = |state: &Rc<RefCell<crate::state::UiState>>, root: &mut Box<dyn Element>| {
        let commands = render_element(root, size, &app);
        drawn_texts(&commands)
    };
    assert!(
        label(&state, &mut root).iter().any(|text| text == "1 of 3"),
        "the default search is case-insensitive"
    );

    state.borrow_mut().toggle_file_find_case();
    let case_sensitive = label(&state, &mut root);
    assert!(
        case_sensitive.iter().any(|text| text == "No Results"),
        "Aa makes the uppercase query miss: {case_sensitive:?}"
    );
    state.borrow_mut().toggle_file_find_case();
    assert!(label(&state, &mut root).iter().any(|text| text == "1 of 3"));

    state.borrow_mut().set_file_find_query("value".to_string());
    state.borrow_mut().toggle_file_find_whole_word();
    let whole = label(&state, &mut root);
    assert!(
        whole.iter().any(|text| text == "1 of 1"),
        "ab only matches the standalone word: {whole:?}"
    );

    state.borrow_mut().toggle_file_find_whole_word();
    state
        .borrow_mut()
        .set_file_find_query("value_[a-z]+".to_string());
    state.borrow_mut().toggle_file_find_regex();
    let regex = label(&state, &mut root);
    assert!(
        regex.iter().any(|text| text == "1 of 1"),
        ".* runs the query as a regex: {regex:?}"
    );
}

/// 1300: next and previous move the current match and scroll the code to
/// it; the first match of a new query is revealed too.
#[test]
fn the_file_find_next_and_previous_move_and_scroll_to_the_match() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let path = _dir.path().join("find_long.txt");
    let body: String = (0..240)
        .map(|line| match line {
            100 => "needle first\n".to_string(),
            200 => "needle second\n".to_string(),
            other => format!("line {other}\n"),
        })
        .collect();
    std::fs::write(&path, body).expect("write");
    {
        let mut s = state.borrow_mut();
        s.open_file_tab(path.to_string_lossy().to_string());
        s.side_file_tree_open = false;
    }
    let size = vec2f(1200.0, 1000.0);
    let _ = render_element(&mut root, size, &app);
    {
        let mut s = state.borrow_mut();
        s.open_file_find();
        s.set_file_find_query("needle".to_string());
    }
    let first = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&first).iter().any(|text| text == "1 of 2"),
        "the query starts on its first match"
    );
    let offset = state
        .borrow()
        .file_scroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .expect("the viewer scroll")
        .borrow()
        .offset();
    assert!(
        offset > 0.0,
        "the first match was scrolled into view: {offset}"
    );
    assert!(
        drawn_texts(&first)
            .iter()
            .any(|text| text.contains("needle first")),
        "the first match's line is drawn"
    );

    state.borrow_mut().next_file_find();
    let second = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&second).iter().any(|text| text == "2 of 2"),
        "next steps to the second match"
    );
    let second_lines = drawn_texts(&second);
    assert!(
        second_lines
            .iter()
            .any(|text| text.contains("needle second")),
        "the second match is drawn after the scroll: {second_lines:?}"
    );
    assert!(
        !second_lines
            .iter()
            .any(|text| text.contains("needle first")),
        "the first match has scrolled out: {second_lines:?}"
    );
    let second_offset = state
        .borrow()
        .file_scroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .expect("the viewer scroll")
        .borrow()
        .offset();
    assert!(
        second_offset > offset,
        "next scrolled further down the file: {offset} -> {second_offset}"
    );

    state.borrow_mut().previous_file_find();
    let back = render_element(&mut root, size, &app);
    let back_lines = drawn_texts(&back);
    assert!(back_lines.iter().any(|text| text == "1 of 2"));
    assert!(
        back_lines.iter().any(|text| text.contains("needle first")),
        "previous returns to the first match: {back_lines:?}"
    );
    let back_offset = state
        .borrow()
        .file_scroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .expect("the viewer scroll")
        .borrow()
        .offset();
    assert!(
        back_offset < second_offset,
        "previous scrolled back up: {second_offset} -> {back_offset}"
    );
}

/// 1300: closing the Find bar restores the plain code view.
#[test]
fn closing_the_file_find_bar_restores_the_code_view() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let path = _dir.path().join("find_close.txt");
    std::fs::write(&path, "value one\nvalue two\n").expect("write");
    {
        let mut s = state.borrow_mut();
        s.open_file_tab(path.to_string_lossy().to_string());
        s.side_file_tree_open = false;
        s.open_file_find();
        s.set_file_find_query("value".to_string());
    }
    let size = vec2f(1200.0, 1000.0);
    let open = render_element(&mut root, size, &app);
    assert!(drawn_texts(&open).iter().any(|text| text == "1 of 2"));
    let selection = app.theme.color(ColorToken::Selection);
    assert!(
        open.iter().any(|command| matches!(command, RenderCommand::FillRect { color, .. } if *color == selection)),
        "the open bar paints match bands"
    );

    state.borrow_mut().close_file_find();
    let closed = render_element(&mut root, size, &app);
    let texts = drawn_texts(&closed);
    assert!(
        !texts
            .iter()
            .any(|text| text == "Aa" || text == "No Results" || text == "1 of 2"),
        "the band is gone: {texts:?}"
    );
    assert!(
        !closed.iter().any(|command| matches!(command, RenderCommand::FillRect { color, .. } if *color == selection)),
        "the match bands are gone"
    );
    assert!(
        texts.iter().any(|text| text.contains("value one")),
        "the code is still there: {texts:?}"
    );
}

/// 937/940: the side-panel file tab draws its viewer flush to the tab. The
/// 937/940: the side-panel file tab draws its viewer flush to the tab. The
/// content background's left edge is the tab's content edge; the line
/// number gutter starts on that same edge (it used to start 8 pt in, on the
/// wrapper's inset).
#[test]
fn a_side_file_tab_draws_its_viewer_flush_to_the_tab() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("flush.rs");
    let text: String = (0..80)
        .map(|i| format!("fn line_{i:03}() {{}}\n"))
        .collect();
    std::fs::write(&path, text).expect("write");
    let path = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.open_file_tab(path);
        s.side_file_tree_open = false;
    }
    let size = vec2f(1200.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    let panel_left = side_panel_content_left(&commands, &app, size);
    let gutter_x = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "    1 " => Some(origin.x),
            _ => None,
        })
        .expect("the first line's gutter is drawn");
    assert!(
        (gutter_x - panel_left).abs() < 0.6,
        "the file viewer is flush with the tab: gutter {gutter_x}, tab {panel_left}"
    );
}

/// 938/940: the side file tab scrolls its own content, not the tab or the
/// tree: the wheel moves the viewer through a long file to its last line,
/// the offset survives the next frame, and opening another file starts the
/// new view at its first line.
#[test]
fn a_side_file_tab_scrolls_to_the_end_and_resets_for_a_new_file() {
    use goble_ui::elements::PaintContext;
    use goble_ui::render::Renderer;

    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("long.txt");
    let lines = 600;
    let text: String = (0..lines)
        .map(|i| format!("let value_{i:03} = compute({i});\n"))
        .collect();
    std::fs::write(&path, text).expect("write");
    let path = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.open_file_tab(path.clone());
        s.side_file_tree_open = false;
    }
    let size = vec2f(1200.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    let panel_left = side_panel_content_left(&commands, &app, size);
    let scroll = state
        .borrow()
        .file_scroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the side file viewer has a persistent scroll state");
    assert!(
        scroll.borrow().max_offset() > 0.0,
        "a {lines}-line file runs past the tab's viewport"
    );

    // Wheel over the viewer, after a paint that tells it where the pointer
    // is (wheel events carry no position).
    let at = vec2f(panel_left + 120.0, 500.0);
    let mut paint = PaintContext::new(Renderer::new());
    paint.cursor_position = at;
    paint.cursor_inside = true;
    root.paint(Vector2F::zero(), &mut paint, &app);
    let mut ctx = EventContext;
    root.dispatch_event(&DispatchedEvent::MouseMove { position: at }, &mut ctx, &app);
    assert!(root.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: Vector2F::new(0.0, -240.0),
            precise: true,
            position: None,
        },
        &mut ctx,
        &app,
    ));
    assert!(
        scroll.borrow().offset() > 0.0,
        "the wheel moves the side file viewer"
    );
    assert!(root.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: Vector2F::new(0.0, -1_000_000.0),
            precise: true,
            position: None,
        },
        &mut ctx,
        &app,
    ));
    assert_eq!(
        scroll.borrow().offset(),
        scroll.borrow().max_offset(),
        "the wheel reaches the end of the file"
    );

    // The next frame rebuilds the element tree; the same handle and offset
    // must survive it, and the last line must be what the window draws.
    let commands = render_element(&mut root, size, &app);
    let last_line = lines - 1;
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. }
                if text.contains(&format!("let value_{last_line:03}"))
        )),
        "the end of the file is drawn: line {last_line}"
    );
    assert!(
        scroll.borrow().offset() > 0.0,
        "the offset persists across the per-frame rebuild"
    );

    // A different file in the same tab starts at its first line rather
    // than inheriting the previous file's offset.
    let other = dir.path().join("other.txt");
    std::fs::write(&other, "one\ntwo\nthree\n").expect("write");
    state
        .borrow_mut()
        .open_file_tab(other.to_string_lossy().to_string());
    let reset = state
        .borrow()
        .file_scroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the viewer keeps a state for the new file");
    assert_eq!(
        reset.borrow().offset(),
        0.0,
        "a new file opens at its first line"
    );
}

/// 938/939: the right-hand tree keeps its own scroll. A wheel over the tree
/// moves the tree's list; it neither scrolls the file behind it nor moves
/// under a file-wheel gesture.
#[test]
fn a_side_file_tab_scrolls_the_tree_independently() {
    use goble_ui::elements::PaintContext;
    use goble_ui::render::Renderer;

    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let dir = tempfile::tempdir().expect("temp dir");
    for i in 0..140 {
        std::fs::write(dir.path().join(format!("file_{i:03}.txt")), "x\n").expect("write");
    }
    let path = dir.path().join("file_000.txt");
    let path = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(dir.path().to_string_lossy().to_string());
        s.open_file_tab(path);
        s.side_file_tree_open = true;
        *s.side_file_tree_width.borrow_mut() = 232.0;
    }
    let size = vec2f(1200.0, 1000.0);
    let commands = render_element(&mut root, size, &app);
    let panel_left = side_panel_content_left(&commands, &app, size);
    let file_scroll = state
        .borrow()
        .file_scroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the file viewer has a scroll state");
    let tree_scroll = state.borrow().explorer_scroll.clone();
    assert!(
        tree_scroll.borrow().max_offset() > 0.0,
        "140 rows run past the tree column"
    );
    assert!(
        file_scroll.borrow().offset() == 0.0,
        "the file starts at its first line"
    );

    // The tree is the right column; a pointer deep in it is over the tree,
    // not the viewer.
    let at = vec2f((size.x - 60.0).max(panel_left + 300.0), 500.0);
    let mut paint = PaintContext::new(Renderer::new());
    paint.cursor_position = at;
    paint.cursor_inside = true;
    root.paint(Vector2F::zero(), &mut paint, &app);
    let mut ctx = EventContext;
    root.dispatch_event(&DispatchedEvent::MouseMove { position: at }, &mut ctx, &app);
    assert!(root.dispatch_event(
        &DispatchedEvent::Scroll {
            delta: Vector2F::new(0.0, -200.0),
            precise: true,
            position: None,
        },
        &mut ctx,
        &app,
    ));
    assert!(
        tree_scroll.borrow().offset() > 0.0,
        "the wheel over the tree scrolls the tree"
    );
    assert_eq!(
        file_scroll.borrow().offset(),
        0.0,
        "and leaves the file where it was"
    );
}

/// 842/845: the side file surface wears the window's one file topbar; the
/// viewer must not paint a second breadcrumb/title row.
#[test]
fn a_side_file_surface_paints_a_single_topbar() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("report.md");
    std::fs::write(&path, "# Report\n\nBody.\n").expect("write");
    let path = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::FileTab];
        s.active_side_tab = 0;
        s.side_file = Some(path.clone());
        s.side_file_tab = Some(path);
        s.side_file_formatted = true;
        // This test is about the one topbar; the tree beside the file is
        // covered by the file-tab tree tests.
        s.side_file_tree_open = false;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
    let texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        texts
            .iter()
            .filter(|text| text.starts_with('/') || text.starts_with('…'))
            .count(),
        1,
        "one file topbar carries the full path: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text.starts_with("… /")),
        "no nested breadcrumb bar: {texts:?}"
    );
    let kebab = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if *name == "dots-vertical"
            )
        })
        .count();
    assert_eq!(kebab, 1, "one topbar menu control, got {kebab}");
}

/// JI 2018-2021: opening a real bundled `SKILL.md` parses its YAML front matter
/// into two definition rows (`name`, `description`) above the Markdown body,
/// hides the skill UI metadata, and never draws a raw YAML block.
#[test]
fn a_skill_document_parses_front_matter_into_two_definition_rows() {
    let app = AppContext::default();
    let (mut root, state, dir) = app_root();
    let skill_dir = dir.path().join("skills/mcp-app-development");
    std::fs::create_dir_all(&skill_dir).unwrap();
    let path = skill_dir.join("SKILL.md");
    let body = goble_core::bundled_skills::get("mcp-app-development")
        .expect("the bundled skill")
        .body;
    std::fs::write(&path, body).unwrap();
    let path_string = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(dir.path().to_string_lossy().to_string());
        s.open_file_side(path_string.clone());
        s.side_file_tree_open = false;
    }
    assert!(
        state.borrow().side_file_formatted,
        "a SKILL.md opens in the formatted document view so its front matter is parsed"
    );
    let commands = render_element(&mut root, vec2f(1200.0, 1000.0), &app);
    let text_at = |needle: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                max_width,
                ..
            } if text == needle => Some((*origin, *color, *max_width)),
            _ => None,
        })
    };
    let (name_label, name_label_color, _) = text_at("name").expect("the name definition label");
    let (desc_label, desc_label_color, _) =
        text_at("description").expect("the description definition label");
    assert_eq!(
        name_label_color,
        app.theme.color(ColorToken::Muted),
        "the name label is muted"
    );
    assert_eq!(
        desc_label_color,
        app.theme.color(ColorToken::Muted),
        "the description label is muted"
    );
    assert!(
        (name_label.x - desc_label.x).abs() < 0.01,
        "the two labels share one aligned column: {name_label:?} {desc_label:?}"
    );
    // The definition rows sit directly on the document surface: no rounded
    // card fill, casing or inner padding box surrounds them.
    assert!(
        !commands.iter().any(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - 8.0).abs() < 0.01
                && name_label.x >= rect.min_x()
                && name_label.x <= rect.max_x()
                && name_label.y >= rect.min_y()
                && name_label.y <= rect.max_y() =>
            {
                true
            }
            _ => false,
        }),
        "the metadata definition rows are not wrapped in a filled card"
    );
    let (name_value, name_value_color, _) = text_at("mcp-app-development")
        .or_else(|| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    color,
                    max_width,
                    ..
                } if text.starts_with("mcp-app-development") => Some((*origin, *color, *max_width)),
                _ => None,
            })
        })
        .expect("the name value");
    assert_ne!(
        name_value_color,
        app.theme.color(ColorToken::Muted),
        "the value is primary ink beside the muted label"
    );
    assert!(
        name_value.x > name_label.x,
        "the value starts in its own column: label {name_label:?}, value {name_value:?}"
    );
    let expected_description = "Build, package and debug MCP Apps for Octomus: MCP server tools whose results render as interactive UI in the conversation, the side panel or a full page. Use when adding a UI to an MCP tool, packaging it as a plugin, or debugging an app that does not render.";
    let (desc_value, desc_value_color, desc_max_width) = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                color,
                max_width,
                ..
            } if text == expected_description => Some((*origin, *color, *max_width)),
            _ => None,
        })
        .expect("the parsed quoted description value");
    assert_eq!(
        desc_value_color,
        app.theme.color(ColorToken::Text),
        "the description value uses primary ink"
    );
    assert!(
        (desc_value.x - name_value.x).abs() < 0.01,
        "both values share one aligned column: name {name_value:?}, description {desc_value:?}"
    );
    let single_line_width =
        goble_ui::elements::text::measure_text(expected_description, 12.0, 1.4, f32::INFINITY).x;
    assert!(
        desc_max_width.is_finite() && desc_max_width < single_line_width,
        "the long description wraps on the value column: max {desc_max_width}, single line {single_line_width}"
    );

    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Developing MCP Apps"),
        "the Markdown body renders below the metadata: {texts:?}"
    );
    for raw in [
        "---",
        "metadata:",
        "icon: plug",
        "summary: \"Build MCP servers that render interactive UI in Octomus.\"",
        "disable-slash-command: true",
    ] {
        assert!(
            !texts.iter().any(|text| text == raw || text.trim() == raw),
            "no raw YAML line {raw:?} is drawn: {texts:?}"
        );
    }
    assert!(
        !texts
            .iter()
            .any(|text| text.starts_with("name:") || text.starts_with("description:")),
        "the front matter is not drawn as raw key: value lines: {texts:?}"
    );
}

/// JI 2019/2021: single/double quoted and folded descriptions parse into the
/// value column, and the metadata block stays out of the body; dark and light
/// both use the theme tokens.
#[test]
fn quoted_and_folded_skill_front_matter_render_in_dark_and_light() {
    let cases = [
        (
            "quoted",
            "---\nname: 'quoted-skill'\ndescription: \"A single quoted description that is deliberately long enough to wrap across the value column of the document metadata block while its label stays aligned on the left.\"\nmetadata:\n  icon: sparkle\n  summary: Not in the document\n---\n\n# Quoted Body\n\nNormal **markdown**.\n",
            "quoted-skill",
            "A single quoted description that is deliberately long enough to wrap across the value column of the document metadata block while its label stays aligned on the left.",
            "Quoted Body",
        ),
        (
            "folded",
            "---\nname: folded-skill\ndescription: >-\n  A folded description split over\n  several indented lines that joins\n  into one wrapped paragraph.\ndisable-slash-command: true\n---\n\n# Folded Body\n\n- one\n- two\n",
            "folded-skill",
            "A folded description split over several indented lines that joins into one wrapped paragraph.",
            "Folded Body",
        ),
    ];
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        for (case, source, expected_name, expected_description, expected_heading) in cases {
            let (mut root, state, dir) = app_root_for(&app);
            let skill_dir = dir.path().join("skills").join(case);
            std::fs::create_dir_all(&skill_dir).unwrap();
            let path = skill_dir.join("SKILL.md");
            std::fs::write(&path, source).unwrap();
            {
                let mut s = state.borrow_mut();
                s.set_active_pane_path(dir.path().to_string_lossy().to_string());
                s.open_file_side(path.to_string_lossy().to_string());
                s.side_file_tree_open = false;
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1000.0), &app);
            let texts = drawn_texts(&commands);
            assert!(
                texts.iter().any(|text| text == expected_name),
                "{label}/{case}: the parsed name value is drawn: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| text == expected_description),
                "{label}/{case}: the parsed description value is drawn: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| text == expected_heading),
                "{label}/{case}: the Markdown body renders: {texts:?}"
            );
            for hidden in [
                "metadata:",
                "icon: sparkle",
                "summary: Not in the document",
                "disable-slash-command: true",
                "---",
            ] {
                assert!(
                    !texts.iter().any(|text| text.trim() == hidden),
                    "{label}/{case}: raw YAML {hidden:?} never appears: {texts:?}"
                );
            }
            let label_cmd = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        origin,
                        color,
                        ..
                    } if text == "description" => Some((*origin, *color)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{label}/{case}: description label"));
            assert_eq!(
                label_cmd.1,
                app.theme.color(ColorToken::Muted),
                "{label}/{case}: the label uses the theme's muted token"
            );
            let value_cmd = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == expected_description =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap();
            assert!(
                value_cmd.x > label_cmd.0.x,
                "{label}/{case}: the value sits in its column"
            );
        }
    }
}

/// JI 2018/2021: a SKILL.md without front matter renders only its Markdown body
/// — no metadata block and no raw delimiters — in both themes.
#[test]
fn a_skill_without_front_matter_renders_only_the_body_in_dark_and_light() {
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, dir) = app_root_for(&app);
        let skill_dir = dir.path().join("skills").join("plain-skill");
        std::fs::create_dir_all(&skill_dir).unwrap();
        let path = skill_dir.join("SKILL.md");
        std::fs::write(
            &path,
            "# Plain Skill\n\nThis skill has **no** front matter block.\n\n- one\n- two\n",
        )
        .unwrap();
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(dir.path().to_string_lossy().to_string());
            s.open_file_side(path.to_string_lossy().to_string());
            s.side_file_tree_open = false;
        }
        let commands = render_element(&mut root, vec2f(1000.0, 800.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            texts.iter().any(|text| text == "Plain Skill"),
            "{label}: the body heading renders: {texts:?}"
        );
        assert!(
            texts
                .concat()
                .contains("This skill has no front matter block."),
            "{label}: the body paragraph renders: {texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|text| text == "name" || text == "description"),
            "{label}: a missing front matter draws no definition labels: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.trim() == "---"),
            "{label}: no raw delimiter appears: {texts:?}"
        );
    }
}

/// 1360: a Markdown document's topbar toggle flips formatted preview and
/// source, the glyph and tooltip follow the mode, and the choice is
/// remembered when the File tab returns to the document.
#[test]
fn a_markdown_file_toggles_preview_and_remembers_the_mode() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(workspace.path().join("docs")).unwrap();
    let markdown = workspace.path().join("docs/guide.md");
    std::fs::write(
        &markdown,
        "# Field guide\n\nIntro **bold**.\n\n- alpha\n- beta\n\n```rust\nfn main() {}\n```\n\n| Name | Value |\n| --- | --- |\n| rows | 2 |\n\n[Goble](https://goble.dev)\n",
    )
    .unwrap();
    let other = workspace.path().join("notes.txt");
    std::fs::write(&other, "plain text\n").unwrap();
    let markdown_path = markdown.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.open_file_tab(markdown_path.clone());
        s.side_file_tree_open = false;
    }
    let size = vec2f(1200.0, 900.0);
    let topbar_icon = |commands: &[RenderCommand], name: &str| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name: drawn,
                origin,
                size,
                ..
            } if drawn == name
                && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                && origin.y
                    < crate::ui::chrome::TOP_CHROME_HEIGHT
                        + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT
                && origin.x > 600.0 =>
            {
                Some(*origin + vec2f(*size / 2.0, *size / 2.0))
            }
            _ => None,
        })
    };
    let click_menu_item = |root: &mut Box<dyn Element>,
                           app: &AppContext,
                           label: &str| {
        let commands = render_element(root, size, app);
        for name in ["dots-vertical", "search", "square-split-horizontal", "code", "eye"] {
            assert!(
                topbar_icon(&commands, name).is_none() || name == "dots-vertical",
                "the file topbar only keeps the four allowed icons: {name}"
            );
        }
        let menu = topbar_icon(&commands, "dots-vertical").expect("the topbar menu control");
        click(root, app, menu);
        let commands = render_element(root, size, app);
        let row = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the menu draws {label:?}: {:?}", drawn_texts(&commands)));
        click(root, app, row + vec2f(12.0, 6.0));
    };
    let commands = render_element(&mut root, size, &app);
    assert_eq!(
        state.borrow().side_file_formatted,
        false,
        "a Markdown file opens in source mode until the user asks for the preview"
    );
    assert!(
        topbar_icon(&commands, "code").is_none(),
        "the code toggle moved into the ellipsis menu"
    );
    assert!(
        topbar_icon(&commands, "eye").is_none(),
        "the eye belongs to formatted mode and lives in the menu"
    );
    assert!(
        drawn_texts(&commands).iter().any(|text| text == "```"),
        "source mode keeps the normal code view with the fenced markers: {:?}",
        drawn_texts(&commands)
    );

    click_menu_item(&mut root, &app, "Show formatted preview");
    assert!(
        state.borrow().side_file_formatted,
        "the toggle switches the tab to the formatted preview"
    );
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    for expected in [
        "Field guide",
        "alpha",
        "beta",
        "rust",
        "fn",
        "rows",
        "Goble",
    ] {
        assert!(
            texts
                .iter()
                .any(|text| text == expected || text.contains(expected)),
            "formatted mode renders {expected:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| text == "```"),
        "formatted mode is not the raw source: {texts:?}"
    );

    // Leaving the document and returning keeps its mode.
    {
        let mut s = state.borrow_mut();
        s.open_file_side(other.to_string_lossy().to_string());
        assert!(!s.side_file_formatted, "a text file has no preview mode");
        s.open_file_side(markdown_path.clone());
    }
    assert!(
        state.borrow().side_file_formatted,
        "the Markdown file reopens in the mode last chosen for it"
    );
    let commands = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&commands)
            .iter()
            .any(|text| text == "Field guide"),
        "the remembered preview is the formatted document: {:?}",
        drawn_texts(&commands)
    );

    click_menu_item(&mut root, &app, "Show source code");
    assert!(!state.borrow().side_file_formatted);
    let commands = render_element(&mut root, size, &app);
    assert!(
        topbar_icon(&commands, "code").is_none(),
        "the code glyph stays inside the menu"
    );
    assert!(
        drawn_texts(&commands).iter().any(|text| text == "```"),
        "switching back restores the source editor"
    );
}

/// 1360: a non-Markdown file has no preview toggle at all — neither glyph
/// appears in its topbar.
#[test]
fn a_non_markdown_file_has_no_preview_toggle() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    let file = workspace.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.open_file_tab(file.to_string_lossy().to_string());
        s.side_file_tree_open = false;
    }
    let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
    for absent in ["eye", "code"] {
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == absent
                        && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                        && origin.y
                            < crate::ui::chrome::TOP_CHROME_HEIGHT
                                + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT
                        && origin.x > 600.0
            )),
            "a Rust file has no {absent:?} Markdown toggle"
        );
    }
    assert!(!state.borrow().side_file_formatted);
}


/// The formatted artifact/skill Markdown view parses the file once per path +
/// revision: an unchanged frame reuses the parsed metadata/fragments and paints
/// the same document, while a changed file re-parses from its new revision.
#[test]
fn formatted_artifact_reuses_its_markdown_parse_until_the_file_revision_changes() {
    let app = AppContext::default();
    let (mut root, state, dir) = app_root();
    let skill_dir = dir.path().join("skills/cached-skill");
    std::fs::create_dir_all(&skill_dir).unwrap();
    let path = skill_dir.join("SKILL.md");
    std::fs::write(
        &path,
        "---\nname: cached-skill\ndescription: cached description\n---\n\n# Cached Body\n\nBody **markdown**.\n",
    )
    .unwrap();
    crate::ui::file_view::clear_artifact_cache();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(dir.path().to_string_lossy().to_string());
        s.open_file_side(path.to_string_lossy().to_string());
        s.side_file_tree_open = false;
        s.side_file_formatted = true;
    }
    let size = vec2f(1200.0, 1000.0);
    let first = render_element(&mut root, size, &app);
    let first_texts = drawn_texts(&first);
    assert!(
        first_texts.iter().any(|text| text == "cached-skill"),
        "the first frame parses the metadata: {first_texts:?}"
    );
    assert!(
        first_texts.iter().any(|text| text == "Cached Body"),
        "the first frame parses the Markdown body: {first_texts:?}"
    );
    let (hits, misses, entries) = crate::ui::file_view::artifact_cache_stats();
    assert_eq!(misses, 1, "the first frame parses the document once");
    assert_eq!(entries, 1, "the parse is cached by path and revision");

    let second = render_element(&mut root, size, &app);
    let second_texts = drawn_texts(&second);
    let (hits_after, misses_after, entries_after) =
        crate::ui::file_view::artifact_cache_stats();
    assert_eq!(
        misses_after, misses,
        "an unchanged revision does not parse the Markdown again"
    );
    assert!(
        hits_after > hits,
        "the rebuilt artifact view reused the cached parse"
    );
    assert_eq!(entries_after, 1);
    assert_eq!(
        first_texts, second_texts,
        "the cached parse draws the exact same document"
    );

    // A changed file gets a new read revision and is parsed once more. Wait
    // past the file-stat throttle window so the frame re-reads the file.
    std::fs::write(
        &path,
        "---\nname: updated-skill\ndescription: updated description\n---\n\n# Updated Body\n\nChanged **content**.\n",
    )
    .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(270));
    let third = render_element(&mut root, size, &app);
    let third_texts = drawn_texts(&third);
    let (hits_changed, misses_changed, entries_changed) =
        crate::ui::file_view::artifact_cache_stats();
    assert_eq!(
        misses_changed,
        misses_after + 1,
        "a new revision parses the changed document"
    );
    assert!(
        hits_changed >= hits_after,
        "the rebuilt view still reads from the memo"
    );
    assert_eq!(
        entries_changed, 1,
        "the changed path replaces its old revision instead of piling up"
    );
    assert!(
        third_texts.iter().any(|text| text == "updated-skill"),
        "the updated metadata is drawn: {third_texts:?}"
    );
    assert!(
        third_texts.iter().any(|text| text == "Updated Body"),
        "the updated Markdown body is drawn: {third_texts:?}"
    );
}

/// GN: the standalone file view wraps long code lines by default, keeps the
/// gutter aligned and syntax colours across the fold, and its topbar toggle
/// turns wrapping off into horizontal scrolling and back on, persisted.
#[test]
fn the_file_view_wraps_long_code_and_its_toggle_restores_sideways_scroll() {
    let app = AppContext::default();
    let (mut root, state, _store_dir, desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    let path = workspace.path().join("wrapped.rs");
    let long = "let long_expression = alpha_token + beta_token + gamma_token + delta_token + epsilon_token + zeta_token + eta_token + theta_token + iota_token + kappa_token + lambda_token + mu_token + nu_token + xi_token + omicron_token + pi_token + rho_token + sigma_token + tau_token + upsilon_token + phi_token + chi_token + psi_token + omega_token;";
    std::fs::write(&path, format!("fn main() {{\n    {long}\n}}\n")).unwrap();
    let path_string = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.sidebar_visible = false;
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_file_tree_open = false;
        s.open_file_tab(path_string.clone());
    }
    let size = vec2f(1200.0, 900.0);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let topbar_bottom = crate::ui::chrome::TOP_CHROME_HEIGHT
        + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT;

    // Default wrapped: the long line is drawn across multiple visual rows;
    // the source indentation stays on the first row and every continuation
    // starts at the left code margin, with the line number only on the first
    // row.
    let alpha = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y > topbar_bottom =>
            {
                Some((*origin, text.clone()))
            }
            _ => None,
        })
        .expect("the wrapped line's first token is drawn");
    let omega = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y > topbar_bottom =>
            {
                Some((*origin, text.clone()))
            }
            _ => None,
        })
        .expect("the wrapped line's last token is drawn");
    assert!(
        (omega.0.y - alpha.0.y).abs() > crate::ui::file_view::LINE_BOX * 0.5,
        "the long line wraps across visual rows: alpha {alpha:?}, omega {omega:?}"
    );
    let numbers: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.trim() == "2" && origin.y > topbar_bottom =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .collect();
    assert_eq!(numbers.len(), 1, "the line number is drawn once for the wrapped line");
    let row_span = |y: f32| -> (f32, String) {
        let mut x = f32::INFINITY;
        let mut text = String::new();
        for command in &commands {
            if let RenderCommand::DrawText {
                text: drawn,
                origin,
                ..
            } = command
            {
                if (origin.y - y).abs() < 0.75
                    && origin.y > topbar_bottom
                    && origin.x > numbers[0].x + 10.0
                    && !drawn.is_empty()
                {
                    x = x.min(origin.x);
                    text.push_str(drawn);
                }
            }
        }
        (x, text)
    };
    let (first_row_x, first_row_text) = row_span(alpha.0.y);
    let (next_row_x, next_row_text) = row_span(omega.0.y);
    assert!(
        first_row_x.is_finite() && next_row_x.is_finite(),
        "both wrapped rows draw code: {first_row_x} {next_row_x}"
    );
    assert!(
        first_row_text.starts_with("    let long_expression"),
        "the source indentation stays on the first visual row: {first_row_text:?}"
    );
    assert!(
        !next_row_text.starts_with(' '),
        "the continuation carries no phantom leading indent: {next_row_text:?}"
    );
    assert!(
        (first_row_x - next_row_x).abs() < 0.5,
        "the continuation starts at the left code margin, not the original column: {first_row_x} vs {next_row_x}"
    );
    let colours: std::collections::HashSet<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                color,
                origin,
                font_family,
                ..
            } if origin.y > topbar_bottom
                && origin.x >= alpha.0.x - 1.0
                && *font_family == goble_ui::theme::FontFamily::Mono =>
            {
                Some(*color)
            }
            _ => None,
        })
        .collect();
    assert!(
        colours.len() > 1,
        "syntax colours survive wrapping the long line: {colours:?}"
    );
    let hscroll = state
        .borrow()
        .file_hscroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the file viewer keeps a horizontal scroll handle");
    assert_eq!(
        hscroll.borrow().max_offset(),
        0.0,
        "wrapped code does not need horizontal travel"
    );

    // Toggle wrap off from the topbar: the line unwraps to one clipped row and
    // horizontal scrolling returns; the choice is persisted.
    let wrap_icon = file_topbar_icon_origin(&commands, "wrap-text", size)
        .expect("the file topbar draws the word-wrap toggle");
    click(&mut root, &app, wrap_icon + vec2f(7.0, 7.0));
    assert!(!state.borrow().word_wrap, "the topbar toggle turns wrap off");
    assert!(
        !desktop.get_word_wrap(),
        "the wrap choice is persisted to the desktop store"
    );
    let commands = render_element(&mut root, size, &app);
    let unwrapped_alpha = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y > topbar_bottom =>
            {
                Some((*origin, text.clone()))
            }
            _ => None,
        })
        .expect("the unwrapped line's first token is still drawn");
    let unwrapped_omega = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y > topbar_bottom =>
            {
                Some((*origin, text.clone()))
            }
            _ => None,
        })
        .expect("the unwrapped line's last token is still in the clipped row");
    assert!(
        (unwrapped_omega.0.y - unwrapped_alpha.0.y).abs() < 0.5,
        "wrap off puts the whole line back on one row"
    );
    let hscroll = state
        .borrow()
        .file_hscroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the unwrapped viewer has a horizontal scroll handle");
    assert!(
        hscroll.borrow().max_offset() > 0.0,
        "wrap off restores horizontal scrolling to the end of the long line"
    );

    // Toggle wrap back on: rows wrap again and the sideways offset resets.
    let commands = render_element(&mut root, size, &app);
    let wrap_icon = file_topbar_icon_origin(&commands, "wrap-text", size)
        .expect("the word-wrap toggle stays on the topbar");
    click(&mut root, &app, wrap_icon + vec2f(7.0, 7.0));
    assert!(state.borrow().word_wrap, "the toggle turns wrap back on");
    assert!(desktop.get_word_wrap());
    let commands = render_element(&mut root, size, &app);
    let alpha = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y > topbar_bottom =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the rewrapped line is drawn");
    let omega = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y > topbar_bottom =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the rewrapped line's tail is drawn");
    assert!(
        (omega.y - alpha.y).abs() > crate::ui::file_view::LINE_BOX * 0.5,
        "turning wrap back on folds the line again"
    );
    let hscroll = state
        .borrow()
        .file_hscroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the rewrapped viewer keeps a horizontal scroll handle");
    assert_eq!(
        hscroll.borrow().max_offset(),
        0.0,
        "the sideways offset is cleared when wrap returns"
    );
}

/// GN: the ellipsis menu carries Copy content, Download file, Copy path and
/// the platform reveal row, and every action runs the real handler.
#[test]
fn the_file_topbar_menu_runs_copy_download_copy_path_and_reveal() {
    let app = AppContext::default();
    let (mut root, state, _store_dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(workspace.path().join("docs")).unwrap();
    let path = workspace.path().join("docs/sample.rs");
    let content = "fn main() {\n    let value = 42;\n}\n";
    std::fs::write(&path, content).unwrap();
    let path_string = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.sidebar_visible = false;
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_file_tree_open = false;
        s.open_file_tab(path_string.clone());
    }
    let size = vec2f(1200.0, 900.0);
    let run_menu = |root: &mut Box<dyn Element>, label: &str| {
        let commands = render_element(root, size, &app);
        let menu = file_topbar_icon_origin(&commands, "dots-vertical", size)
            .expect("the file topbar draws its menu control");
        click(root, &app, menu + vec2f(7.0, 7.0));
        let commands = render_element(root, size, &app);
        let row = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the menu draws {label:?}: {:?}", drawn_texts(&commands)));
        click(root, &app, row + vec2f(12.0, 6.0));
    };

    let commands = render_element(&mut root, size, &app);
    let menu = file_topbar_icon_origin(&commands, "dots-vertical", size)
        .expect("the file topbar draws its menu control");
    click(&mut root, &app, menu + vec2f(7.0, 7.0));
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    let reveal = crate::ui::file_menu::file_actions_reveal_label();
    for label in ["Copy content", "Download file", "Copy path", reveal] {
        assert!(
            texts.iter().any(|text| text == label),
            "the file menu draws {label:?}: {texts:?}"
        );
    }
    // Close the open menu by Escape before running rows one at a time.
    let mut ctx = EventContext::default();
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: ModifiersState::none(),
        },
        &mut ctx,
        &app,
    );

    run_menu(&mut root, "Copy content");
    assert_eq!(
        crate::clipboard::paste_text().as_deref(),
        Some(content),
        "Copy content puts the file's text on the clipboard"
    );
    run_menu(&mut root, "Copy path");
    assert_eq!(
        crate::clipboard::paste_text().as_deref(),
        Some(path_string.as_str()),
        "Copy path puts the file's path on the clipboard"
    );

    let downloads = tempfile::tempdir().expect("downloads");
    state.borrow_mut().settings.browser_download_dir =
        downloads.path().to_string_lossy().to_string();
    run_menu(&mut root, "Download file");
    let downloaded = downloads.path().join("sample.rs");
    assert!(
        downloaded.is_file(),
        "Download file copies the file into the download folder: {:?}",
        std::fs::read_dir(downloads.path())
            .map(|rows| rows.flatten().map(|row| row.path()).collect::<Vec<_>>())
            .unwrap_or_default()
    );
    assert_eq!(
        std::fs::read_to_string(&downloaded).unwrap(),
        content,
        "the downloaded file carries the original bytes"
    );

    run_menu(&mut root, reveal);
    assert_eq!(
        state.borrow().side_file_tab.as_deref(),
        Some(path_string.as_str()),
        "reveal leaves the open file untouched"
    );
}

/// GN: Refresh re-reads the file immediately, even inside the stat throttle,
/// and draws the new contents on the next frame.
#[test]
fn the_file_topbar_refresh_rereads_the_file_at_once() {
    let app = AppContext::default();
    let (mut root, state, _store_dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    let path = workspace.path().join("refresh_me.txt");
    std::fs::write(&path, "old content\n").unwrap();
    let path_string = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.sidebar_visible = false;
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_file_tree_open = false;
        s.open_file_tab(path_string);
    }
    let size = vec2f(1200.0, 900.0);
    let commands = render_element(&mut root, size, &app);
    assert!(drawn_texts(&commands).iter().any(|text| text.contains("old content")));
    std::fs::write(&path, "new content\n").unwrap();
    let commands = render_element(&mut root, size, &app);
    let refresh = file_topbar_icon_origin(&commands, "refresh", size)
        .expect("the file topbar draws Refresh");
    click(&mut root, &app, refresh + vec2f(7.0, 7.0));
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text.contains("new content")),
        "Refresh re-reads the file and draws the new text: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text.contains("old content")),
        "the old contents are gone after Refresh: {texts:?}"
    );
}

/// GN: the four-icon file topbar stays ordered and inside a narrow panel with
/// a long filename; the wrap toggle shows its active fill and tooltips name
/// each icon.
#[test]
fn the_file_topbar_fits_four_icons_at_narrow_width_and_marks_wrap_active() {
    let app = AppContext::default();
    let (mut root, state, _store_dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    let path = workspace.path().join(
        "a_very_long_file_name_that_must_elide_without_pushing_the_four_controls_out_of_the_topbar.rs",
    );
    std::fs::write(&path, "fn main() {}\n").unwrap();
    let path_string = path.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        s.right_sidebar_open = true;
        s.side_panel_maximized = false;
        s.side_split_ratio = 0.6;
        s.side_file_tree_open = false;
        s.open_file_tab(path_string);
    }
    let size = vec2f(900.0, 700.0);
    let commands = render_element(&mut root, size, &app);
    let icons: Vec<(String, Vector2F, f32, f32)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                name,
                origin,
                size: icon_size,
                ..
            } if origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                && origin.y
                    < crate::ui::chrome::TOP_CHROME_HEIGHT + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT
                && origin.x > size.x * 0.5 =>
            {
                Some((name.clone(), *origin, *icon_size, *icon_size))
            }
            _ => None,
        })
        .collect();
    let names: Vec<&str> = icons.iter().map(|(name, ..)| name.as_str()).collect();
    let expected = ["dots-vertical", "wrap-text", "refresh", "list"];
    assert_eq!(
        names, expected,
        "the narrow file topbar keeps exactly the four icons in order: {icons:?}"
    );
    for (name, origin, width, _) in &icons {
        assert!(
            origin.x + width <= size.x - 20.0,
            "{name} stays inside the narrow panel: {origin:?} in {size:?}"
        );
    }
    // The active wrap toggle paints its Selected fill behind the glyph.
    let wrap = icons
        .iter()
        .find(|(name, ..)| name == "wrap-text")
        .expect("wrap icon");
    let selected = app.theme.color(ColorToken::Selected);
    let wrap_center = wrap.1 + vec2f(7.0, 7.0);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == selected
                    && rect.contains(goble_ui::geometry::PointF::new(
                        wrap_center.x,
                        wrap_center.y
                    ))
        )),
        "the active wrap toggle draws an active fill behind its icon"
    );
    // Hovering each icon shows its named tooltip.
    for (name, tip) in [
        ("dots-vertical", "More actions"),
        ("wrap-text", "Word wrap"),
        ("refresh", "Refresh file"),
        ("list", "Hide file sidebar"),
    ] {
        let origin = icons
            .iter()
            .find(|(drawn, ..)| drawn == name)
            .map(|(_, origin, ..)| *origin)
            .expect("icon");
        let commands = render_at(&mut root, &app, size, origin + vec2f(7.0, 7.0));
        assert!(
            drawn_texts(&commands).iter().any(|text| text == tip),
            "the {name} icon names its action in a tooltip: {:?}",
            drawn_texts(&commands)
        );
    }
}

/// GN: the read-only body (here with the Find bar open) also wraps long code
/// lines and keeps the gutter aligned.
#[test]
fn the_read_only_file_body_wraps_with_find_open() {
    let app = AppContext::default();
    let (mut root, state, _store_dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    let path = workspace.path().join("readonly.rs");
    let long = "let long_read = alpha_token + beta_token + gamma_token + delta_token + epsilon_token + zeta_token + eta_token + theta_token + iota_token + kappa_token + lambda_token + mu_token + nu_token + xi_token + omicron_token + pi_token + omega_token;";
    std::fs::write(&path, format!("    {long}\n")).unwrap();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.sidebar_visible = false;
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_file_tree_open = false;
        s.open_file_tab(path.to_string_lossy().to_string());
        s.open_file_find();
    }
    let size = vec2f(1200.0, 900.0);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let body_top = crate::ui::chrome::TOP_CHROME_HEIGHT
        + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT
        + crate::ui::file_find::FIND_BAR_HEIGHT;
    let alpha_y = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y >= body_top - 2.0 =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the read-only wrap draws the start");
    let omega_y = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y >= body_top - 2.0 =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("the read-only wrap draws the end");
    assert!(
        (omega_y - alpha_y).abs() > crate::ui::file_view::LINE_BOX * 0.5,
        "the read-only body folds the long line: {alpha_y} -> {omega_y}"
    );
    assert_eq!(
        commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::DrawText { text, origin, .. }
                if text.trim() == "1" && origin.y >= body_top - 2.0))
            .count(),
        1,
        "the line number stays on the first visual row"
    );
    let row_span = |y: f32| -> (f32, String) {
        let mut x = f32::INFINITY;
        let mut text = String::new();
        for command in &commands {
            if let RenderCommand::DrawText {
                text: drawn,
                origin,
                ..
            } = command
            {
                if (origin.y - y).abs() < 0.75
                    && origin.y >= body_top - 2.0
                    && !drawn.is_empty()
                    && drawn.trim() != "1"
                {
                    x = x.min(origin.x);
                    text.push_str(drawn);
                }
            }
        }
        (x, text)
    };
    let (alpha_x, alpha_text) = row_span(alpha_y);
    let (omega_x, omega_text) = row_span(omega_y);
    assert!(
        alpha_x.is_finite() && omega_x.is_finite(),
        "both read-only wrapped rows draw code: {alpha_x} {omega_x}"
    );
    assert!(
        alpha_text.starts_with("    let long_read"),
        "the source indentation stays on the first visual row: {alpha_text:?}"
    );
    assert!(
        !omega_text.starts_with(' '),
        "the continuation carries no phantom leading indent: {omega_text:?}"
    );
    assert!(
        (alpha_x - omega_x).abs() < 0.5,
        "the read-only continuation starts at the left code margin: {alpha_x} vs {omega_x}"
    );

    state.borrow_mut().word_wrap = false;
    let commands = render_element(&mut root, size, &app);
    let alpha_off = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y >= body_top - 2.0 =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("unwrapped start is drawn");
    let omega_off = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y >= body_top - 2.0 =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .expect("unwrapped end is drawn");
    assert!(
        (omega_off - alpha_off).abs() < 0.5,
        "wrap off returns the read-only line to one row: {alpha_off} -> {omega_off}"
    );
    let hscroll = state
        .borrow()
        .file_hscroll
        .get(&crate::state::SIDE_FILE_PANE_ID)
        .cloned()
        .expect("the read-only viewer keeps its horizontal scroll");
    assert!(
        hscroll.borrow().max_offset() > 0.0,
        "wrap off restores horizontal scroll in the read-only body"
    );
}

fn file_topbar_icon_origin(
    commands: &[RenderCommand],
    name: &str,
    size: Vector2F,
) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawIcon { name: drawn, origin, .. }
            if drawn == name
                && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                && origin.y
                    < crate::ui::chrome::TOP_CHROME_HEIGHT
                        + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT
                && origin.x > size.x * 0.5 =>
        {
            Some(*origin)
        }
        _ => None,
    })
}
