//! App-level acceptance tests for the window's ONE open-menu state: every menu
//! surface (the sidebar's view-options popup, a session row's "..." tray, the
//! composer's model card, a workspace tab's context menu) registers as *the*
//! open menu; the pointer over an open menu cannot hover the rows behind it; a
//! press outside closes it, Escape closes it, a press inside is the menu's; and
//! opening a second menu closes the first.
//!
//! The app's `UiState::open_menu` mirror is written by the root view after each
//! frame from the UI's shared registry (`AppContext::open_menus`), so these
//! tests read the same state the rest of the desktop would.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ModelGroup, ThreadStore};
use goble_ui::elements::{
    popup_menu::SUBMENU_GRACE, AppContext, ApprovalMode, Element, EventContext, LayoutContext,
    PaintContext, SizeConstraint,
};
use goble_ui::event::{DispatchedEvent, ModifiersState};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::theme::{ColorToken, Theme};

use crate::root_view::RootView;
use crate::state::{SpaceMenu, SideTabKind, UiState, SIDE_AGENT_PANE_ID};

fn window() -> Vector2F {
    vec2f(1024.0, 768.0)
}

/// Menu cells shared by every app tree mounted on one UI thread, plus the
/// process-wide environment lock. Holding this across a test guarantees the
/// open-menu chain starts from a clean menu state and no earlier test's
/// `PATH`/`SHELL`/harness-home swap can land mid-frame.
struct MenuIsolation {
    _env: std::sync::MutexGuard<'static, ()>,
}

impl MenuIsolation {
    fn new() -> Self {
        let env = crate::test_support::lock_process_env();
        crate::ui::reset_open_menu_state();
        Self { _env: env }
    }
}

impl Drop for MenuIsolation {
    fn drop(&mut self) {
        crate::ui::reset_open_menu_state();
    }
}

/// Run a menu test on its own fresh thread with the shared menu cells reset
/// before and after, so it cannot inherit another scene's scroll offset,
/// hover-grace timer, open submenu or environment.
fn in_isolated_menu_thread(test: impl FnOnce() + Send + 'static) {
    let result = std::thread::Builder::new()
        .name("open-menu-test".to_string())
        .spawn(move || {
            let _isolation = MenuIsolation::new();
            test();
        })
        .expect("spawn the isolated menu test thread")
        .join();
    if let Err(payload) = result {
        std::panic::resume_unwind(payload);
    }
}

/// The app over a real store with two conversations, the sidebar showing.
fn seeded(
    app: &AppContext,
) -> (
    Box<dyn Element>,
    Rc<RefCell<UiState>>,
    Arc<DesktopState>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    let first = desktop
        .create_chat("Redesign the sidebar", None, None)
        .expect("create the first conversation");
    desktop
        .add_chat_message(&first, "user", "salut")
        .expect("the user's prompt");
    desktop
        .add_chat_message(&first, "assistant", "Bine ai venit!")
        .expect("the agent's reply");
    let second = desktop
        .create_chat("Automate Instagram posting", None, None)
        .expect("create the second conversation");
    desktop
        .add_chat_message(&second, "assistant", "done")
        .expect("the agent's reply");
    // A list long enough that some rows sit below the view-options panel: the
    // hover that must still work outside the menu needs a row outside it.
    for index in 3..=14 {
        let chat = desktop
            .create_chat(&format!("Conversation {index:02}"), None, None)
            .expect("create another conversation");
        desktop
            .add_chat_message(&chat, "assistant", "ok")
            .expect("its reply");
    }
    crate::ui::reset_open_menu_state();
    let view = RootView::new(app, &desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.refresh_conversations(&desktop);
    }
    (Box::new(view), state, desktop, dir)
}

/// Lay out and paint the whole app at the test window size, with the pointer at
/// `cursor` (or outside the window when `None`). The root view seeds the
/// open-menu hover gate and reconciles the registry — the same code the real
/// frame loop runs.
fn frame(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    cursor: Option<Vector2F>,
) -> Vec<RenderCommand> {
    frame_at(root, app, window(), cursor)
}

/// The same frame in a window of an explicit size: the resize test drives the
/// whole app through the smaller frame the way the platform does.
fn frame_at(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    size: Vector2F,
    cursor: Option<Vector2F>,
) -> Vec<RenderCommand> {
    let constraint = SizeConstraint::loose(size);
    let _ = root.layout(constraint, &mut LayoutContext::default(), app);
    let mut ctx = PaintContext::new(Renderer::new());
    if let Some(point) = cursor {
        ctx.cursor_position = point;
        ctx.cursor_inside = true;
    }
    root.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn dispatch(root: &mut Box<dyn Element>, app: &AppContext, event: DispatchedEvent) {
    let mut ctx = EventContext::default();
    root.dispatch_event(&event, &mut ctx, app);
}

fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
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
        dispatch(root, app, event);
    }
}

fn key(root: &mut Box<dyn Element>, app: &AppContext, name: &str) {
    dispatch(
        root,
        app,
        DispatchedEvent::KeyDown {
            key: name.to_string(),
            modifiers: ModifiersState::none(),
        },
    );
}


/// Every drawn text run in a frame.
fn drawn_text(commands: &[RenderCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The centre of a drawn glyph, when the frame drew one with that name.
fn icon_center(commands: &[RenderCommand], name: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawIcon {
            name: drawn,
            origin,
            size,
            ..
        } if drawn == name => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
        _ => None,
    })
}

/// The origin of a drawn run of text, when the frame drew it.
fn text_origin(commands: &[RenderCommand], text: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text: drawn,
            origin,
            ..
        } if drawn == text => Some(*origin),
        _ => None,
    })
}

/// The topmost drawn run of text with this label: the popover row rather than
/// the composer chip under it when both show the same model name.
fn top_text_origin(commands: &[RenderCommand], text: &str) -> Option<Vector2F> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText {
                text: drawn,
                origin,
                ..
            } if drawn == text => Some(*origin),
            _ => None,
        })
        .min_by(|a, b| a.y.total_cmp(&b.y))
}

/// A point inside the open menu's first reported surface (a fifth of the way
/// into it, clear of the outer border).
fn point_inside_open_menu(app: &AppContext) -> Vector2F {
    let surface = app
        .open_menus
        .surfaces()
        .into_iter()
        .next()
        .expect("the open menu reported a surface");
    vec2f(
        surface.min_x() + surface.width() * 0.5,
        surface.min_y() + surface.height() * 0.25,
    )
}

/// Open the sidebar header's view-options menu by pressing its sliders control.
fn open_sidebar_view_options(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<RenderCommand> {
    let commands = frame(root, app, None);
    let at = icon_center(&commands, "sliders-two").expect("the header draws the view options");
    click(root, app, at);
    frame(root, app, None)
}

/// The sidebar view-options menu is one of the window's menus: it registers as
/// the open menu, the pointer over its panel does not hover the session rows
/// behind it, and a press outside or Escape closes it.
#[test]
fn the_sidebar_view_options_menu_registers_isolates_hover_and_closes() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = seeded(&app);

    let commands = open_sidebar_view_options(&mut root, &app);
    assert!(
        *state.borrow().sidebar_menu_open.borrow(),
        "the view-options menu is open"
    );
    assert_eq!(
        state.borrow().open_menu,
        Some("sidebar.view-options"),
        "the window recognised the popup as the open menu"
    );
    assert!(
        text_origin(&commands, "Flat list").is_some(),
        "the open menu draws its rows"
    );

    // Hover over the open panel: a session row lies behind it, and it must not
    // take the pointer (the row's shared hover cell stays empty).
    *state.borrow_mut().sidebar_hover_row.borrow_mut() = None;
    let point = point_inside_open_menu(&app);
    let commands = frame(&mut root, &app, Some(point));
    assert_eq!(
        *state.borrow().sidebar_hover_row.borrow(),
        None,
        "the row behind the open menu must not hover while the pointer is on the menu"
    );
    assert!(
        text_origin(&commands, "Hide archived").is_some(),
        "the menu is still the menu under the pointer"
    );

    // Hover outside the open menu still reaches the rows: only the menu's own
    // surface shadows the pointer. The last row sits below the panel.
    let commands = frame(&mut root, &app, None);
    // The list is capped and its rows sit under the panel; the "New
    // conversation" row above the panel is the one outside it.
    let commands = frame(&mut root, &app, None);
    let above = text_origin(&commands, "New conversation").expect("the new-conversation row");
    let point = above + vec2f(24.0, 6.0);
    assert!(
        !app.open_menus.pointer_on_surface(point),
        "the row below the panel is outside the menu's surface"
    );
    *state.borrow_mut().sidebar_hover_row.borrow_mut() = None;
    let _ = frame(&mut root, &app, Some(point));
    assert!(
        state.borrow().sidebar_hover_row.borrow().is_some(),
        "hover outside the open menu still reaches the sidebar"
    );

    // A press outside closes the menu, and the press itself still lands on what
    // it aimed at (nothing behind is dimmed or trapped).
    click(&mut root, &app, vec2f(700.0, 400.0));
    assert!(
        !*state.borrow().sidebar_menu_open.borrow(),
        "the outside press closed the menu"
    );
    let _ = frame(&mut root, &app, None);
    assert_eq!(
        state.borrow().open_menu,
        None,
        "the shared state let go of the closed menu"
    );

    // Escape closes it too.
    let _ = open_sidebar_view_options(&mut root, &app);
    key(&mut root, &app, "Escape");
    assert!(
        !*state.borrow().sidebar_menu_open.borrow(),
        "Escape closed the menu"
    );

    // A press inside the menu is the menu's: choosing a row runs its action and
    // closes the menu instead of dismissing it on the way in.
    let commands = open_sidebar_view_options(&mut root, &app);
    let flat = text_origin(&commands, "Flat list").expect("the row is drawn");
    let before = *state.borrow().sidebar_flat_list.borrow();
    click(&mut root, &app, flat + vec2f(4.0, 4.0));
    assert_ne!(
        *state.borrow().sidebar_flat_list.borrow(),
        before,
        "the press inside the menu reached its row"
    );
    assert!(
        !*state.borrow().sidebar_menu_open.borrow(),
        "choosing a row closes the menu"
    );
}

/// 1177: the sidebar view-options panel uses the current popover scale — a
/// 12pt-radius, 1px-border `Surface` casing, labelled groups, a trailing check
/// per active option, and 12pt of vertical padding per row — and its row hover
/// follows the running theme. Both themes are checked.
#[test]
fn the_view_options_popover_uses_the_current_design_in_both_themes() {
    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        app.set_window_size(window());
        let (mut root, _state, _desktop, _dir) = seeded(&app);
        let commands = open_sidebar_view_options(&mut root, &app);

        for label in ["Group by", "Order by", "Filter sessions"] {
            assert!(
                text_origin(&commands, label).is_some(),
                "the menu labels its {label:?} group"
            );
        }

        // The casing: rounded 12, a 1px Border rule, painted on Surface.
        let (panel, border, width) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    color,
                    width,
                    corner_radius,
                } if (*corner_radius - 12.0).abs() < 0.01
                    && rect.width() >= 160.0
                    && rect.height() > 300.0 =>
                {
                    Some((*rect, *color, *width))
                }
                _ => None,
            })
            .expect("the view-options panel draws its casing");
        assert!((width - 1.0).abs() < 0.01, "the casing is one pixel");
        assert_eq!(
            border,
            app.theme.color(ColorToken::Border),
            "the casing follows the theme's border token"
        );
        assert!(
            panel.min_x() >= 0.0
                && panel.min_y() >= 0.0
                && panel.max_x() <= window().x
                && panel.max_y() <= window().y,
            "the whole panel stays inside the window: {panel:?}"
        );
        // One check marks each group's current choice.
        let checks = commands
            .iter()
            .filter(|command| {
                matches!(command, RenderCommand::DrawIcon { name, .. } if name == "check")
            })
            .count();
        assert!(
            checks >= 3,
            "each active option carries its check: {checks}"
        );

        // The 12pt vertical padding: two described rows are one content block
        // plus 12pt of padding and the shared 2pt row gap apart (14pt label +
        // 2pt gap + 12pt description + 12pt pad + 2pt gap).
        let folder_y = text_origin(&commands, "Folder").expect("the Folder row").y;
        let flat_y = text_origin(&commands, "Flat list")
            .expect("the Flat list row")
            .y;
        let expected = 14.0 * 1.2 + 2.0 + 12.0 * 1.2 + 12.0 + 2.0;
        assert!(
            (flat_y - folder_y - expected).abs() < 0.6,
            "the rows carry the current popover rhythm: {:.1} vs {expected:.1}",
            flat_y - folder_y
        );

        // Hovering a row raises a theme-token band behind it. The menu starts on
        // the selected row, so moving the pointer to `Flat list` adds a second.
        let bands = |commands: &[RenderCommand]| {
            commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        RenderCommand::FillRect { color, corner_radius, .. }
                            if *color == app.theme.color(ColorToken::SurfaceRaised)
                                && (*corner_radius - 8.0).abs() < 0.01
                    )
                })
                .count()
        };
        let before = bands(&commands);
        let flat = text_origin(&commands, "Flat list").expect("the Flat list row");
        let hovered = frame(&mut root, &app, Some(flat + vec2f(8.0, 6.0)));
        assert!(
            bands(&hovered) > before,
            "the pointer row takes the SurfaceRaised hover band"
        );
    }
}

/// 1177: every option applies on the press and closes the menu — grouping,
/// ordering and the archived filter alike.
#[test]
fn every_view_option_applies_immediately_and_closes() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = seeded(&app);

    let pick = |root: &mut Box<dyn Element>, label: &str| {
        let commands = open_sidebar_view_options(root, &app);
        let at = text_origin(&commands, label).unwrap_or_else(|| panic!("{label:?} row"));
        click(root, &app, at + vec2f(4.0, 4.0));
        assert!(
            !*state.borrow().sidebar_menu_open.borrow(),
            "choosing {label:?} closes the menu"
        );
    };

    pick(&mut root, "Folder");
    assert!(
        !*state.borrow().sidebar_flat_list.borrow(),
        "folder applied"
    );
    pick(&mut root, "Manual order");
    assert!(
        !*state.borrow().sidebar_recent_first.borrow(),
        "manual order applied"
    );
    pick(&mut root, "Recent first");
    assert!(
        *state.borrow().sidebar_recent_first.borrow(),
        "recent order applied"
    );
    pick(&mut root, "Show archived");
    assert_eq!(
        state.borrow().archived_filter(),
        crate::ui::ArchivedFilter::Show
    );
    pick(&mut root, "Archived only");
    assert_eq!(
        state.borrow().archived_filter(),
        crate::ui::ArchivedFilter::Only
    );
    pick(&mut root, "Hide archived");
    assert_eq!(
        state.borrow().archived_filter(),
        crate::ui::ArchivedFilter::Default
    );
    // Flat list replaces the Projects header (and with it the sliders control),
    // so it is the last choice this walk makes.
    pick(&mut root, "Flat list");
    assert!(
        *state.borrow().sidebar_flat_list.borrow(),
        "flat list applied"
    );
}

/// 1178: the approval-mode card is the same current popover as the rest — a
/// rounded 12, 1px `Surface` casing, 14/12 mode rows with icons and
/// descriptions, a check on the mode in force, opening above the composer and
/// inside the window. Choosing a mode updates the composer chip and the pane's
/// harness policy on the same press.
#[test]
fn the_approval_popover_opens_above_the_composer_and_applies_the_mode() {
    for theme in [Theme::dark(), Theme::light()] {
        let app = AppContext {
            theme: theme.clone(),
            ..AppContext::default()
        };
        app.set_window_size(window());
        let (mut root, state, _desktop, _dir) = seeded(&app);
        let pane = state.borrow().active_pane_id;
        *state
            .borrow_mut()
            .pane_controls_mut(pane)
            .approval_menu_open
            .borrow_mut() = true;
        let commands = frame(&mut root, &app, None);

        // The four modes, in display order, with their icons and short copy.
        for mode in ApprovalMode::DISPLAY_ORDER {
            assert!(
                text_origin(&commands, mode.display_label()).is_some(),
                "{:?} is listed",
                mode
            );
            assert!(
                text_origin(&commands, mode.display_description()).is_some(),
                "{:?} carries its description",
                mode
            );
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, .. } if name == mode.icon()
                )),
                "{:?} carries its icon",
                mode
            );
        }
        assert!(
            commands.iter().any(
                |command| matches!(command, RenderCommand::DrawIcon { name, .. } if name == "check")
            ),
            "the current mode carries the trailing check"
        );

        let (panel, border, width) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    color,
                    width,
                    corner_radius,
                } if (*corner_radius - 12.0).abs() < 0.01
                    && rect.width() >= 160.0
                    && rect.height() > 150.0 =>
                {
                    Some((*rect, *color, *width))
                }
                _ => None,
            })
            .expect("the approval card draws its casing");
        assert!((width - 1.0).abs() < 0.01, "the casing is one pixel");
        assert_eq!(
            border,
            app.theme.color(ColorToken::Border),
            "the casing follows the theme's border token"
        );
        assert!(
            panel.min_x() >= 0.0
                && panel.min_y() >= 0.0
                && panel.max_x() <= window().x
                && panel.max_y() <= window().y,
            "the whole card stays inside the window: {panel:?}"
        );

        // The chip is the same label below the card: the card opens above the
        // composer control, never over or past the window's bottom edge.
        let chip_y = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == ApprovalMode::Manual.display_label() =>
                {
                    Some(origin.y)
                }
                _ => None,
            })
            .max_by(|left, right| left.total_cmp(right))
            .expect("the composer chip draws its mode");
        assert!(
            chip_y > panel.max_y(),
            "the card opens above the composer chip: chip {chip_y}, card ends {}",
            panel.max_y()
        );

        // Hovering a row raises the theme's hover band.
        let bands = |commands: &[RenderCommand]| {
            commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        RenderCommand::FillRect { color, corner_radius, .. }
                            if *color == app.theme.color(ColorToken::SurfaceRaised)
                                && (*corner_radius - 8.0).abs() < 0.01
                    )
                })
                .count()
        };
        let before = bands(&commands);
        let auto =
            text_origin(&commands, ApprovalMode::Plan.display_label()).expect("the Auto row");
        let hovered = frame(&mut root, &app, Some(auto + vec2f(8.0, 6.0)));
        assert!(
            bands(&hovered) > before,
            "the pointer's approval row takes the SurfaceRaised band"
        );

        // Pick Auto: the chip and the pane's harness policy update immediately,
        // and the card closes.
        click(&mut root, &app, auto + vec2f(4.0, 4.0));
        assert_eq!(
            state.borrow().approval_mode,
            ApprovalMode::Plan,
            "the app's approval mode follows the pick"
        );
        assert_eq!(
            state.borrow().pane_controls(pane).approval_mode,
            ApprovalMode::Plan,
            "the pane's harness policy follows the pick"
        );
        assert!(
            !*state
                .borrow()
                .pane_controls(pane)
                .approval_menu_open
                .borrow(),
            "the card closes after the pick"
        );
        let after = frame(&mut root, &app, None);
        assert!(
            !text_origin(&after, ApprovalMode::AutoReview.display_label()).is_some(),
            "the closed card no longer draws its rows"
        );
        assert!(
            text_origin(&after, ApprovalMode::Plan.display_label()).is_some(),
            "the composer chip now reads the chosen mode"
        );
        assert_ne!(
            state.borrow().approval_mode,
            ApprovalMode::Manual,
            "the choice is not the old mode"
        );
    }
}

/// Open a session row's "..." tray, the way a pointer on the row and a press on
/// its ellipsis does.
fn open_session_tray(root: &mut Box<dyn Element>, state: &Rc<RefCell<UiState>>, app: &AppContext) {
    let id = state
        .borrow()
        .conversations
        .first()
        .map(|entry| entry.id.clone())
        .expect("a conversation is listed");
    *state.borrow_mut().sidebar_hover_row.borrow_mut() = Some(format!("session:{id}"));
    let commands = frame(root, app, None);
    let at = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if name == "ellipsis-vertical" || name == "dots-horizontal"
                    && origin.y > crate::ui::shell::TOPBAR_HEIGHT
                    && origin.x > 100.0 =>
            {
                Some(*origin + vec2f(8.0, 8.0))
            }
            _ => None,
        })
        .expect("the hovered row draws its ellipsis");
    click(root, app, at);
    let _ = frame(root, app, None);
}

/// The session row's "..." tray is one of the window's menus: it registers as
/// the open menu, a press outside closes it, and Escape closes it.
#[test]
fn the_session_row_tray_registers_and_closes_from_outside() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = seeded(&app);

    open_session_tray(&mut root, &state, &app);
    assert!(
        app.open_menus.is_open(),
        "the row tray registered as the open menu"
    );
    assert_eq!(
        state.borrow().open_menu,
        Some("sidebar.session_row"),
        "the app sees the row tray as the open menu"
    );
    let commands = frame(&mut root, &app, None);
    assert!(
        text_origin(&commands, "Delete conversation").is_some(),
        "the tray draws its rows"
    );

    // A press outside closes it.
    click(&mut root, &app, vec2f(700.0, 500.0));
    let _ = frame(&mut root, &app, None);
    assert!(
        !app.open_menus.is_open(),
        "the outside press closed the row tray"
    );

    // Escape closes it too.
    open_session_tray(&mut root, &state, &app);
    assert!(app.open_menus.is_open());
    key(&mut root, &app, "Escape");
    let _ = frame(&mut root, &app, None);
    assert!(!app.open_menus.is_open(), "Escape closed the row tray");
}

/// The composer's model card (the DSH two-level menu above the model chip) is
/// one of the window's menus: it registers as the open menu and a press outside
/// closes it.
#[test]
fn the_composer_model_card_registers_and_closes_from_outside() {
    let app = AppContext::default();
    let (mut root, state, desktop, _dir) = seeded(&app);
    let _ = frame(&mut root, &app, None);
    let pane_id = state.borrow().active_pane_id;
    {
        use goble_harness_types::HarnessModel;
        let mut s = state.borrow_mut();
        s.model_groups = vec![ModelGroup {
            harness: "anthropic".to_string(),
            label: "Anthropic".to_string(),
            models: vec![HarnessModel::new("claude-opus-4", "Claude Opus 4")
                .with_thinking(vec!["low".to_string(), "high".to_string()])],
        }];
        let controls = s.pane_controls_mut(pane_id);
        controls.model = "claude-opus-4".to_string();
        controls.thinking = "low".to_string();
        *controls.model_tray_open.borrow_mut() = true;
    }
    // The resting main composer is the compact pill; focusing it gives the
    // model card its footer to open above.
    state.borrow_mut().composer_focused = true;
    // The first frame builds the popover's measured panel; the second paints
    // it (the standard menu lays out and paints through the registry).
    let _ = frame(&mut root, &app, None);
    let _ = frame(&mut root, &app, None);
    assert_eq!(
        state.borrow().open_menu,
        Some("composer.model"),
        "the composer model card registered as the open menu"
    );

    // Hover over the card belongs to the card: the transcript behind it keeps
    // its own hover state empty.
    state.borrow_mut().tool_hover.borrow_mut().take();
    let point = point_inside_open_menu(&app);
    let _ = frame(&mut root, &app, Some(point));
    assert_eq!(
        *state.borrow().tool_hover.borrow(),
        None,
        "the transcript row behind the card must not hover"
    );

    // A press outside closes it.
    click(&mut root, &app, vec2f(700.0, 120.0));
    assert!(
        !*state
            .borrow()
            .pane_controls(pane_id)
            .model_tray_open
            .borrow(),
        "the outside press closed the model card"
    );
}

/// 888: an open app menu stays inside the window after a resize. The root
/// publishes the new frame size, the model card re-measures, and the surface it
/// reports to the shared registry is wholly inside the smaller window.
#[test]
fn an_open_app_menu_re_measures_inside_a_resized_window() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = seeded(&app);
    let _ = frame(&mut root, &app, None);
    let pane_id = state.borrow().active_pane_id;
    *state
        .borrow_mut()
        .pane_controls_mut(pane_id)
        .model_tray_open
        .borrow_mut() = true;
    let commands = frame(&mut root, &app, None);
    assert_eq!(
        state.borrow().open_menu,
        Some("composer.model"),
        "the model card is the open menu"
    );
    // The model card lists configured models first; its fixed footer/actions
    // can sit below the fold on a short window, so the open-menu state and
    // surface are the stable signal that the card is actually drawn.

    let small = vec2f(520.0, 360.0);
    let commands = frame_at(&mut root, &app, small, None);
    assert!(
        *state
            .borrow()
            .pane_controls(pane_id)
            .model_tray_open
            .borrow(),
        "the card stays open through the resize"
    );
    let surfaces = app.open_menus.surfaces();
    assert!(
        !surfaces.is_empty(),
        "the open card still reports a surface"
    );
    for surface in surfaces {
        assert!(
            surface.min_x() >= 0.0 && surface.min_y() >= 0.0,
            "the card starts inside the smaller window: {surface:?}"
        );
        assert!(
            surface.max_x() <= small.x + 0.01 && surface.max_y() <= small.y + 0.01,
            "the card ends inside the smaller window: {surface:?} in {small:?}"
        );
    }
    assert_eq!(
        state.borrow().open_menu,
        Some("composer.model"),
        "the model card is still the open menu after the resize"
    );
}

/// Seed the focused composer's model tray with one reasoning model and open the
/// first popover (the model list) on it.
fn open_model_list(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    state: &Rc<RefCell<UiState>>,
) -> u64 {
    let _ = frame(root, app, None);
    let pane_id = state.borrow().active_pane_id;
    {
        use goble_harness_types::HarnessModel;
        let mut s = state.borrow_mut();
        s.model_groups = vec![ModelGroup {
            harness: "anthropic".to_string(),
            label: "Anthropic".to_string(),
            models: vec![
                HarnessModel::new("claude-opus-4", "Claude Opus 4")
                    .with_thinking(vec!["low".to_string(), "high".to_string()]),
                HarnessModel::new("claude-sonnet-4", "Claude Sonnet 4")
                    .with_thinking(vec!["low".to_string(), "medium".to_string(), "high".to_string()]),
            ],
        }];
        let controls = s.pane_controls_mut(pane_id);
        controls.model = "claude-sonnet-4".to_string();
        controls.thinking = "high".to_string();
        *controls.model_tray_open.borrow_mut() = true;
    }
    state.borrow_mut().composer_focused = true;
    let _ = frame(root, app, None);
    let commands = frame(root, app, None);
    assert!(
        text_origin(&commands, "Add model").is_some(),
        "the list-first popover and its footer paint"
    );
    pane_id
}

/// JS/JU: the model popover and its nested Thinking effort submenu are drawn
/// above the sidebar, the side panel, the composer and the queued card; the
/// nested flyout draws above its parent, and the chain stays topmost across a
/// resize and focus change.
#[test]
fn the_model_popover_chain_is_topmost_above_overlapping_surfaces() {
    let app = AppContext {
        theme: Theme::dark(),
        ..AppContext::default()
    };
    let (mut root, state, _desktop, _dir) = seeded(&app);
    let pane_id = state.borrow().active_pane_id;
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_split_ratio = 0.34;
        s.side_tabs = vec![crate::state::SideTabKind::Overview];
        s.active_side_tab = 0;
        s.pane_runtime.entry(pane_id).or_default().queued_prompts =
            vec!["Follow up after this turn".to_string()];
        // A non-empty draft keeps the composer in its normal card (with the
        // model chip) when focus leaves it, so the chain can prove its z-order
        // across the focus change instead of collapsing to the resting pill.
        s.pane_sessions.entry(pane_id).or_default().draft =
            "Keep the chain open".to_string();
    }
    let _ = open_model_list(&mut root, &app, &state);
    let texts_of = |commands: &[RenderCommand]| -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let index_of = |texts: &[String], label: &str| -> usize {
        texts
            .iter()
            .rposition(|text| text == label)
            .unwrap_or_else(|| panic!("the frame draws {label:?}: {texts:?}"))
    };
    let row_pointer = |commands: &[RenderCommand]| -> Vector2F {
        let mut rows: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. } if text == "Claude Sonnet 4" => {
                    Some(*origin)
                }
                _ => None,
            })
            .collect();
        rows.sort_by(|a, b| a.y.total_cmp(&b.y));
        rows.first().copied().expect("the reasoning model row paints") + vec2f(30.0, 8.0)
    };

    // Park the pointer on the reasoning model row: the nested Thinking effort
    // flyout opens beside it while the parent stays visible.
    let mut commands = frame(&mut root, &app, None);
    let pointer = row_pointer(&commands);
    for _ in 0..3 {
        commands = frame(&mut root, &app, Some(pointer));
    }
    let texts = texts_of(&commands);
    for label in [
        "Claude Opus 4",
        "Claude Sonnet 4",
        "Agent teamwork",
        "Add model",
        "Thinking effort",
        "Low",
        "Medium",
        "High",
    ] {
        assert!(
            texts.iter().any(|text| text == label),
            "the model chain draws {label:?}: {texts:?}"
        );
    }
    let queued = index_of(&texts, "Queued Messages");
    let menu_footer = index_of(&texts, "Add model");
    let nested = index_of(&texts, "Thinking effort");
    assert!(
        menu_footer > queued,
        "the model popover paints above the queued card: {texts:?}"
    );
    assert!(
        nested > menu_footer,
        "the nested Thinking effort flyout paints above its parent popover: {texts:?}"
    );
    assert_eq!(
        texts.iter().filter(|text| *text == "Agent teamwork").count(),
        1,
        "hovering a model row does not duplicate Agent teamwork in its submenu: {texts:?}"
    );
    assert!(
        app.open_menus.surfaces().len() >= 2,
        "the open model chain reports both the parent and the nested flyout surfaces"
    );
    assert_eq!(state.borrow().open_menu, Some("composer.model"));

    // Stable across a resize. The nested flyout is sticky after the pointer
    // reaches it (like the real hover chain), and the parent stays visible.
    let resized = vec2f(900.0, 720.0);
    commands = frame_at(&mut root, &app, resized, None);
    let pointer = row_pointer(&commands);
    for _ in 0..3 {
        commands = frame_at(&mut root, &app, resized, Some(pointer));
    }
    let texts = texts_of(&commands);
    assert!(
        texts.iter().any(|text| text == "Add model")
            && texts.iter().any(|text| text == "Thinking effort"),
        "the model chain survives the resize: {texts:?}"
    );
    let queued = index_of(&texts, "Queued Messages");
    let menu_footer = index_of(&texts, "Add model");
    let nested = index_of(&texts, "Thinking effort");
    assert!(
        menu_footer > queued && nested > menu_footer,
        "the resized chain stays topmost and nested above parent: {texts:?}"
    );

    // Stable across a focus change too: losing composer focus keeps the draft
    // and the open chain topmost.
    state.borrow_mut().composer_focused = false;
    let focus_commands = frame_at(&mut root, &app, resized, Some(pointer));
    let focus_texts = texts_of(&focus_commands);
    assert!(
        focus_texts.iter().any(|text| text == "Add model")
            && focus_texts.iter().any(|text| text == "Thinking effort"),
        "losing focus does not drop or cover the chain: {focus_texts:?}"
    );
    let queued = index_of(&focus_texts, "Queued Messages");
    let menu_footer = index_of(&focus_texts, "Add model");
    let nested = index_of(&focus_texts, "Thinking effort");
    assert!(menu_footer > queued && nested > menu_footer);
}

/// JS/JU: the footer's Add model row opens the Add model overlay directly (the
/// same overlay as Settings/Add model), and closing it back leaves the window
/// in a clean state where reopening the model chain still paints on top.
#[test]
fn the_footer_add_model_opens_the_overlay_directly_and_closing_back_is_clean() {
    in_isolated_menu_thread(|| {
        let app = AppContext::default();
        let (mut root, state, _desktop, _dir) = seeded(&app);
        let pane_id = open_model_list(&mut root, &app, &state);
        let commands = frame(&mut root, &app, None);
        let add = text_origin(&commands, "Add model").expect("the footer draws Add model");
        click(&mut root, &app, add + vec2f(20.0, 8.0));
        let commands = frame(&mut root, &app, None);
        {
            let s = state.borrow();
            assert!(s.settings_overlay_open, "Add model opens the overlay directly");
            assert_eq!(s.settings.page, crate::ui::SettingsCategory::Providers);
            assert!(
                matches!(
                    s.settings.form,
                    Some(crate::ui::settings::SettingsForm::Model(_))
                ),
                "the Add model form opens directly from the footer"
            );
            assert!(
                !*s.pane_controls(pane_id).model_tray_open.borrow(),
                "the model list closes when the overlay opens"
            );
        }
        assert!(
            text_origin(&commands, "Add model provider").is_some(),
            "the Add model overlay card draws"
        );
        assert!(
            text_origin(&commands, "Cancel").is_some()
                && text_origin(&commands, "Create provider").is_some(),
            "the same centred Add model overlay as Settings/Add model"
        );

        // Close the model overlay, then the Settings sheet it opened with it.
        key(&mut root, &app, "Escape");
        let _ = frame(&mut root, &app, None);
        assert!(
            state.borrow().settings.form.is_none(),
            "Escape closes the Add model overlay back to the sheet"
        );
        key(&mut root, &app, "Escape");
        let commands = frame(&mut root, &app, None);
        assert!(!state.borrow().settings_overlay_open);
        assert!(!commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, .. } if text == "Add model provider"
        )));

        // Reopen the model list from the composer: it is topmost again.
        *state
            .borrow_mut()
            .pane_controls(pane_id)
            .model_tray_open
            .borrow_mut() = true;
        let _ = frame(&mut root, &app, None);
        let commands = frame(&mut root, &app, None);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.contains(&"Add model"),
            "reopening the chain paints the list and Add model footer again: {texts:?}"
        );
        assert!(
            texts.contains(&"Agent teamwork"),
            "reopening the chain paints the Agent teamwork footer row: {texts:?}"
        );
        let teamwork = text_origin(&commands, "Agent teamwork").expect("Agent teamwork row");
        let add = text_origin(&commands, "Add model").expect("Add model row");
        assert!(
            teamwork.y < add.y,
            "Agent teamwork sits above Add model in the footer: {teamwork:?} vs {add:?}"
        );
        assert_eq!(state.borrow().open_menu, Some("composer.model"));
    });
}

/// Seed the focused composer with a direct API group plus an Antigravity-style
/// harness integration and open the model list.
fn open_mixed_model_list(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    state: &Rc<RefCell<UiState>>,
) -> u64 {
    let _ = frame(root, app, None);
    let pane_id = state.borrow().active_pane_id;
    {
        use goble_harness_types::HarnessModel;
        let mut s = state.borrow_mut();
        s.model_groups = vec![
            ModelGroup {
                harness: "deepseek".to_string(),
                label: "DeepSeek".to_string(),
                models: vec![HarnessModel::new("deepseek-reasoner", "DeepSeek Reasoner")
                    .with_thinking(vec!["low".to_string(), "high".to_string()])],
            },
            ModelGroup {
                harness: "anthropic".to_string(),
                label: "Anthropic".to_string(),
                models: vec![HarnessModel::new("claude-sonnet-4", "Claude Sonnet 4")
                    .with_thinking(vec![
                        "low".to_string(),
                        "medium".to_string(),
                        "high".to_string(),
                    ])
                    .with_teamwork(false)],
            },
            ModelGroup {
                harness: "antigravity".to_string(),
                label: "Antigravity".to_string(),
                models: vec![
                    HarnessModel::new("gemini-4-hydrogen", "Gemini 4 Hydrogen")
                        .with_thinking(vec!["medium".to_string(), "high".to_string()])
                        .with_harness_backed(true)
                        .with_teamwork(false),
                    HarnessModel::new("claude-sonnet-4-5", "Claude Sonnet 4.5")
                        .with_harness_backed(true)
                        .with_teamwork(false),
                ],
            },
        ];
        s.integrations.clear();
        let controls = s.pane_controls_mut(pane_id);
        controls.model = "gemini-4-hydrogen".to_string();
        controls.thinking = "high".to_string();
        *controls.model_tray_open.borrow_mut() = true;
    }
    state.borrow_mut().composer_focused = true;
    let _ = frame(root, app, None);
    let _ = frame(root, app, None);
    pane_id
}

/// 2111-2117: DeepSeek rows carry the DeepSeek logo; direct API models list
/// their declared reasoning levels in a nested flyout; Antigravity-style
/// harness variants are separate inline model rows with no Thinking effort
/// submenu, and selecting one persists model + variant and shows it in the
/// composer.
#[test]
fn model_list_uses_real_levels_harness_variants_and_deepseek_icon() {
    let app = AppContext::default();
    let (mut root, state, _desktop, _dir) = seeded(&app);
    let pane_id = open_mixed_model_list(&mut root, &app, &state);
    let commands = frame(&mut root, &app, None);
    let texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for label in [
        "DeepSeek",
        "DeepSeek Reasoner",
        "Anthropic",
        "Claude Sonnet 4",
        "Antigravity",
        "Gemini 4 Hydrogen",
        "Medium",
        "High",
        "Claude Sonnet 4.5",
        "Add model",
    ] {
        assert!(
            texts.iter().any(|text| text == label),
            "the model list draws {label:?}: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|text| text == "Thinking effort"),
        "no Thinking effort submenu is open before hovering: {texts:?}"
    );
    assert!(
        texts.iter().filter(|text| *text == "Gemini 4 Hydrogen").count() >= 2,
        "the harness model draws one row per variant: {texts:?}"
    );
    assert!(
        icons(&commands, "harness-deepseek"),
        "the DeepSeek rows draw their real provider logo"
    );
    assert!(
        icons(&commands, "harness-antigravity"),
        "the Antigravity rows draw their provider icon"
    );

    // Hovering a harness variant row must not open the extra Thinking effort
    // submenu, and clicking the High variant feels like selecting a model.
    let variant_row = top_text_origin(&commands, "Gemini 4 Hydrogen")
        .expect("harness variant row paints")
        + vec2f(30.0, 8.0);
    let mut harness_hover = frame(&mut root, &app, Some(variant_row));
    for _ in 0..3 {
        harness_hover = frame(&mut root, &app, Some(variant_row));
    }
    let harness_texts: Vec<String> = harness_hover
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        !harness_texts.iter().any(|text| text == "Thinking effort"),
        "harness variant rows never show the extra Thinking effort submenu: {harness_texts:?}"
    );
    assert_eq!(
        harness_texts.iter().filter(|text| *text == "Agent teamwork").count(),
        1,
        "harness rows show only the footer Agent teamwork row, no duplicate submenu: {harness_texts:?}"
    );
    let high = top_text_origin(&harness_hover, "High").expect("High variant label paints");
    click(&mut root, &app, high + vec2f(6.0, 6.0));
    let after = frame(&mut root, &app, None);
    {
        let s = state.borrow();
        let controls = s.pane_controls(pane_id);
        assert_eq!(controls.model, "gemini-4-hydrogen");
        assert_eq!(controls.thinking, "high");
        assert!(
            !*controls.model_tray_open.borrow(),
            "picking a harness variant closes the model list like a model pick"
        );
    }
    let after_texts: Vec<String> = after
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        after_texts
            .iter()
            .any(|text| text == "Gemini 4 Hydrogen · High"),
        "the composer chip shows the persisted harness variant: {after_texts:?}"
    );

    // Reopen on the direct API reasoning model and hover its row: the nested
    // Thinking effort flyout lists DeepSeek's declared low/high levels.
    {
        let mut s = state.borrow_mut();
        let controls = s.pane_controls_mut(pane_id);
        controls.model = "deepseek-reasoner".to_string();
        controls.thinking = "high".to_string();
        *controls.model_tray_open.borrow_mut() = true;
    }
    let reopened = frame(&mut root, &app, None);
    let row = top_text_origin(&reopened, "DeepSeek Reasoner")
        .expect("DeepSeek model row paints")
        + vec2f(30.0, 8.0);
    let mut hovered = frame(&mut root, &app, Some(row));
    for _ in 0..3 {
        hovered = frame(&mut root, &app, Some(row));
    }
    let hovered_texts: Vec<String> = hovered
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for label in ["Thinking effort", "Low", "High"] {
        assert!(
            hovered_texts.iter().any(|text| text == label),
            "the nested Thinking effort flyout draws {label:?}: {hovered_texts:?}"
        );
    }
    let nested_start = hovered_texts
        .iter()
        .position(|text| text == "Thinking effort")
        .expect("nested flyout header");
    assert!(
        !hovered_texts[nested_start..]
            .iter()
            .any(|text| text == "Medium"),
        "DeepSeek declares low/high, not another provider's levels: {hovered_texts:?}"
    );
    assert_eq!(
        hovered_texts
            .iter()
            .filter(|text| *text == "Agent teamwork")
            .count(),
        1,
        "the model submenu never duplicates the footer Agent teamwork row: {hovered_texts:?}"
    );
}

/// Whether a frame draws the glyph `name` at all (truthy icon helper).
fn icons(commands: &[RenderCommand], name: &str) -> bool {
    icon_center(commands, name).is_some()
}

/// KT/KQ: Agent teamwork is a footer row ABOVE Add model. Hovering or
/// opening that row shows a nested side popover carrying the On/Off switch;
/// selecting it persists the mode and keeps the chain open. Thinking effort
/// stays on the model row's hover submenu, and Agent teamwork is never
/// duplicated in any model submenu.
#[test]
fn agent_teamwork_is_a_footer_row_with_a_nested_switch_popover() {
    let app = AppContext::default();
    let (mut root, state, desktop, _dir) = seeded(&app);
    let _ = frame(&mut root, &app, None);
    let pane_id = state.borrow().active_pane_id;
    {
        use goble_harness_types::HarnessModel;
        let mut s = state.borrow_mut();
        s.model_groups = vec![ModelGroup {
            harness: "anthropic".to_string(),
            label: "Anthropic".to_string(),
            models: vec![
                HarnessModel::new("claude-sonnet-4", "Claude Sonnet 4").with_thinking(vec![
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                ]),
                HarnessModel::new("claude-no-team", "Claude No Team").with_teamwork(false),
            ],
        }];
        s.integrations.clear();
        s.agent_teamwork = false;
        let controls = s.pane_controls_mut(pane_id);
        controls.model = "claude-sonnet-4".to_string();
        controls.thinking = "high".to_string();
        *controls.model_tray_open.borrow_mut() = true;
    }
    state.borrow_mut().composer_focused = true;
    let _ = frame(&mut root, &app, None);
    let commands = frame(&mut root, &app, None);
    let open_texts: Vec<String> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(open_texts.iter().any(|text| text == "Add model"));
    let teamwork_row =
        top_text_origin(&commands, "Agent teamwork").expect("footer Agent teamwork row");
    let add_row = top_text_origin(&commands, "Add model").expect("footer Add model row");
    assert!(
        teamwork_row.y < add_row.y,
        "Agent teamwork sits above Add model in the footer: {teamwork_row:?} vs {add_row:?}"
    );
    assert_eq!(
        open_texts.iter().filter(|text| *text == "Agent teamwork").count(),
        1,
        "the open list starts with one Agent teamwork footer row: {open_texts:?}"
    );

    // Hovering the model row opens only its Thinking effort flyout; Agent
    // teamwork is not duplicated in that per-model submenu.
    let row = top_text_origin(&commands, "Claude Sonnet 4").expect("model row")
        + vec2f(30.0, 6.0);
    let mut hovered = frame(&mut root, &app, Some(row));
    for _ in 0..2 {
        hovered = frame(&mut root, &app, Some(row));
    }
    let hovered_texts: Vec<String> = hovered
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    for label in ["Thinking effort", "Low", "Medium", "High"] {
        assert!(
            hovered_texts.iter().any(|text| text == label),
            "the model row's nested flyout draws {label:?}: {hovered_texts:?}"
        );
    }
    assert_eq!(
        hovered_texts.iter().filter(|text| *text == "Agent teamwork").count(),
        1,
        "the model submenu does not duplicate Agent teamwork: {hovered_texts:?}"
    );

    // Reopen a fresh chain, then hover the footer's Agent teamwork row: a
    // side popover opens beside it carrying the On/Off switch with the
    // current state. (Reopening avoids waiting out the hover-grace timer that
    // deliberately delays swapping one submenu parent for another.)
    key(&mut root, &app, "Escape");
    let _ = frame(&mut root, &app, None);
    *state
        .borrow_mut()
        .pane_controls(pane_id)
        .model_tray_open
        .borrow_mut() = true;
    let _ = frame(&mut root, &app, None);
    let fresh_commands = frame(&mut root, &app, None);
    let teamwork_row =
        top_text_origin(&fresh_commands, "Agent teamwork").expect("footer Agent teamwork row");
    let footer_point = teamwork_row + vec2f(24.0, 6.0);
    let mut side = frame(&mut root, &app, Some(footer_point));
    for _ in 0..3 {
        side = frame(&mut root, &app, Some(footer_point));
    }
    let side_texts: Vec<String> = side
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    const TEAMWORK_DESCRIPTION: &str = goble_ui::elements::TEAMWORK_PANE_DESCRIPTION;
    assert_eq!(
        side_texts.iter().filter(|text| *text == "Agent teamwork").count(),
        1,
        "the footer summary is the only Agent teamwork row; the side pane uses its reference title: {side_texts:?}"
    );
    assert_eq!(
        side_texts
            .iter()
            .filter(|text| *text == "Enable agent teamwork")
            .count(),
        1,
        "the side popover title row reads Enable agent teamwork: {side_texts:?}"
    );
    assert_eq!(
        side_texts
            .iter()
            .filter(|text| *text == TEAMWORK_DESCRIPTION)
            .count(),
        1,
        "the reference explanation appears once under the title row: {side_texts:?}"
    );
    let enable_origin = text_origin(&side, "Enable agent teamwork")
        .expect("the side popover's Enable agent teamwork title row");
    let description_command = side
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text, origin, max_width, ..
            } if text == TEAMWORK_DESCRIPTION => Some((*origin, *max_width)),
            _ => None,
        })
        .expect("the wrapped Teamwork description paints");
    assert!(
        description_command.1.is_finite() && description_command.1 < 230.0,
        "the description wraps inside the 240pt side pane instead of running one line: {description_command:?}"
    );
    assert!(
        description_command.0.y > enable_origin.y + 8.0,
        "the description sits below the Enable agent teamwork title row: {description_command:?} vs {enable_origin:?}"
    );
    assert!(
        enable_origin.x > teamwork_row.x + 100.0,
        "the side popover opens beside the footer row: {enable_origin:?} vs {teamwork_row:?}"
    );
    assert!(
        (enable_origin.y - teamwork_row.y).abs() < 24.0,
        "the side popover is anchored to the Agent teamwork footer row: {enable_origin:?} vs {teamwork_row:?}"
    );
    assert!(
        side_texts.iter().any(|text| text == "Off"),
        "the footer summary shows the current Off state: {side_texts:?}"
    );
    assert!(
        app.open_menus.surfaces().len() >= 2,
        "the footer side popover reports a second surface beside the model list"
    );

    // Clicking the title/switch row toggles and persists the mode immediately
    // while the chain stays open; the footer summary updates to On.
    let switch_point = enable_origin + vec2f(20.0, 6.0);
    click(&mut root, &app, switch_point);
    let after = frame(&mut root, &app, Some(switch_point));
    assert!(
        state.borrow().agent_teamwork,
        "clicking the nested switch persists the mode"
    );
    assert!(
        desktop.get_agent_teamwork(),
        "the persisted desktop setting is updated too"
    );
    assert!(
        *state
            .borrow()
            .pane_controls(pane_id)
            .model_tray_open
            .borrow(),
        "the chain stays open while the nested teamwork switch is used"
    );
    let after_texts: Vec<String> = after
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        after_texts.iter().any(|text| text == "On"),
        "the footer summary reflects On immediately: {after_texts:?}"
    );
    assert!(
        !after_texts.iter().any(|text| text == "Off"),
        "the stale Off state is gone after the toggle: {after_texts:?}"
    );
    assert!(
        after_texts.iter().any(|text| text == "Enable agent teamwork")
            && after_texts.iter().any(|text| text == TEAMWORK_DESCRIPTION),
        "the side pane stays open with the same single title + description: {after_texts:?}"
    );
    // Clicking again toggles back to Off immediately, still without closing.
    click(&mut root, &app, switch_point);
    let off_again = frame(&mut root, &app, Some(switch_point));
    assert!(!state.borrow().agent_teamwork, "the nested switch toggles Off");
    assert!(!desktop.get_agent_teamwork());
    let off_texts: Vec<String> = off_again
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        off_texts.iter().any(|text| text == "Off"),
        "the footer summary reflects Off immediately: {off_texts:?}"
    );

    // Close and reopen the chain fresh, then hover a model without teamwork
    // support: no teamwork or thinking submenu appears (the footer row is
    // still the one global Agent teamwork row).
    key(&mut root, &app, "Escape");
    key(&mut root, &app, "Escape");
    let _ = frame(&mut root, &app, None);
    *state
        .borrow_mut()
        .pane_controls(pane_id)
        .model_tray_open
        .borrow_mut() = true;
    let fresh = frame(&mut root, &app, None);
    let no_team_commands = frame(&mut root, &app, None);
    let _ = fresh;
    let no_team_row = top_text_origin(&no_team_commands, "Claude No Team")
        .expect("no-team model row")
        + vec2f(30.0, 6.0);
    let mut no_team = frame(&mut root, &app, Some(no_team_row));
    for _ in 0..3 {
        no_team = frame(&mut root, &app, Some(no_team_row));
    }
    let no_team_texts: Vec<String> = no_team
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        no_team_texts.iter().filter(|text| *text == "Agent teamwork").count(),
        1,
        "only the footer Agent teamwork row paints for a no-team model: {no_team_texts:?}"
    );
    assert!(
        !no_team_texts.iter().any(|text| text == "Thinking effort"),
        "a non-reasoning model has no thinking submenu either: {no_team_texts:?}"
    );
}

/// KU: a model row's trailing chevron and selected check share one slot. The
/// selected row shows only the check at rest; hovering it (and keeping its
/// Thinking effort submenu open) swaps that same slot to the chevron — never
/// both, never shifted — while non-selected rows keep their chevron.
#[test]
fn selected_model_row_check_swaps_to_chevron_on_hover_in_the_same_slot() {
    let app = AppContext::default();
    let (mut root, state, desktop, _dir) = seeded(&app);
    let _ = frame(&mut root, &app, None);
    let pane_id = state.borrow().active_pane_id;
    {
        use goble_harness_types::HarnessModel;
        let mut s = state.borrow_mut();
        s.model_groups = vec![ModelGroup {
            harness: "anthropic".to_string(),
            label: "Anthropic".to_string(),
            models: vec![
                HarnessModel::new("claude-opus-4", "Claude Opus 4").with_thinking(vec![
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                ]),
                HarnessModel::new("claude-sonnet-4", "Claude Sonnet 4").with_thinking(vec![
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                ]),
            ],
        }];
        s.integrations.clear();
        s.agent_teamwork = false;
        let controls = s.pane_controls_mut(pane_id);
        controls.model = "claude-sonnet-4".to_string();
        controls.thinking = "high".to_string();
        *controls.model_tray_open.borrow_mut() = true;
    }
    state.borrow_mut().composer_focused = true;
    let _ = frame(&mut root, &app, None);
    let commands = frame(&mut root, &app, None);
    let icon_center = |commands: &[RenderCommand], name: &str, near_y: f32| -> Option<Vector2F> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name: drawn,
                origin,
                size,
                ..
            } if drawn == name => {
                let center = *origin + vec2f(*size / 2.0, *size / 2.0);
                ((center.y - near_y).abs() < 10.0).then_some(center)
            }
            _ => None,
        })
    };
    let selected_text =
        top_text_origin(&commands, "Claude Sonnet 4").expect("selected Claude Sonnet 4 row");
    let selected_y = selected_text.y + 6.0;
    let rest_check = icon_center(&commands, "check", selected_y)
        .expect("the selected model row shows its check at rest");
    assert!(
        icon_center(&commands, "chevron-right", selected_y).is_none(),
        "the selected row shows only the check, not a chevron beside it"
    );
    let other_text =
        top_text_origin(&commands, "Claude Opus 4").expect("non-selected Claude Opus 4 row");
    let other_y = other_text.y + 6.0;
    assert!(
        icon_center(&commands, "chevron-right", other_y).is_some(),
        "the non-selected reasoning row keeps its chevron"
    );
    assert!(
        icon_center(&commands, "check", other_y).is_none(),
        "only the selected row carries a check"
    );

    // Hovering the selected row opens its Thinking effort flyout and swaps
    // the check for a chevron in exactly the same slot.
    let hover_point = selected_text + vec2f(30.0, 6.0);
    let mut hovered = Vec::new();
    for _ in 0..3 {
        hovered = frame(&mut root, &app, Some(hover_point));
    }
    let submenu_open = |state: &Rc<RefCell<UiState>>| {
        state
            .borrow()
            .pane_controls(pane_id)
            .model_tray_state
            .borrow()
            .submenu_index
            .borrow()
            .is_some()
    };
    assert!(
        submenu_open(&state),
        "hovering the selected model row opens its nested submenu"
    );
    let selected_text =
        top_text_origin(&hovered, "Claude Sonnet 4").expect("selected row still paints");
    let hover_y = selected_text.y + 6.0;
    let hover_chevron = icon_center(&hovered, "chevron-right", hover_y)
        .expect("hovering the selected row swaps its check for the chevron");
    assert!(
        icon_center(&hovered, "check", hover_y).is_none(),
        "the hovered selected row must not keep the check beside the chevron"
    );
    assert!(
        (hover_chevron.x - rest_check.x).abs() < 0.01
            && (hover_chevron.y - rest_check.y).abs() < 0.01,
        "the chevron occupies the check's exact slot with no shift: {hover_chevron:?} vs {rest_check:?}"
    );
    let other_text =
        top_text_origin(&hovered, "Claude Opus 4").expect("non-selected row still paints");
    assert!(
        icon_center(&hovered, "chevron-right", other_text.y + 6.0).is_some(),
        "the non-selected row keeps its chevron while the selected row is hovered"
    );

    // Moving the pointer into the open flyout keeps the selected row's chevron
    // (the submenu stays open in place of the default check).
    let nested_origin =
        top_text_origin(&hovered, "Thinking effort").expect("the Thinking effort flyout header");
    let flyout_point = nested_origin + vec2f(20.0, 6.0);
    let mut in_flyout = Vec::new();
    for _ in 0..3 {
        in_flyout = frame(&mut root, &app, Some(flyout_point));
    }
    assert!(
        submenu_open(&state),
        "moving into the flyout keeps the nested submenu open"
    );
    let selected_text =
        top_text_origin(&in_flyout, "Claude Sonnet 4").expect("selected row still paints");
    let in_flyout_chevron = icon_center(&in_flyout, "chevron-right", selected_text.y + 6.0)
        .expect("the selected row keeps its chevron while its submenu is open");
    assert!(
        icon_center(&in_flyout, "check", selected_text.y + 6.0).is_none(),
        "the open-submenu selected row does not show the check beside the chevron"
    );
    assert!(
        (in_flyout_chevron.x - rest_check.x).abs() < 0.01,
        "the open-submenu chevron stays in the same slot: {in_flyout_chevron:?} vs {rest_check:?}"
    );
    let _ = desktop;
}

/// 2272-2274: the Antigravity variant label reflects the current selection
/// (default first, then updated when another variant is picked) with no stale
/// parenthetical, and the picker's current entry follows the running model.
#[test]
fn antigravity_variant_label_defaults_and_updates_when_picking_another_variant() {
    in_isolated_menu_thread(|| {
        let app = AppContext::default();
        let (mut root, state, desktop, _dir) = seeded(&app);
        let pane_id = open_mixed_model_list(&mut root, &app, &state);
        {
            let mut s = state.borrow_mut();
            let controls = s.pane_controls_mut(pane_id);
            controls.model = "gemini-4-hydrogen".to_string();
            controls.thinking = "medium".to_string();
            let mut tray = controls.model_tray_state.borrow_mut();
            tray.seeded = false;
            *controls.model_tray_open.borrow_mut() = true;
        }
        let initial = frame(&mut root, &app, None);
        let initial_texts: Vec<String> = initial
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            initial_texts
                .iter()
                .any(|text| text == "Gemini 4 Hydrogen · Medium"),
            "the default variant is shown in the composer chip: {initial_texts:?}"
        );
        assert!(
            !initial_texts.iter().any(|text| text.contains("(Medium)")),
            "no stale parenthetical variant label is rendered: {initial_texts:?}"
        );
        let medium = top_text_origin(&initial, "Medium")
            .expect("the Medium variant label paints in the picker");
        let high = top_text_origin(&initial, "High").expect("the High variant label paints in the picker");
        assert_ne!(medium.y, high.y, "each variant is its own row");

        // Pick High, then reopen the tray: the chip and the picker's checked
        // entry both move to High.
        click(&mut root, &app, high + vec2f(6.0, 6.0));
        let after_high = frame(&mut root, &app, None);
        let after_high_texts: Vec<String> = after_high
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            after_high_texts
                .iter()
                .any(|text| text == "Gemini 4 Hydrogen · High"),
            "the chip updates to the newly selected variant: {after_high_texts:?}"
        );
        let chat_id = state
            .borrow()
            .pane_conversation_id(pane_id)
            .expect("the pane owns a conversation");
        assert_eq!(
            desktop.get_chat_thinking_level(&chat_id).as_deref(),
            Some("high"),
            "the picked variant persists on the conversation"
        );
        {
            let mut s = state.borrow_mut();
            *s.pane_controls(pane_id).model_tray_open.borrow_mut() = true;
        }
        let reopened = frame(&mut root, &app, None);
        let reopened_texts: Vec<String> = reopened
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            reopened_texts.iter().any(|text| text == "Gemini 4 Hydrogen"),
            "the picker lists the Antigravity model again: {reopened_texts:?}"
        );
        assert!(
            !reopened_texts.iter().any(|text| text.contains("(High)")),
            "reopened picker has no stale parenthetical: {reopened_texts:?}"
        );

        // Pick Medium instead: the selection and chip flip back, matching the
        // running model id + variant rather than a stale label.
        let medium_now = top_text_origin(&reopened, "Medium")
            .expect("Medium row paints after reopening");
        click(&mut root, &app, medium_now + vec2f(6.0, 6.0));
        let after_medium = frame(&mut root, &app, None);
        let after_medium_texts: Vec<String> = after_medium
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            after_medium_texts
                .iter()
                .any(|text| text == "Gemini 4 Hydrogen · Medium"),
            "switching to Medium updates the selected label: {after_medium_texts:?}"
        );
        {
            let s = state.borrow();
            let controls = s.pane_controls(pane_id);
            assert_eq!(controls.model, "gemini-4-hydrogen");
            assert_eq!(controls.thinking, "medium");
        }
    });
}


/// TODO LH: any harness-backed group (Claude Code, Codex, Grok, …) routes to
/// its harness and renders its current variant label, not just Antigravity.
#[test]
fn harness_models_generalize_routing_and_variant_labels_across_providers() {
    in_isolated_menu_thread(|| {
        let app = AppContext::default();
        let (mut root, state, _desktop, _dir) = seeded(&app);
        let _ = frame(&mut root, &app, None);
        let pane_id = state.borrow().active_pane_id;
        {
            use goble_harness_types::HarnessModel;
            use goble_desktop_service::ModelGroup;
            let mut s = state.borrow_mut();
            s.integrations.clear();
            s.model_groups = vec![
                ModelGroup {
                    harness: "claude".to_string(),
                    label: "Claude Code".to_string(),
                    models: vec![HarnessModel::new("claude-opus-5-5", "Claude Opus 5.5")
                        .with_thinking(vec!["low".to_string(), "medium".to_string(), "high".to_string()])
                        .with_harness_backed(true)
                        .with_teamwork(false)],
                },
                ModelGroup {
                    harness: "codex".to_string(),
                    label: "Codex".to_string(),
                    models: vec![HarnessModel::new("gpt-6-astra", "GPT-6 Astra")
                        .with_thinking(vec!["low".to_string(), "medium".to_string(), "high".to_string()])
                        .with_harness_backed(true)
                        .with_teamwork(false)],
                },
                ModelGroup {
                    harness: "grok".to_string(),
                    label: "Grok".to_string(),
                    models: vec![HarnessModel::new("grok-4.5", "Grok 4.5")
                        .with_thinking(vec!["low".to_string(), "high".to_string()])
                        .with_harness_backed(true)
                        .with_teamwork(false)],
                },
            ];
            s.selected_model = "claude-opus-5-5".to_string();
            let controls = s.pane_controls_mut(pane_id);
            controls.model = "claude-opus-5-5".to_string();
            controls.thinking = "high".to_string();
        }
        {
            let s = state.borrow();
            assert_eq!(s.model_harness("claude-opus-5-5").as_deref(), Some("claude"));
            assert_eq!(s.model_harness("gpt-6-astra").as_deref(), Some("codex"));
            assert_eq!(s.model_harness("grok-4.5").as_deref(), Some("grok"));
            assert_eq!(s.pane_harness_id(pane_id), "claude");
            assert_eq!(
                s.pane_reasoning_variant(pane_id, "claude-opus-5-5", "claude")
                    .as_deref(),
                Some("high")
            );
            assert!(s.can_run_agent_turn(pane_id), "harness models need no API key");
        }
        // Keep the rendered picker on the Grok group so all inline variants
        // fit inside the clamped popover, then pick High and prove the label
        // and routing follow the new selection.
        {
            use goble_harness_types::HarnessModel;
            use goble_desktop_service::ModelGroup;
            let mut s = state.borrow_mut();
            s.model_groups = vec![ModelGroup {
                harness: "grok".to_string(),
                label: "Grok".to_string(),
                models: vec![HarnessModel::new("grok-4.5", "Grok 4.5")
                    .with_thinking(vec!["low".to_string(), "high".to_string()])
                    .with_harness_backed(true)
                    .with_teamwork(false)],
            }];
            s.selected_model = "grok-4.5".to_string();
            let controls = s.pane_controls_mut(pane_id);
            controls.model = "grok-4.5".to_string();
            controls.thinking = "low".to_string();
            let mut tray = controls.model_tray_state.borrow_mut();
            tray.seeded = false;
        }
        {
            let mut s = state.borrow_mut();
            let controls = s.pane_controls_mut(pane_id);
            *controls.model_tray_open.borrow_mut() = true;
        }
        state.borrow_mut().composer_focused = true;
        let commands = frame(&mut root, &app, None);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for label in ["Grok", "Grok 4.5", "Low", "High"] {
            assert!(texts.iter().any(|text| text == label), "draws {label:?}: {texts:?}");
        }
        assert!(texts.iter().any(|text| text == "Grok 4.5 · Low"), "{texts:?}");
        let grok_high = top_text_origin(&commands, "High")
            .expect("Grok's High variant row paints");
        click(&mut root, &app, grok_high + vec2f(6.0, 6.0));
        let after = frame(&mut root, &app, None);
        let after_texts: Vec<String> = after
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(after_texts.iter().any(|text| text == "Grok 4.5 · High"), "{after_texts:?}");
        let s = state.borrow();
        assert_eq!(s.pane_controls(pane_id).model, "grok-4.5");
        assert_eq!(s.pane_controls(pane_id).thinking, "high");
        assert_eq!(s.pane_harness_id(pane_id), "grok");
    });
}

/// 2274: a failed Antigravity turn surfaces a clear error in the transcript
/// (not the missing-key banner), so the failure is visible where the user is.
#[test]
fn antigravity_error_state_is_clear_in_the_transcript() {
    in_isolated_menu_thread(|| {
        use goble_ui::{ChatFragment, ChatMessage, ChatRole};
        let app = AppContext::default();
        let (mut root, state, _desktop, _dir) = seeded(&app);
        let pane_id = state.borrow().active_pane_id;
        let message = "Antigravity CLI `agy` was not found. Install Antigravity and run `agy login` before sending a turn.";
        {
            let mut s = state.borrow_mut();
            s.show_llm_key_banner = false;
            let runtime = s.pane_runtime.entry(pane_id).or_default();
            runtime.messages = vec![ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text("Run the release check with Antigravity.")],
            )];
            runtime.turn_error = Some(message.to_string());
        }
        let commands = frame(&mut root, &app, None);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| text == "Agent turn failed"),
            "the transcript names the failed turn: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text.contains("Antigravity CLI `agy` was not found")),
            "the Antigravity install/login reason is drawn: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text == "No API key configured"),
            "an Antigravity failure is not misreported as a missing API key: {texts:?}"
        );
    });
}


/// Build the model catalogue the new type/padding and hover checks use: a
/// direct reasoning provider plus inline Antigravity harness variants.
fn model_hover_catalog() -> Vec<ModelGroup> {
    use goble_harness_types::HarnessModel;
    vec![
        ModelGroup {
            harness: "anthropic".to_string(),
            label: "Anthropic".to_string(),
            models: vec![
                HarnessModel::new("claude-opus-4", "Claude Opus 4").with_thinking(vec![
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                ]),
                HarnessModel::new("claude-sonnet-4", "Claude Sonnet 4").with_thinking(vec![
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                ]),
            ],
        },
        ModelGroup {
            harness: "antigravity".to_string(),
            label: "Antigravity".to_string(),
            models: vec![
                HarnessModel::new("gemini-4-hydrogen", "Gemini 4 Hydrogen")
                    .with_thinking(vec!["medium".to_string(), "high".to_string()])
                    .with_harness_backed(true)
                    .with_teamwork(false),
                HarnessModel::new("claude-sonnet-4-5", "Claude Sonnet 4.5")
                    .with_harness_backed(true)
                    .with_teamwork(false),
            ],
        },
    ]
}

/// Put the window in main-composer or side-panel-Agent mode with one open
/// model tray on the current model and return the pane id that owns it.
fn open_model_tray_case(
    state: &Rc<RefCell<UiState>>,
    side_panel: bool,
) -> u64 {
    let main_pane = state.borrow().active_pane_id;
    let pane_id = if side_panel { SIDE_AGENT_PANE_ID } else { main_pane };
    {
        let mut s = state.borrow_mut();
        s.model_groups = model_hover_catalog();
        s.integrations.clear();
        s.agent_teamwork = false;
        s.selected_model = "claude-sonnet-4".to_string();
        if side_panel {
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.36;
            s.side_tabs = vec![SideTabKind::Agent];
            s.active_side_tab = 0;
            s.ensure_pane_controls();
            s.side_composer_focused = true;
            s.composer_focused = false;
        } else {
            s.right_sidebar_open = false;
            s.composer_focused = true;
            s.side_composer_focused = false;
        }
        let controls = s.pane_controls_mut(pane_id);
        controls.model = "claude-sonnet-4".to_string();
        controls.thinking = "high".to_string();
        let mut tray = controls.model_tray_state.borrow_mut();
        tray.seeded = false;
        *controls.model_tray_open.borrow_mut() = true;
    }
    pane_id
}

/// LR (TODO 2331-2332): the model picker's type is one step up from the old
/// compact sizing (13pt labels, 11pt descriptions) for provider headings,
/// model rows, nested options and footer rows alike, main and side panel both
/// render single-line rows, and narrow windows keep the chain inside the
/// window.
#[test]
fn model_popover_uses_one_step_larger_type_in_main_and_side_panel() {
    in_isolated_menu_thread(|| {
        for (theme_label, theme) in [
            ("dark", Theme::dark()),
            ("light", Theme::light()),
        ] {
            for (context, side_panel, size) in [
                ("main", false, window()),
                ("side", true, window()),
                ("side-narrow", true, vec2f(820.0, 800.0)),
            ] {
                let app = AppContext {
                    theme: theme.clone(),
                    ..AppContext::default()
                };
                let (mut root, state, _desktop, _dir) = seeded(&app);
                let _ = frame_at(&mut root, &app, size, None);
                let pane_id = open_model_tray_case(&state, side_panel);
                let _ = frame_at(&mut root, &app, size, None);
                let commands = frame_at(&mut root, &app, size, None);
                let font_of = |text: &str| -> Option<f32> {
                    commands.iter().find_map(|command| match command {
                        RenderCommand::DrawText {
                            text: drawn,
                            font_size,
                            ..
                        } if drawn == text => Some(*font_size),
                        _ => None,
                    })
                };
                for label in [
                    "Anthropic",
                    "Claude Opus 4",
                    "Claude Sonnet 4",
                    "Agent teamwork",
                    "Add model",
                ] {
                    assert_eq!(
                        font_of(label),
                        Some(13.0),
                        "{theme_label}/{context}: {label:?} uses the 13pt label size: {:?}",
                        drawn_text(&commands)
                    );
                }
                let card = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::FillRect {
                            rect,
                            color,
                            corner_radius,
                        } if *color == app.theme.color(ColorToken::Surface)
                            && (*corner_radius - goble_ui::elements::MODEL_MENU_RADIUS).abs() < 0.01 =>
                        {
                            Some(*rect)
                        }
                        _ => None,
                    })
                    .expect("the model picker card paints");
                assert!(
                    card.width() <= goble_ui::elements::MODEL_MENU_WIDTH + 0.5,
                    "{theme_label}/{context}: card stays compact: {card:?}"
                );
                assert!(
                    card.min_x() >= 0.0
                        && card.min_y() >= 0.0
                        && card.max_x() <= size.x + 0.01
                        && card.max_y() <= size.y + 0.01,
                    "{theme_label}/{context}: card stays inside the window: {card:?} in {size:?}"
                );

                // Hover the reasoning row so the nested Thinking effort flyout
                // is drawn with the same 13pt labels (11pt descriptions).
                let row = top_text_origin(&commands, "Claude Opus 4")
                    .or_else(|| {
                        commands.iter().find_map(|command| match command {
                            RenderCommand::DrawText { origin, text, .. }
                                if text == "Claude Opus 4" =>
                            {
                                Some(*origin)
                            }
                            _ => None,
                        })
                    })
                    .expect("the reasoning model row paints");
                let hover_point = row + vec2f(28.0, 7.0);
                let mut hovered = Vec::new();
                for _ in 0..3 {
                    hovered = frame_at(&mut root, &app, size, Some(hover_point));
                }
                let nested_font = |text: &str| -> Option<f32> {
                    hovered.iter().find_map(|command| match command {
                        RenderCommand::DrawText {
                            text: drawn,
                            font_size,
                            ..
                        } if drawn == text => Some(*font_size),
                        _ => None,
                    })
                };
                for label in ["Thinking effort", "Low", "Medium", "High"] {
                    assert_eq!(
                        nested_font(label),
                        Some(13.0),
                        "{theme_label}/{context}: nested {label:?} uses 13pt: {:?}",
                        drawn_text(&hovered)
                    );
                }
                assert!(
                    state
                        .borrow()
                        .pane_controls(pane_id)
                        .model_tray_state
                        .borrow()
                        .submenu_index
                        .borrow()
                        .is_some(),
                    "{theme_label}/{context}: hovering the reasoning row opens its flyout"
                );
                for surface in app.open_menus.surfaces() {
                    assert!(
                        surface.min_x() >= 0.0
                            && surface.min_y() >= 0.0
                            && surface.max_x() <= size.x + 0.01
                            && surface.max_y() <= size.y + 0.01,
                        "{theme_label}/{context}: nested surface clamps inside the window: {surface:?} in {size:?}"
                    );
                }
                // The footer rows remain single-line and distinct.
                let footer_texts = drawn_text(&hovered);
                assert!(
                    footer_texts.iter().any(|text| text == "Agent teamwork")
                        && footer_texts.iter().any(|text| text == "Add model"),
                    "{theme_label}/{context}: footer stays intact: {footer_texts:?}"
                );
            }
        }
    });
}

/// LS (TODO 2335-2336): hovering a reasoning model row opens Thinking effort
/// beside it without a click or prior selection; moving the pointer straight
/// into the flyout survives the hover-grace window; leaving closes it; picking
/// a level updates the selected model/level immediately; harness variants stay
/// inline and update the composer chip label; works in main and side panel.
#[test]
fn hovering_model_rows_opens_thinking_effort_and_survives_grace_in_main_and_side_panel() {
    in_isolated_menu_thread(|| {
        for (theme_label, theme) in [
            ("dark", Theme::dark()),
            ("light", Theme::light()),
        ] {
            for (context, side_panel, size) in [
                ("main", false, vec2f(1280.0, 900.0)),
                ("side", true, vec2f(1280.0, 900.0)),
            ] {
                let app = AppContext {
                    theme: theme.clone(),
                    ..AppContext::default()
                };
                let (mut root, state, _desktop, _dir) = seeded(&app);
                let _ = frame_at(&mut root, &app, size, None);
                let pane_id = open_model_tray_case(&state, side_panel);
                let _ = frame_at(&mut root, &app, size, None);
                let commands = frame_at(&mut root, &app, size, None);
                let card = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::FillRect {
                            rect,
                            color,
                            corner_radius,
                        } if *color == app.theme.color(ColorToken::Surface)
                            && (*corner_radius - goble_ui::elements::MODEL_MENU_RADIUS).abs() < 0.01 =>
                        {
                            Some(*rect)
                        }
                        _ => None,
                    })
                    .expect("model picker card paints");
                let selected_text = top_text_origin(&commands, "Claude Sonnet 4")
                    .expect("the selected model row paints");
                let selected_y = selected_text.y + 6.0;
                let icon_near = |commands: &[RenderCommand], name: &str, near_y: f32| {
                    commands.iter().find_map(|command| match command {
                        RenderCommand::DrawIcon {
                            name: drawn,
                            origin,
                            size,
                            ..
                        } if drawn == name => {
                            let center = *origin + vec2f(*size / 2.0, *size / 2.0);
                            ((center.y - near_y).abs() < 12.0).then_some(center)
                        }
                        _ => None,
                    })
                };
                let rest_check = icon_near(&commands, "check", selected_y)
                    .expect("the selected row shows a check at rest");
                assert!(
                    icon_near(&commands, "chevron-right", selected_y).is_none(),
                    "{theme_label}/{context}: the selected row shows only its check at rest"
                );

                // One hover frame opens the submenu without selecting the model
                // or needing a click; the pointer can move straight into the
                // side popover on the very next frame.
                let hover_point = selected_text + vec2f(28.0, 7.0);
                let first_hover =
                    frame_at(&mut root, &app, size, Some(hover_point));
                let model_after_hover = state.borrow().pane_controls(pane_id).model.clone();
                let thinking_after_hover = state.borrow().pane_controls(pane_id).thinking.clone();
                assert_eq!(model_after_hover, "claude-sonnet-4");
                assert_eq!(thinking_after_hover, "high");
                assert!(
                    state
                        .borrow()
                        .pane_controls(pane_id)
                        .model_tray_state
                        .borrow()
                        .submenu_index
                        .borrow()
                        .is_some(),
                    "{theme_label}/{context}: hovering opens the Thinking effort flyout without click/selection"
                );
                let hover_chevron = icon_near(&first_hover, "chevron-right", selected_y)
                    .expect("hovering the selected row swaps its check for a chevron");
                assert!(
                    icon_near(&first_hover, "check", selected_y).is_none(),
                    "{theme_label}/{context}: the hovered selected row shows no check beside the chevron"
                );
                assert!(
                    (hover_chevron.x - rest_check.x).abs() < 0.01
                        && (hover_chevron.y - rest_check.y).abs() < 0.01,
                    "{theme_label}/{context}: the chevron shares the check's exact slot"
                );

                // Move the pointer immediately into the side popover's area
                // (beside the parent panel, level with the row).
                let into_side = vec2f(card.max_x() + 20.0, selected_text.y + 7.0);
                let entered = frame_at(&mut root, &app, size, Some(into_side));
                let entered_texts = drawn_text(&entered);
                for label in ["Thinking effort", "Low", "Medium", "High"] {
                    assert!(
                        entered_texts.iter().any(|text| text == label),
                        "{theme_label}/{context}: pointer entering the flyout keeps it open ({label:?}): {entered_texts:?}"
                    );
                }
                assert!(
                    state
                        .borrow()
                        .pane_controls(pane_id)
                        .model_tray_state
                        .borrow()
                        .submenu_index
                        .borrow()
                        .is_some(),
                    "{theme_label}/{context}: entering the side popover does not let hover grace close it"
                );
                std::thread::sleep(SUBMENU_GRACE * 2);
                let settled = frame_at(&mut root, &app, size, Some(into_side));
                assert!(
                    state
                        .borrow()
                        .pane_controls(pane_id)
                        .model_tray_state
                        .borrow()
                        .submenu_index
                        .borrow()
                        .is_some()
                        && drawn_text(&settled)
                            .iter()
                            .any(|text| text == "Thinking effort"),
                    "{theme_label}/{context}: the flyout stays after the grace window while hovered"
                );
                let selected_after = top_text_origin(&settled, "Claude Sonnet 4")
                    .expect("selected row still paints");
                assert!(
                    icon_near(&settled, "chevron-right", selected_after.y + 6.0).is_some()
                        && icon_near(&settled, "check", selected_after.y + 6.0).is_none(),
                    "{theme_label}/{context}: selected row keeps its chevron while the flyout is open"
                );

                // Leaving both menus closes the flyout after the grace window.
                let outside = vec2f(24.0, size.y * 0.5);
                let _ = frame_at(&mut root, &app, size, Some(outside));
                std::thread::sleep(SUBMENU_GRACE * 2);
                let left = frame_at(&mut root, &app, size, Some(outside));
                let debug_state = {
                    let s = state.borrow();
                    let c = s.pane_controls(pane_id);
                    let t = c.model_tray_state.borrow();
                    format!(
                        "sub={:?} keyboard={} hover={:?} open_menu={:?} tray_open={} surfaces={:?} grace={} left_has_flyout={}",
                        *t.submenu_index.borrow(),
                        t.submenu_keyboard.get(),
                        *t.hover_index.borrow(),
                        s.open_menu,
                        *c.model_tray_open.borrow(),
                        app.open_menus.surfaces(),
                        goble_ui::elements::popup_menu::hover_grace_pending(),
                        drawn_text(&left).iter().any(|text| text == "Thinking effort"),
                    )
                };
                assert!(
                    state
                        .borrow()
                        .pane_controls(pane_id)
                        .model_tray_state
                        .borrow()
                        .submenu_index
                        .borrow()
                        .is_none(),
                    "{theme_label}/{context}: leaving closes the nested flyout ({debug_state})"
                );
                assert!(
                    !drawn_text(&left).iter().any(|text| text == "Thinking effort"),
                    "{theme_label}/{context}: the closed flyout stops painting"
                );

                // Hover a different reasoning model row and pick a level from
                // its flyout: both model and level update immediately.
                let commands = frame_at(&mut root, &app, size, None);
                let opus = top_text_origin(&commands, "Claude Opus 4")
                    .expect("Claude Opus 4 row paints");
                let opus_point = opus + vec2f(28.0, 7.0);
                let mut opus_hover = Vec::new();
                for _ in 0..2 {
                    opus_hover = frame_at(&mut root, &app, size, Some(opus_point));
                }
                assert!(
                    drawn_text(&opus_hover)
                        .iter()
                        .any(|text| text == "Thinking effort"),
                    "{theme_label}/{context}: hovering another reasoning row opens its flyout"
                );
                let medium = top_text_origin(&opus_hover, "Medium")
                    .expect("the nested Medium option paints");
                click(&mut root, &app, medium + vec2f(6.0, 6.0));
                let after_pick = frame_at(&mut root, &app, size, None);
                {
                    let s = state.borrow();
                    let controls = s.pane_controls(pane_id);
                    assert_eq!(
                        controls.model, "claude-opus-4",
                        "{theme_label}/{context}: picking a level from a hovered row selects its model"
                    );
                    assert_eq!(
                        controls.thinking, "medium",
                        "{theme_label}/{context}: picking a level updates the current variant immediately"
                    );
                    assert!(
                        !*controls.model_tray_open.borrow(),
                        "{theme_label}/{context}: the pick closes the popover"
                    );
                }
                assert!(
                    drawn_text(&after_pick)
                        .iter()
                        .any(|text| text == "Claude Opus 4"),
                    "{theme_label}/{context}: the composer label updates immediately: {:?}",
                    drawn_text(&after_pick)
                );

                // Reopen, hover an Antigravity inline variant: no extra
                // Thinking effort submenu, and picking High updates the chip
                // variant label immediately.
                {
                    let mut s = state.borrow_mut();
                    let controls = s.pane_controls_mut(pane_id);
                    controls.model = "gemini-4-hydrogen".to_string();
                    controls.thinking = "medium".to_string();
                    *controls.model_tray_open.borrow_mut() = true;
                }
                let reopened = frame_at(&mut root, &app, size, None);
                let mut gemini_rows: Vec<_> = reopened
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawText { origin, text, .. }
                            if text == "Gemini 4 Hydrogen" =>
                        {
                            Some(*origin)
                        }
                        _ => None,
                    })
                    .collect();
                gemini_rows.sort_by(|a, b| a.y.total_cmp(&b.y));
                let variant_row = *gemini_rows.first().expect("harness variant row paints");
                let mut harness_hover = Vec::new();
                for _ in 0..3 {
                    harness_hover = frame_at(
                        &mut root,
                        &app,
                        size,
                        Some(variant_row + vec2f(28.0, 7.0)),
                    );
                }
                let harness_texts = drawn_text(&harness_hover);
                assert!(
                    !harness_texts.iter().any(|text| text == "Thinking effort"),
                    "{theme_label}/{context}: harness variant rows never open a Thinking effort submenu: {harness_texts:?}"
                );
                let high = top_text_origin(&harness_hover, "High")
                    .expect("the High harness variant paints");
                click(&mut root, &app, high + vec2f(5.0, 6.0));
                let after_variant = frame_at(&mut root, &app, size, None);
                {
                    let s = state.borrow();
                    let controls = s.pane_controls(pane_id);
                    assert_eq!(controls.model, "gemini-4-hydrogen");
                    assert_eq!(controls.thinking, "high");
                    assert!(!*controls.model_tray_open.borrow());
                }
                assert!(
                    drawn_text(&after_variant)
                        .iter()
                        .any(|text| text == "Gemini 4 Hydrogen · High"),
                    "{theme_label}/{context}: selecting a harness variant updates the current variant label immediately: {:?}",
                    drawn_text(&after_variant)
                );
            }
        }
    });
}
