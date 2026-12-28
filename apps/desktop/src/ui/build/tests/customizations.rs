use super::helpers::*;
use super::*;

/// EW/GQ: the sidebar Customizations row leads with its apps glyph, and
/// its click opens the Plugins surface inside the page — not Settings. The
/// general topbar band stays with no title and no trailing controls,
/// exactly as it does while Automations owns the page.
#[test]
fn customizations_row_uses_the_more_glyph_and_opens_the_plugins_page() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1200.0, 2400.0);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let label = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == "Customizations" && origin.x < 260.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the Customizations row");
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, origin, .. }
                if name == "apps-add"
                    && origin.x < 260.0
                    && (origin.y - label.y).abs() < 24.0
        )),
        "the Customizations row leads with its apps glyph"
    );

    click(&mut root, &app, label + vec2f(8.0, 6.0));
    {
        let s = state.borrow();
        assert!(s.customizations_open, "the row opens its own page");
        assert!(
            !s.settings_overlay_open,
            "Customizations is not the Settings overlay"
        );
        assert!(!s.automations_open, "the two pages are exclusive");
        assert_eq!(
            s.customizations_restore_sidebar,
            Some(false),
            "opening remembers the side-panel state to restore"
        );
    }

    // The first frame after the click settles the page; the next is the
    // steady one the Plugins surface is measured in.
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    for plugin in [
        "Subagent",
        "Remote Execution",
        "Search mode",
        "Agent loop",
        "Shell limits",
        "Subagent limits",
    ] {
        assert!(
            texts.iter().any(|text| text == plugin),
            "the Plugins surface draws {plugin:?}: {texts:?}"
        );
    }
    // Each configurable surface is one row only: the old Web Search and
    // fetch, Agent Loop and Shell plugin cards must not come back next to
    // their settings entries.
    for removed in ["Web Search and fetch", "Agent Loop", "Shell"] {
        assert!(
            !texts.iter().any(|text| text == removed),
            "the duplicate {removed:?} plugin card is gone: {texts:?}"
        );
    }
    for surface in [
        "Search mode",
        "Agent loop",
        "Shell limits",
        "Subagent limits",
    ] {
        assert_eq!(
            texts.iter().filter(|text| *text == surface).count(),
            1,
            "the {surface:?} surface has exactly one entry: {texts:?}"
        );
    }
    for section in ["Plugins", "Skills & Rules", "Custom Agents", "MCP Servers"] {
        assert!(
            texts.iter().any(|text| text == section),
            "the page draws the {section:?} section: {texts:?}"
        );
    }
    for expected in ["+ Create", "Built In", "/octomus-guide", "9 tools enabled"] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the page draws {expected:?}: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|text| text == "16"),
        "the Plugins count badge is drawn: {texts:?}"
    );
    for icon in [
        "agentmode",
        "globe",
        "refresh",
        "terminal-square",
        "cloud",
        "sliders",
    ] {
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if *name == icon
            )),
            "every plugin card has its DSH icon {icon:?}"
        );
    }
    for forbidden in [
        "Gemini API",
        "Google Antigravity SDK",
        "Swarm",
        "No customizations yet",
    ] {
        assert!(
            !texts.iter().any(|text| text == forbidden),
            "the reference's extra entry {forbidden:?} is not drawn: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| text == "Automation tasks"),
        "the Automations page is not drawn underneath"
    );

    // The top chrome block is present but the general chrome row is empty of
    // page chrome on the content side: no panel title and none of the page's
    // trailing controls. On Linux/Windows the dedicated title bar at the top
    // carries the three real window controls at the far right (macOS draws no
    // extra row and adds none here; its native lights stay at the leading
    // edge).
    let sidebar_width = state.borrow().sidebar_width;
    let content_texts: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT && origin.x > sidebar_width =>
            {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        content_texts.is_empty(),
        "the content topbar shows no title: {content_texts:?}"
    );
    let content_icons: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { origin, name, .. }
                if origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT && origin.x > sidebar_width =>
            {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    if cfg!(not(target_os = "macos")) {
        for expected in ["window-minimize", "window-maximize", "window-close"] {
            assert!(
                content_icons.contains(&expected),
                "the real window controls stay reachable on Customizations: {content_icons:?}"
            );
        }
        assert!(
            content_icons.iter().all(|name| matches!(
                *name,
                "window-minimize" | "window-maximize" | "window-restore" | "window-close"
            )),
            "only the window controls remain on the content side: {content_icons:?}"
        );
    } else {
        assert!(
            content_icons.is_empty(),
            "macOS adds no trailing controls here: {content_icons:?}"
        );
    }
    let surface = app.theme.color(ColorToken::Surface);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == surface
                    && rect.min_y() <= crate::ui::chrome::TITLE_BAR_HEIGHT + 0.5
                    && rect.max_y() >= crate::ui::chrome::TOP_CHROME_HEIGHT - 0.5
                    && rect.max_x() > sidebar_width + 100.0
        )),
        "the general chrome row's Surface band still spans the content area"
    );
}

/// GQ/1518: plugin rows and grouped rows paint the sidebar conversation
/// row's exact Hover/Selected bands, and the muted description brightens
/// with the row's ink.
#[test]
fn plugin_rows_follow_the_sidebar_hover_and_selected_treatment() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 1000.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    let commands = render_element(&mut root, size, &app);
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Subagent" => Some(*origin),
            _ => None,
        })
        .expect("the Subagent card");
    let card_point = origin + vec2f(8.0, 8.0);

    // Hover: the first paint records the row under the pointer; the next
    // builds the description with the bright ink (the sidebar's one-frame
    // hover lag).
    let _ = render_at(&mut root, &app, size, card_point);
    let hovered = render_at(&mut root, &app, size, card_point);
    let hover = app.theme.color(ColorToken::Hover);
    assert!(
        hovered.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == hover
                    && rect.min_x() <= card_point.x
                    && rect.max_x() >= card_point.x
                    && rect.min_y() <= card_point.y
                    && rect.max_y() >= card_point.y
        )),
        "the plugin card paints the sidebar's Hover band: {hovered:?}"
    );
    let description = hovered
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. }
                if text.starts_with("Delegate focused work") =>
            {
                Some(*color)
            }
            _ => None,
        })
        .expect("the card description");
    assert_eq!(
        description,
        app.theme.color(ColorToken::Text),
        "the muted description brightens under the pointer like a sidebar row"
    );

    // A grouped row answers the pointer with the same rule and the same
    // muted-to-primary ink change.
    let row_origin = hovered
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "/octomus-guide" => {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the /octomus-guide row");
    let row_point = row_origin + vec2f(12.0, 8.0);
    let _ = render_at(&mut root, &app, size, row_point);
    let row_hover = render_at(&mut root, &app, size, row_point);
    assert!(
        row_hover.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == hover
                    && rect.min_x() <= row_point.x
                    && rect.max_x() >= row_point.x
                    && rect.min_y() <= row_point.y
                    && rect.max_y() >= row_point.y
        )),
        "the grouped row paints the same sidebar Hover band: {row_hover:?}"
    );
    let row_description = row_hover
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. }
                if text.starts_with("Guide to Octomus CLI") =>
            {
                Some(*color)
            }
            _ => None,
        })
        .expect("the /octomus-guide description");
    assert_eq!(
        row_description,
        app.theme.color(ColorToken::Text),
        "the row's meta line brightens under the pointer too"
    );

    // Selected: a click selects the card and the selected fill replaces the
    // hover band, exactly the sidebar conversation row's two states.
    click(&mut root, &app, card_point);
    let page = state.borrow().plugins_page.clone();
    assert_eq!(
        page.borrow().selected.borrow().as_deref(),
        Some("plugin:subagent"),
        "the card click selects it"
    );
    let selected = render_element(&mut root, size, &app);
    let selected_fill = app.theme.color(ColorToken::Selected);
    assert!(
        selected.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == selected_fill
                    && rect.min_x() <= card_point.x
                    && rect.max_x() >= card_point.x
                    && rect.min_y() <= card_point.y
                    && rect.max_y() >= card_point.y
        )),
        "the selected card paints the sidebar's Selected fill: {selected:?}"
    );
}

/// GS/1518: plugin entries are list rows like every other section and carry
/// no kebab; `+ Create` still appends a real row and the count follows.
#[test]
fn plugin_rows_are_list_rows_without_a_kebab() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 1100.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    let sidebar_width = state.borrow().sidebar_width;
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);

    // No three-dot control is drawn on the Plugins section at rest. The MCP
    // kebab is the only dots-vertical in the page and it too is hover-only.
    let dots: Vec<Vector2F> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if (*name == "dots-horizontal" || *name == "dots-vertical")
                    && origin.x > sidebar_width =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .collect();
    assert!(
        dots.is_empty(),
        "plugin rows have no kebab at rest: {dots:?}"
    );

    let origin_of = |needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {needle:?} row"))
    };
    let subagent = origin_of("Subagent");
    let remote = origin_of("Remote Execution");
    let commit = origin_of("/octomus-guide");
    let review = origin_of("/automation");
    assert!(
        (subagent.x - remote.x).abs() < 0.5,
        "plugin entries share one list column: {subagent:?} {remote:?}"
    );
    assert!(
        remote.y > subagent.y,
        "plugin entries stack as rows: {subagent:?} {remote:?}"
    );
    let plugin_pitch = remote.y - subagent.y;
    let skill_pitch = review.y - commit.y;
    assert!(
        (plugin_pitch - skill_pitch).abs() < 1.0,
        "plugin rows use the same height/spacing as the other lists: {plugin_pitch} vs {skill_pitch}"
    );
    // The Built In badge and description still sit on the row.
    assert!(texts.iter().any(|text| text == "Built In"));
    assert!(texts
        .iter()
        .any(|text| text.starts_with("Run agent work on a connected remote host")));

    // + Create -> New plugin appends a custom row and the count follows.
    let create = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "+ Create" => Some(*origin),
            _ => None,
        })
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .expect("the Plugins section's + Create");
    click(&mut root, &app, create + vec2f(8.0, 4.0));
    let create_menu = render_element(&mut root, size, &app);
    let new_plugin = create_menu
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "New plugin" => Some(*origin),
            _ => None,
        })
        .expect("the New plugin row");
    click(&mut root, &app, new_plugin + vec2f(8.0, 4.0));
    let after = render_element(&mut root, size, &app);
    let page = state.borrow().plugins_page.clone();
    assert_eq!(page.borrow().cards.len(), 3, "+ Create adds a plugin row");
    assert!(
        drawn_texts(&after)
            .iter()
            .any(|text| text == "Untitled plugin 1"),
        "the created row is drawn"
    );
}

/// GQ: the chevrons collapse and reopen their groups, and a group with no
/// rows shows its own empty state.
#[test]
fn plugin_group_sections_collapse_and_show_empty_states() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 1100.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    let commands = render_element(&mut root, size, &app);
    let header_at = |commands: &[RenderCommand], needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {needle:?} header"))
    };
    // GS/1518: Plugins is collapsible too, with the same chevron + count
    // header as the lists below it.
    assert!(
        drawn_texts(&commands).iter().any(|text| text == "Subagent"),
        "the Plugins section starts expanded"
    );
    let plugins = header_at(&commands, "Plugins");
    click(&mut root, &app, plugins + vec2f(6.0, 6.0));
    let plugins_collapsed = render_element(&mut root, size, &app);
    assert!(
        !drawn_texts(&plugins_collapsed)
            .iter()
            .any(|text| text == "Subagent"),
        "the Plugins chevron collapses its list rows"
    );
    assert!(state.borrow().plugins_page.borrow().is_collapsed("plugins"));
    click(&mut root, &app, plugins + vec2f(6.0, 6.0));
    let plugins_reopened = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&plugins_reopened)
            .iter()
            .any(|text| text == "Subagent"),
        "the Plugins chevron reopens its list rows"
    );
    let skills = header_at(&commands, "Skills & Rules");
    assert!(
        drawn_texts(&commands)
            .iter()
            .any(|text| text == "/octomus-guide"),
        "the Skills & Rules group starts expanded"
    );
    click(&mut root, &app, skills + vec2f(6.0, 6.0));
    let collapsed = render_element(&mut root, size, &app);
    assert!(
        !drawn_texts(&collapsed)
            .iter()
            .any(|text| text == "/octomus-guide"),
        "the chevron collapses the group"
    );
    assert!(state.borrow().plugins_page.borrow().is_collapsed("skills"));
    click(&mut root, &app, skills + vec2f(6.0, 6.0));
    let reopened = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&reopened)
            .iter()
            .any(|text| text == "/octomus-guide"),
        "the chevron reopens the group"
    );

    {
        let page = state.borrow().plugins_page.clone();
        let mut model = page.borrow_mut();
        model.skills.clear();
        model.agents.clear();
        model.mcps.clear();
        model.cards.clear();
    }
    let empty = render_element(&mut root, size, &app);
    let texts = drawn_texts(&empty);
    for expected in [
        "No plugins yet. Use + Create to add one.",
        "No skills or rules yet.",
        "No custom agents yet.",
        "No MCP servers yet.",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the empty state draws {expected:?}: {texts:?}"
        );
    }
}

/// GS/1518: plugin entries are one list column at every width, with the
/// same row pitch as Skills & Rules and the other grouped lists.
#[test]
fn plugin_rows_keep_the_list_pitch_at_wide_and_narrow_widths() {
    let app = AppContext::default();
    let (mut root, _state, _dir) = open_customizations_page(&app, vec2f(1200.0, 1000.0));
    let _ = render_element(&mut root, vec2f(1400.0, 1000.0), &app);
    let wide = render_element(&mut root, vec2f(1400.0, 1000.0), &app);
    let origin = |commands: &[RenderCommand], name: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == name => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {name:?} row"))
    };
    let subagent = origin(&wide, "Subagent");
    let remote = origin(&wide, "Remote Execution");
    let commit = origin(&wide, "/octomus-guide");
    let review = origin(&wide, "/automation");
    assert!(
        (subagent.x - remote.x).abs() < 0.5 && remote.y > subagent.y,
        "wide is one list column: {subagent:?} {remote:?}"
    );
    assert!(
        ((remote.y - subagent.y) - (review.y - commit.y)).abs() < 1.0,
        "wide plugin rows share the list pitch"
    );

    let _ = render_element(&mut root, vec2f(820.0, 900.0), &app);
    let narrow = render_element(&mut root, vec2f(820.0, 900.0), &app);
    let subagent = origin(&narrow, "Subagent");
    let remote = origin(&narrow, "Remote Execution");
    let commit = origin(&narrow, "/octomus-guide");
    let review = origin(&narrow, "/automation");
    assert!(
        (subagent.x - remote.x).abs() < 0.5 && remote.y > subagent.y,
        "narrow is still one list column: {subagent:?} {remote:?}"
    );
    assert!(
        ((remote.y - subagent.y) - (review.y - commit.y)).abs() < 1.0,
        "narrow plugin rows share the list pitch"
    );
}

/// GQ/1507: the page has exactly one large "Customizations" heading in the
/// content area and no tagline or descriptive subtitle beneath it.
#[test]
fn customizations_page_has_one_large_title_and_no_tagline() {
    let app = AppContext::default();
    let size = vec2f(1400.0, 2400.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    let commands = render_element(&mut root, size, &app);
    let sidebar_width = state.borrow().sidebar_width;
    let content_titles: Vec<(
        String,
        f32,
        goble_ui::platform::text_atlas::FontWeight,
        Vector2F,
    )> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                font_weight,
                ..
            } if origin.x > sidebar_width && origin.y > crate::ui::chrome::TOP_CHROME_HEIGHT => {
                Some((text.clone(), *font_size, *font_weight, *origin))
            }
            _ => None,
        })
        .collect();
    let title = content_titles
        .iter()
        .find(|(text, ..)| text == "Customizations")
        .expect("the content area draws its Customizations title");
    assert!(
        title.1 >= 24.0,
        "the title is a large page heading, not an eyebrow: {title:?}"
    );
    assert_eq!(
        title.2,
        goble_ui::platform::text_atlas::FontWeight::Bold,
        "the title is the page's bold heading"
    );
    assert_eq!(
        content_titles
            .iter()
            .filter(|(text, ..)| text == "Customizations")
            .count(),
        1,
        "there is no small eyebrow title left beside the large one: {content_titles:?}"
    );
    assert!(
        !content_titles
            .iter()
            .any(|(text, ..)| text.contains("Manage the plugins")),
        "the tagline/subtitle is removed: {content_titles:?}"
    );
    // The Plugins section header itself is still the smaller 16pt section
    // title, and no page subtitle sits between it and the rows.
    let section = content_titles
        .iter()
        .find(|(text, ..)| text == "Plugins")
        .expect("the Plugins section title");
    assert!(
        (section.1 - 16.0).abs() < 0.5,
        "the Plugins section keeps its section-title scale: {section:?}"
    );
}

/// GQ/1508-1512: plugin cards and every grouped row are flat at rest, become
/// one independent 12pt sidebar-style hover card under the pointer, keep
/// their text at the same origin while hovering, and Skills & Rules rows
/// draw no leading icon. Their slash-name starts at the same content gutter
/// as the other iconless rows.
#[test]
fn customizations_rows_are_independent_hover_only_cards() {
    let app = AppContext::default();
    let size = vec2f(1400.0, 2400.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    let sidebar_width = state.borrow().sidebar_width;
    let hover = app.theme.color(ColorToken::Hover);
    let selected_fill = app.theme.color(ColorToken::Selected);
    let border = app.theme.color(ColorToken::Border);
    let surface = app.theme.color(ColorToken::Surface);

    let origin_of = |commands: &[RenderCommand], label: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {label:?} row"))
    };
    let contains = |rect: &goble_ui::geometry::RectF, point: Vector2F| {
        point.x >= rect.min_x()
            && point.x <= rect.max_x()
            && point.y >= rect.min_y()
            && point.y <= rect.max_y()
    };
    let hover_cards = |commands: &[RenderCommand]| -> Vec<goble_ui::geometry::RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == hover
                    && (*corner_radius - 12.0).abs() < 0.01
                    && rect.width() > 300.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect()
    };
    let row_points = |commands: &[RenderCommand]| {
        [
            (
                "Subagent",
                origin_of(commands, "Subagent") + vec2f(10.0, 6.0),
            ),
            (
                "/octomus-guide",
                origin_of(commands, "/octomus-guide") + vec2f(10.0, 6.0),
            ),
            ("Explore", origin_of(commands, "Explore") + vec2f(10.0, 6.0)),
            ("Browser", origin_of(commands, "Browser") + vec2f(10.0, 6.0)),
        ]
    };

    // At rest: no row or card band, no card fill and no group border/panel.
    // The page's own sheet is ContentBg; the only content fill at rest is
    // the tiny MCP status dot and icon tiles, never a full-width card.
    let rest = render_element(&mut root, size, &app);
    let points = row_points(&rest);
    for (label, point) in points.iter().copied() {
        assert!(
            !hover_cards(&rest).iter().any(|band| contains(band, point)),
            "the {label:?} row is flat at rest"
        );
    }
    assert!(
        hover_cards(&rest).is_empty(),
        "no hover card is painted without the pointer"
    );
    assert!(
        !rest.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if (*color == selected_fill || *color == surface)
                    && rect.width() > 300.0
                    && rect.min_x() > sidebar_width
                    && rect.min_y() > crate::ui::chrome::TOP_CHROME_HEIGHT
        )),
        "rows have no persistent card background"
    );
    assert!(
        !rest.iter().any(|command| matches!(
            command,
            RenderCommand::StrokeRect { rect, color, .. }
                if *color == border
                    && rect.width() > 300.0
                    && rect.min_x() > sidebar_width
                    && rect.min_y() > crate::ui::chrome::TOP_CHROME_HEIGHT
        )),
        "rows have no persistent card border or shared group panel"
    );

    // Skills & Rules: slash command + Built In badge + one-line description,
    // with no leading icon and no icon-sized placeholder gap. The slash-name
    // starts at the row's content gutter, so it aligns with the Custom Agents
    // rows that have never drawn an icon.
    let skill = origin_of(&rest, "/octomus-guide");
    let agent = origin_of(&rest, "Explore");
    assert!(
        (skill.x - agent.x).abs() < 0.5,
        "Skills & Rules names align left with the iconless Custom Agents rows: {skill:?} {agent:?}"
    );
    let skill_band = goble_ui::geometry::rectf(
        skill.x - 34.0,
        skill.y - 10.0,
        size.x - sidebar_width - 64.0,
        36.0,
    );
    assert!(
        !rest.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { origin, .. }
                if origin.x > sidebar_width
                    && origin.y >= skill_band.min_y()
                    && origin.y <= skill_band.max_y()
        )),
        "Skills & Rules rows draw no leading icon (and no placeholder glyph)"
    );
    let skill_texts: Vec<&str> = rest
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if origin.x > sidebar_width
                    && origin.y >= skill_band.min_y()
                    && origin.y <= skill_band.max_y() =>
            {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        skill_texts,
        vec![
            "/octomus-guide",
            "Built In",
            "Guide to Octomus CLI, desktop, slash commands, keys and customizations.",
        ],
        "a Skills & Rules row is only the name, badge and one-line description"
    );
    // GS/1517: Custom Agents draw no leading icon either — only the name,
    // Built In badge and description.
    let agent = origin_of(&rest, "Explore");
    assert!(
        !rest.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { origin, .. }
                if origin.x > sidebar_width
                    && (origin.y - (agent.y - 6.0)).abs() < 12.0
        )),
        "Custom Agents rows draw no leading icon"
    );
    let agent_texts: Vec<&str> = rest
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if origin.x > sidebar_width && (origin.y - agent.y).abs() < 24.0 =>
            {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        agent_texts,
        vec![
            "Explore",
            "Built In",
            "Read-only agent that searches the workspace and reports what it finds.",
        ],
        "a Custom Agents row is only the name, badge and description"
    );

    // Hover each row in turn: exactly one independent card is painted, it
    // has the conversation row's 12pt Hover fill, it belongs to that row
    // only, and the row labels do not move.
    for (label, point) in points.iter().copied() {
        let _ = render_element(&mut root, size, &app);
        let rest = render_element(&mut root, size, &app);
        let rest_origins: Vec<Vector2F> = row_points(&rest)
            .iter()
            .map(|(_, point)| *point - vec2f(10.0, 6.0))
            .collect();
        let _ = render_at(&mut root, &app, size, point);
        let hovered = render_at(&mut root, &app, size, point);
        let cards = hover_cards(&hovered);
        assert_eq!(
            cards.len(),
            1,
            "the {label:?} hover paints exactly one independent card: {cards:?}"
        );
        assert!(
            contains(&cards[0], point),
            "the {label:?} card sits under its own row: {cards:?}"
        );
        for (other, other_point) in row_points(&hovered) {
            if other != label {
                assert!(
                    !contains(&cards[0], other_point),
                    "the {label:?} card does not share a panel with {other:?}"
                );
            }
        }
        let hovered_origins: Vec<Vector2F> = row_points(&hovered)
            .iter()
            .map(|(_, point)| *point - vec2f(10.0, 6.0))
            .collect();
        assert_eq!(
            rest_origins, hovered_origins,
            "the {label:?} hover card must not shift the rows"
        );
    }

    // GS/1518: the Plugins list row is one full-width independent card, not
    // half of a two-column grid, and hovering it never paints a band over
    // the next plugin row.
    let rest = render_element(&mut root, size, &app);
    let subagent = origin_of(&rest, "Subagent") + vec2f(10.0, 6.0);
    let remote = origin_of(&rest, "Remote Execution") + vec2f(10.0, 6.0);
    let _ = render_at(&mut root, &app, size, subagent);
    let hovered = render_at(&mut root, &app, size, subagent);
    let cards = hover_cards(&hovered);
    assert_eq!(cards.len(), 1, "one plugin row is hovered at a time");
    assert!(
        !contains(&cards[0], remote),
        "the Subagent row's card does not sit over the next plugin row: {cards:?}"
    );
    assert!(
        cards[0].width() > (size.x - sidebar_width) / 2.0,
        "the plugin hover card is a list row, not a grid cell: {cards:?}"
    );
}

/// GS/1515: an MCP row expands its tool list, the tool count sits right
/// after the name, and a tool click flips it between enabled and disabled
/// (muted + struck through when disabled).
#[test]
fn mcp_rows_expand_and_toggle_enabled_and_disabled_tools() {
    let app = AppContext::default();
    let size = vec2f(1400.0, 2400.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    let commands = render_element(&mut root, size, &app);
    let origin_of = |commands: &[RenderCommand], needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {needle:?} label"))
    };

    let browser = origin_of(&commands, "Browser");
    let summary = origin_of(&commands, "9 tools enabled");
    assert!(
        summary.x > browser.x && summary.x - browser.x < 140.0,
        "the tool count follows the server name immediately: {browser:?} {summary:?}"
    );
    assert!(
        summary.x < size.x * 0.75,
        "the tool count is not pinned to the far right: {summary:?}"
    );
    assert!(
        !drawn_texts(&commands).iter().any(|text| text == "navigate"),
        "the server starts collapsed"
    );

    click(&mut root, &app, browser + vec2f(20.0, 6.0));
    let expanded = render_element(&mut root, size, &app);
    let page = state.borrow().plugins_page.clone();
    assert!(
        page.borrow().is_mcp_expanded("mcp-browser"),
        "clicking the row expands its tools"
    );
    let texts = drawn_texts(&expanded);
    for tool in ["navigate", "click", "evaluate"] {
        assert!(
            texts.iter().any(|text| text == tool),
            "the expanded row lists {tool:?}: {texts:?}"
        );
    }

    // The disabled tool is muted and carries a one-point strike line over
    // its own label.
    let muted = app.theme.color(ColorToken::Muted);
    let evaluate = origin_of(&expanded, "evaluate");
    let evaluate_ink = expanded
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == "evaluate" => Some(*color),
            _ => None,
        })
        .expect("the disabled tool's label");
    assert_eq!(evaluate_ink, muted, "a disabled tool is muted");
    let strike = expanded.iter().any(|command| match command {
        RenderCommand::FillRect { rect, color, .. } => {
            *color == muted
                && (rect.height() - 1.0).abs() < 0.01
                && rect.width() > 20.0
                && rect.min_x() >= evaluate.x - 1.0
                && rect.min_y() > evaluate.y + 6.0
                && rect.min_y() < evaluate.y + 12.0
        }
        _ => false,
    });
    assert!(
        strike,
        "a disabled tool is drawn with a horizontal strike-through: {evaluate:?}"
    );

    // Clicking the tool toggles it: enabled, normal ink, count follows.
    click(&mut root, &app, evaluate + vec2f(8.0, 4.0));
    let toggled = render_element(&mut root, size, &app);
    let browser_entry = page
        .borrow()
        .mcps
        .iter()
        .find(|mcp| mcp.id == "mcp-browser")
        .cloned()
        .unwrap();
    assert!(
        browser_entry
            .tools
            .iter()
            .find(|tool| tool.name == "evaluate")
            .unwrap()
            .enabled,
        "clicking a tool enables it"
    );
    assert!(
        drawn_texts(&toggled)
            .iter()
            .any(|text| text == "10 tools enabled"),
        "the count follows the live tool state"
    );
    let toggled_ink = toggled
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == "evaluate" => Some(*color),
            _ => None,
        })
        .expect("the enabled tool's label");
    assert_eq!(
        toggled_ink,
        app.theme.color(ColorToken::Text),
        "an enabled tool returns to normal ink"
    );

    // Collapse again from the header.
    let browser = origin_of(&toggled, "Browser");
    click(&mut root, &app, browser + vec2f(20.0, 6.0));
    let collapsed = render_element(&mut root, size, &app);
    assert!(
        !drawn_texts(&collapsed)
            .iter()
            .any(|text| text == "navigate"),
        "clicking the header collapses the tools again"
    );
}

/// GS/1516: the MCP kebab is hover-only and opens Restart, Enable/Disable
/// and Delete; Delete asks for confirmation before removing the server.
#[test]
fn mcp_kebab_is_hover_only_and_its_actions_change_the_page() {
    let app = AppContext::default();
    let size = vec2f(1400.0, 2400.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    let sidebar_width = state.borrow().sidebar_width;
    let origin_of = |commands: &[RenderCommand], needle: &str| {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {needle:?} label"))
    };
    let kebab = |commands: &[RenderCommand], row: Vector2F| {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if *name == "dots-vertical"
                    && origin.x > sidebar_width
                    && (origin.y - row.y).abs() < 30.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
    };

    let rest = render_element(&mut root, size, &app);
    assert!(
        kebab(&rest, origin_of(&rest, "Browser")).is_none(),
        "the MCP kebab is not drawn at rest"
    );

    let browser = origin_of(&rest, "Browser");
    let row_point = browser + vec2f(18.0, 6.0);
    let _ = render_at(&mut root, &app, size, row_point);
    let hovered = render_at(&mut root, &app, size, row_point);
    let dots = kebab(&hovered, browser).expect("the hovered row draws its kebab");

    click(&mut root, &app, dots + vec2f(8.0, 8.0));
    let menu = render_element(&mut root, size, &app);
    for expected in ["Restart", "Disable", "Delete"] {
        assert!(
            drawn_texts(&menu).iter().any(|text| text == expected),
            "the kebab menu draws {expected:?}"
        );
    }

    // Restart reports a real status line.
    let restart = origin_of(&menu, "Restart");
    click(&mut root, &app, restart + vec2f(8.0, 4.0));
    let after_restart = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&after_restart)
            .iter()
            .any(|text| text == "Restarted Browser."),
        "Restart acknowledges the server"
    );

    // Disable flips the server and the row summary with it.
    let browser = origin_of(&after_restart, "Browser");
    let row_point = browser + vec2f(18.0, 6.0);
    let _ = render_at(&mut root, &app, size, row_point);
    let hovered = render_at(&mut root, &app, size, row_point);
    let dots = kebab(&hovered, browser).expect("the kebab returns under the pointer");
    click(&mut root, &app, dots + vec2f(8.0, 8.0));
    let menu = render_element(&mut root, size, &app);
    let disable = origin_of(&menu, "Disable");
    click(&mut root, &app, disable + vec2f(8.0, 4.0));
    let disabled = render_element(&mut root, size, &app);
    let page = state.borrow().plugins_page.clone();
    assert!(
        !page
            .borrow()
            .mcps
            .iter()
            .find(|mcp| mcp.id == "mcp-browser")
            .unwrap()
            .enabled,
        "Disable turns the server off"
    );
    assert!(
        drawn_texts(&disabled)
            .iter()
            .any(|text| text == "12 tools disabled"),
        "the disabled server's row says so: {:?}",
        drawn_texts(&disabled)
    );

    // The menu now offers Enable instead.
    let browser = origin_of(&disabled, "Browser");
    let row_point = browser + vec2f(18.0, 6.0);
    let _ = render_at(&mut root, &app, size, row_point);
    let hovered = render_at(&mut root, &app, size, row_point);
    let dots = kebab(&hovered, browser).expect("the kebab returns under the pointer");
    click(&mut root, &app, dots + vec2f(8.0, 8.0));
    let menu = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&menu).iter().any(|text| text == "Enable"),
        "a disabled server offers Enable"
    );
    let enable = origin_of(&menu, "Enable");
    click(&mut root, &app, enable + vec2f(8.0, 4.0));
    let enabled = render_element(&mut root, size, &app);
    assert!(
        page.borrow()
            .mcps
            .iter()
            .find(|mcp| mcp.id == "mcp-browser")
            .unwrap()
            .enabled,
        "Enable turns it back on"
    );

    // Delete confirms: nothing leaves the page until the confirmation's
    // own Delete is pressed.
    let browser = origin_of(&enabled, "Browser");
    let row_point = browser + vec2f(18.0, 6.0);
    let _ = render_at(&mut root, &app, size, row_point);
    let hovered = render_at(&mut root, &app, size, row_point);
    let dots = kebab(&hovered, browser).expect("the kebab returns under the pointer");
    click(&mut root, &app, dots + vec2f(8.0, 8.0));
    let menu = render_element(&mut root, size, &app);
    let delete = origin_of(&menu, "Delete");
    click(&mut root, &app, delete + vec2f(8.0, 4.0));
    let confirm = render_element(&mut root, size, &app);
    assert!(drawn_texts(&confirm)
        .iter()
        .any(|text| text == "Delete “Browser”?"));
    assert_eq!(
        page.borrow().mcps.len(),
        2,
        "Delete asks before removing the server"
    );
    let confirm_delete = confirm
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Delete" => Some(*origin),
            _ => None,
        })
        .expect("the confirmation's Delete button");
    click(&mut root, &app, confirm_delete + vec2f(8.0, 4.0));
    let removed = render_element(&mut root, size, &app);
    assert_eq!(
        page.borrow().mcps.len(),
        1,
        "the confirmed Delete removes the server"
    );
    assert!(
        !drawn_texts(&removed)
            .iter()
            .any(|text| text == "Browser" || text.starts_with("Browser")),
        "the removed server row is gone"
    );
}

/// EW: Customizations is exclusive with Automations and Settings in both
/// directions, and picking a conversation from the sidebar returns to the
/// conversation (closing the page and restoring the side panel it hid).
#[test]
fn customizations_is_exclusive_and_a_conversation_click_returns() {
    let app = AppContext::default();
    let (mut root, state, _dir) = app_root();
    let size = vec2f(1200.0, 900.0);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.conversations = vec![goble_ui::elements::ConversationEntry::new(
            "customizations-chat",
            "Plan the launch",
            "A conversation outside the page",
            "now",
        )];
    }
    let click_sidebar = |root: &mut Box<dyn Element>, label: &str| {
        let commands = render_element(root, size, &app);
        let origin = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == label && origin.x < 260.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap_or_else(|| panic!("{label:?} in the sidebar"));
        click(root, &app, origin + vec2f(8.0, 6.0));
    };

    click_sidebar(&mut root, "Customizations");
    {
        let s = state.borrow();
        assert!(s.customizations_open);
        assert_eq!(s.customizations_restore_sidebar, Some(true));
        assert!(!s.right_sidebar_open, "the page hides the side panel");
    }

    // Opening Settings closes Customizations.
    state.borrow_mut().open_settings_tab(None);
    {
        let s = state.borrow();
        assert!(!s.customizations_open, "Settings closes Customizations");
        assert!(s.settings_overlay_open, "Settings is the target surface");
    }

    // Opening Customizations closes the Settings sheet.
    state.borrow_mut().toggle_customizations();
    {
        let s = state.borrow();
        assert!(s.customizations_open);
        assert!(!s.settings_overlay_open, "the Settings sheet is closed");
    }

    // Opening Automations closes Customizations.
    state.borrow_mut().toggle_automations();
    {
        let s = state.borrow();
        assert!(s.automations_open, "Automations owns the page");
        assert!(!s.customizations_open, "Customizations is closed");
    }

    // ... and opening Customizations closes Automations.
    state.borrow_mut().toggle_customizations();
    {
        let s = state.borrow();
        assert!(s.customizations_open);
        assert!(!s.automations_open);
    }

    // Selecting a conversation is navigation: the page closes, the side
    // panel comes back and the conversation is the surface on screen.
    click_sidebar(&mut root, "Plan the launch");
    {
        let s = state.borrow();
        assert!(
            !s.customizations_open,
            "a conversation click closes Customizations"
        );
        assert_eq!(s.customizations_restore_sidebar, None);
        assert_eq!(
            s.selected_id.as_deref(),
            Some("customizations-chat"),
            "the conversation is the surface on screen"
        );
    }
}

// ---------------------------------------------------------------------------
// IH: Plugins → Subagent limits
// ---------------------------------------------------------------------------

fn exact_text_origin(commands: &[RenderCommand], needle: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
        _ => None,
    })
}

/// The settings card's own 1px border, the rounded casing around both inputs.
/// Matched by the section card radius and by containing the first and last
/// row labels, so the Plugins page behind the surface cannot masquerade as it.
fn settings_card_around(commands: &[RenderCommand], first: Vector2F, last: Vector2F) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                width,
                corner_radius,
                ..
            } if (*width - 1.0).abs() < 0.01
                && (*corner_radius - 12.0).abs() < 0.01
                && first.x >= rect.min_x()
                && first.x <= rect.max_x()
                && first.y >= rect.min_y()
                && first.y <= rect.max_y()
                && last.y >= rect.min_y()
                && last.y <= rect.max_y() =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the card border around the inputs")
}

/// A `SettingsButton`'s 28pt rect: a secondary button paints a fill and a 1px
/// border at the button radius, a primary one paints the accent fill.
fn settings_button_rect(commands: &[RenderCommand], text_origin: Vector2F) -> RectF {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            }
            | RenderCommand::StrokeRect {
                rect,
                corner_radius,
                ..
            } if (*corner_radius - 8.0).abs() < 0.01
                && (rect.height() - 28.0).abs() < 0.01
                && text_origin.x >= rect.min_x()
                && text_origin.x <= rect.max_x()
                && text_origin.y >= rect.min_y()
                && text_origin.y <= rect.max_y() =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the settings button rect")
}

#[test]
fn plugins_lists_the_subagent_limits_entry_and_opens_a_surface_over_the_page() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);

    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Subagent limits"),
        "the Plugins section has the subagent-limits entry: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "1 depth · 8 parallel"),
        "the entry shows the defaults 1/8 before the surface opens: {texts:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if *name == "sliders"
        )),
        "the entry carries its sliders glyph"
    );

    let entry = exact_text_origin(&commands, "Subagent limits").expect("the limits entry");
    click(&mut root, &app, entry + vec2f(12.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);

    {
        let s = state.borrow();
        assert!(s.customizations_open, "the Plugins page stays behind");
        let plugins = s.plugins_page.borrow();
        assert!(
            plugins.limits_open(),
            "the limits surface is stacked over it"
        );
        assert_eq!(plugins.limits_depth_draft(), "1");
        assert_eq!(plugins.limits_parallel_draft(), "8");
    }
    for expected in [
        "Back",
        "Plugins / Subagent limits",
        "Subagent limits",
        "Maximum recursion depth",
        "Subagent parallelism limit",
        "Save",
        "Reset",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the surface draws {expected:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| text == "No plugins yet."),
        "the empty Plugins section is not substituted for the surface"
    );
}

/// TODO 1855: the bordered card groups the two numeric inputs only. `Reset`
/// and `Save` sit below that card, on one right-aligned row outside the
/// border rather than in the card's footer.
#[test]
fn subagent_limits_actions_sit_outside_the_card_right_aligned() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    state.borrow().plugins_page.borrow().open_limits(1, 8);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);

    let depth = exact_text_origin(&commands, "Maximum recursion depth").expect("depth row");
    let parallel =
        exact_text_origin(&commands, "Subagent parallelism limit").expect("parallel row");
    let save = exact_text_origin(&commands, "Save").expect("Save");
    let reset = exact_text_origin(&commands, "Reset").expect("Reset");

    let card = settings_card_around(&commands, depth, parallel);
    assert!(
        save.y > card.max_y() && reset.y > card.max_y(),
        "Save/Reset are below the card, outside its border: card {card:?}, Save {save:?}, Reset {reset:?}"
    );

    let reset_rect = settings_button_rect(&commands, reset);
    let save_rect = settings_button_rect(&commands, save);
    assert!(
        reset_rect.max_x() < save_rect.min_x(),
        "Reset precedes Save on the action row"
    );
    assert!(
        (reset_rect.min_y() - save_rect.min_y()).abs() < 1.0,
        "Reset and Save share one row: {reset_rect:?} vs {save_rect:?}"
    );
    assert!(
        (save_rect.max_x() - card.max_x()).abs() <= 1.0,
        "the action row is right-aligned with the card: Save right {}, card right {}",
        save_rect.max_x(),
        card.max_x()
    );
    assert!(
        save.x > card.min_x() + card.width() / 2.0,
        "the actions sit in the page column's right half: Save {save:?}, card {card:?}"
    );
}

#[test]
fn back_returns_to_plugins_exactly_where_it_was_and_keeps_the_draft() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);

    let commands = render_element(&mut root, size, &app);
    let entry = exact_text_origin(&commands, "Subagent limits").expect("the limits entry");
    click(&mut root, &app, entry + vec2f(12.0, 6.0));
    let _ = render_element(&mut root, size, &app);

    // Move the page behind the surface and type into the depth field.
    let page_scroll = state.borrow().plugins_page.borrow().scroll.clone();
    page_scroll.borrow_mut().scroll_by(90.0);
    let _ = render_element(&mut root, size, &app);
    let before = page_scroll.borrow().offset();
    assert!(
        before > 0.0,
        "the Plugins page is scrolled behind the surface"
    );
    state
        .borrow()
        .plugins_page
        .borrow()
        .set_limits_depth_draft("2".into());
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Back"),
        "the surface has its Back control: {texts:?}"
    );

    let back = exact_text_origin(&commands, "Back").expect("the Back control");
    click(&mut root, &app, back + vec2f(10.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);

    {
        let s = state.borrow();
        assert!(s.customizations_open, "Back lands on the Plugins page");
        let plugins = s.plugins_page.borrow();
        assert!(!plugins.limits_open(), "Back closes the limits surface");
        assert_eq!(
            plugins.limits_depth_draft(),
            "2",
            "Back preserves the unsaved draft"
        );
    }
    assert_eq!(
        page_scroll.borrow().offset(),
        before,
        "the Plugins page keeps its scroll position"
    );
    assert!(
        texts.iter().any(|text| text == "Subagent limits"),
        "the Plugins entry is visible again: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Plugins / Subagent limits"),
        "the surface's breadcrumb is gone"
    );

    // Reopening resumes the draft rather than resetting it to the file.
    let entry = exact_text_origin(&commands, "Subagent limits").expect("the limits entry");
    click(&mut root, &app, entry + vec2f(12.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    assert_eq!(
        state.borrow().plugins_page.borrow().limits_depth_draft(),
        "2",
        "the re-opened surface keeps the draft"
    );
}

#[test]
fn subagent_limits_validate_inline_persist_and_reset_to_defaults() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, dir) = open_customizations_page(&app, size);
    let config = dir.path().join("config.toml");
    state.borrow().plugins_page.borrow().open_limits(1, 8);
    let _ = render_element(&mut root, size, &app);

    // Empty and out-of-range values get their own inline sentences.
    state
        .borrow()
        .plugins_page
        .borrow()
        .set_limits_depth_draft(String::new());
    state
        .borrow()
        .plugins_page
        .borrow()
        .set_limits_parallel_draft("0".into());
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Enter a value."),
        "the empty depth input explains itself: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text == "Enter a whole number from 1 to 64."),
        "the zero parallelism value is out of range: {texts:?}"
    );

    // Save is disabled while invalid: a press writes nothing.
    let save = exact_text_origin(&commands, "Save").expect("the Save button");
    click(&mut root, &app, save + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let invalid = std::fs::read_to_string(&config).unwrap_or_default();
    assert!(
        !invalid.contains("max_subagent_depth"),
        "an invalid Save never writes the file: {invalid:?}"
    );

    // Depth above the documented bound is rejected with its range.
    state
        .borrow()
        .plugins_page
        .borrow()
        .set_limits_depth_draft("9".into());
    state
        .borrow()
        .plugins_page
        .borrow()
        .set_limits_parallel_draft("12".into());
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts
            .iter()
            .any(|text| text == "Enter a whole number from 0 to 8."),
        "the depth input names its 0–8 range: {texts:?}"
    );

    // A valid pair writes both keys through the settings service.
    state
        .borrow()
        .plugins_page
        .borrow()
        .set_limits_depth_draft("2".into());
    let commands = render_element(&mut root, size, &app);
    let save = exact_text_origin(&commands, "Save").expect("the Save button");
    click(&mut root, &app, save + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let saved = std::fs::read_to_string(&config).expect("config.toml");
    assert!(
        saved.contains("max_subagent_depth = 2"),
        "the recursion depth persists: {saved:?}"
    );
    assert!(
        saved.contains("subagent_parallelism = 12"),
        "the parallelism limit persists: {saved:?}"
    );
    let commands = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&commands)
            .iter()
            .any(|text| text.contains("Saved to config.toml")),
        "the surface confirms the write"
    );

    // Reset unsets both keys and restores the 1/8 defaults in the inputs.
    let reset = exact_text_origin(&commands, "Reset").expect("the Reset button");
    click(&mut root, &app, reset + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let reset_text = std::fs::read_to_string(&config).expect("config.toml");
    assert!(
        !reset_text.contains("max_subagent_depth") && !reset_text.contains("subagent_parallelism"),
        "Reset removes both keys: {reset_text:?}"
    );
    let plugins = state.borrow().plugins_page.clone();
    assert_eq!(plugins.borrow().limits_depth_draft(), "1");
    assert_eq!(plugins.borrow().limits_parallel_draft(), "8");
}

// ---------------------------------------------------------------------------
// IV: Plugins → Search, Agent loop and Shell surfaces
// ---------------------------------------------------------------------------

/// The three settings entries are part of the Plugins inventory, each shows the
/// stored value, and each opens its own surface over the page with Back.
#[test]
fn plugins_lists_search_agent_loop_and_shell_entries_and_opens_each_surface() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);

    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    for expected in [
        "Search mode",
        "Agent loop",
        "Shell limits",
        "Automatic",
        "10 parallel",
        "60000 ms · 64000 bytes",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the Plugins page lists {expected:?}: {texts:?}"
        );
    }

    // Search: a separate surface with Back and the active-mode sentence.
    let entry = exact_text_origin(&commands, "Search mode").expect("the Search entry");
    click(&mut root, &app, entry + vec2f(12.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    {
        let s = state.borrow();
        assert!(s.customizations_open, "the Plugins page stays behind");
        let plugins = s.plugins_page.borrow();
        assert!(plugins.search_open(), "the Search surface is stacked");
        assert_eq!(
            plugins.search_mode(),
            goble_core::harness::WebSearchMode::Automatic
        );
    }
    for expected in [
        "Back",
        "Plugins / Search",
        "Search",
        "Search mode",
        "Automatic",
        "Active mode: Uses the configured Search API when one is set; otherwise fetches results directly.",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the Search surface draws {expected:?}: {texts:?}"
        );
    }
    let back = exact_text_origin(&commands, "Back").expect("Search Back");
    click(&mut root, &app, back + vec2f(10.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    assert!(!state.borrow().plugins_page.borrow().search_open());

    // Agent loop: one numeric input, default 10.
    let commands = render_element(&mut root, size, &app);
    let entry = exact_text_origin(&commands, "Agent loop").expect("the Agent loop entry");
    click(&mut root, &app, entry + vec2f(12.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    {
        let s = state.borrow();
        let plugins = s.plugins_page.borrow();
        assert!(plugins.agent_loop_open());
        assert_eq!(plugins.agent_loop.draft(0), "10");
    }
    for expected in [
        "Back",
        "Plugins / Agent loop",
        "Agent loop",
        "Parallel tool calls",
        "10",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the Agent loop surface draws {expected:?}: {texts:?}"
        );
    }
    let back = exact_text_origin(&commands, "Back").expect("Agent loop Back");
    click(&mut root, &app, back + vec2f(10.0, 6.0));
    let _ = render_element(&mut root, size, &app);

    // Shell: the timeout and the per-stream cap, on 60000/64000.
    let commands = render_element(&mut root, size, &app);
    let entry = exact_text_origin(&commands, "Shell limits").expect("the Shell entry");
    click(&mut root, &app, entry + vec2f(12.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    {
        let s = state.borrow();
        let plugins = s.plugins_page.borrow();
        assert!(plugins.shell_open());
        assert_eq!(plugins.shell.draft(0), "60000");
        assert_eq!(plugins.shell.draft(1), "64000");
    }
    for expected in [
        "Back",
        "Plugins / Shell",
        "Shell",
        "Command timeout (ms)",
        "How long one command may run before it is terminated.",
        "Output cap per stream (bytes)",
        "60000",
        "64000",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "the Shell surface draws {expected:?}: {texts:?}"
        );
    }
}

/// Escape closes the stacked surface and leaves Customizations and its page
/// state intact.
#[test]
fn escape_closes_a_plugin_settings_surface_without_leaving_plugins() {
    use goble_ui::event::ModifiersState;

    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, _dir) = open_customizations_page(&app, size);
    state.borrow().plugins_page.borrow().open_agent_loop(10);
    let _ = render_element(&mut root, size, &app);

    let escape = DispatchedEvent::KeyDown {
        key: "Escape".to_string(),
        modifiers: ModifiersState::none(),
    };
    let mut ctx = goble_ui::elements::EventContext::default();
    let _ = root.dispatch_event(&escape, &mut ctx, &app);
    let _ = render_element(&mut root, size, &app);

    let s = state.borrow();
    assert!(s.customizations_open, "Escape stays on the Plugins page");
    assert!(!s.plugins_page.borrow().surface_open());
}

/// Selecting a search mode writes it immediately and the surface explains the
/// mode now in force.
#[test]
fn search_mode_selection_persists_and_explains_the_active_mode() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, dir, desktop) = open_customizations_page_with_desktop(&app, size);
    let config = dir.path().join("config.toml");
    state
        .borrow()
        .plugins_page
        .borrow()
        .open_search(goble_core::harness::WebSearchMode::Automatic);
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);

    // The entry behind the surface also says Automatic, to the right of the
    // select's own control column; the select trigger is the left-most.
    let trigger = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Automatic" => Some(*origin),
            _ => None,
        })
        .min_by(|a, b| a.x.partial_cmp(&b.x).unwrap())
        .expect("the search select");
    click(&mut root, &app, trigger + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    assert!(
        *state
            .borrow()
            .plugins_page
            .borrow()
            .search
            .menu_open()
            .borrow(),
        "the select opens its mode menu"
    );
    // Close the menu; the menu's rows are a deferred layer the plain frame
    // helper does not paint, so the selection below goes through the same
    // state write the select's on-change runs.
    click(&mut root, &app, trigger + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);

    let page = state.borrow().plugins_page.clone();
    page.borrow()
        .set_search_mode(goble_core::harness::WebSearchMode::Api);
    let actions = crate::actions::settings_actions::make_settings_actions(
        Rc::clone(&state),
        Some(desktop),
        Rc::new(RefCell::new(crate::media::MediaState::mock())),
    );
    actions.dispatch(crate::ui::settings::SettingsAction::SaveWebSearchMode {
        mode: "api".to_string(),
    });
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);

    assert_eq!(
        state.borrow().plugins_page.borrow().search_mode(),
        goble_core::harness::WebSearchMode::Api
    );
    let saved = std::fs::read_to_string(&config).expect("config.toml");
    assert!(
        saved.contains("web_search_mode = \"api\""),
        "the selection persists: {saved:?}"
    );
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text
            == "Active mode: Sends every web search to the configured Search API endpoint."),
        "the description follows the active mode: {texts:?}"
    );

    // Reset clears the key back to Automatic through the surface button.
    let reset = exact_text_origin(&commands, "Reset").expect("Reset");
    click(&mut root, &app, reset + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    assert_eq!(
        state.borrow().plugins_page.borrow().search_mode(),
        goble_core::harness::WebSearchMode::Automatic
    );
    let reset_text = std::fs::read_to_string(&config).expect("config.toml");
    assert!(
        !reset_text.contains("web_search_mode"),
        "Reset removes the key, restoring Automatic: {reset_text:?}"
    );
}

/// The Agent loop and Shell inputs validate inline, persist through the
/// settings service and reset to their defaults.
#[test]
fn agent_loop_and_shell_validate_persist_and_reset_to_defaults() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 900.0);
    let (mut root, state, dir) = open_customizations_page(&app, size);
    let config = dir.path().join("config.toml");

    // Agent loop: empty and out-of-range are rejected before Save.
    state.borrow().plugins_page.borrow().open_agent_loop(10);
    {
        let page = state.borrow().plugins_page.clone();
        page.borrow().agent_loop.set_draft(0, String::new());
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Enter a value."),
        "the empty cap explains itself: {texts:?}"
    );
    let save = exact_text_origin(&commands, "Save").expect("Save");
    click(&mut root, &app, save + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let empty_write = std::fs::read_to_string(&config).unwrap_or_default();
    assert!(
        !empty_write.contains("parallel_tool_calls"),
        "an invalid Save writes nothing: {empty_write:?}"
    );

    {
        let page = state.borrow().plugins_page.clone();
        page.borrow().agent_loop.set_draft(0, "0".into());
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    assert!(
        drawn_texts(&commands)
            .iter()
            .any(|text| text == "Enter a whole number from 1 to 64."),
        "the zero cap names its range"
    );

    {
        let page = state.borrow().plugins_page.clone();
        page.borrow().agent_loop.set_draft(0, "4".into());
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let save = exact_text_origin(&commands, "Save").expect("Save");
    click(&mut root, &app, save + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let saved = std::fs::read_to_string(&config).expect("config.toml");
    assert!(
        saved.contains("parallel_tool_calls = 4"),
        "the cap persists: {saved:?}"
    );
    let reset = exact_text_origin(&render_element(&mut root, size, &app), "Reset").expect("Reset");
    click(&mut root, &app, reset + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    assert_eq!(
        state.borrow().plugins_page.borrow().agent_loop.draft(0),
        "10"
    );

    // Shell: both inputs validate, persist and reset.
    state
        .borrow()
        .plugins_page
        .borrow()
        .open_shell(60_000, 64_000);
    {
        let page = state.borrow().plugins_page.clone();
        page.borrow().shell.set_draft(0, "0".into());
        page.borrow().shell.set_draft(1, String::new());
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts
            .iter()
            .any(|text| text == "Enter a whole number from 1 to 3600000."),
        "the timeout range is named: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Enter a value."),
        "the empty cap explains itself: {texts:?}"
    );

    {
        let page = state.borrow().plugins_page.clone();
        page.borrow().shell.set_draft(0, "9000".into());
        page.borrow().shell.set_draft(1, "32000".into());
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let save = exact_text_origin(&commands, "Save").expect("Save");
    click(&mut root, &app, save + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let saved = std::fs::read_to_string(&config).expect("config.toml");
    assert!(
        saved.contains("shell_command_timeout_ms = 9000"),
        "the timeout persists: {saved:?}"
    );
    assert!(
        saved.contains("shell_output_cap_bytes = 32000"),
        "the cap persists: {saved:?}"
    );
    let reset = exact_text_origin(&render_element(&mut root, size, &app), "Reset").expect("Reset");
    click(&mut root, &app, reset + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let plugins = state.borrow().plugins_page.clone();
    assert_eq!(plugins.borrow().shell.draft(0), "60000");
    assert_eq!(plugins.borrow().shell.draft(1), "64000");
    let reset_text = std::fs::read_to_string(&config).expect("config.toml");
    assert!(
        !reset_text.contains("shell_command_timeout_ms")
            && !reset_text.contains("shell_output_cap_bytes"),
        "Reset removes both keys: {reset_text:?}"
    );
}

/// Plugins → Computer use: the entry shows the stored policy, opens its own
/// surface, and Save/Reset write/unset the `[cua]` section in config.toml.
#[test]
fn plugins_lists_computer_use_entry_and_persists_cua_policy() {
    let app = AppContext::default();
    let size = vec2f(1200.0, 950.0);
    let (mut root, state, dir, _desktop) = open_customizations_page_with_desktop(&app, size);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text == "Computer use"),
        "the Plugins page lists the Computer use entry: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Off"),
        "the entry shows the default disabled policy: {texts:?}"
    );
    let entry = exact_text_origin(&commands, "Computer use").expect("the Computer use entry");
    click(&mut root, &app, entry + vec2f(12.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let texts = drawn_texts(&commands);
    for expected in [
        "Back",
        "Plugins / Computer use",
        "Allow system input",
        "Application consent",
        "Disruption levels:",
    ] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "the Computer use surface draws {expected:?}: {texts:?}"
        );
    }
    assert!(state.borrow().plugins_page.borrow().cua_open());

    {
        let page = state.borrow().plugins_page.clone();
        page.borrow().set_cua_enabled(true);
        page.borrow().set_cua_allow_system_input(true);
        page.borrow().set_cua_consent("always");
    }
    let _ = render_element(&mut root, size, &app);
    let commands = render_element(&mut root, size, &app);
    let save = exact_text_origin(&commands, "Save").expect("Save");
    click(&mut root, &app, save + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let saved = std::fs::read_to_string(dir.path().join("config.toml")).expect("config.toml");
    assert!(
        saved.contains("[cua]"),
        "the cua section is written: {saved:?}"
    );
    assert!(saved.contains("enabled = true"), "{saved:?}");
    assert!(saved.contains("allow_system_input = true"), "{saved:?}");
    assert!(saved.contains("consent = \"always\""), "{saved:?}");
    let plugins = state.borrow().plugins_page.clone();
    assert!(plugins.borrow().cua_enabled_draft());
    assert!(plugins.borrow().cua_allow_system_input_draft());
    assert_eq!(plugins.borrow().cua_consent_draft(), "always");

    let commands = render_element(&mut root, size, &app);
    let reset = exact_text_origin(&commands, "Reset").expect("Reset");
    click(&mut root, &app, reset + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, &app);
    let _ = render_element(&mut root, size, &app);
    let reset_text = std::fs::read_to_string(dir.path().join("config.toml")).expect("config.toml");
    assert!(
        !reset_text.contains("allow_system_input"),
        "Reset unsets the cua policy: {reset_text:?}"
    );
    assert!(
        !reset_text.contains("consent = \"always\""),
        "Reset restores consent ask: {reset_text:?}"
    );
    assert!(!plugins.borrow().cua_enabled_draft());
}
