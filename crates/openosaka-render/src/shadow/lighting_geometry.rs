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

/// How a draw receives room shadows: what the scene pass reads its visibility from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Receiver {
    /// Not lit by the main light, or drawn without room shadows.
    None,
    /// Rigid geometry in the baked set, from its triangles' nodes; `base` is the index of its first triangle in
    /// [`Triangles::rigid`], which its triangles follow in the order the GPU numbers their primitives.
    Baked { base: u32 },
    /// Skinned and cloth geometry.
    Deforming,
    /// Rigid geometry that moved within [`SETTLE_FRAMES`].
    Moved,
}

impl Receiver {
    /// The kind and the first triangle the scene shader reads (`DrawBlock::indices.zw`).
    pub(crate) fn words(self) -> [u32; 2] {
        match self {
            Self::None => [0, 0],
            Self::Baked { base } => [1, base],
            Self::Deforming => [2, 0],
            Self::Moved => [3, 0],
        }
    }
}

pub(crate) struct TriangleCache {
    pub(crate) triangles: Triangles,
    positions: Vec<[f32; 4]>,
    key: Option<u64>,
    /// Identity of the extracted rigid triangle order, not just of the set of draws.
    rigid_generation: u64,
    /// Every rigid draw seen so far, by [`identity`].
    tracks: HashMap<u64, Track>,
    /// Per draw of the scene being extracted: a rigid draw that moved within [`SETTLE_FRAMES`].
    recent: Vec<bool>,
    /// Per draw of the scene being extracted: its key in the rigid set, or `None` outside it.
    hashes: Vec<Option<u64>>,
    /// The first triangle of each draw of the rigid set in [`Triangles::rigid`], by its key in the set.
    bases: HashMap<u64, u32>,
    /// Per draw of the scene last extracted.
    pub(crate) receivers: Vec<Receiver>,
}

impl TriangleCache {
    pub(crate) fn new() -> Self {
        Self {
            triangles: Triangles { rigid: Vec::new(), moving: Vec::new(), moved: Vec::new() },
            positions: Vec::new(),
            key: None,
            rigid_generation: 0,
            tracks: HashMap::new(),
            recent: Vec::new(),
            hashes: Vec::new(),
            bases: HashMap::new(),
            receivers: Vec::new(),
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

    /// Extracts the shadow casters of `scene` and how each of its draws receives: the rigid set again only when it
    /// changed, the rest on every call.
    pub(crate) fn update(&mut self, assets: &SceneAssets, scene: &PreparedScene<'_, '_>) -> Result<u64, RenderError> {
        // The sum of the rigid draws' own hashes: the scene may list the same draws in another order from frame to
        // frame, and the same set keeps the triangles and the nodes baked for them.
        let mut key = 0u64;
        self.recent.clear();
        self.hashes.clear();
        self.receivers.clear();
        let draws = scene.draws.len();
        self.recent.try_reserve(draws).map_err(|_| RenderError("draw flag allocation failed".into()))?;
        self.hashes.try_reserve(draws).map_err(|_| RenderError("draw key allocation failed".into()))?;
        self.receivers.try_reserve(draws).map_err(|_| RenderError("receiver allocation failed".into()))?;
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
                self.hashes.push(None);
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
            let hash = hash.finish();
            self.hashes.push(Some(hash));
            key = key.wrapping_add(hash);
        }
        let rigid_changed = self.key != Some(key);
        if rigid_changed {
            self.key = None;
            self.triangles.rigid.clear();
            self.bases.clear();
        }
        self.triangles.moving.clear();
        self.triangles.moved.clear();
        let mut inverse_view = None;
        for ((draw, &moved), &hash) in scene.draws.iter().zip(&self.recent).zip(&self.hashes) {
            if legacy_shadow(assets, draw) || !eligible(assets, draw)? {
                self.receivers.push(Receiver::None);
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
            self.receivers.push(if skin || cloth {
                Receiver::Deforming
            } else if moved {
                Receiver::Moved
            } else {
                // Filled in below, once the rigid set holds this draw's triangles.
                Receiver::None
            });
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
            let numbered = !skin && !cloth && !moved;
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
            if let Some(hash) = hash.filter(|_| numbered) {
                // Below `MAX_TRIANGLE_VERTICES`, so the triangle index fits.
                let base = (target.len() / 3) as u32;
                self.bases.try_reserve(1).map_err(|_| error(draw, "triangle base allocation failed"))?;
                self.bases.entry(hash).or_insert(base);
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
                // The rigid set keeps degenerate triangles: the GPU numbers them, and a baked receiver finds its
                // triangles by that number.
                let degenerate = triangle[0] == triangle[1] || triangle[1] == triangle[2] || triangle[0] == triangle[2];
                if !degenerate || numbered {
                    target.extend(triangle.map(|index| positions[index]));
                }
            }
        }
        for (receiver, hash) in self.receivers.iter_mut().zip(&self.hashes) {
            if let Some(&base) = hash.as_ref().and_then(|hash| self.bases.get(hash)) {
                *receiver = Receiver::Baked { base };
            }
        }
        self.key = Some(key);
        if rigid_changed {
            self.rigid_generation += 1;
        }
        Ok(self.rigid_generation)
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

pub(crate) fn invert_affine(m: &[f32; 16]) -> Option<[f32; 16]> {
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
