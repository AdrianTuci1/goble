//! The in-process video decoder behind the side-panel video preview.
//!
//! # Backend
//!
//! This build decodes **Motion-JPEG in an AVI container** in-process: the
//! container's frame table is read with `std::fs`/`std::io`, and each frame is a
//! JPEG decoded by the same `image` crate the photo preview uses. That covers
//! the MJPEG AVI files screen recorders and cameras commonly write, needs no
//! system media library, and runs identically on macOS, Windows and Linux.
//!
//! Other containers (MP4/H.264, WebM/VP9, …) need a codec library. This build
//! does not link one, so those tabs report an honest unsupported state instead
//! of opening a webview or the OS player; [`VideoInfo::unsupported_reason`]
//! names the codec. A platform backend (AVFoundation / Media Foundation /
//! GStreamer) can be added behind this same event protocol without touching the
//! UI.
//!
//! The initial probe and every frame decode run on a worker thread. The UI only
//! receives [`VideoEvent`]s, so a large video never blocks a frame.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use goble_ui::elements::DecodedImage;

/// One JPEG frame's location inside the AVI file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRef {
    pub offset: u64,
    pub size: u32,
}

/// What the container probe learned: dimensions, timing and the frame table.
#[derive(Clone, Debug)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: f64,
    pub frame_count: usize,
    pub frames: Vec<FrameRef>,
    /// The AVI video handler (`MJPG`, `H264`, …).
    pub codec: String,
}

impl VideoInfo {
    pub fn frame_position(&self, index: usize) -> f64 {
        if self.fps <= 0.0 {
            0.0
        } else {
            (index as f64 / self.fps).min(self.duration.max(0.0))
        }
    }

    pub fn frame_at(&self, position: f64) -> usize {
        if self.fps <= 0.0 || self.frame_count == 0 {
            return 0;
        }
        let index = (position.max(0.0) * self.fps).floor() as usize;
        index.min(self.frame_count - 1)
    }

    fn unsupported_reason(&self) -> String {
        format!(
            "The video uses the {} codec. This build decodes MJPEG AVI in-process and has no {} decoder; no webview or external player is used.",
            if self.codec.is_empty() { "unknown" } else { &self.codec },
            if self.codec.is_empty() { "video" } else { &self.codec }
        )
    }
}

/// Why a video could not be opened or a frame could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VideoError {
    Missing,
    Unreadable,
    Unsupported(String),
    Corrupt(String),
    Decode(String),
    /// The preview tab closed and cancelled the probe/decode.
    Cancelled,
}

impl std::fmt::Display for VideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("The video file is missing."),
            Self::Unreadable => f.write_str("The video file cannot be read."),
            Self::Unsupported(reason) => f.write_str(reason),
            Self::Corrupt(reason) => write!(f, "The video container is corrupt: {reason}"),
            Self::Decode(reason) => write!(f, "The video frame could not be decoded: {reason}"),
            Self::Cancelled => f.write_str("The preview was closed."),
        }
    }
}

impl std::error::Error for VideoError {}

/// A message from the decoder thread to the UI.
#[derive(Debug)]
pub enum VideoEvent {
    /// The probe finished and the poster frame was decoded.
    Opened {
        info: VideoInfo,
        poster: std::sync::Arc<DecodedImage>,
    },
    /// A frame for the playhead.
    Frame {
        index: usize,
        position: f64,
        image: std::sync::Arc<DecodedImage>,
        at: Instant,
    },
    /// Playback reached the last frame without looping.
    Ended,
    /// The probe or a frame decode failed.
    Failed(VideoError),
}

/// The UI's commands to the decoder thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VideoCommand {
    Play,
    Pause,
    Seek(f64),
    SetLoop(bool),
    /// Drop the decoder: the thread decodes nothing more and exits.
    Stop,
}

/// The app's handle to one video's decoder thread. Dropping the handle closes
/// the command channel, which is the thread's cue to exit, so closing the tab
/// frees the decoder and its frame buffers.
pub struct VideoSession {
    commands: Sender<VideoCommand>,
    pub events: Receiver<VideoEvent>,
    thread: Option<thread::JoinHandle<()>>,
    done: Receiver<()>,
    cancel: Arc<AtomicBool>,
}

impl VideoSession {
    pub fn send(&self, command: VideoCommand) {
        let _ = self.commands.send(command);
    }
}

impl Drop for VideoSession {
    fn drop(&mut self) {
        // Cancel the probe/decode as well as asking the decoder loop to stop,
        // then give the thread a short bounded grace to join. A frame decode
        // that is still in flight is detached rather than freezing tab close.
        self.cancel.store(true, Ordering::SeqCst);
        let _ = self.commands.send(VideoCommand::Stop);
        crate::preview::join_worker(
            self.thread.take(),
            &self.done,
            crate::preview::WORKER_JOIN_GRACE,
        );
    }
}

/// Probe `path` and start its decoder thread. The probe and the poster decode
/// happen on that thread, so opening a large video costs the UI nothing.
pub fn spawn(path: impl Into<String>) -> VideoSession {
    let path = path.into();
    let (commands, command_rx) = mpsc::channel();
    let (event_tx, events) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let thread_cancel = Arc::clone(&cancel);
    let thread = thread::Builder::new()
        .name("goble-video-preview".to_string())
        .spawn(move || {
            decoder_thread(path, command_rx, event_tx, thread_cancel);
            let _ = done_tx.send(());
        })
        .ok();
    VideoSession {
        commands,
        events,
        thread,
        done,
        cancel,
    }
}

fn decoder_thread(
    path: String,
    commands: Receiver<VideoCommand>,
    events: Sender<VideoEvent>,
    cancel: Arc<AtomicBool>,
) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let info = match probe_with_cancel(&path, Some(&cancel)) {
        Ok(info) => info,
        Err(VideoError::Cancelled) => return,
        Err(error) => {
            let _ = events.send(VideoEvent::Failed(error));
            return;
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    if info.codec_unsupported() {
        let _ = events.send(VideoEvent::Failed(VideoError::Unsupported(
            info.unsupported_reason(),
        )));
        return;
    }
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let poster = match decode_frame(&path, &info, 0) {
        Ok(frame) => frame,
        Err(error) => {
            let _ = events.send(VideoEvent::Failed(error));
            return;
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let mut playing = false;
    let mut looping = false;
    let mut index = 0usize;
    let mut next_frame_at = Instant::now();
    let _ = events.send(VideoEvent::Opened {
        info: info.clone(),
        poster,
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let timeout = if playing {
            next_frame_at.saturating_duration_since(Instant::now())
        } else {
            Duration::from_millis(250)
        };
        match commands.recv_timeout(timeout) {
            Ok(VideoCommand::Stop) => break,
            Ok(VideoCommand::Play) => {
                playing = true;
                next_frame_at = Instant::now();
            }
            Ok(VideoCommand::Pause) => playing = false,
            Ok(VideoCommand::SetLoop(loop_frames)) => looping = loop_frames,
            Ok(VideoCommand::Seek(position)) => {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                index = info.frame_at(position);
                match decode_frame(&path, &info, index) {
                    Ok(image) => {
                        let position = info.frame_position(index);
                        let _ = events.send(VideoEvent::Frame {
                            index,
                            position,
                            image,
                            at: Instant::now(),
                        });
                        next_frame_at = Instant::now()
                            + Duration::from_secs_f64(1.0 / info.fps.max(1.0));
                    }
                    Err(error) => {
                        let _ = events.send(VideoEvent::Failed(error));
                        playing = false;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !playing {
            continue;
        }
        if Instant::now() >= next_frame_at {
            index += 1;
            if index >= info.frame_count {
                if looping {
                    index = 0;
                } else {
                    let _ = events.send(VideoEvent::Ended);
                    playing = false;
                    continue;
                }
            }
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            match decode_frame(&path, &info, index) {
                Ok(image) => {
                    let position = info.frame_position(index);
                    let _ = events.send(VideoEvent::Frame {
                        index,
                        position,
                        image,
                        at: Instant::now(),
                    });
                    next_frame_at += Duration::from_secs_f64(1.0 / info.fps.max(1.0));
                }
                Err(error) => {
                    let _ = events.send(VideoEvent::Failed(error));
                    playing = false;
                }
            }
        }
    }
}

impl VideoInfo {
    fn codec_unsupported(&self) -> bool {
        !matches!(
            self.codec.to_ascii_uppercase().as_str(),
            "MJPG" | "MJPEG" | "JPEG" | "AVRN" | ""
        )
    }
}

/// Read an AVI's headers and MJPEG frame table without decoding a picture.
pub fn probe(path: &str) -> Result<VideoInfo, VideoError> {
    probe_with_cancel(path, None)
}

fn probe_with_cancel(
    path: &str,
    cancel: Option<&AtomicBool>,
) -> Result<VideoInfo, VideoError> {
    let cancelled = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
    if cancelled() {
        return Err(VideoError::Cancelled);
    }
    let metadata = std::fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            VideoError::Missing
        } else {
            VideoError::Unreadable
        }
    })?;
    if !metadata.is_file() {
        return Err(VideoError::Missing);
    }
    let mut file = File::open(path).map_err(|_| VideoError::Unreadable)?;
    let length = file
        .seek(SeekFrom::End(0))
        .map_err(|_| VideoError::Unreadable)?;
    if length < 12 {
        return Err(VideoError::Corrupt("shorter than a RIFF header".to_string()));
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| VideoError::Unreadable)?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header)
        .map_err(|_| VideoError::Unreadable)?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"AVI " {
        return Err(VideoError::Unsupported(
            "Only AVI videos are decoded in-process by this build.".to_string(),
        ));
    }
    let mut avih: Option<Avih> = None;
    let mut stream: Option<StreamHeader> = None;
    let mut frames = Vec::new();
    walk_chunks(
        &mut file,
        12,
        length,
        &mut avih,
        &mut stream,
        &mut frames,
        0,
        cancel,
    )?;
    if cancelled() {
        return Err(VideoError::Cancelled);
    }
    let avih = avih.ok_or_else(|| {
        VideoError::Corrupt("the AVI has no main header (avih)".to_string())
    })?;
    let stream = stream.unwrap_or_default();
    let width = avih.width.max(stream.width);
    let height = avih.height.max(stream.height);
    if width == 0 || height == 0 {
        return Err(VideoError::Corrupt("the frame size is zero".to_string()));
    }
    if frames.is_empty() {
        return Err(VideoError::Corrupt("the AVI has no video frames".to_string()));
    }
    let fps = if stream.scale > 0 && stream.rate > 0 {
        f64::from(stream.rate) / f64::from(stream.scale)
    } else if avih.microseconds_per_frame > 0 {
        1_000_000.0 / f64::from(avih.microseconds_per_frame)
    } else {
        30.0
    };
    let fps = if fps.is_finite() && fps > 0.0 {
        fps.clamp(1.0, 240.0)
    } else {
        30.0
    };
    let frame_count = if avih.total_frames > 0 {
        (avih.total_frames as usize).min(frames.len())
    } else {
        frames.len()
    };
    frames.truncate(frame_count);
    let duration = if avih.microseconds_per_frame > 0 && avih.total_frames > 0 {
        f64::from(avih.microseconds_per_frame) * f64::from(avih.total_frames) / 1_000_000.0
    } else {
        frame_count as f64 / fps
    };
    Ok(VideoInfo {
        width,
        height,
        fps,
        duration,
        frame_count: frames.len().max(1),
        frames,
        codec: stream.codec,
    })
}

#[derive(Default)]
struct Avih {
    microseconds_per_frame: u32,
    total_frames: u32,
    width: u32,
    height: u32,
}

impl Avih {
    fn parse(file: &mut File, payload: u64, size: u32) -> Option<Self> {
        if size < 40 {
            return None;
        }
        let mut bytes = [0u8; 40];
        file.seek(SeekFrom::Start(payload)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        Some(Self {
            microseconds_per_frame: u32::from_le_bytes(bytes[0..4].try_into().ok()?),
            total_frames: u32::from_le_bytes(bytes[16..20].try_into().ok()?),
            width: u32::from_le_bytes(bytes[32..36].try_into().ok()?),
            height: u32::from_le_bytes(bytes[36..40].try_into().ok()?),
        })
    }
}

#[derive(Default)]
struct StreamHeader {
    codec: String,
    scale: u32,
    rate: u32,
    width: u32,
    height: u32,
}

impl StreamHeader {
    fn parse_strh(file: &mut File, payload: u64, size: u32) -> Option<Self> {
        if size < 48 {
            return None;
        }
        let mut bytes = [0u8; 48];
        file.seek(SeekFrom::Start(payload)).ok()?;
        file.read_exact(&mut bytes).ok()?;
        if &bytes[0..4] != b"vids" {
            return None;
        }
        Some(Self {
            codec: String::from_utf8_lossy(&bytes[4..8]).trim().to_string(),
            scale: u32::from_le_bytes(bytes[20..24].try_into().ok()?),
            rate: u32::from_le_bytes(bytes[24..28].try_into().ok()?),
            width: 0,
            height: 0,
        })
    }

    fn parse_strf(file: &mut File, payload: u64, size: u32, stream: &mut StreamHeader) {
        if size < 20 {
            return;
        }
        let mut bytes = [0u8; 20];
        if file.seek(SeekFrom::Start(payload)).is_err() || file.read_exact(&mut bytes).is_err() {
            return;
        }
        let width = i32::from_le_bytes(bytes[4..8].try_into().unwrap_or_default());
        let height = i32::from_le_bytes(bytes[8..12].try_into().unwrap_or_default());
        stream.width = width.unsigned_abs();
        stream.height = height.unsigned_abs();
    }
}

/// Walk one level of RIFF chunks. `LIST` payloads recurse; the `movi` list's
/// `##dc`/`##db` chunks are the JPEG frames. The AVI's `hdrl` list carries the
/// two headers the probe reads.
#[allow(clippy::too_many_arguments)]
fn walk_chunks(
    file: &mut File,
    mut position: u64,
    end: u64,
    avih: &mut Option<Avih>,
    stream: &mut Option<StreamHeader>,
    frames: &mut Vec<FrameRef>,
    depth: usize,
    cancel: Option<&AtomicBool>,
) -> Result<(), VideoError> {
    if depth > 8 {
        return Ok(());
    }
    while position + 8 <= end {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(VideoError::Cancelled);
        }
        file.seek(SeekFrom::Start(position))
            .map_err(|_| VideoError::Unreadable)?;
        let mut header = [0u8; 8];
        if file.read_exact(&mut header).is_err() {
            break;
        }
        let id = &header[0..4];
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap_or_default());
        let payload = position + 8;
        let payload_end = payload.saturating_add(u64::from(size)).min(end);
        if size == 0 && &header[0..4] != b"\0\0\0\0" {
            break;
        }
        if id == b"LIST" && size >= 4 {
            let mut list_type = [0u8; 4];
            file.seek(SeekFrom::Start(payload))
                .map_err(|_| VideoError::Unreadable)?;
            file.read_exact(&mut list_type)
                .map_err(|_| VideoError::Unreadable)?;
            if &list_type == b"movi" {
                collect_movi_frames(file, payload + 4, payload_end, frames, depth + 1, cancel)?;
            } else {
                walk_chunks(
                    file,
                    payload + 4,
                    payload_end,
                    avih,
                    stream,
                    frames,
                    depth + 1,
                    cancel,
                )?;
            }
        } else if id == b"avih" {
            if avih.is_none() {
                *avih = Avih::parse(file, payload, size);
            }
        } else if id == b"strh" {
            if stream.is_none() {
                *stream = StreamHeader::parse_strh(file, payload, size);
            }
        } else if id == b"strf" {
            if let Some(stream) = stream.as_mut() {
                StreamHeader::parse_strf(file, payload, size, stream);
            }
        }
        // Chunks are word aligned.
        position = payload_end + u64::from(size & 1);
    }
    Ok(())
}

/// The `movi` list is a flat sequence of `##dc`/`##db` frame chunks (with
/// optional `LIST rec ` groups); the offsets are all the frame table needs.
fn collect_movi_frames(
    file: &mut File,
    mut position: u64,
    end: u64,
    frames: &mut Vec<FrameRef>,
    depth: usize,
    cancel: Option<&AtomicBool>,
) -> Result<(), VideoError> {
    if depth > 8 {
        return Ok(());
    }
    while position + 8 <= end {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(VideoError::Cancelled);
        }
        file.seek(SeekFrom::Start(position))
            .map_err(|_| VideoError::Unreadable)?;
        let mut header = [0u8; 8];
        if file.read_exact(&mut header).is_err() {
            break;
        }
        let id = &header[0..4];
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap_or_default());
        let payload = position + 8;
        let payload_end = payload.saturating_add(u64::from(size)).min(end);
        if size == 0 {
            break;
        }
        if id == b"LIST" && size >= 4 {
            collect_movi_frames(file, payload + 4, payload_end, frames, depth + 1, cancel)?;
        } else if (&id[2..4] == b"dc" || &id[2..4] == b"db") && size >= 4 {
            // Only real JPEG payloads become playable frames. A zeroed or
            // truncated chunk in the middle of a capture is skipped rather
            // than poisoning the whole timeline.
            let mut magic = [0u8; 2];
            if file.seek(SeekFrom::Start(payload)).is_ok()
                && file.read_exact(&mut magic).is_ok()
                && magic == [0xFF, 0xD8]
            {
                frames.push(FrameRef {
                    offset: payload,
                    size,
                });
            }
        }
        position = payload_end + u64::from(size & 1);
    }
    Ok(())
}

/// Decode frame `index` from `info`'s table.
pub fn decode_frame(
    path: &str,
    info: &VideoInfo,
    index: usize,
) -> Result<std::sync::Arc<DecodedImage>, VideoError> {
    let frame = info
        .frames
        .get(index)
        .ok_or_else(|| VideoError::Corrupt(format!("frame {index} is outside the table")))?;
    let mut file = File::open(path).map_err(|_| VideoError::Unreadable)?;
    file.seek(SeekFrom::Start(frame.offset))
        .map_err(|_| VideoError::Unreadable)?;
    let mut bytes = vec![0u8; frame.size as usize];
    file.read_exact(&mut bytes)
        .map_err(|_| VideoError::Unreadable)?;
    let decoded = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
        .map_err(|error| VideoError::Decode(error.to_string()))?;
    let rgba = decoded.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    if width == 0 || height == 0 {
        return Err(VideoError::Decode("the frame has no pixels".to_string()));
    }
    Ok(std::sync::Arc::new(DecodedImage {
        width,
        height,
        data: std::sync::Arc::from(rgba.into_raw()),
        frame_seq: index as u64 + 1,
        source: format!("video:{path}:{index}"),
        has_alpha: false,
    }))
}

/// A small, deterministic MJPEG AVI writer used by the decoder tests and the
/// committed preview scenes. It is not a product encoder; it exists so the real
/// probe/playback path is exercised without a binary fixture.
#[doc(hidden)]
pub fn build_mjpeg_avi(
    width: u32,
    height: u32,
    fps: u32,
    jpeg_frames: &[Vec<u8>],
) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(id);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            out.push(0);
        }
    }
    fn list(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
        let mut payload = Vec::with_capacity(4 + body.len());
        payload.extend_from_slice(kind);
        payload.extend_from_slice(body);
        chunk(out, b"LIST", &payload);
    }

    let frame_count = jpeg_frames.len().max(1) as u32;
    let micros = if fps == 0 { 33_333 } else { 1_000_000 / fps };
    let mut avih = Vec::new();
    avih.extend_from_slice(&micros.to_le_bytes());
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&0x10u32.to_le_bytes());
    avih.extend_from_slice(&frame_count.to_le_bytes());
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&1u32.to_le_bytes());
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&width.to_le_bytes());
    avih.extend_from_slice(&height.to_le_bytes());
    avih.resize(56, 0);

    let mut strh = Vec::new();
    strh.extend_from_slice(b"vids");
    strh.extend_from_slice(b"MJPG");
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&0u16.to_le_bytes());
    strh.extend_from_slice(&0u16.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&1u32.to_le_bytes());
    strh.extend_from_slice(&fps.max(1).to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&frame_count.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&0u32.to_le_bytes());
    strh.extend_from_slice(&[0u8; 8]);
    strh.resize(56, 0);

    let mut strf = Vec::new();
    strf.extend_from_slice(&40u32.to_le_bytes());
    strf.extend_from_slice(&(width as i32).to_le_bytes());
    strf.extend_from_slice(&(height as i32).to_le_bytes());
    strf.extend_from_slice(&1u16.to_le_bytes());
    strf.extend_from_slice(&24u16.to_le_bytes());
    strf.extend_from_slice(b"MJPG");
    strf.extend_from_slice(&((width * height * 3) as u32).to_le_bytes());
    strf.resize(40, 0);

    let mut strl = Vec::new();
    chunk(&mut strl, b"strh", &strh);
    chunk(&mut strl, b"strf", &strf);
    let mut hdrl = Vec::new();
    chunk(&mut hdrl, b"avih", &avih);
    list(&mut hdrl, b"strl", &strl);

    let mut movi = Vec::new();
    for (index, jpeg) in jpeg_frames.iter().enumerate() {
        let id = format!("{:02}dc", index.min(99));
        let id: [u8; 4] = id.as_bytes().try_into().unwrap_or(*b"00dc");
        chunk(&mut movi, &id, jpeg);
    }
    let mut body = Vec::new();
    list(&mut body, b"hdrl", &hdrl);
    list(&mut body, b"movi", &movi);
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(b"AVI ");
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(color: [u8; 3], width: u32, height: u32) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        let image = image::RgbaImage::from_pixel(width, height, image::Rgba([color[0], color[1], color[2], 255]));
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut buffer, image::ImageFormat::Jpeg)
            .expect("encode jpeg");
        buffer.into_inner()
    }

    fn fixture_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    #[test]
    fn an_mjpeg_avi_probes_its_size_timing_and_frames() {
        let dir = fixture_dir();
        let path = dir.path().join("clip.avi");
        let frames = vec![jpeg([220, 20, 20], 64, 32), jpeg([20, 220, 20], 64, 32)];
        std::fs::write(&path, build_mjpeg_avi(64, 32, 10, &frames)).expect("write avi");
        let info = probe(&path.to_string_lossy()).expect("the hand-written AVI probes");
        assert_eq!((info.width, info.height), (64, 32));
        assert_eq!(info.codec, "MJPG");
        assert_eq!(info.frame_count, 2);
        assert_eq!(info.frames.len(), 2);
        assert!((info.fps - 10.0).abs() < 0.01);
        assert!((info.duration - 0.2).abs() < 0.01);
    }

    #[test]
    fn a_frame_decodes_to_rgba_and_the_first_pixel_matches() {
        let dir = fixture_dir();
        let path = dir.path().join("clip.avi");
        std::fs::write(
            &path,
            build_mjpeg_avi(8, 8, 5, &[jpeg([7, 40, 200], 8, 8), jpeg([200, 40, 7], 8, 8)]),
        )
        .expect("write avi");
        let info = probe(&path.to_string_lossy()).expect("probe");
        let frame = decode_frame(&path.to_string_lossy(), &info, 1).expect("decode frame 1");
        assert_eq!((frame.width, frame.height), (8, 8));
        assert_eq!(frame.data.len(), 8 * 8 * 4);
        assert!(frame.data[0] > 150, "the second JPEG's red channel");
        assert_eq!(frame.frame_seq, 2);
    }

    #[test]
    fn a_non_avi_file_reports_an_unsupported_state_not_a_crash() {
        let dir = fixture_dir();
        let path = dir.path().join("clip.mp4");
        std::fs::write(&path, b"not a video").expect("write");
        let error = probe(&path.to_string_lossy()).expect_err("not AVI");
        assert!(matches!(error, VideoError::Corrupt(_) | VideoError::Unsupported(_)));
    }

    #[test]
    fn a_missing_video_is_reported_as_missing() {
        let error = probe("/definitely/not/here/clip.avi").expect_err("missing");
        assert_eq!(error, VideoError::Missing);
    }

    #[test]
    fn frame_lookup_clamps_both_ends() {
        let info = VideoInfo {
            width: 8,
            height: 8,
            fps: 10.0,
            duration: 0.3,
            frame_count: 3,
            frames: vec![
                FrameRef { offset: 0, size: 1 },
                FrameRef { offset: 1, size: 1 },
                FrameRef { offset: 2, size: 1 },
            ],
            codec: "MJPG".to_string(),
        };
        assert_eq!(info.frame_at(-4.0), 0);
        assert_eq!(info.frame_at(0.15), 1);
        assert_eq!(info.frame_at(99.0), 2);
    }
    #[test]
    fn a_cancelled_probe_reports_cancelled_without_reading_frames() {
        let dir = fixture_dir();
        let path = dir.path().join("clip.avi");
        let frames = vec![jpeg([220, 20, 20], 8, 8)];
        std::fs::write(&path, build_mjpeg_avi(8, 8, 5, &frames)).expect("write avi");
        let cancel = AtomicBool::new(true);
        let result = probe_with_cancel(&path.to_string_lossy(), Some(&cancel));
        assert_eq!(result.unwrap_err(), VideoError::Cancelled);
    }

}
