//! The geometry of the room volumes: boxes cut from the bounds of a mesh, how a point leaves one (`exit`, `depth`) and how much
//! of a push one lets through (`slide`).
use openosaka_content::physics::{Cut, VolumeDef};
use openosaka_core::math::{self, Vec3};

use super::{Bounds, Lengths, Volume};
use crate::SceneError;
use crate::scene::{POSITION_BYTES, ResolvedSceneQueue, SceneAssets};

/// Share of a body push allowed along a room surface; it balances sliding against contact jitter.
pub(super) const SLIDE: f32 = 0.8;

/// The corners of the smallest box that holds every one of `positions`.
pub(super) fn bounds_of(positions: impl Iterator<Item = Vec3>) -> Bounds {
    positions.fold([[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]], |[lo, hi], p| {
        [core::array::from_fn(|axis| lo[axis].min(p[axis])), core::array::from_fn(|axis| hi[axis].max(p[axis]))]
    })
}

/// The `field`th little-endian `f32` of a vertex `record`.
fn f32_at(record: &[u8], field: usize) -> f32 {
    f32::from_le_bytes([record[field * 4], record[field * 4 + 1], record[field * 4 + 2], record[field * 4 + 3]])
}

/// `p` is inside the box `window` (its faces included).
pub(super) fn within(window: &Bounds, p: Vec3) -> bool {
    (0..3).all(|axis| p[axis] >= window[0][axis] && p[axis] <= window[1][axis])
}

/// How a point at `p` (clearance `radius`) leaves the volume `world`, if it is inside: the axis, the direction (`+1`
/// up the axis) and how far it has to move to be outside the box inflated by `radius`. The faces it may leave by are the ones
/// `entered` (where the point was at the start of the substep) lies beyond, or within [`Lengths::skin`] of (a point resting on a face came
/// from outside it, not from the face it slid along); when that point is inside too (a seed, a relocation) any face but the
/// bottom. The top face is a support: a point within [`Lengths::support_reach`] of it that came from above or from beside, no deeper than that
/// under the top, leaves by it even where a side face is nearer (cloth caught at the lip of a bed is lifted onto it, not thrown over the edge).
pub(super) fn exit(
    world: &Bounds,
    radius: f32,
    p: Vec3,
    entered: Vec3,
    lengths: &Lengths,
) -> Option<(usize, f32, f32)> {
    let lo: Vec3 = world[0].map(|value| value - radius);
    let hi: Vec3 = world[1].map(|value| value + radius);
    if !(0..3).all(|axis| p[axis] > lo[axis] && p[axis] < hi[axis]) {
        return None;
    }
    let beyond = |axis: usize, up: bool| {
        if up { entered[axis] >= hi[axis] - lengths.skin } else { entered[axis] <= lo[axis] + lengths.skin }
    };
    let lip = hi[1] - p[1];
    let from_beside = [0, 2].into_iter().any(|axis| beyond(axis, true) || beyond(axis, false));
    let support = lengths.support_reach;
    if lip <= support && entered[1] >= hi[1] - support && (from_beside || beyond(1, true)) {
        return Some((1, 1.0, lip));
    }
    let any = (0..3).any(|axis| beyond(axis, true) || beyond(axis, false));
    let mut best: Option<(usize, f32, f32)> = None;
    for axis in 0..3 {
        for up in [false, true] {
            let allowed = if any { beyond(axis, up) } else { axis != 1 || up };
            if !allowed {
                continue;
            }
            let distance = if up { hi[axis] - p[axis] } else { p[axis] - lo[axis] };
            if best.is_none_or(|(_, _, nearest)| distance < nearest) {
                best = Some((axis, if up { 1.0 } else { -1.0 }, distance));
            }
        }
    }
    best
}

/// How deep a point at `p` (clearance `radius`) is inside the volume `world`, with no history: the distance to the nearest face
/// it could leave by (not the bottom).
pub(super) fn depth(world: &Bounds, radius: f32, p: Vec3, lengths: &Lengths) -> Option<f32> {
    let centre: Vec3 = core::array::from_fn(|axis| 0.5 * (world[0][axis] + world[1][axis]));
    exit(world, radius, p, centre, lengths).map(|(_, _, distance)| distance)
}

/// `p` is inside the volume `world` inflated by `radius`.
pub(super) fn contains(world: &Bounds, radius: f32, p: Vec3) -> bool {
    (0..3).all(|axis| p[axis] > world[0][axis] - radius && p[axis] < world[1][axis] + radius)
}

/// Whether the straight correction of a surface contact enters a room volume, even if it would end beyond it.
pub(super) fn blocks_sweep(world: &Bounds, radius: f32, from: Vec3, push: Vec3, lengths: &Lengths) -> bool {
    if contains(world, radius, from) {
        return slide(world, radius, from, push, lengths) != push;
    }
    let mut entry = 0.0_f32;
    let mut exit = 1.0_f32;
    for (i, speed) in push.into_iter().enumerate() {
        let lo = world[0][i] - radius;
        let hi = world[1][i] + radius;
        let end = from[i] + speed;
        if from[i].max(end) <= lo || from[i].min(end) >= hi {
            return false;
        }
        if speed != 0.0 {
            let a = (lo - from[i]) / speed;
            let b = (hi - from[i]) / speed;
            entry = entry.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    entry < exit
}

/// How much of the move `push` of a point at `from` (clearance `radius`) the volume `world` lets through: all of it when
/// the end stays out of the box inflated by `radius`; else the part up to the face it would go through, and the rest of
/// it along that face (a body push that the room cuts short slides along the room: stopping at the face would hold a
/// point against a thigh while it rests on a mattress, until the push builds up and throws it). A point inside already
/// (resting a skin's depth in a surface) slides along the face it is nearest to leaving by, or does not move.
pub(super) fn slide(world: &Bounds, radius: f32, from: Vec3, push: Vec3, lengths: &Lengths) -> Vec3 {
    let lo: Vec3 = world[0].map(|value| value - radius);
    let hi: Vec3 = world[1].map(|value| value + radius);
    if !contains(world, radius, math::add(from, push)) {
        return push;
    }
    if contains(world, radius, from) {
        let near = |axis: usize| (from[axis] - lo[axis]).min(hi[axis] - from[axis]);
        let axis = (0..3).fold(0, |best, axis| if near(axis) < near(best) { axis } else { best });
        let leaving = if from[axis] - lo[axis] < hi[axis] - from[axis] { -1.0 } else { 1.0 };
        // Deeper than a skin the point is held; moving toward the face it is leaving by is not a push through it.
        if near(axis) > lengths.skin {
            return [0.0; 3];
        }
        if push[axis] * leaving > 0.0 {
            return push;
        }
        let mut along = push;
        along[axis] = 0.0;
        return math::scale(along, SLIDE);
    }
    // Entering: the face crossed last is the one the push meets (the others are behind it by then).
    let mut met: Option<(usize, f32, f32)> = None;
    for axis in (0..3).filter(|&axis| push[axis] != 0.0) {
        let bound = if push[axis] > 0.0 && from[axis] <= lo[axis] {
            lo[axis]
        } else if push[axis] < 0.0 && from[axis] >= hi[axis] {
            hi[axis]
        } else {
            continue;
        };
        let time = (bound - from[axis]) / push[axis];
        if met.is_none_or(|(_, latest, _)| time > latest) {
            met = Some((axis, time, bound));
        }
    }
    // Up to the face, and along it for the rest.
    let Some((axis, _, bound)) = met else { return [0.0; 3] };
    let mut along = push;
    along[axis] = bound - from[axis];
    along
}

/// The volume of one room mesh of the model at `asset_index`: its local bounds, cut, bound to the node of its queued draw.
/// `None` when the scene does not draw the mesh.
pub(super) fn volume(
    assets: &SceneAssets,
    queue: &[ResolvedSceneQueue<'_>],
    asset_index: usize,
    source: &VolumeDef,
) -> Result<Option<Volume>, SceneError> {
    let asset =
        assets.assets.get(asset_index).ok_or(SceneError::OutOfRange { what: "scene asset", index: asset_index })?;
    for entry in queue.iter().filter(|entry| entry.asset_index == asset_index) {
        let mesh = asset
            .model
            .meshes
            .get(entry.mesh_index)
            .ok_or(SceneError::OutOfRange { what: "model mesh", index: entry.mesh_index })?;
        for &submesh_index in &entry.submeshes {
            let submesh = mesh
                .submeshes
                .get(submesh_index)
                .ok_or(SceneError::OutOfRange { what: "mesh submesh", index: submesh_index })?;
            let geometry = asset
                .model
                .geometries
                .get(submesh.geometry_index)
                .ok_or(SceneError::OutOfRange { what: "model geometry", index: submesh.geometry_index })?;
            if geometry.name != source.geometry {
                continue;
            }
            let bytes = &geometry.vertex_bytes;
            let stride = geometry.stride as usize;
            if stride < POSITION_BYTES || bytes.is_empty() || !bytes.len().is_multiple_of(stride) {
                return Err(crate::error::contract(format!(
                    "collider world {}/{}: vertex span is not whole {stride}-byte records",
                    asset.name, source.geometry
                )));
            }
            let [lo, mut hi] = bounds_of(
                bytes.chunks_exact(stride).map(|record| [f32_at(record, 0), f32_at(record, 1), f32_at(record, 2)]),
            );
            let mut lo = lo;
            if let Cut::Top(thickness) = source.cut {
                lo[1] = hi[1] - thickness;
            }
            hi[1] = hi[1].max(lo[1]);
            return Ok(Some(Volume {
                node: entry.transform_node,
                local: [lo, hi],
                world: [lo, hi],
                cloth_world: [lo, hi],
                cloth_sink: source.cloth_sink,
                matrix: None,
                active: false,
            }));
        }
    }
    Ok(None)
}
