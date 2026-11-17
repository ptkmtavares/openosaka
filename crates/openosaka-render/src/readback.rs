use std::sync::mpsc;

use crate::{RenderError, context::GpuContext, group::lock, presenter::Presenter};

impl GpuContext {
    /// Returns the last presented image as RGBA8 at exactly the surface extent (`PresentedFrame::width` ×
    /// `height`): the content rectangle from the scene target of the presenter's group, centered, on opaque black bars.
    /// A presenter of a shared group can no longer read its frame once another presenter drew another one into the
    /// group's target. The staging buffer is created by the first readback at a target size.
    pub fn readback_rgba(&self, presenter: &mut Presenter) -> Result<Vec<u8>, RenderError> {
        if !presenter.has_readable_frame {
            return Err(RenderError("no successful source image is available for readback".into()));
        }
        let surface_width = presenter.width;
        let surface_height = presenter.height;
        let targets = presenter
            .targets
            .as_ref()
            .filter(|targets| targets.width != 0 && targets.height != 0)
            .ok_or_else(|| RenderError("source image readback is unavailable at zero extent".into()))?;
        let mut group = lock(&targets.group)?;
        let group = &mut *group;
        if group.generation != presenter.shown_generation {
            return Err(RenderError("the scene target was drawn again for another output after this frame".into()));
        }
        let row_bytes = targets
            .width
            .checked_mul(crate::RGBA_BYTES as u32)
            .ok_or_else(|| RenderError("RGBA readback row size overflows u32".into()))?;
        let required = u64::from(group.padded_bytes_per_row)
            .checked_mul(u64::from(targets.height))
            .ok_or_else(|| RenderError("RGBA readback buffer size overflows".into()))?;
        if required > group.readback_size {
            return Err(RenderError("preallocated RGBA readback buffer is too small".into()));
        }
        // The result is the whole presented surface: black bars around the content rectangle.
        let surface_row_bytes = surface_width as usize * crate::RGBA_BYTES;
        let output_len = u64::from(surface_width)
            .checked_mul(crate::RGBA_BYTES as u64)
            .and_then(|row| row.checked_mul(u64::from(surface_height)))
            .and_then(|len| usize::try_from(len).ok())
            .ok_or_else(|| RenderError("RGBA output does not fit host address space".into()))?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(output_len)
            .map_err(|error| RenderError::context("allocating explicit RGBA output", error))?;
        rgba.resize(output_len, 0);
        if (targets.width, targets.height) != (surface_width, surface_height) {
            rgba.as_chunks_mut::<{ crate::RGBA_BYTES }>().0.iter_mut().for_each(|pixel| pixel[3] = crate::OPAQUE_ALPHA);
        }
        let readback_size = group.readback_size;
        let device = &self.device;
        let readback = &*group.readback.get_or_insert_with(|| {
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
                texture: &group.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(group.padded_bytes_per_row),
                    rows_per_image: Some(targets.height),
                },
            },
            wgpu::Extent3d { width: targets.width, height: targets.height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);
        let slice = readback.slice(0..required);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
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
        for row in 0..targets.height as usize {
            let source_start = row * group.padded_bytes_per_row as usize;
            let output_start = (targets.y as usize + row) * surface_row_bytes + targets.x as usize * crate::RGBA_BYTES;
            rgba[output_start..output_start + row_bytes as usize]
                .copy_from_slice(&mapped[source_start..source_start + row_bytes as usize]);
        }
        drop(mapped);
        readback.unmap();
        Ok(rgba)
    }
}
