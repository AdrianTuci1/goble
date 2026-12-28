use super::helpers::*;
use super::*;

/// 849–852: the Files launcher opens the recent-file spotlight, not a tree
/// surface; it lists the first four real files, its muted "Show N more…"
/// row expands the list, and choosing a row opens the file in a side tab
/// with the tree beside it. Rendered in both themes.
#[test]
fn the_file_spotlight_folds_recent_files_and_opens_the_chosen_file() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        let workspace = tempfile::tempdir().expect("temp workspace");
        let root_path = workspace.path().to_path_buf();
        std::fs::create_dir_all(root_path.join("src")).unwrap();
        let base = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        for (index, name) in ["one.rs", "two.rs", "three.rs", "four.rs", "five.rs"]
            .iter()
            .enumerate()
        {
            let path = root_path.join(name);
            std::fs::write(&path, format!("// {name}\n")).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(base + std::time::Duration::from_secs(index as u64))
                .unwrap();
        }
        let deep = root_path.join("src/deep.rs");
        std::fs::write(&deep, "// deep marker\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&deep)
            .unwrap()
            .set_modified(base + std::time::Duration::from_secs(60))
            .unwrap();
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(root_path.to_string_lossy().to_string());
            s.right_sidebar_open = true;
            // The shipped recent-file spotlight is opened from the Files tab's
            // "Browse files" folder control; the Overview "Open File" row opens
            // the shared command spotlight scoped to Files instead.
            s.side_tabs = vec![SideTabKind::Files];
            s.active_side_tab = 0;
        }

        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let open = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "folder" && origin.y < 100.0 => {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .expect("the Files topbar draws its Browse files control");
        click(&mut root, &app, open);
        state.borrow_mut().settle_recent_files_for_test();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(state.borrow().file_spotlight_open, "{theme:?}");
        assert!(
            texts
                .iter()
                .any(|text| text == "No recent files in this workspace yet.")
                == false,
            "the workspace has files: {texts:?}"
        );
        for drawn in ["deep.rs", "five.rs", "four.rs", "three.rs"] {
            assert!(
                texts.iter().any(|text| text == drawn),
                "the first four newest files are drawn in {theme:?}: {drawn} missing from {texts:?}"
            );
        }
        for folded in ["two.rs", "one.rs"] {
            assert!(
                !texts.iter().any(|text| text == folded),
                "the fifth and sixth rows are folded in {theme:?}: {folded} in {texts:?}"
            );
        }
        assert!(
            texts.iter().any(|text| text == "Show 2 more…"),
            "the muted fold row names the hidden count in {theme:?}: {texts:?}"
        );

        // The fold row expands the same list and collapses it again.
        let more = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Show 2 more…" => {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap();
        click(&mut root, &app, more + vec2f(6.0, 4.0));
        let texts = drawn_texts(&render_element(&mut root, window(), &app));
        for expanded in ["two.rs", "one.rs", "Show less"] {
            assert!(
                texts.iter().any(|text| text == expanded),
                "expanding draws {expanded} in {theme:?}: {texts:?}"
            );
        }
        assert!(!texts.iter().any(|text| text == "Show 2 more…"));
        let less = render_element(&mut root, window(), &app)
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Show less" => {
                    Some(*origin)
                }
                _ => None,
            })
            .unwrap();
        click(&mut root, &app, less + vec2f(6.0, 4.0));
        let texts = drawn_texts(&render_element(&mut root, window(), &app));
        assert!(texts.iter().any(|text| text == "Show 2 more…"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "one.rs"), "{texts:?}");

        // A row opens the file in the side panel, with the tree beside it,
        // and dismisses the spotlight.
        let deep_row = render_element(&mut root, window(), &app)
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "deep.rs" => Some(*origin),
                _ => None,
            })
            .unwrap();
        click(&mut root, &app, deep_row + vec2f(6.0, 4.0));
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        let s = state.borrow();
        assert!(!s.file_spotlight_open, "choosing closes the spotlight");
        assert_eq!(s.active_side_tab_kind(), SideTabKind::Files);
        assert!(s.right_sidebar_open);
        assert!(s.side_file_tree_open, "the file opens with its tree");
        assert!(
            s.side_file
                .as_deref()
                .is_some_and(|path| path.ends_with("src/deep.rs")),
            "the chosen file is the tab's file: {:?}",
            s.side_file
        );
        assert!(
            texts.iter().any(|text| text == "src"),
            "the tree column draws the file's directory in {theme:?}: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text.contains("deep marker")),
            "the viewer draws the chosen file's text in {theme:?}: {texts:?}"
        );
    }
}

/// 851: the spotlight's search filters the recents and an empty workspace
/// says so rather than inventing a row. Both themes are rendered.
#[test]
fn the_file_spotlight_filters_and_says_when_there_are_no_recent_files() {
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let mut app = AppContext::default();
        app.theme = theme.clone();
        let (mut root, state, _dir) = app_root_for(&app);
        let empty = tempfile::tempdir().expect("empty workspace");
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(empty.path().to_string_lossy().to_string());
            s.open_file_spotlight();
            s.settle_recent_files_for_test();
        }
        let texts = drawn_texts(&render_element(&mut root, window(), &app));
        assert!(
            texts
                .iter()
                .any(|text| text == "No recent files in this workspace yet."),
            "an empty workspace is honest in {theme:?}: {texts:?}"
        );
        assert!(!texts.iter().any(|text| text.starts_with("Show ")));

        let workspace = tempfile::tempdir().expect("workspace");
        std::fs::write(workspace.path().join("alpha.rs"), "a").unwrap();
        std::fs::write(workspace.path().join("beta.md"), "b").unwrap();
        std::fs::write(workspace.path().join("gamma.txt"), "c").unwrap();
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
            s.open_file_spotlight();
            s.settle_recent_files_for_test();
        }
        let _ = render_element(&mut root, window(), &app);
        let mut ctx = EventContext;
        for key in ["b", "e", "t", "a"] {
            root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: key.to_string(),
                    modifiers: ModifiersState::none(),
                },
                &mut ctx,
                &app,
            );
        }
        let texts = drawn_texts(&render_element(&mut root, window(), &app));
        assert_eq!(state.borrow().file_spotlight_query, "beta");
        assert!(
            texts.iter().any(|text| text == "beta.md"),
            "the query keeps the matching file in {theme:?}: {texts:?}"
        );
        for filtered in ["alpha.rs", "gamma.txt"] {
            assert!(
                !texts.iter().any(|text| text == filtered),
                "the query hides {filtered} in {theme:?}: {texts:?}"
            );
        }

        // A query that matches nothing says so, and never claims the
        // workspace is empty.
        {
            let mut s = state.borrow_mut();
            s.set_file_spotlight_query("zzz".to_string());
        }
        let texts = drawn_texts(&render_element(&mut root, window(), &app));
        assert!(
            texts
                .iter()
                .any(|text| text == "No recent files match “zzz”."),
            "a filtered empty list says which query: {texts:?}"
        );
        assert!(!texts
            .iter()
            .any(|text| text == "No recent files in this workspace yet."));
    }
}

/// 1318: the File topbar draws the path as segments; clicking a folder
/// segment opens a popover of its siblings, and choosing a file there
/// navigates the tab to it.
#[test]
fn the_file_topbar_breadcrumbs_open_siblings_and_navigate() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(workspace.path().join("src")).unwrap();
    std::fs::create_dir_all(workspace.path().join("docs")).unwrap();
    std::fs::write(workspace.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(workspace.path().join("src/lib.rs"), "pub fn lib() {}\n").unwrap();
    std::fs::write(workspace.path().join("docs/notes.md"), "# Notes\n").unwrap();
    std::fs::write(workspace.path().join("README.md"), "# Readme\n").unwrap();
    let main_path = workspace.path().join("src/main.rs");
    let readme = workspace.path().join("README.md");
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.open_file_tab(main_path.to_string_lossy().to_string());
        s.side_file_tree_open = false;
    }
    let size = vec2f(1200.0, 900.0);
    let commands = render_element(&mut root, size, &app);
    let left = size.x * 0.5;
    let crumb = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "src" && origin.x > left => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the src breadcrumb is drawn in the file topbar");
    assert!(drawn_texts(&commands).iter().any(|text| text == "main.rs"));

    // Open the src crumb's sibling menu.
    let mut ctx = EventContext::default();
    let at = vec2f(crumb.x + 8.0, crumb.y + 6.0);
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    for sibling in ["docs", "README.md"] {
        assert!(
            texts.iter().any(|text| text == sibling),
            "the src sibling menu lists {sibling}: {texts:?}"
        );
    }

    // Choosing README.md opens that file in the same File tab.
    let row = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "README.md" => Some(*origin),
            _ => None,
        })
        .expect("the sibling row is drawn");
    let at = vec2f(row.x + 8.0, row.y + 6.0);
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }
    assert_eq!(
        state.borrow().side_file_tab.as_deref(),
        Some(readme.to_string_lossy().as_ref())
    );
}

/// 1319: every File-topbar action keeps primary/secondary ink instead of
/// the muted disabled tone, and the two duplicate panel toggles are gone:
/// one control remains and it toggles the file sidebar.
#[test]
fn the_file_topbar_actions_are_not_muted_and_keep_one_sidebar_toggle() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    std::fs::write(workspace.path().join("main.rs"), "fn main() {}\n").unwrap();
    let path = workspace.path().join("main.rs");
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.open_file_tab(path.to_string_lossy().to_string());
        s.side_file_tree_open = false;
    }
    let size = vec2f(1200.0, 900.0);
    let commands = render_element(&mut root, size, &app);
    let ink = app.theme.color(ColorToken::Text);
    let file_row = |y: f32| {
        y >= crate::ui::chrome::TOP_CHROME_HEIGHT
            && y <= crate::ui::chrome::TOP_CHROME_HEIGHT + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT
            && y <= size.y
    };
    let icons: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                name,
                color,
                origin,
                ..
            } if file_row(origin.y) && origin.x > size.x - 180.0 => Some((name.clone(), *color)),
            _ => None,
        })
        .collect();
    let names: Vec<&str> = icons.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        vec!["dots-vertical", "wrap-text", "refresh", "list"],
        "the file topbar carries exactly the four allowed icons in order"
    );
    for expected in ["dots-vertical", "refresh", "list"] {
        let color = icons
            .iter()
            .find_map(|(name, color)| (*name == expected).then_some(*color))
            .unwrap_or_else(|| panic!("{expected} is in the file topbar: {icons:?}"));
        assert_eq!(
            color, ink,
            "{expected} uses the normal icon ink, not the muted tone"
        );
    }
    let wrap = icons
        .iter()
        .find_map(|(name, color)| (*name == "wrap-text").then_some(*color))
        .expect("the word-wrap toggle is in the file topbar");
    let accent = app.theme.color(ColorToken::Accent);
    assert_eq!(
        wrap, accent,
        "the active word-wrap toggle wears the accent ink"
    );
    let toggles: Vec<_> = icons
        .iter()
        .filter(|(name, _)| name.as_str() == "list")
        .collect();
    assert_eq!(
        toggles.len(),
        1,
        "exactly one file-sidebar toggle remains: {icons:?}"
    );
    assert_eq!(toggles[0].0, "list");
    assert_eq!(toggles[0].1, ink, "the remaining toggle is not muted");

    let tree = state.borrow().side_file_tree_open;
    let at = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if name == "list" && file_row(origin.y) =>
            {
                Some(vec2f(origin.x + 5.0, origin.y + 5.0))
            }
            _ => None,
        })
        .expect("the toggle glyph");
    let mut ctx = EventContext::default();
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }
    assert_ne!(
        tree,
        state.borrow().side_file_tree_open,
        "the remaining toggle folds the file sidebar"
    );
}

/// 1359: the Files tree opens the shared menu on a folder row and on a file
/// row, the labels name the kind of path, and the open file's topbar is the
/// same surface.
#[test]
fn file_and_folder_context_menus_open_from_the_tree_and_the_file_topbar() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(workspace.path().join("docs")).unwrap();
    std::fs::create_dir_all(workspace.path().join("src")).unwrap();
    let file = workspace.path().join("src/main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    let file_path = file.to_string_lossy().to_string();
    let docs_path = workspace.path().join("docs").to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        s.open_file_tab(file_path.clone());
        s.side_file_tree_open = true;
        s.explorer_expanded
            .insert(workspace.path().join("src").to_string_lossy().to_string());
        s.explorer_expanded.insert(docs_path.clone());
    }
    let size = vec2f(1200.0, 900.0);
    let commands = render_element(&mut root, size, &app);
    let left = size.x * 0.5;
    let folder = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "docs" && origin.x > left && origin.y > 90.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the tree draws the docs folder row");
    right_click(&mut root, &app, folder + vec2f(8.0, 6.0));
    {
        let menu = state
            .borrow()
            .file_menu
            .borrow()
            .clone()
            .expect("folder menu");
        assert_eq!(menu.path, docs_path);
        assert!(menu.is_dir, "a folder row opens the folder menu");
    }
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    // The platform's own reveal wording is one of the two labels; the menu
    // must carry exactly the one this host uses.
    let reveal = crate::ui::file_menu::show_in_file_manager_label();
    assert!(
        texts.iter().any(|text| text == "Copy folder path"),
        "the folder menu draws its folder label: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == reveal),
        "the folder menu draws {reveal:?}: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Copy file path"),
        "a folder's Copy row is named for a folder: {texts:?}"
    );

    state.borrow_mut().dismiss_file_menu();
    let commands = render_element(&mut root, size, &app);
    let row = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "main.rs" && origin.x > left && origin.y > 90.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the tree draws the src/main.rs row");
    right_click(&mut root, &app, row + vec2f(8.0, 6.0));
    {
        let menu = state
            .borrow()
            .file_menu
            .borrow()
            .clone()
            .expect("file menu");
        assert_eq!(menu.path, file_path);
        assert!(!menu.is_dir, "a file row opens the file menu");
    }
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    for expected in ["Open in side panel", "Copy file path", reveal, "Open in editor"] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the file menu draws {expected:?}: {texts:?}"
        );
    }

    // The open file's own topbar is the same surface: a secondary press on
    // its breadcrumb opens Copy file path / Show in folder.
    state.borrow_mut().dismiss_file_menu();
    let commands = render_element(&mut root, size, &app);
    let crumb = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "main.rs"
                    && origin.x > left
                    && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                    && origin.y
                        < crate::ui::chrome::TOP_CHROME_HEIGHT
                            + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT =>
                {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the file topbar draws its breadcrumb");
    right_click(&mut root, &app, crumb + vec2f(8.0, 6.0));
    assert_eq!(
        state
            .borrow()
            .file_menu
            .borrow()
            .as_ref()
            .map(|menu| menu.path.clone()),
        Some(file_path.clone()),
        "the file topbar opens the same menu for its file"
    );

    // The File tab chip in the side-panel strip is the file's third
    // surface; a secondary press on it opens the same menu.
    state.borrow_mut().dismiss_file_menu();
    let commands = render_element(&mut root, size, &app);
    let chip = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "main.rs"
                    && origin.x > left
                    && origin.y >= crate::ui::chrome::TITLE_BAR_HEIGHT
                    && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
                {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the side tab strip draws the FileTab chip");
    right_click(&mut root, &app, chip + vec2f(8.0, 6.0));
    assert_eq!(
        state
            .borrow()
            .file_menu
            .borrow()
            .as_ref()
            .map(|menu| menu.path.clone()),
        Some(file_path),
        "the File tab chip opens the same menu for its file"
    );
}

/// HQ 1677: the file row's context menu opens the file as a tab in the same
/// right side panel (not a pane split beside the chat and not a floating
/// window). The row menu is the tree row's navigation by another gesture.
#[test]
fn the_file_context_menu_open_row_opens_the_side_panel_tab() {
    let app = AppContext::default();
    let (mut root, state, _dir, _desktop) = app_root_with_desktop();
    let workspace = tempfile::tempdir().expect("workspace");
    std::fs::create_dir_all(workspace.path().join("src")).unwrap();
    let opened = workspace.path().join("notes.txt");
    let target = workspace.path().join("src/main.rs");
    std::fs::write(&opened, "already open\n").unwrap();
    std::fs::write(&target, "fn main() {}\n").unwrap();
    let opened_path = opened.to_string_lossy().to_string();
    let target_path = target.to_string_lossy().to_string();
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
        // The menu is raised from the Files tree, so the Files tab is the
        // surface the file must replace in place.
        s.open_file_side(opened_path);
        s.side_file_tree_open = true;
        s.explorer_expanded
            .insert(workspace.path().join("src").to_string_lossy().to_string());
        assert_eq!(
            s.active_side_tab_kind(),
            SideTabKind::Files,
            "the fixture starts on the Files side tab"
        );
    }
    let panes_before = state.borrow().spaces[0].root.leaf_count();
    let size = vec2f(1200.0, 900.0);
    let commands = render_element(&mut root, size, &app);
    let left = size.x * 0.5;
    let row = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "main.rs" && origin.x > left && origin.y > 90.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Files tree draws src/main.rs");
    right_click(&mut root, &app, row + vec2f(8.0, 6.0));

    let commands = render_element(&mut root, size, &app);
    let open = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Open in side panel" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the file menu draws its side-panel row");
    click(&mut root, &app, open + vec2f(12.0, 6.0));

    let state = state.borrow();
    assert_eq!(
        state.side_file.as_deref(),
        Some(target_path.as_str()),
        "the menu's Open row shows the file in the side panel"
    );
    assert_eq!(
        state.active_side_tab_kind(),
        SideTabKind::Files,
        "the file replaces the Files tab in the same side-panel strip"
    );
    assert!(
        state.right_sidebar_open,
        "the side panel is revealed, not a pane beside the chat"
    );
    assert!(
        state.file_menu.borrow().is_none(),
        "taking the row dismisses the menu"
    );
    assert_eq!(
        state.spaces[0].root.leaf_count(),
        panes_before,
        "opening from the menu does not split the main layout"
    );
    assert!(
        state.spaces[0].floating.is_empty(),
        "opening from the menu does not float a window over the chat"
    );
}
