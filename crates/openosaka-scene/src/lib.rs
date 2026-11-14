//! Scene ownership and CPU scene generation from `openosaka-content` models, clips and textures, independent of
//! platform and GPU.
//!
//! Modules: `scene` (`SceneAssets`, `PreparedScene`, `BlendPlan`, setup/queue, overlays, collider world),
//! `pose` (pose state and cached clips), `secondary` (hair/cloth physics), `camera` (source camera).
//! `scene::reference`: replay of the original source fixtures (`ReferenceInputs`, `SceneState`, `prepare_reference`).
//! The modern parts are always compiled and chosen at run time: the shared hair and dress solver over simplified body and room volumes (`secondary_physics`) and `BlendPlan` (frame interpolation).
//! Depends only on `openosaka-content` and `openosaka-core`. Must not depend on `openosaka-formats`, `openosaka-import`, `openosaka-sim`,
//! `openosaka-render`, `openosaka-runtime`, `openosaka-audio`, `openosaka-config` or any windowing/GPU crate.
mod blend;
/// The source camera controller and its provider queue.
pub mod camera;
/// Pose state of the skeleton and cached animation clips.
pub mod pose;
/// Scene assets, prepared scenes, setup and queue, overlays and the collider world.
pub mod scene;
/// Hair and cloth secondary motion.
pub mod secondary;
mod secondary_solver;

/// Unit-test fixtures (tier 2): the imported content named by `OPENOSAKA_CONTENT`, read through `openosaka-testkit`.
#[cfg(test)]
pub(crate) mod test_content {
    pub(crate) fn store() -> openosaka_content::ContentStore {
        let dir = openosaka_testkit::content();
        openosaka_content::ContentStore::open(&dir)
            .unwrap_or_else(|error| panic!("OPENOSAKA_CONTENT={} is not imported content: {error}", dir.display()))
    }
}

/// Scene generation failure; the string is the message shown to the user.
#[derive(Debug)]
pub struct SceneError(pub String);
impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SceneError {}
impl From<openosaka_core::CoreError> for SceneError {
    fn from(error: openosaka_core::CoreError) -> Self {
        SceneError(error.to_string())
    }
}
