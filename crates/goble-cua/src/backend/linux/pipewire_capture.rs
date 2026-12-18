//! PipeWire frame capture for xdg-desktop-portal ScreenCast streams.
//!
//! The portal returns a PipeWire node id plus a connected remote fd
//! (`org.freedesktop.portal.ScreenCast.OpenPipeWireRemote`). With the optional
//! `wayland-pipewire` Cargo feature this module connects a capture stream to
//! that fd, negotiates raw video, copies each dequeued buffer into owned RGBA
//! pixels and tears the stream down again. Without the feature the portal
//! session and RemoteDesktop input still work, and capture fails honestly with
//! `PIPEWIRE_UNAVAILABLE`.

use std::time::Duration;

use crate::backend::linux::dbus::ReceivedFd;
use crate::error::{CuaError, CuaResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba,
    Bgra,
    Rgbx,
    Bgrx,
    Rgb,
    Bgr,
}

impl PixelFormat {
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba | Self::Bgra | Self::Rgbx | Self::Bgrx => 4,
            Self::Rgb | Self::Bgr => 3,
        }
    }
}

/// One captured PipeWire frame, owned by this side and independent of the
/// re-used PipeWire buffer pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub stride: i32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

/// A tightly packed RGBA frame ready for PNG encoding, cropping and delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl CapturedFrame {
    /// Copy a frame from a strided PipeWire buffer into tightly packed pixels.
    pub fn from_strided(
        width: u32,
        height: u32,
        stride: i32,
        format: PixelFormat,
        source: &[u8],
    ) -> CuaResult<Self> {
        let bpp = format.bytes_per_pixel();
        let stride_abs = stride.unsigned_abs() as usize;
        let row_bytes = width as usize * bpp;
        if stride_abs < row_bytes {
            return Err(CuaError::new(
                "CAPTURE_FAILED",
                format!(
                    "Captured buffer stride {stride} is smaller than one {width}px row ({row_bytes} bytes)"
                ),
            ));
        }
        let needed = if height == 0 {
            0
        } else {
            stride_abs * (height as usize - 1) + row_bytes
        };
        if source.len() < needed {
            return Err(CuaError::new(
                "CAPTURE_FAILED",
                format!(
                    "Captured buffer is {} bytes but {width}x{height} needs {needed}",
                    source.len()
                ),
            ));
        }
        let mut data = Vec::with_capacity(row_bytes * height as usize);
        for row in 0..height as usize {
            let start = if stride >= 0 {
                row * stride_abs
            } else {
                (height as usize - 1 - row) * stride_abs
            };
            data.extend_from_slice(&source[start..start + row_bytes]);
        }
        Ok(Self {
            width,
            height,
            stride,
            format,
            data,
        })
    }

    pub fn to_rgba(&self) -> RgbaFrame {
        let bpp = self.format.bytes_per_pixel();
        let pixels = self.width as usize * self.height as usize;
        let mut rgba = Vec::with_capacity(pixels * 4);
        match self.format {
            PixelFormat::Rgba => {
                rgba.extend_from_slice(&self.data[..pixels * 4]);
            }
            PixelFormat::Rgbx => {
                for chunk in self.data.chunks_exact(4) {
                    rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
                }
            }
            PixelFormat::Bgra => {
                for chunk in self.data.chunks_exact(4) {
                    rgba.extend_from_slice(&[chunk[2], chunk[1], chunk[0], chunk[3]]);
                }
            }
            PixelFormat::Bgrx => {
                for chunk in self.data.chunks_exact(4) {
                    rgba.extend_from_slice(&[chunk[2], chunk[1], chunk[0], 255]);
                }
            }
            PixelFormat::Rgb => {
                for chunk in self.data.chunks_exact(3) {
                    rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
                }
            }
            PixelFormat::Bgr => {
                for chunk in self.data.chunks_exact(3) {
                    rgba.extend_from_slice(&[chunk[2], chunk[1], chunk[0], 255]);
                }
            }
        }
        let _ = bpp;
        RgbaFrame {
            width: self.width,
            height: self.height,
            rgba,
        }
    }
}

impl RgbaFrame {
    /// Crop the intersection of `crop` (in source pixel coordinates) with the
    /// frame. A crop that misses the frame returns `CAPTURE_OUTSIDE_STREAM`.
    pub fn crop(&self, x: i64, y: i64, width: u32, height: u32) -> CuaResult<Self> {
        let frame_w = i64::from(self.width);
        let frame_h = i64::from(self.height);
        let x0 = x.max(0).min(frame_w);
        let y0 = y.max(0).min(frame_h);
        let x1 = (x + i64::from(width)).max(0).min(frame_w);
        let y1 = (y + i64::from(height)).max(0).min(frame_h);
        if x1 <= x0 || y1 <= y0 {
            return Err(CuaError::new(
                "CAPTURE_OUTSIDE_STREAM",
                "The requested window lies outside the portal's captured stream; select a matching monitor or window source in the portal dialog",
            ));
        }
        let (out_w, out_h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let mut rgba = Vec::with_capacity(out_w as usize * out_h as usize * 4);
        for row in y0..y1 {
            let start = ((row as u32 * self.width + x0 as u32) * 4) as usize;
            let end = start + out_w as usize * 4;
            rgba.extend_from_slice(&self.rgba[start..end]);
        }
        Ok(Self {
            width: out_w,
            height: out_h,
            rgba,
        })
    }

    pub fn encode_png(&self) -> CuaResult<Vec<u8>> {
        let image = image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .ok_or_else(|| {
                CuaError::new(
                    "CAPTURE_FAILED",
                    "Captured RGBA buffer size does not match its dimensions",
                )
            })?;
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|error| {
                CuaError::new("CAPTURE_FAILED", format!("PNG encoding failed: {error}"))
            })?;
        Ok(png)
    }
}

pub fn capture_available() -> bool {
    cfg!(feature = "wayland-pipewire")
}

/// Capture one frame from `node_id` using the portal's PipeWire remote fd.
pub fn capture_frame(
    fd: ReceivedFd,
    node_id: u32,
    timeout: Duration,
) -> CuaResult<CapturedFrame> {
    #[cfg(feature = "wayland-pipewire")]
    {
        imp::capture_frame(fd, node_id, timeout)
    }
    #[cfg(not(feature = "wayland-pipewire"))]
    {
        drop(fd);
        let _ = (node_id, timeout);
        Err(CuaError::new(
            "PIPEWIRE_UNAVAILABLE",
            "Wayland portal capture requires a goble-cua build with the `wayland-pipewire` feature and libpipewire-0.3 at runtime; the portal session and RemoteDesktop input are available without it",
        ))
    }
}

#[cfg(feature = "wayland-pipewire")]
mod imp {
    use std::cell::RefCell;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use pipewire as pw;
    use pw::spa;
    use pw::spa::pod::Pod;
    use pw::spa::utils::Direction;
    use pw::stream::StreamFlags;

    use super::{CapturedFrame, PixelFormat};
    use crate::backend::linux::dbus::ReceivedFd;
    use crate::error::{CuaError, CuaResult};

    struct CaptureState {
        format: spa::param::video::VideoInfoRaw,
        width: u32,
        height: u32,
        pixels: Option<PixelFormat>,
        frame: Option<CapturedFrame>,
        error: Option<String>,
        streaming: bool,
    }

    #[allow(unsafe_code)]
    fn own_fd(fd: ReceivedFd) -> OwnedFd {
        // SAFETY: ReceivedFd uniquely owns a valid descriptor received from
        // the portal over SCM_RIGHTS; into_raw_fd relinquishes that ownership.
        unsafe { std::os::fd::OwnedFd::from_raw_fd(fd.into_raw_fd()) }
    }

    fn pipewire_format(format: spa::param::video::VideoFormat) -> Option<PixelFormat> {
        use spa::param::video::VideoFormat;
        match format {
            VideoFormat::RGBA => Some(PixelFormat::Rgba),
            VideoFormat::BGRA => Some(PixelFormat::Bgra),
            VideoFormat::RGBx => Some(PixelFormat::Rgbx),
            VideoFormat::BGRx => Some(PixelFormat::Bgrx),
            VideoFormat::RGB => Some(PixelFormat::Rgb),
            VideoFormat::BGR => Some(PixelFormat::Bgr),
            _ => None,
        }
    }

    pub fn capture_frame(
        fd: ReceivedFd,
        node_id: u32,
        timeout: Duration,
    ) -> CuaResult<CapturedFrame> {
        pw::init();
        let owned = own_fd(fd);
        let mainloop = pw::main_loop::MainLoopRc::new(None)
            .map_err(|error| CuaError::new("CAPTURE_FAILED", format!("PipeWire main loop: {error}")))?;
        let context = pw::context::ContextRc::new(&mainloop, None)
            .map_err(|error| CuaError::new("CAPTURE_FAILED", format!("PipeWire context: {error}")))?;
        let core = context
            .connect_fd(owned, None)
            .map_err(|error| CuaError::new("CAPTURE_FAILED", format!("PipeWire connect: {error}")))?;
        let properties = pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        };
        let stream = pw::stream::StreamBox::new(&core, "goble-cua-capture", properties)
            .map_err(|error| CuaError::new("CAPTURE_FAILED", format!("PipeWire stream: {error}")))?;
        let state = Rc::new(RefCell::new(CaptureState {
            format: Default::default(),
            width: 0,
            height: 0,
            pixels: None,
            frame: None,
            error: None,
            streaming: false,
        }));
        let listener_state = Rc::clone(&state);
        let _listener = stream
            .add_local_listener_with_user_data(listener_state)
            .state_changed(|_, state, _old, new| {
                let mut state = state.borrow_mut();
                match new {
                    pw::stream::StreamState::Streaming => state.streaming = true,
                    pw::stream::StreamState::Error(message) => {
                        state.error = Some(message.clone());
                    }
                    _ => {}
                }
            })
            .param_changed(|_, state, id, param| {
                if id != spa::param::ParamType::Format.as_raw() {
                    return;
                }
                let Some(param) = param else {
                    return;
                };
                let Ok((media_type, media_subtype)) =
                    spa::param::format_utils::parse_format(param)
                else {
                    return;
                };
                if media_type != spa::param::format::MediaType::Video
                    || media_subtype != spa::param::format::MediaSubtype::Raw
                {
                    return;
                }
                let mut state = state.borrow_mut();
                if state.format.parse(param).is_ok() {
                    let size = state.format.size();
                    state.width = size.width;
                    state.height = size.height;
                    state.pixels = pipewire_format(state.format.format());
                }
            })
            .process(|stream, state| {
                let mut state = state.borrow_mut();
                if state.frame.is_some() {
                    return;
                }
                let Some(mut buffer) = stream.dequeue_buffer() else {
                    state.error = Some("PipeWire stream ran out of buffers".to_string());
                    return;
                };
                let datas = buffer.datas_mut();
                let Some(data) = datas.first_mut() else {
                    state.error = Some("PipeWire buffer carried no planes".to_string());
                    return;
                };
                let (offset, size, stride) = {
                    let chunk = data.chunk();
                    (
                        chunk.offset() as usize,
                        chunk.size() as usize,
                        chunk.stride(),
                    )
                };
                let Some(bytes) = data.data() else {
                    state.error = Some(
                        "PipeWire buffer is not CPU-mapped (DMA-BUF capture requires a mapped memory format)"
                            .to_string(),
                    );
                    return;
                };
                if offset.saturating_add(size) > bytes.len() {
                    state.error = Some("PipeWire buffer chunk exceeds mapped data".to_string());
                    return;
                }
                let Some(format) = state.pixels else {
                    state.error = Some("PipeWire negotiated an unsupported video format".to_string());
                    return;
                };
                match CapturedFrame::from_strided(
                    state.width,
                    state.height,
                    stride,
                    format,
                    &bytes[offset..offset + size],
                ) {
                    Ok(frame) => state.frame = Some(frame),
                    Err(error) => state.error = Some(error.message),
                }
            })
            .register()
            .map_err(|error| CuaError::new("CAPTURE_FAILED", format!("PipeWire listener: {error}")))?;

        let format_object = pw::spa::pod::object!(
            spa::utils::SpaTypes::ObjectParamFormat,
            spa::param::ParamType::EnumFormat,
            spa::pod::property!(
                spa::param::format::FormatProperties::MediaType,
                Id,
                spa::param::format::MediaType::Video
            ),
            spa::pod::property!(
                spa::param::format::FormatProperties::MediaSubtype,
                Id,
                spa::param::format::MediaSubtype::Raw
            ),
            spa::pod::property!(
                spa::param::format::FormatProperties::VideoFormat,
                Choice,
                Enum,
                Id,
                spa::param::video::VideoFormat::RGBA,
                spa::param::video::VideoFormat::RGBA,
                spa::param::video::VideoFormat::RGBx,
                spa::param::video::VideoFormat::BGRx,
                spa::param::video::VideoFormat::BGRA,
                spa::param::video::VideoFormat::RGB,
                spa::param::video::VideoFormat::BGR
            ),
        );
        let values: Vec<u8> = spa::pod::serialize::PodSerializer::serialize(
            std::io::Cursor::new(Vec::new()),
            &spa::pod::Value::Object(format_object),
        )
        .map_err(|error| CuaError::new("CAPTURE_FAILED", format!("PipeWire format pod: {error}")))?
        .0
        .into_inner();
        let mut params = [Pod::from_bytes(&values).ok_or_else(|| {
            CuaError::new("CAPTURE_FAILED", "PipeWire format pod could not be parsed")
        })?];
        stream
            .connect(
                Direction::Input,
                Some(node_id),
                StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
                &mut params,
            )
            .map_err(|error| CuaError::new("CAPTURE_FAILED", format!("PipeWire stream connect: {error}")))?;

        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let slice = remaining.min(Duration::from_millis(50));
            let _ = mainloop
                .loop_()
                .iterate(pw::loop_::Timeout::Finite(slice));
            let (frame, error) = {
                let state = state.borrow();
                (state.frame.clone(), state.error.clone())
            };
            if let Some(frame) = frame {
                return Ok(frame);
            }
            if let Some(error) = error {
                return Err(CuaError::new("CAPTURE_FAILED", error));
            }
        }
        Err(CuaError::new(
            "CAPTURE_TIMEOUT",
            format!("Timed out after {} ms waiting for a PipeWire frame", timeout.as_millis()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strided_bgrx_frame_is_packed_and_converted_to_rgba() {
        // 2x2 BGRx with a 12-byte stride (4 bytes padding per row).
        let source = [
            0x10, 0x20, 0x30, 0xff, 0x40, 0x50, 0x60, 0xff, 0, 0, 0, 0, 0x11, 0x22, 0x33,
            0xff, 0x44, 0x55, 0x66, 0xff, 0, 0, 0, 0,
        ];
        let frame = CapturedFrame::from_strided(2, 2, 12, PixelFormat::Bgrx, &source).unwrap();
        assert_eq!(frame.data.len(), 16);
        let rgba = frame.to_rgba();
        assert_eq!(
            rgba.rgba,
            vec![0x30, 0x20, 0x10, 255, 0x60, 0x50, 0x40, 255, 0x33, 0x22, 0x11, 255, 0x66, 0x55, 0x44, 255]
        );
    }

    #[test]
    fn negative_stride_rows_are_reversed() {
        let source = [1, 2, 3, 255, 4, 5, 6, 255];
        let frame = CapturedFrame::from_strided(2, 1, -8, PixelFormat::Rgba, &source).unwrap();
        assert_eq!(frame.data, source);
    }

    #[test]
    fn crop_clamps_and_outside_returns_explicit_error() {
        let frame = RgbaFrame {
            width: 4,
            height: 3,
            rgba: (0..4 * 3 * 4).map(|value| value as u8).collect(),
        };
        let cropped = frame.crop(1, 1, 2, 2).unwrap();
        assert_eq!((cropped.width, cropped.height), (2, 2));
        assert_eq!(cropped.rgba.len(), 16);
        let error = frame.crop(10, 10, 2, 2).unwrap_err();
        assert_eq!(error.code, "CAPTURE_OUTSIDE_STREAM");
    }

    #[test]
    fn png_encoding_produces_a_png_signature() {
        let frame = RgbaFrame {
            width: 1,
            height: 1,
            rgba: vec![255, 0, 0, 255],
        };
        let png = frame.encode_png().unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
