//! The sidebar's project explorer: the active pane's working directory as a real
//! file tree.
//!
//! Reading is warp-new's: one directory level at a time, read when the directory
//! is opened and remembered until it is closed again. Nothing is read per frame,
//! so a tree left open costs no disk at all.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use goble_ui::elements::{
    file_icon_name, AppContext, Axis, ConstrainedBox, Container, CrossAxisAlignment, EdgeInsets,
    Element, Empty, Expanded, Flex, HoverRow, Icon, IconButton, MainAxisSize, Scrollable, Text,
    Tooltip, TooltipPosition,
};
use goble_ui::theme::{ColorToken, SpacingToken};
use goble_ui::vec2f;

use super::file_menu;
use super::{ExplorerRow, UiActions, UiSnapshot};
use crate::remote_backend::{DirSlot, RemoteBackend};

/// How far one level of the tree indents its rows, in pixels. The same 16pt per
/// level warp-new indents by, and the width of each of the row's two leading
/// icon slots, so the two columns line up at every depth.
const INDENT: f32 = 16.0;
/// The file-name size. warp-new draws its tree items at 14pt, larger than the
/// sidebar's own list rows: the tree is the one place a sidebar row is a file.
const ITEM_FONT_SIZE: f32 = 14.0;
/// The space between a row's columns: the chevron to the icon, the icon to the
/// name (warp-new's own 4 and 8).
const CHEVRON_GAP: f32 = 4.0;
const ICON_GAP: f32 = 8.0;
/// The chevron glyph itself, inside the 16pt slot it shares with the icon of
/// the column beside it.
const CHEVRON_SIZE: f32 = 12.0;
/// The row's own vertical padding, above and below the 16pt icon slot.
const ITEM_PADDING: f32 = 4.0;
/// The height every row's content occupies, whatever it carries. The icon slot
/// and the name are 16pt tall; a file row's trailing control and the root row's
/// collapse-all control are 20pt. Fixing the content height here is what makes
/// every row — root, folder and file — the same 28pt row.
const ROW_CONTENT_HEIGHT: f32 = 20.0;
/// The highlight's corner radius, the reference tree's own 4pt.
const ROW_RADIUS: f32 = 4.0;

/// One entry of a directory listing.
#[derive(Clone, Debug)]
struct Entry {
    name: String,
    path: String,
    is_dir: bool,
}

/// The children of `dir`: directories first, then files, each alphabetical. A
/// name that starts with a dot is listed like any other. Nothing is named here
/// to leave out, because a directory is read only when it is opened: a tree as
/// large as `.git` costs one row until the user expands it.
fn children(dir: &str) -> Vec<Entry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        // Use the directory entry's own kind; only a symlink pays a metadata
        // follow so a linked folder still opens like a folder.
        let is_dir = match entry.file_type() {
            Ok(kind) if kind.is_symlink() => path.is_dir(),
            Ok(kind) => kind.is_dir(),
            Err(_) => path.is_dir(),
        };
        out.push(Entry {
            name,
            is_dir,
            path: goble_ui::path_util::normalize(&path.to_string_lossy()),
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// The name drawn on the root row: the working directory's own last segment,
/// never its absolute path. A filesystem root (`/`) has no segment to draw, so
/// it keeps its path — the one case where the path is the name.
pub(crate) fn root_display_name(root: &str) -> String {
    // 1346: the home fallback's root reads `~`, the same label the composer
    // and breadcrumbs give it; any other directory keeps its own last segment.
    let shown = crate::state::display_path(root);
    let name = goble_ui::path_util::basename(&shown);
    if name.is_empty() {
        shown
    } else {
        name.to_string()
    }
}

/// Every directory under `root`, recursively, for the root row's "expand all".
/// Symlinks are not followed: a link back up the tree would otherwise make the
/// walk endless. A directory that cannot be read is skipped, exactly as the
/// lazy tree skips it.
pub(crate) fn all_directories(root: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut pending = vec![PathBuf::from(root)];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                continue;
            }
            out.insert(goble_ui::path_util::normalize(&path.to_string_lossy()));
            pending.push(path);
        }
    }
    out
}

/// The shared hover-cell key of the tree's sticky root row. It is prefixed so
/// it can never collide with a real row's absolute path.
fn root_hover_key(root: &str) -> String {
    format!("root:{root}")
}

/// The entries of every directory the open tree has read, so a frame that opens
/// nothing reads nothing.
#[derive(Default)]
pub struct ExplorerCache {
    /// The root the listings describe. A different root drops them all.
    root: String,
    listings: HashMap<String, Vec<Entry>>,
    /// The last flattened rows and the expansion that produced them: a frame
    /// with the same root and expansion clones the rows instead of walking the
    /// listing map again.
    row_cache: Option<RowCache>,
    /// How many directory listings were actually read, so tests can tell a
    /// cached frame from a disk read.
    directory_reads: usize,
}

struct RowCache {
    root: String,
    /// The sorted expanded paths this row list was flattened for.
    expanded: Vec<String>,
    rows: Vec<ExplorerRow>,
}

impl ExplorerCache {
    /// The rows of `root` with the directories in `expanded` open. Only an open
    /// explorer reads the disk, and only for directories it has not read since
    /// they were opened; closing the explorer drops everything, so it is fresh
    /// the next time it is opened. A directory closed and opened again is read
    /// again, which is how a file created in the meantime appears.
    pub fn rows(&mut self, root: &str, expanded: &HashSet<String>, open: bool) -> Vec<ExplorerRow> {
        self.rows_with_remote(None, root, expanded, open)
    }

    /// As [`Self::rows`], listing directories through the remote daemon
    /// transport when `remote` is set (never the local filesystem).
    pub fn rows_with_remote(
        &mut self,
        remote: Option<&RemoteBackend>,
        root: &str,
        expanded: &HashSet<String>,
        open: bool,
    ) -> Vec<ExplorerRow> {
        use goble_ui::path_util;
        if !open {
            self.root.clear();
            self.listings.clear();
            self.row_cache = None;
            return Vec::new();
        }
        let root = path_util::normalize(root);
        let expanded: HashSet<String> = expanded
            .iter()
            .map(|path| path_util::normalize(path))
            .collect();
        if self.root != root {
            self.root = root.clone();
            self.listings.clear();
            self.row_cache = None;
        }
        let mut expanded_key: Vec<String> = expanded.iter().cloned().collect();
        expanded_key.sort();
        if let Some(cached) = &self.row_cache {
            if cached.root == root && cached.expanded == expanded_key {
                return cached.rows.clone();
            }
        }
        let mut rows = Vec::new();
        self.flatten_with_remote(remote, &root, 0, &expanded, &mut rows);
        if remote.is_none() {
            self.listings
                .retain(|path, _| path == &root || expanded.contains(path));
        }
        self.row_cache = Some(RowCache {
            root,
            expanded: expanded_key,
            rows: rows.clone(),
        });
        rows
    }

    fn flatten(
        &mut self,
        dir: &str,
        depth: usize,
        expanded: &HashSet<String>,
        rows: &mut Vec<ExplorerRow>,
    ) {
        self.flatten_with_remote(None, dir, depth, expanded, rows);
    }

    fn flatten_with_remote(
        &mut self,
        remote: Option<&RemoteBackend>,
        dir: &str,
        depth: usize,
        expanded: &HashSet<String>,
        rows: &mut Vec<ExplorerRow>,
    ) {
        let entries = if let Some(remote) = remote {
            match remote.dir_state(dir) {
                DirSlot::Ready(entries) => {
                    let mut list: Vec<Entry> = entries
                        .into_iter()
                        .map(|entry| Entry {
                            name: entry.name,
                            path: goble_ui::path_util::normalize(&entry.path),
                            is_dir: entry.is_dir,
                        })
                        .collect();
                    list.sort_by(|a, b| {
                        b.is_dir
                            .cmp(&a.is_dir)
                            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                            .then_with(|| a.name.cmp(&b.name))
                    });
                    list
                }
                DirSlot::Loading | DirSlot::Error(_) => Vec::new(),
            }
        } else {
            if !self.listings.contains_key(dir) {
                self.directory_reads += 1;
                self.listings.insert(dir.to_string(), children(dir));
            }
            match self.listings.get(dir) {
                Some(entries) => entries.clone(),
                None => Vec::new(),
            }
        };
        for entry in entries {
            let is_open = entry.is_dir && expanded.contains(&entry.path);
            rows.push(ExplorerRow {
                path: entry.path.clone(),
                name: entry.name,
                depth,
                is_dir: entry.is_dir,
                expanded: is_open,
            });
            if is_open {
                self.flatten_with_remote(remote, &entry.path, depth + 1, expanded, rows);
            }
        }
    }
}

/// One row's leading run: the depth spacer, the disclosure slot, the type icon
/// and the name. Every row — the sticky root included — is built from this, so
/// the chevron, icon, text size and horizontal alignment are the same at every
/// depth. `depth` counts the indent only; the root row passes 0 and its direct
/// children pass 1.
fn row_line(
    app: &AppContext,
    color: ColorToken,
    depth: usize,
    is_dir: bool,
    expanded: bool,
    name: &str,
) -> Box<dyn Element> {
    let mut line = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(0.0)
        // A zero-width spacer of the row's content height: it makes every row
        // (a folder with no trailing control, a file row with one) the same
        // height, and the cross-axis centring puts the name on that centre.
        .with_child(
            Empty::new()
                .with_size(vec2f(0.0, ROW_CONTENT_HEIGHT))
                .finish(),
        );
    // The reference tree's row recipe: a spacer for the depth, the chevron's
    // 16pt slot, the gap after it, the icon's 16pt slot, the gap after that,
    // then the name. Every column is a fixed box so the icon and the name line
    // up at every depth, whether the row is a file or a directory.
    if depth > 0 {
        line = line.with_child(fixed(depth as f32 * INDENT));
    }
    // The chevron is the row's own control: a directory shows which way it
    // opens, a file keeps the slot (empty) so every name lines up in one column
    // at every depth.
    line = line.with_child(if is_dir {
        // The glyph inset to the middle of the slot, as the reference tree
        // draws it inside its own 16x16 box.
        Container::new(
            Icon::new(if expanded {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .with_size(CHEVRON_SIZE)
            .with_theme_color(color, app)
            .finish(),
        )
        .with_padding(EdgeInsets::uniform((INDENT - CHEVRON_SIZE) / 2.0))
        .finish()
    } else {
        fixed(INDENT)
    });
    line = line.with_child(fixed(CHEVRON_GAP));
    let file_icon: Box<dyn Element> = if is_dir {
        // One folder glyph for both states, as the reference tool's tree draws
        // it: the chevron beside it is what says whether the directory is open.
        Icon::new("folder")
            .with_size(16.0)
            .with_theme_color(color, app)
            .finish()
    } else {
        // 665: file types keep their multi-colour brand marks.
        crate::ui::reviewer::FileTypeIcon::new(crate::ui::reviewer::file_type_icon(name), 16.0)
            .finish()
    };
    line = line.with_child(
        ConstrainedBox::new(file_icon)
            .with_width(INDENT)
            .with_height(INDENT)
            .finish(),
    );
    line = line.with_child(fixed(ICON_GAP));
    line = line.with_child(
        // A directory's name is drawn like a file's: the reference tool gives
        // folders no colour of their own, so the row's three parts share one
        // colour and the icons carry the folder/file difference.
        Text::new(name.to_string())
            .with_theme_color(color, app)
            .with_font_size(ITEM_FONT_SIZE)
            .with_max_lines(1)
            .finish(),
    );
    line.finish()
}

/// The explorer: which directory the tree shows, then the tree itself.
///
/// A directory row opens and closes it. A file row opens that file in a pane of
/// its own beside the active one (the reference tool's editor pane), leaving
/// whatever the user was typing in the input alone.
pub(crate) fn build_explorer(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let on_toggle_dir = actions.on_toggle_explorer_dir.clone();
    let on_open_file = actions.on_explorer_file_click.clone();

    let mut list = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        // Rows sit flush: the reference tree's list has no spacing between its
        // items, the rows' own padding is what separates them.
        .with_spacing(0.0);
    if state.explorer_root.is_empty() {
        list = list.with_child(hint(app, "No working directory yet."));
    } else if state.explorer_rows.is_empty() {
        list = list.with_child(hint(app, "This directory has nothing to show."));
    }
    for row in &state.explorer_rows {
        let path = row.path.clone();
        // The reference tree gives a row one colour: its chevron, its icon and
        // its name are all the 60% font colour at rest and the main 90% one
        // while the pointer is over the row. Hover itself is known only while
        // the previous frame paints, so this is the row the pointer reached one
        // frame ago — the move that reached it already asked for that frame.
        let hovered = state.explorer_hover.borrow().as_deref() == Some(row.path.as_str());
        let row_color = if hovered {
            ColorToken::Text
        } else {
            ColorToken::Muted
        };
        // The root row above the list is the tree's own parent, so a top-level
        // entry sits one indent in under it.
        let line = row_line(
            app,
            row_color,
            row.depth + 1,
            row.is_dir,
            row.expanded,
            &row.name,
        );

        let on_toggle_dir = on_toggle_dir.clone();
        let on_open_file = on_open_file.clone();
        let on_file_menu = actions.on_file_menu.clone();
        let is_dir = row.is_dir;
        let menu_path = path.clone();
        let file_hint = crate::state::display_path(&path);
        // A file row's press opens it docked. Floating is not a row affordance:
        // that action lives only in the row's right-click menu, so the row keeps
        // its full width for the name.
        let content = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(Expanded::new(line).finish());
        let mut row = HoverRow::new(content.finish())
            .with_padding(EdgeInsets::new(
                crate::ui::reviewer::FILE_ROW_INSET,
                ITEM_PADDING,
                crate::ui::reviewer::FILE_ROW_INSET,
                ITEM_PADDING,
            ))
            .with_corner_radius(ROW_RADIUS)
            // 1384: the tree answers the pointer by brightening its own ink,
            // never by painting a grey band behind the row.
            .without_hover_band()
            .with_hover_key(state.explorer_hover.clone(), path.clone())
            .with_on_click(move || {
                if is_dir {
                    (on_toggle_dir.borrow_mut())(path.clone());
                } else {
                    (on_open_file.borrow_mut())(path.clone());
                }
            })
            .finish();
        // Only a file carries the tooltip that names where it lives: a
        // directory's own row in the tree already says which one it is, and the
        // chip over it just repeats the indent the eye can follow.
        if !is_dir {
            row = Tooltip::new(row, file_hint)
                .with_position(TooltipPosition::Below)
                .finish();
        }
        // A right press on a file or folder row opens the shared context menu
        // at the pointer; the row's own press still opens the file or folds the
        // folder. A folder gets the same wrapper as a file, so Copy folder path
        // and Show in Finder are reachable from every row of the tree.
        let menu_path = menu_path.clone();
        row = file_menu::context_click(
            row,
            Rc::new(RefCell::new(move |at| {
                (on_file_menu.borrow_mut())(menu_path.clone(), menu_path.clone(), at);
            })),
        );
        list = list.with_child(row);
    }

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        // The root row sits flush on the list: no gap, so the first scrolled
        // row starts directly under the pinned row instead of peeking through.
        .with_spacing(0.0);
    // The root row is the tree's own header, drawn outside the scroll region so
    // it stays pinned while the list under it moves. It is the same row recipe
    // as every entry — chevron, folder icon and name at the same metrics — with
    // the folder's *name* only (`tmp`, never `/tmp/...`), and it folds the whole
    // tree: a press collapses every open folder, or opens them all when none
    // is open.
    if !state.explorer_root.is_empty() {
        let hover_key = root_hover_key(&state.explorer_root);
        let hovered = state.explorer_hover.borrow().as_deref() == Some(hover_key.as_str());
        let root_color = if hovered {
            ColorToken::Text
        } else {
            ColorToken::Muted
        };
        let line = row_line(
            app,
            root_color,
            0,
            true,
            state.explorer_root_expanded,
            &root_display_name(&state.explorer_root),
        );
        let mut content = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(Expanded::new(line).finish());
        // The explicit collapse-all control: the root row is already the
        // whole-tree disclosure, and this trailing button names the action and
        // gives it a target that never has to guess the disclosure direction.
        let on_collapse_all = actions.on_toggle_explorer_all.clone();
        content = content.with_child(
            Tooltip::new(
                IconButton::new(
                    Icon::new("chevrons-up-down")
                        .with_size(12.0)
                        .with_theme_color(root_color, app)
                        .finish(),
                )
                .with_size(vec2f(20.0, 20.0))
                .with_on_click(move || (on_collapse_all.borrow_mut())())
                .finish(),
                if state.explorer_root_expanded {
                    "Collapse all"
                } else {
                    "Expand all"
                },
            )
            .with_position(TooltipPosition::Below)
            .finish(),
        );
        let on_toggle_all = actions.on_toggle_explorer_all.clone();
        let root_menu_path = state.explorer_root.clone();
        let on_root_menu = actions.on_file_menu.clone();
        let root_row = HoverRow::new(content.finish())
            .with_padding(EdgeInsets::new(
                crate::ui::reviewer::FILE_ROW_INSET,
                ITEM_PADDING,
                crate::ui::reviewer::FILE_ROW_INSET,
                ITEM_PADDING,
            ))
            .with_corner_radius(ROW_RADIUS)
            // 1384: root row, same text-only hover as the entries below it.
            .without_hover_band()
            .with_hover_key(state.explorer_hover.clone(), hover_key)
            .with_on_click(move || (on_toggle_all.borrow_mut())())
            .finish();
        // The root row is a folder too: its context menu copies the root path
        // and reveals the root in the platform's file manager.
        column = column.with_child(file_menu::context_click(
            root_row,
            Rc::new(RefCell::new(move |at| {
                (on_root_menu.borrow_mut())(
                    root_menu_path.clone(),
                    root_menu_path.clone(),
                    at,
                );
            })),
        ));
    }
    column = column.with_child(
        Expanded::new(
            Scrollable::new(list.finish(), Axis::Vertical)
                .with_state(state.explorer_scroll.clone())
                .finish(),
        )
        .finish(),
    );
    column.finish()
}

/// An invisible box `width` wide: a row's column that draws nothing (the
/// indent, a gap, the chevron slot of a file). Sized on the `Empty` itself
/// because a `ConstrainedBox` around one measures the empty box — 0 wide — and
/// would collapse the column it was meant to hold open.
fn fixed(width: f32) -> Box<dyn Element> {
    Empty::new().with_size(vec2f(width, 0.0)).finish()
}

/// A muted line that says why the tree has nothing to show.
fn hint(app: &AppContext, text: &str) -> Box<dyn Element> {
    let xs = app.theme.spacing_px(SpacingToken::Xs);
    Container::new(
        Text::new(text)
            .with_font_size(11.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_padding(EdgeInsets::uniform(xs))
    .finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1323: the root row draws the working directory's own name, never its
    /// absolute path. A filesystem root has no last segment, so it keeps its
    /// path as the one name it can draw.
    #[test]
    fn the_root_row_names_only_the_folder() {
        // 1346: the home workspace itself is the one root named `~`.
        if let Some(home) = crate::state::home_directory() {
            assert_eq!(root_display_name(&home), "~");
            assert_eq!(root_display_name(&format!("{home}/")), "~");
        }
        assert_eq!(root_display_name("/tmp"), "tmp");
        assert_eq!(root_display_name("/tmp/"), "tmp");
        assert_eq!(root_display_name("/Users/me/work/goble"), "goble");
        assert_eq!(root_display_name("/"), "/");
        for root in ["/tmp", "/tmp/", "/Users/me/work/goble"] {
            assert!(
                !root_display_name(root).contains('/'),
                "{root} keeps its parents"
            );
        }
        assert_eq!(root_display_name(r"C:\work\goble"), "goble");
        assert_eq!(root_display_name(r"C:\work\goble\"), "goble");
        assert_eq!(root_display_name(r"C:\"), r"C:\");
        assert_eq!(
            root_display_name(r"\\server\share\team\goble"),
            "goble"
        );
    }

    /// 1325: the root row's expand-all is every directory under the root,
    /// recursively. Symlinks are not followed (a link back up the tree would
    /// otherwise loop), and a directory that cannot be read is skipped.
    #[test]
    fn expand_all_collects_every_directory_without_following_symlinks() {
        let home = tempfile::tempdir().expect("temp home");
        std::fs::create_dir_all(home.path().join("src").join("ui")).unwrap();
        std::fs::create_dir_all(home.path().join("docs")).unwrap();
        std::fs::write(home.path().join("src").join("main.rs"), "fn main() {}").unwrap();
        let root = home.path().to_string_lossy().to_string();
        let dirs = all_directories(&root);
        for wanted in ["src", "src/ui", "docs"] {
            assert!(
                dirs.contains(&home.path().join(wanted).to_string_lossy().to_string()),
                "expand-all includes {wanted}: {dirs:?}"
            );
        }
        assert!(
            !dirs.contains(&root),
            "the root itself is not one of its own children"
        );

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.path(), home.path().join("loop")).unwrap();
            let dirs = all_directories(&root);
            assert!(
                !dirs.contains(&home.path().join("loop").to_string_lossy().to_string()),
                "a symlinked directory is not followed: {dirs:?}"
            );
            assert!(
                dirs.len() <= 3,
                "the walk did not follow the loop: {dirs:?}"
            );
        }
    }

    #[test]
    fn a_closed_explorer_reads_nothing_and_a_root_change_drops_the_listings() {
        let home = tempfile::tempdir().expect("temp home");
        std::fs::create_dir(home.path().join("src")).unwrap();
        std::fs::write(home.path().join("Cargo.toml"), "[package]").unwrap();
        let root = home.path().to_string_lossy().to_string();

        let mut cache = ExplorerCache::default();
        assert!(cache.rows(&root, &HashSet::new(), false).is_empty());

        let rows = cache.rows(&root, &HashSet::new(), true);
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec!["src", "Cargo.toml"], "directories first");
        assert!(rows.iter().all(|row| row.depth == 0));

        // Opening `src` draws its children one level in; an empty directory adds
        // no rows, and the rows say it is open.
        let mut expanded = HashSet::new();
        expanded.insert(rows[0].path.clone());
        let again = cache.rows(&root, &expanded, true);
        assert_eq!(again.len(), rows.len());
        assert!(again[0].expanded, "the open directory says so");

        // A different root forgets the previous tree entirely.
        let other = tempfile::tempdir().expect("temp home");
        std::fs::write(other.path().join("notes.md"), "hi").unwrap();
        let rows = cache.rows(&other.path().to_string_lossy(), &HashSet::new(), true);
        assert_eq!(rows.len(), 1, "only the new root's entries: {rows:?}");
        assert_eq!(rows[0].name, "notes.md");
        assert!(!rows[0].is_dir);
    }

    #[test]
    fn repeated_explorer_frames_clone_cached_rows_without_reading_the_disk() {
        let home = tempfile::tempdir().expect("temp home");
        std::fs::create_dir(home.path().join("src")).unwrap();
        std::fs::write(home.path().join("Cargo.toml"), "[package]").unwrap();
        let root = home.path().to_string_lossy().to_string();

        let mut cache = ExplorerCache::default();
        let mut expanded = HashSet::new();
        let first = cache.rows(&root, &expanded, true);
        let reads_after_first = cache.directory_reads;
        assert_eq!(reads_after_first, 1, "the root is listed once");
        for _ in 0..5 {
            let again = cache.rows(&root, &expanded, true);
            assert_eq!(again.len(), first.len());
        }
        assert_eq!(
            cache.directory_reads, reads_after_first,
            "an unchanged frame reads no directory and only clones the rows"
        );

        expanded.insert(home.path().join("src").to_string_lossy().to_string());
        let opened = cache.rows(&root, &expanded, true);
        assert_eq!(cache.directory_reads, reads_after_first + 1);
        assert!(opened.iter().any(|row| row.name == "src" && row.expanded));

        // Closing the explorer drops the cache, so reopening reads fresh.
        assert!(cache.rows(&root, &expanded, false).is_empty());
        let reopened = cache.rows(&root, &expanded, true);
        assert!(!reopened.is_empty());
        assert!(
            cache.directory_reads > reads_after_first + 1,
            "reopening re-reads the tree"
        );
    }

    /// A directory that cannot be read is a tree with nothing in it, not a
    /// failure. (Kept from `a_hidden_entry_is_not_a_row_and_an_unreadable_directory_shows_nothing`,
    /// whose other half — hidden entries are left out — no longer holds.)
    #[test]
    fn an_unreadable_directory_shows_nothing() {
        let mut cache = ExplorerCache::default();
        assert!(
            cache
                .rows("/definitely/not/a/directory", &HashSet::new(), true)
                .is_empty(),
            "a directory that cannot be read shows nothing rather than a failure"
        );
    }

    /// A name that starts with a dot is a row like any other: a dot directory is
    /// a directory the tree opens, a dot file is a file it opens, and both keep
    /// the listing's order — directories first, then files, each case-insensitive
    /// alphabetical. `.git` is in the list too: the walk reads one level at a
    /// time, so naming it to hide it would buy nothing the lazy read has not
    /// already.
    #[test]
    fn a_hidden_directory_and_a_hidden_file_are_rows_like_any_other() {
        let home = tempfile::tempdir().expect("temp home");
        for dir in [".config", ".git", "src", "Zed"] {
            std::fs::create_dir(home.path().join(dir)).unwrap();
        }
        for file in [".gitignore", "Cargo.toml", "notes.md"] {
            std::fs::write(home.path().join(file), "").unwrap();
        }

        let mut cache = ExplorerCache::default();
        let rows = cache.rows(&home.path().to_string_lossy(), &HashSet::new(), true);
        let drawn: Vec<(&str, bool)> = rows
            .iter()
            .map(|row| (row.name.as_str(), row.is_dir))
            .collect();
        assert_eq!(
            drawn,
            vec![
                (".config", true),
                (".git", true),
                ("src", true),
                ("Zed", true),
                (".gitignore", false),
                ("Cargo.toml", false),
                ("notes.md", false),
            ],
            "hidden entries are listed in the tree's own order"
        );
        assert!(rows.iter().all(|row| row.depth == 0));
    }

    /// A dot file draws an icon the atlas has. `.gitignore` has one dot, so its
    /// whole name reads as an extension no type matches: a plain document, not
    /// the fallback cross an unregistered icon name would draw.
    #[test]
    fn a_hidden_name_draws_a_registered_icon() {
        for name in [".gitignore", ".env", ".config", ".eslintrc.json", ".hidden"] {
            let icon = file_icon_name(name);
            assert!(
                goble_ui::platform::icon_atlas::is_registered(icon),
                "{name} draws {icon}, which is not in the icon atlas"
            );
        }
        assert_eq!(file_icon_name(".gitignore"), "file", "an absent extension");
        assert_eq!(
            file_icon_name(".eslintrc.json"),
            "file-json",
            "a dot name has a type too"
        );
    }

    /// A hidden directory opens and closes like any other: its children are the
    /// rows under it while it is expanded, and gone once it is not.
    #[test]
    fn expanding_a_hidden_directory_draws_its_children_under_it() {
        let home = tempfile::tempdir().expect("temp home");
        std::fs::create_dir_all(home.path().join(".config").join("goble")).unwrap();
        std::fs::write(home.path().join(".config").join("config.toml"), "x = 1").unwrap();
        std::fs::write(home.path().join(".gitignore"), "target").unwrap();
        let root = home.path().to_string_lossy().to_string();

        let mut cache = ExplorerCache::default();
        let mut expanded = HashSet::new();
        expanded.insert(home.path().join(".config").to_string_lossy().to_string());
        let rows = cache.rows(&root, &expanded, true);
        let drawn: Vec<(String, usize)> = rows
            .iter()
            .map(|row| (row.name.clone(), row.depth))
            .collect();
        assert_eq!(
            drawn,
            vec![
                (".config".to_string(), 0),
                ("goble".to_string(), 1),
                ("config.toml".to_string(), 1),
                (".gitignore".to_string(), 0),
            ]
        );
        assert!(
            rows[0].is_dir && rows[0].expanded,
            "the open dot directory says so"
        );

        expanded.clear();
        let rows = cache.rows(&root, &expanded, true);
        let drawn: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(
            drawn,
            vec![".config", ".gitignore"],
            "the closed directory hides its children"
        );
    }

    /// 1292: rows carry only the entry's file name. The full path lives on the
    /// row's `path` for actions, but the tree never draws the parents.
    #[test]
    fn nested_rows_draw_only_the_file_name() {
        let home = tempfile::tempdir().expect("temp home");
        std::fs::create_dir_all(home.path().join("a").join("b").join("c")).unwrap();
        std::fs::write(home.path().join("a/b/c/deep.rs"), "fn deep() {}").unwrap();
        let root = home.path().to_string_lossy().to_string();
        let mut expanded = HashSet::new();
        for dir in ["a", "a/b", "a/b/c"] {
            expanded.insert(home.path().join(dir).to_string_lossy().to_string());
        }
        let rows = ExplorerCache::default().rows(&root, &expanded, true);
        let deep = rows
            .iter()
            .find(|row| row.path.ends_with("a/b/c/deep.rs"))
            .expect("the nested file is a row");
        assert_eq!(deep.name, "deep.rs", "the drawn name is the basename");
        assert_eq!(deep.depth, 3);
        for row in &rows {
            assert!(
                !row.name.contains('/') && !row.name.contains(&root),
                "no row draws a path or parent: {:?}",
                row.name
            );
        }
    }

    /// Opening a subdirectory draws its children one level in, and closing it
    /// Opening a subdirectory draws its children one level in, and closing it
    /// takes them away again.
    #[test]
    fn expanding_a_directory_draws_its_children_under_it() {
        let home = tempfile::tempdir().expect("temp home");
        std::fs::create_dir_all(home.path().join("src").join("ui")).unwrap();
        std::fs::write(home.path().join("src").join("main.rs"), "fn main() {}").unwrap();
        let root = home.path().to_string_lossy().to_string();

        let mut cache = ExplorerCache::default();
        let mut expanded = HashSet::new();
        expanded.insert(home.path().join("src").to_string_lossy().to_string());
        let rows = cache.rows(&root, &expanded, true);
        let drawn: Vec<(String, usize)> = rows
            .iter()
            .map(|row| (row.name.clone(), row.depth))
            .collect();
        assert_eq!(
            drawn,
            vec![
                ("src".to_string(), 0),
                ("ui".to_string(), 1),
                ("main.rs".to_string(), 1),
            ]
        );

        expanded.clear();
        let rows = cache.rows(&root, &expanded, true);
        assert_eq!(rows.len(), 1, "the closed directory hides its children");
    }

    /// 1374: a tree row has no trailing "open in floating panel" control. The
    /// action is reachable from the row's right-click menu, not from a button
    /// on the row, so the real tree's frame draws no float glyph on the file
    /// row's line.
    #[test]
    fn a_file_row_draws_no_floating_panel_control() {
        use std::sync::Arc;

        use goble_ui::elements::{LayoutContext, PaintContext, SizeConstraint};
        use goble_ui::geometry::vec2f;
        use goble_ui::render::{RenderCommand, Renderer};

        use crate::root_view::RootView;
        use crate::state::SideTabKind;

        let workspace = tempfile::tempdir().expect("temp workspace");
        std::fs::write(workspace.path().join("main.rs"), "fn main() {}\n").unwrap();
        let root_path = workspace.path().to_string_lossy().to_string();
        let store_dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(goble_desktop_service::DesktopState::new(
            goble_core::store::Store::open_in_memory().expect("in-memory store"),
            goble_desktop_service::ThreadStore::new(store_dir.path()).expect("thread store"),
        ));
        let app = AppContext::default();
        app.set_window_size(vec2f(1200.0, 900.0));
        let view = RootView::new(&app, &desktop, None);
        {
            let state = view.state_rc();
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.crons_open = false;
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.5;
            s.set_active_pane_path(root_path.clone());
            s.open_file_tab(
                workspace
                    .path()
                    .join("main.rs")
                    .to_string_lossy()
                    .to_string(),
            );
            s.side_file_tree_open = true;
            *s.side_file_tree_width.borrow_mut() = 260.0;
            s.active_side_tab = s
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
            s.ensure_pane_controls();
        }
        let mut root: Box<dyn Element> = Box::new(view);
        let _ = root.layout(
            SizeConstraint::loose(vec2f(1200.0, 900.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut ctx = PaintContext::new(Renderer::new());
        root.paint(goble_ui::geometry::Vector2F::zero(), &mut ctx, &app);
        let commands = ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default();
        let row_y = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if text == "main.rs" && (*font_size - ITEM_FONT_SIZE).abs() < 0.01 => {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("the side file tree draws the main.rs row");
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "fullscreen-enter" && (origin.y - row_y).abs() < 12.0
            )),
            "the file row has no floating-panel control on its line: {commands:?}"
        );
    }
}
