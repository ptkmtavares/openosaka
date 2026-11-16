//! The stateful type-6 and type-7 dress. `DynamicCloth` holds the state the original and the modern dress share (the source
//! vertices, the links, the solver points and their history) and the skeleton of an update, which decides what the update
//! is; `source` holds the stage loop of the original dress, `modern` that of the dress of `secondary_physics`, and `derived`
//! the links of a cloth that lists none.
use std::sync::Arc;

use openosaka_content::{GeometryDef, MaterialDef, physics::ClothProfile};
use openosaka_core::math::{self, Mat4, Vec3};

use self::derived::derived_pairs;
use self::modern::ModernCloth;
use super::helpers::{Collider, ColliderParents, source_colliders, source_shape_normalize};
use super::links::{ClothPair, copy_short_seams};
use super::prepared::PreparedCloth;
use super::{BONE_INDEX_RECIPROCAL, FNV_OFFSET_BASIS, FNV_PRIME};
use crate::{SceneError, error::contract};

mod derived;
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
const TYPE7_FRAME_MS: f32 = f32::from_bits(0x4185_5555);
/// Most output buffers a garment keeps besides the current one. A frontend holds a garment's output in the frame being
/// presented, the mailbox, and the previous frame of each (and a scene's recycled vectors still name an older one), so a
/// handful rotate; a buffer past the bound is not kept, it frees with the last frame that holds it.
const SPARE_OUTPUTS: usize = 8;
/// Spare output buffers a garment makes when it is built, so that the first frames in flight rotate through them instead of
/// copying the current one ([`writable_output`]): the frames a frontend holds (see [`SPARE_OUTPUTS`]) less the current one.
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
                    geometry.name, material.name
                )));
            }
        };
        let cloth = material.cloth.as_ref().ok_or_else(|| {
            contract(format!(
                "{}/{}: type{} material has no cloth groups",
                geometry.name, material.name, material.source_type
            ))
        })?;
        let dynamic_bone =
            material.bone_names.iter().position(|name| *name == cloth.dynamics_bone).ok_or_else(|| {
                contract(format!(
                    "{}/{}: type{} material has no {} handle",
                    geometry.name, material.name, material.source_type, cloth.dynamics_bone
                ))
            })?;
        if geometry.stride as usize != stride {
            return Err(contract(format!(
                "{}/{}: type{} source geometry must have {stride}-byte vertices, found {}",
                material.name, geometry.name, material.source_type, geometry.stride
            )));
        }
        let vertex_bytes = geometry.selected_vertices();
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

        let pairs = if cloth.groups.is_empty() {
            derived_pairs(geometry, material, &vertices)?
        } else {
            let mut pairs = Vec::with_capacity(cloth.groups.iter().map(Vec::len).sum());
            for (group, targets) in cloth.groups.iter().enumerate() {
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
            if cloth.groups.len() != count || pairs.is_empty() {
                return Err(contract(format!(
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
        let mut spare_outputs = Vec::with_capacity(SPARE_OUTPUTS);
        spare_outputs.extend((0..PREPARED_SPARES).map(|_| Arc::new(vertex_bytes.to_vec())));
        let loose = vertices.iter().map(|vertex| vertex.dynamic_weight > 0.0).collect();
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
            spare_outputs,
            previous_colliders: None,
            previous_dynamic: math::identity(),
            initialized: false,
            loose,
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
        self.previous.copy_from_slice(&self.points);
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
    pub fn carried_points(&self, palettes: &[Mat4]) -> Vec<Vec3> {
        let dynamic = &palettes[self.dynamic_bone];
        self.vertices
            .iter()
            .zip(&self.current_baseline)
            .map(|(vertex, baseline)| {
                math::add(
                    *baseline,
                    math::scale(math::transform_position(vertex.position, dynamic), vertex.dynamic_weight),
                )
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
    for (axis, scalar) in value.into_iter().enumerate() {
        let start = offset + axis * 4;
        output[start..start + 4].copy_from_slice(&scalar.to_le_bytes());
    }
}

#[cfg(test)]
mod tests;
