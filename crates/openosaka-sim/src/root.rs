//! Instance-root motion accumulator on the model (`+1e0..+1f4`): reset `00402dd0`,
//! contribution `00402e10`, commit `00402f10`, and the additive clip contribution
//! `0040362d..004036f0`. Arithmetic under live x87 control word `007f`.
#![expect(clippy::neg_cmp_op_on_partial_ord, reason = "bit-exact source arithmetic: keep the original form")]
use openosaka_core::math::{IDENTITY, Mat4, Vec3, multiply, sdk_sincos, transform_position};

fn translation(vector: Vec3) -> Mat4 {
    let mut matrix = IDENTITY;
    matrix[12..15].copy_from_slice(&vector);
    matrix
}

fn rotation_y(angle: f32) -> Mat4 {
    let (cos, sin) = sdk_sincos(angle);
    [cos, 0.0, -sin, 0.0, 0.0, 1.0, 0.0, 0.0, sin, 0.0, cos, 0.0, 0.0, 0.0, 0.0, 1.0]
}

/// `00402d40` yaw: `atan2(M[8], M[10])`, but 0 when either component is exactly 0.
pub fn forward_yaw(matrix: &Mat4) -> f32 {
    let (x, z) = (matrix[8], matrix[10]);
    if x == 0.0 || z == 0.0 { 0.0 } else { f64::from(x).atan2(f64::from(z)) as f32 }
}

/// Additive clip contribution: SDK stack pre-multiplies, giving
/// `RotY(root_ry)·T(root_t)·RotY(yaw)·T(position)`; returns its origin and forward yaw.
/// `root_t`/`root_ry` are the skeletal root track values at the clip frame (0 when absent).
pub fn contribution(position: Vec3, yaw: f32, root_t: Vec3, root_ry: f32) -> (Vec3, f32) {
    let mut matrix = translation(position);
    matrix = multiply(&rotation_y(yaw), &matrix);
    matrix = multiply(&translation(root_t), &matrix);
    matrix = multiply(&rotation_y(root_ry), &matrix);
    (transform_position([0.0; 3], &matrix), forward_yaw(&matrix))
}

/// Sums instance-root motion across nested `begin`/`commit` levels.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct RootAccumulator {
    counter: i32,
    weight: f32,
    position: [f32; 3],
    yaw: f32,
}

impl RootAccumulator {
    /// `00402dd0`: zero sums only when no accumulation is open, then open one level.
    pub fn begin(&mut self) {
        if self.counter == 0 {
            self.weight = 0.0;
            self.position = [0.0; 3];
            self.yaw = 0.0;
        }
        self.counter += 1;
    }

    /// `00402e10`: weighted position; yaw unwrapped into `(avg-π, avg+π]` around the running
    /// weighted average before accumulation (asymmetric bounds as in the source loops).
    ///
    /// # Errors
    /// Returns an error if the contribution or its angular normalization is not finite or cannot converge.
    pub fn add(
        &mut self,
        weight: f32,
        position: [f32; 3],
        mut yaw: f32,
    ) -> Result<(), crate::controller::ControllerError> {
        if !weight.is_finite() || !yaw.is_finite() || position.iter().any(|value| !value.is_finite()) {
            return Err(crate::controller::ControllerError::InvalidAngle);
        }
        if self.weight > 0.0 {
            let average = self.yaw / self.weight;
            yaw = crate::actor::fold_angle(yaw, average)?;
        }
        let next_position = std::array::from_fn(|axis| weight * position[axis] + self.position[axis]);
        let next_yaw = weight * yaw + self.yaw;
        let next_weight = weight + self.weight;
        if next_position.iter().any(|value| !value.is_finite()) || !next_yaw.is_finite() || !next_weight.is_finite() {
            return Err(crate::controller::ControllerError::InvalidAngle);
        }
        self.position = next_position;
        self.yaw = next_yaw;
        self.weight = next_weight;
        Ok(())
    }

    /// `00402f10`: close one level; the last close with positive weight returns instance
    /// translation X, Z and rotation Y (Y translation is not committed).
    pub fn commit(&mut self) -> Option<(f32, f32, f32)> {
        self.counter -= 1;
        if self.counter != 0 || !(self.weight > 0.0) {
            return None;
        }
        let reciprocal = 1.0 / self.weight;
        Some((reciprocal * self.position[0], reciprocal * self.position[2], reciprocal * self.yaw))
    }
}
