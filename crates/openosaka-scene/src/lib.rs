//! Scene ownership and CPU scene generation from `openosaka-content` models, clips and textures, independent of
//! platform and GPU.
//!
//! - [`animation`]: pose, cached clips, and frame interpolation.
//! - [`camera`]: source camera controller and its provider queue.
//! - [`debug`]: reference replay and fixture readers, and the actor's posed meshes.
//! - [`overlay`]: TV shop, menu, and ending presentation.
//! - [`physics`]: secondary motion and colliders.
//! - [`scene`]: asset ownership, scene assembly, and prepared draws.
//!
//! Depends only on `openosaka-content`, `openosaka-core` and `openosaka-rules` (the asset catalogs). Must not depend on `openosaka-import`, `openosaka-sim`,
//! `openosaka-render`, `openosaka-runtime`, `openosaka-audio`, `openosaka-config` or any windowing/GPU crate.
/// Pose, cached clips and frame interpolation.
pub mod animation;
/// The source camera controller and its provider queue.
pub mod camera;
mod catalog;
/// Reference replay and fixture readers.
pub mod debug;
mod error;
/// TV shop, menu and ending presentation.
pub mod overlay;
/// Secondary motion and colliders.
pub mod physics;
/// Asset ownership, scene assembly, setup, the draw queue and prepared draws.
pub mod scene;
pub use catalog::Catalog;
pub use error::SceneError;
pub use openosaka_rules::tables::{BalloonStyle, ShopCardFace, SpeechFace};
pub use scene::PreparedCard;
