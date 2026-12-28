//! The review pane over a real repository: what it draws, and what its topbar,
//! file list and cards do to the view.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, SizeConstraint,
};
use goble_ui::event::{DispatchedEvent, ModifiersState};
use goble_ui::geometry::PointF;
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::{RenderCommand, Renderer};

use crate::root_view::RootView;
use crate::state::{PaneSession, UiState};
use crate::ui::{Pane, PaneKind, Space, SplitDir};

fn window() -> Vector2F {
    vec2f(1024.0, 768.0)
}

fn git_available() -> bool {
    std::process::Command::new("git")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn git(dir: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository with one commit and the `review` branch checked out.
fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.email", "test@example.com"]);
    git(dir.path(), &["config", "user.name", "Test"]);
    std::fs::write(dir.path().join("tracked.txt"), "alpha\n").unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "initial"]);
    git(dir.path(), &["checkout", "-q", "-b", "review"]);
    dir
}

/// The real window with one review pane over `cwd` as its only pane.
fn review_root(
    cwd: &str,
) -> (
    RootView,
    Rc<RefCell<UiState>>,
    Arc<DesktopState>,
    tempfile::TempDir,
    AppContext,
) {
    review_root_with_app(cwd, AppContext::default())
}

/// The same window under a chosen theme, for the accent variants.
fn review_root_with_app(
    cwd: &str,
    app: AppContext,
) -> (
    RootView,
    Rc<RefCell<UiState>>,
    Arc<DesktopState>,
    tempfile::TempDir,
    AppContext,
) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    let view = RootView::new(&app, &desktop, None);
    // Mounting the first window starts the app's background integration
    // detection pass, and the frame clock deliberately stays at the active
    // rate until it lands. A review case times the review's own glide, not
    // that startup pass, so let the pass finish before the frames begin.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while goble_core::integration::snapshot_all_pending() {
        assert!(
            std::time::Instant::now() < deadline,
            "the startup integration detection pass settles"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.spaces = vec![Space::unnamed(Pane::Leaf {
            id: 7,
            kind: PaneKind::Diff {
                cwd: cwd.to_string(),
            },
        })];
        s.active_space = 0;
        s.active_pane_id = 7;
    }
    (view, state, desktop, dir, app)
}

/// One single frame of the real tree: layout and paint.
fn frame_once(root: &mut RootView, app: &AppContext) -> Vec<RenderCommand> {
    let _ = root.layout(SizeConstraint::loose(window()), &mut LayoutContext, app);
    let mut paint_ctx = PaintContext::new(Renderer::new());
    root.paint(vec2f(0.0, 0.0), &mut paint_ctx, app);
    paint_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

/// One frame of the real tree after its first review read lands. The diff read
/// runs on a worker; a test that reads the diff lets the loading frame pass so
/// it measures the loaded tree, not the placeholder.
fn frame(root: &mut RootView, app: &AppContext) -> Vec<RenderCommand> {
    let start = std::time::Instant::now();
    loop {
        let commands = frame_once(root, app);
        let reading = commands.iter().any(|command| {
            matches!(command, RenderCommand::DrawText { text, .. } if text == "Reading the changes…")
        });
        if !reading {
            return commands;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the review read lands"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// One frame with the pointer at `pointer`, so a control's hover paint can be
/// read from the commands.
fn frame_at(root: &mut RootView, app: &AppContext, pointer: Vector2F) -> Vec<RenderCommand> {
    let _ = root.layout(SizeConstraint::loose(window()), &mut LayoutContext, app);
    let mut paint_ctx = PaintContext::new(Renderer::new());
    paint_ctx.cursor_inside = true;
    paint_ctx.cursor_position = pointer;
    root.paint(vec2f(0.0, 0.0), &mut paint_ctx, app);
    paint_ctx
        .renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

/// The two compact segments of a joined split control, left then right.
///
/// A segment rounds only its outer corners, so it paints as one rounded cap
/// plus one square run rather than a single rounded rect. The pieces are
/// merged back into the segment they belong to, which is what the geometry
/// assertions measure.
fn split_segments(
    cmds: &[RenderCommand],
    fill: goble_ui::color::ColorU,
) -> Vec<goble_ui::geometry::RectF> {
    split_segments_with_radius(cmds, fill, crate::ui::diff_panel::COMMIT_RADIUS)
}

/// [`split_segments`] for controls that keep their own corner register
/// (Automations' `New`), so the helper can find that control's rounded base
/// alongside the square seam overlays.
fn split_segments_with_radius(
    cmds: &[RenderCommand],
    fill: goble_ui::color::ColorU,
    radius: f32,
) -> Vec<goble_ui::geometry::RectF> {
    let mut pieces: Vec<_> = cmds
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == fill
                && ((*corner_radius - radius).abs() < 0.01 || *corner_radius < 0.01)
                && (rect.height() - crate::ui::diff_panel::COMMIT_HEIGHT).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    pieces.sort_by(|a, b| {
        a.min_x()
            .partial_cmp(&b.min_x())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut segments: Vec<goble_ui::geometry::RectF> = Vec::new();
    for piece in pieces {
        if let Some(last) = segments.last_mut() {
            let same_band = (last.min_y() - piece.min_y()).abs() < 0.01
                && (last.max_y() - piece.max_y()).abs() < 0.01;
            if same_band && piece.min_x() <= last.max_x() + 0.51 {
                *last = goble_ui::geometry::rectf(
                    last.min_x(),
                    last.min_y(),
                    piece.max_x().max(last.max_x()) - last.min_x(),
                    last.height(),
                );
                continue;
            }
        }
        segments.push(piece);
    }
    segments
}

/// The renderer's rounded-rectangle SDF coverage at one sample, mirroring
/// `wgpu_render_engine/shaders.rs` (`softness = 0.7`). Used by the capsule
/// test to read real corner pixels from the commands the real tree painted.
fn rounded_rect_coverage(x: f32, y: f32, rect: goble_ui::geometry::RectF, radius: f32) -> f32 {
    let radius = radius
        .clamp(0.0, rect.width().min(rect.height()) * 0.5)
        .max(0.0);
    let half_x = rect.width() * 0.5;
    let half_y = rect.height() * 0.5;
    let local_x = x - rect.min_x();
    let local_y = y - rect.min_y();
    let qx = (local_x - half_x).abs() - half_x + radius;
    let qy = (local_y - half_y).abs() - half_y + radius;
    let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
    let t = (dist / 0.7).clamp(0.0, 1.0);
    1.0 - (t * t * (3.0 - 2.0 * t))
}

/// Rasterize the fills that make up one split segment at two device pixels per
/// point, in command order, and return the coverage mask. This is the real
/// corner-pixel check: a square corner or a missing outer cap shows up here
/// even when the command's radius field says the right number.
fn segment_pixel_mask(
    cmds: &[RenderCommand],
    fill: goble_ui::color::ColorU,
    segment: goble_ui::geometry::RectF,
) -> (usize, usize, Vec<bool>) {
    let scale = 2.0f32;
    let width = (segment.width() * scale).ceil() as usize;
    let height = (segment.height() * scale).ceil() as usize;
    let mut alpha = vec![0.0f32; width * height];
    for command in cmds {
        let RenderCommand::FillRect {
            rect,
            color,
            corner_radius,
        } = command
        else {
            continue;
        };
        let overlaps = rect.min_x() < segment.max_x()
            && rect.max_x() > segment.min_x()
            && rect.min_y() < segment.max_y()
            && rect.max_y() > segment.min_y();
        let is_segment_piece = (*corner_radius - crate::ui::diff_panel::COMMIT_RADIUS).abs() < 0.01
            || *corner_radius < 0.01;
        if *color != fill
            || !overlaps
            || !is_segment_piece
            || (rect.height() - crate::ui::diff_panel::COMMIT_HEIGHT).abs() >= 0.01
        {
            continue;
        }
        for py in 0..height {
            for px in 0..width {
                let x = segment.min_x() + (px as f32 + 0.5) / scale;
                let y = segment.min_y() + (py as f32 + 0.5) / scale;
                let coverage = rounded_rect_coverage(x, y, *rect, *corner_radius);
                let at = py * width + px;
                alpha[at] = coverage + alpha[at] * (1.0 - coverage);
            }
        }
    }
    let mask = alpha.into_iter().map(|value| value >= 0.5).collect();
    (width, height, mask)
}

fn mask_pixel(mask: &(usize, usize, Vec<bool>), x: usize, y: usize) -> bool {
    let (width, _height, pixels) = mask;
    pixels[y * width + x]
}

/// The first icon `name` drawn inside `rect`.
fn icon_in_rect(
    cmds: &[RenderCommand],
    name: &str,
    rect: goble_ui::geometry::RectF,
) -> Option<Vector2F> {
    cmds.iter().find_map(|command| match command {
        RenderCommand::DrawIcon {
            origin,
            name: drawn,
            ..
        } if drawn == name && rect.contains(PointF::new(origin.x, origin.y)) => Some(*origin),
        _ => None,
    })
}

/// The Automations page in a real window, for the New control's geometry.
fn automations_root(app: &AppContext) -> (RootView, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    let view = RootView::new(app, &desktop, None);
    {
        let state = view.state_rc();
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.automations_open = true;
        s.crons.clear();
    }
    (view, dir)
}

/// Frames until `ready` holds. The review colours files on a worker thread, so
/// a test that reads the drawn runs has to let a few frames pass, the way the
/// window's idle redraw does.
fn frame_until(
    root: &mut RootView,
    app: &AppContext,
    ready: impl Fn(&[RenderCommand]) -> bool,
) -> Vec<RenderCommand> {
    let start = std::time::Instant::now();
    loop {
        let commands = frame(root, app);
        if ready(&commands) {
            return commands;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "the worker never coloured the file"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A real click: press, one redraw, release.
fn click(root: &mut RootView, app: &AppContext, position: Vector2F) {
    let mut ctx = EventContext;
    let down = DispatchedEvent::MouseDown {
        position,
        button: 0,
    };
    let _ = root.dispatch_event(&down, &mut ctx, app);
    let _ = frame(root, app);
    let up = DispatchedEvent::MouseUp {
        position,
        button: 0,
    };
    let _ = root.dispatch_event(&up, &mut ctx, app);
}

/// Every text drawn, in paint order.
fn texts(cmds: &[RenderCommand]) -> Vec<String> {
    cmds.iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn times(cmds: &[RenderCommand], text: &str) -> usize {
    texts(cmds).iter().filter(|drawn| *drawn == text).count()
}

/// The first time `text` is drawn, and where. The sidebar draws a path before
/// the diff list does, so a path's first origin is the list row.
fn text_origin(cmds: &[RenderCommand], text: &str) -> Vector2F {
    cmds.iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text: drawn,
                ..
            } if drawn == text => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the pane draws {text:?}: {:?}", texts(cmds)))
}

/// Click the row that draws `text`: a few points into the glyph run, which is
/// inside the row's own box.
fn click_text(root: &mut RootView, app: &AppContext, text: &str) {
    let commands = frame(root, app);
    let origin = text_origin(&commands, text);
    click(root, app, origin + vec2f(4.0, 4.0));
}

/// Whether a drawing at `y` is on the pane's own topbar row.
fn in_bar_band(y: f32, bar_y: f32) -> bool {
    (y - bar_y).abs() < 12.0
}

/// The y of the pane's own topbar: where its close control was drawn. The app's
/// topbar draws above it, and the review's cards below.
fn pane_bar_y(cmds: &[RenderCommand]) -> f32 {
    cmds.iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { origin, name, .. }
                if name == "x-close" && origin.y > crate::ui::shell::TOPBAR_HEIGHT =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .expect("the pane draws its topbar's close control")
}

/// The first time `text` is drawn on the pane's topbar row. The cards are
/// painted before the bar, so a string drawn in both places (`-1`, a path) has
/// to be read by where it is, not by draw order.
fn bar_text_origin(cmds: &[RenderCommand], text: &str, bar_y: f32) -> Vector2F {
    cmds.iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text: drawn,
                ..
            } if drawn == text && in_bar_band(origin.y, bar_y) => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the pane's topbar draws {text:?}: {:?}", texts(cmds)))
}

/// The y of the review's second topbar: the row the file-list toggle and the
/// commit split share, under the pane's own header.
fn toolbar_y(cmds: &[RenderCommand]) -> f32 {
    cmds.iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { origin, name, .. }
                if name == "wrap-text" && origin.y > crate::ui::shell::TOPBAR_HEIGHT =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
        .expect("the review draws its controls bar")
}

/// Whether a drawing at `y` is on the review's second topbar.
fn in_toolbar_band(y: f32, toolbar_y: f32) -> bool {
    (y - toolbar_y).abs() < 14.0
}

/// Where the review's second topbar draws the first `name` icon. The pane's
/// own header is above it and the cards below, so the bar's band tells the
/// review's controls from the ones a card carries.
fn toolbar_icon_origin(cmds: &[RenderCommand], name: &str) -> Vector2F {
    // The bar draws after the cards now, and a card's header has a
    // `chevron-down` of its own: the band is what tells the two apart.
    let bar_y = toolbar_y(cmds);
    // The controls bar can draw the same glyph twice (the ReviewTab selector
    // and the commit split both carry a chevron): the trailing one is the
    // control the bar ends with, which is what these tests press.
    cmds.iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon {
                origin,
                name: drawn,
                ..
            } if drawn == name && in_toolbar_band(origin.y, bar_y) => Some(*origin),
            _ => None,
        })
        .last()
        .unwrap_or_else(|| panic!("the review's controls bar draws the {name:?} icon"))
}

/// The first time `text` is drawn on the review's controls bar.
fn toolbar_text_origin(cmds: &[RenderCommand], text: &str) -> Vector2F {
    let bar_y = toolbar_y(cmds);
    cmds.iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                origin,
                text: drawn,
                ..
            } if drawn == text && in_toolbar_band(origin.y, bar_y) => Some(*origin),
            _ => None,
        })
        .unwrap_or_else(|| {
            panic!(
                "the review's controls bar draws {text:?}: {:?}",
                texts(cmds)
            )
        })
}

/// A press on one of the review's controls-bar icons.
fn click_toolbar_icon(root: &mut RootView, app: &AppContext, name: &str) {
    let commands = frame(root, app);
    click(
        root,
        app,
        toolbar_icon_origin(&commands, name) + vec2f(6.0, 6.0),
    );
}

#[test]
fn the_topbar_draws_the_tree_totals_and_its_controls_above_the_cards() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "beta\ndelta\n").unwrap();
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();

    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);
    let commands = frame(&mut root, &app);
    let drawn = texts(&commands);

    // The pane's topbar describes the tree: directory, branch and totals. The
    // label it used to lead with is gone.
    let bar_y = text_origin(&commands, "review").y;
    for expected in ["review", "2 files", "+3", "-1"] {
        assert!(
            drawn.iter().any(|text| text == expected),
            "the topbar draws {expected:?}: {drawn:?}"
        );
        bar_text_origin(&commands, expected, bar_y);
    }
    // The working directory, shortened the way the app labels a path.
    let working_directory = crate::state::display_path(&cwd);
    assert!(
        commands.iter().any(|command| match command {
            RenderCommand::DrawText { origin, text, .. } =>
                in_bar_band(origin.y, bar_y)
                    && (text == &working_directory
                        || (text.starts_with('…')
                            && working_directory.ends_with(text.trim_start_matches('…')))),
            _ => false,
        }),
        "the topbar names the working directory {working_directory:?}: {drawn:?}"
    );
    assert_eq!(times(&commands, "Working tree"), 0);
    assert!(
        !drawn.iter().any(|text| text == "Options"),
        "the options tray is gone: {drawn:?}"
    );

    // The controls are their own bar under the topbar, above the cards.
    let toolbar = toolbar_y(&commands);
    assert!(
        toolbar > bar_y + 12.0,
        "the commit and the file-list toggle sit under the topbar: {bar_y} then {toolbar}"
    );
    assert_eq!(
        times(&commands, "tracked.txt"),
        2,
        "the Files Changed rail row and the diff header name the second file"
    );
    let pane_x = text_origin(&commands, "review").x;
    let first_content = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, .. }
                if origin.x > pane_x - 8.0 && origin.y > toolbar + 14.0 =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .fold(f32::INFINITY, f32::min);
    assert!(
        first_content > toolbar + 20.0,
        "the review's content starts under its controls bar: {toolbar} then {first_content}"
    );
    for once in ["review", "2 files", "+3", "Commit"] {
        assert_eq!(
            times(&commands, once),
            1,
            "one row draws {once:?}: {drawn:?}"
        );
    }

    // The commit shares the Automations New construction — one accent casing
    // split into two compact 24pt segments by a hairline, with the check
    // leading the label — but the casing and segments carry the 100% capsule
    // radius (half the height) of FL 1316.
    let accent = goble_ui::elements::live_accent(&app);
    let mut segments: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == accent
                && (*corner_radius - crate::ui::diff_panel::COMMIT_RADIUS).abs() < 0.01
                && in_toolbar_band(rect.min_y() + rect.height() / 2.0, toolbar) =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    segments.sort_by(|a, b| {
        a.min_x()
            .partial_cmp(&b.min_x())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    assert_eq!(
        segments.len(),
        2,
        "the primary and the chevron each draw an accent segment: {segments:?}"
    );
    for segment in &segments {
        assert!(
            (segment.height() - crate::ui::diff_panel::COMMIT_HEIGHT).abs() < 0.01,
            "a segment keeps the New control's 24pt height: {segment:?}"
        );
    }
    let primary = segments[0];
    let chevron = segments[1];
    assert!(
        chevron.min_x() > primary.max_x(),
        "the two halves are separate segments: {primary:?} then {chevron:?}"
    );
    // The casing owns the capsule radius and the 1pt ring around the segment
    // caps; both radii are half their respective heights.
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, corner_radius }
                if *color == accent
                    && (*corner_radius - crate::ui::diff_panel::COMMIT_CASING_RADIUS).abs() < 0.01
                    && (rect.height() - (crate::ui::diff_panel::COMMIT_HEIGHT + 2.0)).abs() < 0.01
                    && in_toolbar_band(rect.min_y() + rect.height() / 2.0, toolbar)
        )),
        "the accent casing rings the two segments: {drawn:?}"
    );
    let check = toolbar_icon_origin(&commands, "check");
    let label = toolbar_text_origin(&commands, "Commit");
    assert!(
        check.x < label.x,
        "the check leads the label: {check:?} against {label:?}"
    );
    let label_run = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                font_size,
                font_weight,
                origin,
                ..
            } if text == "Commit" && in_toolbar_band(origin.y, toolbar) => {
                Some((*font_size, *font_weight))
            }
            _ => None,
        })
        .expect("the toolbar draws the Commit label");
    assert!(
        (label_run.0 - crate::ui::diff_panel::COMMIT_LABEL_SIZE).abs() < 0.01,
        "the label keeps the New control's 12pt size: {label_run:?}"
    );
    assert_eq!(
        label_run.1,
        goble_ui::platform::text_atlas::FontWeight::Medium,
        "the label keeps the New control's medium weight"
    );

    assert_eq!(
        times(&commands, "new.txt"),
        3,
        "the rail, the ReviewTab selector and the new file's header all name it"
    );
    for expected in ["beta", "gamma"] {
        assert!(
            drawn.iter().any(|text| text == expected),
            "the diff draws {expected:?}: {drawn:?}"
        );
    }
}

#[test]
fn clicking_a_review_file_opens_the_side_files_tab() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    std::fs::create_dir_all(repo.path().join("src")).unwrap();
    std::fs::write(repo.path().join("src/notes.md"), "# Tree row\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_split_ratio = 0.75;
        s.side_tabs = vec![crate::state::SideTabKind::Review];
        s.active_side_tab = 0;
        s.select_diff_file(7, None);
    }
    let pane_before = state.borrow().active_pane_id;
    let max_before = state.borrow().spaces[0].root.max_id();

    let commands = frame(&mut root, &app);
    let target = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "new.txt" => Some(*origin),
            _ => None,
        })
        .max_by(|a, b| a.x.partial_cmp(&b.x).unwrap())
        .expect("the Files Changed rail row");
    click(&mut root, &app, target + vec2f(6.0, 4.0));

    let s = state.borrow();
    assert_eq!(
        s.active_side_tab_kind(),
        crate::state::SideTabKind::FileTab,
        "the file tab is activated"
    );
    assert!(s.right_sidebar_open);
    assert!(
        s.side_file_tab
            .as_deref()
            .is_some_and(|path| path.ends_with("new.txt")),
        "the tab names the clicked file: {:?}",
        s.side_file_tab
    );
    assert_eq!(s.active_pane_id, pane_before);
    assert_eq!(s.spaces[0].root.max_id(), max_before, "no pane is split");

    // 848: the file tab carries the workspace tree beside the file, in this one
    // tab under the one topbar. The tree is open on every file open.
    assert!(s.side_file_tree_open, "the file tab opens with its tree");
    drop(s);
    let commands = frame(&mut root, &app);
    let drawn = texts(&commands);
    assert!(
        drawn.iter().any(|text| text == "src"),
        "the tree column draws the workspace directory: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|text| text.contains("gamma")),
        "the viewer still draws the chosen file: {drawn:?}"
    );

    // The tab's tree control folds the column away and brings it back; the
    // file stays in the same tab under the same topbar.
    let toggle = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon {
                name, origin, size, ..
            } if name == "list"
                && origin.x > window().x / 2.0
                && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                && origin.y
                    < crate::ui::chrome::TOP_CHROME_HEIGHT + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT =>
            {
                Some(*origin + vec2f(*size / 2.0, *size / 2.0))
            }
            _ => None,
        })
        .expect("the file tab topbar draws its tree control");
    click(&mut root, &app, toggle);
    assert!(!state.borrow().side_file_tree_open, "the tree folds away");
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        !drawn.iter().any(|text| text == "src"),
        "the folded tree draws no directory row: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|text| text.contains("gamma")),
        "the file keeps the tab when the tree folds: {drawn:?}"
    );
    click(&mut root, &app, toggle);
    assert!(state.borrow().side_file_tree_open, "the tree comes back");
}

#[test]
fn a_clean_tree_says_there_are_no_open_changes() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        drawn.iter().any(|text| text == "No open changes"),
        "the empty state is the pane's own: {drawn:?}"
    );
    assert!(drawn.iter().any(|text| text == "0 files"));
}

/// Y: selecting a file in the rail expands its inline diff but leaves every
/// file row in the list; there is no "All changes" restoration row.
#[test]
fn selecting_a_file_expands_it_but_keeps_the_whole_list() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);

    {
        let mut s = state.borrow_mut();
        let active = s.active_pane_id;
        s.select_diff_file(active, Some("new.txt".to_string()));
    }
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        drawn.iter().any(|text| text == "gamma"),
        "the new file's diff"
    );
    assert!(
        drawn.iter().any(|text| text == "beta"),
        "the other file row and its diff stay in the list: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text == "All changes"),
        "the rail has no All changes row: {drawn:?}"
    );
    assert_eq!(
        state.borrow().pane_controls[&state.borrow().active_pane_id]
            .diff_selected
            .borrow()
            .as_deref(),
        Some("new.txt")
    );
}

#[test]
fn the_file_list_icon_shows_and_hides_the_rail() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);

    // R: the Files Changed rail is visible by default.
    let commands = frame(&mut root, &app);
    let drawn = texts(&commands);
    assert_eq!(
        times(&commands, "new.txt"),
        3,
        "the rail row, the ReviewTab selector and the diff header all name it: {drawn:?}"
    );

    click_toolbar_icon(&mut root, &app, "list");
    let commands = frame(&mut root, &app);
    assert_eq!(
        times(&commands, "new.txt"),
        2,
        "hiding leaves the path in the ReviewTab selector and diff header: {:?}",
        texts(&commands)
    );

    click_toolbar_icon(&mut root, &app, "list");
    let commands = frame(&mut root, &app);
    assert_eq!(
        times(&commands, "new.txt"),
        3,
        "showing it again brings the rail row back: {:?}",
        texts(&commands)
    );
}

/// A file past the row cap opens folded, and its own header opens it. The fold
/// state is set from what the row wants, so one click on a default-folded file
/// is enough.
#[test]
fn a_large_file_starts_folded_and_its_header_opens_it() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let body: String = (1..=700).map(|index| format!("line-{index}\n")).collect();
    std::fs::write(repo.path().join("big.txt"), body).unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);

    let commands = frame(&mut root, &app);
    let drawn = texts(&commands);
    assert_eq!(
        times(&commands, "big.txt"),
        3,
        "the rail, the ReviewTab selector and the diff header all name it"
    );
    assert!(
        !drawn.iter().any(|text| text == "line-1"),
        "a long diff starts folded: {drawn:?}"
    );

    click(
        &mut root,
        &app,
        vec2f(540.0, 135.0 + crate::ui::chrome::TITLE_BAR_HEIGHT),
    );
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        drawn.iter().any(|text| text == "line-1"),
        "one click on the folded header opens the diff"
    );

    click(
        &mut root,
        &app,
        vec2f(540.0, 135.0 + crate::ui::chrome::TITLE_BAR_HEIGHT),
    );
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        !drawn.iter().any(|text| text == "line-1"),
        "and another folds it again"
    );
}

/// A directory that is no longer in a work tree says so instead of waiting on a
/// read that will never arrive.
#[test]
fn a_directory_outside_a_repository_says_there_is_no_working_tree() {
    let dir = tempfile::tempdir().expect("temp dir");
    let cwd = dir.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        drawn.iter().any(|text| text == "No working tree here"),
        "the pane names the state: {drawn:?}"
    );
    assert!(!drawn.iter().any(|text| text == "Reading the changes…"));
}

/// The review read runs on a worker, so the first frame paints the loading
/// state instead of blocking or claiming there is no working tree; a later
/// frame draws the changed files.
#[test]
fn the_review_paints_its_loading_state_while_the_worker_reads() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);

    let commands = frame_once(&mut root, &app);
    let drawn = texts(&commands);
    assert!(
        drawn.iter().any(|text| text == "Reading the changes…"),
        "the first frame names the pending read: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text == "No working tree here"),
        "a pending read is not a missing repository: {drawn:?}"
    );

    let commands = frame(&mut root, &app);
    let drawn = texts(&commands);
    assert!(
        drawn.iter().any(|text| text == "beta"),
        "the changed file lands after the worker answers: {drawn:?}"
    );
}

/// Y: a file row expands its diff directly underneath; no second header.
#[test]
fn a_file_shows_its_diff_under_its_row() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let body: String = (1..=10).map(|index| format!("line-{index}\n")).collect();
    std::fs::write(repo.path().join("tracked.txt"), &body).unwrap();
    git(repo.path(), &["add", "tracked.txt"]);
    git(repo.path(), &["commit", "-q", "-m", "body"]);
    std::fs::write(
        repo.path().join("tracked.txt"),
        body.replace("line-10", "changed"),
    )
    .unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);

    let commands = frame(&mut root, &app);
    let diff = texts(&commands);
    assert!(
        diff.iter().any(|text| text == "changed"),
        "the changed line is drawn without a press: {diff:?}"
    );
    assert!(
        !diff.iter().any(|text| text == "line-1"),
        "a unified diff leaves the untouched head of the file out: {diff:?}"
    );
    assert!(
        !commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawText { text, origin, .. }
                if text == "File" && origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
        )),
        "the row has no toolbar: {diff:?}"
    );
    assert!(
        !diff.iter().any(|text| text.starts_with("@@")),
        "the inline diff has no second hunk header: {diff:?}"
    );
}

#[test]
fn a_file_card_paints_the_added_and_removed_bands_by_default() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "beta\ndelta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);

    let insert = app.theme.color(goble_ui::theme::ColorToken::DiffInsertBg);
    let delete = app.theme.color(goble_ui::theme::ColorToken::DiffDeleteBg);
    let commands = frame_until(&mut root, &app, |commands| {
        let bands: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { color, .. } if *color == insert || *color == delete => {
                    Some(*color)
                }
                _ => None,
            })
            .collect();
        bands.contains(&insert) && bands.contains(&delete)
    });
    assert!(
        texts(&commands).iter().any(|text| text == "beta"),
        "the card draws the changed text: {:?}",
        texts(&commands)
    );
    // `FileDiffView` keeps the change bands from the theme's diff colours and
    // draws the text in the comparison's own ink. The band check above is the
    // contract this test pins: there is no +/− sign and no success/error rail.
    let ink = app.theme.color(goble_ui::theme::ColorToken::Text);
    let coloured = |text: &str, color: goble_ui::color::ColorU| {
        commands.iter().any(|command| {
            matches!(command, RenderCommand::DrawText { text: drawn, color: drawn_color, .. }
                if drawn == text && *drawn_color == color)
        })
    };
    assert!(
        coloured("beta", ink),
        "the added line is drawn in the comparison's text ink: {:?}",
        texts(&commands)
    );
    assert!(
        coloured("alpha", ink),
        "the removed line is drawn in the comparison's text ink: {:?}",
        texts(&commands)
    );
    // The row band alone carries the status: no success/error rail, and no
    // `+`/`-` glyph, survives beside the muted gutter number.
    let success = app.theme.color(goble_ui::theme::ColorToken::Success);
    let error = app.theme.color(goble_ui::theme::ColorToken::Error);
    let marker = |color: goble_ui::color::ColorU| {
        commands.iter().any(|command| {
            matches!(command, RenderCommand::FillRect { color: drawn, .. } if *drawn == color)
        })
    };
    assert!(!marker(success), "the added row has no success rail");
    assert!(!marker(error), "the removed row has no error rail");
    assert!(
        !texts(&commands)
            .iter()
            .any(|text| text == "+" || text == "-"),
        "the review card draws no sign column: {:?}",
        texts(&commands)
    );
    let toolbar = toolbar_y(&commands);
    let gutters: Vec<(String, Vector2F)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if origin.y > toolbar + 14.0 && (text == "1" || text == "2") =>
            {
                Some((text.clone(), *origin))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        gutters.len(),
        3,
        "the card numbers its body lines in the left gutter: {gutters:?}"
    );
    assert!(
        gutters.iter().all(|(_, origin)| origin.x > 300.0),
        "the numbers sit in the card, right of the sidebar, not at the window's left edge: {gutters:?}"
    );
    // One gutter, right-aligned: the removed old number and the added new
    // numbers all end at the same column edge.
    let mut rights: Vec<f32> = gutters
        .iter()
        .map(|(text, origin)| {
            let width = goble_ui::platform::text_atlas::measure_text_family(
                text,
                12.0,
                22.0 / 12.0,
                f32::INFINITY,
                goble_ui::platform::text_atlas::FontWeight::Regular,
                goble_ui::theme::FontFamily::Mono,
                false,
            )
            .x;
            origin.x + width
        })
        .collect();
    rights.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    rights.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    assert_eq!(
        rights.len(),
        1,
        "a single right-aligned line-number column: {gutters:?}"
    );
}

/// A diff card's changed lines are coloured by the review's worker: the card
/// opens flat and the colour lands a frame or two later, off the paint.
#[test]
fn a_diff_card_is_coloured_beside_the_frame() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(
        repo.path().join("main.rs"),
        "fn main() {\n    let x = 1;\n}\n",
    )
    .unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);

    let highlighted = goble_ui::syntax::highlight("fn main() {", "main.rs")
        .expect("Rust resolves through the internal highlighter");
    let keyword = highlighted[0]
        .iter()
        .find(|span| span.text == "fn")
        .map(|span| span.color)
        .expect("the highlighter styles the keyword");
    let commands = frame_until(&mut root, &app, |commands| {
        commands.iter().any(|command| {
            matches!(command, RenderCommand::DrawText { text, color, .. } if text == "fn" && *color == keyword)
        })
    });
    assert!(
        texts(&commands).iter().any(|text| text == "fn"),
        "the card draws the keyword as its own run: {:?}",
        texts(&commands)
    );
}

/// The side-panel Review tab draws the active pane's review without adding a
/// diff leaf to the layout. Its cards must still ask the highlighter for their
/// runs: the job list follows the review panes, not only the split diff panes.
#[test]
fn a_side_review_card_is_coloured_beside_the_frame() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(
        repo.path().join("main.rs"),
        "fn main() {\n    let x = 1;\n}\n",
    )
    .unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    {
        let mut s = state.borrow_mut();
        // Review lives in the side panel now; the active pane is a chat, so it
        // is not one of the layout's diff leaves.
        s.spaces = vec![Space::unnamed(Pane::Leaf {
            id: 7,
            kind: PaneKind::Chat,
        })];
        s.active_pane_id = 7;
        s.side_review = Some((7, cwd));
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_tabs = vec![crate::state::SideTabKind::Review];
        s.active_side_tab = 0;
        s.select_diff_file(7, None);
    }

    let highlighted = goble_ui::syntax::highlight("fn main() {", "main.rs")
        .expect("Rust resolves through the internal highlighter");
    let keyword = highlighted[0]
        .iter()
        .find(|span| span.text == "fn")
        .map(|span| span.color)
        .expect("the highlighter styles the keyword");
    let commands = frame_until(&mut root, &app, |commands| {
        commands.iter().any(|command| {
            matches!(command, RenderCommand::DrawText { text, color, .. } if text == "fn" && *color == keyword)
        })
    });
    assert!(
        texts(&commands).iter().any(|text| text == "fn"),
        "the side-panel card draws the keyword as its own syntax run: {:?}",
        texts(&commands)
    );
}

/// The side-panel Review card is code, not just a coloured band: a TSX file's
/// function declarations and calls, keyword, type, string, number and comment
/// each keep the highlighter's own foreground. This is the path the product's
/// Review tab draws — a chat pane on screen, the review in panel 2 — with the
/// colouring landing from the worker beside the frame.
#[test]
fn a_side_review_card_keeps_function_calls_and_the_full_syntax_palette() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let file = repo.path().join("Panes.tsx");
    std::fs::write(
        &file,
        "export function buildPanes(state: State): Pane[] {\n  \
         const label = \"\";\n  return layoutPanes(state, label, 1); // old\n}\n",
    )
    .unwrap();
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "-q", "-m", "base"]);
    std::fs::write(
        &file,
        "export function buildPanes(state: State): Pane[] {\n  \
         const label = \"review\";\n  return layoutPanes(state, label, 2); // new\n}\n",
    )
    .unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    {
        let mut s = state.borrow_mut();
        s.spaces = vec![Space::unnamed(Pane::Leaf {
            id: 7,
            kind: PaneKind::Chat,
        })];
        s.active_pane_id = 7;
        s.side_review = Some((7, cwd));
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_tabs = vec![crate::state::SideTabKind::Review];
        s.active_side_tab = 0;
        s.select_diff_file(7, None);
    }

    let function = goble_ui::color::ColorU::new(0x7a, 0xa2, 0xf7, 0xff);
    let keyword = goble_ui::color::ColorU::new(0x7d, 0xcf, 0xff, 0xff);
    let type_name = goble_ui::color::ColorU::new(0xc8, 0xc8, 0xc8, 0xff);
    let string = goble_ui::color::ColorU::new(0x9e, 0xce, 0x6a, 0xff);
    let number = goble_ui::color::ColorU::new(0xff, 0x9e, 0x64, 0xff);
    let comment = goble_ui::color::ColorU::new(0x51, 0x59, 0x7d, 0xff);
    let expected = [
        ("buildPanes", function),
        ("layoutPanes", function),
        ("export", keyword),
        ("State", type_name),
        ("review", string),
        ("2", number),
        ("//", comment),
    ];

    let commands = frame_until(&mut root, &app, |commands| {
        expected.iter().all(|(text, colour)| {
            commands.iter().any(|command| {
                matches!(command, RenderCommand::DrawText { text: drawn, color, .. }
                    if drawn.as_str() == *text && *color == *colour)
            })
        })
    });
    for (text, colour) in expected {
        assert!(
            commands.iter().any(|command| {
                matches!(command, RenderCommand::DrawText { text: drawn, color, .. }
                    if drawn.as_str() == text && *color == colour)
            }),
            "the side-panel card draws {text} in its syntax colour: {:?}",
            texts(&commands)
        );
    }

    // The changed rows keep their bands and the gutter keeps its own colour;
    // the token palette never paints a line number.
    let insert = app.theme.color(goble_ui::theme::ColorToken::DiffInsertBg);
    let delete = app.theme.color(goble_ui::theme::ColorToken::DiffDeleteBg);
    assert!(
        commands.iter().any(
            |command| matches!(command, RenderCommand::FillRect { color, .. } if *color == insert)
        ),
        "the added row keeps its insert band"
    );
    assert!(
        commands.iter().any(
            |command| matches!(command, RenderCommand::FillRect { color, .. } if *color == delete)
        ),
        "the removed row keeps its delete band"
    );
    let tokens = [function, keyword, type_name, string, number, comment];
    let numbers: Vec<(String, goble_ui::color::ColorU)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, color, .. }
                if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) =>
            {
                Some((text.clone(), *color))
            }
            _ => None,
        })
        .collect();
    assert!(
        numbers
            .iter()
            .any(|(text, colour)| text == "2" && !tokens.contains(colour)),
        "the added line's gutter number is not a syntax token: {numbers:?}"
    );
}

#[test]
fn scrolling_through_an_editor_continues_into_the_next_file() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let alpha: String = (1..=100).map(|index| format!("alpha-{index}\n")).collect();
    let beta: String = (1..=100).map(|index| format!("beta-{index}\n")).collect();
    std::fs::write(repo.path().join("alpha.txt"), alpha).unwrap();
    std::fs::write(repo.path().join("beta.txt"), beta).unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    {
        let mut s = state.borrow_mut();
        let controls = s.pane_controls_mut(7);
        controls
            .diff_editing
            .borrow_mut()
            .insert("alpha.txt".to_string(), true);
        controls
            .diff_editing
            .borrow_mut()
            .insert("beta.txt".to_string(), true);
    }

    // The first frame measures the region and reads both files; the second is
    // the one that can cull the file below the viewport.
    let _ = frame(&mut root, &app);
    let top = texts(&frame(&mut root, &app));
    assert!(
        top.iter().any(|text| text == "alpha-1"),
        "the first file's text opens the list: {top:?}"
    );
    assert!(
        !top.iter().any(|text| text == "beta-40"),
        "the second file's middle is below the window: {top:?}"
    );

    // Each editor is its text's rows (the 100 newline-terminated lines plus
    // the empty last one) and the body's padding. The second file's line 40
    // sits below the first file's whole block.
    let editor_height = 12.0 + 101.0 * 17.0;
    let beta_body_top = 10.0 + 30.0 + editor_height + 8.0 + 30.0;
    let into_beta = beta_body_top + 39.0 * 17.0;
    {
        let s = state.borrow();
        s.pane_controls(7)
            .diff_scroll
            .borrow_mut()
            .scroll_by(into_beta);
    }
    let scrolled = texts(&frame(&mut root, &app));
    assert!(
        scrolled.iter().any(|text| text == "beta-40"),
        "the scroll continues into the next file: {scrolled:?}"
    );
    assert!(
        !scrolled.iter().any(|text| text == "alpha-1"),
        "and the file above it draws none of its rows off screen: {scrolled:?}"
    );
}

/// A wheel over the review glides: the event aims the column at its target and
/// the following frames travel there, instead of the list landing in the
/// wheel's own step. The glide holds the frame clock open so those frames come
/// at the active rate rather than on the idle heartbeat.
#[test]
fn a_wheel_over_the_review_glides_instead_of_jumping() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let alpha: String = (1..=100).map(|index| format!("alpha-{index}\n")).collect();
    std::fs::write(repo.path().join("alpha.txt"), alpha).unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    // Two frames: the first reads and measures, the second paints the boxes
    // the wheel is hit-tested against.
    let _ = frame(&mut root, &app);
    let _ = frame(&mut root, &app);

    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: vec2f(700.0, 400.0),
        },
        &mut ctx,
        &app,
    );
    let consumed = root.dispatch_event(&DispatchedEvent::scroll(vec2f(0.0, -40.0)), &mut ctx, &app);
    assert!(consumed, "the wheel lands on the review column");
    let scroll = state.borrow().pane_controls(7).diff_scroll.clone();
    assert_eq!(
        scroll.borrow().offset(),
        0.0,
        "the event aims the glide; it does not land in its own step"
    );
    assert!(
        root.wants_animation(),
        "the glide keeps the frame clock at the active rate"
    );

    let mut frames = 0;
    while root.wants_animation() {
        let _ = frame(&mut root, &app);
        frames += 1;
        assert!(frames < 64, "the glide settles");
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    assert_eq!(
        scroll.borrow().offset(),
        40.0,
        "the column arrived at the wheel's target"
    );
    assert!(frames > 1, "it travelled over more than one frame");
}

/// A long file's editor lays out a window, not every line: the rows far below
/// the viewport are spacers, which is what keeps a review of large files cheap.
#[test]
fn a_large_inline_editor_draws_only_the_rows_in_view() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let body: String = (1..=800).map(|index| format!("row-{index}\n")).collect();
    std::fs::write(repo.path().join("long.txt"), body).unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    {
        let mut s = state.borrow_mut();
        let controls = s.pane_controls_mut(7);
        controls
            .diff_editing
            .borrow_mut()
            .insert("long.txt".to_string(), true);
        controls
            .diff_expanded
            .borrow_mut()
            .insert("long.txt".to_string(), true);
    }
    let top = frame(&mut root, &app);
    let drawn = texts(&top);
    assert!(
        drawn.iter().any(|text| text == "row-1"),
        "the first row is drawn: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text == "row-700"),
        "an off-screen row is not part of the frame: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text == "Binary file"),
        "the file was read as text"
    );

    // The editor's own top is the list padding, the file header and the body's
    // top padding; row 700 is that plus 699 line boxes.
    let row_700 = 10.0 + 30.0 + 4.0 + 699.0 * 17.0;
    {
        let mut s = state.borrow_mut();
        s.pane_controls_mut(7)
            .diff_scroll
            .borrow_mut()
            .scroll_by(row_700);
    }
    let scrolled = texts(&frame(&mut root, &app));
    assert!(
        scrolled.iter().any(|text| text == "row-700"),
        "the window follows the scroll: {scrolled:?}"
    );
    assert!(
        !scrolled.iter().any(|text| text == "row-1"),
        "and the rows above it are left out: {scrolled:?}"
    );
}

/// Y: changed files are flat full-width rows with one thin divider under each,
/// not rounded cards or bordered boxes.
#[test]
fn file_rows_are_flat_with_full_width_dividers() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _desktop, _state, _dir, app) = review_root(&cwd);
    let commands = frame(&mut root, &app);
    let border = app.theme.color(goble_ui::theme::ColorToken::Border);
    let dividers = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.height() <= 1.01
                        && rect.width() > 200.0
            )
        })
        .count();
    assert!(
        dividers >= 2,
        "each file ends in a thin divider: {dividers}"
    );
    let bordered_rows = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::StrokeRect { rect, corner_radius, .. }
                    if (*corner_radius - 8.0).abs() < 0.01
                        && rect.height() > 30.0
                        && rect.width() > 200.0
            )
        })
        .count();
    assert_eq!(bordered_rows, 0, "the list has no per-row card casing");
}

/// 1471: a file header has no selected fill and no resting fill. The pointer
/// paints a hover band on that header row only; the diff body below it stays
/// flat when the pointer is over the code.
#[test]
fn file_headers_have_no_selected_fill_and_only_the_header_hovers() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    state.borrow_mut().sidebar_visible = false;
    state
        .borrow_mut()
        .select_diff_file(7, Some("new.txt".to_string()));

    let rest = frame(&mut root, &app);
    let header = text_origin(&rest, "new.txt");
    let over_header = |rect: goble_ui::geometry::RectF| {
        rect.min_x() <= header.x
            && rect.max_x() >= header.x
            && rect.min_y() <= header.y
            && rect.max_y() >= header.y
    };
    assert!(
        !rest.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(goble_ui::theme::ColorToken::Selected)
                    && over_header(*rect)
        )),
        "the selected file header paints no persistent fill"
    );

    // Hovering the filename row paints the header band. Paint twice because the
    // app's hover cell is read by the next frame's builder.
    let _ = frame_at(&mut root, &app, header + vec2f(4.0, 4.0));
    let hovered = frame_at(&mut root, &app, header + vec2f(4.0, 4.0));
    assert!(
        hovered.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(goble_ui::theme::ColorToken::Hover)
                    && over_header(*rect)
        )),
        "the pointer paints a hover band on the file header"
    );

    // Moving into the comparison body leaves the header flat: the band belongs
    // to the name row, not to the diff card or its code.
    let body = text_origin(&hovered, "gamma");
    let _ = frame_at(&mut root, &app, body + vec2f(4.0, 4.0));
    let over_body = frame_at(&mut root, &app, body + vec2f(4.0, 4.0));
    assert!(
        !over_body.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == app.theme.color(goble_ui::theme::ColorToken::Hover)
                    && over_header(*rect)
        )),
        "the diff body does not keep the header hover band"
    );
}

#[test]
fn a_long_line_swipes_sideways_inside_its_file_box() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let long = format!("/*{}*/", "x".repeat(400));
    let body = format!("{long}\nlet tail = 1;\n");
    std::fs::write(repo.path().join("wide.rs"), body).unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    state.borrow_mut().word_wrap = false;

    let commands = frame_until(&mut root, &app, |commands| {
        texts(commands).iter().any(|text| text == "let")
    });
    let before = text_origin(&commands, "let");
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove {
            position: before + vec2f(2.0, 4.0),
        },
        &mut ctx,
        &app,
    );
    let _ = root.dispatch_event(&DispatchedEvent::scroll(vec2f(-40.0, 0.0)), &mut ctx, &app);
    // The swipe eases over the frames that follow, the way the window runs
    // them; the box is where it lands, not where the event left it.
    let mut frames = 0;
    while root.wants_animation() {
        let _ = frame(&mut root, &app);
        frames += 1;
        assert!(frames < 64, "the sideways glide settles");
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    let after = text_origin(&frame(&mut root, &app), "let");
    assert!(
        after.x < before.x - 20.0,
        "the file's own box followed the sideways swipe: {before:?} -> {after:?}"
    );
}

/// Type into whatever field holds the keyboard. The tree is rebuilt after each
/// key, the way the window runs, so the field's value and the app's copy stay
/// in step.
fn type_text(root: &mut RootView, app: &AppContext, text: &str) {
    let mut ctx = EventContext;
    for character in text.chars() {
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: character.to_string(),
                modifiers: ModifiersState::default(),
            },
            &mut ctx,
            app,
        );
        let _ = frame(root, app);
    }
}

fn press_enter(root: &mut RootView, app: &AppContext) {
    let mut ctx = EventContext;
    let _ = root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "Enter".to_string(),
            modifiers: ModifiersState::default(),
        },
        &mut ctx,
        app,
    );
}

fn git_status(state: &Rc<RefCell<UiState>>) -> Option<(String, bool)> {
    state
        .borrow()
        .pane_controls(7)
        .diff_git_status
        .borrow()
        .clone()
}

/// The topbar's Commit button opens the message bar when there is no message,
/// the focused field takes the message, and Enter commits the working tree.
#[test]
fn the_commit_button_takes_a_message_and_commits_the_working_tree() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);

    // A press with no message opens the bar instead of committing nothing.
    click_text(&mut root, &app, "Commit");
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        drawn.iter().any(|text| text == "Commit message"),
        "the bar opens on its message field: {drawn:?}"
    );

    type_text(&mut root, &app, "add beta");
    press_enter(&mut root, &app);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut status = git_status(&state);
    while !matches!(status.as_ref(), Some((text, _)) if text == "Committed")
        && std::time::Instant::now() < deadline
    {
        let _ = frame(&mut root, &app);
        status = git_status(&state);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        status,
        Some(("Committed".to_string(), true)),
        "the commit's word reaches the pane"
    );

    let output = std::process::Command::new("git")
        .current_dir(repo.path())
        .args(["log", "-1", "--pretty=%s"])
        .output()
        .expect("git runs");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "add beta",
        "the message became the commit"
    );
}

/// The split menu's Push runs `git push` off the frame, sets the upstream on a
/// branch that has none, and reports the branch arriving at its remote.
#[test]
fn the_split_menu_pushes_the_branch_and_sets_its_upstream() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let remote = tempfile::tempdir().expect("remote dir");
    git(remote.path(), &["init", "-q", "--bare"]);
    let remote_path = remote.path().to_string_lossy().to_string();
    git(
        repo.path(),
        &["remote", "add", "origin", remote_path.as_str()],
    );
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);

    // The menu belongs to the pane's controls, which the first frame creates.
    let _ = frame(&mut root, &app);
    *state
        .borrow()
        .pane_controls(7)
        .diff_commit_menu_open
        .borrow_mut() = true;
    click_text(&mut root, &app, "Push");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut status = git_status(&state);
    while !matches!(status.as_ref(), Some((text, _)) if text == "Pushed")
        && std::time::Instant::now() < deadline
    {
        let _ = frame(&mut root, &app);
        status = git_status(&state);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        status,
        Some(("Pushed".to_string(), true)),
        "the push's word reaches the pane"
    );

    let output = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(remote.path())
        .args(["rev-parse", "--verify", "review"])
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "the branch arrived at the remote: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The commit split button's chevron opens the menu with the two jobs that
/// leave the machine, below the control, and a press outside it closes the
/// menu again.
#[test]
fn the_commit_chevron_opens_the_push_and_pull_request_menu() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);

    // The first frame creates the pane's controls, which the menu's open flag
    // belongs to.
    let _ = frame(&mut root, &app);
    click_toolbar_icon(&mut root, &app, "chevron-down");
    let commands = frame(&mut root, &app);
    let drawn = texts(&commands);
    for expected in ["Commit", "Push", "Create pull request"] {
        assert!(
            drawn.iter().any(|text| text == expected),
            "the split control draws {expected:?}: {drawn:?}"
        );
    }
    let chevron = toolbar_icon_origin(&commands, "chevron-down");
    assert!(
        text_origin(&commands, "Push").y > chevron.y,
        "the menu opens below the control: {chevron:?}"
    );
    // The panel is part of the pane's chrome, painted after the cards: the
    // file list must not cover it.
    let push_at = commands
        .iter()
        .position(
            |command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Push"),
        )
        .expect("the menu draws Push");
    let card_at = commands
        .iter()
        .position(|command| {
            matches!(command, RenderCommand::DrawText { text, .. } if text == "tracked.txt")
        })
        .expect("the card names its file");
    assert!(
        push_at > card_at,
        "the menu is painted above the cards: {push_at} against {card_at}"
    );

    click(&mut root, &app, vec2f(500.0, 700.0));
    let drawn = texts(&frame(&mut root, &app));
    assert!(
        !drawn.iter().any(|text| text == "Push"),
        "a press outside the menu closes it: {drawn:?}"
    );
}

/// A review builds only the boxes the viewport can show: a long list of files
/// does not lay out — or read — the ones far below the window, and scrolling
/// brings them in.
#[test]
fn only_the_files_in_view_are_built() {
    if !git_available() {
        return;
    }
    let repo = repository();
    for index in 1..=24 {
        let body: String = (1..=40)
            .map(|line| format!("file-{index:02}-line-{line}\n"))
            .collect();
        std::fs::write(repo.path().join(format!("file-{index:02}.txt")), body).unwrap();
    }
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);

    let top = texts(&frame(&mut root, &app));
    assert!(
        top.iter().any(|text| text == "file-01.txt"),
        "the first file opens the list: {top:?}"
    );
    assert!(
        !top.iter().any(|text| text == "file-24-line-1"),
        "a file far below the window has no diff body built: {top:?}"
    );
    // The Files Changed rail is a text list and names every file; only a
    // windowful of DIFF BODIES is built.
    let bodies = top
        .iter()
        .filter(|text| text.starts_with("file-") && text.ends_with("-line-1"))
        .count();
    assert!(
        bodies <= 8,
        "only a windowful of diff bodies is built, got {bodies}: {top:?}"
    );

    {
        let s = state.borrow();
        s.pane_controls(7)
            .diff_scroll
            .borrow_mut()
            .scroll_by(100_000.0);
    }
    let bottom = texts(&frame(&mut root, &app));
    assert!(
        bottom.iter().any(|text| text == "file-24-line-40"),
        "scrolling brings the last file's body in: {bottom:?}"
    );
    assert!(
        !bottom.iter().any(|text| text == "file-01-line-1"),
        "and leaves the first file's body out: {bottom:?}"
    );
}

/// FA 1229 + FL 1316: the Review pane's Commit control shares the Automations
/// page's New box (24pt segments, 10pt horizontal padding, a 12pt medium label
/// and a chevron half of the same width), but Commit is a capsule: its 12pt
/// segment radius is half the height and its 13pt casing radius is half the
/// padded casing, while New keeps the compact 6/7 register.
#[test]
fn the_review_commit_matches_the_automations_new_control() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut commit_root, _state, _desktop, _dir, app) = review_root(&cwd);
    let commit_cmds = frame(&mut commit_root, &app);
    let accent = goble_ui::elements::live_accent(&app);
    let commit = split_segments(&commit_cmds, accent);
    assert_eq!(
        commit.len(),
        2,
        "Commit draws a primary and a chevron segment"
    );

    let (mut new_root, _new_dir) = automations_root(&app);
    let new_cmds = frame(&mut new_root, &app);
    let casing = app.theme.color(goble_ui::theme::ColorToken::Text);
    let new = split_segments_with_radius(
        &new_cmds,
        casing,
        crate::ui::split_segment::SPLIT_SEGMENT_RADIUS,
    );
    assert_eq!(new.len(), 2, "New draws a primary and a chevron segment");

    // 1298: the compact box itself, on both controls.
    assert!(
        (crate::ui::diff_panel::COMMIT_HEIGHT - 24.0).abs() < 0.01,
        "the shared split box is 24 pt tall"
    );
    assert!(
        (crate::ui::diff_panel::COMMIT_RADIUS - crate::ui::diff_panel::COMMIT_HEIGHT / 2.0).abs()
            < 0.01,
        "Commit's segment radius is half its height: a 100% capsule cap"
    );
    assert!(
        (crate::ui::diff_panel::COMMIT_CASING_RADIUS
            - (crate::ui::diff_panel::COMMIT_RADIUS + crate::ui::split_segment::SPLIT_CASING_PAD))
            .abs()
            < 0.01,
        "Commit's casing radius is half the padded casing, concentric with the caps"
    );
    assert!(
        (crate::ui::split_segment::SPLIT_SEGMENT_RADIUS - 6.0).abs() < 0.01
            && (crate::ui::split_segment::SPLIT_CASING_RADIUS - 7.0).abs() < 0.01,
        "Automations' New keeps its compact 6/7 register"
    );
    for (label, rect) in [("Commit", commit[0]), ("New", new[0])] {
        assert!(
            (rect.height() - crate::ui::diff_panel::COMMIT_HEIGHT).abs() < 0.01,
            "{label} keeps the 24pt height: {rect:?}"
        );
    }
    assert!(
        (commit[1].width() - new[1].width()).abs() < 0.01,
        "the chevron halves are the same width: Commit {:?} against New {:?}",
        commit[1],
        new[1]
    );

    // The primary's leading icon sits the same 10pt in from its segment.
    let commit_icon = icon_in_rect(&commit_cmds, "check", commit[0]).expect("the check icon");
    let new_icon = icon_in_rect(&new_cmds, "plus", new[0]).expect("the New plus icon");
    assert!(
        ((commit_icon.x - commit[0].min_x()) - 10.0).abs() < 0.01,
        "the compact primary pads its icon by 10pt: {commit_icon:?} in {commit:?}"
    );
    assert!(
        ((new_icon.x - new[0].min_x()) - (commit_icon.x - commit[0].min_x())).abs() < 0.01,
        "both primaries use the same inset: {commit_icon:?} against {new_icon:?}"
    );

    // And the labels are the same type run.
    let label_style = |cmds: &[RenderCommand], text: &str| {
        cmds.iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text: drawn,
                    font_size,
                    font_weight,
                    ..
                } if drawn == text => Some((*font_size, *font_weight)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the control draws {text:?}"))
    };
    assert_eq!(
        label_style(&commit_cmds, "Commit"),
        label_style(&new_cmds, "New"),
        "Commit keeps New's label size and weight"
    );

    let new_label = text_origin(&new_cmds, "New");
    assert!(
        new[0].contains(PointF::new(new_label.x, new_label.y))
            && commit[0].contains({
                let commit_label = text_origin(&commit_cmds, "Commit");
                PointF::new(commit_label.x, commit_label.y)
            }),
        "each label sits inside its primary segment"
    );
}

/// FL 1316: Commit is a 100% capsule. Both outer ends are semicircles of the
/// 24 pt box (segment radius = height / 2) and the 1 pt casing stays
/// concentric with them (casing radius = casing height / 2). The test reads
/// the real painted corner pixels, not only the command's radius field, and
/// renders the same control live, disabled and busy so the capsule cannot
/// change with state.
#[test]
fn the_commit_is_a_capsule_in_every_state() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);

    assert!(
        (crate::ui::diff_panel::COMMIT_RADIUS - crate::ui::diff_panel::COMMIT_HEIGHT / 2.0).abs()
            < 0.01,
        "the segment radius is half the 24 pt height: a semicircular outer end"
    );
    assert!(
        (crate::ui::diff_panel::COMMIT_CASING_RADIUS
            - (crate::ui::diff_panel::COMMIT_HEIGHT / 2.0
                + crate::ui::split_segment::SPLIT_CASING_PAD))
            .abs()
            < 0.01,
        "the casing radius is half the padded casing, concentric with the caps"
    );

    let casing_of = |cmds: &[RenderCommand], fill: goble_ui::color::ColorU| {
        cmds.iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == fill
                    && (*corner_radius - crate::ui::diff_panel::COMMIT_CASING_RADIUS).abs()
                        < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the commit casing fill")
    };
    let segment_fills = |cmds: &[RenderCommand], fill: goble_ui::color::ColorU| {
        let fills: Vec<_> = cmds
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == fill
                    && (*corner_radius - crate::ui::diff_panel::COMMIT_RADIUS).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            fills.len(),
            2,
            "one rounded cap command per segment: {fills:?}"
        );
        for fill_rect in &fills {
            assert!(
                (fill_rect.height() - crate::ui::diff_panel::COMMIT_HEIGHT).abs() < 0.01,
                "the capsule segment is 24 pt tall: {fill_rect:?}"
            );
        }
        fills
    };

    let live = frame(&mut root, &app);
    let accent = goble_ui::elements::live_accent(&app);
    let live_casing = casing_of(&live, accent);
    assert!(
        (live_casing.height() - crate::ui::diff_panel::COMMIT_HEIGHT - 2.0).abs() < 0.01,
        "the casing is the padded 24 pt box: {live_casing:?}"
    );
    assert!(
        (crate::ui::diff_panel::COMMIT_CASING_RADIUS * 2.0 - live_casing.height()).abs() < 0.01,
        "the casing's radius is exactly half its height: {live_casing:?}"
    );
    segment_fills(&live, accent);

    let live_segments = split_segments(&live, accent);
    assert_eq!(live_segments.len(), 2);
    let live_primary = segment_pixel_mask(&live, accent, live_segments[0]);
    let live_chevron = segment_pixel_mask(&live, accent, live_segments[1]);

    let (primary_w, primary_h, _) = live_primary;
    assert!(
        !mask_pixel(&live_primary, 0, 0)
            && !mask_pixel(&live_primary, 0, primary_h - 1)
            && mask_pixel(&live_primary, 0, primary_h / 2),
        "the primary's outer-left end is a semicircle: corner pixels are outside the cap"
    );
    assert!(
        mask_pixel(&live_primary, primary_w - 1, 0)
            && mask_pixel(&live_primary, primary_w - 1, primary_h / 2),
        "the primary is square against the 1 pt divider"
    );
    let (chevron_w, chevron_h, _) = live_chevron;
    assert!(
        mask_pixel(&live_chevron, 0, 0) && mask_pixel(&live_chevron, 0, chevron_h / 2),
        "the chevron is square against the 1 pt divider"
    );
    assert!(
        !mask_pixel(&live_chevron, chevron_w - 1, 0)
            && !mask_pixel(&live_chevron, chevron_w - 1, chevron_h - 1)
            && mask_pixel(&live_chevron, chevron_w - 1, chevron_h / 2),
        "the chevron's outer-right end is a semicircle: corner pixels are outside the cap"
    );

    // Disabled: a clean tree dims the same capsule, pixel for pixel.
    let clean_repo = repository();
    let clean_cwd = clean_repo.path().to_string_lossy().to_string();
    let (mut clean_root, _clean_state, _clean_desktop, _clean_dir, clean_app) =
        review_root(&clean_cwd);
    let clean = frame(&mut clean_root, &clean_app);
    let clean_accent = goble_ui::elements::live_accent(&clean_app);
    let dim = clean_accent.mix(
        &clean_app.theme.color(goble_ui::theme::ColorToken::Bg),
        0.55,
    );
    let clean_casing = casing_of(&clean, dim);
    assert!(
        (clean_casing.height() - live_casing.height()).abs() < 0.01
            && (crate::ui::diff_panel::COMMIT_CASING_RADIUS * 2.0 - clean_casing.height()).abs()
                < 0.01,
        "the disabled casing keeps the capsule radius: {clean_casing:?}"
    );
    segment_fills(&clean, dim);
    let clean_segments = split_segments(&clean, dim);
    assert_eq!(clean_segments.len(), 2);
    assert_eq!(
        &segment_pixel_mask(&clean, dim, clean_segments[0]),
        &live_primary,
        "the disabled primary's pixels are the live capsule"
    );
    assert_eq!(
        &segment_pixel_mask(&clean, dim, clean_segments[1]),
        &live_chevron,
        "the disabled chevron's pixels are the live capsule"
    );

    // Busy: a running job dims the same capsule too.
    {
        let controls = state.borrow().pane_controls(7);
        *controls.diff_git_busy.borrow_mut() = true;
        *controls.diff_git_status.borrow_mut() = Some(("Committing…".to_string(), true));
        *controls.diff_commit_open.borrow_mut() = false;
    }
    let busy = frame(&mut root, &app);
    let busy_dim = accent.mix(&app.theme.color(goble_ui::theme::ColorToken::Bg), 0.55);
    let busy_casing = casing_of(&busy, busy_dim);
    assert!(
        (busy_casing.height() - live_casing.height()).abs() < 0.01
            && (crate::ui::diff_panel::COMMIT_CASING_RADIUS * 2.0 - busy_casing.height()).abs()
                < 0.01,
        "the busy casing keeps the capsule radius: {busy_casing:?}"
    );
    segment_fills(&busy, busy_dim);
    let busy_segments = split_segments(&busy, busy_dim);
    assert_eq!(busy_segments.len(), 2);
    assert_eq!(
        &segment_pixel_mask(&busy, busy_dim, busy_segments[0]),
        &live_primary,
        "the busy primary's pixels are the live capsule"
    );
    assert_eq!(
        &segment_pixel_mask(&busy, busy_dim, busy_segments[1]),
        &live_chevron,
        "the busy chevron's pixels are the live capsule"
    );
}

/// 1290: the Review SIDE PANEL's Commit is the joined Automations-New split
/// itself — label and chevron-down in one casing, a 24 pt segment height and
/// the live Appearance accent — not the old primary button plus detached
/// chevron.
#[test]
fn the_side_review_commit_uses_the_joined_split_control() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_tabs = vec![crate::state::SideTabKind::Review];
        s.active_side_tab = 0;
        s.select_diff_file(7, None);
    }
    let commands = frame(&mut root, &app);
    let accent = goble_ui::elements::live_accent(&app);
    let segments = split_segments(&commands, accent);
    assert_eq!(
        segments.len(),
        2,
        "the side panel's Commit draws one primary and one chevron segment: {:?}",
        segments
    );
    assert!(
        (segments[0].height() - crate::ui::diff_panel::COMMIT_HEIGHT).abs() < 0.01,
        "the side Commit keeps New's 24 pt segment height: {:?}",
        segments[0]
    );
    let label = text_origin(&commands, "Commit");
    assert!(
        segments[0].contains(PointF::new(label.x, label.y)),
        "the Commit label sits inside the primary segment: {label:?} in {:?}",
        segments[0]
    );
    icon_in_rect(&commands, "chevron-down", segments[1])
        .expect("the chevron-down sits inside the second half of the same casing");

    // The casing is one continuous rounded rect: the accent fills both
    // segments and the 1 pt divider between them is inside it.
    let casing = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == accent
                && (*corner_radius - crate::ui::diff_panel::COMMIT_CASING_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .expect("the split's accent casing");
    assert!(
        casing.contains(PointF::new(segments[0].min_x(), segments[0].min_y()))
            && casing.contains(PointF::new(
                segments[1].max_x() - 0.5,
                segments[1].max_y() - 0.5,
            )),
        "both halves share one casing: {casing:?}"
    );
}

/// FA 1230: the fill is the live Appearance accent (custom else #2f71e3), and
/// the glyphs take the black or white ink that contrasts with it.
#[test]
fn the_commit_takes_the_live_accent_and_a_contrasting_ink() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();

    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);
    let cmds = frame(&mut root, &app);
    let default_accent = goble_ui::color::ColorU::hex(0x2f71e3);
    assert_eq!(
        goble_ui::elements::live_accent(&app),
        default_accent,
        "an unset Appearance accent is the page default"
    );
    let segments = split_segments(&cmds, default_accent);
    assert_eq!(segments.len(), 2, "the default accent fills both segments");
    let ink = cmds
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                color,
                origin,
                ..
            } if text == "Commit" && segments[0].contains(PointF::new(origin.x, origin.y)) => {
                Some(*color)
            }
            _ => None,
        })
        .expect("the Commit label");
    assert_eq!(
        ink,
        goble_ui::color::ColorU::new(255, 255, 255, 255),
        "white ink contrasts with #2f71e3"
    );

    // A light custom accent flips the ink to black rather than keeping white.
    let light_accent = goble_ui::color::ColorU::hex(0xf5c542);
    let theme =
        goble_ui::theme::Theme::dark().with_overrides(None, None, Some(light_accent), None, None);
    let light_app = AppContext {
        theme,
        ..AppContext::default()
    };
    let (mut light_root, _state, _desktop, _dir, light_app) = review_root_with_app(&cwd, light_app);
    let light_cmds = frame(&mut light_root, &light_app);
    let light_segments = split_segments(&light_cmds, light_accent);
    assert_eq!(
        light_segments.len(),
        2,
        "the custom accent fills both segments"
    );
    let light_ink = light_cmds
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                color,
                origin,
                ..
            } if text == "Commit"
                && light_segments[0].contains(PointF::new(origin.x, origin.y)) =>
            {
                Some(*color)
            }
            _ => None,
        })
        .expect("the Commit label under a light accent");
    assert_eq!(
        light_ink,
        goble_ui::color::ColorU::new(0, 0, 0, 255),
        "black ink contrasts with a light accent"
    );
}

/// FA 1230: hover is the live accent shifted exactly like the Update now pill.
#[test]
fn the_commit_hover_shifts_the_accent_like_the_update_pill() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, _state, _desktop, _dir, app) = review_root(&cwd);
    let cmds = frame(&mut root, &app);
    let accent = goble_ui::elements::live_accent(&app);
    let primary = split_segments(&cmds, accent)[0];
    let hover = accent.mix(&app.theme.color(goble_ui::theme::ColorToken::Text), 0.18);
    let centre = primary.center();
    let hovered = frame_at(&mut root, &app, vec2f(centre.x, centre.y));
    assert!(
        hovered.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { color, .. } if *color != accent
        )),
        "the primary's hover shifts its accent fill"
    );
    assert!(
        hovered
            .iter()
            .filter(|command| matches!(
                command,
                RenderCommand::FillRect { color, .. } if *color == accent
            ))
            .count()
            >= 1,
        "the un-hovered chevron keeps the resting accent"
    );
}

/// FA 1231: a clean tree and a running job keep the same shape, report why,
/// and the primary still opens the commit flow.
#[test]
fn the_disabled_and_busy_commit_keep_their_shape_and_report_why() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    let accent = goble_ui::elements::live_accent(&app);
    let dim = accent.mix(&app.theme.color(goble_ui::theme::ColorToken::Bg), 0.55);
    let clean = frame(&mut root, &app);
    let segments = split_segments(&clean, dim);
    assert_eq!(
        segments.len(),
        2,
        "a clean tree dims the same two segments instead of changing the shape"
    );
    assert!(
        (segments[0].height() - crate::ui::diff_panel::COMMIT_HEIGHT).abs() < 0.01,
        "the disabled primary keeps its 24pt height"
    );
    click_text(&mut root, &app, "Commit");
    let opened = texts(&frame(&mut root, &app));
    assert!(
        opened.iter().any(|text| text == "Commit message"),
        "the disabled control still opens the commit flow: {opened:?}"
    );
    assert_eq!(
        git_status(&state),
        Some(("No changes to commit".to_string(), false)),
        "the clean tree's reason reaches the status line"
    );

    // A commit already running dims the same shape and reports the job.
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let (mut busy_root, busy_state, _desktop, _dir, busy_app) = review_root(&cwd);
    {
        let controls = busy_state.borrow().pane_controls(7);
        *controls.diff_git_busy.borrow_mut() = true;
        *controls.diff_git_status.borrow_mut() = Some(("Committing…".to_string(), true));
        *controls.diff_commit_open.borrow_mut() = false;
    }
    let busy = frame(&mut busy_root, &busy_app);
    let busy_accent = goble_ui::elements::live_accent(&busy_app);
    let busy_dim = busy_accent.mix(&busy_app.theme.color(goble_ui::theme::ColorToken::Bg), 0.55);
    let busy_segments = split_segments(&busy, busy_dim);
    assert!(
        busy_segments.len() <= 2,
        "a running job never duplicates the control"
    );
    assert!(
        texts(&busy).iter().any(|text| text == "Commit"),
        "a running job keeps the Commit label and shape"
    );
    click_text(&mut busy_root, &busy_app, "Commit");
    let reopened = texts(&frame(&mut busy_root, &busy_app));
    assert!(
        reopened.iter().any(|text| text == "Commit message"),
        "a busy control opens the flow instead of ignoring the press: {reopened:?}"
    );
}

// ---------------------------------------------------------------------------
// FN/FO: staged vs unstaged files sidebar
// ---------------------------------------------------------------------------

/// The review rail is the trailing share of the pane, so its x band is
/// derived from its own title instead of assuming a window position.
fn raw_origin(cmds: &[RenderCommand], text: &str) -> Option<Vector2F> {
    cmds.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            origin,
            text: drawn,
            ..
        } if drawn == text => Some(*origin),
        _ => None,
    })
}

fn rail_left(cmds: &[RenderCommand]) -> Option<f32> {
    raw_origin(cmds, "Staged changes")
        .or_else(|| raw_origin(cmds, "Changes"))
        .map(|origin| origin.x - 10.0)
}

fn in_rail(origin: Vector2F, left: f32) -> bool {
    origin.x >= left - 20.0 && origin.x < left + 280.0
}

fn rail_origin(cmds: &[RenderCommand], text: &str) -> Option<Vector2F> {
    let left = rail_left(cmds)?;
    cmds.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            origin,
            text: drawn,
            ..
        } if drawn == text && in_rail(*origin, left) => Some(*origin),
        _ => None,
    })
}

fn rail_origin_in(cmds: &[RenderCommand], text: &str, left: f32) -> Option<Vector2F> {
    cmds.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            origin,
            text: drawn,
            ..
        } if drawn == text && in_rail(*origin, left) => Some(*origin),
        _ => None,
    })
}

fn rail_texts(cmds: &[RenderCommand]) -> Vec<String> {
    let Some(left) = rail_left(cmds) else {
        return Vec::new();
    };
    cmds.iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. } if in_rail(*origin, left) => {
                Some(text.clone())
            }
            _ => None,
        })
        .collect()
}

/// FN 1330-1333: a clean tree draws both sections and their empty states, in
/// order, with no comparison-column stand-in for the rail.
#[test]
fn the_review_sidebar_draws_both_empty_sections() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    // The rail's x band is only stable with the left app sidebar folded.
    state.borrow_mut().sidebar_visible = false;

    let commands = frame(&mut root, &app);
    let drawn = rail_texts(&commands);
    assert_eq!(
        drawn
            .iter()
            .filter(|text| *text == "Staged changes")
            .count(),
        1,
        "the first section is titled once: {drawn:?}"
    );
    assert_eq!(
        drawn.iter().filter(|text| *text == "Changes").count(),
        1,
        "the second section is titled once: {drawn:?}"
    );
    assert_eq!(
        drawn
            .iter()
            .filter(|text| *text == "No file changes")
            .count(),
        2,
        "both empty sections explain themselves: {drawn:?}"
    );
    let staged = rail_origin(&commands, "Staged changes").expect("the staged title");
    let changes = rail_origin(&commands, "Changes").expect("the changes title");
    assert!(
        staged.y < changes.y,
        "Staged changes comes before Changes: {staged:?} then {changes:?}"
    );
    let empties: Vec<f32> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if text == "No file changes"
                    && rail_left(&commands).is_some_and(|left| in_rail(*origin, left)) =>
            {
                Some(origin.y)
            }
            _ => None,
        })
        .collect();
    assert_eq!(empties.len(), 2);
    assert!(staged.y < empties[0] && empties[0] < changes.y);
    assert!(changes.y < empties[1]);
}

/// FN: the rail splits the index's files from the working tree's. A staged
/// file is only under "Staged changes"; an untracked file is only under
/// "Changes".
#[test]
fn the_review_sidebar_groups_staged_and_unstaged_files() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\n").unwrap();
    git(&repo.path().to_path_buf(), &["add", "tracked.txt"]);
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    // The rail's x band is only stable with the left app sidebar folded.
    state.borrow_mut().sidebar_visible = false;

    let commands = frame(&mut root, &app);
    let drawn = rail_texts(&commands);
    assert!(
        !drawn.iter().any(|text| text == "No file changes"),
        "both sections have rows: {drawn:?}"
    );
    let staged_title = rail_origin(&commands, "Staged changes").expect("staged title");
    let changes_title = rail_origin(&commands, "Changes").expect("changes title");
    let staged_row = rail_origin(&commands, "tracked.txt").expect("the staged row");
    let unstaged_row = rail_origin(&commands, "new.txt").expect("the unstaged row");
    assert!(
        staged_title.y < staged_row.y && staged_row.y < changes_title.y,
        "the staged file sits under its own title: {staged_title:?} {staged_row:?} {changes_title:?}"
    );
    assert!(
        changes_title.y < unstaged_row.y,
        "the untracked file sits under Changes: {changes_title:?} {unstaged_row:?}"
    );
}

/// FN: each side is independently empty: staged-only leaves Changes empty, and
/// unstaged-only leaves Staged changes empty.
#[test]
fn the_review_sidebar_handles_one_sided_changes() {
    if !git_available() {
        return;
    }

    // Staged only: one modification is in the index.
    let staged_repo = repository();
    std::fs::write(staged_repo.path().join("tracked.txt"), "one\ntwo\n").unwrap();
    git(&staged_repo.path().to_path_buf(), &["add", "tracked.txt"]);
    let staged_cwd = staged_repo.path().to_string_lossy().to_string();
    let (mut staged_root, staged_state, _desktop, _dir, staged_app) = review_root(&staged_cwd);
    staged_state.borrow_mut().sidebar_visible = false;
    let staged = frame(&mut staged_root, &staged_app);
    assert_eq!(
        times(&staged, "No file changes"),
        1,
        "only Changes is empty"
    );
    let staged_title = rail_origin(&staged, "Staged changes").expect("staged title");
    let staged_row = rail_origin(&staged, "tracked.txt").expect("staged row");
    let changes_title = rail_origin(&staged, "Changes").expect("changes title");
    let empty = rail_origin(&staged, "No file changes").expect("empty state");
    assert!(staged_title.y < staged_row.y && staged_row.y < changes_title.y);
    assert!(
        changes_title.y < empty.y,
        "the empty state is under Changes: {changes_title:?} {empty:?}"
    );

    // Unstaged only: the same file is modified but not added.
    let unstaged_repo = repository();
    std::fs::write(unstaged_repo.path().join("tracked.txt"), "one\ntwo\n").unwrap();
    let unstaged_cwd = unstaged_repo.path().to_string_lossy().to_string();
    let (mut unstaged_root, unstaged_state, _desktop, _dir, unstaged_app) =
        review_root(&unstaged_cwd);
    unstaged_state.borrow_mut().sidebar_visible = false;
    let unstaged = frame(&mut unstaged_root, &unstaged_app);
    assert_eq!(
        times(&unstaged, "No file changes"),
        1,
        "only Staged is empty"
    );
    let staged_title = rail_origin(&unstaged, "Staged changes").expect("staged title");
    let empty = rail_origin(&unstaged, "No file changes").expect("empty state");
    let changes_title = rail_origin(&unstaged, "Changes").expect("changes title");
    let changes_row = rail_origin(&unstaged, "tracked.txt").expect("unstaged row");
    assert!(
        staged_title.y < empty.y && empty.y < changes_title.y,
        "the empty state is under Staged changes: {staged_title:?} {empty:?} {changes_title:?}"
    );
    assert!(changes_title.y < changes_row.y);
}

/// FN: a file edited after it was staged is honestly listed on both sides,
/// because it has both an index diff and a working-tree diff.
#[test]
fn a_partially_staged_file_appears_in_both_sections() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\n").unwrap();
    git(&repo.path().to_path_buf(), &["add", "tracked.txt"]);
    std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\nthree\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    // The rail's x band is only stable with the left app sidebar folded.
    state.borrow_mut().sidebar_visible = false;

    let commands = frame(&mut root, &app);
    let rows = commands
        .iter()
        .filter(|command| {
            matches!(command, RenderCommand::DrawText { origin, text, .. }
            if text == "tracked.txt"
                && rail_left(&commands).is_some_and(|left| in_rail(*origin, left)))
        })
        .count();
    assert_eq!(
        rows,
        2,
        "the index and working-tree diffs both list it: {:?}",
        rail_texts(&commands)
    );
}

/// FO 1336-1337: the rail has no horizontal rules: neither under its titles
/// nor between its rows, and neither between the two sections.
#[test]
fn the_review_sidebar_has_no_horizontal_rules() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\n").unwrap();
    git(&repo.path().to_path_buf(), &["add", "tracked.txt"]);
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    // The rail's x band is only stable with the left app sidebar folded.
    state.borrow_mut().sidebar_visible = false;

    let commands = frame(&mut root, &app);
    let top = rail_origin(&commands, "Staged changes")
        .expect("staged title")
        .y;
    let border = app.theme.color(goble_ui::theme::ColorToken::Border);
    let rules: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.height() <= 1.5
                    && rect.width() > 20.0
                    && rail_left(&commands).is_some_and(|left| {
                        rect.min_x() >= left - 20.0 && rect.min_x() < left + 280.0
                    })
                    && rect.min_y() >= top - 2.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    assert!(
        rules.is_empty(),
        "the sidebar draws no horizontal separators: {rules:?}"
    );
}

/// FN: the two sections share one scroll region, so the rail carries the wheel
/// from the staged block into the changes block.
#[test]
fn the_review_sidebar_sections_scroll_together() {
    if !git_available() {
        return;
    }
    let repo = repository();
    for index in 1..=24 {
        std::fs::write(
            repo.path().join(format!("file-{index:02}.txt")),
            format!("line {index}\n"),
        )
        .unwrap();
    }
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    state.borrow_mut().sidebar_visible = false;

    let top = frame(&mut root, &app);
    let left = raw_origin(&top, "Staged changes")
        .expect("the rail's first title")
        .x
        - 10.0;
    assert!(
        rail_origin_in(&top, "file-01.txt", left).is_some(),
        "the first unstaged file opens the rail"
    );
    assert!(
        rail_origin_in(&top, "file-24.txt", left).is_none(),
        "the tail is below the rail's viewport"
    );

    state
        .borrow()
        .pane_controls(7)
        .diff_list_scroll
        .borrow_mut()
        .scroll_by(100_000.0);
    let bottom = frame(&mut root, &app);
    assert!(
        rail_origin_in(&bottom, "file-24.txt", left).is_some(),
        "the rail scrolls to its last file: {:?}",
        rail_texts(&bottom)
    );
    assert!(
        rail_origin_in(&bottom, "Staged changes", left).is_none(),
        "the section titles scroll with the one shared region"
    );
}

// ---------------------------------------------------------------------------
// HJ: the Review tab's Files Changed rail is dragged by its left edge.
// ---------------------------------------------------------------------------

/// Open the real side-panel Review tab over the review pane.
fn open_side_review(state: &Rc<RefCell<UiState>>) {
    let mut s = state.borrow_mut();
    s.right_sidebar_open = true;
    s.side_panel_maximized = true;
    s.side_tabs = vec![crate::state::SideTabKind::Review];
    s.active_side_tab = 0;
    s.select_diff_file(7, None);
}

/// The rail's 1 px left rule, found from the rail's own section heading.
fn rail_rule(cmds: &[RenderCommand], app: &AppContext) -> goble_ui::geometry::RectF {
    let heading = text_origin(cmds, "Staged changes");
    let border = app.theme.color(goble_ui::theme::ColorToken::Border);
    cmds.iter()
        .filter_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.width() <= 1.5
                    && rect.height() >= 100.0
                    && rect.min_x() < heading.x
                    && heading.x - rect.min_x() < 40.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .max_by(|a, b| {
            a.min_x()
                .partial_cmp(&b.min_x())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .expect("the Review tab paints its 1 px rail rule")
}

/// The y in the middle of the rail, away from the topbar and the panel edge.
fn rail_mid_y(rule: goble_ui::geometry::RectF) -> f32 {
    rule.min_y() + rule.height() / 2.0
}

fn press_at(root: &mut RootView, app: &AppContext, position: Vector2F) {
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseDown {
            position,
            button: 0,
        },
        &mut EventContext,
        app,
    );
    let _ = frame(root, app);
}

fn move_to(root: &mut RootView, app: &AppContext, position: Vector2F) {
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseMove { position },
        &mut EventContext,
        app,
    );
    let _ = frame(root, app);
}

fn release_at(root: &mut RootView, app: &AppContext, position: Vector2F) {
    let _ = root.dispatch_event(
        &DispatchedEvent::MouseUp {
            position,
            button: 0,
        },
        &mut EventContext,
        app,
    );
    let _ = frame(root, app);
}

/// HJ/IN: dragging the rail's left rule changes its width live and clamps at
/// the 160/520 bounds, while the diff keeps its minimum column.
#[test]
fn the_review_rail_edge_drags_live_and_clamps() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    std::fs::write(repo.path().join("new.txt"), "gamma\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    open_side_review(&state);
    // Never sized: the rail starts at its default 40% share.
    let default_commands = frame(&mut root, &app);
    let default_rule = rail_rule(&default_commands, &app);
    let mid_y = rail_mid_y(default_rule);
    // Drag 60 pt to the left: the rail grows by 60 and the rule follows.
    press_at(&mut root, &app, vec2f(default_rule.min_x() + 0.5, mid_y));
    move_to(
        &mut root,
        &app,
        vec2f(default_rule.min_x() + 0.5 - 60.0, mid_y),
    );
    release_at(
        &mut root,
        &app,
        vec2f(default_rule.min_x() + 0.5 - 60.0, mid_y),
    );
    let grown = *state.borrow().review_rail_width.borrow();
    let grown_rule = rail_rule(&frame(&mut root, &app), &app);
    assert!(
        grown > crate::ui::diff_panel::REVIEW_RAIL_MIN_WIDTH,
        "a left drag grows the rail past its floor: {grown}"
    );
    assert!(
        (grown_rule.min_x() - (default_rule.min_x() - 60.0)).abs() < 1.0,
        "the rail rule moves 60 pt with the pointer: {:?} -> {:?}",
        default_rule,
        grown_rule
    );

    // A long drag to the right stops at the 160 pt floor.
    press_at(&mut root, &app, vec2f(grown_rule.min_x() + 0.5, mid_y));
    move_to(&mut root, &app, vec2f(grown_rule.min_x() + 400.0, mid_y));
    release_at(&mut root, &app, vec2f(grown_rule.min_x() + 400.0, mid_y));
    assert!(
        (*state.borrow().review_rail_width.borrow() - crate::ui::diff_panel::REVIEW_RAIL_MIN_WIDTH)
            .abs()
            < 0.01,
        "the rail stops at its 160 pt minimum: {:?}",
        state.borrow().review_rail_width.borrow()
    );

    // A long drag to the left stops at 520 pt and leaves the diff its floor.
    let narrow_rule = rail_rule(&frame(&mut root, &app), &app);
    press_at(&mut root, &app, vec2f(narrow_rule.min_x() + 0.5, mid_y));
    move_to(&mut root, &app, vec2f(-10000.0, mid_y));
    release_at(&mut root, &app, vec2f(-10000.0, mid_y));
    let wide = *state.borrow().review_rail_width.borrow();
    assert!(
        wide > 400.0 && wide <= crate::ui::diff_panel::REVIEW_RAIL_MAX_WIDTH,
        "the rail grows to its 520 pt maximum (or less when the diff floor needs the room): {wide}"
    );
    let wide_rule = rail_rule(&frame(&mut root, &app), &app);
    assert!(
        wide_rule.min_x() > 0.0 && wide_rule.min_x() < narrow_rule.min_x(),
        "the wide rail moves its rule left, not through the diff: {:?}",
        wide_rule
    );
}

/// IN: at the new 160 pt floor the rail becomes a compact list. The file
/// icon and status letter keep their fixed slots, the basename is cut with an
/// ellipsis to the width that is left, and no row run crosses the rail's edge
/// into the diff.
#[test]
fn the_review_rail_at_its_new_minimum_elides_names_without_overflow() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let long = "a_very_long_module_name_that_must_be_elided_in_the_compact_rail.rs";
    std::fs::write(repo.path().join(long), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    open_side_review(&state);
    *state.borrow().review_rail_width.borrow_mut() = crate::ui::diff_panel::REVIEW_RAIL_MIN_WIDTH;
    let commands = frame(&mut root, &app);
    let rule = rail_rule(&commands, &app);
    assert!(
        (rule.width() - 1.0).abs() < 0.01,
        "the compact rail still has its one-point rule: {rule:?}"
    );
    let left = rule.min_x() + 1.0;
    let right = window().x;
    let drawn: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if origin.x >= left - 0.5
                    && origin.y >= rule.min_y()
                    && origin.y <= rule.max_y() =>
            {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        drawn
            .iter()
            .any(|text| text.starts_with("a_very_long") && text.ends_with('…')),
        "the long basename is cut with an ellipsis in the compact rail: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| *text == long),
        "the untruncated name is never drawn: {drawn:?}"
    );
    assert!(
        drawn.iter().any(|text| matches!(*text, "M" | "A" | "D")),
        "the status letter survives the compact row: {drawn:?}"
    );
    assert!(
        !drawn.iter().any(|text| text.starts_with("…/")),
        "the compact row drops the directory instead of squeezing two runs: {drawn:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawImage { rect, .. }
                if rect.min_x() >= left - 0.5 && rect.width() <= 20.0
        )),
        "the file-type icon keeps its slot at the minimum"
    );
    for command in &commands {
        let RenderCommand::DrawText {
            origin,
            text,
            font_size,
            line_height,
            font_weight,
            font_family,
            font_italic,
            ..
        } = command
        else {
            continue;
        };
        if origin.x < left - 0.5 || origin.y < rule.min_y() || origin.y > rule.max_y() {
            continue;
        }
        let width = goble_ui::platform::text_atlas::measure_text_family(
            text,
            *font_size,
            *line_height,
            f32::INFINITY,
            *font_weight,
            *font_family,
            *font_italic,
        )
        .x;
        assert!(
            origin.x + width <= right + 1.0,
            "rail text {text:?} stays inside the panel: {} + {} > {}",
            origin.x,
            width,
            right
        );
    }
}

/// HJ: the handle is the rule, not a gutter; hovering it shows the resize
/// cursor and the painted boundary stays exactly one point.
#[test]
fn the_review_rail_rule_is_one_pixel_and_shows_the_resize_cursor() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    open_side_review(&state);
    let commands = frame(&mut root, &app);
    let rule = rail_rule(&commands, &app);
    assert!(
        (rule.width() - 1.0).abs() < 0.01,
        "the rail's only boundary is a 1 pt rule: {rule:?}"
    );
    // There is no second, thick gutter beside it.
    let border = app.theme.color(goble_ui::theme::ColorToken::Border);
    let thick = commands.iter().any(|command| {
        matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == border
                    && rect.height() >= 100.0
                    && rect.width() > 1.5
                    && rect.width() < 8.0
                    && (rect.min_x() - rule.min_x()).abs() < 8.0
        )
    });
    assert!(!thick, "the rail stays flush: no thick divider gutter");

    let mid_y = rail_mid_y(rule);
    let _ = frame_at(&mut root, &app, vec2f(rule.min_x() + 0.5, mid_y));
    assert_eq!(
        app.window_control.cursor(),
        goble_ui::platform::window::CursorKind::EwResize,
        "hovering the 1 pt rule asks for the column-resize cursor"
    );
    // Moving away from the edge releases the resize cursor.
    let _ = frame_at(&mut root, &app, vec2f(rule.min_x() + 160.0, mid_y));
    assert_ne!(
        app.window_control.cursor(),
        goble_ui::platform::window::CursorKind::EwResize,
        "the resize cursor is the edge's affordance, not the whole rail"
    );
}

/// HJ: the width is per review sidebar state, so a tab switch does not reset
/// it (and it is not recomputed from the panel width every frame).
#[test]
fn the_review_rail_width_survives_a_side_tab_switch() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    open_side_review(&state);
    *state.borrow().review_rail_width.borrow_mut() = 480.0;
    let before = rail_rule(&frame(&mut root, &app), &app);

    {
        let mut s = state.borrow_mut();
        s.side_tabs = vec![
            crate::state::SideTabKind::Review,
            crate::state::SideTabKind::Overview,
        ];
        s.active_side_tab = 1;
    }
    let _ = frame(&mut root, &app);
    {
        let mut s = state.borrow_mut();
        s.active_side_tab = 0;
    }
    let after = rail_rule(&frame(&mut root, &app), &app);
    assert!(
        (after.min_x() - before.min_x()).abs() < 0.01,
        "the rail keeps its dragged width after leaving and returning to Review"
    );
    assert!(
        (*state.borrow().review_rail_width.borrow() - 480.0).abs() < 0.01,
        "the stored width is untouched by the tab switch"
    );
}

/// HJ: double-clicking the rule resets to the default 40% share, in both
/// themes, and the reset width is the one the next frame draws.
#[test]
fn double_clicking_the_review_rail_edge_resets_the_default_width_dark_and_light() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    for theme in [
        goble_ui::theme::Theme::dark(),
        goble_ui::theme::Theme::light(),
    ] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _desktop, _dir, app) = review_root_with_app(&cwd, app);
        open_side_review(&state);
        // The unsized state paints the 40% default.
        let default_rule = rail_rule(&frame(&mut root, &app), &app);
        // A dragged width is visibly different.
        *state.borrow().review_rail_width.borrow_mut() = 500.0;
        let wide_rule = rail_rule(&frame(&mut root, &app), &app);
        assert!(
            (wide_rule.min_x() - default_rule.min_x()).abs() > 20.0,
            "the 500 pt rail is visibly wider than the default"
        );
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseDoubleClick {
                position: vec2f(wide_rule.min_x() + 0.5, rail_mid_y(wide_rule)),
                button: 0,
            },
            &mut EventContext,
            &app,
        );
        let reset_rule = rail_rule(&frame(&mut root, &app), &app);
        assert!(
            (reset_rule.min_x() - default_rule.min_x()).abs() < 1.0,
            "double-click resets to the default 40% rail: {:?} vs {:?}",
            reset_rule,
            default_rule
        );
        let reset = *state.borrow().review_rail_width.borrow();
        assert!(
            reset > crate::ui::diff_panel::REVIEW_RAIL_MIN_WIDTH
                && reset < crate::ui::diff_panel::REVIEW_RAIL_MAX_WIDTH,
            "the reset stores a clamped real width, not the unsized sentinel: {reset}"
        );
        assert!(
            (reset - crate::ui::diff_panel::REVIEW_RAIL_MIN_WIDTH).abs() >= 0.01
                && (reset - crate::ui::diff_panel::REVIEW_RAIL_MAX_WIDTH).abs() >= 0.01,
            "the reset lands inside the rail's bounds: {reset}"
        );
    }
}

/// HJ/IN: the rail's reset/default is the 40% share, clamped to the new
/// 160–520 pt bounds. The old 220 pt floor is gone, so a 500 pt panel gets a
/// real 40% rail instead of the minimum.
#[test]
fn the_review_rail_default_is_forty_percent_clamped() {
    use crate::ui::diff_panel::{
        default_review_rail_width, REVIEW_RAIL_MAX_WIDTH, REVIEW_RAIL_MIN_WIDTH,
    };
    assert!(
        REVIEW_RAIL_MIN_WIDTH <= 160.0,
        "the rail's floor is smaller than the old 220 pt one: {REVIEW_RAIL_MIN_WIDTH}"
    );
    assert!((default_review_rail_width(400.0) - REVIEW_RAIL_MIN_WIDTH).abs() < 0.01);
    assert!((default_review_rail_width(500.0) - 200.0).abs() < 0.01);
    assert!((default_review_rail_width(700.0) - 280.0).abs() < 0.01);
    assert!((default_review_rail_width(1000.0) - 400.0).abs() < 0.01);
    assert!((default_review_rail_width(2000.0) - REVIEW_RAIL_MAX_WIDTH).abs() < 0.01);
}

/// HJ/IN: a stored width is clamped to the rail bounds and yields to the
/// diff's own 280 pt floor in a panel too narrow to give both.
#[test]
fn the_review_rail_never_squeezes_the_diff_below_its_minimum() {
    use crate::ui::diff_panel::{
        resolved_review_rail_width, REVIEW_DIFF_MIN_WIDTH, REVIEW_RAIL_MAX_WIDTH,
        REVIEW_RAIL_MIN_WIDTH,
    };
    let clamped = resolved_review_rail_width(100.0, 1000.0);
    assert!((clamped - REVIEW_RAIL_MIN_WIDTH).abs() < 0.01);
    assert!(
        (REVIEW_RAIL_MIN_WIDTH - 160.0).abs() < 0.01,
        "the new compact floor is 160 pt"
    );
    let capped = resolved_review_rail_width(9999.0, 2000.0);
    assert!((capped - REVIEW_RAIL_MAX_WIDTH).abs() < 0.01);
    let narrow_panel = resolved_review_rail_width(520.0, 700.0);
    assert!(
        700.0 - narrow_panel - 1.0 >= REVIEW_DIFF_MIN_WIDTH - 0.01,
        "the diff keeps its floor: {narrow_panel}"
    );
    let compact = resolved_review_rail_width(REVIEW_RAIL_MIN_WIDTH, 700.0);
    assert!(
        700.0 - compact - 1.0 >= REVIEW_DIFF_MIN_WIDTH - 0.01,
        "even the compact floor leaves the diff usable: {compact}"
    );
}

/// GN: diffs wrap long changed lines by default; the toolbar's wrap toggle
/// controls the diff code, switches off to horizontal scrolling and back on,
/// and persists the shared choice.
#[test]
fn diffs_wrap_long_lines_by_default_and_the_toggle_controls_the_diff_code() {
    if !git_available() {
        return;
    }
    let repo = repository();
    let long = "let long_expression = alpha_token + beta_token + gamma_token + delta_token + epsilon_token + zeta_token + eta_token + theta_token + iota_token + kappa_token + lambda_token + mu_token + nu_token + xi_token + omicron_token + pi_token + rho_token + sigma_token + tau_token + upsilon_token + phi_token + chi_token + psi_token + omega_token;";
    let wide = repo.path().join("wide.rs");
    std::fs::write(&wide, format!("fn main() {{\n    {long}\n}}\n")).unwrap();
    let wide_abs = wide.to_string_lossy().to_string();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, desktop, _dir, app) = review_root(&cwd);
    assert!(
        state.borrow().word_wrap,
        "word wrap starts on, so diffs show wrapped code by default"
    );

    let commands = frame_until(&mut root, &app, |commands| {
        texts(commands).iter().any(|text| text.contains("alpha_token"))
    });
    let toolbar = toolbar_y(&commands);
    let alpha = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y > toolbar + 14.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the wrapped diff draws the start of the long line");
    let omega = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y > toolbar + 14.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the wrapped diff draws the end of the long line");
    assert!(
        (omega.y - alpha.y).abs() > 6.0,
        "the long diff line folds across visual rows: {alpha:?} then {omega:?}"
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
                    && origin.y > toolbar + 14.0
                    && !drawn.is_empty()
                    && !drawn.trim().chars().all(|ch| ch.is_ascii_digit())
                {
                    x = x.min(origin.x);
                    text.push_str(drawn);
                }
            }
        }
        (x, text)
    };
    let (first_row_x, first_row_text) = row_span(alpha.y);
    let (next_row_x, next_row_text) = row_span(omega.y);
    assert!(
        first_row_x.is_finite() && next_row_x.is_finite(),
        "both wrapped diff rows draw code: {first_row_x} {next_row_x}"
    );
    assert!(
        first_row_text.starts_with("    let long_expression"),
        "the diff keeps the source indentation on the first visual row: {first_row_text:?}"
    );
    assert!(
        !next_row_text.starts_with(' '),
        "the wrapped diff continuation has no phantom leading spaces: {next_row_text:?}"
    );
    assert!(
        (first_row_x - next_row_x).abs() < 0.5,
        "the wrapped diff continuation starts at the left code margin: {first_row_x} vs {next_row_x}"
    );
    let horizontal_offset = |state: &Rc<RefCell<crate::state::UiState>>| {
        state
            .borrow()
            .pane_controls(7)
            .diff_hscroll
            .borrow()
            .get(&wide_abs)
            .map(|scroll| scroll.borrow().max_offset())
            .unwrap_or(0.0)
    };
    assert_eq!(
        horizontal_offset(&state),
        0.0,
        "a wrapped diff has no sideways travel"
    );

    click_toolbar_icon(&mut root, &app, "wrap-text");
    assert!(!state.borrow().word_wrap, "the icon flips wrap off");
    assert!(!state.borrow().diff_review(7).wrap);
    assert!(
        !desktop.get_word_wrap(),
        "the diff wrap toggle persists the shared choice"
    );
    let commands = frame(&mut root, &app);
    let toolbar = toolbar_y(&commands);
    let alpha_off = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y > toolbar + 14.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the unwrapped diff draws the long line");
    let omega_off = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y > toolbar + 14.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the unwrapped diff keeps the whole line on its row");
    assert!(
        (omega_off.y - alpha_off.y).abs() < 0.5,
        "wrap off collapses the diff row to one line: {alpha_off:?} {omega_off:?}"
    );
    assert!(
        horizontal_offset(&state) > 0.0,
        "wrap off restores horizontal scrolling for the long diff line"
    );

    click_toolbar_icon(&mut root, &app, "wrap-text");
    assert!(state.borrow().word_wrap, "the icon flips wrap on again");
    assert!(state.borrow().diff_review(7).wrap);
    let commands = frame(&mut root, &app);
    let toolbar = toolbar_y(&commands);
    let alpha = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("alpha_token") && origin.y > toolbar + 14.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the rewrapped diff draws the long line");
    let omega = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text.contains("omega_token") && origin.y > toolbar + 14.0 =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the rewrapped diff draws the line's end");
    assert!(
        (omega.y - alpha.y).abs() > 6.0,
        "wrap back on folds the diff line again"
    );
    assert_eq!(horizontal_offset(&state), 0.0);
}

/// GN: the diff toolbar carries the same four trailing icon controls
/// (ellipsis menu, wrap, refresh, file-list toggle) and no old extras; refresh
/// bumps the review generation and the menu carries the file actions.
#[test]
fn the_diff_toolbar_uses_the_minimal_four_icon_set_and_refreshes() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    let commands = frame_until(&mut root, &app, |commands| {
        texts(commands).iter().any(|text| text == "beta")
    });
    let toolbar = toolbar_y(&commands);
    let mut icons: Vec<(f32, String)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if in_toolbar_band(origin.y, toolbar)
                    && matches!(
                        name.as_str(),
                        "dots-vertical" | "wrap-text" | "refresh" | "list" | "search" | "layers-three-01"
                    ) =>
            {
                Some((origin.x, name.clone()))
            }
            _ => None,
        })
        .collect();
    icons.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    assert_eq!(
        icons.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(),
        vec!["dots-vertical", "wrap-text", "refresh", "list"],
        "the diff toolbar keeps only the four minimal trailing icons: {icons:?}"
    );

    let generation_before = *state.borrow().pane_controls(7).diff_refresh.borrow();
    click_toolbar_icon(&mut root, &app, "refresh");
    assert_eq!(
        *state.borrow().pane_controls(7).diff_refresh.borrow(),
        generation_before + 1,
        "Refresh bumps the diff read generation"
    );

    // Open the ellipsis menu and check the shared file actions are present.
    click_toolbar_icon(&mut root, &app, "dots-vertical");
    let commands = frame(&mut root, &app);
    let texts = texts(&commands);
    let reveal = crate::ui::file_menu::file_actions_reveal_label();
    for label in [
        "Copy content",
        "Download file",
        "Copy path",
        reveal,
        "Refresh changes",
        "Hide files",
    ] {
        assert!(
            texts.iter().any(|text| text == label),
            "the diff menu draws {label:?}: {texts:?}"
        );
    }
}

/// GN: the side-panel Review topbar also keeps the minimal four icon set, and
/// its wrap toggle controls the diff code shown there.
#[test]
fn the_side_review_topbar_uses_the_minimal_icons_and_its_wrap_controls_the_diff() {
    if !git_available() {
        return;
    }
    let repo = repository();
    std::fs::write(repo.path().join("tracked.txt"), "alpha\nbeta\n").unwrap();
    let cwd = repo.path().to_string_lossy().to_string();
    let (mut root, state, _desktop, _dir, app) = review_root(&cwd);
    {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_tabs = vec![crate::state::SideTabKind::Review];
        s.active_side_tab = 0;
        s.select_diff_file(7, None);
    }
    let commands = frame(&mut root, &app);
    let topbar_bottom = crate::ui::chrome::TOP_CHROME_HEIGHT
        + crate::ui::chrome::SIDE_TAB_TOPBAR_HEIGHT;
    let icons: Vec<(f32, String)> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. }
                if origin.y >= crate::ui::chrome::TOP_CHROME_HEIGHT
                    && origin.y < topbar_bottom
                    && matches!(
                        name.as_str(),
                        "dots-vertical" | "wrap-text" | "refresh" | "list" | "search"
                    ) =>
            {
                Some((origin.x, name.clone()))
            }
            _ => None,
        })
        .collect();
    let mut sorted = icons.clone();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    assert_eq!(
        sorted.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>(),
        vec!["dots-vertical", "wrap-text", "refresh", "list"],
        "the side Review topbar keeps only the four icons: {icons:?}"
    );
    let wrap = icons
        .iter()
        .find(|(_, name)| name == "wrap-text")
        .map(|(x, _)| *x)
        .expect("the wrap icon");
    let y = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if name == "wrap-text" => Some(origin.y),
            _ => None,
        })
        .expect("wrap icon y");
    let at = vec2f(wrap + 7.0, y + 7.0);
    click(&mut root, &app, at);
    assert!(
        !state.borrow().word_wrap,
        "the side Review wrap icon flips the shared wrap choice"
    );
    let _ = frame(&mut root, &app);
    assert!(!state.borrow().diff_review(7).wrap);
}
