//! Checking a physics descriptor against the model it belongs to.
use super::{Cut, MAX_CAPSULES, MAX_CLOTH_PROFILES, MAX_NAME, MAX_VOLUMES, PhysicsDef};
use crate::model::ModelAsset;
use crate::{ContentError, Result};

impl PhysicsDef {
    /// Checks the descriptor `self` of `model` against it: counts within the `MAX_*` bounds, finite numbers, and every name it
    /// refers to present (a capsule's bones among the model's nodes and transforms, a volume's geometry, the body mesh, a
    /// cloth profile's material with a `cloth`). Errors name the model and the element.
    pub fn validate(&self, model: &ModelAsset) -> Result<()> {
        let name = &model.name;
        let bad = |what: String| Err(ContentError::Contract(format!("{name}: physics: {what}")));
        for (count, max, what) in [
            (self.capsules.len(), MAX_CAPSULES, "capsules"),
            (self.volumes.len(), MAX_VOLUMES, "volumes"),
            (self.cloth.len(), MAX_CLOTH_PROFILES, "cloth profiles"),
        ] {
            if count > max {
                return bad(format!("{count} {what}, at most {max}"));
            }
        }
        let long = self
            .capsules
            .iter()
            .flat_map(|capsule| [&capsule.from, &capsule.to])
            .chain(self.volumes.iter().map(|volume| &volume.geometry))
            .chain(&self.body_mesh)
            .chain(&self.head_mesh)
            .chain(self.cloth.iter().map(|(material, _)| material))
            .find(|name| name.len() > MAX_NAME);
        if let Some(name) = long {
            return bad(format!("a name of {} bytes, at most {MAX_NAME}", name.len()));
        }
        let bone =
            |bone: &str| model.transforms.iter().any(|t| t.name == bone) || model.nodes.iter().any(|n| n.name == bone);
        for capsule in &self.capsules {
            for end in [&capsule.from, &capsule.to] {
                if !bone(end) {
                    return bad(format!(
                        "capsule {}->{}: `{end}` is not a node of the model",
                        capsule.from, capsule.to
                    ));
                }
            }
            if capsule.radius.is_some_and(|radius| !radius.is_finite() || radius <= 0.0) {
                return bad(format!("capsule {}->{}: radius is not a positive number", capsule.from, capsule.to));
            }
        }
        for volume in &self.volumes {
            if !model.geometries.iter().any(|geometry| geometry.name == volume.geometry) {
                return bad(format!("volume `{}`: the model has no such geometry", volume.geometry));
            }
            if matches!(volume.cut, Cut::Top(top) if !top.is_finite() || top <= 0.0) {
                return bad(format!("volume `{}`: the top cut is not a positive length", volume.geometry));
            }
        }
        for (what, mesh) in [("body", &self.body_mesh), ("head", &self.head_mesh)] {
            if let Some(mesh) = mesh
                && !model.meshes.iter().any(|candidate| &candidate.name == mesh)
            {
                return bad(format!("{what} mesh `{mesh}`: the model has no such mesh"));
            }
        }
        for (material, _) in &self.cloth {
            if !model.materials.iter().any(|candidate| &candidate.name == material && candidate.cloth.is_some()) {
                return bad(format!("cloth profile `{material}`: the model has no cloth material of that name"));
            }
        }
        if let Some(radii) = self.hair.and_then(|hair| hair.strand_radii)
            && radii.iter().any(|radius| !radius.is_finite() || *radius < 0.0)
        {
            return bad("hair strand radii are not finite lengths".into());
        }
        Ok(())
    }
}
