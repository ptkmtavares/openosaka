use super::{
    AuthoritativePose, BodyEvent, BodyMesh, BodyWitness, CLEAR_ARGB, CLEAR_DEPTH, CLOTH_TYPE6, CLOTH_TYPE7,
    CameraController, CameraInput, CameraMatrices, CameraMode, CameraProjection, ClothFrame, ColliderParents,
    ColliderWorld, DynamicCloth, EndingScene, FNV_OFFSET_BASIS, FNV_PRIME, FramePool, GarmentCost, GeometryDef,
    HAIR_ANCHORS, HAIR_FREE, HAIR_NAMES, HAIR_OVERRIDES, HAIR_SUBSTEPS, Hair, HashMap, IN_FLIGHT, Mat4, MaterialDef,
    MeshDef, ModernHair, NEXT_SCENE_PRODUCER_ID, NodeReference, OSAKA_ROOT_SCALE, Ordering, Penetration, PoseNodeId,
    PoseState, PoseWrite, PreparedCloth, PreparedDraw, PreparedLight, PreparedScene, QueuePass, QueuedSceneEntry,
    Reprojection, ResolvedSceneQueue, RetainedUi, SceneAssets, SceneError, SceneSetup, SecondaryStats, ShaderFamily,
    ShopClips, ShopScene, StrandClearance, SubmeshDef, UiKind, UiLayout, Vec3, VertexSource, append_actor_scene_queues,
    append_asset_scene_queues, argb_rgba, camera_chain, contract, depth_bucket, derive_strand_clearance, math,
    primitive, resolve_pose_node, resolve_time_of_day_gate, shader_family, shader_rows, shop, strip_instance_suffix,
};
use crate::Catalog;
use openosaka_rules::tables::FADES;

use crate::physics::wind::Wind;

mod build;
mod fan;
mod hit;
mod observe;
mod pass;
mod prepare;
mod shown;
pub(super) mod speech;
mod templates;
use fan::Fan;
pub use observe::{ClothShape, ClothView};
use templates::{DrawKey, MatrixSpace, PrepareCache, TemplateInputs};

/// Capacity hint for the appearance texture overrides (one per garment or body material).
const APPEARANCE_TEXTURES_HINT: usize = 16;
/// Height added to the actor's world origin to form the camera's tracked candidate (`00445762`).
const CAMERA_CANDIDATE_LIFT: f32 = 30.0;
/// The nine hair guides the solver moves (all but the seven anchored roots), in guide order.
const HAIR_GUIDES_OBSERVED: [usize; 9] = {
    let mut guides = [0; 9];
    let (mut filled, mut guide) = (0, 0);
    while guide < HAIR_NAMES.len() {
        let mut anchored = false;
        let mut slot = 0;
        while slot < HAIR_ANCHORS.len() {
            if HAIR_ANCHORS[slot] == guide {
                anchored = true;
            }
            slot += 1;
        }
        if !anchored {
            guides[filled] = guide;
            filled += 1;
        }
        guide += 1;
    }
    assert!(filled == guides.len());
    guides
};

pub(super) struct AutonomousCloth {
    pub(super) asset_index: usize,
    pub(super) geometry_index: usize,
    pub(super) solver: DynamicCloth,
    bones: Vec<PoseNodeId>,
    palette_scratch: Vec<Mat4>,
}

impl AutonomousCloth {
    /// Whether the garment is drawn: a queue row of its model draws its geometry and the row's transform is render
    /// enabled. A hidden garment's cloth keeps its last state.
    fn is_drawn(
        &self,
        queue: &[ResolvedSceneQueue<'_>],
        assets: &SceneAssets,
        pose: &PoseState<'_>,
    ) -> Result<bool, SceneError> {
        for entry in queue.iter().filter(|entry| entry.asset_index == self.asset_index) {
            let mesh = &assets.assets[entry.asset_index].model.meshes[entry.mesh_index];
            if entry.submeshes.iter().any(|&submesh| mesh.submeshes[submesh].geometry_index == self.geometry_index)
                && pose.render_enabled(entry.transform_node)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

struct ModVariant<'source> {
    clip: crate::animation::CachedClip<'source>,
    name: &'source str,
    period: f32,
    end: u32,
}

struct ModAnimation<'source> {
    family: String,
    ticks: u32,
    total: std::num::NonZeroU32,
    variants: Vec<ModVariant<'source>>,
    rest: Vec<(PoseNodeId, usize, f32)>,
    ordinal: Option<u64>,
    selected: usize,
}

impl<'source> ModAnimation<'source> {
    fn new(
        id: &str,
        cycle: &openosaka_content::mods::AnimationCycle,
        clips: &'source [openosaka_content::anim::ClipGroup],
        pose: &PoseState<'_>,
        asset: usize,
    ) -> Result<Self, SceneError> {
        let mut variants = Vec::with_capacity(clips.len());
        let mut rest = Vec::new();
        let mut total = 0u32;
        if clips.len() != cycle.variants.len() {
            return Err(contract(format!("decoration {id}: clip count does not match variants")));
        }
        for (variant, clip) in cycle.variants.iter().zip(clips) {
            total = total
                .checked_add(u32::from(variant.weight.get()))
                .ok_or_else(|| contract(format!("decoration {id}: animation weights overflow")))?;
            let cached = crate::animation::CachedClip::new(clip, pose, asset)?;
            for control in cached.controls() {
                if let crate::animation::CachedTarget::Scalar { node, component } = control.target
                    && !rest.iter().any(|&(existing, scalar, _)| existing == node && scalar == component)
                {
                    rest.push((node, component, pose.local_scalars(node)?[component]));
                }
            }
            variants.push(ModVariant { clip: cached, name: &clip.name, period: clip.period, end: total });
        }
        let total = std::num::NonZeroU32::new(total)
            .ok_or_else(|| contract(format!("decoration {id}: empty animation cycle")))?;
        Ok(Self {
            family: format!("decor/{}", id.replace(':', "/")),
            ticks: cycle.ticks.get(),
            total,
            variants,
            rest,
            ordinal: None,
            selected: 0,
        })
    }
}

fn hair_reach_world(head: &Mat4, guides: [Vec3; 7]) -> Result<f32, SceneError> {
    math::inverse(head)?;
    let origin = math::transform_position([0.0; 3], head);
    Ok(guides.into_iter().map(|guide| math::length(math::sub(guide, origin))).fold(0.0, f32::max))
}

fn variant_for_ticket(mut ends: impl Iterator<Item = u32>, ticket: u32) -> Option<usize> {
    ends.position(|end| ticket < end)
}

/// Clip query time of a decoration animation at engine callback `tick`: the cycle of `ticks` callbacks retimes the
/// clip's `period`.
fn animation_query(tick: u64, ticks: u32, period: f32) -> f32 {
    let ticks = u64::from(ticks);
    period * ((tick % ticks) as f32 / ticks as f32)
}

impl AutonomousScene<'_> {
    /// Samples decoration animation at an engine callback tick without using the simulation RNG.
    pub fn sample_mod_animations(&mut self, seed: u32, tick: u64) -> Result<(), SceneError> {
        for animation in &mut self.mod_animations {
            let ordinal = tick / u64::from(animation.ticks);
            if animation.ordinal != Some(ordinal) {
                let ticket =
                    openosaka_content::mods::animation_ticket(seed, &animation.family, ordinal, animation.total);
                animation.selected =
                    variant_for_ticket(animation.variants.iter().map(|variant| variant.end), ticket)
                        .ok_or_else(|| contract("decoration animation ticket outside weight table".into()))?;
                for &(node, component, value) in &animation.rest {
                    self.pose.set_component(node, component, value)?;
                }
                animation.ordinal = Some(ordinal);
            }
            let variant = &animation.variants[animation.selected];
            let query = animation_query(tick, animation.ticks, variant.period);
            variant.clip.apply_group(&mut self.pose, variant.name, query)?;
        }
        Ok(())
    }
}

/// Stateful pose-driven scene preparation that does not replay fixture callbacks.
///
/// `setup` holds the executable constants of the original's constructors; no capture is read. Each [`update`](Self::update)
/// applies simulation inputs, [`advance_pass`](Self::advance_pass) advances
/// camera/cloth preparation on callback one, and [`prepare`](Self::prepare)
/// builds repeatable draw data without advancing those solvers. Call
/// [`finish_pass`](Self::finish_pass) only after all catch-up callbacks.
pub struct AutonomousScene<'source> {
    pub(crate) catalog: &'source Catalog<'source>,
    pub(crate) assets: &'source SceneAssets,
    producer_id: u64,
    revision: u64,
    pub(crate) epoch: u64,
    pub(crate) pose: PoseState<'source>,
    pub(super) osaka_asset: usize,
    mod_animations: Vec<ModAnimation<'source>>,
    /// The roots of the bound accessories' models, by accessory key.
    bound_accessories: Vec<(&'source str, PoseNodeId)>,
    /// The root each room decoration hangs under, by its id.
    decor_roots: Vec<(&'source str, PoseNodeId)>,
    /// The speech balloon that shows.
    speech: Option<speech::SpeechState<'source>>,
    /// The element of the mods' props by asset index; empty without props.
    prop_roots: Vec<Option<PoseNodeId>>,
    actor_root: PoseNodeId,
    osaka_root: PoseNodeId,
    /// OSAKA transform indices from koshi up through every animated ancestor, and the static node above them.
    camera_chain: Vec<usize>,
    camera_tail: Option<PoseNodeId>,
    pub(crate) camera: CameraController,
    previous_camera_candidate: Option<Vec3>,
    held_texture_selector: HashMap<&'source str, f32>,
    appearance_textures: HashMap<&'source str, &'source str>,
    /// The texture overrides before the latest [`Self::set_appearance`], to tell whether it changed them.
    appearance_previous: HashMap<&'source str, &'source str>,
    /// What `prepare` keeps between passes; see [`PrepareCache`].
    cache: PrepareCache<'source>,
    /// The pose nodes each wardrobe gate name of [`Self::set_appearance`] resolves to, in the order the gates arrive, with the
    /// name they were resolved for: the names are stable slices, so a gate comes as the same slice every update and is looked up
    /// by name (a hash of the string in every asset) once.
    appearance_nodes: Vec<(&'source str, Vec<PoseNodeId>)>,
    pub(crate) current_camera: Option<CameraMatrices>,
    has_update: bool,
    pub(crate) queue: Vec<ResolvedSceneQueue<'source>>,
    queued: Vec<QueuedSceneEntry>,
    light_node: PoseNodeId,
    palette_scratch: Vec<Mat4>,
    /// Collider world and the modern hair of `secondary_physics`; `None` = off (the Original secondary motion,
    /// bit-identical).
    secondary: Option<(ColliderWorld, ModernHair)>,
    pub(super) hair_state: HairState,
    pub(super) garments: GarmentState,
    pub(crate) overlays: Overlays<'source>,
    pub(crate) gates: Gates,
    /// The screen fade the picture of the room is multiplied by.
    fade: Option<[f32; 3]>,
}

pub(super) struct HairState {
    pub(super) head: PoseNodeId,
    pub(super) hair_nodes: [PoseNodeId; 16],
    pub(super) hair: Hair,
    pub(super) secondary_force: Vec3,
    pub(super) hair_override_at_consume: [bool; 7],
    /// Head world of the last `update`, for the read-only head-local guide view.
    pub(super) hair_head_world: Mat4,
    /// Every hair guide at construction, in the frame of the head: the rest pose of the modern hair.
    pub(super) hair_rest_in_head: [Vec3; 16],
    /// Parent-chain memo of one `update`'s head/hair-anchor forward kinematics.
    pub(super) fk_memo: Vec<(usize, Mat4)>,
    /// The electric fan whose wind the modern hair feels; `None` without its model.
    fan: Option<Fan>,
    /// The air the modern hair feels: the fan's, then the winds of the mods that blow.
    winds: Vec<Wind>,
}

pub(super) struct GarmentState {
    pub(super) cloths: Vec<AutonomousCloth>,
    pub(super) cloth_parents: [PoseNodeId; 3],
    /// How the presented pose of the latest `update` relates to the authoritative one: what every cloth update of that pose
    /// is told ([`BodyEvent`]).
    pub(super) body: BodyEvent,
}

pub(crate) struct Overlays<'source> {
    pub(crate) shop: Option<ShopScene<'source>>,
    pub(crate) ending: Option<EndingScene<'source>>,
    /// Camera of the ending smoke for the current pass and the one captured before the latest camera update.
    pub(crate) smoke_camera: Option<CameraMatrices>,
    pub(crate) pre_update_camera: Option<CameraMatrices>,
}

pub(crate) struct Gates {
    pub(crate) time_of_day_vectors: [[f32; 4]; 4],
    pub(crate) fade_gate_nodes: [Option<PoseNodeId>; FADES],
    pub(crate) item_gate_nodes: Vec<Option<PoseNodeId>>,
}

impl<'source> AutonomousScene<'source> {
    /// Applies the `secondary_physics` setting at any time: builds (or drops) the collider world from the current pose
    /// and queue and the modern hair, so a change while running restarts their state (the garments' cost and solver too).
    /// With it the shared modern solver drives the hair (and the dress); without it the original solvers run untouched.
    /// Fails with a `SceneError` when a target of a base model's physics descriptor is missing. A collider a mod model's
    /// descriptor names and the model lacks is skipped; the returned lines (`warning: <layer>/<model>: collider <what>
    /// skipped: <reason>`, one per skipped collider, empty when off) are for the caller to print once per world it keeps, on
    /// stderr (stdout belongs to the MCP server).
    pub fn set_secondary_physics(&mut self, on: bool) -> Result<Vec<String>, SceneError> {
        let mut lines = Vec::new();
        self.secondary = if on {
            let (world, skipped) = ColliderWorld::new(self.assets, &self.pose, &self.queue, self.osaka_asset)?;
            lines = skipped.iter().map(ToString::to_string).collect();
            let actor = &self.assets.assets[self.osaka_asset];
            let clearance =
                match openosaka_content::physics::effective(&actor.model).hair.and_then(|hair| hair.strand_radii) {
                    Some(radii) => StrandClearance::from_radii(radii),
                    None => {
                        let clearance =
                            derive_strand_clearance(self.assets, &self.pose, self.osaka_asset, self.hair_state.head)?;
                        if clearance.is_empty() {
                            // No strand carries a strip vertex: the hair would have no clearance at all.
                            let reason =
                                "no skinned hair vertex was found to derive the strand half-widths from".to_string();
                            if actor.is_base() {
                                return Err(contract(format!("hair: {reason}")));
                            }
                            lines.push(format!(
                                "warning: {}/{}: hair strand radii are 0: {reason}",
                                actor.layer, actor.name
                            ));
                        }
                        clearance
                    }
                };
            let hair = ModernHair::new(
                &self.hair_state.hair,
                self.hair_state.hair_rest_in_head,
                clearance,
                world.hair_face(&self.pose, self.hair_state.head),
                world.reference_length(),
            );
            Some((world, hair))
        } else {
            None
        };
        if let Some(fan) = &mut self.hair_state.fan {
            fan.restart();
        }
        for cloth in &mut self.garments.cloths {
            cloth.solver.restart_modern();
        }
        Ok(lines)
    }

    /// The reference lengths of the collider world (the actor's) and of the hair, `None` while `secondary_physics` is off.
    #[cfg(test)]
    pub(super) fn reference_lengths(&self) -> Option<(f32, f32)> {
        let (world, hair) = self.secondary.as_ref()?;
        Some((world.reference_length(), hair.reference_length()))
    }

    /// Read-only witness: per `HAIR_ANCHORS` root, whether it still carried the solver override when this update
    /// consumed its global (a cleared override renders the root from rest scalars).
    pub fn hair_override_at_consume(&self) -> [bool; 7] {
        self.hair_state.hair_override_at_consume
    }

    /// Read-only witness: the seven free-end guides (`HAIR_FREE`) in the local space of the head as of the last `update`,
    /// in the head's own units: unlike the other two witnesses, the head's scale is not applied back.
    pub fn hair_free_guides_head_local(&self) -> Result<[Vec3; 7], SceneError> {
        self.hair_head_local(HAIR_FREE, false)
    }

    /// Largest distance from the head origin to a free-end guide, in world units.
    /// A degenerate head pose returns an error.
    pub fn hair_free_reach_world(&self) -> Result<f32, SceneError> {
        let points = self.hair_state.hair.points();
        hair_reach_world(&self.hair_state.hair_head_world, HAIR_FREE.map(|index| points[index]))
    }

    /// The hair points `indices` in the local space of the head as of the last `update`; with `world_units` the head's
    /// own scale is applied back, so a unit is a unit of the room.
    fn hair_head_local<const N: usize>(&self, indices: [usize; N], world_units: bool) -> Result<[Vec3; N], SceneError> {
        let head = &self.hair_state.hair_head_world;
        let inverse = math::inverse(head)?;
        let scale = if world_units { (head[0] * head[0] + head[1] * head[1] + head[2] * head[2]).sqrt() } else { 1.0 };
        let points = self.hair_state.hair.points();
        Ok(indices.map(|index| math::transform_position(points[index], &inverse).map(|value| value * scale)))
    }

    /// Read-only witness: the skinned vertices of the actor's body mesh as `(position, normal)`, as of the last update,
    /// and its triangles (indices into them), for measuring how far a garment is inside the body (empty while the secondary physics is off). Never changes the
    /// simulation.
    pub fn body_skin(&mut self) -> Result<BodyMesh, SceneError> {
        let Some((world, _)) = self.secondary.as_mut() else { return Ok(BodyMesh::default()) };
        world.refresh_skin(&mut self.pose, self.epoch)?;
        Ok(world.body_skin())
    }

    /// Read-only witness: the seven anchored roots (`HAIR_ANCHORS`) in the frame of the head, in world units like
    /// [`hair_guides_head_local`](Self::hair_guides_head_local): what the strands hang from.
    pub fn hair_roots_head_local(&self) -> Result<[Vec3; 7], SceneError> {
        self.hair_head_local(HAIR_ANCHORS, true)
    }

    /// Read-only witness: the nine free guides (every guide but the seven anchored roots) in the frame of the head as of
    /// the last `update`, in guide order and in world units (the head's own scale is applied back, so a unit is a unit
    /// of the room). They fix the drawn strands, which only depend on guide directions.
    pub fn hair_guides_head_local(&self) -> Result<[Vec3; 9], SceneError> {
        self.hair_head_local(HAIR_GUIDES_OBSERVED, true)
    }

    /// How far the hair (guides and segment middles, with the strand's half-width) is inside the room and the body
    /// shapes it collides with, as of the last update (`None` while `secondary_physics` is off). Never changes the
    /// simulation.
    pub fn hair_penetration(&mut self) -> Option<Penetration> {
        let (world, hair) = self.secondary.as_mut()?;
        Some(hair.penetration(&self.hair_state.hair, world))
    }

    /// How far each garment's loose points are inside the room and the body shapes of the dress, in scene order (`None`
    /// while `secondary_physics` is off).
    pub fn cloth_penetrations(&self) -> Option<Vec<Penetration>> {
        let (world, _) = self.secondary.as_ref()?;
        Some(self.garments.cloths.iter().map(|cloth| cloth.solver.penetration(world)).collect())
    }

    /// Per garment in scene order, the body capsules (bit `i` = the `i`-th capsule of the actor's descriptor) that hold a pinned
    /// point of the garment at its first update; `None` for a garment that has not been updated yet (and the whole list while
    /// `secondary_physics` is off). Which of them the garment does not collide with is up to the capsules' `meets`.
    #[cfg(test)]
    pub(crate) fn pin_exclusions(&self) -> Option<Vec<Option<u32>>> {
        self.secondary.as_ref()?;
        Some(self.garments.cloths.iter().map(|cloth| cloth.solver.pinned()).collect())
    }

    /// The bones whose skin the dress ignores (`None` while `secondary_physics` is off).
    #[cfg(test)]
    pub(crate) fn ignored_skin_bones(&self) -> Option<Vec<String>> {
        let (world, _) = self.secondary.as_ref()?;
        Some(world.ignored_skin_bones(&self.pose))
    }

    /// How many room volumes the collider world holds (`None` while `secondary_physics` is off).
    pub fn secondary_volumes(&self) -> Option<usize> {
        self.secondary.as_ref().map(|(world, _)| world.volume_count())
    }

    /// What each garment's modern stages cost so far, in cloth order (`None` while `secondary_physics` is off).
    pub fn cloth_costs(&self) -> Option<Vec<GarmentCost>> {
        self.secondary.as_ref()?;
        Some(self.garments.cloths.iter().map(|cloth| cloth.solver.cost()).collect())
    }

    /// What the collider world did so far (`None` while `secondary_physics` is off).
    pub fn secondary_stats(&self) -> Option<SecondaryStats> {
        self.secondary.as_ref().map(|(world, _)| world.stats())
    }

    /// Multiplies the picture of the room by `fade` from the next prepared scene on: black is `[0.0; 3]`, and `None`
    /// or white leaves it as it is.
    pub fn set_fade(&mut self, fade: Option<[f32; 3]>) {
        self.fade = fade.filter(|color| *color != [1.0; 3]);
    }

    /// Replaces time-of-day owner values for the next engine pass.
    ///
    /// `vectors` are ordered as point-light (`render+238`, consumed as the light's
    /// rgba), ambient (`+44c`, consumed as `PreparedScene::ambient` and each draw's
    /// ambient), item-light (`+498`) and item-light (`+6ac`). The selected scene
    /// has no item-light consumer, so the last two entries are accepted in the
    /// documented order but do not affect `PreparedScene`. Slot `i` of `fades`
    /// drives gate `time_of_day_gate_owners()[i]` and material pair
    /// `time_of_day_material_owners()[i]`, as the original world tick does.
    /// Owners absent from the selected scene are skipped.
    pub fn set_time_of_day(&mut self, vectors: [[f32; 4]; 4], fades: [f32; 6]) -> Result<(), SceneError> {
        if vectors.iter().flatten().any(|value| !value.is_finite()) || fades.iter().any(|value| !value.is_finite()) {
            return Err(contract("time-of-day owner values must be finite".into()));
        }
        self.gates.time_of_day_vectors = vectors;
        self.current_camera = None;
        for (index, fade) in fades.into_iter().enumerate() {
            if let Some(node) = self.gates.fade_gate_nodes[index] {
                self.pose.set_render_gate(node, if fade > 0.0 { 1.0 } else { 0.0 })?;
            }
        }
        for material in self.queue.iter_mut().flat_map(|queue| &mut queue.materials) {
            if let Some(slot) = material.fade_slot {
                let fade = fades[slot];
                material.rgb = [1.0; 3];
                material.transparency = 1.0 - fade;
                material.flags[1] = u8::from(fade != 1.0);
            }
        }
        Ok(())
    }

    /// Applies name-based wardrobe node gates and material texture assignments.
    pub fn set_appearance(
        &mut self,
        node_gates: impl IntoIterator<Item = (&'source str, f32)>,
        texture_overrides: impl IntoIterator<Item = (&'source str, &'source str)>,
    ) -> Result<(), SceneError> {
        for (slot, (name, gate)) in node_gates.into_iter().enumerate() {
            if !self.appearance_nodes.get(slot).is_some_and(|(known, _)| std::ptr::eq(*known, name)) {
                let stripped = strip_instance_suffix(name);
                let nodes: Vec<PoseNodeId> = (0..self.assets.source_asset_count())
                    .filter_map(|asset| self.pose.find_node(asset, stripped))
                    .collect();
                if nodes.is_empty() {
                    return Err(contract(format!("appearance node {stripped:?} is absent from source assets")));
                }
                self.appearance_nodes.truncate(slot);
                self.appearance_nodes.push((name, nodes));
            }
            for &node in &self.appearance_nodes[slot].1 {
                self.pose.set_render_gate(node, gate)?;
            }
        }
        // The overrides of the last call, swapped aside so that a change shows without allocating.
        std::mem::swap(&mut self.appearance_textures, &mut self.appearance_previous);
        self.appearance_textures.clear();
        for (material, texture) in texture_overrides {
            self.appearance_textures.insert(material, texture);
        }
        if self.appearance_textures != self.appearance_previous {
            self.cache.invalidate();
        }
        self.current_camera = None;
        Ok(())
    }
    /// Actor instance element render gate (`[actor+94]+0x134`, element `+124`), written by the
    /// `roomOut` callback (`0044db20`: `in` 1.0, `out` 0.0). The traversal guard `00472180` then
    /// hides the actor subtree and `0044574b..00445762` stops camera candidates.
    pub fn set_actor_gate(&mut self, gate: f32) -> Result<(), SceneError> {
        self.pose.set_render_gate(self.actor_root, gate)
    }

    /// Item element gates (`[receiver+2c]+134`, written by `00422390`). The element is the receiver's
    /// instance root `<key>_root`: the traversal guard hides its whole model
    /// subtree at 0.0. A receiver whose model is not loaded has no element and changes nothing.
    pub fn set_item_gates<'k>(&mut self, gates: impl IntoIterator<Item = (&'k str, bool)>) -> Result<(), SceneError> {
        for (key, owned) in gates {
            let Some(index) = self.catalog.item_models().iter().position(|(name, _, _)| *name == key) else {
                continue;
            };
            if let Some(node) = self.gates.item_gate_nodes[index] {
                self.pose.set_render_gate(node, if owned { 1.0 } else { 0.0 })?;
            }
        }
        Ok(())
    }

    /// Writes an actor-animated scene prop transform (e.g. `conga`, `chair`, `doorLocator`): HGA
    /// groups of OSAKA actions also target transforms of other loaded models by name. The first
    /// non-OSAKA asset owning `name` is used; names absent from the scene are ignored. Only the
    /// written parts (TRS, gate) are applied.
    pub fn set_prop(&mut self, name: &str, scalars: Option<[f32; 9]>, gate: Option<f32>) -> Result<(), SceneError> {
        let node = (0..self.assets.source_asset_count())
            .filter(|&asset| asset != self.osaka_asset)
            .find_map(|asset| self.pose.find_node(asset, name));
        if let Some(node) = node {
            if let Some(scalars) = scalars {
                self.pose.set_scalars(node, scalars)?;
            }
            if let Some(gate) = gate {
                self.pose.set_render_gate(node, gate)?;
            }
        }
        Ok(())
    }

    /// Live re-parent of an actor-animated scene prop (`AddChild`, `00462fe0`): `child` is the first non-OSAKA
    /// transform named `child`, `parent` the first transform of any model named `parent` (a held prop's parent is
    /// an OSAKA hand node, its release parent the prop model's own `*Init`). Names absent from the scene are ignored.
    /// `AddChild` appends the child to the parent's child list, so the traversal that enqueues meshes (`00470f50`,
    /// insertion order) now reaches the moved subtree after everything already under the
    /// parent: its queue entries move behind the last entry of the parent's HGM subtree (also for the same parent).
    pub fn set_prop_parent(&mut self, child: &str, parent_name: &str) -> Result<(), SceneError> {
        let child = (0..self.assets.source_asset_count())
            .filter(|&asset| asset != self.osaka_asset)
            .find_map(|asset| self.pose.find_node(asset, child));
        let parent = (0..self.assets.source_asset_count())
            .find_map(|asset| self.pose.find_node(asset, parent_name).map(|node| (asset, node)));
        let (Some(child), Some((parent_asset, parent))) = (child, parent) else {
            return Ok(());
        };
        self.pose.reparent(child, parent)?;
        let pose = &self.pose;
        let source_parent = self.pose.source_parent(child)?;
        let (mut moved, mut kept): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.queue).into_iter().partition(|entry| pose.is_within(entry.transform_node, child));
        if moved.is_empty() {
            self.queue = kept;
            return Ok(());
        }
        // Pre-order interval of the parent's HGM subtree among its model's scene nodes.
        let model = &self.assets.assets[parent_asset].model;
        let (mut order, mut stack) = (vec![0; model.nodes.len()], Vec::new());
        let mut end = vec![0; model.nodes.len()];
        let mut next = 0;
        for &root in model.roots.iter().rev() {
            stack.push((root, false));
        }
        while let Some((node, leaving)) = stack.pop() {
            if leaving {
                end[node] = next;
                continue;
            }
            order[node] = next;
            next += 1;
            stack.push((node, true));
            stack.extend(model.nodes[node].children.iter().rev().map(|&child| (child, false)));
        }
        let node_of = |name: &str| {
            model
                .nodes
                .iter()
                .position(|node| matches!(node.reference, NodeReference::Transform(_)) && node.name == name)
        };
        let parent_end = node_of(pose.node_name(parent)?).map(|node| end[node]);
        // Behind the parent's HGM-order predecessors and behind every entry already attached under it (earlier props).
        let after = kept.iter().rposition(|entry| {
            pose.is_within(entry.transform_node, parent)
                || entry.asset_index == parent_asset
                    && parent_end.is_some_and(|parent_end| {
                        pose.node_name(entry.transform_node)
                            .ok()
                            .and_then(node_of)
                            .is_some_and(|node| order[node] < parent_end)
                    })
        });
        let at = after.map(|index| index + 1).unwrap_or_else(|| {
            // No entry of the parent's model precedes its subtree end: back to the construction traversal position,
            // before the first entry still queued there (entries held elsewhere do not mark it).
            let home = moved.last().map_or(0, |entry| entry.home);
            kept.iter().position(|entry| entry.home > home && !entry.displaced).unwrap_or(kept.len())
        });
        moved.iter_mut().for_each(|entry| entry.displaced = source_parent != Some(parent));
        kept.splice(at..at, moved);
        self.queue = kept;
        // The rows moved: a template belongs to the row at its place.
        self.cache.invalidate();
        Ok(())
    }

    /// The rectangle `[left, top, right, bottom]` of the prepared frame, in fractions of its width and height, that holds
    /// the actor's drawn transforms; `None` while she is hidden or nothing is prepared. Joints sit inside the body, so
    /// whoever frames her adds a margin.
    ///
    /// # Errors
    /// A transform of the actor has no pose node.
    pub fn actor_rect(&self) -> Result<Option<[f32; 4]>, SceneError> {
        let Some(camera) = self.current_camera else { return Ok(None) };
        let clip = math::multiply(&camera.view, &camera.projection);
        let mut rect: Option<[f32; 4]> = None;
        let transforms = &self.assets.assets[self.osaka_asset].model.transforms;
        // Only the joints that move a skin of her body: locators and the cloth's anchor stand apart from it.
        let joints = transforms.iter().enumerate().filter(|(_, transform)| {
            transform.bind_tail.is_some() && transform.name != openosaka_content::contract::DYNAMICS_BONE
        });
        for (transform, _) in joints {
            let node = self.pose.node_for_transform(self.osaka_asset, transform)?;
            if !self.pose.render_enabled(node)? {
                continue;
            }
            let origin = math::transform_position([0.0; 3], &self.pose.fresh_actor_fk(node)?);
            let [x, y, _] = math::transform_position(origin, &clip);
            // Normalized device coordinates, with y upwards, to fractions of the frame from its top left corner.
            let (x, y) = (f32::midpoint(x, 1.0), f32::midpoint(-y, 1.0));
            rect = Some(rect.map_or([x, y, x, y], |[left, top, right, bottom]| {
                [left.min(x), top.min(y), right.max(x), bottom.max(y)]
            }));
        }
        Ok(rect)
    }

    /// Actor-attached global (`G`, no epoch cache) of the first transform of any model named `name`.
    pub fn node_global(&self, name: &str) -> Option<Mat4> {
        let node = (0..self.assets.source_asset_count()).find_map(|asset| self.pose.find_node(asset, name))?;
        self.pose.fresh_actor_fk(node).ok()
    }

    /// Ending-scene camera override (`cam+0x37c`); `None` clears it. See [`CameraController::set_forced`].
    pub fn set_camera_override(&mut self, forced: Option<(Vec3, f32)>) {
        self.camera.set_forced(forced);
    }

    /// Menu `CameraMode` setter: enables or disables the Automatic camera. See [`CameraController::set_auto_enabled`].
    pub fn set_camera_auto(&mut self, enabled: bool) {
        self.camera.set_auto_enabled(enabled);
    }

    /// Whether the menu enables the automatic camera.
    pub fn camera_auto(&self) -> bool {
        self.camera.auto_enabled()
    }

    /// Whether the camera frames on its own: the automatic camera is on and no drag or wheel of the player holds it.
    pub fn camera_is_free(&self) -> bool {
        self.camera.auto_enabled() && self.camera.state().timer <= 0.0
    }

    /// The winds of the mods that blow now, each `(origin, unit direction, strength)` in the world of the room, which the
    /// modern hair feels with the fan's; a `None` origin blows everywhere.
    pub fn set_winds(&mut self, winds: impl Iterator<Item = (Option<Vec3>, Vec3, f32)>) {
        self.hair_state.winds.truncate(1);
        self.hair_state.winds.extend(winds.map(|(origin, axis, strength)| Wind { origin, axis, strength }));
    }

    /// Restores the saved committed camera words (scalar, targetXYZ) through the verified setter math;
    /// the constructor FSM is untouched. See [`CameraController::load_committed`].
    pub fn load_committed_camera(&mut self, words: [u32; 4]) -> Result<(), SceneError> {
        self.camera.load_committed(words)
    }

    /// The committed camera words as the source save writer reads them (`0040d410`).
    pub fn committed_camera_words(&self) -> [u32; 4] {
        self.camera.committed_words()
    }

    /// Writes one complete OSAKA pose and the actor instance: per [`PoseWrite`], the scalars when `written` (a source
    /// property write also clears a hair override), the render gate and the texture selector of its transform, in HGM
    /// transform order. `held_texture_selector` carries current texture-target type-14 values such as `osaka_face`.
    fn install_pose(
        &mut self,
        pose: impl ExactSizeIterator<Item = PoseWrite>,
        held_texture_selector: &[(&str, f32)],
        instance: [f32; 9],
        camera_dt: f32,
    ) -> Result<(), SceneError> {
        let expected = self.assets.assets[self.osaka_asset].model.transforms.len();
        if pose.len() != expected {
            return Err(contract(format!(
                "autonomous OSAKA pose has {} transforms, expected model04 HGM order count {expected}",
                pose.len()
            )));
        }
        if !camera_dt.is_finite() || camera_dt < 0.0 {
            return Err(contract("autonomous camera dt must be finite and non-negative".into()));
        }
        for (target, _) in held_texture_selector {
            if !self.assets.assets[self.osaka_asset].model.textures.iter().any(|texture| texture.name == *target) {
                return Err(contract(format!("autonomous held type-14 target {target:?} is not an OSAKA HGM texture")));
            }
        }
        self.epoch = self.epoch.checked_add(1).ok_or(SceneError::Exhausted("autonomous pose epoch"))?;

        for (index, write) in pose.enumerate() {
            let PoseWrite { mut scalars, gate, texture_selector, written } = write;
            let node = self.pose.node_for_transform(self.osaka_asset, index)?;
            if node == self.osaka_root {
                scalars[6..9].copy_from_slice(&OSAKA_ROOT_SCALE);
            }
            // Source curve/get property writes (`set_component`) clear a hair override; nodes
            // the simulation did not write this update keep it.
            if written {
                self.pose.set_scalars(node, scalars)?;
            }
            self.pose.set_render_gate(node, gate)?;
            self.pose.set_texture_selector(node, texture_selector)?;
        }
        self.pose.set_scalars(self.actor_root, instance)?;

        for &(target, value) in held_texture_selector {
            let texture = self.assets.assets[self.osaka_asset]
                .model
                .textures
                .iter()
                .find(|texture| texture.name == target)
                .ok_or_else(|| {
                    contract(format!("autonomous held type-14 target {target:?} is not an OSAKA HGM texture"))
                })?;
            self.held_texture_selector.insert(texture.name.as_str(), value);
        }
        Ok(())
    }

    /// Applies one complete OSAKA pose and actor-instance update: `pose` must yield exactly one [`PoseWrite`] per OSAKA
    /// model04 HGM transform, in HGM transform order. Candidate positions are queued for the next automatic camera
    /// update, matching the source Initial transition that consumes no candidate. `camera_dt` is in milliseconds.
    ///
    /// `source` is the authoritative simulation pose: the camera candidate (and so the camera controller and the
    /// committed save words) consumes it, never `pose`, which may be a presentation of it; its `body` is how that
    /// presentation relates to it, which the cloth updates of this pose read.
    pub fn update(
        &mut self,
        pose: impl ExactSizeIterator<Item = PoseWrite>,
        held_texture_selector: &[(&str, f32)],
        instance: [f32; 9],
        camera_dt: f32,
        camera_input: CameraInput,
        source: &AuthoritativePose<impl Fn(usize) -> [f32; 9]>,
    ) -> Result<(), SceneError> {
        let expected = self.assets.assets[self.osaka_asset].model.transforms.len();
        if source.transforms != expected {
            return Err(contract(format!(
                "authoritative OSAKA pose has {} transforms, expected model04 HGM order count {expected}",
                source.transforms
            )));
        }
        self.install_pose(pose, held_texture_selector, instance, camera_dt)?;
        self.garments.body = source.body;
        self.pose.update_marukage_shadow(self.osaka_asset)?;
        self.update_tracking_camera(camera_dt, camera_input, source)?;
        self.update_hair()?;
        self.current_camera = None;
        self.has_update = true;
        Ok(())
    }

    fn update_tracking_camera(
        &mut self,
        camera_dt: f32,
        camera_input: CameraInput,
        source: &AuthoritativePose<impl Fn(usize) -> [f32; 9]>,
    ) -> Result<(), SceneError> {
        // `fresh_fk(koshi)` with the animated OSAKA ancestors taken from the source; the static remainder is shared.
        let mut chain = match self.camera_tail {
            Some(tail) => self.pose.fresh_fk(tail)?,
            None => math::IDENTITY,
        };
        for &index in self.camera_chain.iter().rev() {
            let mut scalars = (source.scalars)(index);
            if self.pose.node_for_transform(self.osaka_asset, index)? == self.osaka_root {
                scalars[6..9].copy_from_slice(&OSAKA_ROOT_SCALE);
            }
            chain = math::multiply(&math::local_matrix(&scalars), &chain);
        }
        let chain_origin = math::transform_position([0.0; 3], &chain);
        // `0044574b..00445762`: candidates only while the instance element gate is positive.
        let candidate = if self.pose.render_gate(self.actor_root)? > 0.0 {
            let instance_matrix = math::local_matrix(&source.instance);
            let mut candidate = math::transform_position(chain_origin, &instance_matrix);
            candidate[1] += CAMERA_CANDIDATE_LIFT;
            Some(candidate)
        } else {
            None
        };
        let previous_candidate = self.previous_camera_candidate;
        let candidates: &[Vec3] = match &previous_candidate {
            Some(previous) => std::slice::from_ref(previous),
            None => &[],
        };
        let candidates = if self.camera.state().mode == CameraMode::Initial { &[] } else { candidates };
        // Smoke consumes the camera as of before this update's camera update (`0041d257`).
        self.overlays.pre_update_camera = self.camera.committed_matrices().ok();
        self.camera.update(camera_dt, camera_input, candidates)?;
        self.previous_camera_candidate = candidate;
        Ok(())
    }

    fn update_hair(&mut self) -> Result<(), SceneError> {
        let epoch = self.epoch;
        // Early consumers of this epoch fill the SDK global cache of the head and the anchors; the hair reads fresh
        // actor FK below, never those cached values (`scene.rs` tests pin it).
        let _ = self.pose.global_at(self.hair_state.head, epoch)?;
        // The head and all anchors share parent chains: one memo for this update (locals do not change here).
        self.hair_state.fk_memo.clear();
        let head_world = self.pose.fresh_actor_fk_memo(self.hair_state.head, &mut self.hair_state.fk_memo)?;
        let mut anchors = [[0.0; 3]; 7];
        for (slot, index) in HAIR_ANCHORS.iter().copied().enumerate() {
            let node = self.hair_state.hair_nodes[index];
            self.hair_state.hair_override_at_consume[slot] = self.pose.has_local_override(node);
            let _ = self.pose.global_at(node, epoch)?;
            let world = self.pose.fresh_actor_fk_memo(node, &mut self.hair_state.fk_memo)?;
            anchors[slot] = [world[12], world[13], world[14]];
        }
        // The modern hair (`secondary_physics`) replaces the original integration; without it the source solver runs.
        match self.secondary.as_mut() {
            Some((world, hair)) => {
                let started = std::time::Instant::now();
                let drawn = self.pose.render_enabled(self.actor_root)?;
                if drawn {
                    world.begin_tick(&self.pose, epoch, &mut self.hair_state.fk_memo)?;
                }
                if let Some(fan) = self.hair_state.fan.as_mut() {
                    self.hair_state.winds[0] = fan.wind(&self.pose)?;
                }
                let winds = &self.hair_state.winds;
                hair.step(&mut self.hair_state.hair, anchors, &head_world, winds, drawn.then_some(&mut *world));
                world.record(started.elapsed(), true);
            }
            None => {
                for _ in 0..HAIR_SUBSTEPS {
                    self.hair_state.hair.integrate_step(anchors, self.hair_state.secondary_force);
                    self.hair_state.hair.constrain_pairs();
                }
            }
        }
        self.hair_state.hair_head_world = head_world;
        let overrides = self.hair_state.hair.overrides_at(self.hair_state.hair.points(), &head_world)?;
        for (slot, index) in HAIR_OVERRIDES.iter().copied().enumerate() {
            self.pose.set_local_override(self.hair_state.hair_nodes[index], overrides[slot])?;
        }
        Ok(())
    }

    /// Installs construction pose and real render data without advancing camera, hair or cloth time.
    pub fn initial_frame(
        &mut self,
        pose: impl ExactSizeIterator<Item = PoseWrite>,
        held_texture_selector: &[(&str, f32)],
        instance: [f32; 9],
        projection: CameraProjection,
    ) -> Result<PreparedScene<'source, 'source>, SceneError> {
        self.install_pose(pose, held_texture_selector, instance, 0.0)?;
        self.pose.update_marukage_shadow(self.osaka_asset)?;
        self.current_camera = Some(self.install_camera(projection)?);
        let parents = if self.secondary.is_some() { Some(self.cloth_collider_parents()?) } else { None };
        for cloth in &mut self.garments.cloths {
            for (slot, &node) in cloth.bones.iter().enumerate() {
                cloth.palette_scratch[slot] = self.pose.dynamic_palette(node, self.epoch)?;
            }
            if let Some(parents) = parents {
                cloth.solver.initialize_with_pose(&cloth.palette_scratch, Some(parents))?;
            } else {
                cloth.solver.initialize(&cloth.palette_scratch)?;
            }
        }
        self.has_update = true;
        self.prepare()
    }

    fn cloth_collider_parents(&mut self) -> Result<ColliderParents, SceneError> {
        let [hip, left, right] = self.garments.cloth_parents;
        Ok(ColliderParents {
            koshi: self.pose.global_at(hip, self.epoch)?,
            leg_l1: self.pose.global_at(left, self.epoch)?,
            leg_r1: self.pose.global_at(right, self.epoch)?,
        })
    }

    /// Secondary physics of one logical callback: actor-leg helper force and colliders, then every drawn
    /// garment's cloth. `emit == false` advances state only and leaves the shown cloth bytes untouched
    /// (catch-up callbacks under Modern pacing).
    pub fn step_secondary(&mut self, cloth_elapsed_ms: f32, emit: bool) -> Result<(), SceneError> {
        if !self.has_update {
            return Err(SceneError::Order("autonomous scene advanced before its first actor update"));
        }
        let epoch = self.epoch;
        for cloth in &mut self.garments.cloths {
            for (slot, node) in cloth.bones.iter().copied().enumerate() {
                cloth.palette_scratch[slot] = self.pose.dynamic_palette(node, epoch)?;
            }
        }
        let parents = self.cloth_collider_parents()?;
        // Actor-leg helper callbacks run independently of type-7 material visibility:
        // `00462f80` ancestor traversal -> `00464dc0` -> helper `00452530`.
        let force_helpers = [
            self.pose.render_enabled(self.garments.cloth_parents[1])?,
            self.pose.render_enabled(self.garments.cloth_parents[2])?,
        ];
        let colliders = if self.pose.render_enabled(self.actor_root)? {
            Some(crate::physics::source_colliders(parents, &mut self.hair_state.secondary_force, force_helpers))
        } else {
            None
        };
        // LIKELY: the original advances type-7 cloth (`0046ec90`) from draw preparation of the
        // type-7 material (`00460979`), which only nodes enqueued by the gate-guarded traversal
        // `00472180` reach; a hidden garment's cloth keeps its last state.
        // The dress is held outside the skin of the body as drawn: the palettes of the body mesh in this pose.
        if let Some((world, _)) = self.secondary.as_mut() {
            let started = std::time::Instant::now();
            world.refresh_skin(&mut self.pose, epoch)?;
            world.record(started.elapsed(), false);
        }
        let (queue, pose, assets) = (&self.queue, &self.pose, self.assets);
        let mut world = self.secondary.as_mut().map(|(world, _)| world);
        if let (Some(world), true) = (world.as_deref_mut(), colliders.is_some()) {
            world.begin_tick(pose, epoch, &mut self.hair_state.fk_memo)?;
        }
        for cloth in &mut self.garments.cloths {
            if !cloth.is_drawn(queue, assets, pose)? {
                continue;
            }
            let Some(colliders) = colliders.as_ref() else { continue };
            let frame = ClothFrame { palettes: &cloth.palette_scratch, parents, elapsed_ms: cloth_elapsed_ms };
            // A collider world (`secondary_physics`) means the modern dress; without one the original dress runs untouched.
            if let Some(world) = world.as_deref_mut() {
                cloth.solver.update_modern(
                    frame,
                    self.garments.body,
                    self.hair_state.secondary_force,
                    colliders,
                    emit,
                    world,
                )?;
                continue;
            }
            cloth.solver.update_source(frame, self.garments.body, self.hair_state.secondary_force, colliders, emit)?;
        }
        Ok(())
    }

    /// Determinism observation: FNV of Hair points/previous and the shared force, then one state digest per
    /// cloth (hidden history included, emitted bytes excluded).
    pub fn secondary_digest(&self) -> Vec<u64> {
        let mut hash = FNV_OFFSET_BASIS;
        let words = self
            .hair_state
            .hair
            .points()
            .iter()
            .chain(self.hair_state.hair.previous_points())
            .chain([&self.hair_state.secondary_force])
            .flatten();
        for byte in words.flat_map(|value| value.to_bits().to_le_bytes()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
        }
        std::iter::once(hash).chain(self.garments.cloths.iter().map(|cloth| cloth.solver.state_digest())).collect()
    }

    /// Current solver points and the loose/pin mask of every cloth, in cloth order (receipts and tests).
    pub fn cloth_states(&self) -> impl Iterator<Item = (&[Vec3], &[bool])> {
        self.garments.cloths.iter().map(|cloth| (cloth.solver.current_points(), cloth.solver.loose()))
    }

    /// The solver-owned emitted cloth bytes, in cloth order (identity checks against a shown frame's clones).
    pub fn cloth_outputs(&self) -> impl Iterator<Item = &[u8]> {
        self.garments.cloths.iter().map(|cloth| cloth.solver.output_vertices())
    }

    /// Allocates the re-projection of an already shown pass for a new canvas (menu Resolution/Clip while paused):
    /// a fresh revision, the new aspect and the UI layout. Nothing of this scene's own (possibly further advanced)
    /// state is read or presented; whoever holds the shown frame applies it with [`PreparedScene::reproject`], which
    /// keeps that frame's own FOV.
    pub fn reprojection(&mut self, aspect: f32, ui: UiLayout) -> Result<Reprojection, SceneError> {
        if !(aspect.is_finite() && aspect > 0.0) {
            return Err(contract(format!("reprojection aspect {aspect} is not a positive finite ratio")));
        }
        self.revision = self.revision.checked_add(1).ok_or(SceneError::Exhausted("prepared scene revision"))?;
        Ok(Reprojection { aspect, revision: self.revision, ui, overlay: self.catalog.overlay_constants() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hair_reach_uses_world_units_for_scaled_head() {
        let head = [2.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 10.0, 20.0, 30.0, 1.0];
        let guides = [[10.0, 20.0, 34.0]; 7];
        assert_eq!(hair_reach_world(&head, guides).expect("invertible head"), 4.0);
    }

    #[test]
    fn mod_decoration_weight_ranges_are_exclusive() {
        for (ticket, expected) in [(0, Some(0)), (1, Some(0)), (2, Some(0)), (3, Some(1)), (4, None)] {
            assert_eq!(variant_for_ticket([3, 4].into_iter(), ticket), expected, "ticket {ticket}");
        }
    }

    #[test]
    fn mod_decoration_retimes_every_clip_to_the_cycle() {
        assert_eq!(animation_query(0, 120, 2.0), 0.0);
        assert_eq!(animation_query(60, 120, 2.0), 1.0);
        assert_eq!(animation_query(60, 120, 4.0), 2.0);
        assert_eq!(animation_query(120, 120, 2.0), 0.0);
    }
}
