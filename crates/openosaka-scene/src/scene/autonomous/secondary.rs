//! The `secondary_physics` setting of the scene: what it builds, and the read-only measures of what it does.
use super::{
    AutonomousScene, BodyMesh, ColliderWorld, GarmentCost, ModernHair, Penetration, SceneError, SecondaryStats,
    StrandClearance, contract, derive_strand_clearance,
};
use crate::physics::modern_hair::Hang;
use crate::physics::strands::{AddedStrands, rest_up};

impl AutonomousScene<'_> {
    /// Applies the `secondary_physics` setting at any time: builds (or drops) the collider world from the current pose
    /// and queue and the modern hair, so a change while running restarts their state (the garments' cost and solver too).
    /// With it the shared modern solver drives the hair (and the dress); without it the original solvers run untouched.
    /// Fails with a `SceneError` when a target of a base model's physics descriptor is missing. A collider a mod model's
    /// descriptor names and the model lacks is skipped; the returned lines (`warning: <layer>/<model>: collider <what>
    /// skipped: <reason>`, one per skipped collider, empty when off) are for the caller to print once per world it keeps, on
    /// stderr (stdout belongs to the MCP server).
    pub fn set_secondary_physics(&mut self, on: bool) -> Result<Vec<String>, SceneError> {
        let mut lines = Vec::new();
        let mut strands = None;
        self.secondary = if on {
            let (world, skipped) = ColliderWorld::new(self.assets, &self.pose, &self.queue, self.osaka_asset)?;
            lines = skipped.iter().map(ToString::to_string).collect();
            let actor = &self.assets.assets[self.osaka_asset];
            let def = openosaka_content::physics::effective(&actor.model).hair.as_ref();
            let clearance = match def.and_then(|hair| hair.strand_radii) {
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
            let head = (self.osaka_asset, self.hair_state.head);
            let mut hair = ModernHair::new(
                &self.hair_state.hair,
                self.hair_state.hair_rest_in_head,
                clearance,
                world.hair_face(self.assets, &self.pose, head, &mut lines)?,
                world.reference_length(),
            );
            if let Some(def) = def {
                hair = hair.hanging(Hang { shares: def.hang, up: rest_up(&actor.model, "head")? });
                if !def.strands.is_empty() {
                    strands = AddedStrands::new(
                        &actor.model,
                        &self.pose,
                        self.osaka_asset,
                        &def.strands,
                        world.reference_length(),
                    )?;
                }
            }
            Some((world, hair))
        } else {
            None
        };
        // Without the modern hair the added strands keep their modelled pose: the original solver knows only the guides.
        if let Some(old) = core::mem::replace(&mut self.hair_state.strands, strands) {
            old.release(&mut self.pose)?;
        }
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
    pub(crate) fn reference_lengths(&self) -> Option<(f32, f32)> {
        let (world, hair) = self.secondary.as_ref()?;
        Some((world.reference_length(), hair.reference_length()))
    }

    /// Read-only witness: the skinned vertices of the actor's body mesh as `(position, normal)`, as of the last update,
    /// and its triangles (indices into them), for measuring how far a garment is inside the body (empty while the secondary physics is off). Never changes the
    /// simulation.
    pub fn body_skin(&mut self) -> Result<BodyMesh, SceneError> {
        let Some((world, _)) = self.secondary.as_mut() else { return Ok(BodyMesh::default()) };
        world.refresh_skin(&mut self.pose, self.epoch)?;
        Ok(world.body_skin())
    }

    /// How far the hair (guides and segment middles, with the strand's half-width) is inside the room and the body
    /// shapes it collides with, as of the last update (`None` while `secondary_physics` is off). Never changes the
    /// simulation.
    pub fn hair_penetration(&mut self) -> Option<Penetration> {
        let (world, hair) = self.secondary.as_mut()?;
        let guides = hair.penetration(&self.hair_state.hair, world);
        Some(match &mut self.hair_state.strands {
            Some(strands) => guides.and(strands.penetration(world, hair.face())),
            None => guides,
        })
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
}
