use std::{
    collections::{HashMap, hash_map::Entry},
    hash::{DefaultHasher, Hash, Hasher},
};

use openosaka_content::vertex_layout;
use openosaka_scene::scene::{PreparedDraw, PreparedScene, QueuePass, SceneAssets, ShaderFamily, VertexSource};

use super::{
    ambient::REACH,
    source::{BoneColumns, CasterSource},
};
use crate::RenderError;

const MAX_TRIANGLE_VERTICES: usize = 12_000_000;

/// The frames a rigid draw keeps its world transform before it joins the baked rigid set again. A draw that moved more
/// recently (the fan's head and blades, the chair or the door an action moves) is extracted into [`Triangles::moved`]
/// every frame instead, so its motion does not rebake the rigid set on every frame; rejoining rebakes it once. The
/// frames are those of the scene's draws, not seconds: a paused scene that is drawn again settles as well. Source:
/// tuned, with no original counterpart.
const SETTLE_FRAMES: u32 = 60;
/// The longest a draw waits to rejoin the rigid set, after settling and moving again several times.
const MAX_SETTLE_FRAMES: u32 = SETTLE_FRAMES * 16;

/// The highest point of geometry that lies on the floor, such as a rug, which casts no shadow. The base room's rug is
/// at most 1.15 above the floor in the game, where items stand one unit higher than in the model, and the lowest rigid
/// piece that rises above the floor starts 2.5 above it. Source: those heights of the base room's models, so 2.0 sits
/// between them (`a_rug_casts_no_shadow_and_a_moved_piece_keeps_its_occlusion_where_it_rested`).
const FLOOR_DECAL_TOP: f32 = 2.0;

/// The world transform a rigid draw had last frame, the one it last kept for its settling window, and for how many
/// frames it has kept the first.
struct Track {
    world: [u32; 16],
    rest: [u32; 16],
    still: u32,
    /// The frames the draw must keep still to rejoin the rigid set: [`SETTLE_FRAMES`], doubled (up to
    /// [`MAX_SETTLE_FRAMES`]) each time it moves again after settling for a second time, so a piece that starts and
    /// stops over and over does not rebake the rigid set and the occlusion volume every time.
    settle: u32,
    /// Whether the draw has moved since it was first seen.
    moved_before: bool,
}

impl Track {
    fn new(world: [u32; 16]) -> Self {
        Self { world, rest: world, still: SETTLE_FRAMES, settle: SETTLE_FRAMES, moved_before: false }
    }

    /// Records the world transform of the draw this frame. Tells whether it moved within its settling window.
    fn observe(&mut self, world: [u32; 16]) -> bool {
        if self.world == world {
            self.still = self.still.saturating_add(1);
            if self.still >= self.settle {
                self.rest = world;
            }
        } else {
            if self.still >= self.settle && self.moved_before {
                self.settle = (self.settle * 2).min(MAX_SETTLE_FRAMES);
            }
            self.moved_before = true;
            self.world = world;
            self.still = 0;
        }
        self.still < self.settle
    }
}

/// A frame's shadow casters in world space, as unindexed triangle lists.
pub(crate) struct Triangles {
    /// Rigid geometry that kept its place for [`SETTLE_FRAMES`]: baked once.
    pub(crate) rigid: Vec<[f32; 4]>,
    /// Each draw's run of vertices in `rigid`, in draw order.
    pub(crate) rigid_spans: Vec<Span>,
    /// Rigid geometry that lies on the floor: it casts no shadow, but the occlusion volume counts it.
    pub(crate) decals: Vec<[f32; 4]>,
    /// Rigid geometry that moved within [`SETTLE_FRAMES`], where it last rested: the occlusion volume counts it there
    /// while it moves within [`REACH`] of it, so the occlusion around a piece an action animates stays.
    pub(crate) resting: Vec<[f32; 4]>,
    /// Skinned and cloth geometry: drawn into the views of the light every frame.
    pub(crate) moving: Vec<[f32; 4]>,
    /// Rigid geometry that moved within [`SETTLE_FRAMES`]: drawn into a view of the light every frame.
    pub(crate) moved: Vec<[f32; 4]>,
    /// Each draw's run of vertices in `moving` or `moved`, in draw order.
    pub(crate) spans: Vec<Span>,
}

/// One draw's vertices among the casters.
#[derive(Clone, Copy)]
pub(crate) struct Span {
    /// In [`Triangles::moved`] rather than [`Triangles::moving`]; false for a rigid span.
    pub(crate) moved: bool,
    /// A draw of Osaka's own model.
    pub(crate) actor: bool,
    pub(crate) start: u32,
    pub(crate) end: u32,
}

/// The model of the actor, whose parts share the view of the light with the finest texels.
///
/// The actor and the room are told by name, not by the layer of their model: a mod that patches their materials or
/// meshes changes the layer, and the rules below still hold for them.
const ACTOR_ASSET: &str = "OSAKA";

/// The model of the room, told by name for the same reason.
const ROOM_ASSET: &str = "ROOM";

/// Whether `draw` is a part of the actor's own model or of an accessory model she wears.
fn is_actor(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> bool {
    assets.is_worn_model(draw.asset_index)
        || assets.assets.get(draw.asset_index).is_some_and(|asset| asset.name == ACTOR_ASSET)
}

/// The built-in shadow quad that the room-shadow pass replaces.
struct BuiltInShadowQuad {
    asset: usize,
    geometry: usize,
}

impl BuiltInShadowQuad {
    fn resolve(assets: &SceneAssets) -> Option<Self> {
        let (asset, osaka) = assets.assets.iter().enumerate().find(|(_, asset)| asset.name == ACTOR_ASSET)?;
        let mesh = osaka.model.meshes.iter().find(|mesh| mesh.name == "maruKageShape")?;
        let [quad] = mesh.submeshes.as_slice() else { return None };
        Some(Self { asset, geometry: quad.geometry_index })
    }

    fn matches(&self, draw: &PreparedDraw<'_, '_>) -> bool {
        !draw.generated && self.asset == draw.asset_index && self.geometry == draw.geometry_index
    }
}

/// Whether `draw` is blended over what is behind it, as the layer of the room's window that fades out is.
fn blended(draw: &PreparedDraw<'_, '_>) -> bool {
    !draw.depth_write || draw.pass != QueuePass::Primary || draw.material_rgba[3] < 1.0
}

/// Whether `draw` is opaque geometry the main light shades: it casts and receives room shadows.
pub(crate) fn eligible(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> Result<bool, RenderError> {
    Ok(!blended(draw) && lit_geometry(assets, draw)?)
}

/// Whether `draw`, blended or not, is a surface of the room that the main light shades.
fn lit_geometry(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>) -> Result<bool, RenderError> {
    if draw.generated
        || draw.light_index != 0
        || matches!(
            draw.shader_family,
            ShaderFamily::OverlayStatic | ShaderFamily::OverlayRoom | ShaderFamily::OverlayFlat
        )
    {
        return Ok(false);
    }
    let asset = assets.assets.get(draw.asset_index).ok_or_else(|| error(draw, "missing asset"))?;
    // The sky is around the room, not a surface of it.
    if asset.name == ROOM_ASSET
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
    /// Rigid geometry that stood still for [`SETTLE_FRAMES`]: it receives from the cached map and the views, and casts
    /// into the cached map unless it lies on the floor (a rug casts none).
    Rigid,
    /// Skinned and cloth geometry.
    Deforming,
    /// A layer that fades out over the opaque one under it, which the room's window does between times of the day: it
    /// receives as [`Receiver::Rigid`] does, or its shadows would fade with it, and casts nothing.
    Faded,
    /// Rigid geometry away from the room, as the pan and the ladle are while Osaka is out with them: it receives as
    /// [`Receiver::Rigid`] does and casts nothing. It shades nothing in the room, and the occlusion volume and the
    /// depths of the light's views would stretch to reach it, which leaves few voxels for the room.
    Outside,
    /// Rigid geometry that moved within [`SETTLE_FRAMES`].
    Moved,
}

impl Receiver {
    /// The number the scene shader reads in `DrawBlock::indices.z`: 0 for a draw that takes no shadow, and one of its
    /// own for the geometry that takes no room occlusion and a softer shade.
    pub(crate) const fn kind(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Rigid | Self::Faded | Self::Outside | Self::Moved => 1,
            Self::Deforming => 2,
        }
    }
}

/// Whether the occlusion volume counts a moved piece at `rest`: it does while the piece is within [`REACH`] of it.
/// A piece that travels farther, as the segway does with Osaka on it, would leave a dark patch where it last stood
/// until it stopped somewhere else, so it leaves the volume, which counts it again where it settles.
fn holds_occlusion(world: &[f32; 16], rest: &[u32; 16]) -> bool {
    let distance_squared: f32 = (12..15).map(|axis| (world[axis] - f32::from_bits(rest[axis])).powi(2)).sum();
    distance_squared < REACH * REACH
}

/// Where `world` puts the model-space point `p`.
fn world_point(world: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|axis| p[0] * world[axis] + p[1] * world[4 + axis] + p[2] * world[8 + axis] + world[12 + axis])
}

/// The low and high corners of the box around the opaque surfaces of the room, or `None` when `scene` draws none.
fn room_box(assets: &SceneAssets, scene: &PreparedScene<'_, '_>) -> Result<Option<[[f32; 3]; 2]>, RenderError> {
    let mut room = None;
    for draw in scene.draws.iter() {
        if assets.assets.get(draw.asset_index).is_none_or(|asset| asset.name != ROOM_ASSET) || !eligible(assets, draw)?
        {
            continue;
        }
        let stride = draw.geometry.stride as usize;
        let at =
            vertex_layout(draw.geometry.mask, stride).ok_or_else(|| error(draw, "unsupported vertex layout"))?.position;
        for vertex in draw.geometry.vertex_bytes.chunks_exact(stride) {
            let p = world_point(&draw.world, [word(vertex, at), word(vertex, at + 4), word(vertex, at + 8)]);
            let [low, high] = room.get_or_insert([p; 2]);
            for axis in 0..3 {
                low[axis] = low[axis].min(p[axis]);
                high[axis] = high[axis].max(p[axis]);
            }
        }
    }
    Ok(room)
}

/// Whether `draw` is farther than [`REACH`] from the box `room`, by the sphere around its geometry.
fn is_outside(assets: &SceneAssets, draw: &PreparedDraw<'_, '_>, [low, high]: &[[f32; 3]; 2]) -> bool {
    let bounds = assets.assets.get(draw.asset_index).and_then(|asset| asset.geometry_bounds.get(draw.geometry_index));
    let Some(&[half_extent, x, y, z]) = bounds else { return false };
    let centre = world_point(&draw.world, [x, y, z]);
    let scale_squared = [0, 4, 8]
        .map(|row| draw.world[row..row + 3].iter().map(|v| v * v).sum::<f32>())
        .into_iter()
        .fold(0.0, f32::max);
    let radius = half_extent * (3.0 * scale_squared).sqrt();
    let distance_squared: f32 =
        (0..3).map(|axis| (centre[axis] - centre[axis].clamp(low[axis], high[axis])).powi(2)).sum();
    distance_squared > (radius + REACH).powi(2)
}

pub(crate) struct TriangleCache {
    pub(crate) triangles: Triangles,
    /// The box around the room, from the first scene that draws it.
    room: Option<[[f32; 3]; 2]>,
    built_in_shadow: Option<BuiltInShadowQuad>,
    positions: Vec<[f32; 4]>,
    /// The positions of the moved draw being extracted at its rest transform.
    rest_positions: Vec<[f32; 4]>,
    /// Per draw of the scene last extracted: the transform it last rested at, as bits.
    rests: Vec<[u32; 16]>,
    /// Per draw identity, how many draws of the frame so far had it: draws that only differ by instance are told apart
    /// by their order.
    seen: HashMap<u64, u32>,
    /// The vertices of each geometry that casts, parsed once, by the address of the geometry.
    sources: HashMap<usize, CasterSource>,
    /// Scratch: the composed matrices of the bones of the skinned draw being extracted.
    columns: Vec<BoneColumns>,
    key: Option<u64>,
    /// Identity of the geometry the occlusion volume counts: the rigid draws and the moved ones at their rest.
    ambient_key: u64,
    /// Identity of the extracted rigid casters.
    rigid_generation: u64,
    /// Every rigid draw seen so far, by [`identity`].
    tracks: HashMap<u64, Track>,
    /// Per draw of the scene last extracted.
    pub(crate) receivers: Vec<Receiver>,
    /// Per draw of the scene last extracted: whether it is a part of the actor's own model.
    actors: Vec<bool>,
}

impl TriangleCache {
    pub(crate) fn new(assets: &SceneAssets) -> Self {
        Self {
            triangles: Triangles {
                rigid: Vec::new(),
                rigid_spans: Vec::new(),
                decals: Vec::new(),
                resting: Vec::new(),
                moving: Vec::new(),
                moved: Vec::new(),
                spans: Vec::new(),
            },
            room: None,
            built_in_shadow: BuiltInShadowQuad::resolve(assets),
            positions: Vec::new(),
            rest_positions: Vec::new(),
            rests: Vec::new(),
            seen: HashMap::new(),
            sources: HashMap::new(),
            columns: Vec::new(),
            key: None,
            ambient_key: 0,
            rigid_generation: 0,
            tracks: HashMap::new(),
            receivers: Vec::new(),
            actors: Vec::new(),
        }
    }

    pub(crate) fn replaces_shadow(&self, draw: &PreparedDraw<'_, '_>) -> bool {
        self.built_in_shadow.as_ref().is_some_and(|shadow| shadow.matches(draw))
    }

    /// Records the world transform of a rigid draw. Tells whether it moved within its settling window, and the
    /// transform it last kept for that long.
    fn moved(&mut self, draw: &PreparedDraw<'_, '_>) -> (bool, [u32; 16]) {
        let world = draw.world.map(f32::to_bits);
        let identity = identity(draw);
        let count = self.seen.entry(identity).or_insert(0);
        // Two draws of one geometry, span and node (instances) would share a track, and each would see the other's
        // transform as a move. Their order in the scene tells them apart; if it changes between frames they both read
        // as moved, which is only slower, never wrong.
        let key = identity.wrapping_add(u64::from(*count).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        *count += 1;
        let track = self.tracks.entry(key).or_insert_with(|| Track::new(world));
        let moved = track.observe(world);
        (moved, track.rest)
    }

    /// How draw `index` receives, as the number the scene shader reads. The rigid parts of the actor receive as her skin
    /// does, so a hair clip and the hair around it have the same shade.
    pub(crate) fn receiver_kind(&self, index: usize) -> u32 {
        match (self.receivers.get(index), self.actors.get(index)) {
            (Some(Receiver::Moved), Some(true)) => Receiver::Deforming.kind(),
            (Some(receiver), _) => receiver.kind(),
            (None, _) => Receiver::None.kind(),
        }
    }

    /// Identifies the geometry the occlusion volume was baked from.
    pub(crate) fn ambient_key(&self) -> u64 {
        self.ambient_key
    }

    /// Extracts the shadow casters of `scene` and how each of its draws receives: the rigid set again only when it
    /// changed, the rest on every call.
    pub(crate) fn update(&mut self, assets: &SceneAssets, scene: &PreparedScene<'_, '_>) -> Result<u64, RenderError> {
        // The sum of the rigid draws' own hashes: the scene may list the same draws in another order from frame to
        // frame, and the same set keeps its triangles and their depth map.
        let mut key = 0u64;
        let mut ambient_key = 0u64;
        if self.room.is_none() {
            self.room = room_box(assets, scene)?;
        }
        self.seen.clear();
        self.receivers.clear();
        self.actors.clear();
        self.rests.clear();
        let draws = scene.draws.len();
        self.receivers.try_reserve(draws).map_err(|_| RenderError("receiver allocation failed".into()))?;
        self.actors.try_reserve(draws).map_err(|_| RenderError("receiver allocation failed".into()))?;
        self.rests.try_reserve(draws).map_err(|_| RenderError("receiver allocation failed".into()))?;
        for draw in scene.draws.iter() {
            let actor = is_actor(assets, draw);
            let mut rest = draw.world.map(f32::to_bits);
            let receiver = if self.replaces_shadow(draw) {
                Receiver::None
            } else if !eligible(assets, draw)? {
                // A surface this room drew opaque and now blends away is the layer of the window between two times of
                // the day; a draw that was never opaque is glass or a glow, which takes no shadow.
                if blended(draw) && lit_geometry(assets, draw)? && self.tracks.contains_key(&identity(draw)) {
                    Receiver::Faded
                } else {
                    Receiver::None
                }
            } else if matches!(
                draw.shader_family,
                ShaderFamily::Skin2 | ShaderFamily::Skin3 | ShaderFamily::Skin4 | ShaderFamily::Dynamic
            ) {
                Receiver::Deforming
            } else {
                let (moved, at_rest) = self.moved(draw);
                rest = at_rest;
                // In the fixed map her rigid parts would have its coarser texels, and every time she stopped or moved
                // again the fixed map and the occlusion volume would be made again.
                if !actor && self.room.as_ref().is_some_and(|room| is_outside(assets, draw, room)) {
                    Receiver::Outside
                } else if moved || actor {
                    Receiver::Moved
                } else {
                    Receiver::Rigid
                }
            };
            self.receivers.push(receiver);
            self.actors.push(actor);
            self.rests.push(rest);
            if receiver == Receiver::Rigid
                || (receiver == Receiver::Moved && !actor && holds_occlusion(&draw.world, &rest))
            {
                let hash = caster_hash(draw, &rest);
                ambient_key = ambient_key.wrapping_add(hash);
                if receiver == Receiver::Rigid {
                    key = key.wrapping_add(hash);
                }
            }
        }
        let ambient_changed = self.ambient_key != ambient_key;
        self.ambient_key = ambient_key;
        let rigid_changed = self.key != Some(key);
        // The occlusion volume counts the moved pieces where they rest, so their rest-pose triangles are made again
        // whenever its key changed: a piece that left the scene, or arrived in it, changes it without the rigid key.
        let rest_changed = rigid_changed || ambient_changed;
        if rigid_changed {
            self.key = None;
            self.triangles.rigid.clear();
            self.triangles.rigid_spans.clear();
            self.triangles.decals.clear();
        }
        if rest_changed {
            self.triangles.resting.clear();
        }
        self.triangles.moving.clear();
        self.triangles.moved.clear();
        self.triangles.spans.clear();
        let mut inverse_view = None;
        for (((draw, &receiver), &actor), rest) in
            scene.draws.iter().zip(&self.receivers).zip(&self.actors).zip(&self.rests)
        {
            if matches!(receiver, Receiver::None | Receiver::Faded | Receiver::Outside)
                || (receiver == Receiver::Rigid && !rigid_changed)
            {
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
            if cloth != (draw.vertex_source == VertexSource::DynamicCloth) {
                return Err(error(draw, "vertex source does not match shader"));
            }
            let geometry = draw.geometry;
            let stride = geometry.stride as usize;
            let layout =
                vertex_layout(geometry.mask, stride).ok_or_else(|| error(draw, "unsupported vertex layout"))?;
            let lanes: u8 = match draw.shader_family {
                ShaderFamily::Skin2 => 2,
                ShaderFamily::Skin3 => 3,
                ShaderFamily::Skin4 => 4,
                _ => 0,
            };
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
            // A moved piece the occlusion volume counts where it last rested.
            let at_rest = receiver == Receiver::Moved && !actor && rest_changed && holds_occlusion(&draw.world, rest);
            let rest_positions = &mut self.rest_positions;
            rest_positions.clear();
            if at_rest {
                rest_positions.try_reserve(count).map_err(|_| error(draw, "vertex allocation failed"))?;
            }
            if cloth {
                // The cloth's vertices are new every frame, already in world space.
                for vertex in bytes.chunks_exact(stride) {
                    let p = [
                        word(vertex, layout.position),
                        word(vertex, layout.position + 4),
                        word(vertex, layout.position + 8),
                        1.0,
                    ];
                    if !p.iter().all(|value| value.is_finite()) {
                        return Err(error(draw, "non-finite world position"));
                    }
                    positions.push(p);
                }
            } else {
                let key = draw.geometry as *const _ as usize;
                let source = match self.sources.entry(key) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        let source = CasterSource::build(bytes, &layout, skin.then_some(usize::from(lanes)))
                            .map_err(|message| error(draw, message))?;
                        entry.insert(source)
                    }
                };
                match view_to_world {
                    Some(inverse) if skin => source.skin(palette, inverse, &mut self.columns, positions),
                    _ => source.place(&draw.world, positions),
                }
                .map_err(|message| error(draw, message))?;
                if at_rest {
                    source.place(&rest.map(f32::from_bits), rest_positions).map_err(|message| error(draw, message))?;
                }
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
            if at_rest {
                append_triangles(draw, &mut self.triangles.resting, rest_positions, indices)?;
            }
            // A piece that lies on the floor casts no shadow.
            let decal = receiver == Receiver::Rigid && positions.iter().all(|p| p[1] <= FLOOR_DECAL_TOP);
            let target = match receiver {
                Receiver::None | Receiver::Faded | Receiver::Outside => continue,
                Receiver::Deforming => &mut self.triangles.moving,
                Receiver::Moved => &mut self.triangles.moved,
                Receiver::Rigid if decal => &mut self.triangles.decals,
                Receiver::Rigid => &mut self.triangles.rigid,
            };
            let start = target.len();
            append_triangles(draw, target, positions, indices)?;
            let end = target.len();
            if end > start && !decal {
                // MAX_TRIANGLE_VERTICES keeps both within u32.
                let span = Span { moved: receiver == Receiver::Moved, actor, start: start as u32, end: end as u32 };
                if receiver == Receiver::Rigid {
                    self.triangles.rigid_spans.push(span);
                } else {
                    self.triangles.spans.push(span);
                }
            }
        }
        self.key = Some(key);
        if rigid_changed {
            self.rigid_generation += 1;
        }
        Ok(self.rigid_generation)
    }
}

/// Appends the triangles of `indices`, the index span of `draw`, with their vertices from `positions`.
fn append_triangles(
    draw: &PreparedDraw<'_, '_>,
    target: &mut Vec<[f32; 4]>,
    positions: &[[f32; 4]],
    indices: &[u8],
) -> Result<(), RenderError> {
    let max_new = match draw.primitive_type {
        4 if draw.index_count >= 3 && draw.index_count.is_multiple_of(3) => draw.index_count as usize,
        5 if draw.index_count >= 3 => {
            (draw.index_count as usize - 2).checked_mul(3).ok_or_else(|| error(draw, "triangle count overflow"))?
        }
        _ => return Err(error(draw, "invalid triangle topology")),
    };
    if target.len().checked_add(max_new).is_none_or(|len| len > MAX_TRIANGLE_VERTICES) {
        return Err(error(draw, "triangle limit exceeded"));
    }
    target.try_reserve(max_new).map_err(|_| error(draw, "triangle allocation failed"))?;
    if draw.primitive_type == 4 {
        // A triangle list: each triangle is three indices, six bytes.
        for triangle in indices.as_chunks::<6>().0 {
            let index = |at: usize| usize::from(u16::from_le_bytes([triangle[at], triangle[at + 1]]));
            let [a, b, c] = [index(0), index(2), index(4)];
            let (Some(&pa), Some(&pb), Some(&pc)) = (positions.get(a), positions.get(b), positions.get(c)) else {
                return Err(error(draw, "index outside vertex span"));
            };
            if a != b && b != c && a != c {
                target.extend_from_slice(&[pa, pb, pc]);
            }
        }
        return Ok(());
    }
    let mut strip = [0usize; 2];
    let mut n = 0usize;
    for &pair in indices.as_chunks::<2>().0 {
        let index = u16::from_le_bytes(pair) as usize;
        if index == u16::MAX as usize {
            n = 0;
            continue;
        }
        if index >= positions.len() {
            return Err(error(draw, "index outside vertex span"));
        }
        if n < 2 {
            strip[n] = index;
            n += 1;
            continue;
        }
        let triangle = if n.is_multiple_of(2) { [strip[0], strip[1], index] } else { [strip[1], strip[0], index] };
        strip = [strip[1], index];
        n += 1;
        if triangle[0] != triangle[1] && triangle[1] != triangle[2] && triangle[0] != triangle[2] {
            target.extend(triangle.map(|index| positions[index]));
        }
    }
    Ok(())
}

/// What tells a rigid draw standing at `world` apart from the others of a frame: its geometry, its index span and the
/// transform.
fn caster_hash(draw: &PreparedDraw<'_, '_>, world: &[u32; 16]) -> u64 {
    let mut hash = DefaultHasher::new();
    (draw.geometry as *const _ as usize).hash(&mut hash);
    draw.asset_index.hash(&mut hash);
    draw.geometry_index.hash(&mut hash);
    draw.first_index.hash(&mut hash);
    draw.index_count.hash(&mut hash);
    draw.vertex_count.hash(&mut hash);
    draw.primitive_type.hash(&mut hash);
    world.hash(&mut hash);
    hash.finish()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A transform the tests move a draw to: only the bits matter.
    fn at(x: f32) -> [u32; 16] {
        let mut world = [0.0; 16];
        world[12] = x;
        world.map(f32::to_bits)
    }

    #[test]
    fn a_draw_rejoins_the_rigid_set_after_its_window_and_waits_twice_as_long_after_moving_again() {
        let mut track = Track::new(at(0.0));
        assert!(!track.observe(at(0.0)), "a draw first seen is still");
        assert!(track.observe(at(1.0)), "it moved");
        for frame in 1..SETTLE_FRAMES {
            assert!(track.observe(at(1.0)), "frame {frame} of its window");
        }
        assert!(!track.observe(at(1.0)), "it rejoins after the window");
        assert_eq!(track.rest, at(1.0));
        // It had settled, so the next window is twice as long.
        assert!(track.observe(at(2.0)));
        for frame in 1..2 * SETTLE_FRAMES {
            assert!(track.observe(at(2.0)), "frame {frame} of its second window");
        }
        assert!(!track.observe(at(2.0)));
        assert_eq!(track.rest, at(2.0));
    }

    #[test]
    fn a_draw_that_keeps_moving_before_it_settles_does_not_lengthen_its_window() {
        let mut track = Track::new(at(0.0));
        for step in 1..=3 * SETTLE_FRAMES {
            assert!(track.observe(at(step as f32)));
        }
        assert_eq!(track.settle, SETTLE_FRAMES);
        // Only a draw that settled and moves again has its window doubled, up to a limit.
        let mut track = Track::new(at(0.0));
        for round in 0..8 {
            for _ in 0..=track.settle {
                track.observe(at(round as f32));
            }
            track.observe(at(round as f32 + 0.5));
        }
        assert_eq!(track.settle, MAX_SETTLE_FRAMES);
    }

    #[test]
    fn a_moved_piece_keeps_its_rest_in_the_occlusion_volume_only_within_reach() {
        let mut world = [0.0; 16];
        let rest = at(0.0);
        for (x, held) in [(0.0, true), (REACH - 1.0, true), (REACH + 1.0, false), (-3.0 * REACH, false)] {
            world[12] = x;
            assert_eq!(holds_occlusion(&world, &rest), held, "{x} units from its rest");
        }
        world[12] = 0.0;
        world[14] = REACH + 1.0;
        assert!(!holds_occlusion(&world, &rest), "the distance counts every axis");
    }

    /// A materials patch of the room gave its sky the shadows of the furniture and of the window frames.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_patched_room_keeps_its_sky_out_of_the_shadows() {
        let patched = |assets: &mut SceneAssets| {
            for asset in &mut assets.assets {
                asset.layer = openosaka_content::Origin::Mod("patch".into());
            }
        };
        crate::tests::with_prepared_scene_of(false, patched, |assets, scene| {
            let mut sky = 0;
            for draw in scene.draws.iter().filter(|draw| draw.source_transform_name.starts_with("skyCilinder")) {
                assert!(!lit_geometry(assets, draw).unwrap(), "{} receives shadows", draw.source_transform_name);
                sky += 1;
            }
            assert!(sky > 0, "the scene draws a sky");
            assert!(BuiltInShadowQuad::resolve(assets).is_some(), "her painted shadow is still found");
        });
    }

    /// Her rigid parts that keep still would join the baked rigid set, and each time she stopped or moved it would be
    /// baked again.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn osakas_parts_stay_out_of_the_rigid_set_when_she_stands_still() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            let mut cache = TriangleCache::new(assets);
            for _ in 0..=SETTLE_FRAMES {
                cache.update(assets, scene).unwrap();
            }
            let mut rigid = 0;
            let mut still = 0;
            for (index, (&actor, receiver)) in cache.actors.iter().zip(&cache.receivers).enumerate() {
                match receiver {
                    Receiver::Rigid if actor => rigid += 1,
                    Receiver::Moved if actor => {
                        assert_eq!(cache.receiver_kind(index), Receiver::Deforming.kind(), "shaded as her skin is");
                        still += 1;
                    }
                    _ => assert_eq!(cache.receiver_kind(index), receiver.kind()),
                }
            }
            assert_eq!(rigid, 0, "parts of her model in the rigid set");
            assert!(still > 0, "the scene has rigid parts of her model that stand still");
        });
    }

    /// The room's window fades out over the opaque layer under it between two times of the day. The fading layer is
    /// drawn blended, and without receiving shadows it would cover the sill's shadows with its own alpha.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_layer_fading_out_keeps_receiving_and_casts_nothing_while_glass_never_receives() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            let desk = scene.draws.iter().position(|draw| draw.mesh.name == "deskShape2003").unwrap();
            let mut cache = TriangleCache::new(assets);
            for _ in 0..=SETTLE_FRAMES {
                cache.update(assets, scene).unwrap();
            }
            assert_eq!(cache.receivers[desk], Receiver::Rigid);
            let rigid = cache.triangles.rigid.len();
            let fade = |scene: &mut PreparedScene<'_, '_>, alpha: f32| {
                let draw = &mut scene.draws.make_mut()[desk];
                draw.material_rgba[3] = alpha;
                draw.depth_write = alpha == 1.0;
                draw.pass = if alpha == 1.0 { QueuePass::Primary } else { QueuePass::Secondary };
            };
            fade(scene, 0.4);
            cache.update(assets, scene).unwrap();
            assert_eq!(cache.receivers[desk], Receiver::Faded);
            assert_eq!(Receiver::Faded.kind(), Receiver::Rigid.kind(), "the shader treats it as a rigid receiver");
            assert!(cache.triangles.rigid.len() < rigid, "a fading layer casts nothing");
            fade(scene, 1.0);
            cache.update(assets, scene).unwrap();
            assert_eq!(cache.receivers[desk], Receiver::Rigid);
            // A draw that was never opaque is glass or a glow.
            let mut fresh = TriangleCache::new(assets);
            fade(scene, 0.4);
            fresh.update(assets, scene).unwrap();
            assert_eq!(fresh.receivers[desk], Receiver::None);
        });
    }

    /// The pan and the ladle rest far under the floor while Osaka is out of the room with them, and the occlusion of the
    /// whole room went away: its volume had stretched to hold them.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_piece_that_rests_away_from_the_room_is_no_caster_until_it_is_back() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            let table = scene.draws.iter().position(|draw| draw.mesh.name == "kotatsuBodyShape").unwrap();
            let mut cache = TriangleCache::new(assets);
            let mut settle = |scene: &PreparedScene<'_, '_>| {
                for _ in 0..=2 * SETTLE_FRAMES {
                    cache.update(assets, scene).unwrap();
                }
                let triangles = &cache.triangles;
                let lists = [&triangles.rigid, &triangles.decals, &triangles.resting, &triangles.moved];
                let lowest = lists.into_iter().flatten().fold(f32::MAX, |low, vertex| low.min(vertex[1]));
                (cache.receivers[table], cache.ambient_key(), lowest)
            };
            let (receiver, home, floor) = settle(scene);
            assert_eq!(receiver, Receiver::Rigid);
            // Where the clip of the two leaves them.
            let world = scene.draws[table].world;
            scene.draws.make_mut()[table].world[13] -= 1950.0;
            scene.draws.make_mut()[table].world[14] -= 1700.0;
            let (receiver, away, lowest) = settle(scene);
            assert_eq!(receiver, Receiver::Outside);
            assert_eq!(Receiver::Outside.kind(), Receiver::Rigid.kind(), "the shader treats it as a rigid receiver");
            assert_ne!(away, home, "the volume no longer counts it in the room");
            assert_eq!(lowest, floor, "nothing below the room is a caster");
            scene.draws.make_mut()[table].world = world;
            assert_eq!(settle(scene), (Receiver::Rigid, home, floor));
        });
    }

    /// A rug lies on the floor and casts no shadow, and a piece an action moves keeps the occlusion around it where it
    /// rested, without the occlusion volume being baked again for each frame of the motion.
    #[test]
    #[ignore = "needs imported content (OPENOSAKA_CONTENT)"]
    fn a_rug_casts_no_shadow_and_a_moved_piece_keeps_its_occlusion_where_it_rested() {
        crate::tests::with_prepared_scene(false, |assets, scene| {
            // The game stands its items one unit above the model's floor: the rug is a decal there as well.
            let rug = scene.draws.iter().position(|draw| draw.mesh.name == "kotatsuShape").unwrap();
            scene.draws.make_mut()[rug].world[13] += 1.0;
            let mut cache = TriangleCache::new(assets);
            for _ in 0..=SETTLE_FRAMES {
                cache.update(assets, scene).unwrap();
            }
            assert!(matches!(cache.receivers[rug], Receiver::Rigid));
            assert!(cache.triangles.decals.len() > 6, "the floor and the rug lie on the floor");
            assert!(
                cache.triangles.decals.iter().any(|vertex| (vertex[1] - 1.1427).abs() < 1e-3),
                "the rug is a decal"
            );
            assert!(cache.triangles.decals.iter().all(|vertex| vertex[1] <= FLOOR_DECAL_TOP));
            let counted = |cache: &TriangleCache| {
                cache.triangles.rigid.len() + cache.triangles.decals.len() + cache.triangles.resting.len()
            };
            let (key, before) = (cache.ambient_key(), counted(&cache));
            let desk = scene.draws.iter().position(|draw| draw.mesh.name == "deskShape2003").unwrap();
            for _ in 0..3 {
                scene.draws.make_mut()[desk].world[12] += 5.0;
                cache.update(assets, scene).unwrap();
                assert_eq!(cache.receivers[desk], Receiver::Moved);
                assert_eq!(cache.ambient_key(), key, "the occlusion volume is not baked again while it moves");
                assert_eq!(counted(&cache), before, "the occlusion volume still counts the desk");
            }
            assert!(!cache.triangles.resting.is_empty());
            for _ in 0..=SETTLE_FRAMES {
                cache.update(assets, scene).unwrap();
            }
            assert_ne!(cache.ambient_key(), key, "where the desk settles, the volume counts it");
            assert!(cache.triangles.resting.is_empty());
            // Carried far from where it rested, it leaves the volume until it settles again.
            let settled = cache.ambient_key();
            scene.draws.make_mut()[desk].world[12] += 2.0 * REACH;
            cache.update(assets, scene).unwrap();
            assert_ne!(cache.ambient_key(), settled, "a piece that left its rest darkens nothing there");
            assert!(cache.triangles.resting.is_empty());
        });
    }
}
