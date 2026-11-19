//! The manual camera: a left drag orbits the target about the eye, a Shift drag or the wheel changes the scalar.
use super::setter::setter_eye;
use super::{
    CameraController, CameraInput, MANUAL_SCALE, Mat4, SCALAR_MAX, SCALAR_MIN, TARGET_MAX, TARGET_MIN, Vec3, math,
};

impl CameraController {
    /// Manual enter (`0040cb60`): `M+0x18 = |A.pos - A.ref|` with the target and the eye of the last commit.
    pub(super) fn manual_enter(&mut self) {
        let target = self.committed.0;
        let eye = setter_eye(&self.config, target);
        // The length of the offset (`004649a0`): `sqrt((x*x + y*y) + z*z)`, each x87 operation rounded to f32.
        self.manual_radius = math::length([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    }

    /// Manual update (`0040cbc0`). A left-button drag orbits the target about the eye, or with Shift
    /// changes the scalar by `-2 dy` and keeps the pose. Otherwise the wheel adds its delta to the scalar.
    /// A path that changes the pair commits it (`00409d60`, limiter `L`); otherwise nothing is committed.
    pub(super) fn manual_update(&mut self, input: CameraInput) {
        let (mut target, mut scalar) = self.committed;
        let drag = input.flag && input.left_button && (input.mouse_dx != 0 || input.mouse_dy != 0);
        if drag {
            if input.shift {
                // 0040cdc7: scalar -= 2 * dy.
                scalar -= 2.0 * input.mouse_dy as f32;
            } else {
                target = self.manual_orbit(input.mouse_dx, input.mouse_dy);
            }
        } else if input.wheel != 0 {
            // 0040cde0: scalar += wheel delta (120 per notch).
            scalar += input.wheel as f32;
        } else {
            return;
        }
        for (value, (min, max)) in target.iter_mut().zip(TARGET_MIN.into_iter().zip(TARGET_MAX)) {
            *value = value.clamp(min, max);
        }
        self.committed = (target, scalar.clamp(SCALAR_MIN, SCALAR_MAX));
    }

    /// Orbit of a left drag (`0040cc9b..0040ce0e`). Azimuth and elevation come from the offset of the target
    /// from the eye (`45ad30`), move by `-0.004 dx` and `+0.004 dy`, and the new target is the point
    /// `(0, 0, radius)` through `Rx(elevation) * Ry(azimuth) * T(eye)` (`462440`, `4624a0`, `4623d0`, `464980`).
    fn manual_orbit(&self, mouse_dx: i32, mouse_dy: i32) -> Vec3 {
        let target = self.committed.0;
        let eye = setter_eye(&self.config, target);
        // 40cc9b..40cdc5 and 45ad30: every x87 operation rounds to f32 (precision control 24-bit).
        let [x, y, z] = [target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]];
        let elevation = f64::from(-y).atan2(f64::from((x * x + z * z).sqrt())) as f32;
        let azimuth = f64::from(x).atan2(f64::from(z)) as f32;
        let azimuth = azimuth - MANUAL_SCALE * mouse_dx as f32;
        let elevation = elevation + MANUAL_SCALE * mouse_dy as f32;
        let mut translation = math::identity();
        translation[12..15].copy_from_slice(&eye);
        let pose =
            math::multiply(&source_rotation_x(elevation), &math::multiply(&source_rotation_y(azimuth), &translation));
        math::transform_position([0.0, 0.0, self.manual_radius], &pose)
    }
}

/// Rotation about Y (`0048e620`, SSE layout over the packed sincos `004986a0`): row-vector
/// `[c 0 -s; 0 1 0; s 0 c]` (CONFIRMED from the variant's `and`/`xor` masks `52f220`/`52f230`).
fn source_rotation_y(angle: f32) -> Mat4 {
    let (cos, sin) = math::sdk_sincos(angle);
    [cos, 0.0, -sin, 0.0, 0.0, 1.0, 0.0, 0.0, sin, 0.0, cos, 0.0, 0.0, 0.0, 0.0, 1.0]
}

/// Rotation about X (`476db0`, dispatch slot `515280`; the variant is not read): row-vector
/// `[1 0 0; 0 c s; 0 -s c]`, the layout of the x87 body `476db6`.
fn source_rotation_x(angle: f32) -> Mat4 {
    let (cos, sin) = math::sdk_sincos(angle);
    [1.0, 0.0, 0.0, 0.0, 0.0, cos, sin, 0.0, 0.0, -sin, cos, 0.0, 0.0, 0.0, 0.0, 1.0]
}
