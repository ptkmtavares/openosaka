//! The OpenOsaka in-game menu: Settings, Saves and Mods on a two-page spread, drawn with egui over the game's renderer.
//!
//! The crate owns the menu's state and rules, its drawing and the window input it reads. It never touches the file
//! system, the simulation or the GPU: the application answers its requests and hands its output to the renderer.

mod capture;
mod catalog;
mod fonts;
pub mod host;
mod input;
mod menu;
mod model;
mod motion;
mod panel_keys;
mod tokens;
mod view;

pub use menu::{Area, Frame, HitTest, Menu, Page, PointerEvent, Repaint, TextRun, WidgetInfo};
