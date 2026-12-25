//! The move to a mod's shot. The source's movers stop short of what they follow (the target by up to 65 units, the scalar by
//! 10), which suits a camera that follows somebody and not one that frames a point; a shot eases in, arrives exactly and stays.
//! Not in the original.
use super::Vec3;

/// How fast a shot is reached, per millisecond: the rate of a critically damped spring, which has covered 95 % of the way after
/// about two seconds. A design value.
const RATE: f32 = 0.0024;
/// What is left of the way when it ends on the shot, in units of the target and in parts of the scalar: under a tenth of a pixel
/// at the closest framing.
const REST: f32 = 1.0e-3;

/// The speed of the camera on its way to a shot: of the target, in units, and of the logarithm of the scalar, per millisecond.
#[derive(Default)]
pub(super) struct ShotMove {
    target: Vec3,
    zoom: f32,
}

/// One step of a critically damped spring from `value` to `goal`, exact for any `dt`.
fn spring(value: f32, speed: &mut f32, goal: f32, dt: f32) -> f32 {
    let offset = value - goal;
    let pull = *speed + RATE * offset;
    let left = (-RATE * dt).exp();
    *speed = (*speed - RATE * pull * dt) * left;
    let next = (offset + pull * dt) * left;
    if next.abs() < REST && speed.abs() * dt < REST {
        *speed = 0.0;
        return goal;
    }
    goal + next
}

impl ShotMove {
    /// Moves the pair of `target` and `scalar` towards `shot` for `dt` milliseconds. The scalar moves by its logarithm, so a
    /// zoom looks as fast close by as from afar.
    pub(super) fn advance(&mut self, target: &mut Vec3, scalar: &mut f32, shot: (Vec3, f32), dt: f32) {
        for ((value, speed), goal) in target.iter_mut().zip(&mut self.target).zip(shot.0) {
            *value = spring(*value, speed, goal, dt);
        }
        let zoom = spring((*scalar / shot.1).ln(), &mut self.zoom, 0.0, dt);
        *scalar = if zoom == 0.0 { shot.1 } else { shot.1 * zoom.exp() };
    }
}
