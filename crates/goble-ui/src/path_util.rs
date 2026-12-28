//! Separator-aware path helpers shared by the UI and app state.
//!
//! The app renders paths that come from more than one place — the local host,
//! a remote shell, a git diff, a model mention — so string code cannot assume
//! `/` is the separator. These helpers accept both `/` and `\` everywhere and
//! understand Windows drive roots (`C:\`), UNC roots (`\\server\share`) and
//! Unix roots (`/`). They are lexical: they never touch the filesystem, so the
//! same Windows-style path string behaves identically on every platform.

/// Whether `ch` is a path separator on any supported platform.
pub fn is_separator(ch: char) -> bool {
    ch == '/' || ch == '\\'
}

fn is_sep_byte(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

/// Whether `path` begins with a Windows drive prefix (`C:` or `C:\`).
pub fn has_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Whether `path` begins with a UNC prefix (`\\server\share` or
/// `//server/share`).
pub fn is_unc_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && is_sep_byte(bytes[0])
        && is_sep_byte(bytes[1])
        && !is_sep_byte(bytes[2])
}

fn windows_style(path: &str) -> bool {
    has_drive_prefix(path) || path.starts_with('\\') || is_unc_path(path)
}

/// The separator a path should be rendered with. Windows drive/UNC/root-
/// relative paths use `\`; Unix absolute and relative paths use `/`.
pub fn preferred_separator(path: &str) -> char {
    if windows_style(path) {
        '\\'
    } else {
        '/'
    }
}

fn split_root(path: &str) -> (&str, &str) {
    if path.is_empty() {
        return ("", "");
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let root_len = if bytes.len() >= 3 && is_sep_byte(bytes[2]) {
            3
        } else {
            2
        };
        return (&path[..root_len], &path[root_len..]);
    }
    if is_sep_byte(bytes[0]) {
        if bytes.len() >= 3 && is_sep_byte(bytes[1]) && !is_sep_byte(bytes[2]) {
            let mut index = 2;
            while index < bytes.len() && !is_sep_byte(bytes[index]) {
                index += 1;
            }
            if index >= bytes.len() {
                return (path, "");
            }
            let server_end = index;
            while index < bytes.len() && is_sep_byte(bytes[index]) {
                index += 1;
            }
            let share_start = index;
            while index < bytes.len() && !is_sep_byte(bytes[index]) {
                index += 1;
            }
            let share_end = index;
            if share_start == share_end {
                return (&path[..server_end], &path[server_end..]);
            }
            let root = &path[..share_end];
            let rest_start = if share_end < bytes.len() && is_sep_byte(bytes[share_end]) {
                share_end + 1
            } else {
                share_end
            };
            return (root, &path[rest_start..]);
        }
        return (&path[..1], &path[1..]);
    }
    ("", path)
}

fn normalize_root(root: &str, sep: char) -> String {
    if root.is_empty() {
        return String::new();
    }
    let bytes = root.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let mut out = String::new();
        out.push(bytes[0] as char);
        out.push(':');
        if bytes.len() >= 3 && is_sep_byte(bytes[2]) {
            out.push(sep);
        }
        return out;
    }
    if is_sep_byte(bytes[0]) && bytes.len() >= 2 && is_sep_byte(bytes[1]) {
        let parts: Vec<&str> = root
            .split(is_separator)
            .filter(|part| !part.is_empty())
            .collect();
        let mut out = String::new();
        out.push(sep);
        out.push(sep);
        out.push_str(&parts.join(&sep.to_string()));
        return out;
    }
    sep.to_string()
}

/// Whether `path` is absolute on Unix or Windows. A Windows drive-relative
/// spelling (`C:foo`) is not absolute; `C:\foo`, `\\server\share\foo` and
/// `/foo` are.
pub fn is_absolute(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    if has_drive_prefix(path) {
        return path.as_bytes().get(2).is_some_and(|byte| is_sep_byte(*byte));
    }
    is_separator(path.chars().next().unwrap_or('\0'))
}

/// Trim trailing separators while keeping a filesystem root intact (`/`,
/// `C:\`). UNC roots lose only their optional trailing separator.
pub fn trim_trailing_separators(path: &str) -> &str {
    let mut end = path.len();
    while end > 0 {
        let Some(last) = path[..end].chars().next_back() else {
            break;
        };
        if !is_separator(last) {
            break;
        }
        let next = end - last.len_utf8();
        let candidate = &path[..next];
        if candidate.is_empty() {
            break;
        }
        let bytes = candidate.as_bytes();
        if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            break;
        }
        end = next;
    }
    &path[..end]
}

/// Whether a path names a filesystem root (`/`, `C:\`, `\\server\share`).
pub fn is_root(path: &str) -> bool {
    let normalized = normalize(path);
    if normalized.is_empty() {
        return false;
    }
    let (root, rest) = split_root(&normalized);
    !root.is_empty() && rest.trim_matches(is_separator).is_empty()
}

/// Normalize a path lexically: both separator spellings are accepted, repeated
/// separators and `.` segments are removed, `..` is resolved, and the result
/// uses the separator style the path itself implies (`\` for Windows drive/UNC
/// paths, `/` otherwise). Trailing separators are dropped except for `/` and
/// `C:\`.
pub fn normalize(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let sep = preferred_separator(path);
    let (root, rest) = split_root(path);
    let root = normalize_root(root, sep);
    let absolute = is_absolute(path);
    let mut segments: Vec<&str> = Vec::new();
    for segment in rest.split(is_separator) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if let Some(last) = segments.last() {
                if *last != ".." {
                    segments.pop();
                    continue;
                }
            }
            if !absolute {
                segments.push(segment);
            }
            continue;
        }
        segments.push(segment);
    }
    let joined = segments.join(&sep.to_string());
    if root.is_empty() {
        return joined;
    }
    if root.ends_with(is_separator) {
        return format!("{root}{joined}");
    }
    if joined.is_empty() {
        root
    } else if absolute {
        format!("{root}{sep}{joined}")
    } else {
        format!("{root}{joined}")
    }
}

/// The final component of `path`, skipping trailing separators. A filesystem
/// root has no component and returns itself (`/`, `C:\`).
pub fn basename(path: &str) -> &str {
    let trimmed = trim_trailing_separators(path);
    if trimmed.is_empty() {
        return path;
    }
    let start = trimmed
        .rfind(is_separator)
        .map(|index| index + 1)
        .unwrap_or(0);
    let name = &trimmed[start..];
    if name.is_empty() {
        trimmed
    } else {
        name
    }
}

/// The parent directory of `path`, normalized. Returns `None` at a root or for
/// a single relative component.
pub fn parent(path: &str) -> Option<String> {
    let normalized = normalize(path);
    if normalized.is_empty() {
        return None;
    }
    let sep = preferred_separator(&normalized);
    let (root, rest) = split_root(&normalized);
    let rest = rest.trim_matches(is_separator);
    if rest.is_empty() {
        return None;
    }
    let root = normalize_root(root, sep);
    match rest.rfind(is_separator) {
        Some(index) => {
            let parent_rest = &rest[..index];
            if parent_rest.is_empty() {
                if root.is_empty() {
                    None
                } else {
                    Some(root)
                }
            } else if root.is_empty() {
                Some(parent_rest.to_string())
            } else if root.ends_with(is_separator) {
                Some(format!("{root}{parent_rest}"))
            } else {
                Some(format!("{root}{sep}{parent_rest}"))
            }
        }
        None => {
            if root.is_empty() {
                None
            } else {
                Some(root)
            }
        }
    }
}

fn convert_separators(text: &str, sep: char) -> String {
    text.chars()
        .map(|ch| if is_separator(ch) { sep } else { ch })
        .collect()
}

/// Join a relative `child` onto `base` using the base's separator style. An
/// absolute child replaces the base, as `std::path::Path::join` does.
pub fn join(base: &str, child: &str) -> String {
    if child.is_empty() {
        return base.to_string();
    }
    if is_absolute(child) {
        return normalize(child);
    }
    let sep = if base.is_empty() {
        preferred_separator(child)
    } else {
        preferred_separator(base)
    };
    let child = convert_separators(child.trim_start_matches(is_separator), sep);
    if base.is_empty() {
        return child;
    }
    let base_norm = normalize(base);
    if base_norm.ends_with(is_separator) {
        format!("{base_norm}{child}")
    } else if base_norm.len() == 2 && has_drive_prefix(&base_norm) {
        format!("{base_norm}{child}")
    } else {
        format!("{base_norm}{sep}{child}")
    }
}

fn compare_ignore_case(left: &str, right: &str) -> bool {
    windows_style(left) || windows_style(right)
}

/// Whether `path` is `root` itself or lives inside `root` on a component
/// boundary. Windows-style paths compare case-insensitively.
pub fn is_within(root: &str, path: &str) -> bool {
    let root = normalize(root);
    let path = normalize(path);
    if root.is_empty() || path.is_empty() {
        return false;
    }
    let (root, path) = if compare_ignore_case(&root, &path) {
        (root.to_ascii_lowercase(), path.to_ascii_lowercase())
    } else {
        (root, path)
    };
    if path == root {
        return true;
    }
    if root.ends_with(is_separator) {
        return path.starts_with(&root);
    }
    path.strip_prefix(&root)
        .is_some_and(|rest| rest.starts_with(is_separator))
}

/// Strip a path root from `path`, returning the normalized relative tail.
/// Returns `None` when `path` is outside `root`.
pub fn strip_prefix(path: &str, root: &str) -> Option<String> {
    let path_norm = normalize(path);
    let root_norm = normalize(root);
    if root_norm.is_empty() {
        return Some(path_norm);
    }
    if path_norm.is_empty() {
        return None;
    }
    let (path_cmp, root_cmp) = if compare_ignore_case(&path_norm, &root_norm) {
        (path_norm.to_ascii_lowercase(), root_norm.to_ascii_lowercase())
    } else {
        (path_norm.clone(), root_norm.clone())
    };
    if path_cmp == root_cmp {
        return Some(String::new());
    }
    if root_cmp.ends_with(is_separator) {
        return path_norm
            .get(root_norm.len()..)
            .filter(|_| path_cmp.starts_with(&root_cmp))
            .map(str::to_string);
    }
    let rest = path_cmp.strip_prefix(&root_cmp)?;
    if !rest.starts_with(is_separator) {
        return None;
    }
    let start = root_norm.len() + 1;
    path_norm.get(start..).map(str::to_string)
}

/// The components of a path after its root/drive/UNC prefix, ignoring empty
/// segments and `.`.
pub fn components(path: &str) -> Vec<&str> {
    let (_, rest) = split_root(path);
    rest.split(is_separator)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect()
}

/// Whether `path` ends with the component sequence of `suffix`, ignoring
/// separator style.
pub fn ends_with_path(path: &str, suffix: &str) -> bool {
    let path_parts = path
        .split(is_separator)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>();
    let suffix_parts = suffix
        .split(is_separator)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>();
    if suffix_parts.is_empty() || suffix_parts.len() > path_parts.len() {
        return false;
    }
    let start = path_parts.len() - suffix_parts.len();
    let ci = windows_style(path) || windows_style(suffix);
    path_parts[start..]
        .iter()
        .zip(suffix_parts.iter())
        .all(|(left, right)| {
            if ci {
                left.eq_ignore_ascii_case(right)
            } else {
                left == right
            }
        })
}

/// Whether two paths name the same lexical location, ignoring separator style
/// and Windows case.
pub fn same_path(left: &str, right: &str) -> bool {
    let left = normalize(left);
    let right = normalize(right);
    if compare_ignore_case(&left, &right) {
        left.eq_ignore_ascii_case(&right)
    } else {
        left == right
    }
}

/// The root of an absolute path (`/`, `C:\`, `\\server\share`), or empty when
/// `path` is relative.
pub fn root(path: &str) -> String {
    let normalized = normalize(path);
    if normalized.is_empty() || !is_absolute(&normalized) {
        return String::new();
    }
    let sep = preferred_separator(&normalized);
    let (root, _) = split_root(&normalized);
    normalize_root(root, sep)
}

/// Split a trailing `:line` / `:line:col` suffix off `text`, preserving a
/// Windows drive colon or a UNC path. The suffix only counts when the head
/// still looks like a file path (it has a dot) and the trailing fields are
/// decimal numbers.
pub fn split_position_suffix(text: &str) -> (&str, Option<(u32, Option<u32>)>) {
    let mut path = text;
    let mut numbers: Vec<u32> = Vec::new();
    for _ in 0..2 {
        let Some((head, tail)) = path.rsplit_once(':') else {
            break;
        };
        if tail.is_empty()
            || !tail.bytes().all(|byte| byte.is_ascii_digit())
            || !head.contains('.')
        {
            break;
        }
        if has_drive_prefix(head) && head.len() == 2 {
            break;
        }
        let Ok(number) = tail.parse::<u32>() else {
            break;
        };
        path = head;
        numbers.push(number);
    }
    let position = match numbers.as_slice() {
        [] => None,
        [line] => Some((*line, None)),
        [column, line, ..] => Some((*line, Some(*column))),
    };
    (path, position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_drive_unc_and_unix_roots() {
        assert!(is_absolute(r"C:\Users\me\proj"));
        assert!(is_absolute("C:/Users/me/proj"));
        assert!(is_absolute(r"\\server\share\proj"));
        assert!(is_absolute("//server/share/proj"));
        assert!(is_absolute("/tmp/proj"));
        assert!(!is_absolute(r"src\main.rs"));
        assert!(!is_absolute(r"C:relative"));
        assert!(has_drive_prefix("C:/x"));
        assert!(!has_drive_prefix("/x"));
        assert!(is_unc_path(r"\\server\share"));
        assert!(is_unc_path("//server/share"));
        assert_eq!(root(r"C:\Users\me\proj"), r"C:\");
        assert_eq!(root("C:/Users/me/proj"), r"C:\");
        assert_eq!(root(r"\\server\share\proj"), r"\\server\share");
        assert_eq!(root("/tmp/proj"), "/");
        assert_eq!(root("src/main.rs"), "");
        assert!(is_root("/"));
        assert!(is_root(r"C:\"));
        assert!(is_root(r"\\server\share"));
        assert!(!is_root(r"C:\Users"));
    }

    #[test]
    fn basename_and_parent_handle_both_separators_and_roots() {
        assert_eq!(basename("/tmp/proj/src/main.rs"), "main.rs");
        assert_eq!(basename("/tmp/proj/"), "proj");
        assert_eq!(basename(r"C:\Users\me\proj\src\main.rs"), "main.rs");
        assert_eq!(basename(r"C:\Users\me\proj\"), "proj");
        assert_eq!(basename(r"C:\"), r"C:\");
        assert_eq!(basename("/"), "/");
        assert_eq!(basename(r"\\server\share\dir\file.txt"), "file.txt");
        assert_eq!(basename(""), "");

        assert_eq!(parent("/tmp/proj/src/main.rs").as_deref(), Some("/tmp/proj/src"));
        assert_eq!(parent("/tmp").as_deref(), Some("/"));
        assert_eq!(parent("/"), None);
        assert_eq!(parent(r"C:\Users\me\proj").as_deref(), Some(r"C:\Users\me"));
        assert_eq!(parent(r"C:\Users").as_deref(), Some(r"C:\"));
        assert_eq!(parent(r"C:\").as_deref(), None);
        assert_eq!(
            parent(r"\\server\share\proj").as_deref(),
            Some(r"\\server\share")
        );
        assert_eq!(parent(r"\\server\share").as_deref(), None);
        assert_eq!(parent("src/main.rs").as_deref(), Some("src"));
        assert_eq!(parent("main.rs"), None);
    }

    #[test]
    fn normalize_accepts_mixed_separators_drive_unc_and_unix() {
        assert_eq!(normalize(r"C:\Users\me\proj"), r"C:\Users\me\proj");
        assert_eq!(normalize("C:/Users\\me//proj/"), r"C:\Users\me\proj");
        assert_eq!(normalize("C:/"), r"C:\");
        assert_eq!(normalize("C:relative"), "C:relative");
        assert_eq!(normalize(r"\\server\share\dir/"), r"\\server\share\dir");
        assert_eq!(normalize("//server/share//dir\\sub"), r"\\server\share\dir\sub");
        assert_eq!(normalize("/tmp//proj/./src/../lib.rs"), "/tmp/proj/lib.rs");
        assert_eq!(normalize(r"src\ui//main.rs"), "src/ui/main.rs");
        assert_eq!(normalize("~/Projects/../src"), "~/src");
        assert_eq!(normalize(""), "");
        assert_eq!(normalize("../outside.rs"), "../outside.rs");
        assert_eq!(trim_trailing_separators(r"C:\"), r"C:\");
        assert_eq!(trim_trailing_separators(r"C:\Users\"), r"C:\Users");
        assert_eq!(trim_trailing_separators("/"), "/");
    }

    #[test]
    fn join_uses_the_base_separator_style() {
        assert_eq!(join("/tmp/proj", "src/main.rs"), "/tmp/proj/src/main.rs");
        assert_eq!(join("/", "tmp"), "/tmp");
        assert_eq!(join("/tmp/proj", r"src\main.rs"), "/tmp/proj/src/main.rs");
        assert_eq!(join(r"C:\Users\me", "proj/src"), r"C:\Users\me\proj\src");
        assert_eq!(join(r"C:\", "Users"), r"C:\Users");
        assert_eq!(join("C:", "relative"), "C:relative");
        assert_eq!(join(r"\\server\share", "dir/file.txt"), r"\\server\share\dir\file.txt");
        assert_eq!(join("~", ".ssh/config"), "~/.ssh/config");
        assert_eq!(join(r"C:\Users\me", r".ssh\config"), r"C:\Users\me\.ssh\config");
        assert_eq!(join("/tmp", "/abs/file"), "/abs/file");
        assert_eq!(join("", r"src\main.rs"), "src/main.rs");
    }

    #[test]
    fn containment_and_stripping_work_on_drive_unc_and_unix() {
        assert!(is_within("/tmp/proj", "/tmp/proj/src/main.rs"));
        assert!(is_within("/tmp/proj", "/tmp/proj"));
        assert!(!is_within("/tmp/proj", "/tmp/project/src/main.rs"));
        assert!(is_within(r"C:\Users\me\proj", r"C:\Users\me\proj\src\main.rs"));
        assert!(is_within(r"C:\Users\me\proj", r"c:/users/me/proj/src/main.rs"));
        assert!(!is_within(r"C:\Users\me\proj", r"C:\Users\me\proj2\src.rs"));
        assert!(is_within(r"\\server\share\proj", r"\\server\share\proj\src\a.rs"));
        assert!(is_within(r"C:\", r"C:\Users\me"));

        assert_eq!(strip_prefix("/tmp/proj/src/main.rs", "/tmp/proj").as_deref(), Some("src/main.rs"));
        assert_eq!(strip_prefix(r"C:\Work\Proj\src\main.rs", r"c:\work\proj").as_deref(), Some("src\\main.rs"));
        assert_eq!(strip_prefix(r"\\server\share\proj\a.rs", r"\\server\share\proj").as_deref(), Some("a.rs"));
        assert_eq!(strip_prefix("/tmp/other/a.rs", "/tmp/proj"), None);
        assert_eq!(strip_prefix("/tmp/proj", "/tmp/proj").as_deref(), Some(""));
        assert_eq!(same_path("/tmp/a/", "/tmp/a"), true);
        assert_eq!(same_path(r"C:\Users\Me\", r"c:\users\me"), true);
    }

    #[test]
    fn components_and_suffix_checks_ignore_separator_style() {
        assert_eq!(components(r"C:\Work\Proj\src\main.rs"), vec!["Work", "Proj", "src", "main.rs"]);
        assert_eq!(components(r"\\server\share\proj\a.rs"), vec!["proj", "a.rs"]);
        assert_eq!(components("/tmp/proj/a.rs"), vec!["tmp", "proj", "a.rs"]);
        assert!(ends_with_path(r"C:\Work\Proj\.goble\report.md", ".goble/report.md"));
        assert!(ends_with_path("/tmp/proj/.goble/report.md", r".goble\report.md"));
        assert!(!ends_with_path(r"C:\Work\Proj\notes.md", ".goble/report.md"));
    }

    #[test]
    fn split_position_handles_unix_drive_and_unc_paths() {
        assert_eq!(
            split_position_suffix("/tmp/workspace/src/lib.rs:12"),
            ("/tmp/workspace/src/lib.rs", Some((12, None)))
        );
        assert_eq!(
            split_position_suffix(r"C:\Users\me\proj\src\main.rs:42"),
            (r"C:\Users\me\proj\src\main.rs", Some((42, None)))
        );
        assert_eq!(
            split_position_suffix("C:/Users/me/proj/src/main.rs:42:7"),
            ("C:/Users/me/proj/src/main.rs", Some((42, Some(7))))
        );
        assert_eq!(
            split_position_suffix(r"\\server\share\proj\src\main.rs:42:7"),
            (r"\\server\share\proj\src\main.rs", Some((42, Some(7))))
        );
        for unchanged in [
            r"C:\Users\me\proj\src\main.rs",
            "https://x.ai/docs",
            "a:b.rs",
            "src/lib.rs:abc",
            r"C:12",
        ] {
            assert_eq!(
                split_position_suffix(unchanged),
                (unchanged, None),
                "{unchanged:?}"
            );
        }
    }
}
