//! Scene ownership and CPU scene generation from `openosaka-content` models, clips and textures, independent of
//! platform and GPU.
//!
//! Modules: `scene` (`SceneAssets`, `PreparedScene`, `BlendPlan`, setup/queue, overlays, collider world),
//! `pose` (pose state and cached clips), `secondary` (hair/cloth physics), `camera` (source camera).
//! Feature `reference` (default): replay of the original source fixtures (`scene::reference`: `ReferenceInputs`, `SceneState`, `prepare_reference`).
//! Feature `modern` (default) = `modern-physics` (the shared hair and dress solver over simplified body and room volumes) + `modern-visuals` (`BlendPlan`, frame interpolation).
//! Depends only on `openosaka-content` and `openosaka-core`. Must not depend on `openosaka-formats`, `openosaka-import`, `openosaka-sim`,
//! `openosaka-render`, `openosaka-runtime`, `openosaka-audio`, `openosaka-config` or any windowing/GPU crate.
#[cfg(feature = "modern-visuals")]
mod blend;
/// The source camera controller and its provider queue.
pub mod camera;
/// Pose state of the skeleton and cached animation clips.
pub mod pose;
/// Scene assets, prepared scenes, setup and queue, overlays and the collider world.
pub mod scene;
/// Hair and cloth secondary motion.
pub mod secondary;
#[cfg(feature = "modern-physics")]
mod secondary_solver;

/// Unit-test fixtures (tier 2): the imported content directory named by `OPENOSAKA_CONTENT` and local fixture trees.
#[cfg(test)]
pub(crate) mod test_content {
    use std::path::PathBuf;

    /// Root of a local fixture tree (tier 2): the directory named by `var`.
    pub(crate) fn fixture_root(var: &str) -> PathBuf {
        let dir = std::env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("{var} is not set: point it at the local fixture directory"));
        assert!(dir.is_dir(), "{var}={} is not a directory", dir.display());
        dir
    }

    pub(crate) fn store() -> openosaka_content::ContentStore {
        let dir = std::env::var_os("OPENOSAKA_CONTENT")
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("OPENOSAKA_CONTENT is not set: point it at the imported content directory"));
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
        SceneError(error.0)
    }
}
