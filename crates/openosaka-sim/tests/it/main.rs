//! Integration tests of the simulation: actions, controller, shop, ending, sound and persistence.
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test helpers assert by panicking; clippy.toml exempts only #[test] bodies"
)]
mod action;
mod action_table;
mod blend_pose;
mod callbacks;
mod clothing;
mod common;
mod continuation;
mod contracts;
mod controller;
mod controller_idle;
mod ending;
mod ending_draws;
mod persistence;
mod predicate;
mod root;
mod setter;
mod setup_environment;
mod setup_lighting;
mod shopping;
mod simulation;
mod supplier;
mod synthetic_world;
mod timing;
mod tv_overlay;
mod walk;
mod walk_arrival;
mod walk_chain;
mod walk_loop;
