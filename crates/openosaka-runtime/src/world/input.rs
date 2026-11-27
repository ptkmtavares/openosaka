use std::sync::Mutex;

use openosaka_scene::camera::CameraInput;
use openosaka_sim::shop::ShopInput;

use super::lock;

/// Wheel delta per notch: `P+0x28` reads +120 for wheel up and -120 for wheel down (`P.vt1(2)`).
const WHEEL_NOTCH: i32 = 120;
/// Pointer state shared by camera and shop updates. Cursor positions are window-local physical pixels;
/// shop clicks are taken in canvas pixels; the frontend maps cursor to canvas in the `click` closure
/// of [`CameraPointer::click`].
#[derive(Default)]
pub struct CameraPointer {
    held: Mutex<PointerState>,
}

#[derive(Default)]
struct PointerState {
    left: bool,
    /// Shift state of a released drag whose motion has not reached an update yet.
    release_pending: Option<bool>,
    shift: bool,
    position: Option<(f64, f64)>,
    shop_click: Option<(i32, i32)>,
    /// Motion not yet taken, in device units; the fraction carries to the next update.
    motion: (f64, f64),
    wheel: i32,
    /// Fractional continuous wheel motion, retained until a whole source wheel unit is available.
    wheel_fraction: f64,
    /// The camera input a replay feeds to the next [`CameraPointer::take`] instead of the held state.
    scripted: Option<CameraInput>,
}

impl CameraPointer {
    /// Consumes every gameplay input at a menu focus boundary.
    pub fn drain(&self) {
        let mut held = lock(&self.held, "camera input");
        // The cursor position is not gameplay input: the menu needs it right after it opens.
        *held = PointerState { position: held.position, ..PointerState::default() };
    }
    /// Records the cursor at `(x, y)` window pixels.
    pub fn position(&self, x: f64, y: f64) {
        lock(&self.held, "camera input").position = Some((x, y));
    }

    /// Last cursor position in window pixels, kept across menu focus (only buttons and deltas are drained).
    pub fn last_position(&self) -> Option<(f64, f64)> {
        lock(&self.held, "camera input").position
    }

    /// Records whether the camera button is held.
    pub fn hold(&self, pressed: bool) {
        let mut held = lock(&self.held, "camera input");
        if !pressed && held.left && (held.motion.0.trunc() != 0.0 || held.motion.1.trunc() != 0.0) {
            held.release_pending = Some(held.shift);
        }
        held.left = pressed;
    }

    /// A click at the last cursor position becomes a shop click when `canvas_pixel` maps that position into the
    /// content rectangle of the surface; otherwise it is no shop click. The camera hold is unaffected.
    pub fn click(&self, canvas_pixel: impl FnOnce((f64, f64)) -> Option<(i32, i32)>) {
        let mut held = lock(&self.held, "camera input");
        held.shop_click = held.position.and_then(canvas_pixel);
    }

    /// A left click at canvas pixel `(x, y)` from `--click`, taken by the next step.
    pub fn scripted_click(&self, x: i32, y: i32) {
        lock(&self.held, "camera input").shop_click = Some((x, y));
    }

    /// Takes the pending shop click once, together with the UI `viewport` it is relative to.
    pub fn take_shop_input(&self, viewport: (u32, u32)) -> ShopInput {
        ShopInput { click: lock(&self.held, "camera input").shop_click.take(), viewport }
    }
}

impl CameraPointer {
    /// Records whether Shift is held.
    pub fn shift(&self, pressed: bool) {
        lock(&self.held, "camera input").shift = pressed;
    }

    /// Adds relative pointer motion in device units; [`Self::take`] hands out the whole units.
    pub fn motion(&self, dx: f64, dy: f64) {
        let mut held = lock(&self.held, "camera input");
        held.motion = (held.motion.0 + dx, held.motion.1 + dy);
    }

    /// Adds `notches` wheel notches (positive is up) at 120 wheel units per notch.
    pub fn wheel(&self, notches: i32) {
        lock(&self.held, "camera input").wheel += notches * WHEEL_NOTCH;
    }

    /// Adds continuous zoom in source wheel units, retaining fractional units across updates.
    pub fn wheel_units(&self, units: f64) {
        let mut held = lock(&self.held, "camera input");
        if units.is_finite() {
            held.wheel_fraction += units;
        }
    }

    /// Focus loss releases the buttons and keys: their release events may never arrive.
    pub fn release(&self) {
        let mut held = lock(&self.held, "camera input");
        held.shop_click = None;
        held.left = false;
        held.shift = false;
        held.release_pending = None;
        held.motion = (0.0, 0.0);
        held.wheel_fraction = 0.0;
    }

    /// The held states and the whole-unit motion and wheel accumulated since the previous take.
    pub fn take(&self) -> CameraInput {
        let mut held = lock(&self.held, "camera input");
        if let Some(scripted) = held.scripted.take() {
            return scripted;
        }
        let dx = held.motion.0.trunc();
        let dy = held.motion.1.trunc();
        held.motion = (held.motion.0 - dx, held.motion.1 - dy);
        let pending = held.release_pending.take();
        let left = held.left || pending.is_some();
        if !left || (dx == 0.0 && dy == 0.0) {
            let wheel = held.wheel_fraction.trunc();
            held.wheel_fraction -= wheel;
            held.wheel = held.wheel.saturating_add(wheel as i32);
        }
        CameraInput {
            flag: true,
            left_button: left,
            shift: pending.unwrap_or(held.shift),
            mouse_dx: dx as i32,
            mouse_dy: dy as i32,
            wheel: std::mem::take(&mut held.wheel),
        }
    }

    /// Makes the next [`Self::take`] return `input` instead of the held state (a replay feeds the recorded camera
    /// input of one update this way). The motion and wheel accumulators are untouched.
    pub fn scripted_camera(&self, input: CameraInput) {
        lock(&self.held, "camera input").scripted = Some(input);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_drag_and_continuous_zoom_survive_until_updates() {
        let pointer = CameraPointer::default();
        pointer.hold(true);
        pointer.motion(12.5, 0.0);
        pointer.hold(false);
        pointer.wheel_units(7.5);
        let drag = pointer.take();
        assert!(drag.left_button);
        assert_eq!(drag.mouse_dx, 12);
        assert_eq!(drag.wheel, 0);
        let zoom = pointer.take();
        assert!(!zoom.left_button);
        assert_eq!(zoom.wheel, 7);
        pointer.wheel_units(0.5);
        assert_eq!(pointer.take().wheel, 1);
    }
}
