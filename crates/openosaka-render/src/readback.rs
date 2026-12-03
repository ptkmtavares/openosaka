use std::sync::mpsc;

use crate::{
    OPAQUE_ALPHA, RGBA_BYTES, RenderError, context::GpuContext, group::lock, presenter::Presenter, stage::present_pass,
};

/// Cancels a pending map or releases a completed map on every exit path.
struct Unmap<'a>(&'a wgpu::Buffer);

impl Drop for Unmap<'_> {
    fn drop(&mut self) {
        self.0.unmap();
    }
}

impl GpuContext {
    /// Returns the last presented image as RGBA8 at exactly the surface extent (`PresentedFrame::width` ×
    /// `height`): the content rectangle, centered, on opaque black bars. Resampling, filtering, anti-aliasing,
    /// sharpening and colour grading are included, with the 2D interface drawn on top. When such a frame went straight
    /// to the surface, readback rebuilds it in the stage. A presenter of a shared group can no longer read directly
    /// from that group once another presenter drew another frame into it. The staging buffer is created by the first
    /// readback at a target size.
    pub fn readback_rgba(&mut self, presenter: &mut Presenter) -> Result<Vec<u8>, RenderError> {
        if !presenter.has_readable_frame {
            return Err(RenderError("no successful source image is available for readback".into()));
        }
        let surface = (presenter.width, presenter.height);
        let shown_generation = presenter.shown_generation;
        let (rect, source_kind, needs_stage) = presenter
            .targets
            .as_ref()
            .map(|targets| (targets.rect(), targets.scene_kind(), targets.needs_stage()))
            .ok_or_else(|| RenderError("source image readback is unavailable at zero extent".into()))?;
        let (x, y, width, height) = rect;
        if presenter.stage_shown || needs_stage {
            if !presenter.stage_shown {
                let targets = presenter
                    .targets
                    .as_ref()
                    .ok_or_else(|| RenderError("source image readback is unavailable at zero extent".into()))?;
                if lock(&targets.group)?.generation != shown_generation {
                    return Err(RenderError(
                        "the scene target was drawn again for another output after this frame".into(),
                    ));
                }
                presenter.ensure_stage(false)?;
                let pipeline = self.present_pipeline(wgpu::TextureFormat::Rgba8Unorm, source_kind);
                let stage = presenter
                    .stage
                    .as_ref()
                    .ok_or_else(|| RenderError("the stage was not made for the readback".into()))?;
                let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("explicit stage rebuild for readback"),
                });
                present_pass(&mut encoder, &stage.color_view, &pipeline, &stage.source_group, (0, 0, width, height));
                self.queue.submit([encoder.finish()]);
                presenter.stage_shown = true;
            }
            let stage = presenter
                .stage
                .as_mut()
                .ok_or_else(|| RenderError("the stage was not made for the readback".into()))?;
            return self.copy_out(
                &stage.color,
                &mut stage.readback,
                (stage.padded_bytes_per_row, stage.readback_size),
                (width, height),
                surface,
                (x, y),
            );
        }
        let targets = presenter
            .targets
            .as_ref()
            .ok_or_else(|| RenderError("source image readback is unavailable at zero extent".into()))?;
        let mut group = lock(&targets.group)?;
        let group = &mut *group;
        if group.generation != shown_generation {
            return Err(RenderError("the scene target was drawn again for another output after this frame".into()));
        }
        self.copy_out(
            &group.color,
            &mut group.readback,
            (group.padded_bytes_per_row, group.readback_size),
            (width, height),
            surface,
            (x, y),
        )
    }

    /// Copies the `width` by `height` RGBA8 `texture` through `readback` (made on first use, `padded_bytes_per_row` and
    /// `readback_size` being the layout of its size) into the image of a `surface`, at `origin`.
    fn copy_out(
        &self,
        texture: &wgpu::Texture,
        readback: &mut Option<wgpu::Buffer>,
        (padded_bytes_per_row, readback_size): (u32, u64),
        (width, height): (u32, u32),
        (surface_width, surface_height): (u32, u32),
        (x, y): (u32, u32),
    ) -> Result<Vec<u8>, RenderError> {
        let row_bytes = width
            .checked_mul(RGBA_BYTES as u32)
            .ok_or_else(|| RenderError("RGBA readback row size overflows u32".into()))?;
        let required = u64::from(padded_bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or_else(|| RenderError("RGBA readback buffer size overflows".into()))?;
        if required > readback_size {
            return Err(RenderError("preallocated RGBA readback buffer is too small".into()));
        }
        // The result is the whole presented surface: black bars around the content rectangle.
        let surface_row_bytes = surface_width as usize * RGBA_BYTES;
        let output_len = u64::from(surface_width)
            .checked_mul(RGBA_BYTES as u64)
            .and_then(|row| row.checked_mul(u64::from(surface_height)))
            .and_then(|len| usize::try_from(len).ok())
            .ok_or_else(|| RenderError("RGBA output does not fit host address space".into()))?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(output_len)
            .map_err(|error| RenderError::context("allocating explicit RGBA output", error))?;
        rgba.resize(output_len, 0);
        if (width, height) != (surface_width, surface_height) {
            for (row, pixels) in rgba.chunks_exact_mut(surface_row_bytes).enumerate() {
                if row < y as usize || row >= (y + height) as usize {
                    pixels.as_chunks_mut::<{ RGBA_BYTES }>().0.iter_mut().for_each(|pixel| pixel[3] = OPAQUE_ALPHA);
                } else {
                    let left = x as usize * RGBA_BYTES;
                    let right = (x + width) as usize * RGBA_BYTES;
                    let (before, rest) = pixels.split_at_mut(left);
                    let (_, after) = rest.split_at_mut(right - left);
                    before.as_chunks_mut::<{ RGBA_BYTES }>().0.iter_mut().for_each(|pixel| pixel[3] = OPAQUE_ALPHA);
                    after.as_chunks_mut::<{ RGBA_BYTES }>().0.iter_mut().for_each(|pixel| pixel[3] = OPAQUE_ALPHA);
                }
            }
        }
        let device = &self.device;
        let readback = &*readback.get_or_insert_with(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("reusable explicit RGBA readback buffer"),
                size: readback_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("explicit source-image readback") });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = readback.slice(0..required);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let _unmap = Unmap(readback);
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map_err(|error| RenderError::context("waiting for explicit RGBA readback", error))?;
        receiver
            .recv()
            .map_err(|error| RenderError::context("waiting for RGBA map callback", error))?
            .map_err(|error| RenderError::context("mapping explicit RGBA readback", error))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|error| RenderError::context("reading the mapped RGBA readback", error))?;
        for row in 0..height as usize {
            let source_start = row * padded_bytes_per_row as usize;
            let output_start = (y as usize + row) * surface_row_bytes + x as usize * RGBA_BYTES;
            rgba[output_start..output_start + row_bytes as usize]
                .copy_from_slice(&mapped[source_start..source_start + row_bytes as usize]);
        }
        drop(mapped);
        Ok(rgba)
    }
}
