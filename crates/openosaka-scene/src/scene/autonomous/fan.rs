//! The wind of the electric fan: the air its blade drives, read from the blade as the game draws it.
use openosaka_core::math::{self, Vec3};

use crate::{
    SceneError,
    animation::{PoseNodeId, PoseState},
    scene::SceneAssets,
};

/// The blade of the fan model. The `osakaSenpuki*` clips turn it about its local Z axis, the axis the air flows along
/// (+Z faces the guard), and turn the head that carries it about Y. Source: the `senpukiFanVC` and `senpukiHeadVC`
/// tracks of the four `osakaSenpuki*` clips; LIKELY for the sign of the axis (the guard sits at +Z of the motor).
const BLADE: &str = "senpukiFanVC";
/// Share of the way to the target the wind covers per update: about half a second to rise or die down, so a blade
/// that a clip starts or stops does not jerk the hair.
const EASE: f32 = 0.03;

/// The blade of the fan in the scene and what it did in the previous update.
pub(super) struct Fan {
    blade: PoseNodeId,
    rotation: Option<[f32; 3]>,
    strength: f32,
}

impl Fan {
    /// The fan of the scene, `None` when no model has its blade.
    pub(super) fn find(assets: &SceneAssets, pose: &PoseState) -> Option<Self> {
        let blade = (0..assets.source_asset_count()).find_map(|asset| pose.find_node(asset, BLADE))?;
        Some(Self { blade, rotation: None, strength: 0.0 })
    }

    /// The wind of one update: the world direction of the blade's axis, as long as how much the fan blows (0 to 1). The
    /// fan blows while its blade turns, which the clips author: the wind rises as a clip starts the blade and dies down
    /// as it stops it, wherever the head is turned.
    pub(super) fn wind(&mut self, pose: &PoseState) -> Result<Vec3, SceneError> {
        // The Euler angles `rx, ry, rz` follow the translation in the scalars (`math::local_matrix`).
        let [_, _, _, rx, ry, rz, ..] = pose.local_scalars(self.blade)?;
        let rotation = [rx, ry, rz];
        let turning = self.rotation.replace(rotation).is_some_and(|before| before != rotation);
        self.strength += (f32::from(u8::from(turning)) - self.strength) * EASE;
        let blade = pose.fresh_actor_fk(self.blade)?;
        Ok(math::scale(math::normalize([blade[8], blade[9], blade[10]], f32::EPSILON), self.strength))
    }
}
