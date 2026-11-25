//! What the wallpaper's pointer events become in the game's input. A frontend reports the cursor over one of its outputs
//! (`Spot`), the left button, the wheel and the loss of the pointer; this writes them into the `CameraPointer` the
//! world reads, as the window does: a left press is the camera hold and, inside the canvas, the TV shop click; motion
//! counts only while the press lasts (`camera/manual.rs` reads it only then); the wheel zooms. No platform types, so
//! the rules are tested on every system.
//!
//! The rules the frontends rely on:
//! - A release follows the press that was taken, wherever the pointer is by then, and is never sent without one.
//!   A drag that ends over a window must not leave the camera held.
//! - Nothing is taken while the wallpaper is inactive (presentation paused), and going inactive lets go of the drag.
use std::sync::Arc;

use openosaka_config::Fit;
use openosaka_render::ui_pixel;
use openosaka_runtime::CameraPointer;

/// The cursor over one output: which output, how big its surface is, and where the cursor is on it, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    /// The frontend's name for the output; motion is taken between two spots of the same output only.
    pub output: usize,
    /// Size in pixels of the output's surface, the one the canvas region is laid out in.
    pub surface: (u32, u32),
    pub position: (f64, f64),
}

/// Where the camera's drag motion comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    /// The difference between two cursor positions on the same output (Wayland, X11).
    Positions,
    /// Relative device motion the frontend reports itself, unaffected by the screen's edge (Windows raw input).
    #[cfg_attr(
        all(not(windows), not(test)),
        expect(dead_code, reason = "only the Windows frontend reports device motion")
    )]
    Device,
}

pub(crate) struct Mouse {
    pointer: Arc<CameraPointer>,
    fit: Fit,
    motion: Motion,
    /// The canvas the world draws and its UI viewport; empty until the world is loaded, which maps no click.
    canvas: (u32, u32),
    ui: (u32, u32),
    active: bool,
    /// A left press was taken and not yet released.
    pressed: bool,
    last: Option<Spot>,
    /// Wheel notches not yet whole.
    wheel: f64,
}

impl Mouse {
    pub(crate) fn new(pointer: Arc<CameraPointer>, fit: Fit, motion: Motion) -> Self {
        Self { pointer, fit, motion, canvas: (0, 0), ui: (0, 0), active: true, pressed: false, last: None, wheel: 0.0 }
    }

    /// The canvas the world draws and the UI viewport the TV shop is laid out in.
    pub(crate) fn set_canvas(&mut self, canvas: (u32, u32), ui: (u32, u32)) {
        self.canvas = canvas;
        self.ui = ui;
    }

    /// Takes the pointer again or lets go of it: an inactive mouse drops every event, and going inactive ends a drag.
    pub(crate) fn set_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        if !active {
            self.lost();
        }
        self.active = active;
    }

    /// The cursor moved to `spot`.
    pub(crate) fn at(&mut self, spot: Spot) {
        if !self.active {
            return;
        }
        if self.pressed
            && self.motion == Motion::Positions
            && let Some(last) = self.last.filter(|last| last.output == spot.output)
        {
            self.pointer.motion(spot.position.0 - last.position.0, spot.position.1 - last.position.1);
        }
        self.pointer.position(spot.position.0, spot.position.1);
        self.last = Some(spot);
    }

    /// Relative device motion: the drag's, when the frontend reports motion itself.
    #[cfg_attr(
        all(not(windows), not(test)),
        expect(dead_code, reason = "only the Windows frontend reports device motion")
    )]
    pub(crate) fn device_motion(&mut self, dx: f64, dy: f64) {
        if self.active && self.pressed && self.motion == Motion::Device {
            self.pointer.motion(dx, dy);
        }
    }

    /// The left button went down over the visible wallpaper at `spot`.
    pub(crate) fn press(&mut self, spot: Spot) {
        if !self.active || self.pressed {
            return;
        }
        self.at(spot);
        self.pressed = true;
        let (ui, canvas, fit) = (self.ui, self.canvas, self.fit);
        self.pointer.button(true, |position| ui_pixel(ui, canvas, spot.surface, fit, position));
    }

    /// The left button went down over the visible wallpaper where the cursor last was (a toolkit that reports the
    /// button without a position).
    #[cfg(target_os = "linux")]
    pub(crate) fn press_at_cursor(&mut self) {
        if let Some(spot) = self.last {
            self.press(spot);
        }
    }

    /// The left button went up. Only a taken press has a release; the pointer may be anywhere by now.
    pub(crate) fn release(&mut self) {
        if std::mem::take(&mut self.pressed) {
            self.pointer.button(false, |_| None);
        }
    }

    /// The wheel turned by `notches` (positive is up); a fraction waits for the rest of its notch.
    pub(crate) fn wheel(&mut self, notches: f64) {
        if !self.active {
            return;
        }
        self.wheel += notches;
        let whole = self.wheel.trunc();
        self.wheel -= whole;
        if whole != 0.0 {
            self.pointer.wheel(whole as i32);
        }
    }

    /// The pointer left the wallpaper or the output went away: a drag in progress ends.
    pub(crate) fn lost(&mut self) {
        self.pointer.release();
        self.pressed = false;
        self.last = None;
        self.wheel = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: (u32, u32) = (1280, 1024);
    /// 16:9 output: the 5:4 canvas is pillarboxed to x = 285..1635.
    const WIDE: (u32, u32) = (1920, 1080);

    fn rig(motion: Motion) -> (Mouse, Arc<CameraPointer>) {
        let pointer = Arc::new(CameraPointer::default());
        let mut mouse = Mouse::new(Arc::clone(&pointer), Fit::Letterbox, motion);
        mouse.set_canvas(CANVAS, CANVAS);
        (mouse, pointer)
    }

    fn spot(output: usize, surface: (u32, u32), x: f64, y: f64) -> Spot {
        Spot { output, surface, position: (x, y) }
    }

    fn click(pointer: &CameraPointer) -> Option<(i32, i32)> {
        pointer.take_shop_input(CANVAS).click
    }

    /// A press is the camera hold, and the shop click only inside the canvas, through that output's own region.
    #[test]
    fn a_press_holds_the_camera_and_clicks_the_shop_inside_the_canvas() {
        let table = [
            ("centre of a wide output", spot(0, WIDE, 960.0, 540.0), Some((640, 512))),
            ("left bar of a wide output", spot(0, WIDE, 100.0, 540.0), None),
            ("first canvas pixel", spot(0, WIDE, 285.0, 0.0), Some((0, 0))),
            ("an output the size of the canvas", spot(1, CANVAS, 640.0, 512.0), Some((640, 512))),
        ];
        for (name, spot, expected) in table {
            let (mut mouse, pointer) = rig(Motion::Positions);
            mouse.press(spot);
            assert_eq!(click(&pointer), expected, "{name}");
            assert!(pointer.take().left_button, "{name}: the camera is held either way");
        }
    }

    #[test]
    fn a_release_follows_its_press_wherever_the_pointer_is() {
        let (mut mouse, pointer) = rig(Motion::Positions);
        mouse.press(spot(0, WIDE, 960.0, 540.0));
        mouse.at(spot(1, CANVAS, 5.0, 5.0));
        mouse.release();
        assert!(!pointer.take().left_button);
        // A second release has no press: nothing is sent, the camera stays released.
        mouse.release();
        assert!(!pointer.take().left_button);
    }

    #[test]
    fn motion_counts_only_while_pressed_and_only_on_one_output() {
        let (mut mouse, pointer) = rig(Motion::Positions);
        mouse.at(spot(0, WIDE, 500.0, 500.0));
        mouse.at(spot(0, WIDE, 520.0, 510.0));
        assert_eq!(pointer.take().mouse_dx, 0, "no press, no motion");
        mouse.press(spot(0, WIDE, 520.0, 510.0));
        mouse.at(spot(0, WIDE, 530.0, 500.0));
        mouse.at(spot(1, CANVAS, 900.0, 900.0));
        let input = pointer.take();
        assert_eq!((input.mouse_dx, input.mouse_dy), (10, -10), "the jump to another output is no motion");
        mouse.release();
        mouse.at(spot(1, CANVAS, 950.0, 950.0));
        assert_eq!(pointer.take().mouse_dx, 0, "released");
    }

    #[test]
    fn device_motion_is_the_drags_and_positions_are_not_motion() {
        let (mut mouse, pointer) = rig(Motion::Device);
        mouse.device_motion(3.0, 4.0);
        mouse.press(spot(0, WIDE, 960.0, 540.0));
        mouse.at(spot(0, WIDE, 1000.0, 600.0));
        mouse.device_motion(3.0, 4.0);
        let input = pointer.take();
        assert_eq!((input.mouse_dx, input.mouse_dy), (3, 4));
        let (mut mouse, pointer) = rig(Motion::Positions);
        mouse.press(spot(0, WIDE, 960.0, 540.0));
        mouse.device_motion(3.0, 4.0);
        assert_eq!(pointer.take().mouse_dx, 0, "a positions mouse takes no device motion");
    }

    /// 1.2 notches arrive as 0.4 + 0.4 + 0.4: one notch (120 units) is taken, the 0.2 left over waits.
    #[test]
    fn the_wheel_carries_the_fraction_of_a_notch() {
        let (mut mouse, pointer) = rig(Motion::Positions);
        for step in [0.4, 0.4] {
            mouse.wheel(step);
            assert_eq!(pointer.take().wheel, 0);
        }
        mouse.wheel(0.4);
        assert_eq!(pointer.take().wheel, 120);
        let (mut mouse, pointer) = rig(Motion::Positions);
        mouse.wheel(-1.5);
        mouse.wheel(-0.5);
        assert_eq!(pointer.take().wheel, -240, "down is negative; the half notch left over and the next make one");
    }

    #[test]
    fn an_inactive_mouse_takes_nothing_and_going_inactive_ends_the_drag() {
        let (mut mouse, pointer) = rig(Motion::Positions);
        mouse.press(spot(0, WIDE, 960.0, 540.0));
        mouse.set_active(false);
        assert!(!pointer.take().left_button);
        mouse.press(spot(0, WIDE, 960.0, 540.0));
        mouse.wheel(1.0);
        let input = pointer.take();
        assert!(!input.left_button && input.wheel == 0);
        mouse.set_active(true);
        mouse.press(spot(0, WIDE, 960.0, 540.0));
        assert!(pointer.take().left_button);
    }

    #[test]
    fn losing_the_pointer_drops_the_drag_and_a_waiting_shop_click() {
        let (mut mouse, pointer) = rig(Motion::Positions);
        mouse.press(spot(0, WIDE, 960.0, 540.0));
        mouse.wheel(0.5);
        mouse.lost();
        assert_eq!(click(&pointer), None);
        mouse.wheel(0.5);
        let input = pointer.take();
        assert!(!input.left_button);
        assert_eq!(input.wheel, 0, "the half notch from before is gone");
    }

    /// A toolkit that reports the button without a position (winit on X11) presses where the cursor last was.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_press_without_a_position_uses_the_last_cursor_spot() {
        let (mut mouse, pointer) = rig(Motion::Positions);
        mouse.press_at_cursor();
        assert!(!pointer.take().left_button, "no cursor seen yet: nothing to press");
        mouse.at(spot(0, WIDE, 960.0, 540.0));
        mouse.press_at_cursor();
        assert_eq!(click(&pointer), Some((640, 512)));
        assert!(pointer.take().left_button);
    }
}
