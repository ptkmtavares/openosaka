use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use openosaka_content::vertex_layout;
use openosaka_scene::scene::{PreparedDraw, PreparedScene, QueuePass, SceneAssets, ShaderFamily, VertexSource};

use crate::RenderError;

const MAX_TRIANGLE_VERTICES: usize = 12_000_000;

/// The frames a rigid draw keeps its world transform before it joins the baked rigid set again. A draw that moved more
/// recently (the fan's head and blades, the chair or the door an action moves) is extracted into [`Triangles::moved`]
/// every frame instead, so its motion does not rebake the rigid set on every frame; rejoining rebakes it once.
const SETTLE_FRAMES: u32 = 60;

/// The world transform a rigid draw had last frame, and for how many frames it has kept it.
struct Track {
    world: [u32; 16],
    still: u32,
}

/// A frame's shadow casters in world space, as unindexed triangle lists.
pub(crate) struct Triangles {
    /// Rigid geometry that kept its place for [`SETTLE_FRAMES`]: baked once.
    pub(crate) rigid: Vec<[f32; 4]>,
    /// Skinned and cloth geometry: drawn into the fitted deforming map and approximated by spheres every frame.
    pub(crate) moving: Vec<[f32; 4]>,
    /// Rigid geometry that moved within [`SETTLE_FRAMES`]: drawn into radial depth around the light every frame.
    pub(crate) moved: Vec<[f32; 4]>,
}

pub(crate) fn legacy_shadow(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> bool {
    draw.source_transform_name == "maruKage"
        && assets.assets.get(draw.asset_index).is_some_and(|asset| asset.is_base() && asset.name == "OSAKA")
}

pub(crate) fn eligible(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> Result<bool, RenderError> {
    if draw.generated
        || !draw.depth_write
        || draw.pass != QueuePass::Primary
        || draw.light_index != 0
        || matches!(
            draw.shader_family,
            ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat
        )
        || draw.material_rgba[3] < 1.0
    {
        return Ok(false);
    }
    let asset = assets.assets.get(draw.asset_index).ok_or_else(|| error(draw, "missing asset"))?;
    if asset.is_base()
        && asset.name == "ROOM"
        && matches!(draw.source_transform_name, "skyCilinderDay" | "skyCilinderEvening" | "skyCilinderNight")
    {
        return Ok(false);
    }
    let texture = assets.textures.get(draw.texture_frame_id).ok_or_else(|| error(draw, "missing texture"))?;
    Ok(!texture.image.alpha)
}

pub(crate) struct TriangleCache {
    pub(crate) triangles: Triangles,
    positions: Vec<[f32; 4]>,
    key: Option<u64>,
    /// Every rigid draw seen so far, by [`identity`].
    tracks: HashMap<u64, Track>,
    /// Per draw of the scene being extracted: a rigid draw that moved within [`SETTLE_FRAMES`].
    recent: Vec<bool>,
}

impl TriangleCache {
    pub(crate) fn new() -> Self {
        Self {
            triangles: Triangles { rigid: Vec::new(), moving: Vec::new(), moved: Vec::new() },
            positions: Vec::new(),
            key: None,
            tracks: HashMap::new(),
            recent: Vec::new(),
        }
    }

    /// Records the world transform of a rigid draw and tells whether it moved within [`SETTLE_FRAMES`].
    fn moved(&mut self, draw: &PreparedDraw<'_, '_>) -> bool {
        let world = draw.world.map(f32::to_bits);
        let track = self.tracks.entry(identity(draw)).or_insert(Track { world, still: SETTLE_FRAMES });
        if track.world == world {
            track.still = track.still.saturating_add(1);
        } else {
            *track = Track { world, still: 0 };
        }
        track.still < SETTLE_FRAMES
    }

    pub(crate) fn update(
        &mut self,
        assets: &SceneAssets,
        scene: &PreparedScene<'_, '_>,
    ) -> Result<(u64, bool), RenderError> {
        // The sum of the rigid draws' own hashes: the scene may list the same draws in another order from frame to
        // frame, and the same set keeps the triangles and the nodes baked for them.
        let mut key = 0u64;
        self.recent.clear();
        self.recent.try_reserve(scene.draws.len()).map_err(|_| RenderError("draw flag allocation failed".into()))?;
        for draw in scene.draws.iter() {
            let rigid = !legacy_shadow(assets, draw)
                && eligible(assets, draw)?
                && !matches!(
                    draw.shader_family,
                    ShaderFamily::Skin2 | ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Dynamic
                );
            let moved = rigid && self.moved(draw);
            self.recent.push(moved);
            if !rigid || moved {
                continue;
            }
            let mut hash = DefaultHasher::new();
            (draw.geometry as *const _ as usize).hash(&mut hash);
            draw.asset_index.hash(&mut hash);
            draw.geometry_index.hash(&mut hash);
            draw.first_index.hash(&mut hash);
            draw.index_count.hash(&mut hash);
            draw.vertex_count.hash(&mut hash);
            draw.primitive_type.hash(&mut hash);
            draw.world.map(f32::to_bits).hash(&mut hash);
            key = key.wrapping_add(hash.finish());
        }
        let rigid_changed = self.key != Some(key);
        if rigid_changed {
            self.key = None;
            self.triangles.rigid.clear();
        }
        self.triangles.moving.clear();
        self.triangles.moved.clear();
        let mut inverse_view = None;
        for (draw, &moved) in scene.draws.iter().zip(&self.recent) {
            if legacy_shadow(assets, draw) || !eligible(assets, draw)? {
                continue;
            }
            let asset = assets.assets.get(draw.asset_index).ok_or_else(|| error(draw, "missing asset"))?;
            if !asset
                .model
                .geometries
                .get(draw.geometry_index)
                .is_some_and(|geometry| std::ptr::eq(geometry, draw.geometry))
            {
                return Err(error(draw, "geometry does not match asset"));
            }
            let skin = matches!(draw.shader_family, ShaderFamily::Skin2 | ShaderFamily::Skin3 | ShaderFamily::Skin4);
            let cloth = draw.shader_family == ShaderFamily::Dynamic;
            if !skin && !cloth && !moved && !rigid_changed {
                continue;
            }
            if cloth != (draw.vertex_source == VertexSource::DynamicCloth) {
                return Err(error(draw, "vertex source does not match shader"));
            }
            let geometry = draw.geometry;
            let stride = geometry.stride as usize;
            let layout =
                vertex_layout(geometry.mask, stride).ok_or_else(|| error(draw, "unsupported vertex layout"))?;
            let lanes = match draw.shader_family {
                ShaderFamily::Skin2 => 2,
                ShaderFamily::Skin3 => 3,
                ShaderFamily::Skin4 => 4,
                _ => 0,
            };
            if skin && layout.weights.map(|(_, count)| count) != Some(lanes) {
                return Err(error(draw, "skin layout does not match shader"));
            }
            let bytes = if cloth {
                draw.cloth_index
                    .and_then(|index| scene.cloths.get(index))
                    .ok_or_else(|| error(draw, "missing cloth output"))?
                    .output_vertices()
            } else {
                &geometry.vertex_bytes
            };
            let count = draw.vertex_count as usize;
            if count > MAX_TRIANGLE_VERTICES
                || count != geometry.vertex_count as usize
                || count.checked_mul(stride) != Some(bytes.len())
            {
                return Err(error(draw, "invalid vertex span"));
            }
            let palette = scene
                .palette_rows
                .get(draw.palette_rows.clone())
                .ok_or_else(|| error(draw, "invalid palette range"))?;
            let view_to_world = if skin {
                if inverse_view.is_none() {
                    inverse_view = Some(
                        invert_affine(&scene.camera.view)
                            .ok_or_else(|| error(draw, "camera view is not invertible"))?,
                    );
                }
                inverse_view.as_ref()
            } else {
                None
            };
            let positions = &mut self.positions;
            positions.clear();
            positions.try_reserve(count).map_err(|_| error(draw, "vertex allocation failed"))?;
            for vertex in bytes.chunks_exact(stride) {
                let p = [
                    word(vertex, layout.position),
                    word(vertex, layout.position + 4),
                    word(vertex, layout.position + 8),
                    1.0,
                ];
                let position = if let Some(inverse) = view_to_world {
                    let (weights, lanes) = layout.weights.ok_or_else(|| error(draw, "missing weights"))?;
                    let selectors = layout.selectors.ok_or_else(|| error(draw, "missing selectors"))?;
                    let mut view = [0.0; 3];
                    for lane in 0..usize::from(lanes) {
                        let address = word(vertex, selectors + lane * 4);
                        if !address.is_finite() || address < 0.0 || address.fract() != 0.0 || address > u32::MAX as f32
                        {
                            return Err(error(draw, "invalid bone selector"));
                        }
                        let address = address as usize;
                        if !address.is_multiple_of(3) {
                            return Err(error(draw, "unaligned bone selector"));
                        }
                        let rows =
                            palette.get(address / 3).ok_or_else(|| error(draw, "bone selector outside palette"))?;
                        let weight = word(vertex, weights + lane * 4);
                        for axis in 0..3 {
                            view[axis] += dot(rows[axis], p) * weight;
                        }
                    }
                    transform([view[0], view[1], view[2], 1.0], inverse)
                } else if cloth {
                    p
                } else {
                    transform(p, &draw.world)
                };
                if !position.iter().all(|value| value.is_finite()) {
                    return Err(error(draw, "non-finite world position"));
                }
                positions.push([position[0], position[1], position[2], 1.0]);
            }
            let start = draw.first_index as usize;
            let end = start.checked_add(draw.index_count as usize).ok_or_else(|| error(draw, "index span overflow"))?;
            if geometry.index_bytes.len()
                != (geometry.index_count as usize)
                    .checked_mul(2)
                    .ok_or_else(|| error(draw, "index byte count overflow"))?
                || end > geometry.index_count as usize
            {
                return Err(error(draw, "invalid index span"));
            }
            let indices = &geometry.index_bytes[start * 2..end * 2];
            let target = if skin || cloth {
                &mut self.triangles.moving
            } else if moved {
                &mut self.triangles.moved
            } else {
                &mut self.triangles.rigid
            };
            let max_new = match draw.primitive_type {
                4 if draw.index_count >= 3 && draw.index_count.is_multiple_of(3) => draw.index_count as usize,
                5 if draw.index_count >= 3 => (draw.index_count as usize - 2)
                    .checked_mul(3)
                    .ok_or_else(|| error(draw, "triangle count overflow"))?,
                _ => return Err(error(draw, "invalid triangle topology")),
            };
            if target.len().checked_add(max_new).is_none_or(|len| len > MAX_TRIANGLE_VERTICES) {
                return Err(error(draw, "triangle limit exceeded"));
            }
            target.try_reserve(max_new).map_err(|_| error(draw, "triangle allocation failed"))?;
            let mut strip = [0usize; 2];
            let mut n = 0usize;
            let mut triangle = [0usize; 3];
            for &pair in indices.as_chunks::<2>().0 {
                let index = u16::from_le_bytes(pair) as usize;
                if draw.primitive_type == 5 && index == u16::MAX as usize {
                    n = 0;
                    continue;
                }
                if index >= positions.len() {
                    return Err(error(draw, "index outside vertex span"));
                }
                if draw.primitive_type == 4 {
                    triangle[n % 3] = index;
                    n += 1;
                    if !n.is_multiple_of(3) {
                        continue;
                    }
                } else {
                    if n < 2 {
                        strip[n] = index;
                        n += 1;
                        continue;
                    }
                    triangle =
                        if n.is_multiple_of(2) { [strip[0], strip[1], index] } else { [strip[1], strip[0], index] };
                    strip = [strip[1], index];
                    n += 1;
                }
                if triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[0] != triangle[2] {
                    target.extend(triangle.map(|index| positions[index]));
                }
            }
        }
        self.key = Some(key);
        Ok((key, rigid_changed))
    }
}

impl Triangles {
    pub(crate) fn extract(assets: &SceneAssets, scene: &PreparedScene<'_, '_>) -> Result<Self, RenderError> {
        let mut cache = TriangleCache::new();
        cache.update(assets, scene)?;
        Ok(cache.triangles)
    }
}

/// What tells a rigid draw apart from the others of a frame and finds it again in the next one: its geometry, index
/// span and node.
fn identity(draw: &PreparedDraw<'_, '_>) -> u64 {
    let mut hash = DefaultHasher::new();
    (draw.geometry as *const _ as usize).hash(&mut hash);
    draw.asset_index.hash(&mut hash);
    draw.first_index.hash(&mut hash);
    draw.index_count.hash(&mut hash);
    draw.source_transform_name.hash(&mut hash);
    hash.finish()
}

fn error(draw: &PreparedDraw<'_, '_>, message: &str) -> RenderError {
    RenderError(format!("lighting draw {}: {message}", draw.queue_sequence))
}

fn word(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([bytes[offset], bytes[offset + 1], bytes[offset + 2], bytes[offset + 3]])
}

fn dot(row: [f32; 4], value: [f32; 4]) -> f32 {
    row[0] * value[0] + row[1] * value[1] + row[2] * value[2] + row[3] * value[3]
}

fn transform(p: [f32; 4], m: &[f32; 16]) -> [f32; 4] {
    std::array::from_fn(|axis| p[0] * m[axis] + p[1] * m[4 + axis] + p[2] * m[8 + axis] + p[3] * m[12 + axis])
}

fn invert_affine(m: &[f32; 16]) -> Option<[f32; 16]> {
    let [a, b, c, _, d, e, f, _, g, h, i, _, x, y, z, _] = *m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !det.is_finite() || det.abs() < f32::EPSILON {
        return None;
    }
    let r = 1.0 / det;
    let mut out = [
        (e * i - f * h) * r,
        (c * h - b * i) * r,
        (b * f - c * e) * r,
        0.0,
        (f * g - d * i) * r,
        (a * i - c * g) * r,
        (c * d - a * f) * r,
        0.0,
        (d * h - e * g) * r,
        (b * g - a * h) * r,
        (a * e - b * d) * r,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    for axis in 0..3 {
        out[12 + axis] = -(x * out[axis] + y * out[4 + axis] + z * out[8 + axis]);
    }
    Some(out)
}
