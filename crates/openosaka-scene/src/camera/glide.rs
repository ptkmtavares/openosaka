//! The glide of `modern.smooth_camera`: after a drag or a zoom, which the original applies whole in one update, the
//! camera that is drawn trails the committed one for a moment. Only the drawing reads it; the limits, the automatic
//! camera and the saved words keep reading the committed pair.
use super::Vec3;

/// Time in which the view covers all but [`UNSETTLED`] of a drag. Short enough that the view stays with the hand. A
/// design value, not one of the original's.
const DRAG_SETTLE_MS: f32 = 120.0;
/// Time in which the view covers all but [`UNSETTLED`] of a zoom. Longer than a drag's: a wheel notch arrives whole in
/// one update, where a drag is spread over many. A design value, not one of the original's.
const ZOOM_SETTLE_MS: f32 = 200.0;
/// The share of a move still to cover after its settle time.
const UNSETTLED: f32 = 0.05;
/// Distance, in units of the target and of the scalar, under which the glide ends on the committed pair: far less than
/// a pixel at the camera's nearest.
const REST: f32 = 0.05;

/// How far the camera drawn is behind the committed one.
#[derive(Default)]
pub(super) struct Glide {
    enabled: bool,
    /// The target and the scalar drawn minus the committed ones; `None` at rest, where the two are the same bits.
    lag: Option<(Vec3, f32)>,
}

impl Glide {
    /// Turns the glide on or off; off ends the one that runs.
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        *self = Self { enabled, lag: None };
    }

    /// The player moved the committed pair between `from` and `to`: the view stays where it was.
    pub(super) fn trail(&mut self, from: (Vec3, f32), to: (Vec3, f32)) {
        if !self.enabled || from == to {
            return;
        }
        let (target, scalar) = self.lag.get_or_insert_default();
        for (axis, lag) in target.iter_mut().enumerate() {
            *lag += from.0[axis] - to.0[axis];
        }
        *scalar += from.1 - to.1;
    }

    /// Moves the view towards the committed pair for `dt` milliseconds.
    pub(super) fn settle(&mut self, dt: f32) {
        let Some((target, scalar)) = &mut self.lag else { return };
        let drag = UNSETTLED.powf(dt / DRAG_SETTLE_MS);
        for lag in target.iter_mut() {
            *lag *= drag;
        }
        *scalar *= UNSETTLED.powf(dt / ZOOM_SETTLE_MS);
        if target.iter().chain([&*scalar]).all(|lag| lag.abs() < REST) {
            self.lag = None;
        }
    }

    /// The pair to draw while `committed` is the camera's.
    pub(super) fn shown(&self, committed: (Vec3, f32)) -> (Vec3, f32) {
        let Some((target, scalar)) = self.lag else { return committed };
        (std::array::from_fn(|axis| committed.0[axis] + target[axis]), committed.1 + scalar)
    }
}
