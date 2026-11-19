//! Scene ownership and CPU scene generation from `openosaka-content` models, clips and textures, independent of
//! platform and GPU.
//!
//! Modules: `scene` (`SceneAssets`, `PreparedScene`, `BlendPlan`, setup/queue, overlays, collider world),
//! `pose` (pose state and cached clips), `secondary` (hair/cloth physics), `camera` (source camera).
//! `scene::reference`: replay of the original source fixtures (`ReferenceInputs`, `SceneState`, `prepare_reference`).
//! The modern parts are always compiled and chosen at run time: the shared hair and dress solver over simplified body and room volumes (`secondary_physics`) and `BlendPlan` (frame interpolation).
//! Depends only on `openosaka-content` and `openosaka-core`. Must not depend on `openosaka-import`, `openosaka-sim`,
//! `openosaka-render`, `openosaka-runtime`, `openosaka-audio`, `openosaka-config` or any windowing/GPU crate.
mod blend;
/// The source camera controller and its provider queue.
pub mod camera;
mod error;
/// Pose state of the skeleton and cached animation clips.
pub mod pose;
/// Scene assets, prepared scenes, setup and queue, overlays and the collider world.
pub mod scene;
pub use error::SceneError;
/// Hair and cloth secondary motion.
pub mod secondary;
mod secondary_solver;
