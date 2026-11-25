//! The mouse state machine of a surface frontend (the wallpaper). A frontend reports the cursor over one of its outputs
//! (`Spot`), the buttons, the wheel and the loss of the pointer; the bindings of `[controls]` say what each is, and this
//! writes it into the `CameraPointer` the world reads, as the window does: the camera button holds the camera, the
//! shop button is the TV shop click (inside the canvas), motion counts only while the camera is held
//! (`camera/manual.rs` reads it only then), the zoom binding turns the wheel into zoom steps.
//!
//! The drag's motion is the difference between two cursor positions on the same output, not the raw device motion the
//! window reads: it follows the pointer's acceleration and stops at the edge of the screen, but it is the same on every
//! system and a device that reports absolute positions (a remote desktop, a tablet) drags like any other.
//!
//! The rules the frontends rely on:
//! - A release follows the press that was taken, wherever the pointer is by then, and is never sent without one.
//!   A drag that ends over a window must not leave the camera held.
//! - Nothing is taken while the mouse is inactive (a paused wallpaper), and going inactive lets go of the drag.
//! - A surface frontend has no keyboard: no modifier is ever held, so a binding that lists one never fires there.

use std::sync::Arc;

use openosaka_config::{ControlSettings, Fit, MouseButton, Trigger};
use openosaka_render::ui_pixel;
use openosaka_runtime::CameraPointer;

use crate::notches::Notches;
use crate::router::{Action, Router};

/// The cursor over one output: which output, how big its surface is, and where the cursor is on it, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// The frontend's name for the output; motion is taken between two spots of the same output only.
    pub output: usize,
    /// Size in pixels of the output's surface, the one the canvas region is laid out in.
    pub surface: (u32, u32),
    /// Where the cursor is on the surface, in physical pixels from its top-left corner.
    pub position: (f64, f64),
}

/// The mouse of one frontend: its bindings, the button that holds the camera, its wheel fraction and the last cursor
/// spot.
pub struct Mouse {
    pointer: Arc<CameraPointer>,
    router: Router,
    fit: Fit,
    /// The canvas the world draws and its UI viewport; empty until the world is loaded, which maps no click.
    canvas: (u32, u32),
    ui: (u32, u32),
    active: bool,
    /// The button whose press took the camera hold and whose release lets it go.
    holding: Option<MouseButton>,
    last: Option<Spot>,
    notches: Notches,
}

impl Mouse {
    /// A mouse that writes into `pointer` what `controls` bind, with the canvas fitted to a surface by `fit`; the canvas
    /// is set by `set_canvas`.
    pub fn new(pointer: Arc<CameraPointer>, fit: Fit, controls: ControlSettings) -> Self {
        Self {
            pointer,
            router: Router::new(controls),
            fit,
            canvas: (0, 0),
            ui: (0, 0),
            active: true,
            holding: None,
            last: None,
            notches: Notches::default(),
        }
    }

    /// The canvas the world draws and the UI viewport the TV shop is laid out in.
    pub fn set_canvas(&mut self, canvas: (u32, u32), ui: (u32, u32)) {
        self.canvas = canvas;
        self.ui = ui;
    }

    /// Takes the pointer again or lets go of it: an inactive mouse drops every event, and going inactive ends a drag.
    pub fn set_active(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        if !active {
            self.lost();
        }
        self.active = active;
    }

    /// Whether the camera is held: the only time motion matters.
    pub fn dragging(&self) -> bool {
        self.holding.is_some()
    }

    /// The cursor moved to `spot`.
    pub fn at(&mut self, spot: Spot) {
        if !self.active {
            return;
        }
        if self.holding.is_some()
            && let Some(last) = self.last.filter(|last| last.output == spot.output)
        {
            self.pointer.motion(spot.position.0 - last.position.0, spot.position.1 - last.position.1);
        }
        self.pointer.position(spot.position.0, spot.position.1);
        self.last = Some(spot);
    }

    /// `button` went down at `spot`, over a surface that shows the world (not under a window).
    pub fn press(&mut self, button: MouseButton, spot: Spot) {
        if !self.active {
            return;
        }
        self.at(spot);
        let (ui, canvas, fit) = (self.ui, self.canvas, self.fit);
        for action in self.router.pressed(Trigger::Button(button)) {
            match action {
                Action::Camera if self.holding.is_none() => {
                    self.holding = Some(button);
                    self.pointer.hold(true);
                }
                Action::Shop => self.pointer.click(|position| ui_pixel(ui, canvas, spot.surface, fit, position)),
                // The menu, the keys and Shift are the window's.
                _ => {}
            }
        }
    }

    /// `button` went down where the cursor last was (a toolkit that reports the button without a position).
    pub fn press_at_cursor(&mut self, button: MouseButton) {
        if let Some(spot) = self.last {
            self.press(button, spot);
        }
    }

    /// `button` went up. Only the button that took the camera hold lets it go; the pointer may be anywhere by now.
    pub fn release(&mut self, button: MouseButton) {
        if self.holding == Some(button) {
            self.holding = None;
            self.pointer.hold(false);
        }
    }

    /// The wheel turned by `notches` (positive is up); a fraction waits for the rest of its notch.
    pub fn wheel(&mut self, notches: f64) {
        if !self.active || !self.router.zooms() {
            return;
        }
        let whole = self.notches.push(notches);
        if whole != 0 {
            self.pointer.wheel(whole);
        }
    }

    /// The pointer left the surface or the output went away: a drag in progress ends.
    pub fn lost(&mut self) {
        self.pointer.release();
        self.holding = None;
        self.last = None;
        self.notches.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openosaka_config::Binding;

    const CANVAS: (u32, u32) = (1280, 1024);
    /// 16:9 output: the 5:4 canvas is pillarboxed to x = 285..1635.
    const WIDE: (u32, u32) = (1920, 1080);
    const LEFT: MouseButton = MouseButton::Left;

    fn rig_with(edit: impl FnOnce(&mut ControlSettings)) -> (Mouse, Arc<CameraPointer>) {
        let pointer = Arc::new(CameraPointer::default());
        let mut controls = ControlSettings::default();
        edit(&mut controls);
        let mut mouse = Mouse::new(Arc::clone(&pointer), Fit::Letterbox, controls);
        mouse.set_canvas(CANVAS, CANVAS);
        (mouse, pointer)
    }

    fn rig() -> (Mouse, Arc<CameraPointer>) {
        rig_with(|_| {})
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
            let (mut mouse, pointer) = rig();
            mouse.press(LEFT, spot);
            assert_eq!(click(&pointer), expected, "{name}");
            assert!(pointer.take().left_button, "{name}: the camera is held either way");
        }
    }

    #[test]
    fn a_release_follows_its_press_wherever_the_pointer_is() {
        let (mut mouse, pointer) = rig();
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        mouse.at(spot(1, CANVAS, 5.0, 5.0));
        mouse.release(LEFT);
        assert!(!pointer.take().left_button);
        // A second release has no press: nothing is sent, the camera stays released.
        mouse.release(LEFT);
        assert!(!pointer.take().left_button);
    }

    #[test]
    fn motion_counts_only_while_held_and_only_on_one_output() {
        let (mut mouse, pointer) = rig();
        mouse.at(spot(0, WIDE, 500.0, 500.0));
        mouse.at(spot(0, WIDE, 520.0, 510.0));
        assert_eq!(pointer.take().mouse_dx, 0, "no press, no motion");
        mouse.press(LEFT, spot(0, WIDE, 520.0, 510.0));
        mouse.at(spot(0, WIDE, 530.0, 500.0));
        mouse.at(spot(1, CANVAS, 900.0, 900.0));
        let input = pointer.take();
        assert_eq!((input.mouse_dx, input.mouse_dy), (10, -10), "the jump to another output is no motion");
        mouse.release(LEFT);
        mouse.at(spot(1, CANVAS, 950.0, 950.0));
        assert_eq!(pointer.take().mouse_dx, 0, "released");
    }

    /// The camera and the shop are separate bindings: each button does only what it is bound to, and only the button
    /// that took the hold lets it go.
    #[test]
    fn each_button_does_what_it_is_bound_to() {
        let camera_right = |controls: &mut ControlSettings| controls.camera = Binding::parse("mouse:right").unwrap();
        let (mut mouse, pointer) = rig_with(camera_right);
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        assert_eq!(click(&pointer), Some((640, 512)), "left is the shop");
        assert!(!pointer.take().left_button, "left is not the camera");
        mouse.press(MouseButton::Right, spot(0, WIDE, 960.0, 540.0));
        assert_eq!(click(&pointer), None, "right is not the shop");
        assert!(pointer.take().left_button, "right is the camera");
        mouse.release(LEFT);
        assert!(pointer.take().left_button, "left did not take the hold");
        mouse.release(MouseButton::Right);
        assert!(!pointer.take().left_button);

        let (mut mouse, pointer) = rig_with(|controls| controls.camera = None);
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        assert_eq!(click(&pointer), Some((640, 512)));
        assert!(!pointer.take().left_button, "no camera binding, no hold");
        mouse.at(spot(0, WIDE, 990.0, 540.0));
        assert_eq!(pointer.take().mouse_dx, 0);
    }

    #[test]
    fn the_wheel_zooms_only_when_the_zoom_is_bound_to_it() {
        let (mut mouse, pointer) = rig();
        mouse.wheel(1.0);
        assert_eq!(pointer.take().wheel, 120);
        let (mut mouse, pointer) = rig_with(|controls| controls.zoom = None);
        mouse.wheel(1.0);
        assert_eq!(pointer.take().wheel, 0);
        // A modifier in the binding is never held on a surface without a keyboard.
        let (mut mouse, pointer) = rig_with(|controls| controls.zoom = Binding::parse("ctrl+wheel").unwrap());
        mouse.wheel(1.0);
        assert_eq!(pointer.take().wheel, 0);
    }

    #[test]
    fn an_inactive_mouse_takes_nothing_and_going_inactive_ends_the_drag() {
        let (mut mouse, pointer) = rig();
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        mouse.set_active(false);
        assert!(!pointer.take().left_button);
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        mouse.wheel(1.0);
        let input = pointer.take();
        assert!(!input.left_button && input.wheel == 0);
        mouse.set_active(true);
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        assert!(pointer.take().left_button);
    }

    #[test]
    fn losing_the_pointer_drops_the_drag_and_a_waiting_shop_click() {
        let (mut mouse, pointer) = rig();
        mouse.press(LEFT, spot(0, WIDE, 960.0, 540.0));
        mouse.wheel(0.5);
        mouse.lost();
        assert_eq!(click(&pointer), None);
        mouse.wheel(0.5);
        let input = pointer.take();
        assert!(!input.left_button);
        assert_eq!(input.wheel, 0, "the half notch from before is gone");
    }

    /// A toolkit that reports the button without a position (winit on X11) presses where the cursor last was.
    #[test]
    fn a_press_without_a_position_uses_the_last_cursor_spot() {
        let (mut mouse, pointer) = rig();
        mouse.press_at_cursor(LEFT);
        assert!(!pointer.take().left_button, "no cursor seen yet: nothing to press");
        mouse.at(spot(0, WIDE, 960.0, 540.0));
        mouse.press_at_cursor(LEFT);
        assert_eq!(click(&pointer), Some((640, 512)));
        assert!(pointer.take().left_button);
    }
}
