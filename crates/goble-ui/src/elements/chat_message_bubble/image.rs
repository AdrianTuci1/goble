//! Markdown images in the transcript.
//!
//! A decoded local image is drawn at DSH's prose size: at most
//! [`IMAGE_MAX_WIDTH`] wide (or the lane's width when narrower) and
//! [`IMAGE_MAX_HEIGHT`] tall, preserving the file's aspect ratio. The corners
//! are cut with the pane-card technique, a 1 px theme border traces the same
//! rounded path, and the alt text follows as a quiet caption.
//!
//! Only local bytes are read: absolute paths, `file://` URLs and the relative
//! destinations a markdown `![alt](path)` parse produces (resolved against the
//! process's working directory). Anything with a network scheme is left to the
//! honest alt-text fallback in [`super::bubble`]; no request is ever made.
//!
//! Decoding runs on a dedicated worker thread and is cached by
//! `(path, mtime, size)` in an LRU bounded to [`IMAGE_CACHE_LIMIT`] entries.
//! The transcript rebuilds its element tree on every frame, so without the
//! cache a single visible screenshot would be decoded again for every paint;
//! the key includes the file's metadata so a rewritten file is decoded afresh.
//! The first frame for a local image draws a placeholder, never the decoder's
//! result on the UI thread; the worker hands the pixels back on a later frame.
//! At the cap the least-recently-used entry is evicted, not the whole map.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::color::ColorU;
use crate::elements::chat_content::ChatAction;
use crate::elements::{
    AppContext, Element, EventContext, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::event::DispatchedEvent;
use crate::geometry::{rectf, vec2f, RectF, Vector2F};
use crate::render::Renderer;
use crate::theme::ColorToken;

/// An image never draws wider than this, even on a wide lane.
pub(super) const IMAGE_MAX_WIDTH: f32 = 360.0;
/// An image never draws taller than this; a tall screenshot shrinks to fit.
pub(super) const IMAGE_MAX_HEIGHT: f32 = 280.0;
/// How far outside the rounded image the corner-cut band reaches. The deepest
/// spandrel of a radius-8 corner is `8 * (sqrt(2) - 1) ≈ 3.3`, so four points
/// reach every corner. The band is clamped on a very small image.
const CORNER_CUT_BAND: f32 = 4.0;
/// The gap between the image and its alt caption.
const CAPTION_GAP: f32 = 6.0;
/// The most decoded images one thread keeps: a transcript rarely shows more,
/// and dropping the map at the cap keeps a long scroll from retaining every
/// screenshot it passed.
const IMAGE_CACHE_LIMIT: usize = 16;

/// What an authored image destination resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ImageTarget {
    /// A local file the element may read.
    Local(PathBuf),
    /// A network-style URL. It is never fetched and always falls back to the
    /// alt-text chip; a click still opens it.
    Remote(String),
}

impl ImageTarget {
    /// The action a click on the image or its fallback chip dispatches: a
    /// local file opens in a file pane, any other URL through the guarded
    /// external opener.
    pub(crate) fn action(&self) -> ChatAction {
        match self {
            Self::Local(path) => ChatAction::OpenFile(path.to_string_lossy().into_owned()),
            Self::Remote(url) => ChatAction::OpenUrl(url.clone()),
        }
    }

}

/// Resolve one authored `![alt](destination)` target.
///
/// `file://` is a local URL; an absolute path is local as written; a relative
/// path (which is what markdown produces for a workspace screenshot) is joined
/// to the process's working directory; every other scheme is remote. Query and
/// fragment suffixes are ignored for local paths, matching the reference's
/// `![alt](path)` handling. A malformed percent escape leaves the URL remote
/// rather than guessing at a filename.
pub(super) fn resolve_image_target(raw: &str) -> ImageTarget {
    let raw = raw.trim();
    if raw.is_empty() {
        return ImageTarget::Remote(raw.to_string());
    }
    // The suffix is only meaningful for a Web URL; a local file name is read
    // up to it, as the reference's local-path resolver does.
    let candidate = raw.split(['?', '#']).next().unwrap_or(raw);
    if let Some(path) = file_url_path(candidate) {
        return ImageTarget::Local(path);
    }
    if candidate.starts_with("file:") {
        // A malformed `file:` URL names no readable local path; leave it to
        // the remote fallback rather than joining the scheme onto the cwd.
        return ImageTarget::Remote(raw.to_string());
    }
    if has_network_scheme(candidate) || candidate.starts_with("//") {
        return ImageTarget::Remote(raw.to_string());
    }
    let decoded = percent_decode(candidate).unwrap_or_else(|| candidate.to_string());
    let path = PathBuf::from(decoded);
    let path = if path.is_absolute() {
        path
    } else if let Some(home) = home_relative(&path) {
        home
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&path))
            .unwrap_or(path)
    };
    ImageTarget::Local(path)
}

/// Expand a leading `~/` against `HOME`, so a markdown path a shell would
/// accept resolves the same way.
fn home_relative(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    let rest = text
        .strip_prefix("~/")
        .or_else(|| text.strip_prefix("~\\"))?;
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let joined = crate::path_util::join(&home.to_string_lossy(), rest);
    Some(PathBuf::from(joined))
}

/// `file:///abs`, `file://localhost/abs` and `file:/abs` all name a local path.
fn file_url_path(url: &str) -> Option<PathBuf> {
    let rest = url
        .strip_prefix("file://")
        .or_else(|| url.strip_prefix("file:"))?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(rest)?;
    let path = PathBuf::from(decoded);
    path.is_absolute().then_some(path)
}

/// `scheme:` other than `file:` means a remote URL, never a Windows drive
/// letter (`C:` is a single letter before the colon).
fn has_network_scheme(candidate: &str) -> bool {
    let Some((scheme, _)) = candidate.split_once(':') else {
        return false;
    };
    if scheme.len() < 2 && scheme.chars().all(|ch| ch.is_ascii_alphabetic()) {
        return false;
    }
    let mut chars = scheme.chars();
    chars.next().is_some_and(|ch| ch.is_ascii_alphabetic())
        && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
}

/// Decode `%XX` escapes once, as a browser does for a local media URL.
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex(bytes.get(index + 1).copied()?)?;
            let low = hex(bytes.get(index + 2).copied()?)?;
            out.push(high << 4 | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// The decoded RGBA8 pixels and the metadata the renderer's texture cache needs.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub data: Arc<[u8]>,
    /// Stable per (path, mtime, size) for a still, or per decoded video frame.
    /// The renderer re-uploads only when this changes.
    pub frame_seq: u64,
    /// The texture cache's key, distinct for each file or frame.
    pub source: String,
    /// Whether any pixel is not fully opaque. The preview then paints the
    /// checkerboard behind the picture rather than a flat neutral fill.
    pub has_alpha: bool,
}

/// Why an image path the viewer recognises could not be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageDecodeError {
    /// The path names nothing on disk.
    Missing,
    /// The path exists but cannot be read as a file.
    Unreadable,
    /// The format is recognised but this build has no decoder for it.
    Unsupported(String),
    /// The decoder ran out of memory or the picture is too large to show.
    TooLarge,
    /// The bytes are not the image the header claimed.
    DecodeFailed,
}

impl std::fmt::Display for ImageDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("The file is missing."),
            Self::Unreadable => f.write_str("The file cannot be read."),
            Self::Unsupported(w) => write!(f, "{w}"),
            Self::TooLarge => f.write_str("The image is too large to preview."),
            Self::DecodeFailed => f.write_str("The image could not be decoded."),
        }
    }
}

impl std::error::Error for ImageDecodeError {}

/// The largest image the preview decodes: 64 megapixels. A larger file is
/// refused rather than allowed to allocate a texture the window cannot draw.
const MAX_IMAGE_PIXELS: u64 = 64 * 1024 * 1024;

/// `(path, mtime nanoseconds, file length)`: the identity of one decode.
#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    path: PathBuf,
    modified: u64,
    length: u64,
}

/// The cache and worker counters for one [`AppContext`]. Deterministic tests
/// read these instead of timing a decode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageCacheStats {
    /// Decoded images currently retained (bounded by [`IMAGE_CACHE_LIMIT`]).
    pub cached: usize,
    /// Decode requests waiting for the worker (or for the next frame to fold
    /// their answer in).
    pub pending: usize,
    /// Remembered decode failures, bounded separately from the image cache.
    pub failed: usize,
    /// Requests that missed the cache and were sent to the decode worker.
    pub decodes_started: u64,
    /// Worker answers folded into the cache or failure map.
    pub decodes_completed: u64,
    /// Decodes that actually ran on the shared decode worker thread.
    pub worker_decodes: u64,
    /// Cache lookups answered by a retained decode.
    pub cache_hits: u64,
    /// Cache lookups that were not a retained decode.
    pub cache_misses: u64,
    /// LRU entries evicted at the cap.
    pub evictions: u64,
}

/// What an image reference resolves to right now on the UI thread.
pub(crate) enum ImageLookup {
    Ready(Arc<DecodedImage>),
    /// A local file exists and its decode is queued; draw a placeholder.
    Pending,
    Failed(ImageDecodeError),
    /// A network-style URL: never fetched, draw the alt fallback.
    Remote,
}

struct CacheEntry {
    image: Arc<DecodedImage>,
    tick: u64,
}

struct FailedEntry {
    error: ImageDecodeError,
    tick: u64,
}

struct DecodeJob {
    key: CacheKey,
    path: PathBuf,
    modified: u64,
    length: u64,
    reply: Sender<DecodeResult>,
}

struct DecodeResult {
    key: CacheKey,
    result: Result<DecodedImage, ImageDecodeError>,
}

/// More remembered failures than any transcript shows at once, without letting
/// a scroll through broken paths grow the map forever.
const FAILED_CACHE_LIMIT: usize = 64;
/// The name of the process-wide decode worker, for diagnostics and tests.
pub const IMAGE_DECODE_THREAD_NAME: &str = "goble-image-decode";
/// The placeholder text shared by the chat and file-view loading states.
pub const LOADING_IMAGE_TEXT: &str = "Loading image…";

static DECODE_WORKER_DECODES: AtomicU64 = AtomicU64::new(0);

fn worker_progress() -> &'static (Mutex<u64>, Condvar) {
    static PROGRESS: OnceLock<(Mutex<u64>, Condvar)> = OnceLock::new();
    PROGRESS.get_or_init(|| (Mutex::new(0), Condvar::new()))
}

fn note_worker_progress() {
    DECODE_WORKER_DECODES.fetch_add(1, Ordering::Relaxed);
    let (lock, cv) = worker_progress();
    let mut generation = lock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *generation = generation.wrapping_add(1);
    cv.notify_all();
}

/// The one decode thread for the process. Jobs carry their own result sender,
/// so each UI thread/app cache receives only its own answers.
fn decode_worker() -> Option<&'static Sender<DecodeJob>> {
    static WORKER: OnceLock<Option<Sender<DecodeJob>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (jobs, incoming) = mpsc::channel::<DecodeJob>();
            std::thread::Builder::new()
                .name(IMAGE_DECODE_THREAD_NAME.to_string())
                .spawn(move || {
                    while let Ok(job) = incoming.recv() {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            decode_file(&job.path, job.length, job.modified)
                        }))
                        .unwrap_or(Err(ImageDecodeError::DecodeFailed));
                        let _ = job.reply.send(DecodeResult {
                            key: job.key,
                            result,
                        });
                        note_worker_progress();
                    }
                })
                .ok()
                .map(|_handle| jobs)
        })
        .as_ref()
}

/// The per-app cache and worker channels. Shared through `Rc<RefCell<_>>` by
/// every clone of the same [`AppContext`], so the transcript and the file
/// viewer hit the same decoded pixels.
pub(crate) struct ImageRuntime {
    entries: HashMap<CacheKey, CacheEntry>,
    pending: HashSet<CacheKey>,
    failed: HashMap<CacheKey, FailedEntry>,
    clock: u64,
    result_tx: Sender<DecodeResult>,
    result_rx: Receiver<DecodeResult>,
    pending_counter: Rc<Cell<usize>>,
    decodes_started: u64,
    decodes_completed: u64,
    cache_hits: u64,
    cache_misses: u64,
    evictions: u64,
}

impl ImageRuntime {
    pub(crate) fn new(pending_counter: Rc<Cell<usize>>) -> Self {
        let (result_tx, result_rx) = mpsc::channel();
        Self {
            entries: HashMap::new(),
            pending: HashSet::new(),
            failed: HashMap::new(),
            clock: 0,
            result_tx,
            result_rx,
            pending_counter,
            decodes_started: 0,
            decodes_completed: 0,
            cache_hits: 0,
            cache_misses: 0,
            evictions: 0,
        }
    }

    pub(crate) fn stats(&self) -> ImageCacheStats {
        ImageCacheStats {
            cached: self.entries.len(),
            pending: self.pending.len(),
            failed: self.failed.len(),
            decodes_started: self.decodes_started,
            decodes_completed: self.decodes_completed,
            worker_decodes: DECODE_WORKER_DECODES.load(Ordering::Relaxed),
            cache_hits: self.cache_hits,
            cache_misses: self.cache_misses,
            evictions: self.evictions,
        }
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn pending_counter(&self) -> Rc<Cell<usize>> {
        Rc::clone(&self.pending_counter)
    }

    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.wrapping_add(1);
        self.clock
    }

    fn insert_ready(&mut self, key: CacheKey, image: Arc<DecodedImage>) {
        self.failed.remove(&key);
        let tick = self.next_tick();
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.image = image;
            entry.tick = tick;
            return;
        }
        if self.entries.len() >= IMAGE_CACHE_LIMIT {
            if let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.tick)
                .map(|(key, _)| key.clone())
            {
                self.entries.remove(&victim);
                self.evictions += 1;
            }
        }
        self.entries.insert(key, CacheEntry { image, tick });
    }

    fn remember_failed(&mut self, key: CacheKey, error: ImageDecodeError) {
        let tick = self.next_tick();
        if self.failed.len() >= FAILED_CACHE_LIMIT && !self.failed.contains_key(&key) {
            if let Some(victim) = self
                .failed
                .iter()
                .min_by_key(|(_, entry)| entry.tick)
                .map(|(key, _)| key.clone())
            {
                self.failed.remove(&victim);
            }
        }
        self.failed.insert(key, FailedEntry { error, tick });
    }

    /// Fold every worker answer that has arrived without blocking the frame.
    fn collect(&mut self) {
        while let Ok(done) = self.result_rx.try_recv() {
            if self.pending.remove(&done.key) {
                let next = self.pending_counter.get().saturating_sub(1);
                self.pending_counter.set(next);
            }
            self.decodes_completed += 1;
            match done.result {
                Ok(image) => self.insert_ready(done.key, Arc::new(image)),
                Err(error) => self.remember_failed(done.key, error),
            }
        }
    }

    fn settle_and_idle(&mut self) -> bool {
        self.collect();
        self.pending.is_empty()
    }

    fn lookup(
        &mut self,
        key: CacheKey,
        path: &Path,
        modified: u64,
        length: u64,
    ) -> ImageLookup {
        self.collect();
        if let Some(image) = self.entries.get(&key).map(|entry| Arc::clone(&entry.image)) {
            let tick = self.next_tick();
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.tick = tick;
            }
            self.cache_hits += 1;
            return ImageLookup::Ready(image);
        }
        self.cache_misses += 1;
        if self.pending.contains(&key) {
            return ImageLookup::Pending;
        }
        if let Some(error) = self.failed.get(&key).map(|entry| entry.error.clone()) {
            let tick = self.next_tick();
            if let Some(entry) = self.failed.get_mut(&key) {
                entry.tick = tick;
            }
            return ImageLookup::Failed(error);
        }
        if let Some(jobs) = decode_worker() {
            let job = DecodeJob {
                key: key.clone(),
                path: path.to_path_buf(),
                modified,
                length,
                reply: self.result_tx.clone(),
            };
            if jobs.send(job).is_ok() {
                self.pending.insert(key);
                let next = self.pending_counter.get() + 1;
                self.pending_counter.set(next);
                self.decodes_started += 1;
                return ImageLookup::Pending;
            }
        }
        // A worker that could not start or died must not leave the image stuck
        // on its placeholder forever; fall back to the old inline decode.
        match decode_file(path, length, modified) {
            Ok(image) => {
                let image = Arc::new(image);
                self.insert_ready(key, Arc::clone(&image));
                ImageLookup::Ready(image)
            }
            Err(error) => {
                self.remember_failed(key, error.clone());
                ImageLookup::Failed(error)
            }
        }
    }
}

impl Drop for ImageRuntime {
    fn drop(&mut self) {
        let remaining = self.pending.len();
        if remaining > 0 {
            let next = self.pending_counter.get().saturating_sub(remaining);
            self.pending_counter.set(next);
        }
    }
}

/// The lookup result for a local image, plus the shared worker path. Kept as a
/// function over `AppContext` so every caller resolves the same cache.
pub(crate) fn lookup_image(target: &ImageTarget, app: &AppContext) -> ImageLookup {
    let path = match target {
        ImageTarget::Local(path) => path,
        ImageTarget::Remote(_) => return ImageLookup::Remote,
    };
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return ImageLookup::Failed(ImageDecodeError::Missing),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return ImageLookup::Failed(ImageDecodeError::Missing)
        }
        Err(_) => return ImageLookup::Failed(ImageDecodeError::Unreadable),
    };
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let length = metadata.len();
    let key = CacheKey {
        path: path.to_path_buf(),
        modified,
        length,
    };
    app.image_runtime()
        .borrow_mut()
        .lookup(key, path, modified, length)
}

/// Look up one local photo path through the shared LRU and off-thread decode
/// worker. The composer, transcript attachment photos and the lightbox all use
/// this one path so an image decoded for a thumbnail is already warm for the
/// larger preview.
pub(crate) fn lookup_local_image(path: &str, app: &AppContext) -> ImageLookup {
    lookup_image(&ImageTarget::Local(PathBuf::from(path)), app)
}

/// Wait until every decode requested on `app` has folded into its cache or
/// failure map. Returns `false` on timeout. This is a deterministic test and
/// shutdown helper: production frames simply poll on the next paint.
pub fn wait_for_image_decodes(app: &AppContext, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let (lock, cv) = worker_progress();
        let guard = lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let generation = *guard;
        let idle = app.image_runtime().borrow_mut().settle_and_idle();
        if idle {
            return true;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return app.image_runtime().borrow_mut().settle_and_idle();
        }
        let (guard, timed) = cv
            .wait_timeout_while(guard, remaining, |current| *current == generation)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        drop(guard);
        if timed.timed_out() {
            return app.image_runtime().borrow_mut().settle_and_idle();
        }
    }
}

/// The formats the native image preview decodes in-process. SVG is decoded by
/// the bundled `resvg` (the icon pipeline uses the same renderer); AVIF is
/// recognised but needs the native `avif-native` codec, which this build does
/// not link, so its tab says the decoder is unavailable instead of failing as
/// a corrupt picture.
pub fn image_extension_supported(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif"
            )
        })
}

/// The human name of a decodable image format, for the preview's metadata row.
pub fn image_format_label(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "PNG",
        Some("jpg" | "jpeg" | "jfif") => "JPEG",
        Some("webp") => "WebP",
        Some("gif") => "GIF",
        Some("svg") => "SVG",
        Some("bmp") => "BMP",
        Some("ico") => "ICO",
        Some("avif") => "AVIF",
        _ => "Image",
    }
}

/// Decode a local image file without taking the transcript's cache lock. The
/// preview's background reader calls this off the UI thread; the result carries
/// its own pixels, so the worker can hand it to the frame and exit.
pub fn decode_image_path(path: &str) -> Result<DecodedImage, ImageDecodeError> {
    let path = Path::new(path);
    let metadata = std::fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ImageDecodeError::Missing
        } else {
            ImageDecodeError::Unreadable
        }
    })?;
    if !metadata.is_file() {
        return Err(ImageDecodeError::Missing);
    }
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    decode_file(path, metadata.len(), modified)
}

/// Decode a local image while honouring a cancellation flag. The caller sets
/// the flag when its preview tab closes; the decode skips work when the tab is
/// already gone and discards a decode that finished after cancellation.
pub fn decode_image_path_cancellable(
    path: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<DecodedImage, ImageDecodeError> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(ImageDecodeError::DecodeFailed);
    }
    let path = Path::new(path);
    let metadata = std::fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ImageDecodeError::Missing
        } else {
            ImageDecodeError::Unreadable
        }
    })?;
    if cancel.load(Ordering::Relaxed) {
        return Err(ImageDecodeError::DecodeFailed);
    }
    if !metadata.is_file() {
        return Err(ImageDecodeError::Missing);
    }
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let decoded = decode_file(path, metadata.len(), modified)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(ImageDecodeError::DecodeFailed);
    }
    Ok(decoded)
}

fn decode_file(
    path: &Path,
    length: u64,
    modified: u64,
) -> Result<DecodedImage, ImageDecodeError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .unwrap_or_default();
    if extension == "svg" {
        return decode_svg(path, length, modified);
    }
    if extension == "avif" {
        return Err(ImageDecodeError::Unsupported(
            "AVIF decoding needs the native avif-native codec, which is not available in this build."
                .to_string(),
        ));
    }
    let reader = image::ImageReader::open(path)
        .map_err(|_| ImageDecodeError::Unreadable)?
        .with_guessed_format()
        .map_err(|_| ImageDecodeError::DecodeFailed)?;
    match reader.format() {
        Some(
            image::ImageFormat::Png
            | image::ImageFormat::Jpeg
            | image::ImageFormat::Gif
            | image::ImageFormat::WebP
            | image::ImageFormat::Bmp
            | image::ImageFormat::Ico
            | image::ImageFormat::Tiff,
        ) => {}
        Some(image::ImageFormat::Avif) => {
            return Err(ImageDecodeError::Unsupported(
                "AVIF decoding needs the native avif-native codec, which is not available in this build."
                    .to_string(),
            ));
        }
        Some(other) => {
            return Err(ImageDecodeError::Unsupported(format!(
                "The {} image format is not supported by the native preview.",
                other.extensions_str().first().copied().unwrap_or("image")
            )));
        }
        None => {
            return Err(ImageDecodeError::Unsupported(
                "The image format is not recognised.".to_string(),
            ));
        }
    }
    let decoded = reader.decode().map_err(|_| ImageDecodeError::DecodeFailed)?;
    let (width, height) = (decoded.width(), decoded.height());
    if width == 0 || height == 0 {
        return Err(ImageDecodeError::DecodeFailed);
    }
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(ImageDecodeError::TooLarge);
    }
    let rgba = decoded.to_rgba8();
    let has_alpha = rgba.pixels().any(|pixel| pixel.0[3] != 255);
    let frame_seq = modified
        .wrapping_mul(31)
        .wrapping_add(length.rotate_left(17))
        .max(1);
    Ok(DecodedImage {
        width,
        height,
        data: Arc::from(rgba.into_raw()),
        frame_seq,
        source: path.to_string_lossy().into_owned(),
        has_alpha,
    })
}


/// Decode image bytes fetched over the remote daemon transport (or any other
/// non-path source) without touching the local filesystem. Supports the same
/// PNG/JPEG/GIF/WebP/BMP/ICO/TIFF formats and SVG as the path decoder.
pub fn decode_image_bytes_cancellable(
    bytes: &[u8],
    source: &str,
    extension_hint: Option<&str>,
    modified: u64,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<DecodedImage, ImageDecodeError> {
    use std::sync::atomic::Ordering;
    if cancel.load(Ordering::Relaxed) {
        return Err(ImageDecodeError::DecodeFailed);
    }
    if bytes.is_empty() {
        return Err(ImageDecodeError::Missing);
    }
    let extension = extension_hint
        .map(|ext| ext.to_ascii_lowercase())
        .or_else(|| {
            source
                .rsplit('.')
                .next()
                .map(|ext| ext.to_ascii_lowercase())
        })
        .unwrap_or_default();
    let is_svg = extension == "svg"
        || bytes
            .iter()
            .skip_while(|byte| byte.is_ascii_whitespace())
            .take(4)
            .copied()
            .collect::<Vec<u8>>()
            .eq_ignore_ascii_case(b"<svg");
    let decoded = if is_svg {
        decode_svg_bytes(bytes, source, modified)?
    } else {
        if extension == "avif" {
            return Err(ImageDecodeError::Unsupported(
                "AVIF decoding needs the native avif-native codec, which is not available in this build."
                    .to_string(),
            ));
        }
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| ImageDecodeError::DecodeFailed)?;
        match reader.format() {
            Some(
                image::ImageFormat::Png
                | image::ImageFormat::Jpeg
                | image::ImageFormat::Gif
                | image::ImageFormat::WebP
                | image::ImageFormat::Bmp
                | image::ImageFormat::Ico
                | image::ImageFormat::Tiff,
            ) => {}
            Some(image::ImageFormat::Avif) => {
                return Err(ImageDecodeError::Unsupported(
                    "AVIF decoding needs the native avif-native codec, which is not available in this build."
                        .to_string(),
                ));
            }
            Some(other) => {
                return Err(ImageDecodeError::Unsupported(format!(
                    "The {} image format is not supported by the native preview.",
                    other.extensions_str().first().copied().unwrap_or("image")
                )));
            }
            None => {
                return Err(ImageDecodeError::Unsupported(
                    "The image format is not recognised.".to_string(),
                ));
            }
        }
        let decoded = reader.decode().map_err(|_| ImageDecodeError::DecodeFailed)?;
        let (width, height) = (decoded.width(), decoded.height());
        if width == 0 || height == 0 {
            return Err(ImageDecodeError::DecodeFailed);
        }
        if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
            return Err(ImageDecodeError::TooLarge);
        }
        let rgba = decoded.to_rgba8();
        let has_alpha = rgba.pixels().any(|pixel| pixel.0[3] != 255);
        let frame_seq = modified
            .wrapping_mul(31)
            .wrapping_add((bytes.len() as u64).rotate_left(17))
            .max(1);
        DecodedImage {
            width,
            height,
            data: Arc::from(rgba.into_raw()),
            frame_seq,
            source: source.to_string(),
            has_alpha,
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(ImageDecodeError::DecodeFailed);
    }
    Ok(decoded)
}

fn decode_svg_bytes(
    data: &[u8],
    source: &str,
    modified: u64,
) -> Result<DecodedImage, ImageDecodeError> {
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &options)
        .map_err(|_| ImageDecodeError::DecodeFailed)?;
    let authored = tree.size();
    if authored.width() <= 0.0 || authored.height() <= 0.0 {
        return Err(ImageDecodeError::DecodeFailed);
    }
    let longest = authored.width().max(authored.height());
    let scale = if longest > 4096.0 {
        4096.0 / longest
    } else {
        1.0
    };
    let width = (authored.width() * scale).ceil().max(1.0) as u32;
    let height = (authored.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or(ImageDecodeError::TooLarge)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut raw = Vec::with_capacity(pixmap.data().len());
    let mut has_alpha = false;
    for pixel in pixmap.data().chunks_exact(4) {
        let alpha = pixel[3];
        has_alpha |= alpha != 255;
        if alpha == 0 || alpha == 255 {
            raw.extend_from_slice(pixel);
        } else {
            let unpremultiply = |channel: u8| {
                ((u16::from(channel) * 255 + u16::from(alpha) / 2) / u16::from(alpha)).min(255)
                    as u8
            };
            raw.extend_from_slice(&[
                unpremultiply(pixel[0]),
                unpremultiply(pixel[1]),
                unpremultiply(pixel[2]),
                alpha,
            ]);
        }
    }
    let frame_seq = modified
        .wrapping_mul(31)
        .wrapping_add((data.len() as u64).rotate_left(17))
        .max(1);
    Ok(DecodedImage {
        width,
        height,
        data: Arc::from(raw),
        frame_seq,
        source: source.to_string(),
        has_alpha,
    })
}

/// Rasterise an SVG with `resvg` at its authored size, capped so a document
/// with a huge viewBox cannot allocate an unusable texture.
fn decode_svg(
    path: &Path,
    length: u64,
    modified: u64,
) -> Result<DecodedImage, ImageDecodeError> {
    let data = std::fs::read(path).map_err(|_| ImageDecodeError::Unreadable)?;
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&data, &options)
        .map_err(|_| ImageDecodeError::DecodeFailed)?;
    let authored = tree.size();
    if authored.width() <= 0.0 || authored.height() <= 0.0 {
        return Err(ImageDecodeError::DecodeFailed);
    }
    let longest = authored.width().max(authored.height());
    let scale = if longest > 4096.0 {
        4096.0 / longest
    } else {
        1.0
    };
    let width = (authored.width() * scale).ceil().max(1.0) as u32;
    let height = (authored.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or(ImageDecodeError::TooLarge)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied RGBA; the renderer samples straight alpha.
    let mut raw = Vec::with_capacity(pixmap.data().len());
    let mut has_alpha = false;
    for pixel in pixmap.data().chunks_exact(4) {
        let alpha = pixel[3];
        has_alpha |= alpha != 255;
        if alpha == 0 || alpha == 255 {
            raw.extend_from_slice(pixel);
        } else {
            let unpremultiply = |channel: u8| {
                ((u16::from(channel) * 255 + u16::from(alpha) / 2) / u16::from(alpha)).min(255)
                    as u8
            };
            raw.extend_from_slice(&[
                unpremultiply(pixel[0]),
                unpremultiply(pixel[1]),
                unpremultiply(pixel[2]),
                alpha,
            ]);
        }
    }
    let frame_seq = modified
        .wrapping_mul(31)
        .wrapping_add(length.rotate_left(17))
        .max(1);
    Ok(DecodedImage {
        width,
        height,
        data: Arc::from(raw),
        frame_seq,
        source: path.to_string_lossy().into_owned(),
        has_alpha,
    })
}

/// The placeholder a chat image or file-view image draws while its worker is
/// decoding. It is a quiet rounded card holding [`LOADING_IMAGE_TEXT`]; the
/// real picture replaces it on the frame its pixels land.
pub(super) struct ImageLoading {
    fill: ColorU,
    border: ColorU,
    radius: f32,
    preferred: Vector2F,
    fill_viewport: bool,
    child: Box<dyn Element>,
    card_size: Vector2F,
    child_size: Vector2F,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ImageLoading {
    fn new(app: &AppContext, preferred: Vector2F, fill_viewport: bool) -> Self {
        let child = crate::elements::Text::new(LOADING_IMAGE_TEXT)
            .with_theme_color(ColorToken::Muted, app)
            .with_font_size(12.0)
            .finish();
        Self {
            fill: app.theme.color(ColorToken::SurfaceRaised),
            border: app.theme.color(ColorToken::Border),
            radius: app.theme.radius_px().max(4.0),
            preferred,
            fill_viewport,
            child,
            card_size: Vector2F::zero(),
            child_size: Vector2F::zero(),
            size: None,
            origin: None,
        }
    }

    /// The transcript's inline placeholder, capped like an image.
    pub(super) fn chat(_user_bubble: bool, app: &AppContext) -> Self {
        Self::new(app, vec2f(240.0, 96.0), false)
    }

    /// A file viewer's placeholder, centred in the viewport the viewer fills.
    pub(super) fn file_view(app: &AppContext) -> Self {
        Self::new(app, vec2f(200.0, 80.0), true)
    }
}

impl Element for ImageLoading {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = if self.fill_viewport {
            vec2f(
                if constraint.max.x.is_finite() {
                    constraint.max.x.max(0.0)
                } else {
                    self.preferred.x
                },
                if constraint.max.y.is_finite() {
                    constraint.max.y.max(0.0)
                } else {
                    self.preferred.y
                },
            )
        } else {
            vec2f(
                self.preferred.x.min(constraint.max.x.max(0.0)).max(0.0),
                self.preferred.y.min(constraint.max.y.max(0.0)).max(0.0),
            )
        };
        let card = if self.fill_viewport {
            vec2f(self.preferred.x.min(size.x), self.preferred.y.min(size.y))
        } else {
            size
        };
        let child_size = self.child.layout(SizeConstraint::loose(card), ctx, app);
        self.card_size = card;
        self.child_size = child_size;
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        let card_origin = if self.fill_viewport {
            vec2f(
                origin.x + (size.x - self.card_size.x) * 0.5,
                origin.y + (size.y - self.card_size.y) * 0.5,
            )
        } else {
            origin
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            let rect = rectf(
                card_origin.x,
                card_origin.y,
                self.card_size.x,
                self.card_size.y,
            );
            renderer.fill_rounded_rect(rect, self.fill, self.radius);
            renderer.stroke_rect(rect, self.border, 1.0, self.radius);
        }
        let child_origin = vec2f(
            card_origin.x + (self.card_size.x - self.child_size.x) * 0.5,
            card_origin.y + (self.card_size.y - self.child_size.y) * 0.5,
        );
        self.child.paint(child_origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        _event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        false
    }
}

/// The image surface itself: one decoded file at DSH's prose size, with the
/// rounded cut and a hairline border. Click handling lives on a wrapper so the
/// figure can also carry a non-clickable caption.
pub(super) struct ChatImage {
    decoded: Arc<DecodedImage>,
    /// The conversation surface the corners are cut back to: the user bubble
    /// when the image is inside one, otherwise the pane's own background.
    backdrop: ColorU,
    radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ChatImage {
    pub(super) fn new(decoded: Arc<DecodedImage>, user_bubble: bool, app: &AppContext) -> Self {
        let backdrop = if user_bubble {
            app.theme.color(ColorToken::SurfaceRaised)
        } else {
            app.theme.color(ColorToken::Bg)
        };
        Self {
            decoded,
            backdrop,
            radius: app.theme.radius_px().max(4.0),
            size: None,
            origin: None,
        }
    }

    /// The drawn size for a `lane`-wide row: the file's aspect ratio inside
    /// [`IMAGE_MAX_WIDTH`] × [`IMAGE_MAX_HEIGHT`], never upscaled.
    fn fitted_size(&self, lane: f32) -> Vector2F {
        let width = self.decoded.width as f32;
        let height = self.decoded.height as f32;
        if width <= 0.0 || height <= 0.0 {
            return Vector2F::zero();
        }
        let max_width = IMAGE_MAX_WIDTH.min(lane.max(0.0));
        if max_width <= 0.0 {
            return Vector2F::zero();
        }
        let scale = (max_width / width).min(IMAGE_MAX_HEIGHT / height).min(1.0);
        vec2f((width * scale).max(1.0), (height * scale).max(1.0))
    }
}

impl Element for ChatImage {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = self.fitted_size(constraint.max.x);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let rect = rectf(origin.x, origin.y, size.x, size.y);
        renderer.draw_image(
            rect,
            self.decoded.source.clone(),
            self.decoded.width,
            self.decoded.height,
            self.decoded.frame_seq,
            Arc::clone(&self.decoded.data),
        );
        paint_corner_cut(renderer, rect, self.radius, self.backdrop);
        // The border traces the same rounded path after the cut, so the image's
        // corners read round instead of square.
        renderer.stroke_rect(rect, app.theme.color(ColorToken::Border), 1.0, self.radius);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        _event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        false
    }
}

/// The pane-card corner cut, applied to one image: stroke a rectangle grown by
/// the band with the background the image sits on. The renderer strokes inward
/// from the given rectangle's edge, so the band lands exactly outside the
/// image's rounded path and only shows at the four corners.
pub(crate) fn paint_corner_cut(renderer: &mut Renderer, image: RectF, radius: f32, backdrop: ColorU) {
    let band = CORNER_CUT_BAND
        .min(image.width() * 0.5)
        .min(image.height() * 0.5)
        .max(0.0);
    if band <= 0.0 {
        return;
    }
    renderer.stroke_rect(
        rectf(
            image.min_x() - band,
            image.min_y() - band,
            image.width() + band * 2.0,
            image.height() + band * 2.0,
        ),
        backdrop,
        band,
        radius + band,
    );
}

/// A file viewer's image: one decoded local file scaled to fit the space its
/// pane gives it, preserving the file's aspect ratio and centring the result.
///
/// The viewer is a file surface, not a transcript image: it has no prose
/// maximum, no caption and no rounded-card treatment. It fills the viewport it
/// is handed with its own background and draws the image inside it, so a file
/// tab with no wrapper padding really is flush. Decoding runs on the shared
/// worker and is cached in the app's LRU, so the first frame draws the loading
/// placeholder and a frame that changes nothing decodes nothing.
pub struct FileImageView {
    path: String,
    decoded: Option<Arc<DecodedImage>>,
    loading: ImageLoading,
    backdrop: ColorU,
    /// The viewport the element filled and the fitted image inside it.
    size: Option<Vector2F>,
    image_size: Vector2F,
    origin: Option<Point>,
}

impl FileImageView {
    /// Start showing `path` in a file viewer. `None` when the file cannot be
    /// decoded at all (missing, unsupported, corrupt), so the caller says so in
    /// the pane; while the off-thread decode is pending this returns the
    /// element in its loading state.
    pub fn new(path: &str, app: &AppContext) -> Option<Self> {
        let target = ImageTarget::Local(PathBuf::from(path));
        let decoded = match lookup_image(&target, app) {
            ImageLookup::Ready(decoded) => Some(decoded),
            ImageLookup::Pending => None,
            ImageLookup::Failed(_) | ImageLookup::Remote => return None,
        };
        Some(Self {
            path: path.to_string(),
            decoded,
            loading: ImageLoading::file_view(app),
            backdrop: app.theme.color(ColorToken::Bg),
            size: None,
            image_size: Vector2F::zero(),
            origin: None,
        })
    }

    /// Re-check the app cache for a decode that landed since the last frame.
    fn refresh(&mut self, app: &AppContext) {
        if self.decoded.is_some() {
            return;
        }
        let target = ImageTarget::Local(PathBuf::from(&self.path));
        if let ImageLookup::Ready(decoded) = lookup_image(&target, app) {
            self.decoded = Some(decoded);
        }
    }

    /// The image's fitted size inside `viewport`: the file's aspect ratio
    /// contained by the viewport (scaled up or down), never zero for a decoded
    /// image, and centred by [`Element::paint`].
    fn fitted_size(decoded: &DecodedImage, viewport: Vector2F) -> Vector2F {
        let width = decoded.width as f32;
        let height = decoded.height as f32;
        if width <= 0.0 || height <= 0.0 || viewport.x <= 0.0 || viewport.y <= 0.0 {
            return Vector2F::zero();
        }
        let scale = (viewport.x / width).min(viewport.y / height);
        vec2f((width * scale).max(1.0), (height * scale).max(1.0))
    }
}

impl Element for FileImageView {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.refresh(app);
        let viewport = vec2f(
            if constraint.max.x.is_finite() {
                constraint.max.x.max(0.0)
            } else {
                0.0
            },
            if constraint.max.y.is_finite() {
                constraint.max.y.max(0.0)
            } else {
                0.0
            },
        );
        match &self.decoded {
            Some(decoded) => self.image_size = Self::fitted_size(decoded, viewport),
            None => {
                self.image_size = Vector2F::zero();
                self.loading
                    .layout(SizeConstraint::loose(viewport), ctx, app);
            }
        }
        self.size = Some(viewport);
        viewport
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        {
            let Some(renderer) = ctx.renderer.as_mut() else {
                return;
            };
            renderer.fill_rect(rectf(origin.x, origin.y, size.x, size.y), self.backdrop);
            if let Some(decoded) = self.decoded.clone() {
                if self.image_size.x <= 0.0 || self.image_size.y <= 0.0 {
                    return;
                }
                let image_origin = origin
                    + vec2f(
                        (size.x - self.image_size.x) * 0.5,
                        (size.y - self.image_size.y) * 0.5,
                    );
                renderer.draw_image(
                    rectf(
                        image_origin.x,
                        image_origin.y,
                        self.image_size.x,
                        self.image_size.y,
                    ),
                    decoded.source.clone(),
                    decoded.width,
                    decoded.height,
                    decoded.frame_seq,
                    Arc::clone(&decoded.data),
                );
                return;
            }
        }
        let loading_size = self.loading.size().unwrap_or(Vector2F::zero());
        let loading_origin = origin
            + vec2f(
                (size.x - loading_size.x) * 0.5,
                (size.y - loading_size.y) * 0.5,
            );
        self.loading.paint(loading_origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        _event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        false
    }
}

/// How the native image preview sizes the picture in its panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageFitMode {
    /// Contain the picture in the panel, preserving its aspect ratio.
    #[default]
    Fit,
    /// Native pixels: one image pixel per logical point.
    OneToOne,
    /// A free zoom factor set by the wheel or the zoom controls.
    Custom,
}

/// The image preview's app-owned interaction state: the fit/zoom mode, the
/// zoom factor and the pan the pointer has dragged. The element tree is rebuilt
/// every frame, so the tab keeps this and hands the element a shared handle.
#[derive(Clone, Debug, PartialEq)]
pub struct ImagePreviewState {
    pub mode: ImageFitMode,
    /// The native-pixel scale while [`ImageFitMode::Custom`] is active.
    pub zoom: f32,
    /// The picture's centre offset from the viewport's centre, in points.
    pub pan: Vector2F,
    /// Whether the primary button is down on the picture.
    pub dragging: bool,
    /// The last pointer position seen, used to hit-test the wheel.
    pub pointer: Option<Vector2F>,
    /// The scale the last layout used. The zoom controls and the wheel start
    /// from it, so a press zooms from what is actually on screen.
    pub last_scale: f32,
}

impl Default for ImagePreviewState {
    fn default() -> Self {
        Self {
            mode: ImageFitMode::Fit,
            zoom: 1.0,
            pan: Vector2F::zero(),
            dragging: false,
            pointer: None,
            last_scale: 1.0,
        }
    }
}

impl ImagePreviewState {
    /// Fit the whole picture in the panel.
    pub fn fit(&mut self) {
        self.mode = ImageFitMode::Fit;
        self.pan = Vector2F::zero();
    }

    /// Draw the picture at its native pixel size.
    pub fn one_to_one(&mut self) {
        self.mode = ImageFitMode::OneToOne;
        self.pan = Vector2F::zero();
    }

    /// Multiply the current on-screen scale by `factor`, switching to free
    /// zoom. The element clamps it to a useful range when it lays the image out.
    pub fn zoom_by(&mut self, factor: f32) {
        let base = if self.mode == ImageFitMode::Custom {
            self.zoom
        } else {
            self.last_scale
        };
        self.mode = ImageFitMode::Custom;
        self.zoom = (base * factor).clamp(0.02, 16.0);
    }

    pub fn is_fit(&self) -> bool {
        self.mode == ImageFitMode::Fit
    }

    pub fn is_one_to_one(&self) -> bool {
        self.mode == ImageFitMode::OneToOne
    }
}

/// The native photo preview: one decoded image filling the panel it is given,
/// with a checkerboard behind transparent pixels, fit / 1:1 / free zoom and
/// pointer panning. It is not a transcript image: there is no prose maximum,
/// no caption and no rounded card, because the tab's path row is the frame.
pub struct ImagePreview {
    decoded: Arc<DecodedImage>,
    state: Rc<RefCell<ImagePreviewState>>,
    backdrop: ColorU,
    checker_light: ColorU,
    checker_dark: ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
    image_rect: RectF,
    viewport: Vector2F,
}

impl ImagePreview {
    pub fn new(
        decoded: Arc<DecodedImage>,
        state: Rc<RefCell<ImagePreviewState>>,
        app: &AppContext,
    ) -> Self {
        let dark = app.theme.color(ColorToken::Bg).relative_luminance() < 0.5;
        let (checker_light, checker_dark) = if dark {
            (ColorU::new(58, 58, 62, 255), ColorU::new(43, 43, 47, 255))
        } else {
            (ColorU::new(246, 246, 247, 255), ColorU::new(224, 224, 227, 255))
        };
        Self {
            decoded,
            state,
            backdrop: app.theme.color(ColorToken::Bg),
            checker_light,
            checker_dark,
            size: None,
            origin: None,
            image_rect: rectf(0.0, 0.0, 0.0, 0.0),
            viewport: Vector2F::zero(),
        }
    }

    fn scale_for(&self, viewport: Vector2F, state: &ImagePreviewState) -> f32 {
        if viewport.x <= 0.0 || viewport.y <= 0.0 {
            return 1.0;
        }
        let width = self.decoded.width.max(1) as f32;
        let height = self.decoded.height.max(1) as f32;
        match state.mode {
            ImageFitMode::Fit => (viewport.x / width).min(viewport.y / height),
            ImageFitMode::OneToOne => 1.0,
            ImageFitMode::Custom => state.zoom,
        }
        .clamp(0.02, 16.0)
    }

    fn image_rect(&self) -> RectF {
        self.image_rect
    }
}

impl Element for ImagePreview {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let viewport = vec2f(
            if constraint.max.x.is_finite() {
                constraint.max.x.max(0.0)
            } else {
                0.0
            },
            if constraint.max.y.is_finite() {
                constraint.max.y.max(0.0)
            } else {
                0.0
            },
        );
        self.viewport = viewport;
        self.size = Some(viewport);
        let mut state = self.state.borrow_mut();
        let scale = self.scale_for(viewport, &state);
        state.last_scale = scale;
        let image_size = vec2f(
            (self.decoded.width as f32 * scale).max(1.0),
            (self.decoded.height as f32 * scale).max(1.0),
        );
        // A picture smaller than the panel stays centred; a larger one may be
        // panned exactly to its edges, never so far that it disappears.
        let max_pan = vec2f(
            ((image_size.x - viewport.x) * 0.5).max(0.0),
            ((image_size.y - viewport.y) * 0.5).max(0.0),
        );
        state.pan.x = state.pan.x.clamp(-max_pan.x, max_pan.x);
        state.pan.y = state.pan.y.clamp(-max_pan.y, max_pan.y);
        let origin = viewport * 0.5 + state.pan - image_size * 0.5;
        self.image_rect = rectf(origin.x, origin.y, image_size.x, image_size.y);
        viewport
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else {
            return;
        };
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        renderer.fill_rect(rectf(origin.x, origin.y, size.x, size.y), self.backdrop);
        let image = self.image_rect();
        if self.decoded.has_alpha {
            paint_checkerboard(
                renderer,
                rectf(origin.x, origin.y, size.x, size.y),
                self.checker_light,
                self.checker_dark,
            );
        }
        if image.width() <= 0.0 || image.height() <= 0.0 {
            return;
        }
        // A zoomed picture is larger than the panel: clip it to the viewport so
        // the canvas never paints over the topbar, the tab strip or the pane
        // beside the side panel.
        renderer.clip_rect(rectf(origin.x, origin.y, size.x, size.y));
        renderer.draw_image(
            rectf(
                origin.x + image.min_x(),
                origin.y + image.min_y(),
                image.width(),
                image.height(),
            ),
            self.decoded.source.clone(),
            self.decoded.width,
            self.decoded.height,
            self.decoded.frame_seq,
            Arc::clone(&self.decoded.data),
        );
        renderer.pop_clip();
        let _ = app;
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        _ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        let Some(size) = self.size else {
            return false;
        };
        let Some(origin) = self.origin else {
            return false;
        };
        let bounds = rectf(origin.x(), origin.y(), size.x, size.y);
        match event {
            DispatchedEvent::MouseMove { position } => {
                let mut state = self.state.borrow_mut();
                let previous = state.pointer.replace(*position);
                if state.dragging {
                    if let Some(previous) = previous {
                        let delta = *position - previous;
                        state.pan = state.pan + delta;
                    }
                    // Clamp through the same geometry the layout uses, so the
                    // drag cannot leave the picture entirely off the panel.
                    let scale = self.scale_for(size, &state);
                    let image = vec2f(
                        self.decoded.width as f32 * scale,
                        self.decoded.height as f32 * scale,
                    );
                    let max_pan = vec2f(
                        ((image.x - size.x) * 0.5).max(0.0),
                        ((image.y - size.y) * 0.5).max(0.0),
                    );
                    state.pan.x = state.pan.x.clamp(-max_pan.x, max_pan.x);
                    state.pan.y = state.pan.y.clamp(-max_pan.y, max_pan.y);
                    app.note_scroll_move();
                    return true;
                }
                false
            }
            DispatchedEvent::MouseDown { position, button } if *button == 0 => {
                if crate::elements::interactive::contains(bounds, *position) {
                    let mut state = self.state.borrow_mut();
                    state.dragging = true;
                    state.pointer = Some(*position);
                    true
                } else {
                    false
                }
            }
            DispatchedEvent::MouseUp { button, .. } if *button == 0 => {
                let was_dragging = self.state.borrow().dragging;
                self.state.borrow_mut().dragging = false;
                was_dragging
            }
            DispatchedEvent::Scroll { delta, .. } => {
                let Some(pointer) = self.state.borrow().pointer else {
                    return false;
                };
                if !crate::elements::interactive::contains(bounds, pointer) {
                    return false;
                }
                let factor = (-delta.y * 0.0025).exp();
                self.state.borrow_mut().zoom_by(factor);
                app.note_scroll_move();
                true
            }
            _ => false,
        }
    }
}

/// Paint the neutral checkerboard behind a transparent image. Its square size
/// is fixed in points, so the pattern stays put while the picture zooms.
pub(crate) fn paint_checkerboard(renderer: &mut Renderer, rect: RectF, light: ColorU, dark: ColorU) {
    const SQUARE: f32 = 10.0;
    renderer.fill_rect(rect, light);
    let columns = (rect.width() / SQUARE).ceil() as i32;
    let rows = (rect.height() / SQUARE).ceil() as i32;
    for row in 0..rows {
        for column in 0..columns {
            if (row + column) % 2 == 0 {
                continue;
            }
            let x = rect.min_x() + column as f32 * SQUARE;
            let y = rect.min_y() + row as f32 * SQUARE;
            renderer.fill_rect(
                rectf(
                    x,
                    y,
                    SQUARE.min(rect.max_x() - x),
                    SQUARE.min(rect.max_y() - y),
                ),
                dark,
            );
        }
    }
}

/// The image plus its quiet alt caption, laid out as one prose block. Only the
/// image (when the caller wrapped it in a click target) is interactive; the
/// caption stays inert so a text selection over it keeps working.
pub(super) struct ImageFigure {
    image: Box<dyn Element>,
    caption: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ImageFigure {
    pub(super) fn new(image: Box<dyn Element>, caption: Option<Box<dyn Element>>) -> Self {
        Self {
            image,
            caption,
            size: None,
            origin: None,
        }
    }
}

impl Element for ImageFigure {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let image = self.image.layout(constraint, ctx, app);
        let caption = self.caption.as_mut().map(|caption| {
            caption.layout(
                SizeConstraint::new(vec2f(0.0, 0.0), vec2f(image.x, f32::INFINITY)),
                ctx,
                app,
            )
        });
        let caption_height = caption.map(|size| size.y).unwrap_or(0.0);
        let gap = if caption.is_some() { CAPTION_GAP } else { 0.0 };
        let width = image.x.max(caption.map(|size| size.x).unwrap_or(0.0));
        let size = vec2f(width, image.y + gap + caption_height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.image.paint(origin, ctx, app);
        if let Some(caption) = self.caption.as_mut() {
            let image_height = self.image.size().map(|size| size.y).unwrap_or(0.0);
            caption.paint(origin + vec2f(0.0, image_height + CAPTION_GAP), ctx, app);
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
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        // A click on the picture is the picture's; the caption below it is not
        // part of the hit target.
        self.image.dispatch_event(event, ctx, app)
    }
}
