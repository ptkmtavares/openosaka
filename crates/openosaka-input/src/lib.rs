//! What the input events of every frontend become in the game's input. A frontend translates its own events (winit,
//! the Wayland seat, Win32 raw input) into the neutral values of `openosaka-config` (`Trigger`, `Modifiers`); the rules
//! that decide what a press, a release, the wheel or a lost pointer mean live here once, with no platform types:
//! [`Router`] resolves a trigger to the input the `[controls]` bindings say, [`Notches`] collects the wheel's
//! fractions, and [`Mouse`] is the whole mouse of a frontend that has surfaces and no window (the wallpaper).

mod mouse;
mod notches;
mod router;

pub use mouse::{Mouse, Spot};
pub use notches::Notches;
pub use router::{Action, Inputs, Router, ZoomDirection};
