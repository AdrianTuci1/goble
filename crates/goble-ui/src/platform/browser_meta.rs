//! The Browser tab's live page metadata: document title and favicon.
//!
//! The platform WebView owns the page, but the app's tab chip and URL pill are
//! drawn by the element tree. The Wry event-loop handlers write this shared
//! record (see [`crate::platform::window`]); the UI reads it once per frame.
//! Keeping it in one cloneable handle is what lets a title or favicon arrive
//! without the Browser tab being rebuilt or reopened.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The document title and favicon of the page the native WebView is showing.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BrowserMeta {
    /// The page URL the WebView actually committed, which can differ from the
    /// address the user typed after a redirect or an in-page link.
    pub page_url: String,
    /// `document.title` as the page last reported it. Empty while a new page
    /// has no title yet, which is when the UI falls back to the hostname.
    pub title: String,
    /// The page's favicon, once the page has supplied one.
    pub favicon: Option<BrowserFavicon>,
    /// Whether the native WebView can move back in its own history. The winit
    /// loop refreshes it from Wry after every frame, so the Browser topbar's
    /// Back control is disabled exactly when the platform says there is no
    /// previous page.
    #[serde(default)]
    pub can_go_back: bool,
    /// Whether the native WebView can move forward in its own history.
    #[serde(default)]
    pub can_go_forward: bool,
    /// Whether the platform WebView has been created successfully in this run.
    /// `false` while the feature is compiled out, before the first attempt,
    /// or after creation failed (for example a missing WebView2 Runtime).
    #[serde(default)]
    pub native_available: bool,
    /// Why the platform WebView could not be created when the feature is
    /// compiled in but the runtime or display is absent. `None` before the
    /// first attempt and once a WebView succeeds.
    #[serde(default)]
    pub unavailable_reason: Option<String>,
}

/// One decoded favicon ready to be drawn as a square image.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BrowserFavicon {
    /// Stable cache key: the icon URL the page named (or the derived
    /// `/favicon.ico`).
    pub source: String,
    pub width: u32,
    pub height: u32,
    /// Changes whenever the pixels for `source` change, so the texture cache
    /// re-uploads a favicon that was replaced in place.
    pub frame_seq: u64,
    /// RGBA8, `width * height * 4` bytes. Corners are rounded and transparent,
    /// so the chip never needs a white plate behind it.
    pub data: Arc<[u8]>,
}

impl BrowserMeta {
    /// A new page is loading at `url`: drop the previous title and favicon so
    /// the chip falls back to the new hostname until the page reports itself.
    pub fn start_page(&mut self, url: &str) {
        self.page_url = url.trim().to_string();
        self.title.clear();
        self.favicon = None;
    }

    /// Record a title from the platform WebView. Empty titles are kept empty:
    /// the label's hostname fallback is the UI's decision, not the page's.
    pub fn set_title(&mut self, title: &str) {
        self.title = title.trim().to_string();
    }

    /// The page navigated to `url`. If the URL is genuinely new, clear the old
    /// page's title and icon; a reload of the same URL keeps the current ones
    /// until the page reports replacements.
    pub fn note_page_url(&mut self, url: &str) {
        let url = url.trim();
        if url.is_empty() {
            return;
        }
        if self.page_url.is_empty() || !same_page(&self.page_url, url) {
            self.start_page(url);
        }
    }

    /// The platform WebView was created successfully; any earlier runtime
    /// failure reason no longer applies.
    pub fn mark_native_available(&mut self) {
        self.native_available = true;
        self.unavailable_reason = None;
    }

    /// The platform WebView could not be created (missing WebView2 Runtime,
    /// no X11 display, ...). The Browser tab shows this honest reason instead
    /// of pretending the build has no webview feature at all.
    pub fn mark_native_unavailable(&mut self, reason: impl Into<String>) {
        self.native_available = false;
        self.unavailable_reason = Some(reason.into());
    }

    /// The Browser tab closed and its WebView was destroyed: the next open
    /// starts a fresh creation attempt.
    pub fn clear_native_status(&mut self) {
        self.native_available = false;
        self.unavailable_reason = None;
    }
}

/// What the Browser tab's chip and content label say. A page title wins; a
/// page with no title names its host (`google.com`); a blank URL is the only
/// case that says `Browser`.
pub fn page_label(title: &str, address: &str) -> String {
    if address.trim().is_empty() {
        return "Browser".to_string();
    }
    let title = title.trim();
    if !title.is_empty() {
        return title.to_string();
    }
    hostname(address).unwrap_or_else(|| "Browser".to_string())
}

/// The host a URL names, with the scheme, user info, port, path, query,
/// fragment and a leading `www.` removed. `None` for a URL with no host (a
/// blank address, `file:`, `about:blank`, ...).
pub fn hostname(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rest = if let Some((scheme, rest)) = trimmed.split_once("://") {
        if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
            return None;
        }
        rest
    } else {
        if trimmed.starts_with("about:")
            || trimmed.starts_with("data:")
            || trimmed.starts_with("file:")
            || trimmed.starts_with("mailto:")
        {
            return None;
        }
        trimmed
    };
    // User info (`user:pass@host`) is not part of the host.
    let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    let end = rest
        .find(|ch| matches!(ch, '/' | '?' | '#'))
        .unwrap_or(rest.len());
    let authority = &rest[..end];
    // IPv6 literals are bracketed; everything else drops its port.
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        stripped.split(']').next().unwrap_or(stripped)
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

/// Whether two page URLs name the same page for metadata purposes. Trailing
/// slashes, schemes, `www.` and fragments do not start a new page; a query
/// string does.
pub fn same_page(left: &str, right: &str) -> bool {
    normalize_page(left) == normalize_page(right)
}

fn normalize_page(url: &str) -> String {
    let url = url.trim();
    let url = url.split('#').next().unwrap_or(url);
    let url = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let url = url.strip_prefix("www.").unwrap_or(url);
    url.trim_end_matches('/').to_ascii_lowercase()
}

/// Decode the data URL a page's favicon fetch posts over IPC. The corners are
/// rounded here, in the alpha channel, so the image can be drawn at 14 pt with
/// no background plate (`RenderCommand::DrawImage` is rectangular).
pub fn favicon_from_data_url(data_url: &str, source: &str) -> Option<BrowserFavicon> {
    let (_, encoded) = data_url.split_once(',')?;
    let bytes = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        encoded.trim(),
    )
    .ok()?;
    // A favicon is tiny; refuse a payload that is not (a wrong MIME or a page
    // that streamed something else through the fetch).
    if bytes.is_empty() || bytes.len() > 512 * 1024 {
        return None;
    }
    let decoded = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    // Crop to the centre square, then cap the stored size: a 256 px touch icon
    // gains nothing at 14 pt and would be uploaded at four times the pixels.
    let side = width.min(height);
    let cropped =
        image::imageops::crop_imm(&decoded, (width - side) / 2, (height - side) / 2, side, side)
            .to_image();
    let target = side.min(64);
    let mut resized = if target == side {
        cropped
    } else {
        image::imageops::resize(&cropped, target, target, image::imageops::FilterType::Lanczos3)
    };
    round_corners(&mut resized, target as f32 * 0.22);
    static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
    Some(BrowserFavicon {
        source: source.to_string(),
        width: target,
        height: target,
        frame_seq: NEXT_SEQ.fetch_add(1, Ordering::Relaxed),
        data: Arc::from(resized.into_raw().into_boxed_slice()),
    })
}

/// Zero the alpha outside a rounded square. A single coverage sample at the
/// pixel centre is enough at favicon size; the chip draws it at 14 pt.
fn round_corners(image: &mut image::RgbaImage, radius: f32) {
    let width = image.width() as f32;
    let height = image.height() as f32;
    let radius = radius.clamp(0.0, width.min(height) / 2.0);
    for y in 0..image.height() {
        for x in 0..image.width() {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let cx = px.clamp(radius, width - radius);
            let cy = py.clamp(radius, height - radius);
            let dx = px - cx;
            let dy = py - cy;
            if dx * dx + dy * dy > radius * radius {
                let pixel = image.get_pixel_mut(x, y);
                pixel.0[3] = 0;
            }
        }
    }
}

/// Apply one `window.ipc.postMessage` payload from the page's favicon script.
/// Returns whether the record changed. `frame_url` is the URL the platform
/// reports for the frame that sent the message; a late icon from a page we
/// already navigated away from is refused.
pub fn apply_favicon_ipc(meta: &mut BrowserMeta, payload: &str, frame_url: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return false;
    };
    if value.get("kind").and_then(|kind| kind.as_str()) != Some("favicon") {
        return false;
    }
    let page = value
        .get("page")
        .and_then(|page| page.as_str())
        .unwrap_or_default();
    if !page.is_empty() && !frame_url.is_empty() && !same_page(page, frame_url) {
        return false;
    }
    if meta.page_url.is_empty() {
        meta.page_url = page.to_string();
    }
    let icon = value.get("icon").and_then(|icon| icon.as_str());
    let favicon = value
        .get("data")
        .and_then(|data| data.as_str())
        .filter(|data| data.starts_with("data:"))
        .and_then(|data| favicon_from_data_url(data, icon.unwrap_or(&meta.page_url)));
    let changed = meta.favicon != favicon;
    meta.favicon = favicon;
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    #[test]
    fn the_label_is_the_page_title_then_the_host_then_browser() {
        assert_eq!(
            page_label("Google", "https://www.google.com/"),
            "Google"
        );
        assert_eq!(page_label("", "https://www.google.com/"), "google.com");
        assert_eq!(page_label("   ", "https://example.com:8443/a?b=1"), "example.com");
        assert_eq!(page_label("", ""), "Browser");
        assert_eq!(page_label("Google", ""), "Browser");
        assert_eq!(page_label("", "   "), "Browser");
    }

    #[test]
    fn a_host_strips_scheme_userinfo_port_path_and_www() {
        assert_eq!(hostname("https://www.google.com/"), Some("google.com".into()));
        assert_eq!(
            hostname("http://user:pa@news.example.org:8080/a/b?q=1#top"),
            Some("news.example.org".into())
        );
        assert_eq!(hostname("https://[2001:db8::1]/x"), Some("2001:db8::1".into()));
        assert_eq!(hostname("google.com/search"), Some("google.com".into()));
        assert_eq!(hostname("about:blank"), None);
        assert_eq!(hostname("file:///tmp/a.html"), None);
        assert_eq!(hostname("https://"), None);
        assert_eq!(hostname(""), None);
    }

    #[test]
    fn native_runtime_status_tracks_failure_and_recovery() {
        let mut meta = BrowserMeta::default();
        assert!(!meta.native_available);
        assert!(meta.unavailable_reason.is_none());
        meta.mark_native_unavailable("WebView2 Runtime is not installed");
        assert!(!meta.native_available);
        assert_eq!(
            meta.unavailable_reason.as_deref(),
            Some("WebView2 Runtime is not installed")
        );
        meta.mark_native_available();
        assert!(meta.native_available);
        assert!(meta.unavailable_reason.is_none());
        meta.clear_native_status();
        assert!(!meta.native_available);
        assert!(meta.unavailable_reason.is_none());
    }

    #[test]
    fn a_new_page_clears_the_previous_title_and_favicon() {
        let mut meta = BrowserMeta::default();
        meta.start_page("https://google.com/");
        meta.set_title("Google");
        assert_eq!(meta.title, "Google");
        meta.start_page("https://example.com/");
        assert_eq!(meta.page_url, "https://example.com/");
        assert_eq!(meta.title, "");
        assert!(meta.favicon.is_none());
        // A reload of the same page keeps what is already known.
        meta.set_title("Example Domain");
        meta.note_page_url("https://example.com/");
        assert_eq!(meta.title, "Example Domain");
        // A redirect clears it.
        meta.note_page_url("https://example.com/landing");
        assert_eq!(meta.title, "");
    }

    fn png_data_url(width: u32, height: u32) -> String {
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 120, 255])
        });
        let mut png = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut png),
                image::ImageFormat::Png,
            )
            .expect("encode the test icon");
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        )
    }

    #[test]
    fn a_data_url_decodes_to_a_square_rgba_icon_with_rounded_transparent_corners() {
        let favicon =
            favicon_from_data_url(&png_data_url(20, 40), "https://example.com/favicon.ico")
                .expect("the test icon decodes");
        assert_eq!(favicon.source, "https://example.com/favicon.ico");
        assert_eq!(favicon.width, favicon.height, "cropped to a square");
        assert_eq!(
            favicon.data.len() as u32,
            favicon.width * favicon.height * 4,
            "RGBA8"
        );
        let alpha = |x: u32, y: u32| {
            let index = ((y * favicon.width + x) * 4 + 3) as usize;
            favicon.data[index]
        };
        assert_eq!(alpha(0, 0), 0, "the top-left corner is transparent");
        assert_eq!(
            alpha(favicon.width - 1, favicon.height - 1),
            0,
            "the bottom-right corner is transparent"
        );
        assert_eq!(
            alpha(favicon.width / 2, favicon.height / 2),
            255,
            "the icon body stays opaque"
        );
    }

    #[test]
    fn the_favicon_ipc_is_refused_for_a_page_the_frame_has_left() {
        let mut meta = BrowserMeta::default();
        meta.start_page("https://example.com/");
        let payload = format!(
            r#"{{"kind":"favicon","page":"https://example.com/","icon":"https://example.com/favicon.ico","data":"{}"}}"#,
            png_data_url(16, 16)
        );
        assert!(apply_favicon_ipc(
            &mut meta,
            &payload,
            "https://example.com/"
        ));
        assert!(meta.favicon.is_some());

        let stale = payload.replace("https://example.com/", "https://old.example/");
        assert!(
            !apply_favicon_ipc(&mut meta, &stale, "https://example.com/next"),
            "a late icon from the previous page is ignored"
        );
    }
}
