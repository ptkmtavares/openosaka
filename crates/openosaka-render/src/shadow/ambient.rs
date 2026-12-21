//! Ambient occlusion of the fixed room, baked into a volume when the fixed geometry changes.
//!
//! The room's surfaces are marked into a grid of voxels, and each voxel near a surface looks along fourteen
//! directions for another surface within a few voxels. Rays that hit more than the floor under a flat surface would
//! hit darken the ambient light there. The scene shader reads the volume with one filtered lookup, so a frame costs
//! nothing the lookup does not, and the volume is made again only when a fixed piece is added, moved or removed.

use std::{
    sync::mpsc::{Receiver, SendError, SyncSender, TryRecvError, sync_channel},
    thread::JoinHandle,
    time::Instant,
};

/// Voxels along each axis of the volume's texture: a room of up to a thousand units and a few hundred high at the
/// smallest voxel edge. Source: after the margin of [`MARGIN`] voxels on each side, 128 by 48 by 128 voxels of 8 units
/// leave 928 by 288 by 928 units for the room; the texture is 0.75 MiB.
pub(crate) const VOLUME: [usize; 3] = [128, 48, 128];

/// Bytes the occlusion volume takes: one byte a voxel ([`super::OCCLUSION_FORMAT`]).
pub(crate) fn volume_bytes() -> u64 {
    VOLUME.iter().map(|side| *side as u64).product()
}
/// The smallest voxel edge, in room units. Larger rooms get larger voxels so they still fit the volume. Source: tuned
/// on the built-in room: at 8 units a chair's leg, about as thick as a voxel, still marks the voxels it stands in.
const VOXEL: f32 = 8.0;
/// Voxels a ray reaches: the distance within which another surface darkens the ambient light. Source: tuned on the
/// built-in room; three voxels, 24 units, darken the floor at a piece's foot and not a body's width from it
/// (`a_box_darkens_the_floor_at_its_foot_and_not_far_from_it`).
const RADIUS: usize = 3;
/// Voxels of empty margin around the room, so the rays of a voxel near a surface stay inside the grid.
const MARGIN: usize = 2 * RADIUS;
/// How far a moved piece may be from where it rests and still have its occlusion on the right place: the distance a ray
/// reaches. Source: [`RADIUS`] voxels of [`VOXEL`] units, the distance within which a surface darkens the ambient
/// light, so a piece farther than this from its rest darkens nothing near where it is.
pub(crate) const REACH: f32 = RADIUS as f32 * VOXEL;
/// Samples per voxel edge along a triangle, so no voxel it crosses is missed. Source: tuned; the bake tests mark a floor
/// and a box with it and find no gap in either.
const SAMPLES_PER_VOXEL: f32 = 2.0;
/// The most samples along a triangle's longest edge, which bounds the work a single huge triangle takes. Source: a
/// triangle as long as the volume (1024 units at the smallest voxel edge) needs 256 at [`SAMPLES_PER_VOXEL`].
const MAX_SAMPLES: usize = 1024;
/// The rays of a voxel: the six along the axes and the eight along the diagonals.
const DIRECTIONS: [[i32; 3]; 14] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
    [1, 1, 1],
    [1, 1, -1],
    [1, -1, 1],
    [1, -1, -1],
    [-1, 1, 1],
    [-1, 1, -1],
    [-1, -1, 1],
    [-1, -1, -1],
];
/// The rays that hit the floor from a voxel just above a flat surface: the one straight down and the four slanting
/// down. Only rays beyond these darken a voxel.
const FLAT_HITS: usize = 5;
/// The occlusion of a voxel whose rays all hit, which is more than a room's corner has. A corner, where two walls meet
/// the floor, hits ten of the fourteen and gets about half of it.
///
/// Source: chosen by eye on the built-in room, where a corner should darken a surface by about a fifth, since the
/// ambient light is under half of its lit colour.
const MAX_OCCLUSION: f32 = 0.85;

/// Where the volume sits in the room: the scene shader maps a world position to the texture coordinate
/// `(position - origin) * scale`, which spans the whole texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub(crate) origin: [f32; 3],
    pub(crate) scale: [f32; 3],
}

/// The grid's scratch, kept between bakes so a bake allocates nothing: a byte per voxel for each of the grids.
pub(crate) struct Baker {
    surface: Vec<u8>,
    near: Vec<u8>,
    scratch: Vec<u8>,
    pub(crate) occlusion: Vec<u8>,
}

impl Baker {
    pub(crate) fn new() -> Self {
        let voxels = VOLUME.iter().product();
        Self { surface: vec![0; voxels], near: vec![0; voxels], scratch: vec![0; voxels], occlusion: vec![0; voxels] }
    }

    /// Bakes the occlusion of `triangles`, unindexed triangle lists that make one room, into [`Self::occlusion`], all
    /// of the volume, with the volume's width and height as its strides. Returns the voxels along each axis that hold
    /// the room, and where the volume sits. No triangles bake a volume that occludes nothing.
    pub(crate) fn bake(&mut self, triangles: &[&[[f32; 4]]]) -> ([usize; 3], Placement) {
        self.occlusion.fill(0);
        let Some((low, high)) = bounds(triangles) else {
            return ([1; 3], Placement { origin: [0.0; 3], scale: [0.0; 3] });
        };
        let room = std::array::from_fn::<f32, 3, _>(|axis| high[axis] - low[axis]);
        let voxel = (0..3).map(|axis| room[axis] / (VOLUME[axis] - 2 * MARGIN) as f32).fold(VOXEL, f32::max);
        let dims: [usize; 3] =
            std::array::from_fn(|axis| ((room[axis] / voxel).ceil() as usize + 2 * MARGIN).clamp(1, VOLUME[axis]));
        let origin = std::array::from_fn::<f32, 3, _>(|axis| low[axis] - MARGIN as f32 * voxel);

        let voxels = dims.iter().product::<usize>();
        self.surface[..voxels].fill(0);
        for triangle in triangles.iter().flat_map(|list| list.as_chunks::<3>().0) {
            mark(&mut self.surface, dims, origin, voxel, [triangle[0], triangle[1], triangle[2]]);
        }
        // Three passes of a box dilation mark the voxels with a surface voxel within the rays' reach. A voxel with
        // none has nothing to hit, so its rays are not cast.
        dilate(&self.surface[..voxels], &mut self.near[..voxels], dims, 0);
        dilate(&self.near[..voxels], &mut self.scratch[..voxels], dims, 1);
        dilate(&self.scratch[..voxels], &mut self.near[..voxels], dims, 2);
        // A voxel with a surface within the rays' reach is at least `RADIUS` voxels from the grid's edge, so its rays
        // stay inside the grid and step by a fixed offset in the voxels' order.
        let strides = [1, dims[0], dims[0] * dims[1]].map(|stride| stride as isize);
        let steps = DIRECTIONS.map(|ray| (0..3).map(|axis| ray[axis] as isize * strides[axis]).sum::<isize>());
        let surface = &self.surface;
        for z in 0..dims[2] {
            for y in 0..dims[1] {
                let from = dims[0] * (y + dims[1] * z);
                let to = VOLUME[0] * (y + VOLUME[1] * z);
                for x in 0..dims[0] {
                    if self.near[from + x] == 0 {
                        continue;
                    }
                    let hits = steps
                        .iter()
                        .filter(|&&step| {
                            (1..=RADIUS as isize).any(|reach| {
                                (from + x).checked_add_signed(reach * step).and_then(|at| surface.get(at)) == Some(&1)
                            })
                        })
                        .count();
                    let beyond = hits.saturating_sub(FLAT_HITS) as f32 / (DIRECTIONS.len() - FLAT_HITS) as f32;
                    self.occlusion[to + x] = (beyond * MAX_OCCLUSION * 255.0 + 0.5) as u8;
                }
            }
        }
        let scale = std::array::from_fn(|axis| 1.0 / (VOLUME[axis] as f32 * voxel));
        (dims, Placement { origin, scale })
    }
}

/// The corners of the box around `triangles`, if there are any.
fn bounds(triangles: &[&[[f32; 4]]]) -> Option<([f32; 3], [f32; 3])> {
    let first = triangles.iter().find_map(|list| list.first())?;
    let mut low = [first[0], first[1], first[2]];
    let mut high = low;
    for vertex in triangles.iter().copied().flatten() {
        for axis in 0..3 {
            low[axis] = low[axis].min(vertex[axis]);
            high[axis] = high[axis].max(vertex[axis]);
        }
    }
    Some((low, high))
}

/// Marks the voxels `triangle` passes through.
fn mark(surface: &mut [u8], dims: [usize; 3], origin: [f32; 3], voxel: f32, triangle: [[f32; 4]; 3]) {
    let [a, b, c] = triangle;
    let edge = |from: [f32; 4], to: [f32; 4]| (0..3).map(|axis| (to[axis] - from[axis]).powi(2)).sum::<f32>().sqrt();
    let longest = edge(a, b).max(edge(b, c)).max(edge(c, a));
    let steps = ((longest / voxel * SAMPLES_PER_VOXEL).ceil() as usize).clamp(1, MAX_SAMPLES);
    for i in 0..=steps {
        for j in 0..=steps - i {
            let (u, v) = (i as f32 / steps as f32, j as f32 / steps as f32);
            let cell: [Option<usize>; 3] = std::array::from_fn(|axis| {
                let at = a[axis] + u * (b[axis] - a[axis]) + v * (c[axis] - a[axis]);
                let cell = ((at - origin[axis]) / voxel).floor();
                (cell >= 0.0 && cell < dims[axis] as f32).then_some(cell as usize)
            });
            if let [Some(x), Some(y), Some(z)] = cell {
                surface[x + dims[0] * (y + dims[1] * z)] = 1;
            }
        }
    }
}

/// Marks each voxel that has a marked voxel within `RADIUS` of it along `axis`; voxels outside the grid are unmarked.
fn dilate(from: &[u8], to: &mut [u8], dims: [usize; 3], axis: usize) {
    let stride = [1, dims[0], dims[0] * dims[1]];
    let (other_a, other_b) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let length = dims[axis];
    for b in 0..dims[other_b] {
        for a in 0..dims[other_a] {
            let line = a * stride[other_a] + b * stride[other_b];
            let at = |i: usize| line + i * stride[axis];
            // The marked voxels in the window: at most `2 * RADIUS + 1`, which a byte holds.
            let mut sum: u8 = (0..=RADIUS.min(length - 1)).map(|i| from[at(i)]).sum();
            for i in 0..length {
                to[at(i)] = u8::from(sum > 0);
                if i + RADIUS + 1 < length {
                    sum += from[at(i + RADIUS + 1)];
                }
                if i >= RADIUS {
                    sum -= from[at(i - RADIUS)];
                }
            }
        }
    }
}

/// A room to bake, with the scratch to bake it in.
struct Job {
    baker: Baker,
    triangles: Vec<[f32; 4]>,
    key: u64,
}

/// A finished bake, with the scratch it used.
struct Baked {
    baker: Baker,
    triangles: Vec<[f32; 4]>,
    key: u64,
    dims: [usize; 3],
    placement: Placement,
    milliseconds: f64,
}

/// The thread that bakes the rooms that change after the first. It lives as long as the volume: dropping the worker
/// closes its queue, which ends the thread, and waits for it.
struct Worker {
    jobs: Option<SyncSender<Box<Job>>>,
    results: Receiver<Baked>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    fn start() -> std::io::Result<Self> {
        let (jobs, queue) = sync_channel::<Box<Job>>(1);
        let (sender, results) = sync_channel::<Baked>(1);
        let thread = std::thread::Builder::new().name("room-ambient-occlusion".into()).spawn(move || {
            for job in queue {
                let Job { mut baker, triangles, key } = *job;
                let start = Instant::now();
                let (dims, placement) = baker.bake(&[&triangles]);
                let milliseconds = start.elapsed().as_secs_f64() * 1000.0;
                if sender.send(Baked { baker, triangles, key, dims, placement, milliseconds }).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self { jobs: Some(jobs), results, thread: Some(thread) })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            // A panic in the bake has nothing to report to: the volume is being dropped.
            let _ = thread.join();
        }
    }
}

/// The occlusion volume on the GPU, with the geometry it was baked from. The first bake runs where it is asked for, so
/// the first frame has its occlusion; later ones run on a worker thread, so a piece of furniture that moves does not
/// hold up a frame, and the old volume serves until the new one is ready.
pub(crate) struct AmbientVolume {
    baker: Option<Baker>,
    /// The triangles of the last job, whose buffer the next one reuses.
    spare: Vec<[f32; 4]>,
    worker: Option<Worker>,
    in_flight: bool,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    key: Option<u64>,
    placement: Placement,
}

impl AmbientVolume {
    /// With `inspectable` the volume can be copied out (`COPY_SRC`), which the debug tools read it with.
    pub(crate) fn new(device: &wgpu::Device, inspectable: bool) -> Self {
        let usage = wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | if inspectable { wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::empty() };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("room ambient occlusion"),
            size: wgpu::Extent3d {
                width: VOLUME[0] as u32,
                height: VOLUME[1] as u32,
                depth_or_array_layers: VOLUME[2] as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: super::OCCLUSION_FORMAT,
            usage,
            view_formats: &[],
        });
        Self {
            baker: Some(Baker::new()),
            spare: Vec::new(),
            worker: None,
            in_flight: false,
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("room ambient occlusion"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            key: None,
            placement: Placement { origin: [0.0; 3], scale: [0.0; 3] },
        }
    }

    /// The volume's texture.
    pub(crate) fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }

    /// Uploads a bake the worker finished. Tells whether the volume changed, which changes where it sits.
    pub(crate) fn poll(&mut self, queue: &wgpu::Queue) -> bool {
        if !self.in_flight {
            return false;
        }
        let Some(worker) = &self.worker else { return false };
        match worker.results.try_recv() {
            Ok(done) => {
                self.in_flight = false;
                self.upload(queue, done);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.in_flight = false;
                false
            }
        }
    }

    /// Bakes and uploads the occlusion of the fixed `triangles` when `key`, which identifies them, is not the key the
    /// volume was baked for, and uploads a bake that finished since the last call. With `synchronous` every bake runs
    /// here, as the first does, so the volume is the one of `key` when the call returns.
    pub(crate) fn update(&mut self, queue: &wgpu::Queue, triangles: &[&[[f32; 4]]], key: u64, synchronous: bool) {
        self.poll(queue);
        if self.in_flight || self.key == Some(key) {
            return;
        }
        let mut baker = self.baker.take().unwrap_or_else(Baker::new);
        if self.key.is_none() || synchronous {
            let start = Instant::now();
            let (dims, placement) = baker.bake(triangles);
            let milliseconds = start.elapsed().as_secs_f64() * 1000.0;
            let spare = std::mem::take(&mut self.spare);
            self.upload(queue, Baked { baker, triangles: spare, key, dims, placement, milliseconds });
            return;
        }
        let mut owned = std::mem::take(&mut self.spare);
        owned.clear();
        for list in triangles {
            owned.extend_from_slice(list);
        }
        if self.worker.is_none() {
            match Worker::start() {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => {
                    tracing::warn!(target: "openosaka::graphics", event = "graphics.room_ambient_occlusion",
                        error = %error, "Room ambient occlusion kept as it was: the thread did not start");
                    self.baker = Some(baker);
                    self.spare = owned;
                    return;
                }
            }
        }
        let sent = self
            .worker
            .as_ref()
            .and_then(|worker| worker.jobs.as_ref())
            .map(|jobs| jobs.send(Box::new(Job { baker, triangles: owned, key })));
        match sent {
            Some(Ok(())) => self.in_flight = true,
            // The worker is gone: keep the scratch, and start another worker at the next change.
            Some(Err(SendError(job))) => {
                let job = *job;
                self.baker = Some(job.baker);
                self.spare = job.triangles;
                self.worker = None;
            }
            None => {}
        }
    }

    fn upload(&mut self, queue: &wgpu::Queue, done: Baked) {
        let Baked { baker, triangles, key, dims, placement, milliseconds } = done;
        self.spare = triangles;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &baker.occlusion,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(VOLUME[0] as u32),
                rows_per_image: Some(VOLUME[1] as u32),
            },
            wgpu::Extent3d {
                width: VOLUME[0] as u32,
                height: VOLUME[1] as u32,
                depth_or_array_layers: VOLUME[2] as u32,
            },
        );
        self.baker = Some(baker);
        self.key = Some(key);
        self.placement = placement;
        tracing::debug!(target: "openosaka::graphics", event = "graphics.room_ambient_occlusion",
            voxels = ?dims, bake_ms = milliseconds, "Room ambient occlusion baked");
    }

    pub(crate) fn placement(&self) -> Placement {
        self.placement
    }

    pub(crate) fn bindings(&self) -> (&wgpu::TextureView, &wgpu::Sampler) {
        (&self.view, &self.sampler)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two triangles covering the rectangle from `low` to `high` on the plane where `flat` axis is `at`.
    fn rectangle(low: [f32; 3], high: [f32; 3], flat: usize) -> Vec<[f32; 4]> {
        let (u, v) = match flat {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let corner = |i: f32, j: f32| {
            let mut p = [low[0], low[1], low[2], 1.0];
            p[u] = low[u] + i * (high[u] - low[u]);
            p[v] = low[v] + j * (high[v] - low[v]);
            p
        };
        vec![corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]
    }

    /// The baked occlusion nearest to a world position, in unit steps of 255.
    fn occlusion_at(baker: &Baker, placement: Placement, at: [f32; 3]) -> u8 {
        let cell: [usize; 3] = std::array::from_fn(|axis| {
            ((at[axis] - placement.origin[axis]) * placement.scale[axis] * VOLUME[axis] as f32) as usize
        });
        baker.occlusion[cell[0] + VOLUME[0] * (cell[1] + VOLUME[1] * cell[2])]
    }

    fn room() -> Vec<[f32; 4]> {
        let mut triangles = rectangle([0.0, 0.0, 0.0], [400.0, 0.0, 400.0], 1);
        triangles.extend(rectangle([0.0, 0.0, 0.0], [400.0, 200.0, 0.0], 2));
        triangles.extend(rectangle([0.0, 0.0, 0.0], [0.0, 200.0, 400.0], 0));
        triangles
    }

    #[test]
    fn a_corner_is_darker_than_a_wall_and_a_wall_darker_than_the_open_floor() {
        let mut baker = Baker::new();
        let (_, placement) = baker.bake(&[&room()]);
        // Sampled where a receiver looks: a little off its surface.
        let corner = occlusion_at(&baker, placement, [10.0, 12.0, 10.0]);
        let along_wall = occlusion_at(&baker, placement, [200.0, 12.0, 10.0]);
        let open_floor = occlusion_at(&baker, placement, [200.0, 12.0, 200.0]);
        assert!(corner > along_wall && along_wall > open_floor, "{corner} {along_wall} {open_floor}");
        assert_eq!(open_floor, 0);
    }

    #[test]
    fn a_box_darkens_the_floor_at_its_foot_and_not_far_from_it() {
        let mut triangles = rectangle([0.0, 0.0, 0.0], [400.0, 0.0, 400.0], 1);
        triangles.extend(rectangle([180.0, 0.0, 180.0], [220.0, 60.0, 180.0], 2));
        triangles.extend(rectangle([180.0, 0.0, 220.0], [220.0, 60.0, 220.0], 2));
        triangles.extend(rectangle([180.0, 0.0, 180.0], [180.0, 60.0, 220.0], 0));
        triangles.extend(rectangle([220.0, 0.0, 180.0], [220.0, 60.0, 220.0], 0));
        triangles.extend(rectangle([180.0, 60.0, 180.0], [220.0, 60.0, 220.0], 1));
        let mut baker = Baker::new();
        let (_, placement) = baker.bake(&[&triangles]);
        let foot = occlusion_at(&baker, placement, [170.0, 12.0, 200.0]);
        let far = occlusion_at(&baker, placement, [60.0, 12.0, 200.0]);
        assert!(foot > 20 && far == 0, "{foot} {far}");
    }

    #[test]
    fn a_room_larger_than_the_volume_still_fits_it() {
        let mut baker = Baker::new();
        let (dims, placement) = baker.bake(&[&rectangle([0.0, 0.0, 0.0], [4000.0, 0.0, 4000.0], 1)]);
        assert!(dims.iter().zip(VOLUME).all(|(&used, size)| used <= size), "{dims:?}");
        let covered = |axis: usize| 1.0 / placement.scale[axis] - MARGIN as f32 * 2.0 * (4000.0 / VOLUME[axis] as f32);
        assert!(covered(0) >= 4000.0 && covered(2) >= 4000.0, "{placement:?}");
    }

    #[test]
    fn a_changed_room_is_picked_up_from_the_background_bake() {
        let (context, _presenter) = crate::tests::headless((64, 48));
        let mut volume = AmbientVolume::new(&context.device, false);
        let small = room();
        let mut large = small.clone();
        large.extend(rectangle([-100.0, 0.0, -100.0], [0.0, 0.0, 0.0], 1));
        volume.update(&context.queue, &[&small], 1, false);
        let first = volume.placement();
        assert_ne!(first.scale, [0.0; 3], "the first bake has finished when the first update returns");
        // The changed room is baked on a thread; polling picks up the result.
        volume.update(&context.queue, &[&large], 2, false);
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while volume.placement() == first && Instant::now() < deadline {
            volume.poll(&context.queue);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_ne!(volume.placement(), first, "the volume follows the room");
        assert_eq!(volume.key, Some(2));
    }

    #[test]
    fn a_synchronous_update_has_the_new_room_when_it_returns() {
        let (context, _presenter) = crate::tests::headless((64, 48));
        let mut volume = AmbientVolume::new(&context.device, false);
        let small = room();
        let mut large = small.clone();
        large.extend(rectangle([-100.0, 0.0, -100.0], [0.0, 0.0, 0.0], 1));
        volume.update(&context.queue, &[&small], 1, true);
        let first = volume.placement();
        volume.update(&context.queue, &[&large], 2, true);
        assert_ne!(volume.placement(), first);
        assert_eq!(volume.key, Some(2));
        assert!(!volume.in_flight);
    }

    #[test]
    fn no_triangles_bake_no_occlusion() {
        let mut baker = Baker::new();
        baker.occlusion.fill(9);
        baker.bake(&[]);
        assert!(baker.occlusion.iter().all(|&texel| texel == 0));
    }
}
