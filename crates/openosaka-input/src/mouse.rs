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
        for action in self.router.pressed(Trigger::Button(button)).iter() {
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
        let Some(direction) = self.router.zoom().filter(|_| self.active) else { return };
        let whole = self.notches.push(direction * notches);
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
