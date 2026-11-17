//! The scene target that the presenters of one context with the same content rectangle share.
//!
//! A [`SceneGroup`] owns what one drawn scene needs besides the scene's own resources: the colour and depth target, the
//! constant buffers packed for that target's extent, and which frame the target holds. A [`crate::Presenter`] holds the
//! group of its content rectangle (`Groups::acquire` finds or makes it) and its own present pass samples the group's
//! colour target, so outputs that show the same frame draw it once ([`crate::GpuContext::draw_shared`]).

use std::sync::{Arc, Mutex, MutexGuard, Weak};

use crate::{RGBA_BYTES, RenderError, constants::UniformSlots};

/// A group, shared by the presenters whose content rectangle it fits.
pub(crate) type Group = Arc<Mutex<SceneGroup>>;

/// What a group's constants and target are made for: the extent of the scene target and the clip-x factor the scene is
/// projected with (see [`crate::scene_layout`]). Equal keys draw equal images for the same frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroupKey {
    pub(crate) width: u32,
    pub(crate) height: u32,
    x_scale: u32,
}

impl GroupKey {
    pub(crate) fn new(width: u32, height: u32, x_scale: f32) -> Self {
        Self { width, height, x_scale: x_scale.to_bits() }
    }
}

/// The frame a group's target holds: the primary scene's producer and revision, and the overlay's when there is one.
pub(crate) type FrameKey = ((u64, u64), Option<(u64, u64)>);

/// The scene target of a group, its constant buffers and the frame it holds.
pub(crate) struct SceneGroup {
    pub(crate) color: wgpu::Texture,
    pub(crate) color_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    pub(crate) depth_view: wgpu::TextureView,
    /// Constants for the primary resources, rebuilt when those are.
    pub(crate) uniforms: Option<UniformSlots>,
    pub(crate) overlay_uniforms: Option<UniformSlots>,
    /// Created by the first readback at this size; dropped with the group.
    pub(crate) readback: Option<wgpu::Buffer>,
    pub(crate) readback_size: u64,
    pub(crate) padded_bytes_per_row: u32,
    /// Scene passes run into the target so far. A presenter's frame is the target's content while its own count equals
    /// this one; another presenter's pass makes it stale.
    pub(crate) generation: u64,
    /// The frame the last pass drew, when it was drawn for sharing ([`crate::GpuContext::draw_shared`]); `None` after
    /// any other pass, which may have drawn a scene its revision does not describe.
    pub(crate) drawn: Option<FrameKey>,
}

impl SceneGroup {
    fn create(device: &wgpu::Device, depth_format: wgpu::TextureFormat, key: GroupKey) -> Result<Self, RenderError> {
        let GroupKey { width, height, .. } = key;
        let limits = device.limits();
        if width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d {
            return Err(RenderError(format!(
                "requested source extent {width}x{height} exceeds device texture limit {}",
                limits.max_texture_dimension_2d
            )));
        }
        let row_bytes = width
            .checked_mul(RGBA_BYTES as u32)
            .ok_or_else(|| RenderError("RGBA target row size overflows u32".into()))?;
        let padded_bytes_per_row = row_bytes
            .checked_add(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT - 1)
            .map(|value| value / wgpu::COPY_BYTES_PER_ROW_ALIGNMENT * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .ok_or_else(|| RenderError("padded RGBA target row size overflows u32".into()))?;
        let readback_size = u64::from(padded_bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or_else(|| RenderError("RGBA target readback size overflows".into()))?;
        if readback_size > limits.max_buffer_size {
            return Err(RenderError(format!(
                "readback buffer size {readback_size} exceeds device limit {}",
                limits.max_buffer_size
            )));
        }
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("owned source RGBA8 UNORM render target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shared at-least-24-bit source depth target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: depth_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            color,
            color_view,
            _depth: depth,
            depth_view,
            uniforms: None,
            overlay_uniforms: None,
            readback: None,
            readback_size,
            padded_bytes_per_row,
            generation: 0,
            drawn: None,
        })
    }
}

/// Locks `group`; a poisoned lock means a draw panicked while it held the group, so its target cannot be trusted.
pub(crate) fn lock(group: &Group) -> Result<MutexGuard<'_, SceneGroup>, RenderError> {
    group.lock().map_err(|_| RenderError("a scene target was left inconsistent by a failed draw".into()))
}

/// The live groups of one context, by key. A group lives as long as a presenter holds it: the registry only finds it.
#[derive(Clone, Default)]
pub(crate) struct Groups(Arc<Mutex<Vec<Registered>>>);

/// A group's key and a way to find it while some presenter holds it.
type Registered = (GroupKey, Weak<Mutex<SceneGroup>>);

impl Groups {
    /// The live group of `key`, or a new one.
    pub(crate) fn acquire(
        &self,
        device: &wgpu::Device,
        depth_format: wgpu::TextureFormat,
        key: GroupKey,
    ) -> Result<Group, RenderError> {
        let mut all = self.0.lock().map_err(|_| RenderError("the scene group registry lock is poisoned".into()))?;
        all.retain(|(_, group)| group.strong_count() > 0);
        if let Some(group) = all.iter().filter(|(known, _)| *known == key).find_map(|(_, group)| group.upgrade()) {
            return Ok(group);
        }
        let group = Arc::new(Mutex::new(SceneGroup::create(device, depth_format, key)?));
        all.push((key, Arc::downgrade(&group)));
        Ok(group)
    }
}
