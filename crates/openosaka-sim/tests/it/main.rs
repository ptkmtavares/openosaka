//! Integration tests of the simulation: actions, controller, shop, ending and persistence.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]

macro_rules! static_source {
    ($model:expr) => {
        &openosaka_scene::scene::model_source($model)
    };
}
mod action;
mod action_table;
mod allocation;
mod balloon;
mod callbacks;
mod clothing;
mod content;
mod continuation;
mod contracts;
mod controller;
mod controller_idle;
mod ending;
mod fidelity;
mod mod_actions;
mod persistence;
mod predicate;
mod reactions;
mod root;
mod rules;
mod setter;
mod shopping;
mod simulation;
mod supplier;
mod support;
mod synthetic_world;
mod timing;
mod walk;
