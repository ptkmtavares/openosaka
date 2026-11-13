#![expect(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    reason = "bit-exact source arithmetic: keep the original form"
)]
use openosaka_core::math::{self, Mat4, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

use crate::SceneError;
#[cfg(feature = "modern-physics")]
use modern_cloth::ModernCloth;
use openosaka_content::{GeometryDef, MaterialDef, physics::ClothProfile};

#[cfg(feature = "modern-physics")]
mod modern_cloth;
mod source_cloth;

pub(crate) const HAIR_ANCHORS: [usize; 7] = [0, 3, 6, 8, 10, 12, 14];
pub(crate) const HAIR_TOPOLOGY: [(usize, usize); 9] =
    [(0, 1), (1, 2), (3, 4), (4, 5), (6, 7), (8, 9), (10, 11), (12, 13), (14, 15)];
/// The first `HAIR_TOPOLOGY` pair of the back hair (the strands behind the head), which hangs by its weight at rest.
#[cfg(feature = "modern-physics")]
pub(crate) const HAIR_BACK_FIRST: usize = 4;
/// The guide pairs that are the two ends of a strand of two segments (the modern hair resists bending there).
#[cfg(feature = "modern-physics")]
pub(crate) const HAIR_BENDS: [(usize, usize); 2] = [(0, 2), (3, 5)];
const HAIR_DAMPING: f32 = 0.4;
/// Integration steps of the hair per simulation tick; each is followed by a constraint pass, and the shared force is
/// spread over them.
pub(crate) const HAIR_SUBSTEPS: u32 = 5;
/// Shared secondary-force words (`00520438..440`), initialized by `00473de0`
/// and restored only after the engine-pass queue flush (`004715a6`).
pub const DEFAULT_FORCE: Vec3 = [0.0, f32::from_bits(0xbf51_1111), 0.0];
const NORMAL_EPSILON: f32 = f32::from_bits(0x2880_0000);
/// Material type code of the type-6 cloth: `TYPE6_STRIDE`-byte vertices with two bone lanes.
pub(crate) const CLOTH_TYPE6: u32 = 6;
/// Material type code of the type-7 cloth: `TYPE7_STRIDE`-byte vertices with three bone lanes.
pub(crate) const CLOTH_TYPE7: u32 = 7;
const TYPE6_STRIDE: usize = 56;
const TYPE7_STRIDE: usize = 60;
/// Bone lanes (weight and bone-selector pairs) per vertex of a type-6 cloth.
const TYPE6_LANES: usize = 2;
/// Bone lanes (weight and bone-selector pairs) per vertex of a type-7 cloth.
const TYPE7_LANES: usize = 3;
/// Index of the first normal float in a cloth source vertex, after the three position floats.
const NORMAL_FIELD: usize = 3;
/// Index of the first bone weight float in a cloth source vertex, after the position and normal floats.
const WEIGHT_FIELD: usize = 6;
/// Byte offset of the normal in a cloth source vertex (`NORMAL_FIELD` floats of 4 bytes).
const NORMAL_OFFSET: usize = 12;
/// Offset basis of the 64-bit FNV-1a hash.
pub(crate) const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// Prime of the 64-bit FNV-1a hash.
pub(crate) const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// Rest length at or below which a constraint pair is a seam: its two points are welded together. Also how close two
/// vertices must sit for the links of a cloth without `groups` to weld them ([`derived_pairs`]).
const SEAM_REST_LENGTH: f32 = 0.01;
/// Units of a body's step in one update that the cloth follows by itself (its links drag the loose points behind the pins):
/// a baseline point that steps this far in one update is a pop of the authoritative body (the original's rule) and a glide of a
/// presented one (the loose points are carried with the body, [`DynamicCloth::carry_with_body`]).
const FOLLOWED_STEP: f32 = 3.0;
/// [`FOLLOWED_STEP`] squared.
const SOURCE_RESET_SQUARED: f32 = FOLLOWED_STEP * FOLLOWED_STEP;
/// Scale of the force a leg helper's normalized axis writes into the shared secondary force: X and Z are the axis
/// components times it, Y is minus it.
const LEG_FORCE_SCALE: f32 = f32::from_bits(0x3e8b_60b6);
const TYPE7_SUBSTEPS: u32 = 5;
const TYPE7_FRAME_MS: f32 = f32::from_bits(0x4185_5555);
pub(crate) const BONE_INDEX_RECIPROCAL: f32 = f32::from_bits(0x3eaa_aaab);

#[derive(Clone, Copy)]
struct ClothPair {
    a: usize,
    b: usize,
    weight: f32,
    rest_length: f32,
    /// A seam weld derived from the mesh (`derived_pairs`): the two ends are one point of the body, so the link rests at zero
    /// length whatever the scale of the world and `copy_short_seams` always copies `b` into `a`. Never set on the source's own
    /// links (`groups`), which keep the original's rule (a rest length at most `SEAM_REST_LENGTH` at the seed).
    welded: bool,
}

/// Persistent selected-rig hair solver state.
///
/// `initial_fk` must be the source-generated global translations for the named
/// 16 HGM hair transforms; `rest_local` must be their source HGM local
/// translations. Captured solver points are not valid constructor inputs.
pub struct Hair {
    points: [Vec3; 16],
    previous: [Vec3; 16],
    rest_local: [Vec3; 16],
    pairs: [ClothPair; 9],
    /// Rest distance of the ends of each two-segment strand ([`HAIR_BENDS`]): what the modern hair's bend links hold.
    #[cfg(feature = "modern-physics")]
    chords: [f32; 2],
}

impl Hair {
    /// Seeds hair current/previous points and derives all nine source rest lengths.
    pub fn new(initial_fk: [Vec3; 16], rest_local: [Vec3; 16]) -> Result<Self, SceneError> {
        if initial_fk.iter().flatten().any(|value| !value.is_finite())
            || rest_local.iter().flatten().any(|value| !value.is_finite())
        {
            return Err(SceneError("hair constructor requires finite source FK and HGM rest translations".into()));
        }
        let pairs = core::array::from_fn(|index| {
            let (a, b) = HAIR_TOPOLOGY[index];
            ClothPair { a, b, weight: 0.5, rest_length: length_xyz(sub3(initial_fk[a], initial_fk[b])), welded: false }
        });
        Ok(Self {
            points: initial_fk,
            previous: initial_fk,
            rest_local,
            pairs,
            #[cfg(feature = "modern-physics")]
            chords: HAIR_BENDS.map(|(a, c)| length_xyz(sub3(initial_fk[a], initial_fk[c]))),
        })
    }

    /// Current source solver points in the fixed HGM hair-node order.
    pub fn points(&self) -> &[Vec3; 16] {
        &self.points
    }

    /// Previous integration points; pair constraints do not rewrite this buffer.
    pub fn previous_points(&self) -> &[Vec3; 16] {
        &self.previous
    }

    /// Resets the seven anchored nodes, then performs one source integration stage.
    ///
    /// Pair corrections remain a separate call because the source caller performs
    /// them after every integration stage.
    pub fn integrate_step(&mut self, anchors: [Vec3; 7], force: Vec3) {
        for (slot, index) in HAIR_ANCHORS.into_iter().enumerate() {
            self.points[index] = anchors[slot];
        }
        integrate_points(&mut self.points, &mut self.previous, HAIR_DAMPING, force, HAIR_SUBSTEPS);
    }

    /// Applies the nine source distance constraints in their serialized order.
    pub fn constrain_pairs(&mut self) {
        apply_pair_constraints(&mut self.points, &self.pairs);
    }

    /// Rest lengths of the nine guide pairs in `HAIR_TOPOLOGY` order (what the modern solver keeps its rods at).
    #[cfg(feature = "modern-physics")]
    pub(crate) fn rest_lengths(&self) -> [f32; 9] {
        core::array::from_fn(|index| self.pairs[index].rest_length)
    }

    /// Rest distance between the ends of each strand of two segments (`HAIR_BENDS` order).
    #[cfg(feature = "modern-physics")]
    pub(crate) fn rest_chords(&self) -> [f32; 2] {
        self.chords
    }

    /// Current and previous points for the modern solver, which integrates and constrains them itself.
    #[cfg(feature = "modern-physics")]
    pub(crate) fn state_mut(&mut self) -> (&mut [Vec3; 16], &mut [Vec3; 16]) {
        (&mut self.points, &mut self.previous)
    }

    /// Builds the source nine local matrices for a candidate guide configuration.
    pub fn overrides_at(&self, points: &[Vec3; 16], head_world: &Mat4) -> Result<[Mat4; 9], SceneError> {
        const OVERRIDES: [(usize, usize); 9] =
            [(0, 1), (1, 2), (3, 4), (4, 5), (6, 7), (8, 9), (10, 11), (12, 13), (14, 15)];
        let head_inverse = math::inverse(head_world)?;
        Ok(core::array::from_fn(|slot| {
            let (a_index, b_index) = OVERRIDES[slot];
            let world_direction = sub3(points[b_index], points[a_index]);
            let local_direction = if a_index == 1 {
                math::transform_normal(math::normalize(world_direction, NORMAL_EPSILON), &head_inverse)
            } else {
                math::normalize(math::transform_normal(world_direction, &head_inverse), NORMAL_EPSILON)
            };
            let rest_index = if a_index == 1 || a_index == 4 { a_index } else { b_index };
            let source_rest_direction = math::normalize(self.rest_local[rest_index], NORMAL_EPSILON);
            math::quat_matrix(source_rest_direction, local_direction, self.rest_local[a_index])
        }))
    }
}

/// Source-generated HGM globals consumed by the six selected type7 helpers.
#[derive(Clone, Copy)]
pub struct ColliderParents {
    /// Global matrix of the `koshi` (hip) node.
    pub koshi: Mat4,
    /// Global matrix of the `leg_l1` (left upper leg) node.
    pub leg_l1: Mat4,
    /// Global matrix of the `leg_r1` (right upper leg) node.
    pub leg_r1: Mat4,
}

/// Per-update values that must come from the generated rig and renderer clock.
pub struct ClothFrame<'a> {
    /// Generated type7 palette matrices in the material's bone-handle order.
    pub palettes: &'a [Mat4],
    /// Source-generated parent globals for code-created collision helpers.
    pub parents: ColliderParents,
    /// Original renderer elapsed milliseconds, stored as float32.
    pub elapsed_ms: f32,
}

/// How the body of one cloth update (the presented pose the palettes come from) relates to the authoritative pose of the
/// simulation, as the presentation layer reports it with the pose. The cloth reads only the presented palettes and this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyEvent {
    /// The presented body is the authoritative one bit for bit: nothing is smoothed, or the presentation just cut to the
    /// simulation (a reset), or its glide has caught up. A vertex of the garment that steps 3 units in one update is a pop
    /// of the body itself: the garment is re-seeded on it.
    Authoritative,
    /// The presentation carries the body from where it was to the authoritative pose: the presented body is continuous
    /// however fast it moves, so a step of 3+ units is a glide, not a pop. The loose points travel with the pinned ones by
    /// what the step exceeds what the cloth follows by itself (3 units), keeping their speed; only a relocation of the body
    /// (20 units in one update) re-seeds the dress on it.
    Glide,
}

/// Result of one actual type7 update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClothUpdate {
    /// True when the garment was re-seeded on the body: a baseline point stepped 3 units (the original's threshold, squared 9)
    /// with the authoritative pose, or 20 units with a presentation that glides the body ([`BodyEvent`]).
    pub reset: bool,
    /// Number of source temporal stages executed; zero on cold seed and reset.
    pub temporal_stage_count: usize,
}

#[derive(Clone, Copy)]
struct SourceVertex {
    position: Vec3,
    normal: Vec3,
    /// Only the first `lanes` weights/bones are source data (type6: 2, type7: 3).
    weights: [f32; 3],
    bones: [usize; 3],
    lanes: usize,
    dynamic_weight: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct Collider {
    kind: u32,
    scalars: [f32; 3],
    vectors: [Vec3; 4],
}

/// Immutable complete cloth output retained by a prepared source frame.
#[derive(Clone)]
pub struct PreparedCloth {
    output_vertices: Arc<Vec<u8>>,
}

impl PreparedCloth {
    /// Deformed vertex bytes of the garment, in its source vertex layout.
    pub fn output_vertices(&self) -> &[u8] {
        self.output_vertices.as_slice()
    }
}

#[cfg(feature = "modern-visuals")]
impl PreparedCloth {
    /// Whether `blend_into` can mix `self` with `to`: equal sizes, whole f32 words.
    #[expect(clippy::manual_is_multiple_of, reason = "bit-exact source arithmetic: keep the original form")]
    pub(crate) fn blendable(&self, to: &Self) -> bool {
        let len = self.output_vertices.len();
        len == to.output_vertices.len() && len % 4 == 0
    }

    /// Whether `self` and `other` are the very same shared output buffer (a scene's `cloth` is its first `cloths` entry).
    pub(crate) fn same_output(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.output_vertices, &other.output_vertices)
    }

    /// Writes into `out` the vertices `t` of the way from `self` to `to`: every 4-byte word that differs is mixed as
    /// an f32 (only positions and normals change between two outputs of one garment), every equal word is kept
    /// exactly. Requires `blendable`. Reuses `out`'s buffer unless it is shared.
    pub(crate) fn blend_into(&self, to: &Self, t: f32, out: &mut Self) {
        let (a, b) = (self.output_vertices.as_slice(), to.output_vertices.as_slice());
        if Arc::get_mut(&mut out.output_vertices).is_none() {
            out.output_vertices = Arc::new(Vec::with_capacity(b.len()));
        }
        let mixed = Arc::make_mut(&mut out.output_vertices);
        mixed.resize(b.len(), 0);
        // The exponent bits of an f32: all set for an infinity or a NaN.
        const F32_EXPONENT: u32 = 0x7F80_0000;
        // Per word, compared as bits and selected without a branch, so that the loop vectorises (the same bits as a
        // branch per word, five times faster): equal and non-finite words pass through, the others are mixed.
        let (a, _) = a.as_chunks::<4>();
        let (b, _) = b.as_chunks::<4>();
        let (words, _) = mixed.as_chunks_mut::<4>();
        let keep = 1.0 - t;
        for ((word, x), y) in words.iter_mut().zip(a).zip(b) {
            let (bits_x, bits_y) = (u32::from_le_bytes(*x), u32::from_le_bytes(*y));
            let mixed_bits = (f32::from_bits(bits_x) * keep + f32::from_bits(bits_y) * t).to_bits();
            let finite = (bits_x & F32_EXPONENT != F32_EXPONENT) & (bits_y & F32_EXPONENT != F32_EXPONENT);
            let bits = if (bits_x == bits_y) | !finite { bits_y } else { mixed_bits };
            *word = bits.to_le_bytes();
        }
    }
}

/// Stateful type6/type7 CPU deformation for one parsed source HGM geometry/material pair.
///
/// Construct this only for a selected, present dynamic garment. Optional clothing
/// absence is represented by the caller not constructing or updating this solver.
pub struct DynamicCloth {
    vertices: Vec<SourceVertex>,
    pairs: Vec<ClothPair>,
    dynamic_bone: usize,
    stride: usize,
    lanes: usize,
    points: Vec<Vec3>,
    previous: Vec<Vec3>,
    current_baseline: Vec<Vec3>,
    previous_baseline: Vec<Vec3>,
    output_vertices: Arc<Vec<u8>>,
    previous_colliders: Option<[Collider; 6]>,
    initialized: bool,
    /// `dynamic_weight > 0`: the only points a contact may move (pins never move).
    loose: Vec<bool>,
    /// The state only the modern dress keeps (`secondary_physics`); the original dress never reads it.
    #[cfg(feature = "modern-physics")]
    modern: ModernCloth,
    /// The palette of the dynamic bone at the last update: with `previous_baseline`, where the body carried every point rigidly
    /// then ([`DynamicCloth::carry_with_body`]). Left out of `state_digest`: only a glide reads it, and its effect is in the points.
    previous_dynamic: Mat4,
}

/// What an update of a garment is, once the shared skeleton has decided ([`DynamicCloth::update_with`]).
enum Stage<'a> {
    /// A cold seed or a reset: the garment stands on the body (the modern dress settles it against the collider world).
    Settle,
    /// The temporal stages of the update.
    Advance {
        /// How many stages to run.
        steps: usize,
        /// The colliders of the update before.
        previous: &'a [Collider; 6],
    },
}

impl DynamicCloth {
    /// Builds the type6 (56-byte, 2-lane) or type7 (60-byte, 3-lane) cloth from its source rows and the material's
    /// cloth groups (`ClothDef::groups`, the source descriptor: `groups[g]` lists the link targets of point `g`).
    ///
    /// The groups define per-point constraint links; all constraints and dynamic weights are then derived from
    /// source records.
    pub fn new(geometry: &GeometryDef, material: &MaterialDef, profile: &ClothProfile) -> Result<Self, SceneError> {
        #[cfg(not(feature = "modern-physics"))]
        let _ = profile;
        let (stride, lanes) = match material.source_type {
            CLOTH_TYPE6 => (TYPE6_STRIDE, TYPE6_LANES),
            CLOTH_TYPE7 => (TYPE7_STRIDE, TYPE7_LANES),
            other => {
                return Err(SceneError(format!(
                    "{}/{}: expected type6 or type7 material, found type{other}",
                    geometry.name, material.name
                )));
            }
        };
        let cloth = material.cloth.as_ref().ok_or_else(|| {
            SceneError(format!(
                "{}/{}: type{} material has no cloth groups",
                geometry.name, material.name, material.source_type
            ))
        })?;
        let dynamic_bone =
            material.bone_names.iter().position(|name| *name == cloth.dynamics_bone).ok_or_else(|| {
                SceneError(format!(
                    "{}/{}: type{} material has no {} handle",
                    geometry.name, material.name, material.source_type, cloth.dynamics_bone
                ))
            })?;
        if geometry.stride as usize != stride {
            return Err(SceneError(format!(
                "{}/{}: type{} source geometry must have {stride}-byte vertices, found {}",
                material.name, geometry.name, material.source_type, geometry.stride
            )));
        }
        let vertex_bytes = geometry.selected_vertices();
        let count = usize::try_from(geometry.vertex_count).map_err(|_| {
            SceneError(format!("{}/{}: vertex count does not fit this target", material.name, geometry.name))
        })?;
        if count == 0 || vertex_bytes.len() != count * stride {
            return Err(SceneError(format!(
                "{}/{}: type{} vertex span has {} bytes for {count} {stride}-byte vertices",
                material.name,
                geometry.name,
                material.source_type,
                vertex_bytes.len()
            )));
        }

        let mut vertices = Vec::with_capacity(count);
        for (vertex_index, bytes) in vertex_bytes.chunks_exact(stride).enumerate() {
            let field = |index: usize| {
                let at = index * 4;
                f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            };
            // Weights follow the 6 position/normal fields; selectors follow the weights (type6: 24/28 then 32/36).
            let weights = core::array::from_fn(|lane| if lane < lanes { field(WEIGHT_FIELD + lane) } else { 0.0 });
            let mut bones = [0; 3];
            for lane in 0..lanes {
                let encoded = field(WEIGHT_FIELD + lanes + lane);
                let selector = encoded * BONE_INDEX_RECIPROCAL;
                if !selector.is_finite() || selector < 0.0 || selector.trunc() >= material.bone_names.len() as f32 {
                    return Err(SceneError(format!(
                        "{}/{} vertex {vertex_index}: invalid source type{} bone selector {encoded}",
                        material.name, geometry.name, material.source_type
                    )));
                }
                bones[lane] = selector.trunc() as usize;
            }
            let vertex = SourceVertex {
                position: [field(0), field(1), field(2)],
                normal: [field(NORMAL_FIELD), field(NORMAL_FIELD + 1), field(NORMAL_FIELD + 2)],
                weights,
                bones,
                lanes,
                dynamic_weight: (0..lanes).find(|lane| bones[*lane] == dynamic_bone).map_or(0.0, |lane| weights[lane]),
            };
            if vertex
                .position
                .iter()
                .chain(&vertex.normal)
                .chain(&vertex.weights[..lanes])
                .any(|value| !value.is_finite())
            {
                return Err(SceneError(format!(
                    "{}/{} vertex {vertex_index}: non-finite source type{} position, normal, or weight",
                    material.name, geometry.name, material.source_type
                )));
            }
            vertices.push(vertex);
        }

        let pairs = if cloth.groups.is_empty() {
            derived_pairs(geometry, material, &vertices)?
        } else {
            let mut pairs = Vec::with_capacity(cloth.groups.iter().map(Vec::len).sum());
            for (group, targets) in cloth.groups.iter().enumerate() {
                for &target in targets {
                    let target = target as usize;
                    if group >= count || target >= count {
                        return Err(SceneError(format!(
                            "{}/{}: type{} cloth link ({group},{target}) exceeds {count} source vertices",
                            material.name, geometry.name, material.source_type
                        )));
                    }
                    pairs.push(ClothPair { a: group, b: target, weight: 0.5, rest_length: 0.0, welded: false });
                }
            }
            if cloth.groups.len() != count || pairs.is_empty() {
                return Err(SceneError(format!(
                    "{}/{}: type{} cloth has {} groups and {} links for {count} vertices",
                    material.name,
                    geometry.name,
                    material.source_type,
                    cloth.groups.len(),
                    pairs.len()
                )));
            }
            pairs
        };

        let output_vertices = Arc::new(vertex_bytes.to_vec());
        let loose = vertices.iter().map(|vertex| vertex.dynamic_weight > 0.0).collect();
        #[cfg(feature = "modern-physics")]
        let modern = ModernCloth::new(&vertices, &pairs, profile);
        Ok(Self {
            points: vec![[0.0; 3]; count],
            previous: vec![[0.0; 3]; count],
            current_baseline: vec![[0.0; 3]; count],
            previous_baseline: vec![[0.0; 3]; count],
            vertices,
            pairs,
            dynamic_bone,
            stride,
            lanes,
            output_vertices,
            previous_colliders: None,
            previous_dynamic: math::identity(),
            initialized: false,
            loose,
            #[cfg(feature = "modern-physics")]
            modern,
        })
    }

    /// Updates source-skinned baseline, persistent solver points, colliders and all output rows.
    pub fn update(&mut self, frame: ClothFrame<'_>, force: &mut Vec3) -> Result<ClothUpdate, SceneError> {
        let mut produced_force = *force;
        let colliders = source_colliders(frame.parents, &mut produced_force, [true; 2]);
        let outcome = self.update_source(frame, BodyEvent::Authoritative, produced_force, &colliders, true)?;
        *force = produced_force;
        Ok(outcome)
    }

    /// Generates cold presented output without temporal integration or collider history.
    /// The first actual update still follows the source cold-seed path.
    pub fn initialize(&mut self, palettes: &[Mat4]) -> Result<(), SceneError> {
        self.validate_palettes(palettes)?;
        for (index, vertex) in self.vertices.iter().enumerate() {
            self.current_baseline[index] = skinned_position(vertex, palettes, self.dynamic_bone, true);
        }
        self.seed_points(palettes);
        let output = Arc::make_mut(&mut self.output_vertices);
        for (index, vertex) in self.vertices.iter().enumerate() {
            write_vertex_vector(output, index * self.stride, self.points[index]);
            write_vertex_vector(output, index * self.stride + NORMAL_OFFSET, skinned_normal(vertex, palettes));
        }
        self.initialized = false;
        self.previous_colliders = None;
        Ok(())
    }

    fn seed_points(&mut self, palettes: &[Mat4]) {
        for (index, vertex) in self.vertices.iter().enumerate() {
            self.points[index] = skinned_position(vertex, palettes, self.dynamic_bone, false);
        }
        for pair in &mut self.pairs {
            pair.rest_length =
                if pair.welded { 0.0 } else { length_xyz(sub3(self.points[pair.a], self.points[pair.b])) };
        }
        #[cfg(feature = "modern-physics")]
        self.modern.seeded(&self.pairs);
        self.previous.copy_from_slice(&self.points);
        self.previous_baseline.copy_from_slice(&self.current_baseline);
    }

    fn validate_palettes(&self, palettes: &[Mat4]) -> Result<(), SceneError> {
        if self.dynamic_bone >= palettes.len() {
            return Err(SceneError(format!(
                "type7 palette has {} matrices but DynamicsBone requires slot {}",
                palettes.len(),
                self.dynamic_bone
            )));
        }
        for vertex in &self.vertices {
            for &bone in &vertex.bones[..vertex.lanes] {
                if bone >= palettes.len() {
                    return Err(SceneError(format!(
                        "cloth palette has {} matrices but source vertex selects bone {bone}",
                        palettes.len()
                    )));
                }
            }
        }
        Ok(())
    }

    /// Moves every loose point (and its previous position, so its velocity is kept) as the body moved where it carries that point
    /// rigidly from the last update to this one (its skinning with the `dynamic` palette now against the one kept then): a glided
    /// body that turns, lies down or sits takes the garment along, rotation included, and the garment keeps its own shape (no
    /// re-seed). A translation of all points by the pins' mean step cannot follow a turn and leaves the skirt off the hips.
    fn carry_with_body(&mut self, dynamic: &Mat4) {
        for (index, vertex) in self.vertices.iter().enumerate().filter(|(_, vertex)| vertex.dynamic_weight > 0.0) {
            let swung = sub3(
                math::transform_position(vertex.position, dynamic),
                math::transform_position(vertex.position, &self.previous_dynamic),
            );
            let moved = add3(
                sub3(self.current_baseline[index], self.previous_baseline[index]),
                scale3(swung, vertex.dynamic_weight),
            );
            self.points[index] = add3(self.points[index], moved);
            self.previous[index] = add3(self.previous[index], moved);
        }
    }

    /// One update of a garment, whichever dress it is: skins the baseline of the presented palettes, decides what the update is
    /// from that baseline and what the presentation says of the body (`body`), lets `behave` do what only the dress knows
    /// ([`Stage`]) and finishes: the seams are closed, the pins stand on the baseline, the shown output is written (`emit ==
    /// false` leaves the shown bytes, and their `Arc`, untouched, the state being complete) and the history of the update is
    /// kept. The cloth never sees the authoritative pose of a presentation that differs from it; [`BodyEvent`] says how the
    /// two relate.
    fn update_with(
        &mut self,
        frame: &ClothFrame<'_>,
        body: BodyEvent,
        colliders: &[Collider; 6],
        emit: bool,
        behave: impl FnOnce(&mut Self, Stage<'_>),
    ) -> Result<ClothUpdate, SceneError> {
        if !frame.elapsed_ms.is_finite() {
            return Err(SceneError("type7 elapsed milliseconds must be finite".into()));
        }
        self.validate_palettes(frame.palettes)?;

        for (index, vertex) in self.vertices.iter().enumerate() {
            self.current_baseline[index] = skinned_position(vertex, frame.palettes, self.dynamic_bone, true);
        }

        let mut outcome = ClothUpdate { reset: false, temporal_stage_count: 0 };
        if !self.initialized {
            self.seed_points(frame.palettes);
            behave(self, Stage::Settle);
            self.previous_colliders = Some(*colliders);
            self.initialized = true;
        } else {
            let stepped = baseline_reset(&self.previous_baseline, &self.current_baseline);
            // A body the presentation glides is continuous: whatever it does in one update it has not popped. The cloth follows
            // [`FOLLOWED_STEP`] of a step by itself; a faster glide carries the loose points with the body (each with its own rigid
            // target, keeping its velocity and the garment's shape). Only a relocation of the presented body re-seeds the dress on
            // it. A body that is the authoritative pose pops with the simulation: its step is a reset.
            let glide = body == BodyEvent::Glide;
            let relocated = glide
                && stepped
                && baseline_stepped(&self.previous_baseline, &self.current_baseline, RELOCATION_SQUARED);
            outcome.reset = stepped && (!glide || relocated);
            if outcome.reset {
                for (index, vertex) in self.vertices.iter().enumerate() {
                    let dynamic = math::transform_position(vertex.position, &frame.palettes[self.dynamic_bone]);
                    self.points[index] = add3(self.current_baseline[index], scale3(dynamic, vertex.dynamic_weight));
                }
                behave(self, Stage::Settle);
            } else {
                if glide && stepped {
                    self.carry_with_body(&frame.palettes[self.dynamic_bone]);
                }
                let steps = type7_stage_count(frame.elapsed_ms);
                outcome.temporal_stage_count = steps;
                let Some(previous) = self.previous_colliders else {
                    return Err(SceneError("type7 cloth lost its prior source collider state".into()));
                };
                behave(self, Stage::Advance { steps, previous: &previous });
            }
        }

        copy_short_seams(&mut self.points, &self.pairs);
        for (index, vertex) in self.vertices.iter().enumerate() {
            if vertex.dynamic_weight == 0.0 {
                self.points[index] = self.current_baseline[index];
            }
        }
        if emit {
            let output_vertices = Arc::make_mut(&mut self.output_vertices);
            for (index, vertex) in self.vertices.iter().enumerate() {
                let normal = skinned_normal(vertex, frame.palettes);
                write_vertex_vector(output_vertices, index * self.stride, self.points[index]);
                write_vertex_vector(output_vertices, index * self.stride + NORMAL_OFFSET, normal);
            }
        }
        self.previous_baseline.copy_from_slice(&self.current_baseline);
        self.previous_colliders = Some(*colliders);
        self.previous_dynamic = frame.palettes[self.dynamic_bone];
        Ok(outcome)
    }

    /// Shares the current output vertices as an immutable [`PreparedCloth`] (no copy).
    pub fn prepared_output(&self) -> PreparedCloth {
        PreparedCloth { output_vertices: Arc::clone(&self.output_vertices) }
    }

    /// Current generated cloth solver points, for source-comparand assertions.
    pub fn current_points(&self) -> &[Vec3] {
        &self.points
    }

    /// Previous integration points; reset updates intentionally leave these unchanged.
    pub fn previous_points(&self) -> &[Vec3] {
        &self.previous
    }

    /// Per solver point: `true` for a loose point (`dynamic_weight > 0`), `false` for a pin.
    pub fn loose(&self) -> &[bool] {
        &self.loose
    }

    /// The links of the garment: the two points and the rest length of each (derived at the cold seed; a weld rests at zero).
    pub fn links(&self) -> impl Iterator<Item = (usize, usize, f32)> + '_ {
        self.pairs.iter().map(|pair| (pair.a, pair.b, pair.rest_length))
    }

    /// Where the body carries every point rigidly in the last update: the source skinning of the baseline with the dynamic bone's
    /// palette from `palettes` (the material's palettes of that update). A pinned point is at its baseline. The reference the
    /// silhouette tether of the modern dress keeps its points near, and the one a tool measures how far the skirt has gone from.
    pub fn carried_points(&self, palettes: &[Mat4]) -> Vec<Vec3> {
        let dynamic = &palettes[self.dynamic_bone];
        self.vertices
            .iter()
            .zip(&self.current_baseline)
            .map(|(vertex, baseline)| {
                add3(*baseline, scale3(math::transform_position(vertex.position, dynamic), vertex.dynamic_weight))
            })
            .collect()
    }

    /// The links the solver holds as undirected point pairs, smaller index first (tests compare the source's groups with the
    /// derived ones).
    #[cfg(test)]
    pub(crate) fn undirected_links(&self) -> std::collections::BTreeSet<(usize, usize)> {
        self.pairs.iter().map(|pair| (pair.a.min(pair.b), pair.a.max(pair.b))).collect()
    }

    /// Complete generated 60-byte-per-vertex source buffer.
    pub fn output_vertices(&self) -> &[u8] {
        self.output_vertices.as_slice()
    }

    /// FNV-1a over every solver word and hidden history except the emitted output bytes (determinism receipts).
    pub fn state_digest(&self) -> u64 {
        let mut hash = FNV_OFFSET_BASIS;
        let mut feed = |word: u32| {
            for byte in word.to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
            }
        };
        feed(u32::from(self.initialized));
        for buffer in [&self.points, &self.previous, &self.current_baseline, &self.previous_baseline] {
            buffer.iter().flatten().for_each(|value| feed(value.to_bits()));
        }
        for collider in self.previous_colliders.iter().flatten() {
            feed(collider.kind);
            collider.scalars.iter().for_each(|value| feed(value.to_bits()));
            collider.vectors.iter().flatten().for_each(|value| feed(value.to_bits()));
        }
        hash
    }
}

fn integrate_points(points: &mut [Vec3], previous: &mut [Vec3], damping: f32, force: Vec3, substeps: u32) {
    for (point, previous_point) in points.iter_mut().zip(previous) {
        let current = *point;
        let old = *previous_point;
        for axis in 0..3 {
            let delta = current[axis] - old[axis];
            let damped = delta * damping;
            let acceleration = force[axis] / substeps as f32;
            let velocity = damped + acceleration;
            point[axis] = current[axis] + velocity;
        }
        *previous_point = current;
    }
}

fn apply_pair_constraints(points: &mut [Vec3], pairs: &[ClothPair]) {
    for pair in pairs {
        let delta = sub3(points[pair.a], points[pair.b]);
        let length = length_xyz(delta);
        if length == 0.0 {
            continue;
        }
        let difference = pair.rest_length - length;
        let fraction = difference / length;
        let amount = fraction * pair.weight;
        let correction = scale3(delta, amount);
        points[pair.a] = add3(points[pair.a], correction);
        points[pair.b] = sub3(points[pair.b], correction);
    }
}

/// The links of a cloth that lists none (`ClothDef::groups` empty): the edges of the triangles of its geometry, each once,
/// and a zero-length link from every vertex to the first one that sits at the same place (within [`SEAM_REST_LENGTH`]) and
/// skins the same way (same bones and weights, so the two are one point of the body at every pose). An exporter splits the
/// vertices at UV seams and hard edges; the weld keeps the copies from tearing apart, as the source's own seam rule does for
/// its zero-length links. One link per copy (a star around the first), not one per pair: a thousand vertices in one place
/// stay a thousand links. A weld is `(copy, first)` and flagged `welded`, so `copy_short_seams` puts every copy on the first
/// one (a junction of three or more copies ends on one point, with the first never moved) and the link rests at zero in world
/// units; [`SEAM_REST_LENGTH`] is compared with the vertex positions as stored, in the units of the mesh, the same units for
/// every garment. The triangle edges come first, each once with `a < b`, then the welds sorted by copy, so the same mesh always
/// gives the same solver. Runs once, at load: a hash grid of [`SEAM_REST_LENGTH`] cells, so linear in the vertices (the mod
/// builder caps them).
fn derived_pairs(
    geometry: &GeometryDef,
    material: &MaterialDef,
    vertices: &[SourceVertex],
) -> Result<Vec<ClothPair>, SceneError> {
    let count = vertices.len();
    let mut links: Vec<(usize, usize)> = Vec::new();
    let mut welds: Vec<(usize, usize)> = Vec::new();
    for triangle in geometry.triangles() {
        let [a, b, c] = triangle.map(|index| index as usize);
        if a.max(b).max(c) >= count {
            return Err(SceneError(format!(
                "{}/{}: type{} cloth triangle ({a},{b},{c}) exceeds {count} source vertices",
                material.name, geometry.name, material.source_type
            )));
        }
        links.extend([(a, b), (b, c), (a, c)].map(|(x, y)| (x.min(y), x.max(y))));
    }
    let together = |a: &SourceVertex, b: &SourceVertex| {
        a.lanes == b.lanes
            && a.bones == b.bones
            && a.weights == b.weights
            && length_xyz(sub3(a.position, b.position)) <= SEAM_REST_LENGTH
    };
    let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::with_capacity(count);
    for (index, vertex) in vertices.iter().enumerate() {
        let cell = vertex.position.map(|axis| (axis / SEAM_REST_LENGTH).floor() as i64);
        let first = (-1..=1)
            .flat_map(|x| {
                (-1..=1).flat_map(move |y| {
                    (-1..=1)
                        .map(move |z| [cell[0].saturating_add(x), cell[1].saturating_add(y), cell[2].saturating_add(z)])
                })
            })
            .filter_map(|near| cells.get(&near)?.iter().copied().find(|&other| together(&vertices[other], vertex)))
            .min();
        if let Some(first) = first {
            welds.push((index, first));
        }
        cells.entry(cell).or_default().push(index);
    }
    links.sort_unstable();
    links.dedup();
    // A weld replaces the triangle edge between the same two vertices (one link, not two).
    links.retain(|&(a, b)| welds.binary_search(&(b, a)).is_err());
    if links.is_empty() && welds.is_empty() {
        return Err(SceneError(format!(
            "{}/{}: type{} cloth lists no groups and its geometry has no triangle to link the {count} vertices by",
            material.name, geometry.name, material.source_type
        )));
    }
    let pair = |(a, b), welded| ClothPair { a, b, weight: 0.5, rest_length: 0.0, welded };
    Ok(links.into_iter().map(|link| pair(link, false)).chain(welds.into_iter().map(|link| pair(link, true))).collect())
}

fn copy_short_seams(points: &mut [Vec3], pairs: &[ClothPair]) {
    for pair in pairs {
        if pair.welded || !(pair.rest_length > SEAM_REST_LENGTH) {
            points[pair.a] = points[pair.b];
        }
    }
}

fn baseline_reset(previous: &[Vec3], current: &[Vec3]) -> bool {
    baseline_stepped(previous, current, SOURCE_RESET_SQUARED)
}

/// Some baseline point moved at least `squared_units.sqrt()` units between two updates.
fn baseline_stepped(previous: &[Vec3], current: &[Vec3], squared_units: f32) -> bool {
    previous.iter().zip(current).any(|(old, new)| square_xyz(sub3(*new, *old)) >= squared_units)
}

/// Units a presented body moves in one update at which it has been relocated, not glided: its garment is re-seeded on it, since
/// a relocation may turn the body, which translating the loose points cannot follow. The presentation layer's own glides stay
/// under it (they carry the dress).
const RELOCATION_STEP: f32 = 20.0;
/// [`RELOCATION_STEP`] squared.
const RELOCATION_SQUARED: f32 = RELOCATION_STEP * RELOCATION_STEP;

fn type7_stage_count(elapsed_ms: f32) -> usize {
    let interval = TYPE7_FRAME_MS / TYPE7_SUBSTEPS as f32;
    let count = (elapsed_ms / interval).trunc() as i32;
    count.saturating_add(1).clamp(0, (3 * TYPE7_SUBSTEPS) as i32) as usize
}

fn skinned_position(vertex: &SourceVertex, palettes: &[Mat4], dynamic_bone: usize, omit_dynamic: bool) -> Vec3 {
    let mut result = [0.0; 3];
    for lane in 0..vertex.lanes {
        if omit_dynamic && vertex.bones[lane] == dynamic_bone {
            continue;
        }
        let position = math::transform_position(vertex.position, &palettes[vertex.bones[lane]]);
        result = add3(result, scale3(position, vertex.weights[lane]));
    }
    result
}

/// Source normal blend: type6 normalizes lanes 0+1 once; type7 normalizes again after adding lane 2.
fn skinned_normal(vertex: &SourceVertex, palettes: &[Mat4]) -> Vec3 {
    let first = math::transform_normal(vertex.normal, &palettes[vertex.bones[0]]);
    let second = math::transform_normal(vertex.normal, &palettes[vertex.bones[1]]);
    let weighted = add3(scale3(first, vertex.weights[0]), scale3(second, vertex.weights[1]));
    let normal = source_shape_normalize(weighted);
    if vertex.lanes == 2 {
        return normal;
    }
    let third = math::transform_normal(vertex.normal, &palettes[vertex.bones[2]]);
    source_shape_normalize(add3(normal, scale3(third, vertex.weights[2])))
}

fn write_vertex_vector(output: &mut [u8], offset: usize, value: Vec3) {
    for (axis, scalar) in value.into_iter().enumerate() {
        let start = offset + axis * 4;
        output[start..start + 4].copy_from_slice(&scalar.to_le_bytes());
    }
}

#[derive(Clone, Copy)]
enum HelperParent {
    Koshi,
    LegL1,
    LegR1,
}

#[derive(Clone, Copy)]
struct HelperSource {
    parent: HelperParent,
    translation: Vec3,
    angles: Vec3,
    radius: f32,
    length: Option<f32>,
}

/// The source helper colliders of the dress (`COLLIDER_HELPERS`): shapes the collider world holds beside the body's capsules.
#[cfg(feature = "modern-physics")]
pub(crate) const HELPER_COUNT: usize = COLLIDER_HELPERS.len();
const COLLIDER_HELPERS: [HelperSource; 6] = [
    HelperSource {
        parent: HelperParent::LegL1,
        translation: [f32::from_bits(0xbcc4_9ba6), f32::from_bits(0xbfbf_9db2), f32::from_bits(0xbcbc_6a7f)],
        angles: [f32::from_bits(0x3d87_81bc), f32::from_bits(0x3d45_05d5), f32::from_bits(0x3d89_8b51)],
        radius: f32::from_bits(0x3ef8_51ec),
        length: Some(f32::from_bits(0x4040_0000)),
    },
    HelperSource {
        parent: HelperParent::LegR1,
        translation: [f32::from_bits(0xbcc4_9ba6), f32::from_bits(0xbfbf_9db2), f32::from_bits(0xbcbc_6a7f)],
        angles: [f32::from_bits(0x3d87_81bc), f32::from_bits(0x3d45_05d5), f32::from_bits(0x3d89_8b51)],
        radius: f32::from_bits(0x3ef8_51ec),
        length: Some(f32::from_bits(0x4040_0000)),
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [0.0, f32::from_bits(0xbd79_db23), f32::from_bits(0x3dc2_8f5c)],
        angles: [0.0, 0.0, f32::from_bits(0x3fc9_0fd8)],
        radius: f32::from_bits(0x3ed1_eb85),
        length: Some(f32::from_bits(0x3f80_0000)),
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [0.0, f32::from_bits(0x3e21_cac1), f32::from_bits(0x3dd2_f1aa)],
        angles: [0.0; 3],
        radius: f32::from_bits(0x3ee6_6666),
        length: None,
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [f32::from_bits(0x3e56_0419), f32::from_bits(0xbe4d_d2f2), f32::from_bits(0xbb03_126f)],
        angles: [0.0; 3],
        radius: f32::from_bits(0x3f23_126f),
        length: None,
    },
    HelperSource {
        parent: HelperParent::Koshi,
        translation: [f32::from_bits(0xbe56_0419), f32::from_bits(0xbe4d_d2f2), f32::from_bits(0xbb03_126f)],
        angles: [0.0; 3],
        radius: f32::from_bits(0x3f23_126f),
        length: None,
    },
];

fn parent_matrix(parent: HelperParent, parents: &ColliderParents) -> &Mat4 {
    match parent {
        HelperParent::Koshi => &parents.koshi,
        HelperParent::LegL1 => &parents.leg_l1,
        HelperParent::LegR1 => &parents.leg_r1,
    }
}

// `force_helpers` masks only the shared-force writes. The existing fixed-six
// collision representation does not model a partially gated helper list.
pub(crate) fn source_colliders(parents: ColliderParents, force: &mut Vec3, force_helpers: [bool; 2]) -> [Collider; 6] {
    core::array::from_fn(|index| {
        let source = COLLIDER_HELPERS[index];
        let local = math::helper_matrix(source.translation, source.angles);
        let world = math::multiply(&local, parent_matrix(source.parent, &parents));
        let origin = math::transform_position([0.0; 3], &world);
        let radius_edge = math::transform_position([source.radius, 0.0, 0.0], &world);
        let radius_delta = sub3(radius_edge, origin);
        let radius_square = dot_cloth(radius_delta, radius_delta);
        let radius = radius_square.sqrt();
        if let Some(length) = source.length {
            let length_edge = math::transform_position([length, 0.0, 0.0], &world);
            let length_delta = sub3(length_edge, origin);
            let world_length = dot_cloth(length_delta, length_delta).sqrt();
            let half_length = length * 0.5;
            let a = math::transform_position([0.0, half_length, 0.0], &world);
            let b = math::transform_position([0.0, -half_length, 0.0], &world);
            let delta = sub3(b, a);
            // CONFIRMED `004527a9..0045284c`: only the two leg helpers have +10c set;
            // generation order is LegL, LegR, Koshi, then three Koshi spheres.
            if index < force_helpers.len() && force_helpers[index] && delta[1] > 0.0 {
                let length = ((delta[2] * delta[2] + delta[0] * delta[0]) + delta[1] * delta[1]).sqrt();
                // Preserve the force branch's Z²+X²+Y² grouping, not the collider-axis dot.
                // Original x87 retained reciprocal precision for Z is not yet measured.
                let normalized = scale3(delta, 1.0 / length);
                let k = LEG_FORCE_SCALE;
                *force = [normalized[0] * k, -k, normalized[2] * k];
            }
            let axis = source_shape_normalize(delta);
            let center = scale3(add3(a, b), 0.5);
            let broadphase = radius * radius + world_length * world_length;
            Collider { kind: 0, scalars: [radius, world_length, broadphase], vectors: [a, b, axis, center] }
        } else {
            Collider { kind: 1, scalars: [radius, radius_square, 0.0], vectors: [origin, [0.0; 3], [0.0; 3], [0.0; 3]] }
        }
    })
}

pub(crate) fn add3(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub3(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale3(value: Vec3, factor: f32) -> Vec3 {
    [value[0] * factor, value[1] * factor, value[2] * factor]
}

fn square_xyz(value: Vec3) -> f32 {
    let x = value[0] * value[0];
    let y = value[1] * value[1];
    let z = value[2] * value[2];
    (x + y) + z
}

pub(crate) fn length_xyz(value: Vec3) -> f32 {
    square_xyz(value).sqrt()
}

fn source_shape_normalize(vector: Vec3) -> Vec3 {
    let reciprocal_length = 1.0 / dot_cloth(vector, vector).sqrt();
    scale3(vector, reciprocal_length)
}

fn dot_cloth(a: Vec3, b: Vec3) -> f32 {
    let z = a[2] * b[2];
    let y = a[1] * b[1];
    let x = a[0] * b[0];
    (z + y) + x
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "modern-physics")]
    use crate::scene::colliders::{ColliderWorld, GarmentCost};
    #[cfg(feature = "modern-physics")]
    use modern_cloth::skin_shares;

    #[test]
    fn cold_cloth_initialization_generates_output_without_advancing_history() {
        let bytes = vertex_bytes(&[
            vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 1, 0]),
            vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 1, 0]),
        ]);
        let descriptor = words(&[1, u32::MAX, u32::MAX]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = DEFAULT_FORCE;
        cloth.initialize(&[identity_with_x(2.0), math::identity()]).unwrap();
        assert_eq!(cloth.current_points(), cloth.previous_points());
        let outcome = cloth
            .update(
                ClothFrame {
                    palettes: &[identity_with_x(2.0), math::identity()],
                    parents: far_parents(),
                    elapsed_ms: 50.0,
                },
                &mut force,
            )
            .unwrap();
        assert_eq!(outcome.temporal_stage_count, 0);
    }

    use openosaka_content::{ClothDef, PrimitiveMode, ShaderKind};

    fn hair_fixture() -> Hair {
        let initial = core::array::from_fn(|index| [index as f32, 0.0, 0.0]);
        let rest = [[0.0, 1.0, 0.0]; 16];
        Hair::new(initial, rest).unwrap()
    }

    #[test]
    fn hair_constructor_rejects_non_finite_fk_or_hgm_inputs() {
        let mut initial = [[0.0; 3]; 16];
        initial[0][1] = f32::NAN;
        assert!(Hair::new(initial, [[0.0; 3]; 16]).is_err());

        let mut rest = [[0.0; 3]; 16];
        rest[0][2] = f32::INFINITY;
        assert!(Hair::new([[0.0; 3]; 16], rest).is_err());
    }

    #[test]
    fn hair_resets_anchors_before_each_step_and_retains_the_reset_positions() {
        let mut hair = hair_fixture();
        let anchors = core::array::from_fn(|index| [index as f32, 0.0, 0.0]);
        hair.integrate_step(anchors, DEFAULT_FORCE);
        let first = *hair.points();

        let moved = core::array::from_fn(|index| [index as f32, 10.0, 0.0]);
        hair.integrate_step(moved, DEFAULT_FORCE);

        assert_eq!(hair.previous_points()[0], moved[0]);
        assert_eq!(hair.previous_points()[1], first[1]);
        assert_eq!(hair.points()[0][1], 10.0 + (HAIR_DAMPING * 10.0 + DEFAULT_FORCE[1] / HAIR_SUBSTEPS as f32));
    }

    #[test]
    fn hair_constructor_uses_the_nine_source_adjacent_pairs_and_fk_rest_lengths() {
        let initial = core::array::from_fn(|index| [index as f32, 0.0, 0.0]);
        let rest = [[0.0, 1.0, 0.0]; 16];
        let hair = Hair::new(initial, rest).unwrap();
        let endpoints = hair.pairs.map(|pair| (pair.a, pair.b));

        assert_eq!(endpoints, [(0, 1), (1, 2), (3, 4), (4, 5), (6, 7), (8, 9), (10, 11), (12, 13), (14, 15)]);
        assert!(hair.pairs.iter().all(|pair| pair.weight == 0.5 && pair.rest_length == 1.0));
    }

    fn vertex(position: Vec3, weights: [f32; 3], bones: [u32; 3]) -> [f32; 15] {
        [
            position[0],
            position[1],
            position[2],
            0.0,
            1.0,
            0.0,
            weights[0],
            weights[1],
            weights[2],
            bones[0] as f32 * 3.0,
            bones[1] as f32 * 3.0,
            bones[2] as f32 * 3.0,
            0.0,
            0.0,
            0.0,
        ]
    }

    fn vertex_bytes(rows: &[[f32; 15]]) -> Vec<u8> {
        rows.iter().flat_map(|row| row.iter().flat_map(|value| value.to_le_bytes())).collect()
    }

    /// A cloth material whose groups come from source descriptor words: per vertex, its link targets ended by
    /// `0xffffffff`.
    fn material(material_type: u32, descriptor: &[u8]) -> MaterialDef {
        let mut groups = vec![Vec::new()];
        for word in descriptor.chunks_exact(4).map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap())) {
            if word == u32::MAX {
                groups.push(Vec::new());
            } else {
                groups.last_mut().unwrap().push(word);
            }
        }
        groups.pop();
        MaterialDef {
            name: "cloth".into(),
            shader: ShaderKind::Dynamic,
            source_type: material_type,
            resource: "clothPink".into(),
            source_resource: "clothPink".into(),
            rgba: [1.0; 4],
            extra: Some([0.0; 4]),
            bone_names: vec!["DynamicsBone".into(), "koshi".into()],
            cloth: Some(ClothDef { kind: material_type, groups, dynamics_bone: "DynamicsBone".into() }),
            texture_name: None,
        }
    }

    fn geometry(bytes: &[u8], stride: u32) -> GeometryDef {
        GeometryDef {
            name: "clothShape".into(),
            vertex_count: bytes.len() as u32 / stride,
            vertex_bytes: bytes.to_vec(),
            index_bytes: Vec::new(),
            index_count: 0,
            mode: PrimitiveMode::TriangleStrip,
            stride,
            mask: 0,
        }
    }

    fn cloth_fixture(bytes: &[u8], descriptor: &[u8]) -> (GeometryDef, MaterialDef) {
        (geometry(bytes, 60), material(7, descriptor))
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|value| value.to_le_bytes()).collect()
    }

    fn identity_with_x(x: f32) -> Mat4 {
        let mut matrix = openosaka_core::math::identity();
        matrix[12] = x;
        matrix
    }

    fn far_parents() -> ColliderParents {
        let mut matrix = openosaka_core::math::identity();
        matrix[13] = 1000.0;
        ColliderParents { koshi: matrix, leg_l1: matrix, leg_r1: matrix }
    }

    // Give one source helper a controlled world -Y direction, without changing
    // its serialized local TRS or any of the other five helpers.
    fn helper_parent(index: usize, down: Vec3) -> Mat4 {
        let source = COLLIDER_HELPERS[index];
        let local = math::helper_matrix(source.translation, source.angles);
        let mut world = math::identity();
        world[4] = -down[0];
        world[5] = -down[1];
        world[6] = -down[2];
        world[13] = 1000.0;
        math::multiply(&math::inverse(&local).unwrap(), &world)
    }

    #[test]
    fn leg_force_is_positive_only_full_xyz_and_last_flagged_helper_wins() {
        let mut parents = far_parents();
        let mut force = DEFAULT_FORCE;
        source_colliders(parents, &mut force, [true; 2]);
        assert_eq!(force, DEFAULT_FORCE, "upright legs leave the shared words untouched");

        parents.koshi = helper_parent(2, [3.0, 4.0, 12.0]);
        source_colliders(parents, &mut force, [true; 2]);
        assert_eq!(force, DEFAULT_FORCE, "positive Koshi is not force-flagged");

        parents.leg_l1 = helper_parent(0, [3.0, 4.0, 12.0]);
        source_colliders(parents, &mut force, [true; 2]);
        let k = f32::from_bits(0x3e8b_60b6);
        for (actual, expected) in force.into_iter().zip([3.0 / 13.0 * k, -k, 12.0 / 13.0 * k]) {
            assert!((actual - expected).abs() < 0.00001, "{actual} != {expected}");
        }
        let left = force;
        parents.leg_r1 = helper_parent(1, [-12.0, 4.0, 3.0]);
        source_colliders(parents, &mut force, [true; 2]);
        for (actual, expected) in force.into_iter().zip([-12.0 / 13.0 * k, -k, 3.0 / 13.0 * k]) {
            assert!(
                (actual - expected).abs() < 0.00001,
                "right leg must overwrite, not average: {actual} != {expected}"
            );
        }
        assert_ne!(force, left);
        let last_positive = force;
        source_colliders(parents, &mut force, [true, false]);
        assert_eq!(force, left, "a hidden right-leg ancestor cannot overwrite the left helper");
        source_colliders(parents, &mut force, [false; 2]);
        assert_eq!(force, left, "suppressed helpers leave the shared words untouched");
        source_colliders(parents, &mut force, [false, true]);
        assert_eq!(force, last_positive, "an eligible right helper still produces independently");
        parents.leg_l1 = [0.0; 16];
        parents.leg_l1[15] = 1.0;
        parents.leg_r1 = far_parents().leg_r1;
        source_colliders(parents, &mut force, [true; 2]);
        assert_eq!(force, last_positive, "zero/nonpositive helpers must not restore default");
    }

    #[test]
    fn cloth_produces_shared_force_on_cold_and_reset_paths_for_later_hair() {
        let bytes = vertex_bytes(&[
            vertex([0.0; 3], [1.0, 0.0, 0.0], [1, 0, 0]),
            vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0]),
        ]);
        let descriptor = words(&[1, u32::MAX, u32::MAX]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut parents = far_parents();
        parents.leg_l1 = helper_parent(0, [3.0, 4.0, 12.0]);
        let mut force = DEFAULT_FORCE;
        let palettes = [math::identity(); 2];
        let cold = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 50.0 }, &mut force).unwrap();
        assert_eq!(cold.temporal_stage_count, 0);
        assert_ne!(force, DEFAULT_FORCE, "helper side effect precedes cold seed");
        let cold_force = force;
        parents.leg_r1 = helper_parent(1, [-12.0, 4.0, 3.0]);
        let moved = [math::identity(), identity_with_x(4.0)];
        let reset = cloth.update(ClothFrame { palettes: &moved, parents, elapsed_ms: 50.0 }, &mut force).unwrap();
        assert!(reset.reset);
        assert_eq!(reset.temporal_stage_count, 0);
        assert_ne!(force, cold_force, "reset must still run the right-leg producer");
        let produced = force;
        let mut hair = hair_fixture();
        let anchors = HAIR_ANCHORS.map(|index| hair.points[index]);
        hair.integrate_step(anchors, force);
        let first = hair.points[2];
        assert_eq!(first, add3([2.0, 0.0, 0.0], produced.map(|value| value / 5.0)));
        // A subsequent nonpositive producer is not an engine flush.
        cloth.update(ClothFrame { palettes: &moved, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
        assert_eq!(force, produced);
        hair.integrate_step(anchors, force);
        let delta = add3(scale3(sub3(first, [2.0, 0.0, 0.0]), HAIR_DAMPING), produced.map(|value| value / 5.0));
        assert_eq!(hair.points[2], add3(first, delta), "later callback hair consumes the same shared force");
    }

    #[test]
    fn cloth_integrates_the_force_produced_before_its_temporal_stage() {
        let bytes = vertex_bytes(&[
            vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 1, 0]),
            vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 1, 0]),
        ]);
        let descriptor = words(&[1, u32::MAX, u32::MAX]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let palettes = [math::identity(); 2];
        let mut force = DEFAULT_FORCE;
        cloth.update(ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
        let mut parents = far_parents();
        parents.leg_r1 = helper_parent(1, [3.0, 4.0, 12.0]);
        let outcome = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 0.0 }, &mut force).unwrap();
        assert_eq!(outcome.temporal_stage_count, 1);
        assert_ne!(force, DEFAULT_FORCE);
        for (index, point) in cloth.current_points().iter().enumerate() {
            let expected = add3([index as f32, 0.0, 0.0], force.map(|value| value / 5.0));
            for (actual, expected) in point.iter().zip(expected) {
                assert!((actual - expected).abs() < 0.000001, "point {index} must use the current helper force");
            }
        }
    }

    #[test]
    fn type7_constructor_rejects_other_material_types() {
        let rows = [vertex([0.0; 3], [1.0, 0.0, 0.0], [1, 0, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[0xffff_ffff]);
        let (geometry, _) = cloth_fixture(&bytes, &descriptor);
        let material = material(5, &descriptor);

        assert!(DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).is_err());
    }

    // Type6 source order is integrate -> pairs -> baseline mix -> colliders (no post-pairs);
    // type7 collides before pairs. The pair pushes A into the Koshi sphere 3 only in type6 order.
    #[test]
    fn type6_constraints_precede_collision_and_preserve_source_attributes() {
        let (cy, cz, radius) = (f32::from_bits(0x3e21_cac1), f32::from_bits(0x3dd2_f1aa), f32::from_bits(0x3ee6_6666));
        // 56-byte rows: pos, normal, weights@24/28, selectors@32/36 (bone*3), two opaque words, UV@48.
        let bytes: Vec<u8> = [
            [0.0, 0.0, cz, 0.6, 0.0, 0.8, 0.0, 1.0, 0.0, 3.0, 7.0, 9.0, 0.25, 0.75],
            [0.0, 1.0, cz, 0.0, 0.8, 0.6, 0.0, 1.0, 0.0, 3.0, 5.0, 11.0, 0.5, 0.125],
        ]
        .iter()
        .flat_map(|row| row.iter().flat_map(|value| value.to_le_bytes()))
        .collect();
        let descriptor = words(&[1, u32::MAX, u32::MAX]);
        let geometry = geometry(&bytes, 56);
        let mut material = material(6, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();

        let mut parents = far_parents();
        parents.koshi = math::identity();
        let palettes = [math::identity(); 2];
        let mut force = [0.0; 3];
        cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 0.0 }, &mut force).unwrap();

        // Compressed pair (0.5 apart, rest 1): the pair step moves A from y=0.8 to 0.55, inside sphere 3.
        let start = vec![[0.0, 0.8, cz], [0.0, 1.3, cz]];
        cloth.points.clone_from(&start);
        cloth.previous.clone_from(&start);
        let outcome = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 0.0 }, &mut force).unwrap();
        assert_eq!((outcome.reset, outcome.temporal_stage_count), (false, 1));

        // Independent expectation: A = 0.8 - 0.25 = 0.55, then pushed to sphere centre y + radius; B = 1.3 + 0.25.
        let expected = [[0.0, cy + radius, cz], [0.0, 1.55, cz]];
        for (actual, expected) in cloth.current_points().iter().zip(expected) {
            for (a, e) in actual.iter().zip(expected) {
                assert!((a - e).abs() < 0.00001, "{actual:?} != {expected:?}");
            }
        }
        // Type7 order would leave A at the uncorrected-by-collision 0.55.
        assert!((cloth.current_points()[0][1] - 0.55).abs() > 0.05);
        assert_eq!(cloth.previous_points(), start);

        let output = cloth.output_vertices();
        assert_eq!(output.len(), 2 * 56);
        for (row, normal) in [[0.6, 0.0, 0.8], [0.0, 0.8, 0.6]].into_iter().enumerate() {
            let at = |offset: usize| f32::from_le_bytes(output[row * 56 + offset..][..4].try_into().unwrap());
            for axis in 0..3 {
                assert!((at(axis * 4) - expected[row][axis]).abs() < 0.00001);
                assert!((at(12 + axis * 4) - normal[axis]).abs() < 0.00001);
            }
            assert_eq!(output[row * 56 + 24..row * 56 + 56], bytes[row * 56 + 24..row * 56 + 56]);
        }
    }

    #[test]
    fn type7_constructor_rejects_out_of_range_descriptor_links() {
        let rows = [vertex([0.0; 3], [1.0, 0.0, 0.0], [1, 0, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[2, 0xffff_ffff]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);

        assert!(DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).is_err());
    }

    #[test]
    fn cloth_rejects_missing_dynamic_palette_even_without_dynamic_vertex_weight() {
        let bytes = vertex_bytes(&[
            vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 0, 0]),
            vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]),
        ]);
        let descriptor = words(&[1, u32::MAX, u32::MAX]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names.swap(0, 1);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = DEFAULT_FORCE;
        let incomplete = [openosaka_core::math::identity()];
        assert!(
            cloth
                .update(ClothFrame { palettes: &incomplete, parents: far_parents(), elapsed_ms: 0.0 }, &mut force)
                .is_err()
        );
        let complete = [openosaka_core::math::identity(); 2];
        cloth.update(ClothFrame { palettes: &complete, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
        let current = cloth.current_points().to_vec();
        let previous = cloth.previous_points().to_vec();
        let output = cloth.output_vertices().to_vec();
        let incomplete_moved = [identity_with_x(4.0)];
        assert!(
            cloth
                .update(
                    ClothFrame { palettes: &incomplete_moved, parents: far_parents(), elapsed_ms: 50.0 },
                    &mut force
                )
                .is_err()
        );
        assert_eq!(cloth.current_points(), current);
        assert_eq!(cloth.previous_points(), previous);
        assert_eq!(cloth.output_vertices(), output);
    }

    #[test]
    fn cloth_baseline_displacement_at_least_nine_squared_resets_current_only() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0]), vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = DEFAULT_FORCE;
        let initial_palettes = [openosaka_core::math::identity(), openosaka_core::math::identity()];
        cloth
            .update(ClothFrame { palettes: &initial_palettes, parents: far_parents(), elapsed_ms: 0.0 }, &mut force)
            .unwrap();
        let previous = cloth.previous_points().to_vec();
        let moved_palettes = [openosaka_core::math::identity(), identity_with_x(4.0)];

        let outcome = cloth
            .update(ClothFrame { palettes: &moved_palettes, parents: far_parents(), elapsed_ms: 50.0 }, &mut force)
            .unwrap();

        assert!(outcome.reset);
        assert_eq!(outcome.temporal_stage_count, 0);
        assert_eq!(cloth.previous_points(), previous);
        assert_eq!(cloth.output_vertices().len(), 2 * 60);
    }

    /// `update_source` (the original dress, which has no collider world), whichever features are compiled.
    fn update_without_contacts(
        cloth: &mut DynamicCloth,
        frame: ClothFrame<'_>,
        body: BodyEvent,
        force: Vec3,
        colliders: &[Collider; 6],
    ) -> Result<ClothUpdate, SceneError> {
        cloth.update_source(frame, body, force, colliders, true)
    }

    /// A body that steps 3+ units popped when it is the authoritative pose: every such tick re-seeds the cloth. A presentation
    /// that glides the body (`BodyEvent::Glide`) is continuous at any speed: nothing resets below a relocation (20+ units).
    #[test]
    fn a_stepped_body_resets_the_cloth_unless_the_presentation_glides_it() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0]), vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1, 0, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        for (body, expected) in
            [(BodyEvent::Authoritative, [true, true, true, true]), (BodyEvent::Glide, [false, false, false, true])]
        {
            let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
            let mut force = DEFAULT_FORCE;
            let colliders = source_colliders(far_parents(), &mut force, [true; 2]);
            let cold = [openosaka_core::math::identity(); 2];
            update_without_contacts(
                &mut cloth,
                ClothFrame { palettes: &cold, parents: far_parents(), elapsed_ms: 0.0 },
                BodyEvent::Authoritative,
                force,
                &colliders,
            )
            .unwrap();
            let mut resets = Vec::new();
            for x in [4.0_f32, 8.0, 12.0, 72.0] {
                let palettes = [openosaka_core::math::identity(), identity_with_x(x)];
                let outcome = update_without_contacts(
                    &mut cloth,
                    ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 50.0 },
                    body,
                    force,
                    &colliders,
                )
                .unwrap();
                resets.push(outcome.reset);
            }
            assert_eq!(resets, expected, "{body:?}");
        }
    }

    /// A garment goes where its presented body goes: the presented body is relocated (the dress is re-seeded on it), glides
    /// (the loose points are carried with the body, however fast) or crawls
    /// (below the 3 unit step, nothing special), or it is the authoritative pose that popped (re-seeded). Left where the body
    /// was, the loose points stretched the garment across the room.
    #[test]
    fn a_garment_goes_where_its_presented_body_goes() {
        // Vertex 0 is pinned to the body bone; vertex 1 is half on the dynamic bone: a loose point, at x = 1 at rest.
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        for (body, presented_x, reset) in [
            (BodyEvent::Glide, 98.0, true),
            (BodyEvent::Glide, 10.0, false),
            (BodyEvent::Glide, 0.5, false),
            (BodyEvent::Authoritative, 10.0, true),
        ] {
            let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
            let mut force = DEFAULT_FORCE;
            let colliders = source_colliders(far_parents(), &mut force, [true; 2]);
            let cold = [openosaka_core::math::identity(); 2];
            update_without_contacts(
                &mut cloth,
                ClothFrame { palettes: &cold, parents: far_parents(), elapsed_ms: 0.0 },
                BodyEvent::Authoritative,
                force,
                &colliders,
            )
            .unwrap();
            let presented = [identity_with_x(presented_x); 2];
            let outcome = update_without_contacts(
                &mut cloth,
                ClothFrame { palettes: &presented, parents: far_parents(), elapsed_ms: 50.0 },
                body,
                force,
                &colliders,
            )
            .unwrap();
            assert_eq!(outcome.reset, reset, "{body:?} at {presented_x}");
            let points = cloth.current_points();
            assert!(cloth.loose()[1], "the fixture's second point is the loose one");
            assert!(
                (points[1][0] - (presented_x + 1.0)).abs() < 1.0,
                "{body:?} at {presented_x}: loose point at {} not beside the pinned one",
                points[1][0]
            );
        }
    }

    /// The views a tool measures a garment with: its links at their derived rest lengths, and where the body carries every point
    /// (a pinned point at its baseline, a loose one on its baseline plus the dynamic bone's share of the palette).
    #[test]
    fn the_links_and_the_rigid_carry_are_observable() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = DEFAULT_FORCE;
        let colliders = source_colliders(far_parents(), &mut force, [true; 2]);
        let moved = [identity_with_x(7.0); 2];
        update_without_contacts(
            &mut cloth,
            ClothFrame { palettes: &moved, parents: far_parents(), elapsed_ms: 0.0 },
            BodyEvent::Authoritative,
            force,
            &colliders,
        )
        .unwrap();
        assert_eq!(cloth.links().count(), 1);
        let (a, b, rest) = cloth.links().next().unwrap();
        assert_eq!((a, b), (0, 1));
        assert!((rest - 1.0).abs() < 1e-5, "rest length {rest}");
        let carried = cloth.carried_points(&moved);
        assert_eq!(carried.len(), 2);
        assert!((carried[0][0] - 7.0).abs() < 1e-5, "the pinned point is at its baseline: {:?}", carried[0]);
        assert!((carried[1][0] - 8.0).abs() < 1e-5, "the loose point rides with the body: {:?}", carried[1]);
    }

    /// The skirt of the modern dress is driven by the pinned points' motion; a glide of the presented body (20 units in
    /// one update, of which the loose points are carried along with all but what the cloth follows itself) must not kick
    /// it harder than a run does.
    #[cfg(feature = "modern-physics")]
    #[test]
    fn a_glide_of_the_presented_body_does_not_kick_the_skirt() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        cloth.previous_baseline[0] = [0.0; 3];
        cloth.current_baseline[0] = [20.0, 0.0, 0.0];
        let mut worst = 0.0_f32;
        for _ in 0..200 {
            worst = worst.max(length_xyz(cloth.advance_swing()));
            cloth.previous_baseline[0] = cloth.current_baseline[0];
        }
        assert!(worst > 0.1, "a glide drives the skirt: {worst}");
        let limit = ClothProfile::skirt().swing.unwrap().limit;
        assert!(worst <= 2.0 * limit, "a 20 unit glide kicked the skirt {worst} units in one update");
        assert!(length_xyz(cloth.modern.swing.offset) < 0.05, "and it settles: {:?}", cloth.modern.swing.offset);
    }

    /// The skirt answers to the body's travel along the floor: a body that sinks as much as it moves back (onto a seat or a bed)
    /// drives it much less than one that walks, and one that only sinks does not drive it at all.
    #[cfg(feature = "modern-physics")]
    #[test]
    fn the_skirt_answers_to_the_level_travel_of_the_body() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let travel = |cloth: &mut DynamicCloth, step: Vec3| {
            cloth.current_baseline[0] = step;
            cloth.travel()
        };
        let walking = travel(&mut cloth, [0.5, 0.0, 0.0]);
        assert!(walking[0] > 0.0 && walking[1] == 0.0, "a walk drives the skirt along the floor: {walking:?}");
        let sinking = travel(&mut cloth, [0.0, -0.5, 0.0]);
        assert_eq!(sinking, [0.0; 3], "a body that only sinks does not");
        // A motion that sinks as much as it moves back has half of it level, to the sharpness; the same length along the floor
        // keeps all of its level part.
        let sitting = travel(&mut cloth, [0.5, -0.5, 0.0]);
        let along = travel(&mut cloth, [0.5 * 2.0_f32.sqrt(), 0.0, 0.0]);
        let expected = along[0] * 0.5_f32.powi(ClothProfile::skirt().swing.unwrap().sharpness) * 0.5_f32.sqrt();
        assert!(
            (sitting[0] - expected).abs() < 1e-4,
            "sinking as fast as it moves back drives {sitting:?}, not {expected}"
        );
    }

    /// The skirt takes the push out of the skin in proportion to its links from the pins: none for the row next to them, all
    /// from the skin hold's `rows` rows on, and everything that no link reaches.
    #[cfg(feature = "modern-physics")]
    #[test]
    fn the_rows_next_to_the_pins_take_none_of_the_skin_push() {
        let vertex = |dynamic_weight| SourceVertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            weights: [1.0, 0.0, 0.0],
            bones: [0; 3],
            lanes: 1,
            dynamic_weight,
        };
        let vertices: Vec<SourceVertex> = [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0].into_iter().map(vertex).collect();
        let link = |a, b| ClothPair { a, b, weight: 0.5, rest_length: 1.0, welded: false };
        // A chain 0-1-2-3-4-5 hanging from the pin; 6 is linked to nothing.
        let pairs = [link(0, 1), link(1, 2), link(2, 3), link(3, 4), link(4, 5)];
        let rows = ClothProfile::skirt().skin.unwrap().rows;
        let shares = skin_shares(&vertices, &pairs, rows);
        let expected = [0.0, 0.0, 1.0 / rows, 2.0 / rows, 1.0, 1.0, 1.0];
        for (index, (share, expected)) in shares.iter().zip(expected).enumerate() {
            assert!((share - expected).abs() < 1e-6, "point {index} takes {share} of the push, not {expected}");
        }
    }

    /// Starting the secondary physics again starts the garment's cost, solver and side of the collider world (the pins it found)
    /// over, keeping what is fixed by the garment.
    #[cfg(feature = "modern-physics")]
    #[test]
    fn restarting_the_modern_physics_resets_the_cost_and_the_solver() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let loose = cloth.cost().loose;
        cloth.modern.cost = GarmentCost { nanos: 7, updates: 3, loose, shapes: 5, volumes: 2 };
        cloth.modern.solver = Some(cloth.build_modern());
        let world =
            crate::scene::colliders::ColliderWorld::synthetic(&[], &[], crate::scene::colliders::BASE_ACTOR_REFERENCE);
        let contact = crate::scene::colliders::Contact::of(&cloth.modern.profile, cloth.modern.reference);
        let points = [[0.0; 3]; 2];
        cloth.modern.garment.begin(&world, contact, None, &points, &[0.0; 2], &[false; 2], &[1.0; 2]);
        assert_eq!(cloth.pinned(), Some(0), "the first update found the pins");
        cloth.restart_modern();
        assert_eq!(cloth.cost(), GarmentCost { loose, ..GarmentCost::default() });
        assert!(cloth.modern.solver.is_none());
        assert_eq!(cloth.pinned(), None, "a new world finds them again");
    }

    /// A modern dress that stood at rest for a few updates sleeps; it wakes when the body moves, or when the pinned points
    /// have crept away.
    #[cfg(feature = "modern-physics")]
    #[test]
    fn a_dress_at_rest_goes_to_sleep_and_wakes_when_the_body_moves() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        cloth.modern.sleep.moved = 0.0;
        let rest = ClothProfile::skirt().sleep;
        for _ in 0..rest.after {
            assert!(!cloth.sleeps(), "it takes a few quiet updates to fall asleep");
        }
        assert!(cloth.sleeps());
        // A walking body wakes it, and it has to be quiet again for as long as before.
        cloth.current_baseline[0] = [1.0, 0.0, 0.0];
        assert!(!cloth.sleeps());
        cloth.previous_baseline[0] = cloth.current_baseline[0];
        for _ in 0..rest.after {
            assert!(!cloth.sleeps());
        }
        assert!(cloth.sleeps());
        // Creeping away by less than the motion limit each update still wakes it once it has gone `rest.drift`.
        let step = rest.motion * 0.5;
        let mut updates = 0;
        while cloth.sleeps() {
            cloth.previous_baseline[0] = cloth.current_baseline[0];
            cloth.current_baseline[0][0] += step;
            updates += 1;
            assert!(updates < 100, "it never woke");
        }
        assert!(updates as f32 * step <= 2.0 * rest.drift, "woke after {updates} updates");
        // A swing that has not died down keeps it awake.
        cloth.previous_baseline[0] = cloth.current_baseline[0];
        cloth.modern.swing.offset = [1.0, 0.0, 0.0];
        assert!(!cloth.sleeps());
    }

    /// A glided body is followed on every tick of a run, however fast (the loose points are carried with the body), and a
    /// relocation inside the run re-seeds (and resets) again.
    #[test]
    fn a_glide_keeps_carrying_and_reseeds_on_a_relocation() {
        let rows =
            [vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([1.0, 0.0, 0.0], [0.5, 0.5, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = DEFAULT_FORCE;
        let colliders = source_colliders(far_parents(), &mut force, [true; 2]);
        let cold = [openosaka_core::math::identity(); 2];
        update_without_contacts(
            &mut cloth,
            ClothFrame { palettes: &cold, parents: far_parents(), elapsed_ms: 0.0 },
            BodyEvent::Authoritative,
            force,
            &colliders,
        )
        .unwrap();
        // The presentation moves 8 units per tick, then jumps 60.
        let mut resets = Vec::new();
        let mut gaps = Vec::new();
        for presented_x in [8.0_f32, 16.0, 24.0, 84.0] {
            let presented = [identity_with_x(presented_x); 2];
            let outcome = update_without_contacts(
                &mut cloth,
                ClothFrame { palettes: &presented, parents: far_parents(), elapsed_ms: 50.0 },
                BodyEvent::Glide,
                force,
                &colliders,
            )
            .unwrap();
            resets.push(outcome.reset);
            gaps.push(cloth.current_points()[1][0] - presented_x);
        }
        assert_eq!(resets, [false, false, false, true]);
        // Half-weighted points settle onto their pinned neighbour; a point left behind would trail by 8, 16, 24 units.
        assert!(
            gaps.iter().all(|gap| (0.0..=1.0 + 1e-3).contains(gap)),
            "the loose point lagged the pinned one: {gaps:?}"
        );
    }

    /// A glided body that turns takes the skirt around with it: the loose point travels with its own rigid target, so it ends where
    /// the body carries it, not where it was (a translation by the pins' mean step leaves it behind when the pins barely move).
    #[test]
    fn a_glided_turn_carries_the_loose_points_around_the_body() {
        // Vertex 0 is pinned 5 units out (the turn steps it 7 units: a glide); vertex 1, 10 units out the other way, is wholly on
        // the dynamic bone (the stages leave it alone, the link keeps it from the pin).
        let rows =
            [vertex([0.0, 0.0, 5.0], [1.0, 0.0, 0.0], [0, 0, 0]), vertex([10.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0, 1, 0])];
        let bytes = vertex_bytes(&rows);
        let descriptor = words(&[1, 0xffff_ffff, 0xffff_ffff]);
        let (geometry, mut material) = cloth_fixture(&bytes, &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = [0.0; 3];
        let colliders = source_colliders(far_parents(), &mut force, [false; 2]);
        let cold = [openosaka_core::math::identity(); 2];
        let frame = |palettes, elapsed_ms| ClothFrame { palettes, parents: far_parents(), elapsed_ms };
        update_without_contacts(&mut cloth, frame(&cold, 0.0), BodyEvent::Authoritative, [0.0; 3], &colliders).unwrap();
        // A quarter turn about the vertical axis, both bones.
        let mut turn = openosaka_core::math::identity();
        turn[0] = 0.0;
        turn[2] = -1.0;
        turn[8] = 1.0;
        turn[10] = 0.0;
        let turned = [turn; 2];
        let target = openosaka_core::math::transform_position([10.0, 0.0, 0.0], &turn);
        assert!(length_xyz(sub3(target, [10.0, 0.0, 0.0])) > 3.0, "the turn moves the rigid target");
        // A full update of stages: by its last one the pin stands (nearly) where the turn puts it.
        let outcome =
            update_without_contacts(&mut cloth, frame(&turned, 50.0), BodyEvent::Glide, [0.0; 3], &colliders).unwrap();
        assert!(!outcome.reset, "a glided turn is carried, not re-seeded");
        let point = cloth.current_points()[1];
        assert!(
            length_xyz(sub3(point, target)) < 1.0,
            "the loose point at {point:?} was left behind its target {target:?}"
        );
    }

    #[test]
    fn cloth_source_integration_updates_previous_after_each_stage() {
        let mut points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
        let mut previous = points;
        let force = [0.0, -49.0 / 60.0, 0.0];

        integrate_points(&mut points, &mut previous, 0.0, force, 5);

        assert_eq!(previous, [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);
        assert_eq!(points[0][1], force[1] / 5.0);
    }

    #[test]
    fn short_rest_seam_copies_b_into_a() {
        let mut points = [[7.0, 2.0, 1.0], [3.0, 4.0, 5.0]];
        let pair = ClothPair { a: 0, b: 1, weight: 0.5, rest_length: 0.01, welded: false };

        copy_short_seams(&mut points, &[pair]);

        assert_eq!(points[0], points[1]);
    }

    #[test]
    fn pair_constraint_applies_source_half_weight_to_length_error() {
        let mut points = [[2.0, 0.0, 0.0], [0.0, 0.0, 0.0]];
        let pair = ClothPair { a: 0, b: 1, weight: 0.5, rest_length: 1.0, welded: false };

        apply_pair_constraints(&mut points, &[pair]);

        assert_eq!(points, [[1.5, 0.0, 0.0], [0.5, 0.0, 0.0]]);
    }

    #[test]
    fn baseline_reset_includes_exact_three_unit_displacement() {
        assert!(baseline_reset(&[[0.0, 0.0, 0.0]], &[[3.0, 0.0, 0.0]]));
    }

    #[test]
    fn type7_stage_count_uses_one_plus_floor_and_caps_at_three_frames() {
        assert_eq!(type7_stage_count(0.0), 1);
        assert_eq!(type7_stage_count(50.0), 3 * TYPE7_SUBSTEPS as usize);
    }

    // ---- links derived from the triangles

    /// A type 7 cloth with no `groups`, drawn as `mode` over `indices`.
    fn derived_fixture(rows: &[[f32; 15]], mode: PrimitiveMode, indices: &[u16]) -> (GeometryDef, MaterialDef) {
        let (mut geometry, material) = cloth_fixture(&vertex_bytes(rows), &[]);
        geometry.mode = mode;
        geometry.index_bytes = indices.iter().flat_map(|index| index.to_le_bytes()).collect();
        geometry.index_count = indices.len() as u32;
        (geometry, material)
    }

    fn links(cloth: &DynamicCloth) -> Vec<(usize, usize)> {
        let mut all: Vec<_> = cloth.pairs.iter().map(|pair| (pair.a.min(pair.b), pair.a.max(pair.b))).collect();
        all.sort_unstable();
        all
    }

    /// The number of connected components of the graph of `links` over `count` points.
    fn components(count: usize, links: &[(usize, usize)]) -> usize {
        let mut root: Vec<usize> = (0..count).collect();
        fn find(root: &mut [usize], mut at: usize) -> usize {
            while root[at] != at {
                root[at] = root[root[at]];
                at = root[at];
            }
            at
        }
        for &(a, b) in links {
            let (a, b) = (find(&mut root, a), find(&mut root, b));
            root[a] = b;
        }
        (0..count).filter(|&point| find(&mut root, point) == point).count()
    }

    /// A hem point (it weighs the dynamic bone: loose) and a waist point (pinned to the body) at `position`.
    fn hem(position: Vec3) -> [f32; 15] {
        vertex(position, [0.5, 0.5, 0.0], [0, 1, 0])
    }

    fn waist(position: Vec3) -> [f32; 15] {
        vertex(position, [1.0, 0.0, 0.0], [1, 0, 0])
    }

    #[test]
    fn a_cloth_without_groups_links_the_edges_of_its_triangles_once_in_order() {
        let rows = [
            waist([0.0, 1.0, 0.0]),
            hem([0.0, 0.0, 0.0]),
            hem([1.0, 0.0, 0.0]),
            waist([1.0, 1.0, 0.0]),
            waist([2.0, 1.0, 0.0]),
        ];
        // Independent triangles: the diagonal is shared, the last triangle repeats a vertex and is dropped.
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 1, 2, 0, 2, 3, 3, 3, 4]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert_eq!(links(&cloth), [(0, 1), (0, 2), (0, 3), (1, 2), (2, 3)]);
        assert!(cloth.pairs.iter().all(|pair| pair.weight == 0.5), "the source weight of every link");
        // A strip with a degenerate bridge (what the base garments draw): (0,1,2), (2,1,3), two degenerate ones, (3,2,4).
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::TriangleStrip, &[0, 1, 2, 3, 3, 2, 4]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert_eq!(links(&cloth), [(0, 1), (0, 2), (1, 2), (1, 3), (2, 3), (2, 4), (3, 4)]);
    }

    /// Two quads side by side whose shared edge an exporter split for the UV map: the vertices 4 and 7 repeat 1 and 2.
    fn seam_split_rows() -> [[f32; 15]; 8] {
        [
            hem([0.0, 0.0, 0.0]),
            hem([1.0, 0.0, 0.0]),
            waist([1.0, 1.0, 0.0]),
            waist([0.0, 1.0, 0.0]),
            hem([1.0, 0.0, 0.0]),
            hem([2.0, 0.0, 0.0]),
            waist([2.0, 1.0, 0.0]),
            waist([1.0, 1.0, 0.0]),
        ]
    }

    const SEAM_SPLIT_TRIANGLES: [u16; 12] = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];

    #[test]
    fn a_seam_split_strip_is_one_welded_component_with_zero_length_links_between_the_copies() {
        let (geometry, material) = derived_fixture(&seam_split_rows(), PrimitiveMode::Triangles, &SEAM_SPLIT_TRIANGLES);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let all = links(&cloth);
        let welds = [(1, 4), (2, 7)];
        assert!(welds.iter().all(|weld| all.contains(weld)), "each copy is linked to its first: {all:?}");
        let without: Vec<_> = all.iter().copied().filter(|link| !welds.contains(link)).collect();
        assert_eq!(components(8, &without), 2, "the triangles alone leave the two quads apart");
        assert_eq!(components(8, &all), 1, "the welds make one cloth");
        // The welds rest at zero length once the cloth is seeded, which is what keeps the copies together.
        let palettes = [math::identity(); 2];
        cloth.initialize(&palettes).unwrap();
        for &(a, b) in &welds {
            let pair = cloth.pairs.iter().find(|pair| (pair.b, pair.a) == (a, b)).unwrap();
            assert_eq!(pair.rest_length, 0.0, "link {a}-{b}");
        }
        let mut force = DEFAULT_FORCE;
        for update in 0..60 {
            let sway = [math::identity(), identity_with_x((update as f32 * 0.2).sin() * 3.0)];
            cloth.update(ClothFrame { palettes: &sway, parents: far_parents(), elapsed_ms: 16.7 }, &mut force).unwrap();
        }
        let points = cloth.current_points();
        assert!(points.iter().flatten().all(|value| value.is_finite()), "{points:?}");
        for (copy, original) in [(4, 1), (7, 2)] {
            let apart = length_xyz(sub3(points[copy], points[original]));
            assert!(apart < 1.0, "vertex {copy} stays welded to {original}: {apart}");
        }
    }

    /// Five vertices: three copies (0, 1, 2) of one point of the hem, all skinned alike, and two waist points; every copy has its own
    /// triangle, as an exporter splits a vertex that three UV islands meet at.
    fn junction_of_three() -> (GeometryDef, MaterialDef) {
        let place = [0.0, 0.0, 0.0];
        let rows = [hem(place), hem(place), hem(place), waist([1.0, 1.0, 0.0]), waist([-1.0, 1.0, 0.0])];
        derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 3, 4, 1, 3, 4, 2, 3, 4])
    }

    #[test]
    fn three_copies_at_a_junction_all_end_on_the_first() {
        let (geometry, material) = junction_of_three();
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let all = links(&cloth);
        assert!(all.contains(&(0, 1)) && all.contains(&(0, 2)), "a star around the first copy: {all:?}");
        let mut force = DEFAULT_FORCE;
        let palettes = [math::identity(); 2];
        cloth.initialize(&palettes).unwrap();
        for update in 0..40 {
            let sway = [math::identity(), identity_with_x((update as f32 * 0.3).sin() * 2.0)];
            cloth.update(ClothFrame { palettes: &sway, parents: far_parents(), elapsed_ms: 16.7 }, &mut force).unwrap();
            let points = cloth.current_points();
            assert_eq!((points[1], points[2]), (points[0], points[0]), "update {update}: the copies are one point");
        }
    }

    /// The weld threshold is read in the units of the mesh, and a weld rests at zero in world units whatever the scale of the
    /// actor: two copies 0.005 apart in the mesh are 0.08 apart in a world 16 times larger, and must still end together.
    #[test]
    fn a_weld_holds_in_a_world_larger_than_the_mesh() {
        let rows = [hem([0.0; 3]), hem([0.005, 0.0, 0.0]), waist([1.0, 1.0, 0.0]), waist([-1.0, 1.0, 0.0])];
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 2, 3, 1, 2, 3]);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert!(links(&cloth).contains(&(0, 1)), "the copies are welded: {:?}", links(&cloth));
        let big = |x: f32| {
            let mut matrix = math::identity();
            (matrix[0], matrix[5], matrix[10], matrix[12]) = (16.0, 16.0, 16.0, x);
            matrix
        };
        cloth.initialize(&[big(0.0); 2]).unwrap();
        let mut force = DEFAULT_FORCE;
        for update in 0..20 {
            let sway = [big(0.0), big((update as f32 * 0.3).sin())];
            cloth.update(ClothFrame { palettes: &sway, parents: far_parents(), elapsed_ms: 16.7 }, &mut force).unwrap();
        }
        let points = cloth.current_points();
        assert_eq!(points[1], points[0], "the copy sits on the first although the world is 16 times the mesh");
    }

    #[test]
    fn only_vertices_that_sit_together_and_skin_alike_are_welded() {
        let mut rows = seam_split_rows();
        // A copy that weighs another bone is another point (the exporter never writes one), and so is one 0.02 away.
        rows[4] = vertex([1.0, 0.0, 0.0], [0.25, 0.75, 0.0], [0, 1, 0]);
        rows[7][0] += 0.02;
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &SEAM_SPLIT_TRIANGLES);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let all = links(&cloth);
        assert!(!all.contains(&(1, 4)) && !all.contains(&(2, 7)), "{all:?}");
        assert_eq!(components(8, &all), 2);
        // Across the edge of a hash cell (0.01): 0.0002 apart is the same point, 0.0202 is not.
        let rows =
            [waist([0.009_9, 0.0, 0.0]), waist([0.010_1, 0.0, 0.0]), waist([0.030_1, 0.0, 0.0]), hem([0.5, 1.0, 0.0])];
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 3, 2]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert_eq!(links(&cloth), [(0, 1), (0, 2), (0, 3), (2, 3)]);
    }

    #[test]
    fn many_vertices_in_one_place_get_one_link_each_not_a_clique() {
        let rows = vec![waist([0.0; 3]); 600];
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 1, 2]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        // The three edges of the triangle, and the first vertex of the place linked to each of the other 597.
        assert_eq!(cloth.pairs.len(), 3 + 597, "a star around the first vertex of the place");
    }

    #[test]
    fn a_cloth_without_groups_and_without_a_triangle_is_refused() {
        let rows = [hem([0.0; 3]), waist([1.0, 0.0, 0.0]), waist([0.0, 1.0, 0.0])];
        for (indices, what) in [(&[][..], "no index"), (&[0, 0, 1][..], "only a degenerate triangle")] {
            let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, indices);
            assert!(DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).is_err(), "{what}");
        }
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 1, 3]);
        let message = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).err().unwrap().to_string();
        assert!(message.contains("exceeds"), "an index past the vertices: {message}");
    }

    // ---- lengths relative to the actor and to the garment

    /// `profile` of a garment `factor` times as large: every length (and speed, per update) of it scaled.
    #[cfg(feature = "modern-physics")]
    fn scaled(profile: ClothProfile, factor: f32) -> ClothProfile {
        let mut profile = profile;
        profile.clearance *= factor;
        profile.max_push *= factor;
        if let Some(swing) = profile.swing.as_mut() {
            (swing.slack, swing.limit) = (swing.slack * factor, swing.limit * factor);
        }
        if let Some(hold) = profile.silhouette.as_mut() {
            (hold.distance, hold.rigid_near) = (hold.distance * factor, hold.rigid_near * factor);
        }
        if let Some(hold) = profile.skin.as_mut() {
            (hold.offset, hold.tightness) = (hold.offset * factor, hold.tightness * factor);
        }
        let rest = &mut profile.sleep;
        (rest.motion, rest.moved, rest.drift) = (rest.motion * factor, rest.moved * factor, rest.drift * factor);
        rest.swing = rest.swing.map(|value| value * factor);
        profile
    }

    /// A 2 x 3 ribbon hanging from two pins, 2 units between its columns and rows, beside a body capsule and over a floor, all
    /// `factor` times as large as at 1, with gravity `factor` times as strong; the pins walk 30 updates and stand 30 more. Returns
    /// the points after each of 60 updates and how many contact rounds the world moved a point in.
    #[cfg(feature = "modern-physics")]
    fn ribbon_beside_a_body(factor: f32) -> (Vec<Vec<Vec3>>, u64) {
        use crate::scene::colliders::{BASE_ACTOR_REFERENCE, Shape};
        let at = |x: f32, y: f32| [x * factor, y * factor, 0.0];
        let pin = |x: f32| vertex(at(x, 0.0), [1.0, 0.0, 0.0], [0, 0, 0]);
        let loose = |x: f32, y: f32| vertex(at(x, y), [0.5, 0.5, 0.0], [0, 1, 0]);
        let rows = [pin(-1.0), pin(1.0), loose(-1.0, -2.0), loose(1.0, -2.0), loose(-1.0, -4.0), loose(1.0, -4.0)];
        let end = 0xffff_ffff;
        let descriptor = words(&[end, end, 0, 3, end, 1, end, 2, 5, end, 3, end]);
        let (geometry, mut material) = cloth_fixture(&vertex_bytes(&rows), &descriptor);
        material.bone_names = vec!["koshi".into(), "DynamicsBone".into()];
        let profile = scaled(ClothProfile::skirt(), factor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &profile).unwrap();
        // A capsule the middle row brushes against, a floor the bottom row rests on; both clear of the pins.
        let capsule =
            Shape { a: [0.0, -6.0 * factor, -factor], b: [0.0, -2.5 * factor, -factor], radius: 1.5 * factor };
        let floor = [[-50.0 * factor, -10.0 * factor, -50.0 * factor], [50.0 * factor, -3.8 * factor, 50.0 * factor]];
        let mut world = ColliderWorld::synthetic(&[capsule], &[floor], BASE_ACTOR_REFERENCE * factor);
        let mut scratch = DEFAULT_FORCE;
        let colliders = source_colliders(far_parents(), &mut scratch, [true; 2]);
        let force = scale3(DEFAULT_FORCE, factor);
        let mut history = Vec::new();
        for update in 0..60_u8 {
            let walked = f32::from(update.min(30)) * 0.1 * factor;
            let palettes = [identity_with_x(walked), math::identity()];
            let frame = ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 50.0 };
            cloth.update_modern(frame, BodyEvent::Authoritative, force, &colliders, true, &mut world).unwrap();
            history.push(cloth.current_points().to_vec());
        }
        (history, world.stats().pushed)
    }

    /// A world, a body and a garment `k` times as large, with `k` times the gravity, move `k` times as far (the relative lengths
    /// of the collider world and the garment: contact skin, travel, settling, reaches).
    #[cfg(feature = "modern-physics")]
    #[test]
    fn a_scaled_world_and_garment_move_in_proportion() {
        let (small, pushed) = ribbon_beside_a_body(1.0);
        assert!(pushed > 20, "the fixture must touch the body and the floor, or the test proves nothing: {pushed}");
        let (large, _) = ribbon_beside_a_body(2.0);
        for (update, (small, large)) in small.iter().zip(&large).enumerate() {
            for (point, (small, large)) in small.iter().zip(large).enumerate() {
                for axis in 0..3 {
                    let expected = 2.0 * small[axis];
                    assert!(
                        (large[axis] - expected).abs() <= 1e-4 * expected.abs().max(1.0),
                        "update {update} point {point} axis {axis}: {} is not twice {}",
                        large[axis],
                        small[axis]
                    );
                }
            }
        }
    }
}
