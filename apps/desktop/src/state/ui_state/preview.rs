//! Native photo/video preview tabs: their records, their decode workers and the
//! actions the tab strip, topbar, canvas and transport controls send.
//!
//! A preview is a side-panel tab like the File tab: it has a typed icon, a
//! breadcrumb/path row, a close control and the same context menu. The tab
//! record owns the image/video view state and one background decode session;
//! [`UiState::poll_previews`] drains the sessions once per frame, so neither a
//! large photo nor a video frame ever blocks the UI thread. Closing the tab
//! drops the session, which stops and frees the decoder.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;

use goble_ui::elements::{
    DecodedImage, ImageDecodeError, ImagePreviewState, VideoPlaybackState, VideoStatus,
};

use crate::preview::video::{self, VideoCommand, VideoError, VideoEvent, VideoSession};
use crate::remote_backend::{MediaSlot, RemoteBackend};

use super::*;

/// The media type a preview tab shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PreviewKind {
    Image,
    Video,
}

impl PreviewKind {
    /// The preview a path opens by its extension, or `None` for an ordinary
    /// file. This is the one place the Files tree / file rows decide that a
    /// click is a preview rather than a text tab.
    pub fn from_path(path: &str) -> Option<Self> {
        let extension = std::path::Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())?;
        match extension.as_str() {
            "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif" => {
                Some(Self::Image)
            }
            "avi" | "mjpg" | "mjpeg" | "mp4" | "m4v" | "mov" | "webm" | "mkv" | "ogv" => {
                Some(Self::Video)
            }
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "Image",
            Self::Video => "Video",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
        }
    }

    pub fn side_tab(self, id: u32) -> SideTabKind {
        match self {
            Self::Image => SideTabKind::ImagePreview(id),
            Self::Video => SideTabKind::VideoPreview(id),
        }
    }
}

/// One persisted preview tab: enough to reopen the same path on the same chip
/// id after a restart. The decoded pixels and the decoder are rebuilt.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PreviewTabRecord {
    pub id: u32,
    pub path: String,
    pub kind: PreviewKind,
}

/// The still image's decoded result and file metadata. The tab keeps this
/// beside the view state so a frame that changes nothing decodes nothing.
#[derive(Clone, Debug, Default)]
pub struct PreviewData {
    pub image: Option<Arc<DecodedImage>>,
    pub image_error: Option<ImageDecodeError>,
    /// The worker/transport error when the remote media read failed.
    pub remote_error: Option<String>,
    pub bytes: u64,
    pub format: &'static str,
}

/// A preview tab's live record. It is not `Clone`: it owns the decode channel
/// and the video session, both of which must exist exactly once.
pub struct PreviewTabEntry {
    pub id: u32,
    pub path: String,
    pub kind: PreviewKind,
    pub image_state: Rc<RefCell<ImagePreviewState>>,
    pub video_state: Rc<RefCell<VideoPlaybackState>>,
    pub data: Rc<RefCell<PreviewData>>,
    image_receiver: Option<Receiver<Result<DecodedImage, ImageDecodeError>>>,
    image_thread: Option<JoinHandle<()>>,
    image_done: Option<Receiver<()>>,
    image_cancel: Option<Arc<AtomicBool>>,
    video_session: Option<VideoSession>,
    /// Frames decoded ahead of the playhead by the playback thread. The topbar
    /// and tests can inspect it; the canvas draws the newest.
    pub recent_frames: VecDeque<usize>,
    /// Set when this tab reads media through the remote daemon transport.
    remote: Option<Arc<RemoteBackend>>,
    /// The last remote media fetch error, cleared when a decode starts.
    remote_error: Option<String>,
}

/// The parts of a preview tab the frame snapshot needs. Cloning this shares the
/// view state with the tab (the element tree is rebuilt every frame).
#[derive(Clone, Debug)]
pub struct PreviewTabSnapshot {
    pub id: u32,
    pub path: String,
    pub kind: PreviewKind,
    pub image_state: Rc<RefCell<ImagePreviewState>>,
    pub video_state: Rc<RefCell<VideoPlaybackState>>,
    pub data: Rc<RefCell<PreviewData>>,
}

impl PreviewTabEntry {
    /// Open a tab record and start its background reader.
    pub fn open(id: u32, path: String, kind: PreviewKind) -> Self {
        Self::open_inner(id, path, kind, None)
    }

    /// Open a media tab whose bytes come from the remote daemon transport.
    /// Nothing is read from the local filesystem; loading and errors are
    /// reported honestly while the fetch runs.
    pub fn open_remote(
        id: u32,
        path: String,
        kind: PreviewKind,
        backend: Arc<RemoteBackend>,
    ) -> Self {
        Self::open_inner(id, path, kind, Some(backend))
    }

    fn open_inner(
        id: u32,
        path: String,
        kind: PreviewKind,
        remote: Option<Arc<RemoteBackend>>,
    ) -> Self {
        let data = Rc::new(RefCell::new(PreviewData {
            format: goble_ui::elements::image_format_label(&path),
            ..PreviewData::default()
        }));
        if remote.is_none() {
            if let Ok(metadata) = std::fs::metadata(&path) {
                data.borrow_mut().bytes = metadata.len();
            }
        }
        let mut entry = Self {
            id,
            path,
            kind,
            image_state: Rc::new(RefCell::new(ImagePreviewState::default())),
            video_state: Rc::new(RefCell::new(VideoPlaybackState::default())),
            data,
            image_receiver: None,
            image_thread: None,
            image_done: None,
            image_cancel: None,
            video_session: None,
            recent_frames: VecDeque::new(),
            remote,
            remote_error: None,
        };
        if entry.remote.is_none() {
            entry.start_reader();
        } else if entry.kind == PreviewKind::Video {
            entry.video_state.borrow_mut().status = VideoStatus::Error(
                "remote video preview is not available over the daemon transport yet".to_string(),
            );
        }
        entry
    }

    fn start_reader(&mut self) {
        match self.kind {
            PreviewKind::Image => {
                let path = self.path.clone();
                let (sender, receiver) = mpsc::channel();
                let (done_tx, done) = mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let thread_cancel = Arc::clone(&cancel);
                let thread = std::thread::Builder::new()
                    .name("goble-image-preview".to_string())
                    .spawn(move || {
                        let decoded = goble_ui::elements::decode_image_path_cancellable(
                            &path,
                            &thread_cancel,
                        );
                        if !thread_cancel.load(Ordering::Relaxed) {
                            let _ = sender.send(decoded);
                        }
                        let _ = done_tx.send(());
                    })
                    .ok();
                self.image_receiver = Some(receiver);
                self.image_thread = thread;
                self.image_done = Some(done);
                self.image_cancel = Some(cancel);
            }
            PreviewKind::Video => {
                self.video_session = Some(video::spawn(self.path.clone()));
            }
        }
    }

    /// Start a decode worker over bytes fetched by the remote transport.
    fn start_remote_image_reader(&mut self, bytes: Arc<Vec<u8>>) {
        let path = self.path.clone();
        let (sender, receiver) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&cancel);
        let thread = std::thread::Builder::new()
            .name("goble-image-preview".to_string())
            .spawn(move || {
                let decoded = goble_ui::elements::decode_image_bytes_cancellable(
                    &bytes,
                    &path,
                    None,
                    0,
                    &thread_cancel,
                );
                if !thread_cancel.load(Ordering::Relaxed) {
                    let _ = sender.send(decoded);
                }
                let _ = done_tx.send(());
            })
            .ok();
        self.image_receiver = Some(receiver);
        self.image_thread = thread;
        self.image_done = Some(done);
        self.image_cancel = Some(cancel);
        self.remote_error = None;
    }

    /// Join a finished image worker once its result has been taken. The worker
    /// sends its result just before sending done, so this is immediate; a
    /// bounded wait guards against an odd scheduling delay.
    fn finish_image_worker(&mut self) {
        if let Some(done) = self.image_done.take() {
            crate::preview::join_worker(
                self.image_thread.take(),
                &done,
                crate::preview::WORKER_JOIN_GRACE,
            );
        } else {
            let _ = self.image_thread.take();
        }
        self.image_cancel = None;
    }

    /// Poll the decode session. Returns whether anything changed, so the host
    /// can repaint.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(backend) = self.remote.clone() {
            if self.kind == PreviewKind::Image
                && self.image_receiver.is_none()
                && self.data.borrow().image.is_none()
                && self.data.borrow().image_error.is_none()
                && self.remote_error.is_none()
            {
                match backend.media_state(&self.path) {
                    MediaSlot::Loading => {}
                    MediaSlot::Error(message) => {
                        self.remote_error = Some(message.clone());
                        let mut data = self.data.borrow_mut();
                        data.remote_error = Some(message);
                        data.image_error = Some(ImageDecodeError::Unreadable);
                        changed = true;
                    }
                    MediaSlot::Ready {
                        bytes, total_size, ..
                    } => {
                        self.data.borrow_mut().bytes = total_size;
                        self.start_remote_image_reader(bytes);
                        changed = true;
                    }
                }
            }
        }
        let image_result = self
            .image_receiver
            .as_ref()
            .map(|receiver| receiver.try_recv());
        if let Some(result) = image_result {
            match result {
                Ok(Ok(decoded)) => {
                    let mut data = self.data.borrow_mut();
                    if self.remote.is_none() {
                        data.bytes = std::fs::metadata(&self.path)
                            .map(|metadata| metadata.len())
                            .unwrap_or(data.bytes);
                    }
                    data.image = Some(Arc::new(decoded));
                    data.image_error = None;
                    data.remote_error = None;
                    changed = true;
                    self.image_receiver = None;
                    drop(data);
                    self.finish_image_worker();
                }
                Ok(Err(error)) => {
                    self.data.borrow_mut().image_error = Some(error);
                    if self.remote.is_some() {
                        let message = self
                            .data
                            .borrow()
                            .remote_error
                            .clone()
                            .unwrap_or_else(|| "the remote image could not be decoded".to_string());
                        self.data.borrow_mut().remote_error = Some(message);
                    }
                    changed = true;
                    self.image_receiver = None;
                    self.finish_image_worker();
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.data.borrow_mut().image_error = Some(ImageDecodeError::DecodeFailed);
                    changed = true;
                    self.image_receiver = None;
                    self.finish_image_worker();
                }
            }
        }
        if let Some(session) = &self.video_session {
            loop {
                match session.events.try_recv() {
                    Ok(VideoEvent::Opened { info, poster }) => {
                        let mut state = self.video_state.borrow_mut();
                        state.status = VideoStatus::Ready;
                        state.width = info.width;
                        state.height = info.height;
                        state.duration = info.duration;
                        state.frame_count = info.frame_count;
                        state.frame = Some(poster);
                        state.position = 0.0;
                        state.frame_index = 0;
                        self.data.borrow_mut().bytes = std::fs::metadata(&self.path)
                            .map(|metadata| metadata.len())
                            .unwrap_or_default();
                        changed = true;
                    }
                    Ok(VideoEvent::Frame {
                        index,
                        position,
                        image,
                        ..
                    }) => {
                        let mut state = self.video_state.borrow_mut();
                        state.frame = Some(image);
                        state.frame_index = index;
                        state.position = position;
                        if let Some(front) = self.recent_frames.front() {
                            if *front == index {
                                self.recent_frames.pop_front();
                            }
                        }
                        if self.recent_frames.len() > 4 {
                            self.recent_frames.pop_front();
                        }
                        self.recent_frames.push_back(index);
                        changed = true;
                    }
                    Ok(VideoEvent::Ended) => {
                        self.video_state.borrow_mut().playing = false;
                        changed = true;
                    }
                    Ok(VideoEvent::Failed(error)) => {
                        let status = match error {
                            VideoError::Missing => VideoStatus::Missing,
                            VideoError::Unsupported(reason) => VideoStatus::Unsupported(reason),
                            other => VideoStatus::Error(other.to_string()),
                        };
                        self.video_state.borrow_mut().status = status;
                        changed = true;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        if self.video_state.borrow().status == VideoStatus::Loading {
                            self.video_state.borrow_mut().status = VideoStatus::Error(
                                "the video decoder stopped before opening the file".to_string(),
                            );
                            changed = true;
                        }
                        break;
                    }
                }
            }
        }
        changed
    }

    pub fn is_pending(&self) -> bool {
        self.image_receiver.is_some()
            || (self.remote.is_some()
                && self.kind == PreviewKind::Image
                && self.data.borrow().image.is_none()
                && self.data.borrow().image_error.is_none()
                && self.remote_error.is_none())
            || (self.kind == PreviewKind::Video
                && self.video_state.borrow().status == VideoStatus::Loading)
    }

    pub fn is_playing(&self) -> bool {
        self.kind == PreviewKind::Video && self.video_state.borrow().playing
    }

    pub fn snapshot(&self) -> PreviewTabSnapshot {
        PreviewTabSnapshot {
            id: self.id,
            path: self.path.clone(),
            kind: self.kind,
            image_state: Rc::clone(&self.image_state),
            video_state: Rc::clone(&self.video_state),
            data: Rc::clone(&self.data),
        }
    }

    fn send_video(&self, command: VideoCommand) {
        if let Some(session) = &self.video_session {
            session.send(command);
        }
    }

    /// Dispatch one transport action to the decoder and the shared state.
    pub fn apply(&mut self, action: MediaPreviewAction) {
        match action {
            MediaPreviewAction::TogglePlay(id) if id == self.id => {
                let playing = {
                    let mut state = self.video_state.borrow_mut();
                    if state.status != VideoStatus::Ready {
                        return;
                    }
                    state.playing = !state.playing;
                    state.playing
                };
                self.send_video(if playing {
                    VideoCommand::Play
                } else {
                    VideoCommand::Pause
                });
            }
            MediaPreviewAction::Seek(id, position) if id == self.id => {
                let duration = self.video_state.borrow().duration;
                let target = position.clamp(0.0, duration.max(0.0));
                self.video_state.borrow_mut().position = target;
                self.send_video(VideoCommand::Seek(target));
            }
            MediaPreviewAction::SeekBy(id, delta) if id == self.id => {
                let (position, duration) = {
                    let state = self.video_state.borrow();
                    (state.position, state.duration)
                };
                let target = (position + delta).clamp(0.0, duration.max(0.0));
                self.video_state.borrow_mut().position = target;
                self.send_video(VideoCommand::Seek(target));
            }
            MediaPreviewAction::ToggleMute(id) if id == self.id => {
                let mut state = self.video_state.borrow_mut();
                state.muted = !state.muted;
            }
            MediaPreviewAction::SetVolume(id, volume) if id == self.id => {
                let mut state = self.video_state.borrow_mut();
                state.volume = volume.clamp(0.0, 1.0);
                if state.volume > 0.0 {
                    state.muted = false;
                }
            }
            MediaPreviewAction::AdjustVolume(id, delta) if id == self.id => {
                let mut state = self.video_state.borrow_mut();
                state.volume = (state.volume + delta).clamp(0.0, 1.0);
                if state.volume > 0.0 {
                    state.muted = false;
                }
            }
            MediaPreviewAction::ToggleLoop(id) if id == self.id => {
                let looping = {
                    let mut state = self.video_state.borrow_mut();
                    state.looping = !state.looping;
                    state.looping
                };
                self.send_video(VideoCommand::SetLoop(looping));
            }
            MediaPreviewAction::Fit(id) if id == self.id => {
                self.image_state.borrow_mut().fit();
            }
            MediaPreviewAction::OneToOne(id) if id == self.id => {
                self.image_state.borrow_mut().one_to_one();
            }
            MediaPreviewAction::ZoomBy(id, factor) if id == self.id => {
                self.image_state.borrow_mut().zoom_by(factor);
            }
            MediaPreviewAction::ToggleVideoFullscreen(id) if id == self.id => {
                let mut state = self.video_state.borrow_mut();
                state.fullscreen = !state.fullscreen;
            }
            _ => {}
        }
    }
}

impl Drop for PreviewTabEntry {
    fn drop(&mut self) {
        // Tab closed: cancel the image decode and drop its receiver, then join
        // within a short grace (detach if a large decode is still running).
        if let Some(cancel) = self.image_cancel.take() {
            cancel.store(true, Ordering::SeqCst);
        }
        self.image_receiver = None;
        if let Some(done) = self.image_done.take() {
            crate::preview::join_worker(
                self.image_thread.take(),
                &done,
                crate::preview::WORKER_JOIN_GRACE,
            );
        } else {
            let _ = self.image_thread.take();
        }
        // VideoSession's Drop cancels the probe/decode, sends Stop and joins
        // within the same bounded grace.
        if let Some(session) = self.video_session.take() {
            drop(session);
        }
    }
}

/// One action from a preview tab's controls or keyboard. The tab id keeps the
/// action local to the tab it was pressed on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaPreviewAction {
    TogglePlay(u32),
    Seek(u32, f64),
    SeekBy(u32, f64),
    ToggleMute(u32),
    SetVolume(u32, f32),
    AdjustVolume(u32, f32),
    ToggleLoop(u32),
    Fit(u32),
    OneToOne(u32),
    ZoomBy(u32, f32),
    ToggleVideoFullscreen(u32),
    /// Expand the side panel to its maximized width (the preview's "expand").
    ToggleExpand,
    /// Toggle the OS window's fullscreen state (the preview's "fullscreen").
    ToggleFullscreen,
    Close(u32),
}

impl UiState {
    /// Open `path` in a preview tab, reactivating the tab if the same path is
    /// already open. Returns `false` for a path that is not media, so callers
    /// keep the ordinary file-tab behaviour.
    pub fn open_media_preview(&mut self, path: String) -> bool {
        let Some(kind) = PreviewKind::from_path(&path) else {
            return false;
        };
        // A native preview tab lives in the side panel; it never coexists
        // with the full-window user-photo lightbox.
        self.close_transcript_photo_preview();
        self.last_opened_file = Some(path.clone());
        self.file_spotlight_open = false;
        if let Some(entry) = self.preview_tabs.iter().find(|entry| entry.path == path) {
            let tab = kind.side_tab(entry.id);
            if let Some(index) = self.side_tabs.iter().position(|tab_kind| *tab_kind == tab) {
                self.active_side_tab = index;
            } else {
                self.side_tabs.push(tab);
                self.active_side_tab = self.side_tabs.len() - 1;
            }
            self.right_sidebar_open = true;
            return true;
        }
        let id = self.preview_next_id.max(1);
        self.preview_next_id = id.wrapping_add(1).max(1);
        let entry = match self.remote_backend() {
            Some(backend) => PreviewTabEntry::open_remote(id, path, kind, backend),
            None => PreviewTabEntry::open(id, path, kind),
        };
        self.preview_tabs.push(entry);
        self.add_side_tab(kind.side_tab(id));
        self.right_sidebar_open = true;
        true
    }

    pub fn preview_tab(&self, id: u32) -> Option<&PreviewTabEntry> {
        self.preview_tabs.iter().find(|entry| entry.id == id)
    }

    pub fn preview_tab_mut(&mut self, id: u32) -> Option<&mut PreviewTabEntry> {
        self.preview_tabs.iter_mut().find(|entry| entry.id == id)
    }

    pub fn active_preview_tab(&self) -> Option<&PreviewTabEntry> {
        let id = self.active_side_tab_kind().preview_id()?;
        self.preview_tab(id)
    }

    pub fn active_preview_tab_mut(&mut self) -> Option<&mut PreviewTabEntry> {
        let id = self.active_side_tab_kind().preview_id()?;
        self.preview_tab_mut(id)
    }

    /// The preview snapshot whose id the active tab names, or `None` when the
    /// panel is showing another surface.
    pub fn active_preview_snapshot(&self) -> Option<PreviewTabSnapshot> {
        self.active_preview_tab().map(PreviewTabEntry::snapshot)
    }

    /// Drain every preview reader. Called once per frame from the root view.
    pub fn poll_previews(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.preview_tabs {
            changed |= entry.poll();
        }
        changed
    }

    /// Whether a frame is needed to finish a decode or advance playback.
    pub fn previews_pending(&self) -> bool {
        self.preview_tabs
            .iter()
            .any(|entry| entry.is_pending() || entry.is_playing())
    }

    /// Apply a transport action to the preview it names.
    pub fn apply_media_preview_action(&mut self, action: MediaPreviewAction) {
        match action {
            MediaPreviewAction::Close(id) => {
                if let Some(index) = self
                    .side_tabs
                    .iter()
                    .position(|tab| tab.preview_id() == Some(id))
                {
                    self.close_side_tab(index);
                }
            }
            MediaPreviewAction::ToggleExpand => {
                self.side_panel_maximized = !self.side_panel_maximized;
            }
            MediaPreviewAction::ToggleFullscreen => {}
            other => {
                let id = match other {
                    MediaPreviewAction::TogglePlay(id)
                    | MediaPreviewAction::Seek(id, _)
                    | MediaPreviewAction::SeekBy(id, _)
                    | MediaPreviewAction::ToggleMute(id)
                    | MediaPreviewAction::SetVolume(id, _)
                    | MediaPreviewAction::AdjustVolume(id, _)
                    | MediaPreviewAction::ToggleLoop(id)
                    | MediaPreviewAction::Fit(id)
                    | MediaPreviewAction::OneToOne(id)
                    | MediaPreviewAction::ZoomBy(id, _)
                    | MediaPreviewAction::ToggleVideoFullscreen(id) => id,
                    _ => return,
                };
                if let Some(entry) = self.preview_tab_mut(id) {
                    entry.apply(other);
                }
            }
        }
    }

    /// Drop preview records whose tabs are no longer in the strip, and stop
    /// their decoders. Called after a tab close and after a restore.
    pub fn prune_preview_tabs(&mut self) {
        let open_ids: Vec<u32> = self
            .side_tabs
            .iter()
            .filter_map(|tab| tab.preview_id())
            .collect();
        self.preview_tabs
            .retain(|entry| open_ids.contains(&entry.id));
    }
}
