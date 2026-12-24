//! The stateful type-6 and type-7 dress. `DynamicCloth` holds the state the original and the modern dress share (the source
//! vertices, the links, the solver points and their history) and the skeleton of an update, which decides what the update
//! is; `source` holds the stage loop of the original dress, `modern` that of the dress of `secondary_physics`, `drape` where
//! the modern dress belongs in a pose, and `derived` the links of a cloth that lists none.
use std::sync::Arc;

use openosaka_content::{GeometryDef, MaterialDef, physics::ClothProfile};
use openosaka_core::math::{self, Mat4, Vec3};

use self::derived::derived_pairs;
use self::modern::ModernCloth;
use super::helper_colliders::{Collider, ColliderParents, source_colliders, source_shape_normalize};
use super::links::{ClothPair, copy_short_seams};
use super::prepared::PreparedCloth;
use super::{BONE_INDEX_RECIPROCAL, FNV_OFFSET_BASIS, FNV_PRIME};
use crate::{SceneError, error::contract};

mod derived;
mod drape;
mod modern;
mod source;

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
/// Units of a body's step in one update that the cloth follows by itself (its links drag the loose points behind the pins):
/// a baseline point that steps this far in one update is a pop of the authoritative body (the original's rule) and a glide of a
/// presented one (the loose points are carried with the body, [`DynamicCloth::carry_with_body`]).
const FOLLOWED_STEP: f32 = 3.0;
/// [`FOLLOWED_STEP`] squared.
const SOURCE_RESET_SQUARED: f32 = FOLLOWED_STEP * FOLLOWED_STEP;
const TYPE7_SUBSTEPS: u32 = 5;
const TYPE7_FRAME_MS: f32 = 16.666666;
/// Most output buffers a garment keeps besides the current one. A frontend holds a garment's output in the frame being
/// presented, the mailbox, and the previous frame of each (and a scene's recycled vectors still name an older one), so a
/// handful rotate; a buffer past the bound is not kept, it frees with the last frame that holds it.
const SPARE_OUTPUTS: usize = 8;
/// Spare output buffers a garment makes at its first update, so that the first frames in flight rotate through them instead of
/// copying the current one ([`writable_output`]): the frames a frontend holds (see [`SPARE_OUTPUTS`]) less the current one.
/// A garment that is never worn is never updated and keeps its output alone.
const PREPARED_SPARES: usize = 4;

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

/// One vertex of the cloth geometry as the source stores it: position, normal and up to three bone lanes.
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

/// Stateful type6/type7 CPU deformation for one parsed source HGM geometry/material pair.
///
/// Construct this only for a selected, present dynamic garment. Optional clothing
/// absence is represented by the caller not constructing or updating this solver.
pub struct DynamicCloth {
    vertices: Vec<SourceVertex>,
    pairs: Vec<ClothPair>,
    dynamic_bone: usize,
    max_vertex_bone: usize,
    stride: usize,
    lanes: usize,
    points: Vec<Vec3>,
    previous: Vec<Vec3>,
    current_baseline: Vec<Vec3>,
    previous_baseline: Vec<Vec3>,
    output_vertices: Arc<Vec<u8>>,
    /// Output buffers that frames held when the garment moved on to another: every one has the bytes of the current
    /// buffer except the positions and normals, which the next write replaces, so the garment writes into one that no
    /// frame holds any more instead of copying the current one.
    spare_outputs: Vec<Arc<Vec<u8>>>,
    previous_colliders: Option<[Collider; 6]>,
    initialized: bool,
    /// `dynamic_weight > 0`: the only points a contact may move (pins never move).
    loose: Vec<bool>,
    /// The state only the modern dress keeps (`secondary_physics`); the original dress never reads it.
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
        let (stride, lanes) = match material.source_type {
            CLOTH_TYPE6 => (TYPE6_STRIDE, TYPE6_LANES),
            CLOTH_TYPE7 => (TYPE7_STRIDE, TYPE7_LANES),
            other => {
                return Err(contract(format!(
                    "{}/{}: expected type6 or type7 material, found type{other}",
                    material.name, geometry.name
                )));
            }
        };
        let cloth = material.cloth.as_ref().ok_or_else(|| {
            contract(format!(
                "{}/{}: type{} material has no cloth groups",
                material.name, geometry.name, material.source_type
            ))
        })?;
        let dynamic_bone =
            material.bone_names.iter().position(|name| *name == cloth.dynamics_bone).ok_or_else(|| {
                contract(format!(
                    "{}/{}: type{} material has no {} handle",
                    material.name, geometry.name, material.source_type, cloth.dynamics_bone
                ))
            })?;
        if geometry.stride as usize != stride {
            return Err(contract(format!(
                "{}/{}: type{} source geometry must have {stride}-byte vertices, found {}",
                material.name, geometry.name, material.source_type, geometry.stride
            )));
        }
        let vertex_bytes = &geometry.vertex_bytes;
        let count = usize::try_from(geometry.vertex_count).map_err(|_| {
            contract(format!("{}/{}: vertex count does not fit this target", material.name, geometry.name))
        })?;
        if count == 0 || vertex_bytes.len() != count * stride {
            return Err(contract(format!(
                "{}/{}: type{} vertex span has {} bytes for {count} {stride}-byte vertices",
                material.name,
                geometry.name,
                material.source_type,
                vertex_bytes.len()
            )));
        }

        let vertices = Self::parse_vertices(geometry, material, vertex_bytes, count, stride, lanes, dynamic_bone)?;
        let max_vertex_bone =
            vertices.iter().flat_map(|vertex| vertex.bones[..vertex.lanes].iter().copied()).max().unwrap_or(0);

        let pairs = Self::build_pairs(geometry, material, &vertices, &cloth.groups, count)?;

        let output_vertices = Arc::new(vertex_bytes.to_vec());
        let loose = vertices.iter().map(|vertex| vertex.dynamic_weight > 0.0).collect();
        let modern = ModernCloth::new(&vertices, &pairs, geometry.triangles_iter().collect(), profile);
        Ok(Self {
            points: vec![[0.0; 3]; count],
            previous: vec![[0.0; 3]; count],
            current_baseline: vec![[0.0; 3]; count],
            previous_baseline: vec![[0.0; 3]; count],
            vertices,
            pairs,
            dynamic_bone,
            max_vertex_bone,
            stride,
            lanes,
            output_vertices,
            spare_outputs: Vec::new(),
            previous_colliders: None,
            previous_dynamic: math::IDENTITY,
            initialized: false,
            loose,
            modern,
        })
    }

    fn parse_vertices(
        geometry: &GeometryDef,
        material: &MaterialDef,
        vertex_bytes: &[u8],
        count: usize,
        stride: usize,
        lanes: usize,
        dynamic_bone: usize,
    ) -> Result<Vec<SourceVertex>, SceneError> {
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
                    return Err(contract(format!(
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
                return Err(contract(format!(
                    "{}/{} vertex {vertex_index}: non-finite source type{} position, normal, or weight",
                    material.name, geometry.name, material.source_type
                )));
            }
            vertices.push(vertex);
        }
        Ok(vertices)
    }

    fn build_pairs(
        geometry: &GeometryDef,
        material: &MaterialDef,
        vertices: &[SourceVertex],
        groups: &[Vec<u32>],
        count: usize,
    ) -> Result<Vec<ClothPair>, SceneError> {
        let pairs = if groups.is_empty() {
            derived_pairs(geometry, material, vertices)?
        } else {
            let mut pairs = Vec::with_capacity(groups.iter().map(Vec::len).sum());
            for (group, targets) in groups.iter().enumerate() {
                for &target in targets {
                    let target = target as usize;
                    if group >= count || target >= count {
                        return Err(contract(format!(
                            "{}/{}: type{} cloth link ({group},{target}) exceeds {count} source vertices",
                            material.name, geometry.name, material.source_type
                        )));
                    }
                    pairs.push(ClothPair { a: group, b: target, weight: 0.5, rest_length: 0.0, welded: false });
                }
            }
            if groups.len() != count || pairs.is_empty() {
                return Err(contract(format!(
                    "{}/{}: type{} cloth has {} groups and {} links for {count} vertices",
                    material.name,
                    geometry.name,
                    material.source_type,
                    groups.len(),
                    pairs.len()
                )));
            }
            pairs
        };
        Ok(pairs)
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
        self.initialize_with_pose(palettes, None)
    }

    /// Generates cold output, with the lap drape when modern secondary physics supplies the rig pose.
    pub(crate) fn initialize_with_pose(
        &mut self,
        palettes: &[Mat4],
        parents: Option<ColliderParents>,
    ) -> Result<(), SceneError> {
        self.validate_palettes(palettes)?;
        for (index, vertex) in self.vertices.iter().enumerate() {
            self.current_baseline[index] = skinned_position(vertex, palettes, self.dynamic_bone, true);
        }
        self.seed_points(palettes);
        if let Some(parents) = parents {
            self.hang_at_rest(&ClothFrame { palettes, parents, elapsed_ms: 0.0 });
        }
        self.previous.copy_from_slice(&self.points);
        let output = writable_output(&mut self.output_vertices, &mut self.spare_outputs);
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
                if pair.welded { 0.0 } else { math::length(math::sub(self.points[pair.a], self.points[pair.b])) };
        }
        self.modern.seeded(&self.pairs);
        self.previous_baseline.copy_from_slice(&self.current_baseline);
    }

    fn validate_palettes(&self, palettes: &[Mat4]) -> Result<(), SceneError> {
        if self.dynamic_bone >= palettes.len() {
            return Err(contract(format!(
                "type7 palette has {} matrices but DynamicsBone requires slot {}",
                palettes.len(),
                self.dynamic_bone
            )));
        }
        if self.max_vertex_bone >= palettes.len() {
            for vertex in &self.vertices {
                for &bone in &vertex.bones[..vertex.lanes] {
                    if bone >= palettes.len() {
                        return Err(contract(format!(
                            "cloth palette has {} matrices but source vertex selects bone {bone}",
                            palettes.len()
                        )));
                    }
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
            let swung = math::sub(
                math::transform_position(vertex.position, dynamic),
                math::transform_position(vertex.position, &self.previous_dynamic),
            );
            let moved = math::add(
                math::sub(self.current_baseline[index], self.previous_baseline[index]),
                math::scale(swung, vertex.dynamic_weight),
            );
            self.points[index] = math::add(self.points[index], moved);
            self.previous[index] = math::add(self.previous[index], moved);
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
            return Err(contract("type7 elapsed milliseconds must be finite".into()));
        }
        self.validate_palettes(frame.palettes)?;

        for (index, vertex) in self.vertices.iter().enumerate() {
            self.current_baseline[index] = skinned_position(vertex, frame.palettes, self.dynamic_bone, true);
        }

        let mut outcome = ClothUpdate { reset: false, temporal_stage_count: 0 };
        if !self.initialized {
            self.spare_outputs.reserve(SPARE_OUTPUTS);
            self.spare_outputs.extend(
                (self.spare_outputs.len()..PREPARED_SPARES).map(|_| Arc::new(Vec::clone(&self.output_vertices))),
            );
            self.seed_points(frame.palettes);
            self.previous.copy_from_slice(&self.points);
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
                    self.points[index] =
                        math::add(self.current_baseline[index], math::scale(dynamic, vertex.dynamic_weight));
                }
                behave(self, Stage::Settle);
            } else {
                if glide && stepped {
                    self.carry_with_body(&frame.palettes[self.dynamic_bone]);
                }
                let steps = type7_stage_count(frame.elapsed_ms);
                outcome.temporal_stage_count = steps;
                let Some(previous) = self.previous_colliders else {
                    return Err(contract("type7 cloth lost its prior source collider state".into()));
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
            let output_vertices = writable_output(&mut self.output_vertices, &mut self.spare_outputs);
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
        PreparedCloth::new(Arc::clone(&self.output_vertices))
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
    /// Returns an error if the palette does not contain the dynamic bone.
    pub fn carried_points(&self, palettes: &[Mat4]) -> Result<Vec<Vec3>, SceneError> {
        let dynamic = palettes.get(self.dynamic_bone).ok_or_else(|| {
            contract(format!(
                "type7 palette has {} matrices but DynamicsBone requires slot {}",
                palettes.len(),
                self.dynamic_bone
            ))
        })?;
        Ok(self
            .vertices
            .iter()
            .zip(&self.current_baseline)
            .map(|(vertex, baseline)| {
                math::add(
                    *baseline,
                    math::scale(math::transform_position(vertex.position, dynamic), vertex.dynamic_weight),
                )
            })
            .collect())
    }

    /// The links the solver holds as undirected point pairs, smaller index first (tests compare the source's groups with the
    /// derived ones).
    #[cfg(test)]
    pub(crate) fn undirected_links(&self) -> std::collections::BTreeSet<(usize, usize)> {
        self.pairs.iter().map(|pair| (pair.a.min(pair.b), pair.a.max(pair.b))).collect()
    }

    /// Complete generated source buffer in the garment's vertex layout (56 bytes for type 6, 60 for type 7).
    pub fn output_vertices(&self) -> &[u8] {
        self.output_vertices.as_slice()
    }

    /// FNV-1a over the initialized flag, solver points, baselines, and previous helper colliders.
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

fn baseline_reset(previous: &[Vec3], current: &[Vec3]) -> bool {
    baseline_stepped(previous, current, SOURCE_RESET_SQUARED)
}

/// Some baseline point moved at least `squared_units.sqrt()` units between two updates.
fn baseline_stepped(previous: &[Vec3], current: &[Vec3], squared_units: f32) -> bool {
    previous.iter().zip(current).any(|(old, new)| {
        let moved = math::sub(*new, *old);
        math::dot(moved, moved) >= squared_units
    })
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
        result = math::add(result, math::scale(position, vertex.weights[lane]));
    }
    result
}

/// Source normal blend: type6 normalizes lanes 0+1 once; type7 normalizes again after adding lane 2.
fn skinned_normal(vertex: &SourceVertex, palettes: &[Mat4]) -> Vec3 {
    let first = math::transform_normal(vertex.normal, &palettes[vertex.bones[0]]);
    let second = math::transform_normal(vertex.normal, &palettes[vertex.bones[1]]);
    let weighted = math::add(math::scale(first, vertex.weights[0]), math::scale(second, vertex.weights[1]));
    let normal = source_shape_normalize(weighted);
    if vertex.lanes == 2 {
        return normal;
    }
    let third = math::transform_normal(vertex.normal, &palettes[vertex.bones[2]]);
    source_shape_normalize(math::add(normal, math::scale(third, vertex.weights[2])))
}

/// The buffer the next output of a garment is written to: `current` while no frame holds it, otherwise the garment moves on
/// to a spare that no frame holds (the only copy is the first time the frames in flight outnumber the buffers). Every
/// vertex's position and normal is written afterwards and no other byte of an output ever changes, so a spare is the output
/// a copy of `current` would be.
fn writable_output<'a>(current: &'a mut Arc<Vec<u8>>, spares: &mut Vec<Arc<Vec<u8>>>) -> &'a mut Vec<u8> {
    if Arc::get_mut(current).is_none() {
        let idle = spares.iter_mut().position(|spare| Arc::get_mut(spare).is_some());
        let next = match idle {
            Some(at) => spares.swap_remove(at),
            None => Arc::new(Vec::clone(current)),
        };
        let held = std::mem::replace(current, next);
        if spares.len() < SPARE_OUTPUTS {
            spares.push(held);
        }
    }
    Arc::make_mut(current)
}

fn write_vertex_vector(output: &mut [u8], offset: usize, value: Vec3) {
    let bytes = value.map(f32::to_le_bytes);
    output[offset..offset + size_of_val(&bytes)].copy_from_slice(bytes.as_flattened());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::DEFAULT_FORCE;
    use crate::physics::hair::{HAIR_ANCHORS, HAIR_DAMPING};
    use crate::physics::tests::{
        cloth_fixture, far_parents, geometry, hair_fixture, helper_parent, identity_with_x, material, vertex,
        vertex_bytes, words,
    };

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
        cloth.initialize(&[identity_with_x(2.0), math::IDENTITY]).unwrap();
        assert_eq!(cloth.current_points(), cloth.previous_points());
        let outcome = cloth
            .update(
                ClothFrame {
                    palettes: &[identity_with_x(2.0), math::IDENTITY],
                    parents: far_parents(),
                    elapsed_ms: 50.0,
                },
                &mut force,
            )
            .unwrap();
        assert_eq!(outcome.temporal_stage_count, 0);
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
        let palettes = [math::IDENTITY; 2];
        let cold = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 50.0 }, &mut force).unwrap();
        assert_eq!(cold.temporal_stage_count, 0);
        assert_ne!(force, DEFAULT_FORCE, "helper side effect precedes cold seed");
        let cold_force = force;
        parents.leg_r1 = helper_parent(1, [-12.0, 4.0, 3.0]);
        let moved = [math::IDENTITY, identity_with_x(4.0)];
        let reset = cloth.update(ClothFrame { palettes: &moved, parents, elapsed_ms: 50.0 }, &mut force).unwrap();
        assert!(reset.reset);
        assert_eq!(reset.temporal_stage_count, 0);
        assert_ne!(force, cold_force, "reset must still run the right-leg producer");
        let produced = force;
        let mut hair = hair_fixture();
        let anchors = HAIR_ANCHORS.map(|index| hair.points()[index]);
        hair.integrate_step(anchors, force);
        let first = hair.points()[2];
        assert_eq!(first, math::add([2.0, 0.0, 0.0], produced.map(|value| value / 5.0)));
        // A subsequent nonpositive producer is not an engine flush.
        cloth.update(ClothFrame { palettes: &moved, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
        assert_eq!(force, produced);
        hair.integrate_step(anchors, force);
        let delta =
            math::add(math::scale(math::sub(first, [2.0, 0.0, 0.0]), HAIR_DAMPING), produced.map(|value| value / 5.0));
        assert_eq!(hair.points()[2], math::add(first, delta), "later callback hair consumes the same shared force");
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
        let palettes = [math::IDENTITY; 2];
        let mut force = DEFAULT_FORCE;
        cloth.update(ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 0.0 }, &mut force).unwrap();
        let mut parents = far_parents();
        parents.leg_r1 = helper_parent(1, [3.0, 4.0, 12.0]);
        let outcome = cloth.update(ClothFrame { palettes: &palettes, parents, elapsed_ms: 0.0 }, &mut force).unwrap();
        assert_eq!(outcome.temporal_stage_count, 1);
        assert_ne!(force, DEFAULT_FORCE);
        for (index, point) in cloth.current_points().iter().enumerate() {
            let expected = math::add([index as f32, 0.0, 0.0], force.map(|value| value / 5.0));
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
        let (cy, cz, radius) = (0.158, 0.103_f32, 0.45);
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
        parents.koshi = math::IDENTITY;
        let palettes = [math::IDENTITY; 2];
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
        let incomplete = [openosaka_core::math::IDENTITY];
        assert!(
            cloth
                .update(ClothFrame { palettes: &incomplete, parents: far_parents(), elapsed_ms: 0.0 }, &mut force)
                .is_err()
        );
        let complete = [openosaka_core::math::IDENTITY; 2];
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
        let initial_palettes = [openosaka_core::math::IDENTITY, openosaka_core::math::IDENTITY];
        cloth
            .update(ClothFrame { palettes: &initial_palettes, parents: far_parents(), elapsed_ms: 0.0 }, &mut force)
            .unwrap();
        let previous = cloth.previous_points().to_vec();
        let moved_palettes = [openosaka_core::math::IDENTITY, identity_with_x(4.0)];

        let outcome = cloth
            .update(ClothFrame { palettes: &moved_palettes, parents: far_parents(), elapsed_ms: 50.0 }, &mut force)
            .unwrap();

        assert!(outcome.reset);
        assert_eq!(outcome.temporal_stage_count, 0);
        assert_eq!(cloth.previous_points(), previous);
        assert_eq!(cloth.output_vertices().len(), 2 * 60);
    }

    /// `update_source` (the original dress, which has no collider world), whichever features are compiled.
    pub(super) fn update_without_contacts(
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
            let cold = [openosaka_core::math::IDENTITY; 2];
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
                let palettes = [openosaka_core::math::IDENTITY, identity_with_x(x)];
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
            let cold = [openosaka_core::math::IDENTITY; 2];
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
        for palette in [&moved[..0], &moved[..1]] {
            assert!(cloth.carried_points(palette).is_err(), "missing dynamic-bone palette must be rejected");
        }
        let carried = cloth.carried_points(&moved).unwrap();
        assert_eq!(carried.len(), 2);
        assert!((carried[0][0] - 7.0).abs() < 1e-5, "the pinned point is at its baseline: {:?}", carried[0]);
        assert!((carried[1][0] - 8.0).abs() < 1e-5, "the loose point rides with the body: {:?}", carried[1]);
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

    #[test]
    fn an_output_a_frame_holds_is_never_written_and_a_released_one_is_reused() {
        let bytes = vertex_bytes(&[
            vertex([0.0; 3], [1.0, 0.0, 0.0], [0, 1, 0]),
            vertex([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0, 1, 0]),
        ]);
        let descriptor = words(&[1, u32::MAX, u32::MAX]);
        let (geometry, material) = cloth_fixture(&bytes, &descriptor);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let mut force = DEFAULT_FORCE;
        let mut update = |cloth: &mut DynamicCloth, shift: f32| {
            let palettes = [math::IDENTITY, identity_with_x(shift)];
            cloth
                .update(ClothFrame { palettes: &palettes, parents: far_parents(), elapsed_ms: 50.0 }, &mut force)
                .unwrap();
        };
        update(&mut cloth, 0.0);
        let first = cloth.output_vertices().as_ptr();

        // A frame holds the output: the next update writes another buffer and leaves the held one as it was.
        let shown = cloth.prepared_output();
        let held = shown.output_vertices().to_vec();
        update(&mut cloth, 4.0);
        assert_eq!(shown.output_vertices(), held, "a held output does not change");
        assert_ne!(cloth.output_vertices(), held, "the garment moved");
        assert_ne!(cloth.output_vertices().as_ptr(), first);

        // Frames come and go: the buffers rotate among the ones the garment made when it was built (the current output and its
        // spares), and none is allocated or copied.
        drop(shown);
        let mut seen: std::collections::HashSet<*const u8> = [first, cloth.output_vertices().as_ptr()].into();
        for step in 0..32 {
            let shown = cloth.prepared_output();
            update(&mut cloth, 8.0 + step as f32);
            seen.insert(cloth.output_vertices().as_ptr());
            drop(shown);
        }
        assert!(
            seen.len() <= 1 + PREPARED_SPARES,
            "{} buffers for a garment made with {PREPARED_SPARES} spares",
            seen.len()
        );
    }
}
