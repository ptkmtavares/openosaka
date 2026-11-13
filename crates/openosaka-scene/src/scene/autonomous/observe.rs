//! Read-only views of the garments for the tools that measure them (the dress audit of `openosaka-runtime`): what a dress is made of,
//! where it is drawn from, where the body carries it, what it collides with. Nothing here changes the simulation.
use super::*;

/// What a garment is made of, fixed at load (its links rest at their derived lengths from the first update on).
#[derive(Clone, Debug)]
pub struct ClothShape {
    /// The model the garment belongs to.
    pub model: String,
    /// The geometry of the garment.
    pub geometry: String,
    /// The triangles of its drawn mesh (indices into the points of the solver).
    pub triangles: Vec<[u32; 3]>,
    /// Its links: the two points and the rest length of each.
    pub links: Vec<(u32, u32, f32)>,
    /// How the modern dress behaves (the profile of the material; the original dress reads none of it).
    #[cfg(feature = "modern-physics")]
    pub profile: openosaka_content::physics::ClothProfile,
}

/// A garment as of the last update.
#[derive(Clone, Debug)]
pub struct ClothView {
    /// Whether the garment was drawn, so the update advanced it (a hidden garment keeps its last state).
    pub drawn: bool,
    /// Where the body carries every point rigidly: its source skinning with the palette of the dynamic bone (a pinned point is at
    /// its baseline).
    pub rigid: Vec<Vec3>,
    /// The six helper colliders of the dress as `(a, b, radius)`, a sphere with `a == b` (`None` before the first update).
    #[cfg(feature = "modern-physics")]
    pub helpers: Option<[(Vec3, Vec3, f32); 6]>,
    /// The body capsules that held a pinned point of the garment at its first update (bit `i`: the `i`-th of the collider world);
    /// `None` before that, and while `secondary_physics` is off.
    #[cfg(feature = "modern-physics")]
    pub pinned: Option<u32>,
}

impl AutonomousScene<'_> {
    /// What every garment is made of, in scene order (the order of [`cloth_states`](Self::cloth_states)). Read after the first
    /// update: the rest lengths of the links are derived at the cold seed.
    pub fn cloth_shapes(&self) -> Vec<ClothShape> {
        self.cloths
            .iter()
            .map(|cloth| {
                let asset = &self.assets.assets[cloth.asset_index];
                let geometry = &asset.model.geometries[cloth.geometry_index];
                let link = |(a, b, rest): (usize, usize, f32)| {
                    (u32::try_from(a).unwrap_or(u32::MAX), u32::try_from(b).unwrap_or(u32::MAX), rest)
                };
                ClothShape {
                    model: asset.name.clone(),
                    geometry: geometry.name.clone(),
                    triangles: geometry.triangles(),
                    links: cloth.solver.links().map(link).collect(),
                    #[cfg(feature = "modern-physics")]
                    profile: cloth.solver.profile(),
                }
            })
            .collect()
    }

    /// Every garment as of the last update, in scene order.
    pub fn cloth_views(&self) -> Result<Vec<ClothView>, SceneError> {
        let actor_drawn = self.pose.render_enabled(self.actor_root)?;
        self.cloths
            .iter()
            .map(|cloth| {
                let mut drawn = false;
                for entry in self.queue.iter().filter(|entry| entry.asset_index == cloth.asset_index) {
                    let mesh = &self.assets.assets[entry.asset_index].model.meshes[entry.mesh_index];
                    if entry
                        .submeshes
                        .iter()
                        .any(|&submesh| mesh.submeshes[submesh].geometry_index == cloth.geometry_index)
                        && self.pose.render_enabled(entry.transform_node)?
                    {
                        drawn = true;
                        break;
                    }
                }
                Ok(ClothView {
                    drawn: drawn && actor_drawn,
                    rigid: cloth.solver.carried_points(&cloth.palette_scratch),
                    #[cfg(feature = "modern-physics")]
                    helpers: cloth.solver.helper_capsules(),
                    #[cfg(feature = "modern-physics")]
                    pinned: cloth.solver.pinned(),
                })
            })
            .collect()
    }

    /// A witness of the body for the tools that measure a garment against it (see [`BodyWitness`]): built from the pose and the
    /// queue as they are now, whether `secondary_physics` is on or off.
    #[cfg(feature = "modern-physics")]
    pub fn body_witness(&self) -> Result<BodyWitness, SceneError> {
        BodyWitness::new(self.assets, &self.pose, &self.queue, self.osaka_asset)
    }

    /// Poses the capsules of `witness` and skins its body mesh as the pose of the last update has them: the presented pose, the one
    /// the renderer draws.
    #[cfg(feature = "modern-physics")]
    pub fn observe_body(&mut self, witness: &mut BodyWitness) -> Result<(), SceneError> {
        witness.observe(&mut self.pose, self.epoch)
    }
}
