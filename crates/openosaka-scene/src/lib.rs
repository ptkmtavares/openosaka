//! Scene ownership and CPU scene generation from `openosaka-content` models, clips and textures, independent of
//! platform and GPU.
//!
//! - [`animation`]: pose, cached clips, and frame interpolation.
//! - [`camera`]: source camera controller and its provider queue.
//! - [`debug`]: reference replay and fixture readers.
//! - [`overlay`]: TV shop, menu, and ending presentation.
//! - [`physics`]: secondary motion and colliders.
//! - [`scene`]: asset ownership, scene assembly, and prepared draws.
//!
//! Depends only on `openosaka-content` and `openosaka-core`. Must not depend on `openosaka-import`, `openosaka-sim`,
//! `openosaka-render`, `openosaka-runtime`, `openosaka-audio`, `openosaka-config` or any windowing/GPU crate.
pub mod animation;
/// The source camera controller and its provider queue.
pub mod camera;
pub mod debug;
mod error;
pub mod overlay;
pub mod physics;
/// Scene assets, prepared scenes, setup and queue, overlays and the collider world.
pub mod scene;
pub use error::SceneError;
