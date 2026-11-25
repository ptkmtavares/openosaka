//! What the pointer events of every frontend become in the game's input. A frontend translates its own events (winit,
//! the Wayland seat, Win32 raw input) into the neutral values of this crate; the rules that decide what a press, a
//! release, the wheel or a lost pointer mean live here once, with no platform types.

mod mouse;

pub use mouse::{Mouse, Spot};
