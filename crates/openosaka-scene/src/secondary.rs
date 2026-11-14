//! Hair and cloth secondary motion, the source's solvers and the state the modern solvers of `secondary_physics` build on:
//!
//! - `hair`: the sixteen hair points, their nine links and the source's integration stage;
//! - `cloth`: the type-6 and type-7 dress, with the stage loop of the original dress (`cloth/source`), that of the modern
//!   dress (`cloth/modern`) and the links derived for a cloth that lists none (`cloth/derived`);
//! - `helpers`: the six helper colliders the dress collides with, and the shared secondary force the leg helpers write;
//! - `links`: the distance link and the integration and constraint stages the hair and the dress share;
//! - `prepared`: the finished output of a garment, retained by a prepared scene and blended between two updates.
#![expect(
    clippy::needless_range_loop,
    clippy::neg_cmp_op_on_partial_ord,
    reason = "bit-exact source arithmetic: keep the original form"
)]

mod cloth;
#[cfg(test)]
mod fixtures;
mod hair;
mod helpers;
mod links;
mod prepared;

pub use cloth::{BodyEvent, ClothFrame, ClothUpdate, DynamicCloth};
pub(crate) use cloth::{CLOTH_TYPE6, CLOTH_TYPE7};
pub use hair::Hair;
pub(crate) use hair::{HAIR_ANCHORS, HAIR_BACK_FIRST, HAIR_BENDS, HAIR_SUBSTEPS, HAIR_TOPOLOGY};
pub use helpers::{ColliderParents, DEFAULT_FORCE};
pub(crate) use helpers::{HELPER_COUNT, source_colliders};
pub use prepared::PreparedCloth;

/// The epsilon the source passes to its vector normalization (`math::normalize`).
const NORMAL_EPSILON: f32 = f32::from_bits(0x2880_0000);
/// Offset basis of the 64-bit FNV-1a hash.
pub(crate) const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// Prime of the 64-bit FNV-1a hash.
pub(crate) const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// One third as the source rounds it: a cloth or body vertex stores each bone selector as the bone index times 3, so a
/// selector times this is the bone index.
pub(crate) const BONE_INDEX_RECIPROCAL: f32 = f32::from_bits(0x3eaa_aaab);
