//! The rules of the game as data: a sandboxed Luau VM, the data stage that declares prototypes in it, the declarations
//! that carry Luau functions (gates, choices, replacements, scripts: `declared`) and the plain tables the built-in files
//! declare (`rules/*.luau`): items, registered actions, wardrobe, sound cues, the shop's and the ending's timing, the
//! scene's asset catalogs and the world's lighting. A [`Ruleset`] is the rules of one session as a value.
//!
//! The crate sits below the simulation and the scene, which read the same tables, so a name the two share is declared
//! once. It depends only on `openosaka-content` (for the sound cue keys it checks), and on no platform or presentation
//! crate.

mod action_events;
mod assets;
pub mod declared;
mod dump;
mod event;
pub mod layer;
mod literals;
pub mod read;
pub mod reference;
mod registry;
mod resolve;
mod ruleset;
pub mod stage;
pub mod tables;
pub mod tokens;
mod vm;

pub use assets::{
    Assets, ContentAssets, MissingAsset, TimedFrame, node_lookup_name, scene_node_names, texture_logical_name,
    transform_parents,
};
pub use dump::{Difference, PrototypeView, diff};
pub use event::EventSelector;
pub use resolve::{Resolution, ResolveError, resolve};
pub use ruleset::{ModRulesError, Ruleset};
pub use vm::{RuleFunction, ScriptError, Vm};
