//! The skinned surface of the body that the modern dress is held outside of.
//!
//! The analytic body shapes of [`super::colliders`] are fitted to the median skin, so the hips, the belly and the thighs
//! swell past them while the actor walks, sits or turns, and a dress held at a shape sinks into the skin. The dress is
//! therefore also held outside the actual skinned vertices of the body mesh near it: each loose point keeps its [`NEAR`]
//! nearest body vertices (chosen once, when the dress first needs them), and an update skins only those, in the pose the
//! drawn body is in. A point is pushed out along the normal of the distance-weighted plane of those vertices (found once per
//! update, where the point stands when it begins) until it is [`super::colliders`]'s skin offset outside it.
//! The garment's lists are chosen in its first update's pose and are refitted only if its point count changes.
//!
//! No allocation after the fit of a garment: the vertices, their skinned positions and the per-point lists are sized once.
use crate::error::contract;
use openosaka_core::math::{self, Mat4, Vec3};

#[cfg(test)]
use super::colliders::BASE_ACTOR_REFERENCE;
use super::colliders::Lengths;
use crate::{
    SceneError,
    animation::{PoseNodeId, PoseState},
    physics::BONE_INDEX_RECIPROCAL,
    scene::SceneAssets,
};

/// Source material type of the skinned body meshes.
const BODY_MATERIAL_TYPE: u32 = 4;
/// Bone lanes of a type4 vertex.
const LANES: usize = 4;
/// Body vertices a point keeps: the nearest ones, a few per bone, when the dress first needs them.
pub(super) const NEAR: usize = 12;
/// Of them at most this many on one bone.
const PER_BONE: u8 = 2;
/// Marks an unused entry of a point's list.
const NO_VERTEX: usize = usize::MAX;

#[derive(Clone, Copy)]
struct SkinVertex {
    position: Vec3,
    normal: Vec3,
    weights: [f32; LANES],
    /// Slots of the bone table ([`BodySkin::nodes`]).
    bones: [u8; LANES],
}

impl SkinVertex {
    /// Whether the vertex has bone weights (a row with a bad selector weighs nothing and stays out of the lists).
    fn weighs(&self) -> bool {
        self.weights.iter().sum::<f32>() > 0.0
    }

    /// The bone slot that carries the vertex the most.
    fn dominant(&self) -> u8 {
        let lane = (0..LANES).fold(0, |best, lane| if self.weights[lane] > self.weights[best] { lane } else { best });
        self.bones[lane]
    }
}

/// Per bone of `nodes`: whether it is one of `roots` or lies below one, walking up the skeleton with `parent`. The dress ignores
/// the skin of a whole limb, not of the bones a capsule happens to name: a hand's fingers are bones of their own.
fn below(nodes: &[PoseNodeId], roots: &[PoseNodeId], parent: impl Fn(PoseNodeId) -> Option<PoseNodeId>) -> Vec<bool> {
    nodes
        .iter()
        .map(|&node| std::iter::successors(Some(node), |&up| parent(up)).any(|up| roots.contains(&up)))
        .collect()
}

/// The skinned body mesh: every vertex as `(position, normal)` and its triangles (indices into `vertices`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyMesh {
    /// Position and unit normal of every vertex.
    pub vertices: Vec<(Vec3, Vec3)>,
    /// Vertex indices of every triangle.
    pub triangles: Vec<[u32; 3]>,
    /// Per vertex: whether the dress ignores it (the arms: they are not part of the surface it is held outside of).
    pub ignored: Vec<bool>,
}

/// What one garment keeps of the skinned body vertices: the lists of its points, found when it first needs them. The garment owns
/// it ([`super::colliders::Garment`]); [`BodySkin::prepare`] fills it.
#[derive(Default)]
pub(super) struct GarmentSkin {
    /// The vertices some point keeps, and where they are this update (position and normal).
    chosen: Vec<SkinVertex>,
    skinned: Vec<(Vec3, Vec3)>,
    /// Per point: indices into `chosen` ([`NO_VERTEX`] where it keeps fewer than [`NEAR`]).
    near: Vec<[usize; NEAR]>,
    /// Only the loose points that can reach skin this update, in point order.
    planes: Vec<(usize, Vec3, Vec3, f32)>,
}

/// The skinned body vertices the dress is held outside of.
pub(super) struct BodySkin {
    /// The bones the vertices are skinned to (one table for every body mesh), and their palettes this update.
    nodes: Vec<PoseNodeId>,
    palettes: Vec<Mat4>,
    /// Every vertex of the body mesh, and its triangles (indices into `all`).
    all: Vec<SkinVertex>,
    triangles: Vec<[u32; 3]>,
    /// Per bone slot: whether the dress ignores the vertices it carries the most (the arms).
    ignored: Vec<bool>,
    /// The reaches of the skin, a share of the reference length of the actor.
    lengths: Lengths,
}

impl BodySkin {
    /// The skin of the mesh named `body_mesh` of the actor `osaka` (`None` when it has no skinned vertices of the body material).
    /// `ignored` are the roots of the arms: the vertices that they and every bone below them in the skeleton (the hand, the
    /// fingers, the thumb) carry the most are not part of the surface the dress is held outside of.
    pub(super) fn new(
        assets: &SceneAssets,
        pose: &PoseState<'_>,
        osaka: usize,
        body_mesh: &str,
        ignored: &[PoseNodeId],
        lengths: &Lengths,
    ) -> Result<Option<Self>, SceneError> {
        let asset = assets.assets.get(osaka).ok_or(SceneError::OutOfRange { what: "scene asset", index: osaka })?;
        let mut nodes: Vec<PoseNodeId> = Vec::new();
        let mut all = Vec::new();
        let mut triangles = Vec::new();
        for mesh in asset.model.meshes.iter().filter(|mesh| mesh.name == body_mesh) {
            for submesh in &mesh.submeshes {
                let material = asset
                    .model
                    .materials
                    .get(submesh.material_index)
                    .ok_or(SceneError::OutOfRange { what: "model material", index: submesh.material_index })?;
                let Some(bindings) = asset.material_bones.get(submesh.material_index).filter(|bones| !bones.is_empty())
                else {
                    continue;
                };
                if material.source_type != BODY_MATERIAL_TYPE {
                    continue;
                }
                let slots = bindings
                    .iter()
                    .map(|binding| {
                        let node = pose.node_for_transform(binding.asset, binding.transform)?;
                        let slot = nodes.iter().position(|&known| known == node).unwrap_or_else(|| {
                            nodes.push(node);
                            nodes.len() - 1
                        });
                        u8::try_from(slot).map_err(|_| contract("body skin: more than 256 bones".into()))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let geometry = asset
                    .model
                    .geometries
                    .get(submesh.geometry_index)
                    .ok_or(SceneError::OutOfRange { what: "model geometry", index: submesh.geometry_index })?;
                let stride = geometry.stride as usize;
                let lanes = openosaka_content::vertex_layout(geometry.mask, stride)
                    .and_then(|layout| layout.weights)
                    .map(|(_, lanes)| usize::from(lanes))
                    .ok_or_else(|| {
                        contract(format!("body skin: {} has an unsupported vertex layout", geometry.name))
                    })?;
                let first = u32::try_from(all.len()).map_err(|_| contract("body skin: too many vertices".into()))?;
                let rows = geometry.vertex_bytes.chunks_exact(stride);
                let count = rows.len().min(geometry.vertex_count as usize);
                all.extend(rows.take(count).map(|row| parse(row, &slots, lanes)));
                triangles.extend(
                    geometry
                        .triangles_iter()
                        .filter(|triangle| triangle.iter().all(|&index| (index as usize) < count))
                        .filter_map(|triangle| {
                            Some([
                                first.checked_add(triangle[0])?,
                                first.checked_add(triangle[1])?,
                                first.checked_add(triangle[2])?,
                            ])
                        }),
                );
            }
        }
        if all.is_empty() {
            return Ok(None);
        }
        let ignored = below(&nodes, ignored, |node| pose.source_parent(node).ok().flatten());
        let palettes = vec![math::IDENTITY; nodes.len()];
        Ok(Some(Self { nodes, palettes, all, triangles, ignored, lengths: *lengths }))
    }

    /// Bind-pose triangles carried by `joint` rather than the neck or other parts of the body.
    pub(super) fn rigid_triangles(&self, joint: PoseNodeId) -> impl Iterator<Item = [(Vec3, Vec3); 3]> + '_ {
        let slot = self.nodes.iter().position(|&node| node == joint);
        self.triangles.iter().filter_map(move |indices| {
            let vertices = indices.map(|i| self.all[i as usize]);
            vertices
                .iter()
                .all(|vertex| vertex.weighs() && Some(usize::from(vertex.dominant())) == slot)
                .then(|| vertices.map(|vertex| (vertex.position, vertex.normal)))
        })
    }

    /// The palettes of the bones of the body mesh in the pose as of `epoch`.
    pub(super) fn refresh(&mut self, pose: &mut PoseState<'_>, epoch: u64) -> Result<(), SceneError> {
        for (palette, &node) in self.palettes.iter_mut().zip(&self.nodes) {
            *palette = pose.dynamic_palette(node, epoch)?;
        }
        Ok(())
    }

    /// The names of the bones whose skin the dress ignores (tests).
    #[cfg(test)]
    pub(super) fn ignored_bones(&self, pose: &PoseState<'_>) -> Vec<String> {
        let named = self.nodes.iter().zip(&self.ignored).filter(|(_, ignored)| **ignored);
        named.filter_map(|(&node, _)| pose.node_name(node).ok().map(str::to_string)).collect()
    }

    /// The whole body mesh in the pose of the last [`refresh`](Self::refresh): a witness, not read by the simulation.
    pub(super) fn mesh(&self) -> BodyMesh {
        BodyMesh {
            vertices: self.all.iter().map(|vertex| skin(&self.palettes, vertex)).collect(),
            triangles: self.triangles.clone(),
            ignored: self.all.iter().map(|vertex| self.ignored[usize::from(vertex.dominant())]).collect(),
        }
    }

    /// Every vertex as `(position, normal)` in the pose of the last [`refresh`](Self::refresh), written into `out` (its capacity is
    /// kept): what [`mesh`](Self::mesh) gives, without the allocation of a witness that reads it often.
    pub(super) fn skin_into(&self, out: &mut Vec<(Vec3, Vec3)>) {
        out.clear();
        out.extend(self.all.iter().map(|vertex| skin(&self.palettes, vertex)));
    }

    /// The triangles of the mesh (indices into its vertices).
    pub(super) fn triangle_list(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Per vertex, the slot (in [`bone_nodes`](Self::bone_nodes)) of the bone that carries it the most, and whether the dress ignores
    /// it.
    pub(super) fn vertex_bones(&self) -> impl Iterator<Item = (u8, bool)> + '_ {
        self.all.iter().map(|vertex| (vertex.dominant(), self.ignored[usize::from(vertex.dominant())]))
    }

    /// The bones the vertices are skinned to.
    pub(super) fn bone_nodes(&self) -> &[PoseNodeId] {
        &self.nodes
    }

    /// Makes the `garment` skin ready for an update of `points` (the `loose` ones touch the body): picks each loose point's
    /// nearest body vertices the first time, or when the garment has a different number of points, then skins them and finds the
    /// plane of every loose point (a vertex it keeps within the contact reach): once for the update, from where the point stands
    /// now, not again in every substep. A point that has no plane when the update begins meets no skin in it.
    pub(super) fn prepare(&self, garment: &mut GarmentSkin, points: &[Vec3], loose: &[bool]) {
        if garment.near.len() != points.len() {
            *garment = self.fit(points, loose);
        }
        for (skinned, vertex) in garment.skinned.iter_mut().zip(&garment.chosen) {
            *skinned = skin(&self.palettes, vertex);
        }
        let reach = self.lengths.contact_reach;
        garment.planes.clear();
        for (index, point) in points.iter().enumerate() {
            if loose[index]
                && let Some((centre, normal)) = plane_at(garment, reach, index, *point)
            {
                garment.planes.push((index, centre, normal, f32::NEG_INFINITY));
            }
        }
    }

    fn fit(&self, points: &[Vec3], loose: &[bool]) -> GarmentSkin {
        let eligible: Vec<_> = self
            .all
            .iter()
            .enumerate()
            .filter_map(|(index, vertex)| {
                let bone = vertex.dominant();
                (vertex.weighs() && !self.ignored[usize::from(bone)])
                    .then(|| (index, skin(&self.palettes, vertex).0, bone))
            })
            .collect();
        let mut slot_of = vec![NO_VERTEX; self.all.len()];
        let mut garment = GarmentSkin::default();
        let mut candidates: Vec<(f32, usize, u8)> = Vec::new();
        let mut per_bone = vec![0_u8; self.nodes.len()];
        for (index, point) in points.iter().enumerate() {
            candidates.clear();
            if loose[index] {
                for &(vertex, position, bone) in &eligible {
                    let away = math::sub(*point, position);
                    let squared = away[0] * away[0] + away[1] * away[1] + away[2] * away[2];
                    if squared < self.lengths.fit_reach * self.lengths.fit_reach {
                        candidates.push((squared, vertex, bone));
                    }
                }
                candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            // The nearest vertices, at most `PER_BONE` of each bone: the dress rides the bones, so whichever part of the
            // body a point ends up against, the vertex it meets is one of those it was nearest to on that bone.
            per_bone.fill(0);
            let mut list = [NO_VERTEX; NEAR];
            let mut filled = 0;
            for &(_, vertex, bone) in &candidates {
                let bone = usize::from(bone);
                if filled == NEAR || per_bone[bone] == PER_BONE {
                    continue;
                }
                per_bone[bone] += 1;
                if slot_of[vertex] == NO_VERTEX {
                    slot_of[vertex] = garment.chosen.len();
                    garment.chosen.push(self.all[vertex]);
                }
                list[filled] = slot_of[vertex];
                filled += 1;
            }
            garment.near.push(list);
        }
        garment.skinned = vec![([0.0; 3], [0.0; 3]); garment.chosen.len()];
        garment.planes = Vec::with_capacity(points.len());
        garment
    }
}

impl GarmentSkin {
    /// A synthetic skin plane for testing its projection against the room.
    #[cfg(test)]
    pub(super) fn single_plane(centre: Vec3, normal: Vec3) -> Self {
        Self { planes: vec![(0, centre, normal, f32::NEG_INFINITY)], ..Self::default() }
    }

    /// The active planes in ascending point order.
    pub(super) fn planes(&self) -> impl Iterator<Item = (usize, Vec3, Vec3, f32)> + '_ {
        self.planes.iter().copied()
    }

    /// Lets the solid contact keep, where the soft hold is faded (`shares` below 1), the signed space the authored dress leaves
    /// outside the skin plane in this pose, at most `padding`: never farther out than the pose carries the point. Points without
    /// a fitted floor keep the plain faded contact.
    pub(super) fn fit_padding(&mut self, rigid: &[Vec3], radius: &[f32], shares: &[f32], padding: f32) {
        for (i, centre, normal, floor) in &mut self.planes {
            *floor = if shares[*i] < 1.0 {
                (math::dot(math::sub(rigid[*i], *centre), *normal) - radius[*i]).min(padding)
            } else {
                f32::NEG_INFINITY
            };
        }
    }

    /// Where point `index` of the garment, at `p`, stands against the skin: the unit normal of its plane and the distance of `p`
    /// outside it (negative inside the body). The plane is the one [`BodySkin::prepare`] found for the point at the start of the
    /// update (the skin does not move within it): only the distance is taken at `p`. `None` when the point has no plane.
    #[cfg(test)]
    pub(super) fn contact(&self, index: usize, p: Vec3) -> Option<(Vec3, f32)> {
        let (_, centre, normal, _) = self.planes().find(|&(point, ..)| point == index)?;
        let away = math::sub(p, centre);
        Some((normal, math::dot(away, normal)))
    }
}

/// The plane of point `index` of `garment` at `p`: through the vertices it keeps within `reach` (the contact reach), weighted by
/// nearness (the nearest vertex alone would jump from plane to plane), as a point on it and its unit normal. `None` when none of
/// them is within reach.
fn plane_at(garment: &GarmentSkin, reach: f32, index: usize, p: Vec3) -> Option<(Vec3, Vec3)> {
    let (mut total, mut centre, mut normal) = (0.0_f32, [0.0; 3], [0.0; 3]);
    for &entry in garment.near.get(index)?.iter().filter(|&&entry| entry != NO_VERTEX) {
        let (position, vertex_normal) = garment.skinned[entry];
        let away = math::sub(p, position);
        let squared = away[0] * away[0] + away[1] * away[1] + away[2] * away[2];
        if squared < reach * reach {
            let near = 1.0 - squared.sqrt() / reach;
            let weight = near * near;
            total += weight;
            centre = math::add(centre, math::scale(position, weight));
            normal = math::add(normal, math::scale(vertex_normal, weight));
        }
    }
    let normal = math::normalize(normal, f32::EPSILON);
    (total > 0.0 && normal != [0.0; 3]).then(|| (math::scale(centre, 1.0 / total), normal))
}

/// Calls `visit(position, lanes)` for every weighted vertex of the skinned (type4) submeshes of the actor `osaka` (only those of
/// the mesh named `mesh` when it is given): its position as stored (the bind pose, in the units of the mesh) and its four lanes,
/// the pose node of each bone and its weight. Every row layout the type-4 reader can read counts: 2, 3 and 4 weight lanes (56, 60
/// and 64 bytes, `openosaka_content::vertex_layout`), the unused lanes weigh nothing; a mod's exporter packs a strip of two bones
/// into 56 bytes.
pub(super) fn for_each_weighted(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    osaka: usize,
    mesh: Option<&str>,
    mut visit: impl FnMut(Vec3, [(PoseNodeId, f32); LANES]),
) -> Result<(), SceneError> {
    let asset = assets.assets.get(osaka).ok_or(SceneError::OutOfRange { what: "scene asset", index: osaka })?;
    let wanted = asset.model.meshes.iter().filter(|candidate| mesh.is_none_or(|name| candidate.name == name));
    for submesh in wanted.flat_map(|mesh| &mesh.submeshes) {
        let material = asset
            .model
            .materials
            .get(submesh.material_index)
            .ok_or(SceneError::OutOfRange { what: "model material", index: submesh.material_index })?;
        let Some(bindings) = asset.material_bones.get(submesh.material_index).filter(|bones| !bones.is_empty()) else {
            continue;
        };
        let geometry = asset
            .model
            .geometries
            .get(submesh.geometry_index)
            .ok_or(SceneError::OutOfRange { what: "model geometry", index: submesh.geometry_index })?;
        let layout = openosaka_content::vertex_layout(geometry.mask, geometry.stride as usize);
        let Some(lanes) = layout.and_then(|layout| layout.weights).map(|(_, lanes)| usize::from(lanes)) else {
            continue;
        };
        if material.source_type != BODY_MATERIAL_TYPE {
            continue;
        }
        let nodes = bindings
            .iter()
            .map(|binding| pose.node_for_transform(binding.asset, binding.transform))
            .collect::<Result<Vec<_>, _>>()?;
        let slots = (0..nodes.len())
            .map(|slot| u8::try_from(slot).map_err(|_| contract("skinned mesh: more than 256 bones".into())))
            .collect::<Result<Vec<_>, _>>()?;
        for row in geometry.vertex_bytes.chunks_exact(geometry.stride as usize).take(geometry.vertex_count as usize) {
            let vertex = parse(row, &slots, lanes);
            if vertex.weighs() {
                visit(
                    vertex.position,
                    core::array::from_fn(|lane| (nodes[usize::from(vertex.bones[lane])], vertex.weights[lane])),
                );
            }
        }
    }
    Ok(())
}

/// The posed position of every vertex row of a skinned geometry with `lanes` weights, in world units: `palettes` are
/// the bones of its material in slot order. `None` for a row that weighs nothing.
pub(crate) fn skinned_positions<'a>(
    rows: impl Iterator<Item = &'a [u8]> + 'a,
    lanes: usize,
    palettes: &'a [Mat4],
) -> impl Iterator<Item = Option<Vec3>> + 'a {
    let slots: [u8; 256] = core::array::from_fn(|slot| slot as u8);
    let bones = palettes.len().min(slots.len());
    rows.map(move |row| {
        let vertex = parse(row, &slots[..bones], lanes);
        vertex.weighs().then(|| skin(palettes, &vertex).0)
    })
}

/// Fewest vertices a bone must carry (the most) for the radius of its capsule to be derived from them: a percentile of fewer
/// than this is the position of one or two stray vertices, not the thickness of a limb (the measured bones carry 17 to 56).
pub(super) const MIN_FIT_VERTICES: usize = 8;
/// The share of the vertices a bone carries that its capsule radius covers: the old table's rule (90th percentile of the skin
/// distance), which leaves out the few vertices that belong to a neighbouring surface (a fold, the crotch) and bulge past it.
const FIT_PERCENTILE: f32 = 0.9;

/// The position of the bone `node` in the bind pose, in the units of the mesh (where the inverse of its bind matrix puts the origin).
pub(super) fn bind_position(pose: &PoseState<'_>, node: PoseNodeId) -> Result<Vec3, SceneError> {
    let inverse = math::inverse(pose.bind(node)?)?;
    Ok([inverse[12], inverse[13], inverse[14]])
}

/// How many world units one unit of the mesh is: the scale of the palette of `node` (`bind * actor global`, a rotation times the
/// scale of the actor).
pub(super) fn bind_scale(pose: &PoseState<'_>, node: PoseNodeId) -> Result<f32, SceneError> {
    let palette = math::multiply(pose.bind(node)?, &pose.fresh_actor_fk(node)?);
    Ok((palette[0] * palette[0] + palette[1] * palette[1] + palette[2] * palette[2]).sqrt())
}

/// The world length of the segment of each of `ends` in the bind pose (the distance of the two bones in the units of the mesh times
/// the scale of the palette of the first), those whose two bones have a bind matrix: the measure of the reference length of an actor
/// (`reference_of` in `colliders`). Once at load; allocates.
pub(super) fn segment_lengths(
    pose: &PoseState<'_>,
    ends: impl IntoIterator<Item = (PoseNodeId, PoseNodeId)>,
) -> Vec<f32> {
    ends.into_iter()
        .filter_map(|(from, to)| {
            let along = math::sub(bind_position(pose, to).ok()?, bind_position(pose, from).ok()?);
            Some(
                (along[0] * along[0] + along[1] * along[1] + along[2] * along[2]).sqrt()
                    * bind_scale(pose, from).ok()?,
            )
        })
        .collect()
}

/// The distance of `point` to the segment `a b` (to `a` when they coincide).
pub(super) fn distance_to_segment(point: Vec3, a: Vec3, b: Vec3) -> f32 {
    let (along, from) = (math::sub(b, a), math::sub(point, a));
    let length_squared = math::dot(along, along);
    let t = if length_squared > 0.0 { (math::dot(from, along) / length_squared).clamp(0.0, 1.0) } else { 0.0 };
    let off = math::sub(from, math::scale(along, t));
    math::dot(off, off).sqrt()
}

/// The radius (world units) of the capsule from the bone `from` to the bone `to` of each of `ends`, derived from the skin of the
/// actor `osaka`: the 90th percentile of the distance of the vertices `from` carries the most to the segment, in the bind pose
/// (see [`fit_radii`]); of the skin of `body_mesh` alone when the descriptor names one (a hat or a collar on the neck bone is not the
/// body). `None` where `from` carries fewer than [`MIN_FIT_VERTICES`] or one of the two bones has no bind matrix (a
/// bone no skin uses: a mod's capsule on it is skipped, not an error). Once at load; allocates.
pub(crate) fn derive_capsule_radii(
    assets: &SceneAssets,
    pose: &PoseState<'_>,
    osaka: usize,
    body_mesh: Option<&str>,
    ends: &[(PoseNodeId, PoseNodeId)],
) -> Result<Vec<Option<f32>>, SceneError> {
    let segments: Vec<_> = ends
        .iter()
        .map(|&(from, to)| Some((from, bind_position(pose, from).ok()?, bind_position(pose, to).ok()?)))
        .collect();
    let mut vertices = Vec::new();
    for_each_weighted(assets, pose, osaka, body_mesh, |position, lanes| vertices.push((position, lanes)))?;
    let fitted = fit_radii(&segments, vertices);
    ends.iter()
        .zip(fitted)
        .map(|(&(from, _), radius)| radius.map(|radius| Ok(radius * bind_scale(pose, from)?)).transpose())
        .collect()
}

/// The 90th percentile of the distance to its segment (bind pose, units of the mesh) of the vertices each bone carries the most,
/// per `(bone, a, b)` of `segments` (`None`: no segment, no radius); `None` where the bone carries fewer than
/// [`MIN_FIT_VERTICES`]. `vertices` are `(position, lanes)` as [`for_each_weighted`] gives them; the percentile interpolates
/// between the ranks around it.
fn fit_radii(
    segments: &[Option<(PoseNodeId, Vec3, Vec3)>],
    vertices: impl IntoIterator<Item = (Vec3, [(PoseNodeId, f32); LANES])>,
) -> Vec<Option<f32>> {
    let mut distances: Vec<Vec<f32>> = vec![Vec::new(); segments.len()];
    for (position, lanes) in vertices {
        let dominant = lanes.iter().fold(lanes[0], |best, &lane| if lane.1 > best.1 { lane } else { best }).0;
        for (kept, segment) in distances.iter_mut().zip(segments) {
            if let Some((bone, a, b)) = *segment
                && bone == dominant
            {
                kept.push(distance_to_segment(position, a, b));
            }
        }
    }
    distances
        .into_iter()
        .map(|mut kept| {
            if kept.len() < MIN_FIT_VERTICES {
                return None;
            }
            kept.sort_unstable_by(f32::total_cmp);
            let rank = FIT_PERCENTILE * (kept.len() - 1) as f32;
            let (below, fraction) = (rank.floor() as usize, rank.fract());
            Some(kept[below] + fraction * (kept[(below + 1).min(kept.len() - 1)] - kept[below]))
        })
        .collect()
}

fn skin(palettes: &[Mat4], vertex: &SkinVertex) -> (Vec3, Vec3) {
    let (mut position, mut normal) = ([0.0; 3], [0.0; 3]);
    for lane in 0..LANES {
        let palette = &palettes[usize::from(vertex.bones[lane])];
        let weight = vertex.weights[lane];
        position = math::add(position, math::scale(math::transform_position(vertex.position, palette), weight));
        normal = math::add(normal, math::scale(math::transform_normal(vertex.normal, palette), weight));
    }
    (position, math::normalize(normal, f32::EPSILON))
}

/// One type4 row of `lanes` weights (2 to 4): position, normal, the weights, four bone selectors (three times the slot, as in the
/// cloth rows). A selector of a used lane outside the material's bones gives a vertex that weighs nothing (the row keeps its
/// index); the lanes the row does not have weigh nothing and sit on slot 0.
fn parse(row: &[u8], slots: &[u8], lanes: usize) -> SkinVertex {
    let field =
        |index: usize| f32::from_le_bytes([row[index * 4], row[index * 4 + 1], row[index * 4 + 2], row[index * 4 + 3]]);
    let mut bones = [0; LANES];
    let mut valid = true;
    for (lane, bone) in bones.iter_mut().enumerate().take(lanes) {
        let selector = (field(6 + lanes + lane) * BONE_INDEX_RECIPROCAL).trunc();
        match slots.get(selector as usize).filter(|_| selector >= 0.0) {
            Some(&slot) => *bone = slot,
            None => valid = false,
        }
    }
    SkinVertex {
        position: [field(0), field(1), field(2)],
        normal: [field(3), field(4), field(5)],
        weights: core::array::from_fn(|lane| if valid && lane < lanes { field(6 + lane) } else { 0.0 }),
        bones,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::scene::{Asset, BoneBinding};
    use openosaka_content::model::{
        GeometryDef, MaterialDef, MeshDef, ModelAsset, PrimitiveMode, ShaderKind, SubmeshDef, TransformNode,
    };

    fn geometry(mask: u32, lanes: usize, xs: &[f32], indices: &[u16]) -> GeometryDef {
        let mut vertex_bytes = Vec::new();
        for &x in xs {
            let mut fields = vec![x, 0.0, 0.0, 0.0, 0.0, 1.0];
            fields.extend((0..lanes).map(|lane| if lane == 0 { 1.0 } else { 0.0 }));
            fields.extend([0.0; 6]);
            vertex_bytes.extend(fields.into_iter().flat_map(f32::to_le_bytes));
        }
        GeometryDef {
            name: "body".into(),
            vertex_count: xs.len() as u32,
            vertex_bytes,
            index_bytes: indices.iter().flat_map(|index| index.to_le_bytes()).collect(),
            index_count: indices.len() as u32,
            mode: PrimitiveMode::Triangles,
            stride: (48 + lanes * 4) as u32,
            mask,
        }
    }

    fn assets(geometries: Vec<GeometryDef>) -> SceneAssets {
        let identity = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let transforms = ["osakaRoot", "osaka2002"]
            .into_iter()
            .map(|name| TransformNode { name: name.into(), attribute: 4, scalars: identity, bind_tail: None })
            .collect();
        let submeshes = (0..geometries.len())
            .map(|geometry_index| SubmeshDef {
                material: "body".into(),
                geometry: "body".into(),
                material_index: 0,
                geometry_index,
            })
            .collect();
        let model = ModelAsset {
            name: "OSAKA".into(),
            nodes: Vec::new(),
            transforms,
            materials: vec![MaterialDef {
                name: "body".into(),
                shader: ShaderKind::Skinned,
                source_type: 4,
                resource: String::new(),
                source_resource: String::new(),
                rgba: [1.0; 4],
                extra: None,
                bone_names: vec!["osaka2002".into()],
                cloth: None,
                texture_name: None,
                effect: None,
            }],
            geometries,
            meshes: vec![MeshDef { name: "body".into(), submeshes }],
            roots: Vec::new(),
            textures: Vec::new(),
            physics: None,
            lights: Vec::new(),
        };
        SceneAssets {
            assets: vec![Asset {
                name: "OSAKA".into(),
                layer: openosaka_content::Origin::Base,
                model,
                resources: Vec::new(),
                material_bones: vec![vec![BoneBinding { asset: 0, transform: 1 }]],
                material_resources: Vec::new(),
                geometry_bounds: Vec::new(),
            }],
            textures: Vec::new(),
            texture_file_indices: Default::default(),
            texture_name_indices: Default::default(),
            decorations: Vec::new(),
            source_asset_count: 1,
            worn_start: 1,
            speeches: false,
            actor_asset: Some(0),
            effects: Vec::new(),
        }
    }

    #[test]
    fn body_mesh_accepts_each_skin_layout_and_rejects_cross_geometry_indices() {
        for (mask, lanes) in [(0x0cc3, 2), (0x0dc3, 3), (0x0fc3, 4)] {
            let assets = assets(vec![
                geometry(mask, lanes, &[1.0, 2.0, 3.0], &[0, 1, 2, 0, 1, 3, 0, 1, 4]),
                geometry(mask, lanes, &[4.0, 5.0, 6.0], &[0, 1, 2, 0, 1, 3]),
            ]);
            let pose =
                PoseState::from_scene_assets(&assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [1.0; 3]).unwrap();
            let skin =
                BodySkin::new(&assets, &pose, 0, "body", &[], &Lengths::of(BASE_ACTOR_REFERENCE)).unwrap().unwrap();
            let mesh = skin.mesh();
            assert_eq!(
                mesh.vertices.iter().map(|(position, _)| position[0]).collect::<Vec<_>>(),
                [1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
                "lanes {lanes}"
            );
            assert_eq!(mesh.triangles, [[0, 1, 2], [3, 4, 5]], "lanes {lanes}");
        }
    }

    #[test]
    fn malformed_body_references_are_reported_and_empty_bones_are_skipped() {
        for case in 0..3 {
            let mut assets = assets(vec![geometry(0x0fc3, 4, &[1.0], &[])]);
            match case {
                0 => assets.assets[0].model.meshes[0].submeshes[0].material_index = 1,
                1 => assets.assets[0].model.meshes[0].submeshes[0].geometry_index = 1,
                _ => assets.assets[0].material_bones[0].clear(),
            }
            let pose =
                PoseState::from_scene_assets(&assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [1.0; 3]).unwrap();
            let skin = BodySkin::new(&assets, &pose, 0, "body", &[], &Lengths::of(BASE_ACTOR_REFERENCE));
            let weighted = for_each_weighted(&assets, &pose, 0, Some("body"), |_, _| {});
            if case < 2 {
                assert!(matches!(skin, Err(SceneError::OutOfRange { .. })), "case {case}");
                assert!(matches!(weighted, Err(SceneError::OutOfRange { .. })), "case {case}");
            } else {
                assert!(matches!(skin, Ok(None)));
                assert!(weighted.is_ok());
            }
        }
    }

    #[test]
    fn body_skin_ignores_vertex_records_beyond_the_declared_count() {
        let mut geometry = geometry(0x0fc3, 4, &[1.0, 2.0], &[]);
        geometry.vertex_count = 1;
        let assets = assets(vec![geometry]);
        let pose =
            PoseState::from_scene_assets(&assets, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0], [1.0; 3]).unwrap();
        let skin = BodySkin::new(&assets, &pose, 0, "body", &[], &Lengths::of(BASE_ACTOR_REFERENCE)).unwrap().unwrap();
        assert_eq!(skin.mesh().vertices.len(), 1);
        let mut positions = Vec::new();
        for_each_weighted(&assets, &pose, 0, Some("body"), |position, _| positions.push(position)).unwrap();
        assert_eq!(positions, [[1.0, 0.0, 0.0]]);
    }

    /// A skin of two clusters of vertices, 100 units apart, on one bone that does not move.
    fn two_clusters() -> BodySkin {
        let vertex = |x: f32, y: f32| SkinVertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            weights: [1.0, 0.0, 0.0, 0.0],
            bones: [0; LANES],
        };
        let all: Vec<SkinVertex> =
            [0.0, 100.0].into_iter().flat_map(|x| (0..6).map(move |y| vertex(x, y as f32))).collect();
        BodySkin {
            nodes: vec![PoseNodeId::for_test(0)],
            palettes: vec![math::IDENTITY],
            all,
            triangles: Vec::new(),
            ignored: vec![false],
            lengths: Lengths::of(BASE_ACTOR_REFERENCE),
        }
    }

    /// The skeleton `spine -> shoulder -> arm -> hand -> {finger, thumb}`: a capsule that names the shoulder and the arm leaves out the
    /// skin of the hand, the finger and the thumb too, and nothing above or beside the limb.
    #[test]
    fn the_skin_of_a_limb_is_ignored_down_to_its_fingers() {
        let id = PoseNodeId::for_test;
        let (spine, neck, shoulder, arm, hand, finger, thumb) = (id(0), id(1), id(2), id(3), id(4), id(5), id(6));
        let parents = [(neck, spine), (shoulder, spine), (arm, shoulder), (hand, arm), (finger, hand), (thumb, hand)];
        let parent = |node: PoseNodeId| parents.iter().find(|(child, _)| *child == node).map(|(_, parent)| *parent);
        let nodes = [spine, neck, shoulder, arm, hand, finger, thumb];
        let ignored = below(&nodes, &[shoulder, arm], parent);
        assert_eq!(ignored, [false, false, true, true, true, true, true]);
        assert_eq!(below(&nodes, &[], parent), [false; 7], "no capsule flagged, nothing ignored");
    }

    /// A strip of two bones is packed in 56 bytes (two weights, four selectors, as the exporter writes it): the type-4 reader
    /// reads it, with the lanes it does not have weighing nothing.
    #[test]
    fn a_row_of_two_weight_lanes_is_read() {
        let floats = [1.0, 2.0, 3.0, 0.0, 1.0, 0.0, 0.75, 0.25, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let row: Vec<u8> = floats.iter().flat_map(|value: &f32| value.to_le_bytes()).collect();
        let slots = [7, 9];
        let vertex = parse(&row, &slots, 2);
        assert_eq!(vertex.position, [1.0, 2.0, 3.0]);
        assert_eq!(vertex.weights, [0.75, 0.25, 0.0, 0.0]);
        assert_eq!(vertex.bones[..2], [9, 7]);
        assert!(vertex.weighs());
    }

    /// The x of the vertices the points of `garment` keep.
    fn kept(garment: &GarmentSkin) -> Vec<f32> {
        garment
            .near
            .iter()
            .flatten()
            .filter(|&&entry| entry != NO_VERTEX)
            .map(|&entry| garment.chosen[entry].position[0])
            .collect()
    }

    #[test]
    fn two_garments_of_the_same_size_keep_their_own_nearest_vertices() {
        let skin = two_clusters();
        let loose = [true; 3];
        let (mut one, mut two) = (GarmentSkin::default(), GarmentSkin::default());
        skin.prepare(&mut one, &[[1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [1.0, 2.0, 1.0]], &loose);
        skin.prepare(&mut two, &[[99.0, 0.0, 1.0], [99.0, 1.0, 1.0], [99.0, 2.0, 1.0]], &loose);
        let (first, second) = (kept(&one), kept(&two));
        assert!(!first.is_empty() && first.iter().all(|&x| x == 0.0), "the first keeps the near cluster: {first:?}");
        assert!(
            !second.is_empty() && second.iter().all(|&x| x == 100.0),
            "the second keeps the far cluster: {second:?}"
        );
        // Preparing again fits nothing: the lists stay where they are, and the other garment's with them.
        skin.prepare(&mut one, &[[1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [1.0, 2.0, 1.0]], &loose);
        assert_eq!(kept(&two), second);
    }

    /// The plane of a point is found once, where the point stands when the update begins: the distance is then taken wherever the
    /// point is in the substeps of the update, against that plane, and a point that began out of reach has none to meet.
    #[test]
    fn a_point_meets_the_plane_it_had_when_the_update_began() {
        let skin = two_clusters();
        let (near, far) = ([1.0, 2.0, 1.0], [50.0, 2.0, 1.0]);
        let mut garment = GarmentSkin::default();
        skin.prepare(&mut garment, &[near, far], &[true; 2]);
        let stands = |p: Vec3, expected: f32, what: &str| {
            let (normal, gap) = garment.contact(0, p).expect(what);
            assert!(
                normal[0].abs() < 1e-4 && normal[1].abs() < 1e-4 && (normal[2] - 1.0).abs() < 1e-4,
                "{what}: {normal:?}"
            );
            assert!((gap - expected).abs() < 1e-4, "{what}: {gap} against {expected}");
        };
        stands(near, 1.0, "outside the plane by its distance");
        stands([30.0, 9.0, 0.25], 0.25, "the same plane, wherever the point has moved to");
        stands([1.0, 2.0, -2.0], -2.0, "and inside it by a negative distance");
        assert_eq!(garment.contact(1, near), None, "no plane for a point that began beyond the reach");
        assert_eq!(garment.contact(2, near), None, "no point, no plane");
        assert_eq!(GarmentSkin::default().contact(0, near), None, "no lists, no plane");
    }

    /// Where the soft hold is faded, the contact floor is the signed room the authored pose leaves outside the plane, at most the
    /// padding: a pose already inside the plane is not pushed out to it, and a point the hold still owns gets no floor.
    #[test]
    fn a_faded_point_keeps_only_the_room_its_authored_pose_leaves() {
        let skin = two_clusters();
        let points = [[1.0, 1.0, 1.0], [1.0, 2.0, 1.0], [1.0, 3.0, 1.0]];
        let mut garment = GarmentSkin::default();
        skin.prepare(&mut garment, &points, &[true; 3]);
        let rigid = [[1.0, 1.0, -1.0], [1.0, 2.0, 5.0], [1.0, 3.0, 5.0]];
        garment.fit_padding(&rigid, &[0.5; 3], &[0.0, 0.0, 1.0], 2.0);
        let floors: Vec<f32> = garment.planes().map(|(.., floor)| floor).collect();
        assert!((floors[0] + 1.5).abs() < 1e-4, "inside the plane, the floor stays inside: {floors:?}");
        assert!((floors[1] - 2.0).abs() < 1e-4, "outside, at most the padding: {floors:?}");
        assert_eq!(floors[2], f32::NEG_INFINITY, "the hold owns this point");
    }

    /// A bone whose segment runs 10 units up the y axis: ten vertices it carries (the most) at distances 1 to 10 from it, one
    /// of them past the end of the segment, plus vertices another bone carries and a bone that carries too few.
    #[test]
    fn a_capsule_radius_is_the_90th_percentile_of_the_distance_of_the_vertices_its_bone_carries() {
        let (bone, other, sparse) = (PoseNodeId::for_test(0), PoseNodeId::for_test(1), PoseNodeId::for_test(2));
        let segment = |bone| Some((bone, [0.0, 0.0, 0.0], [0.0, 10.0, 0.0]));
        // The third capsule has no segment (a bone with no bind matrix): no radius, whatever the vertices.
        let segments = [segment(bone), segment(sparse), None];
        let mut vertices: Vec<(Vec3, [(PoseNodeId, f32); LANES])> = Vec::new();
        // Distances 1..=9 beside the segment, and 10 as the distance to the end point (the segment stops at y 10).
        for distance in 1..=9 {
            vertices.push(([distance as f32, 5.0, 0.0], [(bone, 0.6), (other, 0.4), (other, 0.0), (other, 0.0)]));
        }
        vertices.push(([0.0, 20.0, 0.0], [(other, 0.3), (bone, 0.7), (other, 0.0), (other, 0.0)]));
        // The other bone carries these the most: they are not the bone's.
        vertices.extend((0..20).map(|_| ([500.0, 5.0, 0.0], [(bone, 0.4), (other, 0.6), (other, 0.0), (other, 0.0)])));
        // Seven vertices only: one short of MIN_FIT_VERTICES.
        vertices.extend(
            (0..MIN_FIT_VERTICES - 1)
                .map(|_| ([2.0, 5.0, 0.0], [(sparse, 1.0), (sparse, 0.0), (sparse, 0.0), (sparse, 0.0)])),
        );
        let radii = fit_radii(&segments, vertices);
        // Sorted distances 1..=10: rank 0.9 * 9 = 8.1 between 9 and 10.
        assert!((radii[0].unwrap() - 9.1).abs() < 1e-5, "{radii:?}");
        assert_eq!(radii[1], None, "a bone that carries fewer than MIN_FIT_VERTICES has no radius");
        assert_eq!(radii[2], None, "a capsule with no segment has no radius");
    }
}
