//! Where a built-in Browser download lands.
//!
//! Wry hands the download-start handler a `PathBuf` already pointing at the
//! OS Downloads folder with a de-duplicated suggested name. The app lets the
//! user configure a different folder in Settings → Browser, so the handler
//! swaps only the directory while keeping a sanitized file name from Wry (or
//! the URL when Wry supplied none).

use std::path::{Path, PathBuf};

/// Resolve the destination for a WebView download.
///
/// `configured_dir` is the folder from Settings → Browser. An empty value
/// keeps Wry's own suggested destination unchanged. Otherwise the file name
/// from `suggested` is kept (never its directory), an existing name receives
/// a numbered suffix instead of overwriting, and the configured directory is
/// created when missing.
pub fn resolve_download_destination(
    configured_dir: &str,
    suggested: &Path,
    url: &str,
) -> Option<PathBuf> {
    let configured = configured_dir.trim();
    if configured.is_empty() {
        return Some(suggested.to_path_buf());
    }
    let file_name = suggested
        .file_name()
        .and_then(|name| sanitize_file_name(&name.to_string_lossy()))
        .or_else(|| file_name_from_url(url))?;
    let dir = Path::new(configured);
    if let Err(error) = std::fs::create_dir_all(dir) {
        log::warn!(
            "browser download directory {configured} could not be created: {error}; keeping the WebView default"
        );
        return Some(suggested.to_path_buf());
    }
    Some(unique_destination(dir, &file_name))
}

/// Reject empty, dot and separator-bearing names; the file name must stay a
/// single path component in the configured directory.
fn sanitize_file_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// A file name derived from the URL's last path segment, or `download` when
/// the URL does not name one (`data:`, `https://example.com/`).
fn file_name_from_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Some("download".to_string());
    }
    let no_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let no_query = no_fragment.split('?').next().unwrap_or(no_fragment);
    let segment = no_query.rsplit('/').next().unwrap_or_default();
    Some(sanitize_file_name(segment).unwrap_or_else(|| "download".to_string()))
}

/// `dir/name`, or `dir/name (1)`, `dir/name (2)`, ... when the name exists.
fn unique_destination(dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(file_name);
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| format!(".{extension}"))
        .unwrap_or_default();
    for index in 1..10_000 {
        let candidate = dir.join(format!("{stem} ({index}){extension}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem} (copy){extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "goble-browser-download-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("create test download dir");
        dir
    }

    #[test]
    fn an_empty_setting_keeps_wrys_suggested_path() {
        let suggested = Path::new("/tmp/downloads/report.pdf");
        assert_eq!(
            resolve_download_destination("", suggested, "https://example.com/report.pdf"),
            Some(suggested.to_path_buf())
        );
        assert_eq!(
            resolve_download_destination("   ", suggested, "https://example.com/report.pdf"),
            Some(suggested.to_path_buf())
        );
    }

    #[test]
    fn the_configured_folder_wins_and_is_created() {
        let parent = temp_dir("configured");
        let dir = parent.join("nested/downloads");
        let suggested = Path::new("/some/other/place/sample.rs");
        let destination = resolve_download_destination(
            dir.to_str().unwrap(),
            suggested,
            "https://example.com/sample.rs",
        )
        .expect("a destination");
        assert_eq!(destination, dir.join("sample.rs"));
        assert!(dir.is_dir(), "the configured folder is created");
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn only_the_file_name_survives_and_collisions_are_numbered() {
        let dir = temp_dir("collision");
        let configured = dir.to_str().unwrap();
        std::fs::write(dir.join("report.pdf"), b"first").unwrap();
        let second = resolve_download_destination(
            configured,
            Path::new("/Users/me/Downloads/../report.pdf"),
            "https://example.com/report.pdf",
        )
        .expect("a destination");
        assert_eq!(second, dir.join("report (1).pdf"));
        std::fs::write(&second, b"second").unwrap();
        let third = resolve_download_destination(
            configured,
            Path::new("report.pdf"),
            "https://example.com/report.pdf",
        )
        .expect("a destination");
        assert_eq!(third, dir.join("report (2).pdf"));
        assert!(second.starts_with(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_name_falls_back_to_the_url_segment_or_download() {
        let dir = temp_dir("noname");
        let configured = dir.to_str().unwrap();
        let from_url = resolve_download_destination(
            configured,
            Path::new("/"),
            "https://example.com/files/archive.tar.gz?raw=1",
        )
        .expect("a destination");
        assert_eq!(from_url, dir.join("archive.tar.gz"));
        let fallback = resolve_download_destination(
            configured,
            Path::new("/"),
            "data:text/plain,hello",
        )
        .expect("a destination");
        assert_eq!(fallback, dir.join("download"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
