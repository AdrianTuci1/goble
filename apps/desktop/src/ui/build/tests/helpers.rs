use super::*;

pub(super) fn window() -> Vector2F {
    vec2f(1024.0, 768.0)
}

/// fullscreen (the maximized-side-panel mode), a real file in its content
/// area, and the side panel's own quick-ask composer resting/extended/
/// focused. The MAIN pane keeps its normal composer state; no flag here
/// touches `composer_focused` for the main pane.
pub(super) fn seed_fullscreen_panel(
    state: &Rc<RefCell<UiState>>,
    workspace: &Path,
    side_messages: Vec<ChatMessage>,
    focused: bool,
) {
    let mut s = state.borrow_mut();
    s.right_sidebar_open = true;
    s.side_panel_maximized = true;
    s.side_panel_anim = None;
    s.sidebar_visible = true;
    s.sidebar_width = crate::ui::SIDEBAR_WIDTH;
    s.side_composer_focused = focused;
    // The main composer is not part of this state; keep it on its normal
    // (unfocused) card so a regression cannot hide behind a focused flag.
    s.composer_focused = false;
    s.side_tabs = vec![SideTabKind::Files];
    s.active_side_tab = 0;
    s.side_file_tree_open = true;
    let active = s.active_pane_id;
    s.pane_sessions.entry(active).or_default();
    let controls = s.pane_controls_mut(active);
    controls.branch = "feature/desktop-redesign".to_string();
    controls.model = "Claude Sonnet 4.5".to_string();
    // The side question is the floating composer's conversation.
    let side = s
        .pane_sessions
        .entry(crate::state::SIDE_AGENT_PANE_ID)
        .or_default();
    side.path = workspace.to_string_lossy().to_string();
    s.pane_runtime
        .entry(crate::state::SIDE_AGENT_PANE_ID)
        .or_default()
        .messages = side_messages.into();
    let path = workspace.join("checkout.rs");
    s.open_file_side(path.to_string_lossy().to_string());
    // `open_file_side` adds/activates the Files tab and opens the panel;
    // re-assert the fullscreen state after it.
    s.side_panel_maximized = true;
    s.right_sidebar_open = true;
}

pub(super) fn checkout_workspace(dir: &tempfile::TempDir) -> std::path::PathBuf {
    let root = dir.path().join("goble");
    std::fs::create_dir_all(root.join("src")).expect("workspace");
    let mut source = String::from("//! Checkout totals: the exact-cent rounding fix.\n\n");
    for i in 0..28 {
        source.push_str(&format!(
            "pub fn line_total_{i:02}(cents: u64, quantity: u32) -> u64 {{\n    cents * u64::from(quantity) + {i}\n}}\n\n"
        ));
    }
    std::fs::write(root.join("checkout.rs"), source).expect("checkout.rs");
    root
}

pub(super) fn side_turn() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "How does checkout round the receipt total?",
            )],
        ),
        ChatMessage::new(
            ChatRole::Assistant,
            vec![ChatFragment::text(
                "It sums exact cents per line, then renders the receipt.",
            )],
        ),
    ]
}

/// Put one real tool call in flight on the side conversation, with an
/// observed turn start, so the floating composer's live strip has the
/// compact action it draws while a tool runs.
pub(super) fn seed_running_side_tool(state: &Rc<RefCell<UiState>>) {
    let mut s = state.borrow_mut();
    let runtime = s
        .pane_runtime
        .entry(crate::state::SIDE_AGENT_PANE_ID)
        .or_default();
    runtime.busy = true;
    runtime.turn_started_at = Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
    runtime.in_flight_tools.insert(
        "side-call-preview".to_string(),
        goble_ui::ToolCall {
            id: "side-call-preview".to_string(),
            name: "run_command".to_string(),
            arguments: r#"{"command":"cargo test --quiet"}"#.to_string(),
            status: ToolCallStatus::Running,
            result: None,
            diff: None,
            auto_approved_sensitive: false,
        },
    );
}

pub(super) fn mini_capsule(commands: &[RenderCommand], app: &AppContext) -> Option<RectF> {
    use goble_ui::elements::chat_composer::MINI_COMPOSER_CARD_RADIUS;
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            color,
            corner_radius,
        } if *color == app.theme.color(ColorToken::Surface)
            && (*corner_radius - MINI_COMPOSER_CARD_RADIUS).abs() < 0.01 =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

pub(super) fn normal_composer(commands: &[RenderCommand], app: &AppContext) -> Option<RectF> {
    use goble_ui::elements::COMPOSER_CARD_RADIUS;
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            color,
            corner_radius,
        } if *color == app.theme.color(ColorToken::Surface)
            && (*corner_radius - COMPOSER_CARD_RADIUS).abs() < 0.01 =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

/// Every normal-composer card the frame paints. The fullscreen panel must
/// show exactly one: its floating input, never a second composer.
pub(super) fn normal_composer_count(commands: &[RenderCommand], app: &AppContext) -> usize {
    use goble_ui::elements::COMPOSER_CARD_RADIUS;
    commands
        .iter()
        .filter(|command| match command {
            RenderCommand::FillRect {
                color,
                corner_radius,
                ..
            } => {
                *color == app.theme.color(ColorToken::Surface)
                    && (*corner_radius - COMPOSER_CARD_RADIUS).abs() < 0.01
            }
            _ => false,
        })
        .count()
}

pub(super) fn composer_fill_index(
    commands: &[RenderCommand],
    app: &AppContext,
    radius: f32,
) -> Option<usize> {
    commands.iter().position(|command| match command {
        RenderCommand::FillRect {
            color,
            corner_radius,
            ..
        } => {
            (*corner_radius - radius).abs() < 0.01 && *color == app.theme.color(ColorToken::Surface)
        }
        _ => false,
    })
}

pub(super) fn text_origin(commands: &[RenderCommand], needle: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. } if text.contains(needle) => Some(*origin),
        _ => None,
    })
}

/// The whole app over a real store, with the first-run overlays out of the
/// way — the tree [`build_ui`] is asked for every frame.
pub(super) fn app_root() -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
    app_root_for(&AppContext::default())
}

/// The same tree mounted over `app`'s theme, so a light-theme frame can be
/// rendered (the root rebuilds with the `AppContext` each frame).
pub(super) fn app_root_for(
    app: &AppContext,
) -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
    let (root, state, dir, _desktop) = app_root_for_with_desktop(app);
    (root, state, dir)
}

/// The same tree plus the backend it is mounted over, so a test can seed a
/// real conversation the actions under test read and write.
pub(super) fn app_root_for_with_desktop(
    app: &AppContext,
) -> (
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    tempfile::TempDir,
    Arc<DesktopState>,
) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    // A writable settings file, so a click that goes through B1/B2 really
    // persists (the interaction tests read the refreshed view).
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "").expect("seed config.toml");
    desktop.set_config_path(config);
    let view = RootView::new(app, &desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
    }
    (Box::new(view), state, dir, desktop)
}

pub(super) fn app_root_with_desktop() -> (
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    tempfile::TempDir,
    Arc<DesktopState>,
) {
    app_root_for_with_desktop(&AppContext::default())
}

/// Every rule a frame draws in the window's own outline colour (the
/// theme's neutral `Border`), in draw order.
pub(super) fn rules(commands: &[RenderCommand], app: &AppContext) -> Vec<(RectF, f32, f32)> {
    let outline = app.theme.color(ColorToken::Border);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::StrokeRect {
                rect,
                color,
                width,
                corner_radius,
            } if *color == outline => Some((*rect, *width, *corner_radius)),
            _ => None,
        })
        .collect()
}

/// The one rounded workspace sheet: the content-material fill carrying the
/// owner's 12 pt radius. It is flush at the sidebar and the topbar and
/// keeps the equal 6 pt shell margin only on the right and bottom.
pub(super) fn workspace_sheet(
    commands: &[RenderCommand],
    app: &AppContext,
    size: Vector2F,
) -> RectF {
    // The shipped shell paints the sheet in the secondary tone when the theme
    // defines one, falling back to `Surface`; it is no longer `ContentBg`.
    let content = app
        .theme
        .secondary
        .unwrap_or_else(|| app.theme.color(ColorToken::Surface));
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == content
                && (*corner_radius - shell::WORKSPACE_RADIUS).abs() < 0.01
                && rect.height() > size.y / 2.0
                && rect.width() > size.x / 2.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the rounded workspace sheet")
}

/// The rule that spans the window, when the frame drew one.
pub(super) fn window_rule(
    commands: &[RenderCommand],
    app: &AppContext,
) -> Option<(RectF, f32, f32)> {
    let window = window();
    let spanning: Vec<_> = rules(commands, app)
        .into_iter()
        .filter(|(rect, _, _)| rect.width() == window.x && rect.height() == window.y)
        .collect();
    assert!(
        spanning.len() <= 1,
        "the window wears one rule, not a stack of them: {spanning:?}"
    );
    spanning.first().copied()
}

/// The real app frame rasterized to RGBA pixels at one device pixel per
/// point, for the corner probes no command list can prove.
pub(super) fn raster_frame(app: &AppContext, two_panes: bool) -> (image::RgbaImage, Vec<RectF>) {
    let (mut root, state, _dir) = app_root_for(app);
    if two_panes {
        install_vertical_split(&state, 0.5);
    }
    let assets = raster::PreviewAssets::load(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/goble-ui/assets")
            .canonicalize()
            .expect("the bundled icon and font assets"),
    )
    .expect("the preview assets load");
    let dir = tempfile::tempdir().expect("temp frame dir");
    let out = dir.path().join("pane-corners.png");
    raster::render_element_to_png(
        &assets,
        app,
        &mut root,
        window().x,
        window().y,
        1.0,
        None,
        &out,
    )
    .expect("the frame rasterizes");
    let pixels = image::open(&out)
        .expect("the rendered frame reads back")
        .to_rgba8();
    let frames = pane_frames(&state);
    (pixels, frames)
}

/// The RGB at the pixel the point falls in.
pub(super) fn pixel_at(pixels: &image::RgbaImage, x: f32, y: f32) -> [u8; 3] {
    let px = pixels
        .get_pixel(x.floor().max(0.0) as u32, y.floor().max(0.0) as u32)
        .0;
    [px[0], px[1], px[2]]
}

/// Whether the drawn pixel matches the theme colour, within the renderer's
/// anti-aliasing and linear-light blend tolerance.
pub(super) fn near_color(pixel: [u8; 3], color: goble_ui::ColorU) -> bool {
    pixel[0].abs_diff(color.r) <= 6
        && pixel[1].abs_diff(color.g) <= 6
        && pixel[2].abs_diff(color.b) <= 6
}

/// The accent pixels of `card`'s top-left corner square that lie outside the
/// card's rounded path (the corner's arc centre is the square's far corner).
pub(super) fn accent_pixels_outside_corner(
    pixels: &image::RgbaImage,
    card: RectF,
    radius: f32,
    accent: goble_ui::ColorU,
) -> usize {
    let mut outside = 0;
    let reach = radius.ceil() as u32 + 4;
    for dy in 0..reach {
        for dx in 0..reach {
            let x = card.min_x().floor() as u32 + dx;
            let y = card.min_y().floor() as u32 + dy;
            let px = pixels.get_pixel(x, y).0;
            if !near_color([px[0], px[1], px[2]], accent) {
                continue;
            }
            // Pixel centre, measured from the rounded corner's arc centre.
            let cx = card.min_x() + radius;
            let cy = card.min_y() + radius;
            let distance = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            if distance > radius {
                outside += 1;
            }
        }
    }
    outside
}

/// The 1 pt `Border` rules rounded at the pane card's own radius: one per
/// pane card. No extra rule may frame a tab slot.
pub(super) fn rounded_border_strokes(commands: &[RenderCommand], app: &AppContext) -> usize {
    let border = app.theme.color(ColorToken::Border);
    commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::StrokeRect {
                    color,
                    width,
                    corner_radius,
                    ..
                } if *color == border
                    && (*width - 1.0).abs() < 0.01
                    && (*corner_radius - crate::ui::panes::WINDOW_CORNER_RADIUS).abs() < 0.01
            )
        })
        .count()
}

/// The focused panes' accent corner markers (the upper-left triangle icon),
/// by their drawn origin.
pub(super) fn corner_markers(commands: &[RenderCommand], app: &AppContext) -> Vec<Vector2F> {
    let accent = app.theme.color(ColorToken::Accent);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                origin,
                name,
                color,
                ..
            } if name == "upper-left-triangle" && *color == accent => Some(*origin),
            _ => None,
        })
        .collect()
}

/// Whether the frame draws an accent rule on the window's own rect.
pub(super) fn has_accent_window_rule(commands: &[RenderCommand], app: &AppContext) -> bool {
    let accent = app.theme.color(ColorToken::Accent);
    commands.iter().any(|command| match command {
        RenderCommand::StrokeRect { rect, color, .. } => {
            *color == accent && rect.width() == window().x && rect.height() == window().y
        }
        _ => false,
    })
}

/// The colour of the last fill covering `point`, i.e. what the frame leaves
/// visible there.
pub(super) fn topmost_fill(
    commands: &[RenderCommand],
    point: Vector2F,
) -> Option<goble_ui::ColorU> {
    commands.iter().rev().find_map(|command| match command {
        RenderCommand::FillRect { rect, color, .. }
            if point.x >= rect.min_x()
                && point.x <= rect.max_x()
                && point.y >= rect.min_y()
                && point.y <= rect.max_y() =>
        {
            Some(*color)
        }
        _ => None,
    })
}

/// Every pane card in a rendered frame, in window order: the rectangles the
/// panes recorded while painting (`UiSnapshot::pane_bounds`). The card fill
/// itself is no longer a reliable marker — an agent pane's card is the same
/// `Bg` as the window behind it — so the frame geometry is read from the
/// bounds the panes actually painted at, which is also what a drop resolves
/// against.
pub(super) fn pane_frames(state: &Rc<RefCell<UiState>>) -> Vec<RectF> {
    let s = state.borrow();
    let mut frames: Vec<RectF> = s.pane_bounds.borrow().values().copied().collect();
    frames.sort_by(|a, b| a.min_x().total_cmp(&b.min_x()));
    frames
}

/// The pane's own header band: the approved full-bleed, square `Surface`
/// fill over the pane's top edge. It bleeds `PANE_INSET` past the pane card
/// on the top, left and right, and its bottom meets the pane frame's top
/// plus `TOPBAR_HEIGHT` (so the band is one bar tall against the card, not
/// inset). A header inside the content lane would be lane-wide instead.
pub(super) fn header_band(
    commands: &[RenderCommand],
    app: &AppContext,
    frame: RectF,
) -> Option<RectF> {
    let surface = app.theme.color(ColorToken::ContentBg);
    let inset = crate::ui::panes::PANE_INSET;
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect {
            rect,
            color,
            corner_radius,
        } if *color == surface
            && corner_radius.abs() < 0.01
            && (rect.min_y() - (frame.min_y() - inset)).abs() < 0.5
            && (rect.height() - (shell::TOPBAR_HEIGHT + inset)).abs() < 0.5
            && (rect.min_x() - (frame.min_x() - inset)).abs() < 0.5
            && (rect.width() - (frame.width() + 2.0 * inset)).abs() < 0.5 =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

/// The pane's content column: the widest `Bg` fill inside the pane frame,
/// excluding the card itself. With the lane active it is the centred column;
/// on a narrow pane it is the pane's full width. An agent pane's card is the
/// same `Bg` as its content column (that is the point of the uniform agent
/// surface), so the card's own fill — the frame rect itself — is skipped and
/// the column is the tall fill under the pane's chrome.
pub(super) fn content_column(commands: &[RenderCommand], app: &AppContext, frame: RectF) -> RectF {
    let bg = app.theme.color(ColorToken::ContentBg);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == bg
                    && rect.min_x() >= frame.min_x() - 0.5
                    && rect.max_x() <= frame.max_x() + 0.5
                    && rect.min_y() >= frame.min_y() - 0.5
                    && rect.max_y() <= frame.max_y() + 0.5
                    && rect.width() > 100.0
                    && !((rect.width() - frame.width()).abs() < 0.5
                        && (rect.height() - frame.height()).abs() < 0.5) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .expect("the pane's content column is painted")
}

/// Every pane in `frames` centres its own content column in its own frame
/// and its header spans the whole frame: the core per-pane-lane invariant.
pub(super) fn assert_pane_geometry(
    commands: &[RenderCommand],
    app: &AppContext,
    frames: &[RectF],
    pref: Option<f32>,
) {
    assert!(!frames.is_empty(), "the frame draws its panes");
    for frame in frames {
        let column = content_column(commands, app, *frame);
        let (gutter, width) = lane_column(frame.width(), pref);
        assert!(
            (column.width() - width).abs() < 0.5,
            "the pane's content column is the lane's column: {} against {width} (frame {:?})",
            column.width(),
            frame
        );
        assert!(
            (column.min_x() - (frame.min_x() + gutter)).abs() < 0.5,
            "the content column is centred in its own pane: {} against {} (frame {:?})",
            column.min_x(),
            frame.min_x() + gutter,
            frame
        );
        let inset = crate::ui::panes::PANE_INSET;
        let header = header_band(commands, app, *frame).unwrap_or_else(|| {
            panic!(
                "the pane's header is the full-bleed square band over its top edge: no \
                 {TOPBAR}+{inset}-tall Surface fill bleeding {inset} past {:?}",
                frame,
                TOPBAR = shell::TOPBAR_HEIGHT
            )
        });
        assert!(
            (header.min_x() - (frame.min_x() - inset)).abs() < 0.5,
            "the header band bleeds PANE_INSET past the pane's left edge: {:?} against {:?}",
            header,
            frame
        );
        assert!(
            (header.width() - (frame.width() + 2.0 * inset)).abs() < 0.5,
            "the header band spans the pane slot (pane width + 2×PANE_INSET), not the content \
             lane: {:?} against {:?}",
            header,
            frame
        );
        assert!(
            (header.max_y() - (frame.min_y() + shell::TOPBAR_HEIGHT)).abs() < 0.5,
            "the band's bottom is the pane card's top + TOPBAR_HEIGHT: {:?} against {:?}",
            header,
            frame
        );
        if width < frame.width() - 0.5 {
            assert!(
                column.width() < frame.width() - 0.5,
                "an active lane is narrower than its pane: {} against {:?}",
                column.width(),
                frame
            );
        }
    }
}

pub(super) fn chat_pane_session() -> PaneSession {
    PaneSession {
        conversation_id: String::new(),
        draft: String::new(),
        path: String::new(),
        daemon_session_id: String::new(),
    }
}

pub(super) fn chat_leaf(id: u64) -> Box<Pane> {
    Box::new(Pane::Leaf {
        id,
        kind: PaneKind::Chat,
    })
}

/// Install a two-pane horizontal split (panes 7 and 8, active on 7) with a
/// per-pane session each, so both draw a chat surface.
pub(super) fn install_two_panes(state: &Rc<RefCell<UiState>>, ratio: f32) {
    let mut s = state.borrow_mut();
    s.spaces = vec![Space::unnamed(Pane::Split {
        id: 9,
        dir: SplitDir::Horizontal,
        ratio,
        first: chat_leaf(7),
        second: chat_leaf(8),
    })];
    s.active_space = 0;
    s.active_pane_id = 7;
    for id in [7u64, 8] {
        s.pane_sessions.insert(id, chat_pane_session());
    }
}

/// Install a three-pane split with equal slots (outer 2/3, inner 1/2):
/// panes 7, 8, 11, active on 7.
pub(super) fn install_three_panes(state: &Rc<RefCell<UiState>>) {
    let mut s = state.borrow_mut();
    s.spaces = vec![Space::unnamed(Pane::Split {
        id: 9,
        dir: SplitDir::Horizontal,
        ratio: 2.0 / 3.0,
        first: Box::new(Pane::Split {
            id: 10,
            dir: SplitDir::Horizontal,
            ratio: 0.5,
            first: chat_leaf(7),
            second: chat_leaf(8),
        }),
        second: chat_leaf(11),
    })];
    s.active_space = 0;
    s.active_pane_id = 7;
    for id in [7u64, 8, 11] {
        s.pane_sessions.insert(id, chat_pane_session());
    }
}

/// The app's own actions over a fresh state, without building a whole
/// view: enough to drive the lane's drag callbacks the way the element
/// does.
pub(super) fn lane_actions(state: &Rc<RefCell<UiState>>) -> crate::ui::UiActions {
    crate::actions::make_actions(
        Rc::clone(state),
        None,
        Rc::new(RefCell::new(crate::media::MediaState::mock())),
        goble_ui::platform::WindowControl::default(),
        Rc::new(RefCell::new(1.0)),
    )
}

/// Every thin one-axis rule a frame paints below the bar: a fill no thicker
/// than 1.5 px and at least 40 px long. These are the divider rules a
/// resizable boundary must not draw.
pub(super) fn thin_rules(commands: &[RenderCommand]) -> Vec<RectF> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, .. }
                if rect.min_y() >= shell::TOPBAR_HEIGHT
                    && ((rect.width() <= 1.5 && rect.height() >= 40.0)
                        || (rect.height() <= 1.5 && rect.width() >= 40.0)) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect()
}

/// Paint the already-built frame once more with the pointer at `pointer`, so
/// the cursor the tree asks the platform for is observable.
pub(super) fn paint_with_pointer(root: &mut Box<dyn Element>, app: &AppContext, pointer: Vector2F) {
    let mut ctx = goble_ui::elements::PaintContext::new(Renderer::new());
    ctx.cursor_inside = true;
    ctx.cursor_position = pointer;
    root.paint(vec2f(0.0, 0.0), &mut ctx, app);
}

pub(super) fn sheet_top() -> f32 {
    shell::TOPBAR_HEIGHT + shell::TOPBAR_BOTTOM_BAND
}

/// The sidebar's `Surface` fill — it starts at the window's left edge and
/// runs the body's height — when the sidebar is drawn in this frame. The
/// panel surface (the body's own fill) also starts at x=0 when the sidebar
/// is collapsed, so the sidebar is the `Surface` fill that stops at the
/// sidebar's width instead of reaching the window's right edge.
pub(super) fn sidebar_surface(
    commands: &[RenderCommand],
    app: &AppContext,
    size: Vector2F,
) -> Option<RectF> {
    let surface = app.theme.color(ColorToken::Surface);
    commands.iter().find_map(|command| match command {
        RenderCommand::FillRect { rect, color, .. }
            if *color == surface
                && rect.min_x() == 0.0
                && rect.height() > size.y / 2.0
                && rect.max_x() < size.x - 1.0 =>
        {
            Some(*rect)
        }
        _ => None,
    })
}

/// The left edge of the first pane card: the panel surface's inset plus the
/// card's own gutter from the body's left edge.
pub(super) fn first_card_left() -> f32 {
    // With the sidebar collapsed the workspace sheet keeps the shell's
    // right/bottom margin on the leading edge too, so the pane card starts
    // at `WORKSPACE_MARGIN` rather than at the window's first pixel.
    shell::WORKSPACE_MARGIN
}

/// Give the active pane one real user turn so the chrome treats it as an
/// open conversation (the welcome surface hides More/Overview otherwise).
pub(super) fn seed_active_conversation(state: &Rc<RefCell<UiState>>) {
    let mut s = state.borrow_mut();
    let active = s.active_pane_id;
    let runtime = s.pane_runtime.entry(active).or_default();
    if runtime.messages.is_empty() {
        runtime.messages.push(ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("hello")],
        ));
    }
}

/// The dashboard's roster search field names it; the dashboard is the
/// secondary surface this lane hides at the narrow breakpoint.
pub(super) fn dashboard_drawn(commands: &[RenderCommand]) -> bool {
    commands.iter().any(|command| {
        matches!(
            command,
            RenderCommand::DrawText { text, .. }
                if text.contains("Search agents by name")
        )
    })
}

pub(super) fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    let mut ctx = EventContext;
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
        root.dispatch_event(&event, &mut ctx, app);
    }
}

/// Render one frame with the pointer at `at`, so hover-only paint (a tab
/// chip's close X, the See all ink swap) is in the command list.
pub(super) fn render_at(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    size: Vector2F,
    at: Vector2F,
) -> Vec<RenderCommand> {
    let constraint = goble_ui::elements::SizeConstraint::loose(size);
    let mut layout_ctx = goble_ui::elements::LayoutContext::default();
    let _ = root.layout(constraint, &mut layout_ctx, app);
    let renderer = Renderer::new();
    let mut paint_ctx = goble_ui::elements::PaintContext::new(renderer);
    paint_ctx.cursor_position = at;
    paint_ctx.cursor_inside = true;
    root.paint(vec2f(0.0, 0.0), &mut paint_ctx, app);
    paint_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

/// The x a chip's label needs at its 12.5 pt medium font, so a test can
/// find the text origin it wants to click around.
pub(super) fn chip_label_width(label: &str) -> f32 {
    goble_ui::platform::text_atlas::advance_width(
        label,
        12.5,
        goble_ui::platform::text_atlas::FontWeight::Medium,
        goble_ui::theme::FontFamily::System,
        false,
    )
}

/// The painted chip around `label_origin`, read from the hover frame's pill
/// fill. The close x overlays the trailing label, so the label's centre is
/// not the chip's centre; tests that mean "click the chip" must use this
/// rect, not the text origin.
pub(super) fn side_chip_bounds(commands: &[RenderCommand], label_origin: Vector2F) -> RectF {
    let probe = label_origin + vec2f(2.0, 2.0);
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                corner_radius,
                ..
            } if rect.height() < crate::ui::chrome::CHROME_HEIGHT
                && (*corner_radius - rect.height() / 2.0).abs() < 0.01
                && contains(*rect, probe) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the chip pill around the label at {label_origin:?}"))
}

pub(super) fn rect_centre(rect: RectF) -> Vector2F {
    vec2f(
        rect.min_x() + rect.width() / 2.0,
        rect.min_y() + rect.height() / 2.0,
    )
}

pub(super) fn topbar_text_origin(commands: &[RenderCommand], label: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. }
            if text == label && origin.y < crate::ui::chrome::TOP_CHROME_HEIGHT =>
        {
            Some(*origin)
        }
        _ => None,
    })
}

/// Seed the live Overview data: six questions in the side-panel Agent
/// conversation and fifty running tool calls on the active pane. Returns
/// the pane's real task descriptions (the same the Overview draws).
pub(super) fn seed_overview_live(state: &Rc<RefCell<UiState>>) -> Vec<String> {
    let mut s = state.borrow_mut();
    s.right_sidebar_open = true;
    s.side_tabs = vec![SideTabKind::Overview];
    s.active_side_tab = 0;
    s.global_search_focused = true;
    s.ensure_pane_controls();
    {
        let runtime = s
            .pane_runtime
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default();
        runtime.messages.clear();
        for index in 1..=6 {
            runtime.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::User,
                vec![goble_ui::ChatFragment::text(format!(
                    "Side question {index:02}"
                ))],
            ));
            runtime.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::Assistant,
                vec![goble_ui::ChatFragment::text("Side answer")],
            ));
        }
    }
    let active = s.active_pane_id;
    {
        let runtime = s.pane_runtime.entry(active).or_default();
        for index in 0..50 {
            let id = format!("overview-task-{index:02}");
            runtime.in_flight_tools.insert(
                id.clone(),
                goble_ui::ToolCall {
                    id,
                    name: "Shell".to_string(),
                    arguments: format!(
                        "{{\"command\":\"background task {index:02}\",\"run_in_background\":true}}"
                    ),
                    status: ToolCallStatus::Running,
                    result: None,
                    diff: None,
                    auto_approved_sensitive: false,
                },
            );
        }
    }
    s.pane_live_work(active)
        .into_iter()
        .map(|item| item.description)
        .collect()
}

pub(super) fn drawn_texts(commands: &[RenderCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// Seed a conversation over a real workspace of Markdown files. The files
/// exist on disk before the state refreshes, which is the only way an
/// artifact can enter the list.
pub(super) fn seed_artifact_conversation(
    state: &Rc<RefCell<UiState>>,
    desktop: &DesktopState,
    dir: &Path,
    files: &[(&str, &str)],
) -> (String, std::path::PathBuf) {
    let workspace = dir.join("workspace");
    std::fs::create_dir_all(workspace.join(".goble")).expect("workspace dir");
    for (index, (name, body)) in files.iter().enumerate() {
        let path = workspace.join(".goble").join(name);
        std::fs::write(&path, body).expect("seed markdown");
        // Distinct mtimes make "newest first" deterministic even though the
        // stored artifact timestamp has second precision. They sit just after
        // the fixture's conversation start, so the workspace discovery bound
        // keeps them: these files are this conversation's documents.
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) {
            let _ = file.set_modified(
                std::time::SystemTime::now()
                    + std::time::Duration::from_secs((index + 1) as u64),
            );
        }
    }
    let chat_id = desktop
        .create_chat("Artifacts", None, None)
        .expect("create chat");
    desktop
        .set_chat_working_dir(&chat_id, workspace.to_str().expect("workspace path"))
        .expect("set workspace");
    let now = chrono::Utc::now().to_rfc3339();
    let store = desktop.store_clone();
    store
        .insert_chat_message(
            "artifact-user",
            &chat_id,
            "user",
            "write the docs",
            None,
            &now,
        )
        .expect("seed user row");
    {
        let mut s = state.borrow_mut();
        s.selected_id = Some(chat_id.clone());
        let active = s.active_pane_id;
        let session = s.pane_sessions.entry(active).or_default();
        session.conversation_id = chat_id.clone();
        session.path = workspace.to_string_lossy().into_owned();
        s.refresh_messages(desktop);
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.overview_expanded_sections.clear();
    }
    (chat_id, workspace)
}

pub(super) fn install_vertical_split(state: &Rc<RefCell<UiState>>, ratio: f32) {
    state.borrow_mut().spaces = vec![Space::new(
        "Sheet split",
        Pane::Split {
            id: 9,
            dir: SplitDir::Vertical,
            ratio,
            first: chat_leaf(7),
            second: chat_leaf(8),
        },
    )];
    let mut s = state.borrow_mut();
    s.active_space = 0;
    s.active_pane_id = 7;
    for id in [7u64, 8] {
        s.pane_sessions.insert(id, chat_pane_session());
    }
}

/// 1323–1326: a real File tab over a working directory whose last segment
/// is `tmp`, with enough rows that the tree scrolls. The sidebar is hidden
/// so the tree column is the only place a file name can be drawn.
pub(super) fn files_tree_fixture(
    app: &AppContext,
) -> (
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    tempfile::TempDir,
    std::path::PathBuf,
) {
    let (root, state, store_dir) = app_root_for(app);
    let workspace = tempfile::tempdir().expect("temp workspace");
    let work = workspace.path().join("tmp");
    std::fs::create_dir_all(work.join("src")).expect("seed src");
    std::fs::create_dir_all(work.join("nested").join("deep")).expect("seed nested");
    std::fs::write(work.join("src").join("main.rs"), "fn main() {}\n").expect("seed main.rs");
    std::fs::write(work.join("nested").join("deep").join("note.md"), "# note\n")
        .expect("seed note.md");
    for index in 0..60 {
        std::fs::create_dir(work.join(format!("folder_{index:02}"))).expect("seed folder");
    }
    let file = work.join("src").join("main.rs");
    {
        let mut s = state.borrow_mut();
        s.sidebar_visible = false;
        s.right_sidebar_open = true;
        s.side_split_ratio = 0.45;
        s.set_active_pane_path(work.to_string_lossy().to_string());
        s.open_file_tab(file.to_string_lossy().to_string());
        s.side_file_tree_open = true;
        *s.side_file_tree_width.borrow_mut() = 240.0;
        s.active_side_tab = s
            .side_tabs
            .iter()
            .position(|tab| *tab == SideTabKind::FileTab)
            .unwrap_or(0);
        s.ensure_pane_controls();
    }
    (root, state, workspace, work)
}

/// The origin of a 14pt tree-row label, the size every Files row uses.
pub(super) fn tree_label(commands: &[RenderCommand], label: &str) -> Vector2F {
    commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                ..
            } if text == label && *font_size == 14.0 => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the tree draws the {label:?} row"))
}

/// GQ: open the Customizations page and return the steady frame.
pub(super) fn open_customizations_page_with_desktop(
    app: &AppContext,
    size: Vector2F,
) -> (
    Box<dyn Element>,
    Rc<RefCell<crate::state::UiState>>,
    tempfile::TempDir,
    Arc<DesktopState>,
) {
    let (mut root, state, dir, desktop) = app_root_for_with_desktop(app);
    let _ = render_element(&mut root, size, app);
    let commands = render_element(&mut root, size, app);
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
    click(&mut root, app, label + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, app);
    let _ = render_element(&mut root, size, app);
    (root, state, dir, desktop)
}

pub(super) fn open_customizations_page(
    app: &AppContext,
    size: Vector2F,
) -> (
    Box<dyn Element>,
    Rc<RefCell<crate::state::UiState>>,
    tempfile::TempDir,
) {
    let (mut root, state, dir) = app_root();
    let _ = render_element(&mut root, size, app);
    let commands = render_element(&mut root, size, app);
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
    click(&mut root, app, label + vec2f(8.0, 6.0));
    let _ = render_element(&mut root, size, app);
    let _ = render_element(&mut root, size, app);
    (root, state, dir)
}

pub(super) fn store_row(id: &str, role: &str, content: &str) -> goble_desktop_service::ChatMessage {
    goble_desktop_service::ChatMessage {
        id: id.to_string(),
        role: role.to_string(),
        content: content.to_string(),
        tool_calls: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

pub(super) fn side_topbar_icon(commands: &[RenderCommand], name: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawIcon {
            name: drawn,
            origin,
            size,
            ..
        } if *drawn == name && origin.x > 500.0 && origin.y > crate::ui::chrome::TOP_CHROME_HEIGHT => {
            Some(*origin + vec2f(*size / 2.0, *size / 2.0))
        }
        _ => None,
    })
}

pub(super) fn seed_side_question(
    state: &Rc<RefCell<UiState>>,
    desktop: &Arc<DesktopState>,
    messages: &[(&str, &str)],
) -> String {
    // A side question is a real conversation tied to the main one it was
    // asked from, and hidden from the sidebar/spotlight listing.
    let origin = {
        let s = state.borrow();
        s.pane_chat_id(s.active_pane_id)
            .filter(|id| !id.is_empty())
            .unwrap_or_else(|| "preview-main".to_string())
    };
    let source = desktop
        .create_side_question_chat(&origin, "Side question")
        .expect("create side conversation");
    {
        let mut s = state.borrow_mut();
        s.side_panel_by_chat.entry(origin).or_default().side_chat_id = Some(source.clone());
    }
    for (role, body) in messages {
        desktop
            .add_chat_message(&source, role, body)
            .expect("seed side message");
    }
    let mut s = state.borrow_mut();
    s.right_sidebar_open = true;
    s.show_workspace_choice = false;
    s.show_llm_key_banner = false;
    s.side_tabs = vec![SideTabKind::Agent];
    s.active_side_tab = 0;
    s.pane_sessions
        .entry(crate::state::SIDE_AGENT_PANE_ID)
        .or_default()
        .conversation_id = source.clone();
    s.pane_runtime
        .entry(crate::state::SIDE_AGENT_PANE_ID)
        .or_default()
        .messages = messages
        .iter()
        .map(|(role, body)| {
            ChatMessage::new(
                if *role == "user" {
                    ChatRole::User
                } else {
                    ChatRole::Assistant
                },
                vec![ChatFragment::text(*body)],
            )
        })
        .collect::<Vec<_>>()
        .into();
    source
}

/// The side panel's content left edge: the full-height `ContentBg` fill on
/// the right half of the window.
pub(super) fn side_panel_content_left(
    commands: &[RenderCommand],
    app: &AppContext,
    size: Vector2F,
) -> f32 {
    let content = app.theme.color(ColorToken::ContentBg);
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == content
                    && rect.min_x() > size.x * 0.45
                    && rect.height() > size.y * 0.5 =>
            {
                Some(rect.min_x())
            }
            _ => None,
        })
        .min_by(|a, b| a.total_cmp(b))
        .expect("the side panel paints its content surface")
}

/// The fade rects the topbar's chip strip painted this frame. Other
/// surfaces (chat tables, the conversation list) also fade edges, so the
/// filter keeps only commands inside the 44 pt chrome band.
pub(super) fn topbar_fades(commands: &[RenderCommand]) -> Vec<RectF> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRectFadeLeft { rect, .. }
                if rect.min_y() < chrome::TOP_CHROME_HEIGHT && rect.max_y() > 0.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect()
}

/// Dispatch one secondary press at `at`, the gesture that opens a context
/// menu. A right press is a press only: the menu opens on it.
pub(super) fn right_click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    let mut ctx = EventContext::default();
    root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position: at,
            button: BUTTON_SECONDARY,
        },
        &mut ctx,
        app,
    );
}

/// HK/HL: seed one real row in every conditional Overview section, with names
/// long enough to exercise the one-line ellipsis, and a couple of short rows.
pub(super) fn seed_overview_sections(state: &Rc<RefCell<UiState>>) {
    let mut s = state.borrow_mut();
    s.right_sidebar_open = true;
    s.side_tabs = vec![SideTabKind::Overview];
    s.active_side_tab = 0;
    s.ensure_pane_controls();
    s.workflows = vec![
        crate::ui::WorkflowEntry {
            id: "wf-overview-1".to_string(),
            name: "Nightly reliability digest".to_string(),
            description: "Reviews incidents and posts the deployment gate.".to_string(),
            steps: Vec::new(),
            trigger: "manual".to_string(),
            enabled: true,
            created_at: "today".to_string(),
        },
        crate::ui::WorkflowEntry {
            id: "wf-overview-2".to_string(),
            name: "Release readiness sweep".to_string(),
            description: "Checks the release checklist.".to_string(),
            steps: Vec::new(),
            trigger: "manual".to_string(),
            enabled: true,
            created_at: "today".to_string(),
        },
    ];
    let active = s.active_pane_id;
    {
        let runtime = s.pane_runtime.entry(active).or_default();
        runtime.sub_agents.insert(
            "overview-child-1".to_string(),
            crate::state::SubAgentRecord {
                parent_call_id: "call-overview".to_string(),
                row: goble_ui::SubAgentRow {
                    child_id: "overview-child-1".to_string(),
                    subagent_type: "reviewer".to_string(),
                    description: "Audit the desktop overview card geometry and separators"
                        .to_string(),
                    status: goble_ui::SubAgentRowStatus::Running,
                    activity: "reading chrome.rs".to_string(),
                    elapsed: std::time::Duration::from_secs(4),
                    turns: 1,
                    tool_calls: 2,
                    tokens: 300,
                    outcome: None,
                    background: true,
                },
            },
        );
        for (index, command) in [
            "Render the overview with every live section, long artifact names and one-line ellipsis",
            "Check the side panel artefacts, side questions and background tasks at the same time",
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("overview-section-task-{index}");
            runtime.in_flight_tools.insert(
                id.clone(),
                goble_ui::ToolCall {
                    id,
                    name: "Shell".to_string(),
                    arguments: format!(
                        "{{\"command\":\"{command}\",\"run_in_background\":true}}"
                    ),
                    status: ToolCallStatus::Running,
                    result: None,
                    diff: None,
                    auto_approved_sensitive: false,
                },
            );
        }
    }
    {
        let side = s
            .pane_runtime
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default();
        side.messages.clear();
        for question in [
            "How do I reconcile the desktop workspace state after a failed remote deployment while keeping the local draft intact?",
            "Which side questions and background tasks belong in the Overview when the panel is narrow?",
            "Can the artifact list show a very long document name without wrapping its row?",
        ] {
            side.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::User,
                vec![goble_ui::ChatFragment::text(question)],
            ));
            side.messages.push(goble_ui::ChatMessage::new(
                goble_ui::ChatRole::Assistant,
                vec![goble_ui::ChatFragment::text("Here is the answer.")],
            ));
        }
    }
    s.selected_id = Some("overview-artifacts".to_string());
    s.pane_sessions.entry(active).or_default().conversation_id = "overview-artifacts".to_string();
    s.conversation_artifacts.insert(
        "overview-artifacts".to_string(),
        vec![
            crate::state::Artifact {
                path: "/tmp/overview/long-artifact-one.md".to_string(),
                display_path: ".goble/long-artifact-one.md".to_string(),
                workspace: String::new(),
                conversation_id: "overview-artifacts".to_string(),
                title: "Q4 reliability review: incident timelines, mitigation notes and the deployment gate checklist for the desktop redesign".to_string(),
                preview: "The long document name must stay on one line.".to_string(),
                created_at: "2026-12-01T10:00:00Z".to_string(),
                updated_at: "2026-12-01T10:30:00Z".to_string(),
                source: crate::state::ArtifactSource::Workspace,
                message_id: None,
            },
            crate::state::Artifact {
                path: "/tmp/overview/long-artifact-two.md".to_string(),
                display_path: ".goble/long-artifact-two.md".to_string(),
                workspace: String::new(),
                conversation_id: "overview-artifacts".to_string(),
                title: "Cross-region failover rehearsal — validation matrix for primary and secondary promotion, rollback boundaries and operator notes".to_string(),
                preview: "A second long document name.".to_string(),
                created_at: "2026-12-01T10:00:00Z".to_string(),
                updated_at: "2026-12-01T10:30:00Z".to_string(),
                source: crate::state::ArtifactSource::Workspace,
                message_id: None,
            },
        ],
    );
}
