//! What she stands on moves with her: a thing that hangs from her but not from her hips is blended in the frame of her place
//! and heading, so both turn the same way around in the same time.

use super::quat::{Quat, conj, euler_to_quat, mul, quat_to_euler};
use super::{DEGENERATE_ANGLE, ROTATION, TRANSLATION, rotation_of};

/// Her place on the floor and her heading there. How she leans and how high her hips are is left out: a wheel stays on the
/// floor.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::world) struct Ground {
    /// Where her hips are, with the height 0.
    place: [f32; 3],
    /// The turn about the upright axis of how her hips are turned.
    heading: Quat,
}

impl Ground {
    /// The ground under hips at `hips`, turned as `orientation`.
    pub(in crate::world) fn under(hips: [f32; 3], orientation: &Quat) -> Self {
        let size = orientation[0].hypot(orientation[2]);
        // Upside down she has no heading.
        let heading = if size < DEGENERATE_ANGLE {
            [1.0, 0.0, 0.0, 0.0]
        } else {
            [orientation[0] / size, 0.0, orientation[2] / size, 0.0]
        };
        Self { place: [hips[0], 0.0, hips[2]], heading }
    }

    /// `words` of a thing as seen from this ground: it is at `place` in the room, under a bone turned as `bone`.
    pub(in crate::world) fn enter(&self, words: &[f32; 9], place: [f32; 3], bone: &Quat) -> [f32; 9] {
        let mut seen = *words;
        let away = [0, 1, 2].map(|axis| place[axis] - self.place[axis]);
        seen[TRANSLATION].copy_from_slice(&turned(&conj(&self.heading), away));
        let world = mul(bone, &euler_to_quat(&rotation_of(words)));
        seen[ROTATION].copy_from_slice(&quat_to_euler(&mul(&conj(&self.heading), &world), &rotation_of(words)));
        seen
    }

    /// The place in the room of a thing `seen` from this ground, and its rotation words under a bone turned as `bone`, the
    /// triple nearest `reference`.
    pub(in crate::world) fn leave(&self, seen: &[f32; 9], bone: &Quat, reference: &[f32; 9]) -> ([f32; 3], [f32; 3]) {
        let away = turned(&self.heading, [seen[0], seen[1], seen[2]]);
        let world = mul(&self.heading, &euler_to_quat(&rotation_of(seen)));
        let words = quat_to_euler(&mul(&conj(bone), &world), &rotation_of(reference));
        ([0, 1, 2].map(|axis| away[axis] + self.place[axis]), words)
    }
}

/// `vector` turned by `q`.
fn turned(q: &Quat, vector: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = vector.map(f64::from);
    let turned = mul(&mul(q, &[0.0, x, y, z]), &conj(q));
    [turned[1] as f32, turned[2] as f32, turned[3] as f32]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// She turns half around on a thing in front of her: seen from her nothing moves, and from where she is presented the
    /// thing is as far in front of her as ever, at its own height.
    #[test]
    fn a_thing_under_her_turns_with_her() {
        let level = [1.0, 0.0, 0.0, 0.0];
        let thing = |yaw: f32| [0.0, 0.0, 0.0, 0.0, yaw, 0.0, 1.0, 1.0, 1.0];
        let ground = |yaw: f32| Ground::under([100.0, 94.0, 200.0], &euler_to_quat(&[0.1, yaw, 0.0]));
        let before = ground(0.0).enter(&thing(0.0), [100.0, 5.0, 210.0], &level);
        let half = std::f32::consts::PI;
        let after = ground(half).enter(&thing(half), [100.0, 5.0, 190.0], &level);
        for (word, (a, b)) in before.iter().zip(&after).enumerate() {
            let apart = if ROTATION.contains(&word) { (a - b).sin() } else { a - b };
            assert!(apart.abs() < 1e-3, "{before:?} {after:?}");
        }
        let (place, turn) = ground(half / 2.0).leave(&after, &level, &thing(half / 2.0));
        assert!((place[1] - 5.0).abs() < 1e-3, "it left the floor: {place:?}");
        assert!(((place[0] - 100.0).hypot(place[2] - 200.0) - 10.0).abs() < 0.05, "{place:?}");
        assert!((turn[1] - half / 2.0).abs() < 1e-3, "{turn:?}");
    }
}
