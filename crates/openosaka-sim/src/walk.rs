//! Walk motion object (vtable `004e3674`): preparation `00403b90` and yaw `0045ad30`.
//! SDK math lives in `openosaka_core::math`.
#![expect(
    clippy::neg_cmp_op_on_partial_ord,
    clippy::assign_op_pattern,
    reason = "bit-exact source arithmetic: keep the original form"
)]
use crate::controller::Clip;
use openosaka_core::curve::CachedCurve;
use openosaka_core::math::{
    IDENTITY, Mat4, Vec3, inverse, local_matrix, multiply, normalize, sdk_sincos, transform_position,
};

/// Walk action object state (vtable `004e3674`): clip `+58..+60`, position `+64..+6c`,
/// yaw `+70`, stopped `+78`, direction `+7c..+84`, projection `+88`, rate `+8c`, target `+94..+9c`.
#[derive(Debug, Clone)]
pub struct Walk {
    /// Clip playing this walk.
    pub clip: Clip,
    /// Walk position `+64..+6c`.
    pub position: Vec3,
    /// Yaw `+70`.
    pub yaw: f32,
    /// Whether the walk is stopped `+78`.
    pub stopped: bool,
    /// Unit direction `+7c..+84`.
    pub direction: Vec3,
    /// Projection `+88` of the residual from the last preparation.
    pub remaining: f32,
    /// Playback rate `+8c`.
    pub rate: f32,
    /// Target position `+94..+9c`.
    pub target: Vec3,
}

impl Walk {
    /// Instance node TRS written by the non-additive clip tail `0040371b` from this object.
    pub fn instance(&self) -> [f32; 9] {
        [self.position[0], self.position[1], self.position[2], 0.0, self.yaw, 0.0, 1.0, 1.0, 1.0]
    }

    /// Prepares direction and projection from the walk chain (`00403b90`).
    pub fn prepare<'a, I>(&mut self, chain: I, instance: &[f32; 9])
    where
        I: IntoIterator<Item = &'a [f32; 9]>,
        I::IntoIter: ExactSizeIterator,
    {
        if !self.stopped {
            let preparation = prepare(chain, instance, self.position, self.target);
            self.direction = preparation.direction;
            self.remaining = preparation.projection;
        }
    }

    /// Update `00403d30` motion step plus cursor advance; the group query/instance tail is done
    /// by the owning action. Returns whether the walk keeps running (not stopped).
    pub fn update(&mut self, dt: f32) -> bool {
        if !self.stopped {
            let step = dt * self.rate;
            // FCOMPS remaining, TEST AH,41: below/equal/unordered keeps walking.
            let distance = if !(step + step > self.remaining) {
                self.yaw = yaw(self.direction);
                step
            } else {
                self.stopped = true;
                let limited = if self.remaining < step { self.remaining } else { step };
                if limited > 0.0 { limited } else { 0.0 }
            };
            for (value, direction) in self.position.iter_mut().zip(self.direction) {
                *value = distance * direction + *value;
            }
        }
        self.clip.advance(dt);
        !self.stopped
    }
}

/// Wraps an integer-valued group query using the original's truncation rules. Negative exact multiples yield `period`;
/// nonnegative queries at or above `period` subtract whole periods. Source: `0045d3f0`.
pub fn wrap_query(query: f32, period: f32) -> f32 {
    if query < 0.0 {
        query + (1.0 - query / period).trunc() * period
    } else if query >= period {
        query - (query / period).trunc() * period
    } else {
        query
    }
}

/// Walk preparation chain `[osakaRoot::the, koshi::the]` after the walk group query at
/// `query` (already wrapped): rest scalars overwritten by the clip's TRS tracks, root
/// scale from the 16.66f initializer. Valid while the walk runs alone (state 1).
pub fn sample_chain(
    clip: &openosaka_content::ClipGroup,
    rest_root: [f32; 9],
    rest_koshi: [f32; 9],
    query: f32,
) -> Option<[[f32; 9]; 2]> {
    let mut chain = [rest_root, rest_koshi];
    chain[0][6..9].copy_from_slice(&openosaka_content::OSAKA_ROOT_SCALE);
    for track in &clip.tracks {
        let node = match track.target.as_str() {
            "osakaRoot" => 0,
            "koshi" => 1,
            _ => continue,
        };
        if track.component >= 9 {
            continue;
        }
        let curve =
            CachedCurve::from_segments(&track.curve_name, track.segments.iter().map(|s| (s.duration, s.delta, s.base)))
                .ok()?;
        chain[node][track.component as usize] = curve.sample(query);
    }
    Some(chain)
}

/// SDK normalize epsilon (`0052f1a0`).
const NORMALIZE_EPSILON: f32 = 1.4210855e-14;

fn translation(vector: Vec3) -> Mat4 {
    let mut matrix = IDENTITY;
    matrix[12..15].copy_from_slice(&vector);
    matrix
}

/// Preparation result stored at walk `+7c..+88`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preparation {
    /// Unit direction of the residual.
    pub direction: Vec3,
    /// Signed projection of the residual onto `direction`; not Euclidean distance.
    pub projection: f32,
}

/// Chain matrix `00402c10`: root-first product; the last node contributes translation only.
pub fn chain_matrix<'a, I>(chain: I) -> Mat4
where
    I: IntoIterator<Item = &'a [f32; 9]>,
    I::IntoIter: ExactSizeIterator,
{
    let chain = chain.into_iter();
    let last = chain.len().saturating_sub(1);
    let mut matrix = IDENTITY;
    for (index, values) in chain.enumerate() {
        let local = if index == last { translation([values[0], values[1], values[2]]) } else { local_matrix(values) };
        matrix = multiply(&local, &matrix);
    }
    matrix
}

/// `00403b90`: `chain` holds the animated-root chain node TRS values, `instance` the instance
/// node TRS (rotation Y at `[4]`), `current` the walk position `+64..+6c`, `target` `+94..+9c`.
pub fn prepare<'a, I>(chain: I, instance: &[f32; 9], current: Vec3, target: Vec3) -> Preparation
where
    I: IntoIterator<Item = &'a [f32; 9]>,
    I::IntoIter: ExactSizeIterator,
{
    let chain_matrix = chain_matrix(chain);
    let (cos, sin) = sdk_sincos(instance[4]);
    let rotation = [cos, 0.0, -sin, 0.0, 0.0, 1.0, 0.0, 0.0, sin, 0.0, cos, 0.0, 0.0, 0.0, 0.0, 1.0];
    let stack = multiply(
        &translation([instance[0], instance[1], instance[2]]),
        &translation([-current[0], -current[1], -current[2]]),
    );
    let product = multiply(&chain_matrix, &multiply(&rotation, &stack));
    let mut displacement = transform_position([0.0; 3], &product);
    displacement[1] = 0.0;
    let delta: Vec3 = core::array::from_fn(|i| target[i] - current[i]);
    let direction = normalize(delta, NORMALIZE_EPSILON);
    let residual: Vec3 = core::array::from_fn(|i| delta[i] - displacement[i]);
    let projection = ((residual[2] * direction[2]) + (residual[1] * direction[1])) + (residual[0] * direction[0]);
    Preparation { direction, projection }
}

/// `0045ad30` second output: `fpatan(x, z)` rounded once to 24 bits (live control word `007f`).
pub fn yaw(direction: Vec3) -> f32 {
    f64::from(direction[0]).atan2(f64::from(direction[2])) as f32
}

/// The way she is to face as a clip starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Facing {
    /// Radians about the vertical: 0 looks along `z`, a quarter turn along `x`.
    Heading(f32),
    /// The point `(x, z)` of the room.
    Toward(f32, f32),
}

/// The instance root `(position, yaw)` that has her face `facing` at the first frame of a clip, on the spot of the floor
/// where the pose `chain` under `instance` has her; `stored` is the clip's own chain matrix, as in [`capture_root`]. Not
/// in the original.
pub fn facing_root<'a, I>(instance: &[f32; 9], chain: I, stored: &Mat4, facing: Facing) -> (Vec3, f32)
where
    I: IntoIterator<Item = &'a [f32; 9]>,
    I::IntoIter: ExactSizeIterator,
{
    let standing = multiply(&chain_matrix(chain), &local_matrix(instance));
    let body = transform_position([0.0; 3], &standing);
    let heading = match facing {
        // Her own spot is no direction: she keeps the one she has.
        Facing::Toward(x, z) if (x - body[0]).hypot(z - body[2]) < 1e-3 => yaw([standing[8], 0.0, standing[10]]),
        Facing::Heading(heading) => heading,
        Facing::Toward(x, z) => yaw([x - body[0], 0.0, z - body[2]]),
    };
    // The clip may start turned.
    let turn = heading - yaw([stored[8], 0.0, stored[10]]);
    let offset = transform_position(
        transform_position([0.0; 3], stored),
        &local_matrix(&[0.0, 0.0, 0.0, 0.0, turn, 0.0, 1.0, 1.0, 1.0]),
    );
    ([body[0] - offset[0], instance[1], body[2] - offset[2]], yaw([turn.sin(), 0.0, turn.cos()]))
}

/// Setter instance-root capture `00403329..004033d5`: `T = inverse(stored) * (chain * L)`,
/// position = origin of `T` with Y replaced by the instance translation Y, yaw from `00402d40`.
/// `stored` is the chain matrix saved at construction (`+18`). Returns `(+64..+6c, +70)`.
pub fn capture_root<'a, I>(instance: &[f32; 9], chain: I, stored: &Mat4) -> Option<(Vec3, f32)>
where
    I: IntoIterator<Item = &'a [f32; 9]>,
    I::IntoIter: ExactSizeIterator,
{
    let combined = multiply(&chain_matrix(chain), &local_matrix(instance));
    let transform = multiply(&inverse(stored).ok()?, &combined);
    let origin = transform_position([0.0; 3], &transform);
    // 00402d40: forward = transform_normal(+Z); either zero component yields yaw 0.
    let (x, z) = (transform[8], transform[10]);
    let yaw = if x == 0.0 || z == 0.0 { 0.0 } else { f64::from(x).atan2(f64::from(z)) as f32 };
    Some(([origin[0], instance[1], origin[2]], yaw))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// She stays on her spot and faces the way asked, whatever turn the pose before and the clip start with.
    #[test]
    fn a_facing_turns_her_about_the_spot_she_stands_on() {
        let node = |x: f32, z: f32, yaw: f32| [x, 80.0, z, 0.0, yaw, 0.0, 1.0, 1.0, 1.0];
        let instance = [300.0, 0.0, -120.0, 0.0, 0.7, 0.0, 1.0, 1.0, 1.0];
        let before = [node(12.0, -4.0, 0.3), node(3.0, 9.0, 0.0)];
        let stored = chain_matrix(&[node(-20.0, 6.0, -1.1), node(1.0, 5.0, 0.0)]);
        let body = transform_position([0.0; 3], &multiply(&chain_matrix(&before), &local_matrix(&instance)));
        for (facing, expected) in [
            (Facing::Heading(2.5), 2.5),
            (Facing::Heading(-3.0), -3.0),
            (Facing::Toward(body[0] + 50.0, body[2]), std::f32::consts::FRAC_PI_2),
            // Her own spot: the way she faced.
            (Facing::Toward(body[0], body[2]), 0.7 + 0.3),
        ] {
            let (position, yaw) = facing_root(&instance, &before, &stored, facing);
            let root = [position[0], position[1], position[2], 0.0, yaw, 0.0, 1.0, 1.0, 1.0];
            let placed = multiply(&stored, &local_matrix(&root));
            let after = transform_position([0.0; 3], &placed);
            assert!((after[0] - body[0]).hypot(after[2] - body[2]) < 0.01, "{facing:?}: {body:?} -> {after:?}");
            let heading = placed[8].atan2(placed[10]);
            assert!((heading - expected).abs() < 1e-3, "{facing:?}: {heading}");
        }
    }
}
