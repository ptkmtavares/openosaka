//! The cut of a shaped window where the window system cannot shape one: the surface composites with what is behind it,
//! and after the frame is composed every pixel outside the visible rectangles is written transparent.

use crate::{RenderError, context::with_error_scopes};

/// A rectangle `(x, y, width, height)` in surface pixels.
type Rect = (u32, u32, u32, u32);

/// What of a window stays seen: the `visible` rectangles `(x, y, width, height)` of a surface of `size` pixels, in bands
/// of rows listed top to bottom and left to right, as a clip mask gives them.
#[derive(Clone, Copy, Debug)]
pub struct Cut<'a> {
    /// The surface the rectangles are on.
    pub size: (u32, u32),
    /// What is seen of it.
    pub visible: &'a [(u32, u32, u32, u32)],
}

/// One vertex: a position in normalized device coordinates.
const VERTEX_BYTES: u64 = 8;

/// The pipelines and the hidden area of one see-through surface.
pub(crate) struct Cutout {
    /// Makes the whole frame opaque: the passes before it do not promise an alpha of one.
    opaque: wgpu::RenderPipeline,
    /// Writes the hidden area transparent.
    hide: wgpu::RenderPipeline,
    /// Two triangles for each hidden rectangle.
    vertices: Option<(wgpu::Buffer, u32)>,
}

impl Cutout {
    /// The pipelines for a surface of `format`, hiding nothing until [`Cutout::hide`].
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        with_error_scopes(device, "creating the window cut", || {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("window cut shader"),
                source: wgpu::ShaderSource::Wgsl(include_str!("shaders/cutout.wgsl").into()),
            });
            let pipeline = |entry: &str, fragment: &str, mask, buffers: &[_]| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("window cut"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers,
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fragment),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: mask })],
                    }),
                    multiview_mask: None,
                    cache: None,
                })
            };
            let attributes = wgpu::vertex_attr_array![0 => Float32x2];
            let buffers = [Some(wgpu::VertexBufferLayout {
                array_stride: VERTEX_BYTES,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })];
            let opaque = pipeline("vs_whole", "fs_opaque", wgpu::ColorWrites::ALPHA, &[]);
            let hide = pipeline("vs_hidden", "fs_hidden", wgpu::ColorWrites::ALL, &buffers);
            Ok(Self { opaque, hide, vertices: None })
        })
    }

    /// Takes the hidden area of `cut`.
    pub(crate) fn hide(&mut self, device: &wgpu::Device, cut: Cut<'_>) -> Result<(), RenderError> {
        self.vertices =
            with_error_scopes(device, "cutting the window", || hidden_vertices(device, cut.size, cut.visible))?;
        Ok(())
    }

    /// Cuts the composed frame in `target`.
    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.opaque);
        pass.draw(0..3, 0..1);
        if let Some((vertices, count)) = &self.vertices {
            pass.set_pipeline(&self.hide);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }
}

/// The vertex buffer of the hidden area and its vertex count; `None` when nothing is hidden.
fn hidden_vertices(
    device: &wgpu::Device,
    size: (u32, u32),
    visible: &[Rect],
) -> Result<Option<(wgpu::Buffer, u32)>, RenderError> {
    let (width, height) = (size.0 as f32, size.1 as f32);
    let mut bytes = Vec::new();
    for (x, y, w, h) in hidden(size, visible) {
        let (left, right) = (x as f32 / width * 2.0 - 1.0, (x + w) as f32 / width * 2.0 - 1.0);
        let (top, bottom) = (1.0 - y as f32 / height * 2.0, 1.0 - (y + h) as f32 / height * 2.0);
        for (vx, vy) in [(left, top), (left, bottom), (right, top), (right, top), (left, bottom), (right, bottom)] {
            bytes.extend_from_slice(&vx.to_le_bytes());
            bytes.extend_from_slice(&vy.to_le_bytes());
        }
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("window cut area"),
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::VERTEX,
        mapped_at_creation: true,
    });
    buffer
        .slice(..)
        .get_mapped_range_mut()
        .map_err(|error| RenderError::context("mapping the window cut area", error))?
        .copy_from_slice(&bytes);
    buffer.unmap();
    Ok(Some((buffer, (bytes.len() as u64 / VERTEX_BYTES) as u32)))
}

/// What of a surface of `size` the `visible` rectangles leave out. They come in bands, as a clip mask gives them: rows of
/// one height, listed top to bottom and left to right.
fn hidden(size: (u32, u32), visible: &[Rect]) -> Vec<Rect> {
    let (width, height) = size;
    let mut out = Vec::new();
    let mut covered = 0;
    let mut rest = visible;
    while let Some(&(_, y, _, h)) = rest.first() {
        let (band, after) = rest.split_at(rest.iter().take_while(|rect| rect.1 == y).count());
        rest = after;
        let (top, bottom) = (y.min(height), y.saturating_add(h).min(height));
        if top > covered {
            out.push((0, covered, width, top - covered));
        }
        let mut left = 0;
        for &(x, _, w, _) in band {
            if x.min(width) > left {
                out.push((left, top, x.min(width) - left, bottom - top));
            }
            left = left.max(x.saturating_add(w).min(width));
        }
        if width > left {
            out.push((left, top, width - left, bottom - top));
        }
        covered = covered.max(bottom);
    }
    if height > covered {
        out.push((0, covered, width, height - covered));
    }
    out.retain(|rect| rect.2 != 0 && rect.3 != 0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hidden_area_is_exactly_what_the_visible_rectangles_leave_out() {
        let visible = [(2, 1, 3, 2), (7, 1, 3, 2), (0, 4, 10, 1), (4, 6, 20, 9)];
        let hidden = hidden((10, 8), &visible);
        let inside = |rects: &[Rect], x: u32, y: u32| {
            rects.iter().filter(|r| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3).count()
        };
        for y in 0..8 {
            for x in 0..10 {
                assert_eq!(inside(&hidden, x, y), usize::from(inside(&visible, x, y) == 0), "({x}, {y})");
            }
        }
        assert!(hidden.iter().all(|r| r.0 + r.2 <= 10 && r.1 + r.3 <= 8), "{hidden:?}");
    }
}
