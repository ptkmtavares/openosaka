//! What the debug tools can see of the room shadows: their sizes, the views of each atlas and how many texels each spends
//! on the room, and the maps themselves as grey images.
//!
//! The statistics are computed from the pass's own state. The maps are read back from textures that carry `COPY_SRC`
//! only when the scene was built with `SceneQuality::inspect_shadows`, so a window never pays for it.
use std::sync::mpsc;

use super::{
    ShadowPass,
    ambient::{VOLUME, volume_bytes},
    maps::DEPTH_BYTES,
    shell::RIGID_ATLAS,
    views::{CasterViews, MOVING_ATLAS},
};
use crate::{RenderError, context::GpuContext};

/// One view of the light in an atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewStats {
    /// The view's tile in the atlas: left, top, width and height in texels.
    pub tile: [u32; 4],
    /// Texels across one unit of `x / depth` and of `y / depth` in the view: how finely it samples the room.
    pub texels_per_tangent: [f32; 2],
}

/// One atlas of the room shadows.
#[derive(Debug, Clone, PartialEq)]
pub struct AtlasStats {
    /// Vertices of the casters it holds.
    pub vertices: usize,
    /// Its width and height in texels.
    pub size: [u32; 2],
    /// Its bytes on the GPU.
    pub bytes: u64,
    /// The views in use.
    pub views: Vec<ViewStats>,
}

impl AtlasStats {
    fn new(vertices: usize, size: [u32; 2], views: &CasterViews) -> Self {
        let views = views.views().iter();
        Self {
            vertices,
            size,
            bytes: u64::from(size[0]) * u64::from(size[1]) * DEPTH_BYTES,
            views: views
                .map(|view| ViewStats { tile: view.tile, texels_per_tangent: view.texels_per_tangent() })
                .collect(),
        }
    }
}

/// The room shadows' sizes and layout, as the last frame left them.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowStats {
    /// The light the maps were drawn for; `None` before a frame with a light.
    pub light: Option<[f32; 3]>,
    /// The atlas of the casters that stand still: the views of the furniture, then the cube faces for
    /// the rest of the room.
    pub rigid: AtlasStats,
    /// How many times the rigid atlas was drawn: it is drawn again only when the rigid set or the light changes.
    pub rigid_draws: u64,
    /// The atlas of the moving casters, drawn every frame.
    pub moving: AtlasStats,
    /// The occlusion volume's width, height and depth in voxels.
    pub volume: [u32; 3],
    /// Bytes on the GPU of the occlusion volume.
    pub volume_bytes: u64,
}

/// A map of the room shadows that [`GpuContext::read_shadow_map`] can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadowMap {
    /// The atlas of the views of the casters that stand still.
    Rigid,
    /// The atlas of the moving casters' views.
    Moving,
    /// The occlusion volume seen from above: the largest occlusion along each column.
    Occlusion,
}

/// A map as 8-bit grey, row by row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapImage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height` grey values. Each view of a depth map goes from white at the near side of its
    /// casters to black at the far side, which is also what nothing drew. The occlusion map: white is fully occluded.
    pub grey: Vec<u8>,
}

impl ShadowPass {
    /// The layout and sizes of the maps.
    pub(crate) fn stats(&self) -> ShadowStats {
        let triangles = &self.triangles.triangles;
        let moving = triangles.moving.len() + triangles.moved.len();
        ShadowStats {
            light: self.light,
            rigid: AtlasStats::new(triangles.rigid.len(), RIGID_ATLAS, &self.rigid_views),
            rigid_draws: self.maps.rigid_draws(),
            moving: AtlasStats::new(moving, [MOVING_ATLAS; 2], &self.moving_views),
            volume: VOLUME.map(|side| side as u32),
            volume_bytes: volume_bytes(),
        }
    }

    /// The texture of `map`, which exists only when the scene was built to be inspected.
    fn texture(&self, map: ShadowMap) -> &wgpu::Texture {
        match map {
            ShadowMap::Rigid => self.maps.rigid_atlas().texture(),
            ShadowMap::Moving => self.maps.moving_atlas().texture(),
            ShadowMap::Occlusion => self.ambient.texture(),
        }
    }
}

impl GpuContext {
    /// The layout and sizes of the room shadows of the primary scene; `None` before a frame built them or without room
    /// shadows.
    pub fn shadow_stats(&self) -> Option<ShadowStats> {
        self.primary.as_ref().and_then(|(_, resources)| resources.shadow.as_ref()).map(ShadowPass::stats)
    }

    /// Reads one of the room shadow maps back as a grey image, after the frame that drew it.
    ///
    /// # Errors
    ///
    /// The scene has no room shadows, was not built with `SceneQuality::inspect_shadows`, or the readback failed.
    pub fn read_shadow_map(&self, map: ShadowMap) -> Result<MapImage, RenderError> {
        let pass =
            self.primary.as_ref().and_then(|(_, resources)| resources.shadow.as_ref()).ok_or_else(|| {
                RenderError("the scene has no room shadows: draw a frame with room_shadows on".into())
            })?;
        if !pass.inspectable {
            return Err(RenderError("the room shadow maps were not built to be read back".into()));
        }
        let texture = pass.texture(map);
        let size = texture.size();
        // A depth map is `size.width` by `size.height` texels of two bytes. The volume is `size.depth_or_array_layers`
        // slices of `size.height` rows of `size.width` one-byte texels, copied one slice after the other.
        let texel_bytes = match map {
            ShadowMap::Occlusion => 1,
            ShadowMap::Rigid | ShadowMap::Moving => DEPTH_BYTES as u32,
        };
        let rows = size.height * size.depth_or_array_layers;
        let padded = (size.width * texel_bytes).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("room shadow map readback"),
            size: u64::from(padded) * u64::from(rows),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("room shadow map readback") });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: match map {
                    ShadowMap::Occlusion => wgpu::TextureAspect::All,
                    _ => wgpu::TextureAspect::DepthOnly,
                },
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map_err(|error| RenderError::context("waiting for the shadow map readback", error))?;
        receiver
            .recv()
            .map_err(|error| RenderError::context("waiting for the shadow map callback", error))?
            .map_err(|error| RenderError::context("mapping the shadow map readback", error))?;
        let mapped =
            slice.get_mapped_range().map_err(|error| RenderError::context("reading the mapped shadow map", error))?;
        let padded = padded as usize;
        let (columns, height, levels) =
            (size.width as usize, size.height as usize, size.depth_or_array_layers as usize);
        let (image_height, grey) = match map {
            ShadowMap::Rigid | ShadowMap::Moving => {
                let grey = (0..height)
                    .flat_map(|row| {
                        let texels = mapped[row * padded..row * padded + columns * 2].as_chunks::<2>().0;
                        texels.iter().map(|texel| (u16::from_le_bytes(*texel) >> 8) as u8)
                    })
                    .collect();
                (height, grey)
            }
            ShadowMap::Occlusion => {
                // Seen from above: one pixel per column of the volume, the largest occlusion along y.
                let mut top = vec![0u8; columns * levels];
                for level in 0..levels {
                    for y in 0..height {
                        let row = level * height + y;
                        for (x, texel) in mapped[row * padded..row * padded + columns].iter().enumerate() {
                            let at = &mut top[level * columns + x];
                            *at = (*at).max(*texel);
                        }
                    }
                }
                (levels, top)
            }
        };
        drop(mapped);
        buffer.unmap();
        Ok(MapImage { width: size.width, height: image_height as u32, grey })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT) and a Vulkan adapter"]
    fn the_room_shadow_maps_are_read_back_and_account_for_their_layout() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            let headless = |inspect_shadows| {
                crate::GpuContext::headless(
                    (320, 240),
                    openosaka_config::Backend::Vulkan,
                    crate::GpuProfile::Interactive,
                    &openosaka_config::Gpu::Auto,
                    crate::SceneQuality { room_shadows: true, inspect_shadows, ..crate::SceneQuality::LEVEL_ZERO },
                )
                .unwrap()
            };
            let (mut context, mut presenter) = headless(true);
            assert_eq!(context.shadow_stats(), None, "nothing is built before the first frame");
            context.draw(&mut presenter, assets, scene, None).unwrap();
            let stats = context.shadow_stats().expect("the frame built the room shadows");
            assert_eq!(stats.rigid_draws, 1);
            assert!(stats.rigid.vertices > 0 && stats.light.is_some());
            let size = stats.rigid.size.map(u64::from);
            assert_eq!(stats.rigid.bytes, size[0] * size[1] * 2, "a 16-bit texel is two bytes");
            let rigid = context.read_shadow_map(ShadowMap::Rigid).unwrap();
            assert_eq!([rigid.width, rigid.height], stats.rigid.size);
            assert!(!stats.rigid.views.is_empty(), "the room has casters");
            for view in &stats.rigid.views {
                assert!(view.texels_per_tangent.iter().all(|texels| *texels > 0.0), "{view:?}");
                let [x, y, width, height] = view.tile;
                let drawn = (y..y + height).any(|row| {
                    let start = (row * rigid.width + x) as usize;
                    rigid.grey[start..start + width as usize].iter().any(|depth| *depth > 0)
                });
                assert!(drawn, "the casters wrote depth into {view:?}");
            }
            let occlusion = context.read_shadow_map(ShadowMap::Occlusion).unwrap();
            assert_eq!(occlusion.grey.len(), (occlusion.width * occlusion.height) as usize);
            assert!(occlusion.grey.iter().any(|voxel| *voxel > 0), "the room occludes something");

            let (mut plain, mut plain_presenter) = headless(false);
            plain.draw(&mut plain_presenter, assets, scene, None).unwrap();
            let error = plain.read_shadow_map(ShadowMap::Rigid).unwrap_err();
            assert!(error.to_string().contains("not built to be read back"), "{error}");
        });
    }
}
