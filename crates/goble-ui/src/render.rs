use crate::color::ColorU;
use crate::geometry::Vector2F;
use crate::platform::text_atlas::FontWeight;
use crate::theme::FontFamily;

/// A 2D renderer command emitted by elements during paint.
#[derive(Clone, Debug)]
pub enum RenderCommand {
    FillRect {
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    },
    /// A fill whose alpha ramps 0 -> 1 from left to right (used to fade text
    /// out near an edge; `color` is the opaque right-side color).
    FillRectFadeRight {
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    },
    /// A fill whose alpha ramps 1 -> 0 from left to right: the mirror of
    /// [`RenderCommand::FillRectFadeRight`], used for the fade at the left edge
    /// of a region scrolled off its start.
    FillRectFadeLeft {
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    },
    /// A fill whose alpha ramps 1 -> 0 from top to bottom: the fade that lets
    /// content dissolve under the chat transcript's top edge. It shares the
    /// CSV table fades' Gaussian-like stop curve, so every edge fade in the
    /// app eases the same way.
    FillRectFadeTop {
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    },
    /// A fill whose alpha ramps 0 -> 1 from top to bottom: the fade above the
    /// composer, opaque at the card and transparent towards the transcript.
    FillRectFadeBottom {
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    },
    /// A radial fill: opaque at the centre of `rect`, solid through
    /// `solid_radius`, then easing to transparent at half the shorter side of
    /// `rect` with the same curve as the edge fades. A square `rect` is a
    /// circular dissolve; used for the close-X patch on a tab chip so the label
    /// dissolves into the chip under the button instead of a streaky band. The
    /// solid core can be sized to an overlay circle so the fade starts at that
    /// circle's edge rather than leaving a flat gap.
    FillRectRadial {
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
        solid_radius: f32,
    },
    StrokeRect {
        rect: crate::geometry::RectF,
        color: ColorU,
        width: f32,
        corner_radius: f32,
    },
    DrawText {
        origin: Vector2F,
        text: String,
        font_size: f32,
        color: ColorU,
        max_width: f32,
        line_height: f32,
        font_weight: FontWeight,
        font_family: FontFamily,
        font_italic: bool,
    },
    DrawIcon {
        origin: Vector2F,
        name: String,
        size: f32,
        color: ColorU,
    },
    /// Draw a rectangular region of an RGBA8 image, scaled to `rect`.
    ///
    /// `data` is `width * height * 4` bytes. The engine caches the texture per
    /// `source` and only re-uploads when `frame_seq` changes, so a live screen
    /// stream (which holds one stable pane) does not re-upload unchanged frames.
    DrawImage {
        rect: crate::geometry::RectF,
        source: String,
        width: u32,
        height: u32,
        /// Monotonic per-source value; a change means the pixels did too.
        frame_seq: u64,
        /// RGBA8 pixel data (`width * height * 4` bytes).
        data: std::sync::Arc<[u8]>,
    },
    ClipRect(crate::geometry::RectF),
    PopClip,
}

/// A 2D renderer that accumulates render commands.
///
/// In a real windowing backend these commands are translated into a wgpu
/// render pass (solid quads, rounded corners via SDF, text textures, icon
/// textures). Offline tests can inspect the command list.
#[derive(Default)]
pub struct Renderer {
    commands: Vec<RenderCommand>,
    /// The regions clips in force are painted into, outermost first. They are
    /// what [`Renderer::visible`] tests against, so a run scrolled out of its
    /// viewport never reaches the text atlas: the atlas is packed per run and
    /// a long terminal history would otherwise evict the window's own chrome.
    clips: Vec<crate::geometry::RectF>,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
            clips: Vec::new(),
        }
    }

    /// Whether any part of `bounds` can reach the frame through the clips in
    /// force. A run outside every clip of its ancestors draws nothing, so
    /// painting it (and sizing it into the text atlas) is wasted work.
    pub fn visible(&self, bounds: crate::geometry::RectF) -> bool {
        self.clips
            .last()
            .is_none_or(|clip| clip.intersects(&bounds))
    }

    pub fn fill_rect(&mut self, rect: crate::geometry::RectF, color: ColorU) {
        self.commands.push(RenderCommand::FillRect {
            rect,
            color,
            corner_radius: 0.0,
        });
    }

    pub fn fill_rounded_rect(
        &mut self,
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    ) {
        self.commands.push(RenderCommand::FillRect {
            rect,
            color,
            corner_radius,
        });
    }

    /// Fills a rect whose alpha ramps from fully transparent (left) to fully
    /// opaque (right). Used to fade content out near the right edge of a row.
    pub fn fill_rect_fade_right(
        &mut self,
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    ) {
        self.commands.push(RenderCommand::FillRectFadeRight {
            rect,
            color,
            corner_radius,
        });
    }

    /// Fills a rect whose alpha ramps from fully opaque (left) to fully
    /// transparent (right). The mirror of [`Renderer::fill_rect_fade_right`].
    pub fn fill_rect_fade_left(
        &mut self,
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    ) {
        self.commands.push(RenderCommand::FillRectFadeLeft {
            rect,
            color,
            corner_radius,
        });
    }

    /// Fills a rect whose alpha ramps from fully opaque (top) to fully
    /// transparent (bottom). Used by the chat transcript's top edge, with the
    /// same Gaussian-like curve as the table's side fades.
    pub fn fill_rect_fade_top(
        &mut self,
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    ) {
        self.commands.push(RenderCommand::FillRectFadeTop {
            rect,
            color,
            corner_radius,
        });
    }

    /// Fills a rect whose alpha ramps from fully transparent (top) to fully
    /// opaque (bottom). Used by the fade immediately above the composer.
    pub fn fill_rect_fade_bottom(
        &mut self,
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
    ) {
        self.commands.push(RenderCommand::FillRectFadeBottom {
            rect,
            color,
            corner_radius,
        });
    }

    /// Fills a rect with a radial dissolve: opaque at its centre and through
    /// `solid_radius`, then fading to transparent at half its shorter side with
    /// the shared edge-fade curve. `solid_radius` is in the same units as
    /// `rect` (logical points); pass `0.0` to fade from the centre.
    pub fn fill_rect_radial(
        &mut self,
        rect: crate::geometry::RectF,
        color: ColorU,
        corner_radius: f32,
        solid_radius: f32,
    ) {
        self.commands.push(RenderCommand::FillRectRadial {
            rect,
            color,
            corner_radius,
            solid_radius,
        });
    }

    pub fn stroke_rect(
        &mut self,
        rect: crate::geometry::RectF,
        color: ColorU,
        width: f32,
        corner_radius: f32,
    ) {
        self.commands.push(RenderCommand::StrokeRect {
            rect,
            color,
            width,
            corner_radius,
        });
    }

    pub fn draw_text(
        &mut self,
        origin: Vector2F,
        text: impl Into<String>,
        font_size: f32,
        color: ColorU,
        max_width: f32,
        line_height: f32,
    ) {
        self.commands.push(RenderCommand::DrawText {
            origin,
            text: text.into(),
            font_size,
            color,
            max_width,
            line_height,
            font_weight: FontWeight::Regular,
            font_family: FontFamily::System,
            font_italic: false,
        });
    }

    pub fn draw_text_weighted(
        &mut self,
        origin: Vector2F,
        text: impl Into<String>,
        font_size: f32,
        color: ColorU,
        max_width: f32,
        font_weight: FontWeight,
    ) {
        self.draw_text_with_font(
            origin,
            text,
            font_size,
            color,
            max_width,
            1.2,
            font_weight,
            FontFamily::System,
            false,
        )
    }

    /// Draw text with an explicit font family (e.g. `FontFamily::Mono` for
    /// terminal output) and an oblique/italic face.
    pub fn draw_text_with_font(
        &mut self,
        origin: Vector2F,
        text: impl Into<String>,
        font_size: f32,
        color: ColorU,
        max_width: f32,
        line_height: f32,
        font_weight: FontWeight,
        font_family: FontFamily,
        font_italic: bool,
    ) {
        self.commands.push(RenderCommand::DrawText {
            origin,
            text: text.into(),
            font_size,
            color,
            max_width,
            line_height,
            font_weight,
            font_family,
            font_italic,
        });
    }

    pub fn draw_icon(
        &mut self,
        origin: Vector2F,
        name: impl Into<String>,
        size: f32,
        color: ColorU,
    ) {
        self.commands.push(RenderCommand::DrawIcon {
            origin,
            name: name.into(),
            size,
            color,
        });
    }

    /// Draw an RGBA8 image scaled to `rect`. See [`RenderCommand::DrawImage`].
    pub fn draw_image(
        &mut self,
        rect: crate::geometry::RectF,
        source: impl Into<String>,
        width: u32,
        height: u32,
        frame_seq: u64,
        data: std::sync::Arc<[u8]>,
    ) {
        self.commands.push(RenderCommand::DrawImage {
            rect,
            source: source.into(),
            width,
            height,
            frame_seq,
            data,
        });
    }

    pub fn clip_rect(&mut self, rect: crate::geometry::RectF) {
        self.clips.push(rect);
        self.commands.push(RenderCommand::ClipRect(rect));
    }

    pub fn pop_clip(&mut self) {
        self.clips.pop();
        self.commands.push(RenderCommand::PopClip);
    }

    pub fn commands(&self) -> &[RenderCommand] {
        &self.commands
    }

    /// The number of commands painted so far. A wrapper that paints a child
    /// and then re-colours the text the child drew marks this before the
    /// child's paint and reads the new commands back with [`Self::commands_since`].
    pub(crate) fn command_count(&self) -> usize {
        self.commands.len()
    }

    /// The commands painted after `start`, in paint order.
    pub(crate) fn commands_since(&self, start: usize) -> &[RenderCommand] {
        self.commands.get(start..).unwrap_or(&[])
    }

    pub fn clear(&mut self) {
        self.commands.clear();
    }

    /// Append already-built commands, in paint order. A deferred layer uses
    /// this to replay a panel captured on the tree pass at the frame's top.
    pub(crate) fn append_commands(&mut self, commands: &[RenderCommand], offset: Vector2F) {
        for command in commands {
            let mut command = command.clone();
            offset_command(&mut command, offset);
            self.commands.push(command);
        }
    }
}

fn offset_command(command: &mut RenderCommand, offset: Vector2F) {
    if offset == Vector2F::zero() {
        return;
    }
    match command {
        RenderCommand::FillRect { rect, .. }
        | RenderCommand::FillRectFadeRight { rect, .. }
        | RenderCommand::FillRectFadeLeft { rect, .. }
        | RenderCommand::FillRectFadeTop { rect, .. }
        | RenderCommand::FillRectFadeBottom { rect, .. }
        | RenderCommand::FillRectRadial { rect, .. }
        | RenderCommand::StrokeRect { rect, .. }
        | RenderCommand::DrawImage { rect, .. }
        | RenderCommand::ClipRect(rect) => {
            rect.origin.x += offset.x;
            rect.origin.y += offset.y;
        }
        RenderCommand::DrawText { origin, .. } | RenderCommand::DrawIcon { origin, .. } => {
            origin.x += offset.x;
            origin.y += offset.y;
        }
        RenderCommand::PopClip => {}
    }
}
