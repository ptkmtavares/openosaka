//! The scene target that the presenters of one context with the same content rectangle share.
//!
//! A [`SceneGroup`] owns what one drawn scene needs besides the scene's own resources: the colour and depth target, the
//! constant buffers packed for that target's extent, and which frame the target holds. A [`crate::Presenter`] holds the
//! group of its content rectangle (`Groups::acquire` finds or makes it) and its own present pass samples the group's
//! colour target, so outputs that show the same frame draw it once ([`crate::GpuContext::draw_shared`]).
//!
//! `RenderOptions::share_scene` also lets outputs with matching projection and shape join a compatible larger group
//! up to twice their extent, then average it down for their own surfaces (a supersampling output joins only a group of
//! its own extent). A group's target holds only the latest draw; readback cannot retrieve a frame overwritten by
//! another member.

use std::sync::{
    Arc, Mutex, MutexGuard, Weak,
    atomic::{AtomicU64, Ordering},
};

use crate::{RGBA_BYTES, RenderError, constants::UniformSlots};

/// The step, in pixels, an exclusive group's textures are rounded up to on each axis: a window being resized stays on
/// one target until a size passes the next multiple. A step of 128 px keeps a drag across the screen to a handful of
/// targets while a small window's target stays within 2x of the picture (see `SceneGroup::holds`).
const CAPACITY_STEP: u32 = 128;

/// A group, shared by the presenters whose content rectangle it fits.
pub(crate) type Group = Arc<Mutex<SceneGroup>>;

/// A non-owning reference to a shared scene group.
type WeakGroup = Weak<Mutex<SceneGroup>>;

/// What a group's constants and target are made for: the extent of the scene target, its clip-space scale
/// (see [`crate::scene_layout`]) and whether the 2D interface is left out of it. Equal keys draw equal
/// images for the same frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroupKey {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Clip-scale bits, stored exactly so group keys can be compared for equality.
    clip_scale: [u32; 2],
    /// The target holds the 3D view only: each presenter draws the 2D interface after resampling, anti-aliasing,
    /// sharpening or grading it.
    pub(crate) world_only: bool,
}

impl GroupKey {
    pub(crate) fn new(width: u32, height: u32, clip_scale: [f32; 2], world_only: bool) -> Self {
        Self { width, height, clip_scale: clip_scale.map(f32::to_bits), world_only }
    }

    /// Whether a group made for `self` can show what a presenter that wants `want` would draw: the same projection and
    /// the same picture, at the same size or a larger one (the presenter's present pass stretches it, so a scene is
    /// never enlarged beyond what was drawn), up to twice the size, which the present pass's area filter averages down
    /// without skipping texels. The two extents have the same shape up to the rounding of a pixel in each direction.
    pub(crate) fn serves(self, want: Self) -> bool {
        let (width, height) = (u64::from(self.width), u64::from(self.height));
        let (want_width, want_height) = (u64::from(want.width), u64::from(want.height));
        let shape_gap = (width * want_height).abs_diff(want_width * height);
        self.clip_scale == want.clip_scale
            && self.world_only == want.world_only
            && width >= want_width
            && height >= want_height
            && width <= 2 * want_width
            && height <= 2 * want_height
            && shape_gap <= width + height
    }
}

/// The frame a group's target holds: the primary scene's producer and revision, and the overlay's when there is one.
pub(crate) type FrameKey = ((u64, u64), Option<(u64, u64)>);

/// The scene target of a group, its constant buffers and the frame it holds. With more than one sample per pixel the
/// scene pass draws into `multisampled_color_view` and `depth_view` (both multisampled) and resolves into `color`,
/// which everything after the scene pass reads. The textures are `capacity` large: the key's extent, or more for a group
/// that is exclusive to one presenter ([`SceneGroup::holds`]), which draws into the corner of them with a viewport.
pub(crate) struct SceneGroup {
    pub(crate) color: wgpu::Texture,
    pub(crate) color_view: wgpu::TextureView,
    /// The multisampled colour target the scene pass draws into; `None` with one sample per pixel.
    pub(crate) multisampled_color_view: Option<wgpu::TextureView>,
    _multisampled_color: Option<wgpu::Texture>,
    _depth: wgpu::Texture,
    pub(crate) depth_view: wgpu::TextureView,
    /// Size of the textures, at least the extent the group was last made or refitted for.
    pub(crate) capacity: (u32, u32),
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
    /// The copy of the room picture a screen effect reads, made by the first frame that runs one.
    pub(crate) picture: Option<Picture>,
    /// The frame the last pass drew, when it was drawn for sharing ([`crate::GpuContext::draw_shared`]); `None` after
    /// any other pass, which may have drawn a scene its revision does not describe.
    pub(crate) drawn: Option<FrameKey>,
}

impl SceneGroup {
    fn create(
        device: &wgpu::Device,
        depth_format: wgpu::TextureFormat,
        samples: u32,
        key: GroupKey,
        capacity: (u32, u32),
    ) -> Result<Self, RenderError> {
        let GroupKey { width: view_width, height: view_height, .. } = key;
        let (width, height) = capacity;
        let limits = device.limits();
        if width > limits.max_texture_dimension_2d || height > limits.max_texture_dimension_2d {
            return Err(RenderError(format!(
                "requested source extent {width}x{height} exceeds device texture limit {}",
                limits.max_texture_dimension_2d
            )));
        }
        let (padded_bytes_per_row, readback_size) = readback_layout(&limits, view_width, view_height)?;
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
        let multisampled_color = (samples > 1).then(|| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("multisampled source RGBA8 UNORM render target"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        });
        let multisampled_color_view =
            multisampled_color.as_ref().map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()));
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shared at-least-24-bit source depth target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: depth_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            color,
            color_view,
            multisampled_color_view,
            _multisampled_color: multisampled_color,
            capacity,
            _depth: depth,
            depth_view,
            uniforms: None,
            overlay_uniforms: None,
            readback: None,
            readback_size,
            padded_bytes_per_row,
            generation: 0,
            picture: None,
            drawn: None,
        })
    }

    /// Whether the textures can be drawn into at the extent of `key` without being made again: they are at least that
    /// large, and no more than twice what a target made for it would be (a window that shrank far below its target gets
    /// a smaller one).
    pub(crate) fn holds(&self, key: GroupKey) -> bool {
        let ((capacity_width, capacity_height), (width, height)) = (self.capacity, (key.width, key.height));
        width <= capacity_width
            && height <= capacity_height
            && capacity_width / 2 <= width.next_multiple_of(CAPACITY_STEP)
            && capacity_height / 2 <= height.next_multiple_of(CAPACITY_STEP)
    }

    /// Moves the group to the extent of `key`, which [`holds`](Self::holds) accepts: the readback layout follows the
    /// extent, and the frame the group held is not the picture of the new one. The constants repack themselves, their
    /// revision names the extent.
    pub(crate) fn refit(&mut self, limits: &wgpu::Limits, key: GroupKey) -> Result<(), RenderError> {
        (self.padded_bytes_per_row, self.readback_size) = readback_layout(limits, key.width, key.height)?;
        self.readback = None;
        self.drawn = None;
        Ok(())
    }
}

/// The room picture as a screen effect reads it: the scene's colour before the effect, at the extent.
pub(crate) struct Picture {
    pub(crate) size: (u32, u32),
    pub(crate) texture: wgpu::Texture,
    /// The picture and its sampler, group 0 of the screen effects.
    pub(crate) bindings: wgpu::BindGroup,
}

impl Picture {
    /// The picture in `slot` of `size`, made again when the slot holds another size or none.
    pub(crate) fn at<'a>(
        slot: &'a mut Option<Self>,
        device: &wgpu::Device,
        size: (u32, u32),
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> &'a Self {
        if slot.as_ref().is_some_and(|picture| picture.size != size) {
            *slot = None;
        }
        slot.get_or_insert_with(|| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("room picture of a screen effect"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("room picture of a screen effect"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            });
            Self { size, texture, bindings }
        })
    }
}

/// The bytes per row of a readback of a `width` by `height` RGBA8 target (rows padded to the copy alignment) and the size
/// of the buffer that holds it.
pub(crate) fn readback_layout(limits: &wgpu::Limits, width: u32, height: u32) -> Result<(u32, u64), RenderError> {
    let row_bytes =
        width.checked_mul(RGBA_BYTES as u32).ok_or_else(|| RenderError("RGBA target row size overflows u32".into()))?;
    let padded_bytes_per_row = row_bytes
        .checked_next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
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
    Ok((padded_bytes_per_row, readback_size))
}

/// Whether a scene target of `width` by `height` fits the device's limits: its texture dimensions and the buffer its
/// readback needs. A group of such an extent can be made.
pub(crate) fn target_fits(limits: &wgpu::Limits, (width, height): (u32, u32)) -> bool {
    width <= limits.max_texture_dimension_2d
        && height <= limits.max_texture_dimension_2d
        && readback_layout(limits, width, height).is_ok()
}

/// Locks `group`; a poisoned lock means a draw panicked while it held the group, so its target cannot be trusted.
pub(crate) fn lock(group: &Group) -> Result<MutexGuard<'_, SceneGroup>, RenderError> {
    group.lock().map_err(|_| RenderError("a scene target was left inconsistent by a failed draw".into()))
}

/// The live groups of one context, by key. A group lives as long as a presenter holds it: the registry only finds it.
#[derive(Clone)]
pub(crate) struct Groups(Arc<Registry>);

struct Registry {
    /// The samples per pixel of every group's scene target.
    samples: u32,
    live: Mutex<Vec<Registered>>,
    /// Groups made so far. A presenter that shares scenes looks for a larger group when this has moved since it looked.
    made: AtomicU64,
}

/// A group's key and a way to find it while some presenter holds it.
type Registered = (GroupKey, WeakGroup);

impl Groups {
    /// The registry of a context whose scene targets have `samples` samples per pixel.
    pub(crate) fn new(samples: u32) -> Self {
        Self(Arc::new(Registry { samples, live: Mutex::default(), made: AtomicU64::new(0) }))
    }

    /// The group a presenter that wants `want` holds, with the key it was made for: the live group of exactly `want`, or, with
    /// `share`, the largest live group that serves it ([`GroupKey::serves`]); else a new group of `want`.
    pub(crate) fn acquire(
        &self,
        device: &wgpu::Device,
        depth_format: wgpu::TextureFormat,
        want: GroupKey,
        share: bool,
    ) -> Result<(Group, GroupKey), RenderError> {
        let mut all =
            self.0.live.lock().map_err(|_| RenderError("the scene group registry lock is poisoned".into()))?;
        all.retain(|(_, group)| group.strong_count() > 0);
        let found = all
            .iter()
            .filter(|(known, _)| if share { known.serves(want) } else { *known == want })
            .filter_map(|(known, group)| group.upgrade().map(|group| (*known, group)))
            .max_by_key(|(known, _)| known.width);
        if let Some((known, group)) = found {
            return Ok((group, known));
        }
        let group = Arc::new(Mutex::new(SceneGroup::create(
            device,
            depth_format,
            self.0.samples,
            want,
            (want.width, want.height),
        )?));
        all.push((want, Arc::downgrade(&group)));
        self.0.made.fetch_add(1, Ordering::Relaxed);
        Ok((group, want))
    }

    /// A group for `want` that no other presenter will find: its textures are made a step larger than the extent
    /// ([`CAPACITY_STEP`]), so that the sizes of a window being resized fit them. It is not registered.
    pub(crate) fn create_exclusive(
        &self,
        device: &wgpu::Device,
        depth_format: wgpu::TextureFormat,
        want: GroupKey,
    ) -> Result<Group, RenderError> {
        let limit = device.limits().max_texture_dimension_2d;
        let capacity = (
            want.width.next_multiple_of(CAPACITY_STEP).min(limit),
            want.height.next_multiple_of(CAPACITY_STEP).min(limit),
        );
        Ok(Arc::new(Mutex::new(SceneGroup::create(device, depth_format, self.0.samples, want, capacity)?)))
    }

    /// How many groups were made so far: moves when a larger group may have appeared.
    pub(crate) fn made(&self) -> u64 {
        self.0.made.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::GroupKey;

    fn key(width: u32, height: u32) -> GroupKey {
        GroupKey::new(width, height, [0.703_125, 1.0], false)
    }

    #[test]
    fn a_group_serves_the_same_size_and_smaller_outputs_of_the_same_shape() {
        assert!(key(1920, 1080).serves(key(1920, 1080)));
        assert!(key(2560, 1440).serves(key(1920, 1080)), "a larger scene is shown smaller");
        assert!(key(1920, 1080).serves(key(1280, 720)));
        assert!(key(1920, 1080).serves(key(960, 540)), "up to twice the size");
        assert!(!key(1920, 1080).serves(key(959, 539)), "the area filter averages down to a halving, no further");
        assert!(!key(1920, 1080).serves(key(2560, 1440)), "a smaller scene is never stretched");
    }

    #[test]
    fn a_group_serves_only_the_shape_and_the_projection_it_was_drawn_for() {
        assert!(!key(1920, 1080).serves(key(1921, 1080)), "a larger want is never served");
        assert!(key(1921, 1081).serves(key(1920, 1080)), "a pixel of rounding is the same shape");
        assert!(!key(1920, 1080).serves(key(1600, 1200)), "16:9 is not 4:3");
        assert!(!key(1920, 1200).serves(key(1920, 1080)), "16:10 is not 16:9");
        assert!(!key(1920, 1080).serves(GroupKey::new(1920, 1080, [0.75, 1.0], false)), "another clip-x factor");
        assert!(!key(1920, 1080).serves(GroupKey::new(1920, 1080, [0.703_125, 0.99], false)), "another clip-y factor");
        assert!(
            !key(1920, 1080).serves(GroupKey::new(1920, 1080, [0.703_125, 1.0], true)),
            "view only is another picture"
        );
    }
}
