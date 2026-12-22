//! The run stage of the rules: the functions that gates, choices and scripts carry, called in the Luau VM of
//! `openosaka-rules` with the facts and the actor of the moment (`facts` for choices, `actions` for scripts). What the
//! data stage declared, and its validation, lives in `openosaka_rules::declared`.

mod actions;
mod ambient;
mod facts;
mod fields;
mod word;

pub(crate) use actions::ActionCall;
pub(crate) use facts::{PickCall, scalars, with_condition_facts, with_facts};
pub use fields::Scalar;
