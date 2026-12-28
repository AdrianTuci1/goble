//! 1318: the File tab's clickable path breadcrumbs.
//!
//! The path is a row of segments — the workspace root, every folder, then the
//! file. Each segment is its own popover trigger: the panel lists the entries
//! beside that segment (the workspace root lists its own children), with the
//! current entry marked. Picking a file opens it in this tab; picking a folder
//! reveals it in the tab's tree. Paths are shown workspace-relative when the
//! open file is inside the workspace, and absolute otherwise.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use goble_ui::elements::{
    popover, AppContext, CrossAxisAlignment, EdgeInsets, Element, Flex, HoverRow, Icon,
    LayoutContext, MainAxisSize, PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition,
    SizeConstraint, Text,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use crate::ui::chrome::TopLayer;
use crate::ui::{UiActions, UiSnapshot};

/// The path type size: the File topbar's own 12.5 pt label.
const CRUMB_FONT_SIZE: f32 = 12.5;
/// A segment's horizontal padding.
const CRUMB_PADDING_X: f32 = 5.0;
/// A segment's vertical padding. Together with the 15 pt line this keeps the
/// trigger the same 24 pt height as the tab's trailing controls.
const CRUMB_PADDING_Y: f32 = 4.0;
/// The disclosure glyph that says a segment opens a sibling menu.
const CRUMB_CHEVRON: f32 = 9.0;

thread_local! {
    /// The open flag of each segment's popover. The tree is rebuilt every
    /// frame, so the `PopupMenu`'s own `Rc` would be a fresh, closed one each
    /// time; the key names the current file and the segment so a popover stays
    /// open across frames and closes when the path changes.
    static CRUMB_MENUS: RefCell<HashMap<String, Rc<RefCell<bool>>>> =
        RefCell::new(HashMap::new());
}

/// How long a breadcrumb's directory listing and path-type answers are reused.
/// The topbar rebuilds every frame; without this window every segment would
/// `read_dir`/`stat` on every frame while the bar is on screen.
const CRUMB_CACHE_TTL: Duration = Duration::from_millis(500);
/// Cap on cached listings/types so a long session cannot grow without bound.
const MAX_CRUMB_CACHE_ENTRIES: usize = 64;

/// The small throttle cache behind the breadcrumb bar: one directory listing
/// per segment with a short window, and the `is_dir` answer for each path
/// component. Windows are explicit `Instant`s so tests can age entries without
/// sleeping.
#[derive(Default)]
struct BreadcrumbCache {
    listings: HashMap<String, (Instant, Vec<Entry>)>,
    stats: HashMap<String, (Instant, bool)>,
    /// How many real directory reads and metadata calls ran, for the tests
    /// that assert the per-frame path performs neither.
    listing_reads: usize,
    stat_reads: usize,
}

impl BreadcrumbCache {
    fn entries(&mut self, dir: &str, now: Instant) -> Vec<Entry> {
        if let Some((at, entries)) = self.listings.get(dir) {
            if now.saturating_duration_since(*at) < CRUMB_CACHE_TTL {
                return entries.clone();
            }
        }
        self.listing_reads += 1;
        let entries = entries_of(dir);
        if !self.listings.contains_key(dir) && self.listings.len() >= MAX_CRUMB_CACHE_ENTRIES {
            if let Some(oldest) = self
                .listings
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(path, _)| path.clone())
            {
                self.listings.remove(&oldest);
            }
        }
        self.listings
            .insert(dir.to_string(), (now, entries.clone()));
        entries
    }

    fn is_dir(&mut self, path: &str, now: Instant) -> bool {
        if let Some((at, is_dir)) = self.stats.get(path) {
            if now.saturating_duration_since(*at) < CRUMB_CACHE_TTL {
                return *is_dir;
            }
        }
        self.stat_reads += 1;
        let is_dir = std::fs::metadata(path)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false);
        if !self.stats.contains_key(path) && self.stats.len() >= MAX_CRUMB_CACHE_ENTRIES {
            if let Some(oldest) = self
                .stats
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(path, _)| path.clone())
            {
                self.stats.remove(&oldest);
            }
        }
        self.stats.insert(path.to_string(), (now, is_dir));
        is_dir
    }
}

thread_local! {
    /// The frame thread's breadcrumb listing/stat cache.
    static CRUMB_CACHE: RefCell<BreadcrumbCache> =
        RefCell::new(BreadcrumbCache::default());
}

/// Close every breadcrumb popover. The preview harness calls this between
/// scenes so one shot's open menu cannot leak into the next.
#[doc(hidden)]
pub fn close_menus() {
    CRUMB_MENUS.with(|menus| menus.borrow_mut().clear());
    CRUMB_CACHE.with(|cache| *cache.borrow_mut() = BreadcrumbCache::default());
}

/// The persistent open flag for `file_path`'s segment `index`.
fn menu_open(file_path: &str, index: usize) -> Rc<RefCell<bool>> {
    let key = format!("{file_path}\u{1f}{index}");
    CRUMB_MENUS.with(|menus| menus.borrow_mut().entry(key).or_default().clone())
}

/// Drop the popover flags of a previous file, so opening another file cannot
/// inherit an open sibling menu from the one before it.
fn forget_other_files(file_path: &str) {
    let prefix = format!("{file_path}\u{1f}");
    CRUMB_MENUS.with(|menus| menus.borrow_mut().retain(|key, _| key.starts_with(&prefix)));
}

/// One clickable piece of the path.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Crumb {
    label: String,
    path: String,
    is_dir: bool,
    current: bool,
    /// The workspace root segment: its popover lists the root's children
    /// rather than the root's siblings (there is no parent inside the
    /// workspace to list).
    root: bool,
}

/// The path's display label: the last component, with either separator and the
/// home directory collapsing to a readable name.
fn label_of(path: &str) -> String {
    let trimmed = goble_ui::path_util::trim_trailing_separators(path);
    if trimmed.is_empty() {
        return "/".to_string();
    }
    let shown = crate::state::display_path(trimmed);
    let last = goble_ui::path_util::basename(&shown);
    if last.is_empty() {
        "/".to_string()
    } else {
        last.to_string()
    }
}

/// The entries the popover for `crumb` lists: the directory the crumb sits in
/// for a folder/file, or the workspace root itself for the root crumb.
fn listing_directory(crumb: &Crumb) -> String {
    if crumb.root {
        return crumb.path.clone();
    }
    goble_ui::path_util::parent(&crumb.path).unwrap_or_default()
}

/// One directory entry the popover can navigate to.
#[derive(Clone, Debug)]
struct Entry {
    name: String,
    path: String,
    is_dir: bool,
}

/// Read one level of the path's directory, directories first and then
/// alphabetically — the same order the Files tree uses.
fn entries_of(dir: &str) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<Entry> = read
        .flatten()
        .map(|entry| {
            let path = entry.path();
            // `DirEntry::file_type` uses the directory entry's own type on
            // most filesystems; only a symlink needs a metadata follow so a
            // linked folder still behaves like one.
            let is_dir = match entry.file_type() {
                Ok(kind) if kind.is_symlink() => path.is_dir(),
                Ok(kind) => kind.is_dir(),
                Err(_) => path.is_dir(),
            };
            Entry {
                name: entry.file_name().to_string_lossy().to_string(),
                path: goble_ui::path_util::normalize(&path.to_string_lossy()),
                is_dir,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}

/// Split the absolute `path` into the root/folder/file crumbs the topbar
/// draws. Inside `workspace_root` the row starts at the workspace's own name
/// and every following label is the relative component; outside it the row is
/// the absolute path.
fn crumbs_for(path: &str, workspace_root: &str) -> Vec<Crumb> {
    crumbs_for_at(path, workspace_root, Instant::now())
}

/// The clock-driven form of [`crumbs_for`], with the component `is_dir` answers
/// throttled through the frame's breadcrumb cache.
fn crumbs_for_at(path: &str, workspace_root: &str, now: Instant) -> Vec<Crumb> {
    use goble_ui::path_util;
    let normalized_path = path_util::normalize(path);
    let normalized_root = path_util::normalize(workspace_root);
    let inside_workspace = !normalized_root.is_empty()
        && path_util::is_within(&normalized_root, &normalized_path);

    let split_parts = |relative: &str| -> Vec<String> {
        relative
            .split(path_util::is_separator)
            .filter(|part| !part.is_empty())
            .map(ToString::to_string)
            .collect()
    };

    let (root_path, root_label, parts): (String, String, Vec<String>) = if inside_workspace {
        let relative =
            path_util::strip_prefix(&normalized_path, &normalized_root).unwrap_or_default();
        (
            normalized_root.clone(),
            label_of(&normalized_root),
            split_parts(&relative),
        )
    } else if path_util::is_absolute(&normalized_path) {
        let root = path_util::root(&normalized_path);
        let relative = path_util::strip_prefix(&normalized_path, &root).unwrap_or_default();
        (root.clone(), root, split_parts(&relative))
    } else {
        (
            String::new(),
            label_of(workspace_root),
            split_parts(&normalized_path),
        )
    };

    let mut crumbs = vec![Crumb {
        label: root_label,
        path: root_path.clone(),
        is_dir: true,
        current: false,
        root: true,
    }];
    let mut prefix = root_path;
    for (index, part) in parts.iter().enumerate() {
        prefix = if prefix.is_empty() {
            part.clone()
        } else {
            path_util::join(&prefix, part)
        };
        let last = index + 1 == parts.len();
        let is_dir = !last
            || CRUMB_CACHE.with(|cache| cache.borrow_mut().is_dir(&prefix, now));
        crumbs.push(Crumb {
            label: label_of(part),
            path: prefix.clone(),
            is_dir,
            current: last,
            root: false,
        });
    }
    // The root crumb is current only when the path is the workspace itself
    // (a File tab normally names a file, but a restored/edge path can be a
    // folder).
    if crumbs.len() == 1 {
        if let Some(first) = crumbs.first_mut() {
            first.current = normalized_path == normalized_root
                || path_util::is_root(&normalized_path);
        }
    }
    crumbs
}

/// The trigger label: the segment text. The current entry is drawn in primary
/// ink; every other segment is secondary ink with the standard hover band. The
/// segment itself opens its sibling menu, so it draws no disclosure glyph: the
/// row is the path UI, not a dropdown, and a caret there would read as a second
/// control beside every folder name.
fn trigger(app: &AppContext, crumb: &Crumb) -> Box<dyn Element> {
    let token = if crumb.current {
        ColorToken::Text
    } else {
        ColorToken::Muted
    };
    let weight = if crumb.current {
        FontWeight::Medium
    } else {
        FontWeight::Regular
    };
    let label = Text::new(crumb.label.clone())
        .with_font_size(CRUMB_FONT_SIZE)
        .with_weight(weight)
        .with_theme_color(token, app)
        .with_max_lines(1)
        .finish();
    let content = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(label)
        .finish();
    HoverRow::new(content)
        .with_padding(EdgeInsets::new(
            CRUMB_PADDING_X,
            CRUMB_PADDING_Y,
            CRUMB_PADDING_X,
            CRUMB_PADDING_Y,
        ))
        .with_corner_radius(5.0)
        .with_hover_token(ColorToken::Selected)
        .with_selected(crumb.current)
        .finish()
}

/// One segment as a real menu: the panel lists the crumb's siblings, the
/// current entry is marked, and choosing a row navigates this tab.
fn crumb_menu(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    crumb: &Crumb,
    open: Rc<RefCell<bool>>,
) -> Box<dyn Element> {
    let directory = listing_directory(crumb);
    // A closed popover draws no rows, so its directory is not listed until the
    // trigger actually opens it. While open, the listing is reused for the
    // short cache window instead of re-reading on every frame.
    let is_open = *open.borrow();
    let entries = if is_open {
        CRUMB_CACHE.with(|cache| cache.borrow_mut().entries(&directory, Instant::now()))
    } else {
        Vec::new()
    };
    let open_file = actions.on_open_file_side.clone();
    let reveal_folder = actions.on_reveal_side_folder.clone();
    let current_path = crumb.path.clone();
    let mut items = Vec::new();
    if entries.is_empty() {
        items.push(PopupMenuItem::new("No entries in this folder").disabled());
    }
    for entry in entries {
        let path = entry.path.clone();
        let is_dir = entry.is_dir;
        let open_file = Rc::clone(&open_file);
        let reveal_folder = Rc::clone(&reveal_folder);
        let icon = if is_dir {
            "folder"
        } else {
            goble_ui::elements::file_icon_name(&entry.name)
        };
        items.push(
            PopupMenuItem::new(entry.name)
                .with_icon(icon)
                .selected_if(path == current_path)
                .with_on_select(move || {
                    if is_dir {
                        (reveal_folder.borrow_mut())(path.clone());
                    } else {
                        (open_file.borrow_mut())(path.clone());
                    }
                }),
        );
    }
    let menu = PopupMenu::new(trigger(app, crumb), items)
        .with_position(PopupMenuPosition::Below)
        .with_max_width(320.0)
        .with_max_visible_rows(12)
        .with_max_height(popover::max_height(state.window_size.y))
        .with_window_width(state.window_size.x)
        .with_menu_id("chrome.file-breadcrumb")
        .with_open(open)
        .finish();
    TopLayer::new(menu).finish()
}

/// The breadcrumb slot's one-line fallback: when the full segment row does not
/// fit, the row is replaced by a single path run that keeps the file name on
/// the right and gets a leading ellipsis. The full row is measured unbounded so
/// its natural width is known before deciding; the fallback is then bounded by
/// the slot, so it can never paint over the trailing controls.
struct BreadcrumbTitle {
    full: Box<dyn Element>,
    fallback: Box<dyn Element>,
    fits: bool,
    full_size: Vector2F,
    fallback_size: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl BreadcrumbTitle {
    fn new(full: Box<dyn Element>, path: String, app: &AppContext) -> Self {
        Self {
            full,
            fallback: crate::ui::path_text::left_clipped(
                path,
                CRUMB_FONT_SIZE,
                1.2,
                ColorToken::Text,
                app,
            ),
            fits: true,
            full_size: Vector2F::zero(),
            fallback_size: Vector2F::zero(),
            size: None,
            origin: None,
        }
    }
}

impl Element for BreadcrumbTitle {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        // Measure the real segment row at its natural width. The topbar gives
        // it a finite slice, but the row itself is laid out unbounded so a long
        // path does not wrap or squeeze the popover triggers.
        self.full_size = self.full.layout(
            SizeConstraint::new(
                Vector2F::zero(),
                vec2f(f32::INFINITY, constraint.max.y.max(0.0)),
            ),
            ctx,
            app,
        );
        let available = constraint.max.x;
        self.fits = !available.is_finite() || self.full_size.x <= available + 0.01;
        if self.fits {
            self.size = Some(self.full_size);
            return self.full_size;
        }
        let width = available.max(0.0);
        self.fallback_size = self.fallback.layout(
            SizeConstraint::new(vec2f(width, 0.0), vec2f(width, constraint.max.y.max(0.0))),
            ctx,
            app,
        );
        let size = vec2f(width, self.full_size.y.max(self.fallback_size.y));
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        if self.fits {
            self.full.paint(origin, ctx, app);
        } else {
            let y = origin.y + ((size.y - self.fallback_size.y) / 2.0).max(0.0);
            self.fallback.paint(vec2f(origin.x, y), ctx, app);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &goble_ui::event::DispatchedEvent,
        ctx: &mut goble_ui::elements::EventContext,
        app: &AppContext,
    ) -> bool {
        if self.fits {
            self.full.dispatch_event(event, ctx, app)
        } else {
            false
        }
    }

    fn wants_animation(&self) -> bool {
        self.fits && self.full.wants_animation()
    }
}

/// The path the fallback draws: the same labels the segment row shows, joined
/// as one path (`~/src/main.rs`), not the raw absolute path.
fn path_of(crumbs: &[Crumb]) -> String {
    let mut out = String::new();
    for (index, crumb) in crumbs.iter().enumerate() {
        if index == 0 {
            out.push_str(&crumb.label);
        } else {
            out = goble_ui::path_util::join(&out, &crumb.label);
        }
    }
    out
}

/// Build the breadcrumb row for `path`. The File tab's topbar puts this in its
/// expanding title slot, so the trailing action icons stay at the panel edge.
pub(crate) fn build_file_breadcrumbs(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    path: &str,
) -> Box<dyn Element> {
    forget_other_files(path);
    let crumbs = crumbs_for(path, &state.composer_path);
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(1.0);
    for (index, crumb) in crumbs.iter().enumerate() {
        if index > 0 {
            row = row.with_child(
                Icon::new("chevron-right")
                    .with_size(CRUMB_CHEVRON)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        }
        row = row.with_child(crumb_menu(
            app,
            state,
            actions,
            crumb,
            menu_open(path, index),
        ));
    }
    Box::new(BreadcrumbTitle::new(row.finish(), path_of(&crumbs), app))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1346: in the home workspace the root crumb reads `~`, not the user's
    /// absolute home path, and the file is still relative to that root.
    #[test]
    fn the_home_workspace_root_crumb_reads_as_tilde() {
        let Some(home) = crate::state::home_directory() else {
            return;
        };
        let crumbs = crumbs_for(&format!("{home}/notes.md"), &home);
        assert_eq!(crumbs[0].label, "~", "the home root is `~`: {crumbs:?}");
        assert!(
            !crumbs[0].label.contains('/'),
            "no absolute path: {crumbs:?}"
        );
        assert_eq!(
            crumbs.last().map(|crumb| crumb.label.as_str()),
            Some("notes.md")
        );
    }

    /// 1680: a breadcrumb row that does not fit the topbar slot is replaced by
    /// one left-clipped path run. The file name stays at the right and the run
    /// never extends past the slot the trailing controls leave.
    #[test]
    fn a_long_breadcrumb_title_clips_from_the_left_and_keeps_the_file_name() {
        use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
        use goble_ui::geometry::vec2f;
        use goble_ui::render::{RenderCommand, Renderer};

        let app = AppContext::default();
        let full = Flex::row()
            .with_child(Text::new("~").with_font_size(CRUMB_FONT_SIZE).finish())
            .with_child(Text::new("src").with_font_size(CRUMB_FONT_SIZE).finish())
            .with_child(
                Text::new("file_breadcrumbs.rs")
                    .with_font_size(CRUMB_FONT_SIZE)
                    .finish(),
            )
            .finish();
        let path = "~/Projects/goble/apps/desktop/src/ui/file_breadcrumbs.rs".to_string();
        let mut title: Box<dyn Element> = Box::new(BreadcrumbTitle::new(full, path.clone(), &app));
        let size = title.layout(
            SizeConstraint::loose(vec2f(140.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size.x, 140.0, "the fallback fills the topbar slot");
        let mut ctx = PaintContext::new(Renderer::new());
        title.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let labels: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels.len(),
            1,
            "one fallback run, not the segments: {labels:?}"
        );
        let label = &labels[0];
        assert!(label.starts_with('…'), "leading ellipsis: {label:?}");
        assert!(
            label.ends_with("file_breadcrumbs.rs"),
            "the file name stays visible: {label:?}"
        );
        assert_ne!(label, &path);
    }

    /// The short path keeps the interactive segment row.
    #[test]
    fn a_short_breadcrumb_title_keeps_its_segments() {
        use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
        use goble_ui::geometry::vec2f;
        use goble_ui::render::{RenderCommand, Renderer};

        let app = AppContext::default();
        let full = Flex::row()
            .with_child(Text::new("src").with_font_size(CRUMB_FONT_SIZE).finish())
            .with_child(
                Text::new("main.rs")
                    .with_font_size(CRUMB_FONT_SIZE)
                    .finish(),
            )
            .finish();
        let mut title: Box<dyn Element> = Box::new(BreadcrumbTitle::new(
            full,
            "~/src/main.rs".to_string(),
            &app,
        ));
        let _ = title.layout(
            SizeConstraint::loose(vec2f(400.0, 40.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        title.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        for expected in ["src", "main.rs"] {
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawText { text, .. } if text == expected
                )),
                "the short path keeps its {expected:?} segment: {commands:?}"
            );
        }
    }

    #[test]
    fn breadcrumb_stats_and_listings_are_throttled_by_the_cache_window() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("notes.md"), "x").unwrap();
        let root = dir.path().to_string_lossy().to_string();
        let t0 = Instant::now();

        let mut cache = BreadcrumbCache::default();
        let first = cache.entries(&root, t0);
        assert_eq!(cache.listing_reads, 1);
        let again = cache.entries(&root, t0 + Duration::from_millis(10));
        assert_eq!(cache.listing_reads, 1, "fresh listing is reused");
        assert_eq!(again.len(), first.len());

        // A file created inside the window is not listed until it expires.
        std::fs::write(dir.path().join("later.md"), "y").unwrap();
        let cached = cache.entries(&root, t0 + Duration::from_millis(20));
        assert!(cached.iter().all(|entry| entry.name != "later.md"));
        assert_eq!(cache.listing_reads, 1);
        let refreshed = cache.entries(
            &root,
            t0 + CRUMB_CACHE_TTL + Duration::from_millis(1),
        );
        assert!(refreshed.iter().any(|entry| entry.name == "later.md"));
        assert_eq!(cache.listing_reads, 2, "listing refreshes after the window");

        let src = dir.path().join("src");
        let src_s = src.to_string_lossy().to_string();
        assert!(cache.is_dir(&src_s, t0));
        assert!(cache.is_dir(&src_s, t0 + Duration::from_millis(10)));
        assert_eq!(cache.stat_reads, 1, "a fresh stat answer is reused");
        std::fs::remove_dir(&src).unwrap();
        assert!(cache.is_dir(&src_s, t0 + Duration::from_millis(20)));
        assert_eq!(cache.stat_reads, 1);
        assert!(!cache.is_dir(
            &src_s,
            t0 + CRUMB_CACHE_TTL + Duration::from_millis(1)
        ));
        assert_eq!(cache.stat_reads, 2);

        // The derived crumbs use the same throttled path classification.
        let file = dir.path().join("notes.md");
        let crumbs = crumbs_for_at(&file.to_string_lossy(), &root, t0);
        assert!(!crumbs.last().expect("file crumb").is_dir);
    }

    #[test]
    fn a_workspace_path_splits_into_root_folders_and_file() {
        let root = std::env::temp_dir();
        let root_s = root.to_string_lossy().to_string();
        let path = root.join("src").join("ui").join("chrome.rs");
        let path_s = path.to_string_lossy().to_string();
        let crumbs = crumbs_for(&path_s, &root_s);
        assert_eq!(crumbs.len(), 4, "{crumbs:?}");
        assert!(crumbs[0].root && crumbs[0].current == false);
        assert_eq!(crumbs[1].label, "src");
        assert_eq!(crumbs[2].label, "ui");
        assert_eq!(crumbs[3].label, "chrome.rs");
        assert!(crumbs[3].current);
        assert!(!crumbs[3].is_dir || !path.exists());
        assert!(crumbs[1].path.ends_with("/src"));
        assert!(crumbs[3].path.ends_with("/src/ui/chrome.rs"));
    }

    #[test]
    fn a_path_outside_the_workspace_starts_at_slash() {
        let crumbs = crumbs_for("/opt/other/file.txt", "/home/me/workspace");
        assert_eq!(crumbs[0].path, "/");
        assert_eq!(crumbs[0].label, "/");
        assert_eq!(crumbs[1].label, "opt");
        assert_eq!(crumbs.last().map(|c| c.label.as_str()), Some("file.txt"));
    }

    #[test]
    fn windows_drive_paths_split_inside_and_outside_the_workspace() {
        let crumbs = crumbs_for(
            r"C:\Users\me\project\src\ui\main.rs",
            r"C:\Users\me\project",
        );
        assert_eq!(crumbs.len(), 4, "{crumbs:?}");
        assert_eq!(crumbs[0].path, r"C:\Users\me\project");
        assert_eq!(crumbs[0].label, "project");
        assert_eq!(crumbs[1].path, r"C:\Users\me\project\src");
        assert_eq!(crumbs[2].label, "ui");
        assert_eq!(crumbs[3].label, "main.rs");
        assert_eq!(crumbs[3].path, r"C:\Users\me\project\src\ui\main.rs");
        assert!(crumbs[3].current);
        assert_eq!(
            listing_directory(crumbs.last().expect("file crumb")),
            r"C:\Users\me\project\src\ui"
        );

        let crumbs = crumbs_for(r"D:\work\other\file.txt", r"C:\Users\me\project");
        assert_eq!(crumbs[0].path, r"D:\");
        assert_eq!(crumbs[0].label, r"D:\");
        assert_eq!(crumbs[1].label, "work");
        assert_eq!(crumbs.last().map(|c| c.label.as_str()), Some("file.txt"));
        assert_eq!(
            path_of(&crumbs),
            r"D:\work\other\file.txt",
            "the fallback join keeps drive separators"
        );
    }

    #[test]
    fn mixed_separator_and_unc_paths_build_breadcrumbs() {
        let crumbs = crumbs_for(
            "C:/Users/me/project/src\\ui/main.rs",
            "C:\\Users\\me\\project\\",
        );
        assert_eq!(crumbs[0].path, r"C:\Users\me\project");
        assert_eq!(
            crumbs.last().map(|c| c.path.as_str()),
            Some(r"C:\Users\me\project\src\ui\main.rs")
        );
        assert_eq!(crumbs[2].label, "ui");

        let crumbs = crumbs_for(
            r"\\server\share\team\project\src\main.rs",
            r"\\server\share\team\project",
        );
        assert_eq!(crumbs[0].path, r"\\server\share\team\project");
        assert_eq!(crumbs[0].label, "project");
        assert_eq!(crumbs[1].label, "src");
        assert_eq!(crumbs[2].label, "main.rs");
        assert_eq!(
            listing_directory(crumbs.last().expect("file crumb")),
            r"\\server\share\team\project\src"
        );
    }

    #[test]
    fn the_popover_lists_the_sibling_entries() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("README.md"), "x").unwrap();
        let crumbs = crumbs_for(
            &dir.path().join("src").to_string_lossy(),
            &dir.path().to_string_lossy(),
        );
        let listing = listing_directory(crumbs.last().expect("the src crumb"));
        let entries = entries_of(&listing);
        let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["src", "README.md"]);
        assert!(entries[0].is_dir);
        assert_eq!(listing, dir.path().to_string_lossy());
        assert!(entries.iter().all(|entry| entry.path != crumbs[0].path));
    }

    /// 1375: a shown breadcrumb is the path segment itself, with no extra
    /// down-arrow menu affordance beside it. The segment still opens its
    /// sibling menu on click; it just does not advertise that with a caret.
    #[test]
    fn a_breadcrumb_segment_draws_no_disclosure_chevron() {
        use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
        use goble_ui::geometry::vec2f;
        use goble_ui::render::{RenderCommand, Renderer};

        let app = AppContext::default();
        let crumb = Crumb {
            label: "chrome.rs".to_string(),
            path: "/tmp/src/ui/chrome.rs".to_string(),
            is_dir: false,
            current: true,
            root: false,
        };
        let mut trigger = trigger(&app, &crumb);
        let _ = trigger.layout(
            SizeConstraint::loose(vec2f(400.0, 60.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        trigger.paint(vec2f(0.0, 0.0), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "chrome.rs"
            )),
            "the segment's label is drawn: {commands:?}"
        );
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "chevron-down"
            )),
            "the path segment draws no menu caret: {commands:?}"
        );
    }
}
