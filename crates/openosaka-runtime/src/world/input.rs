use std::sync::{Mutex, MutexGuard};

use openosaka_scene::camera::CameraInput;
use openosaka_sim::shop::ShopInput;

use super::lock;
use crate::journal::PokeTarget;

/// Wheel delta per notch: `P+0x28` reads +120 for wheel up and -120 for wheel down (`P.vt1(2)`).
const WHEEL_NOTCH: i32 = 120;

/// Pointer state shared by camera and shop updates. Cursor positions are window-local physical pixels;
/// shop clicks are taken in canvas pixels; the frontend maps cursor to canvas in the `click` closure
/// of [`CameraPointer::click`].
#[derive(Default)]
pub struct CameraPointer {
    state: Mutex<PointerState>,
}

/// What the frontend has told the pointer since the pass thread last read it.
#[derive(Default)]
struct PointerState {
    /// The camera (left) button is held.
    left: bool,
    /// Shift state of a released drag whose motion has not reached an update yet.
    release_pending: Option<bool>,
    /// Either shift key is held.
    shift: bool,
    /// Last cursor position in window pixels.
    position: Option<(f64, f64)>,
    /// The shop click the next step takes, in canvas pixels.
    shop_click: Option<(i32, i32)>,
    /// A click without a drag not yet tested against the scene, in canvas pixels.
    tap: Option<(i32, i32)>,
    /// What a click fell on, which the next update takes.
    poke: Option<PokeTarget>,
    /// Motion not yet taken, in device units; the fraction carries to the next update.
    motion: (f64, f64),
    /// Whole wheel units (120 per notch) not yet taken.
    wheel: i32,
    /// Fractional continuous wheel motion, retained until a whole source wheel unit is available.
    wheel_fraction: f64,
    /// The camera input a replay feeds to the next [`CameraPointer::take`] instead of the held state.
    scripted: Option<CameraInput>,
}

impl CameraPointer {
    fn state(&self) -> MutexGuard<'_, PointerState> {
        lock(&self.state, "camera input")
    }

    /// Consumes every gameplay input at a menu focus boundary: buttons, keys, pending clicks, motion, wheel and a
    /// scripted replay input. Unlike [`Self::release`], nothing survives but the cursor position.
    pub fn drain(&self) {
        let mut state = self.state();
        // The cursor position is not gameplay input: the menu needs it right after it opens.
        *state = PointerState { position: state.position, ..PointerState::default() };
    }

    /// Records the cursor at `(x, y)` window pixels; a non-finite position is ignored.
    pub fn position(&self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.state().position = Some((x, y));
        }
    }

    /// Last cursor position in window pixels, kept across menu focus (only buttons and deltas are drained).
    pub fn last_position(&self) -> Option<(f64, f64)> {
        self.state().position
    }

    /// Records whether the camera button is held.
    pub fn hold(&self, pressed: bool) {
        let mut state = self.state();
        if !pressed && state.left && (state.motion.0.trunc() != 0.0 || state.motion.1.trunc() != 0.0) {
            state.release_pending = Some(state.shift);
        }
        state.left = pressed;
    }

    /// A click at the last cursor position becomes a shop click when `canvas_pixel` maps that position into the
    /// content rectangle of the surface; otherwise it is no shop click. The camera hold is unaffected.
    pub fn click(&self, canvas_pixel: impl FnOnce((f64, f64)) -> Option<(i32, i32)>) {
        let mut state = self.state();
        state.shop_click = state.position.and_then(canvas_pixel);
        state.tap = state.shop_click;
    }

    /// A click without a drag at canvas pixel `(x, y)`: the world tests it against the scene, and one that falls on the
    /// actor or on a node the rules name pokes it. The shop click is [`Self::scripted_click`].
    pub fn tap(&self, x: i32, y: i32) {
        self.state().tap = Some((x, y));
    }

    /// Takes the click not yet tested against the scene.
    pub(super) fn take_tap(&self) -> Option<(i32, i32)> {
        self.state().tap.take()
    }

    /// The next update pokes `target`.
    pub(super) fn poke(&self, target: PokeTarget) {
        self.state().poke = Some(target);
    }

    /// Takes the pending poke once.
    pub(super) fn take_poke(&self) -> Option<PokeTarget> {
        self.state().poke.take()
    }

    /// A left click at canvas pixel `(x, y)` from `--click`, taken by the next step. A later click before that step
    /// replaces this one.
    pub fn scripted_click(&self, x: i32, y: i32) {
        self.state().shop_click = Some((x, y));
    }

    /// Takes the pending shop click once, together with the UI `viewport` it is relative to.
    pub fn take_shop_input(&self, viewport: (u32, u32)) -> ShopInput {
        ShopInput { click: self.state().shop_click.take(), viewport }
    }

    /// Records whether Shift is held.
    pub fn shift(&self, pressed: bool) {
        self.state().shift = pressed;
    }

    /// Adds relative pointer motion in device units; [`Self::take`] hands out the whole units. A non-finite delta is
    /// ignored: it would poison the accumulator until the next [`Self::release`].
    pub fn motion(&self, dx: f64, dy: f64) {
        if dx.is_finite() && dy.is_finite() {
            let mut state = self.state();
            state.motion = (state.motion.0 + dx, state.motion.1 + dy);
        }
    }

    /// Adds `notches` wheel notches (positive is up) at 120 wheel units per notch.
    pub fn wheel(&self, notches: i32) {
        let mut state = self.state();
        state.wheel = state.wheel.saturating_add(notches.saturating_mul(WHEEL_NOTCH));
    }

    /// Adds continuous zoom in source wheel units, retaining fractional units across updates.
    pub fn wheel_units(&self, units: f64) {
        if units.is_finite() {
            self.state().wheel_fraction += units;
        }
    }

    /// Focus loss releases the buttons and keys (their release events may never arrive) and drops the sub-unit
    /// motion and wheel. Whole wheel notches already scrolled stay: they are input the user made before the focus
    /// left and the next update applies them. A scripted replay input also stays: it belongs to the replay, not to
    /// the window.
    pub fn release(&self) {
        let mut state = self.state();
        state.shop_click = None;
        state.tap = None;
        state.left = false;
        state.shift = false;
        state.release_pending = None;
        state.motion = (0.0, 0.0);
        state.wheel_fraction = 0.0;
    }

    /// The held states and the whole-unit motion and wheel accumulated since the previous take.
    pub fn take(&self) -> CameraInput {
        let mut state = self.state();
        if let Some(scripted) = state.scripted.take() {
            return scripted;
        }
        let dx = state.motion.0.trunc();
        let dy = state.motion.1.trunc();
        state.motion = (state.motion.0 - dx, state.motion.1 - dy);
        let pending = state.release_pending.take();
        let left = state.left || pending.is_some();
        if !left || (dx == 0.0 && dy == 0.0) {
            let wheel = state.wheel_fraction.trunc();
            state.wheel_fraction -= wheel;
            state.wheel = state.wheel.saturating_add(wheel as i32);
        }
        CameraInput {
            left_button: left,
            shift: pending.unwrap_or(state.shift),
            mouse_dx: dx as i32,
            mouse_dy: dy as i32,
            wheel: std::mem::take(&mut state.wheel),
            ..CameraInput::default()
        }
    }

    /// Makes the next [`Self::take`] return `input` instead of the held state (a replay feeds the recorded camera
    /// input of one update this way). The motion and wheel accumulators are untouched.
    pub fn scripted_camera(&self, input: CameraInput) {
        self.state().scripted = Some(input);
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

    #[test]
    fn a_released_drag_keeps_the_shift_it_was_made_with() {
        let pointer = CameraPointer::default();
        pointer.shift(true);
        pointer.hold(true);
        pointer.motion(3.0, 0.0);
        pointer.hold(false);
        pointer.shift(false);
        let released = pointer.take();
        assert!(released.left_button && released.shift);
        let after = pointer.take();
        assert!(!after.left_button && !after.shift);
    }

    #[test]
    fn a_scripted_camera_input_is_returned_once_and_leaves_the_accumulators() {
        let pointer = CameraPointer::default();
        pointer.motion(2.0, 0.0);
        let scripted = CameraInput { shift: true, mouse_dx: 99, ..CameraInput::default() };
        pointer.scripted_camera(scripted);
        assert_eq!(pointer.take(), scripted);
        assert_eq!(pointer.take().mouse_dx, 2);
    }

    #[test]
    fn release_drops_buttons_and_fractions_but_keeps_scrolled_notches() {
        let pointer = CameraPointer::default();
        pointer.hold(true);
        pointer.shift(true);
        pointer.motion(0.5, 0.5);
        pointer.wheel_units(0.5);
        pointer.wheel(1);
        pointer.release();
        let input = pointer.take();
        assert!(!input.left_button && !input.shift);
        assert_eq!((input.mouse_dx, input.mouse_dy), (0, 0));
        assert_eq!(input.wheel, WHEEL_NOTCH);
        pointer.wheel(1);
        pointer.drain();
        assert_eq!(pointer.take().wheel, 0);
    }

    #[test]
    fn drain_keeps_only_the_cursor_position() {
        let pointer = CameraPointer::default();
        pointer.position(4.0, 5.0);
        pointer.scripted_click(1, 2);
        pointer.drain();
        assert_eq!(pointer.last_position(), Some((4.0, 5.0)));
        assert_eq!(pointer.take_shop_input((800, 600)).click, None);
    }

    #[test]
    fn a_click_outside_the_canvas_is_no_shop_click_and_a_click_is_taken_once() {
        let pointer = CameraPointer::default();
        pointer.position(10.0, 20.0);
        pointer.click(|_| None);
        assert_eq!(pointer.take_shop_input((800, 600)).click, None);
        pointer.click(|(x, y)| Some((x as i32, y as i32)));
        let input = pointer.take_shop_input((640, 480));
        assert_eq!((input.click, input.viewport), (Some((10, 20)), (640, 480)));
        assert_eq!(pointer.take_shop_input((640, 480)).click, None);
    }

    #[test]
    fn non_finite_input_is_ignored_and_the_wheel_saturates() {
        let pointer = CameraPointer::default();
        pointer.motion(f64::NAN, 1.0);
        pointer.motion(f64::INFINITY, 0.0);
        pointer.position(f64::NAN, 0.0);
        pointer.wheel_units(f64::NAN);
        pointer.motion(3.0, 0.0);
        pointer.hold(true);
        assert_eq!(pointer.last_position(), None);
        assert_eq!(pointer.take().mouse_dx, 3);
        pointer.wheel(i32::MAX);
        pointer.wheel(i32::MAX);
        assert_eq!(pointer.take().wheel, i32::MAX);
    }
}
