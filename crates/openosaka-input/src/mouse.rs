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

use openosaka_config::{CameraSensitivity, ControlSettings, Fit, MouseButton, Trigger};
use openosaka_render::{scene_layout, ui_pixel};
use openosaka_runtime::CameraPointer;

use crate::notches::Notches;
use crate::router::{Action, Router, ZoomDirection};

/// Camera motion units across the displayed scene: the source camera's motion scale at its 800-pixel reference width.
const CAMERA_WIDTH: f64 = 800.0;
/// Camera motion units down the displayed scene: the source camera's motion scale at its 600-pixel reference height.
const CAMERA_HEIGHT: f64 = 600.0;
/// The original camera's wheel units per notch. A logical scroll pixel counts as one wheel unit, so a notch is 120
/// pixels of continuous scroll.
const WHEEL_UNITS_PER_NOTCH: f64 = 120.0;
/// Pointer displacement, in camera motion units, up to which a shop press stays a click rather than a drag. A design
/// value, not one of the original's.
const CLICK_SLOP: f64 = 8.0;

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
    sensitivity: CameraSensitivity,
    /// The canvas the world draws and its UI viewport; empty until the world is loaded, which maps no click.
    canvas: (u32, u32),
    ui: (u32, u32),
    active: bool,
    /// The button whose press took the camera hold and whose release lets it go.
    holding: Option<MouseButton>,
    /// A shop press remains eligible only while the pointer stays at its starting spot.
    shop_press: Option<(MouseButton, Spot)>,
    last: Option<Spot>,
    notches: Notches,
}

impl Mouse {
    /// A mouse that writes into `pointer` what `controls` bind, with the canvas fitted to a surface by `fit`; the canvas
    /// is set by `set_canvas`.
    pub fn new(pointer: Arc<CameraPointer>, fit: Fit, controls: ControlSettings) -> Self {
        let sensitivity = controls.camera_sensitivity;
        Self {
            sensitivity,
            pointer,
            router: Router::new(controls),
            fit,
            canvas: (0, 0),
            ui: (0, 0),
            active: true,
            holding: None,
            shop_press: None,
            last: None,
            notches: Notches::default(),
        }
    }

    /// The canvas the world draws and the UI viewport the TV shop is laid out in.
    pub fn set_canvas(&mut self, canvas: (u32, u32), ui: (u32, u32)) {
        if self.canvas != canvas || self.ui != ui {
            self.cancel_gesture();
        }
        self.canvas = canvas;
        self.ui = ui;
    }

    /// Changes the canvas mapping and cancels any press made under the previous mapping.
    pub fn set_fit(&mut self, fit: Fit) {
        self.cancel_gesture();
        self.fit = fit;
    }

    /// Replaces the bindings and cancels presses and partial wheel input from the previous bindings.
    pub fn set_controls(&mut self, controls: ControlSettings) {
        self.cancel_gesture();
        self.sensitivity = controls.camera_sensitivity;
        self.router = Router::new(controls);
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

    /// Whether cursor motion can affect the camera or a pending shop click.
    pub fn tracking(&self) -> bool {
        self.holding.is_some() || self.shop_press.is_some()
    }

    /// The cursor moved to `spot`.
    pub fn at(&mut self, spot: Spot) {
        if !self.active {
            return;
        }
        // The size of the canvas region on this surface, in pixels; only a held button or a pending click uses it.
        let region = (self.holding.is_some() || self.shop_press.is_some())
            .then(|| scene_layout(self.canvas, spot.surface, self.fit))
            .flatten()
            .map(|((.., width, height), _)| (f64::from(width), f64::from(height)));
        if let Some((_, start)) = self.shop_press {
            let moved = start.output != spot.output
                || region.is_none_or(|(width, height)| {
                    let dx = (spot.position.0 - start.position.0) * CAMERA_WIDTH / width;
                    let dy = (spot.position.1 - start.position.1) * CAMERA_HEIGHT / height;
                    dx.hypot(dy) > CLICK_SLOP
                });
            if moved {
                self.shop_press = None;
            }
        }
        if self.holding.is_some()
            && let Some(last) = self.last.filter(|last| last.output == spot.output)
        {
            let (dx, dy) = (spot.position.0 - last.position.0, spot.position.1 - last.position.1);
            // Relative motion needs the layout; without a canvas there is no scale to apply.
            let motion = match (self.sensitivity, region) {
                (CameraSensitivity::Original, _) => Some((dx, dy)),
                (CameraSensitivity::Relative, Some((width, height))) => {
                    Some((dx * (CAMERA_WIDTH / width), dy * (CAMERA_HEIGHT / height)))
                }
                (CameraSensitivity::Relative, None) => None,
            };
            if let Some((dx, dy)) = motion {
                self.pointer.motion(dx, dy);
            }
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
        for action in self.router.pressed(Trigger::Button(button)).iter() {
            match action {
                Action::Camera if self.holding.is_none() => {
                    self.holding = Some(button);
                    self.pointer.hold(true);
                }
                Action::Shop if ui_pixel(ui, canvas, spot.surface, fit, spot.position).is_some() => {
                    self.shop_press = Some((button, spot));
                }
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
        if self.shop_press.is_some_and(|(pressed, _)| pressed == button)
            && let Some((_, start)) = self.shop_press.take()
            && let Some(end) = self.last.filter(|end| end.output == start.output)
        {
            let (ui, canvas, fit) = (self.ui, self.canvas, self.fit);
            self.pointer.click(|position| ui_pixel(ui, canvas, end.surface, fit, position));
        }
        if self.holding == Some(button) {
            self.holding = None;
            self.pointer.hold(false);
        }
    }

    /// Releases one button outside the desktop without committing its pending shop click.
    pub fn release_outside(&mut self, button: MouseButton) {
        if self.shop_press.is_some_and(|(pressed, _)| pressed == button) {
            self.shop_press = None;
        }
        self.release(button);
    }

    /// The wheel turned by `notches` (positive is up).
    pub fn wheel(&mut self, notches: f64) {
        let Some(direction) = self.router.zoom().filter(|_| self.active).map(ZoomDirection::sign) else { return };
        match self.sensitivity {
            CameraSensitivity::Original => {
                let whole = self.notches.push(direction * notches);
                if whole != 0 {
                    self.pointer.wheel(whole);
                }
            }
            CameraSensitivity::Relative => self.pointer.wheel_units(direction * notches * WHEEL_UNITS_PER_NOTCH),
        }
    }

    /// Continuous scroll in logical pixels (positive is up), independent of discrete wheel sensitivity.
    pub fn scroll_pixels(&mut self, pixels: f64) {
        if let Some(direction) = self.router.zoom().filter(|_| self.active).map(ZoomDirection::sign) {
            self.pointer.wheel_units(direction * pixels);
        }
    }

    /// The pointer left the surface or the output went away: a drag in progress ends.
    pub fn lost(&mut self) {
        self.cancel_gesture();
        self.last = None;
    }

    fn cancel_gesture(&mut self) {
        self.pointer.release();
        self.holding = None;
        self.shop_press = None;
        self.notches.clear();
    }
}
