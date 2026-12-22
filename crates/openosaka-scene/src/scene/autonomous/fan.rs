//! The wind of the electric fan: the air its blade drives, read from the blade pose of the previous update.
use core::f32::consts::{PI, TAU};

use openosaka_core::math;

use crate::{
    SceneError,
    animation::{PoseNodeId, PoseState},
    physics::wind::Wind,
    scene::SceneAssets,
};

/// The blade of the fan model. The `osakaSenpuki*` clips turn it about its local Z axis, the axis the air flows along
/// (+Z faces the guard), and turn the head that carries it about Y. Source: the `senpukiFanVC` and `senpukiHeadVC`
/// tracks of the four `osakaSenpuki*` clips; LIKELY for the sign of the axis (the guard sits at +Z of the motor).
const BLADE: &str = "senpukiFanVC";
/// Index of the blade's Z Euler angle in the node scalars (`math::local_matrix`: translation, then `rx, ry, rz`).
const BLADE_ANGLE: usize = 5;
/// Radians the blade turns per update at full speed: the steady turn of `osakaSenpuki00` and `osakaSenpuki01`, which the
/// ramps of `osakaSenpukiOn00` and `osakaSenpukiOff00` reach or leave. Source: the `senpukiFanVC` rotation track of
/// `osakaSenpuki00` (a step of 0.2 pi per frame).
const FULL_TURN: f32 = 0.628;
/// Squared-length floor of the blade axis normalisation. The fan is not source arithmetic, so the source's SSE floor
/// does not apply.
const AXIS_EPSILON: f32 = f32::EPSILON;
/// Share of the way to the target the strength covers per update; it smooths the jitter of the sampled blade.
const EASE: f32 = 0.1;
/// Strength below which the fan counts as calm and the push is exactly zero.
const CALM: f32 = 1e-3;

/// The blade of the fan in the scene and what it did in the previous update.
pub(super) struct Fan {
    blade: PoseNodeId,
    angle: Option<f32>,
    strength: f32,
}

impl Fan {
    /// The fan of the scene, `None` when no model has its blade.
    pub(super) fn find(assets: &SceneAssets, pose: &PoseState) -> Option<Self> {
        let blade = (0..assets.source_asset_count()).find_map(|asset| pose.find_node(asset, BLADE))?;
        Some(Self { blade, angle: None, strength: 0.0 })
    }

    /// Forgets the blade's past: the next update measures no turn, as at construction.
    pub(super) fn restart(&mut self) {
        (self.angle, self.strength) = (None, 0.0);
    }

    /// The wind of one update: the blade's place and the world direction of its axis, as strong as how fast the blade
    /// turns (0 to 1). The clips author the turn, so the wind rises as one spins the blade up, follows the sweeping head
    /// and dies down as one stops it; the stream itself (who stands in it) is [`Wind`]. A fan the room does not draw (not
    /// owned) does not blow.
    pub(super) fn wind(&mut self, pose: &PoseState) -> Result<Wind, SceneError> {
        let angle = pose.local_scalars(self.blade)?[BLADE_ANGLE];
        let turn = self.angle.replace(angle).map_or(0.0, |before| angle - before);
        let drawn = pose.render_enabled(self.blade)?;
        self.strength = eased(self.strength, if drawn { turn } else { 0.0 });
        if self.strength == 0.0 {
            return Ok(Wind::CALM);
        }
        let blade = pose.fresh_actor_fk(self.blade)?;
        Ok(Wind {
            origin: Some([blade[12], blade[13], blade[14]]),
            axis: math::normalize([blade[8], blade[9], blade[10]], AXIS_EPSILON),
            strength: self.strength,
        })
    }
}

/// `strength` moved toward the speed of a `turn` of the blade in one update (radians, either direction, any number of
/// whole turns), where [`FULL_TURN`] is 1.
fn eased(strength: f32, turn: f32) -> f32 {
    let speed = ((turn + PI).rem_euclid(TAU) - PI).abs();
    let strength = strength + ((speed / FULL_TURN).min(1.0) - strength) * EASE;
    if strength < CALM { 0.0 } else { strength }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(turn: f32) -> f32 {
        (0..200).fold(0.0, |strength, _| eased(strength, turn))
    }

    #[test]
    fn the_wind_follows_the_speed_of_the_blade_in_either_direction() {
        assert_eq!(settle(0.0), 0.0);
        assert!((settle(FULL_TURN) - 1.0).abs() < 1e-3);
        assert!((settle(-FULL_TURN) - 1.0).abs() < 1e-3);
        let half = settle(FULL_TURN / 2.0);
        assert!((half - 0.5).abs() < 1e-3, "{half}");
        assert!((settle(3.0 * FULL_TURN) - 1.0).abs() < 1e-3, "faster than full speed does not blow harder");
        // A turn across the wrap of the angle is the short way round.
        assert!((settle(TAU - FULL_TURN) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn the_wind_dies_down_to_exactly_zero_when_the_blade_stops() {
        let blowing = settle(FULL_TURN);
        let calm = (0..200).fold(blowing, |strength, _| eased(strength, 0.0));
        assert_eq!(calm, 0.0);
        assert!(eased(blowing, 0.0) < blowing && eased(blowing, 0.0) > 0.0);
    }
}
