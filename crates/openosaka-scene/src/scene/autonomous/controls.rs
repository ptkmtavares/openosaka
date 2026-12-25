//! What the frontends and the runtime steer in the scene from outside: the camera and the winds of the mods.

use openosaka_core::math::Vec3;

use super::AutonomousScene;
use crate::{SceneError, physics::wind::Wind};

impl AutonomousScene<'_> {
    /// Ending-scene camera override (`cam+0x37c`); `None` clears it. The camera controller forces the view with it.
    pub fn set_camera_override(&mut self, forced: Option<(Vec3, f32)>) {
        self.camera.set_forced(forced);
    }

    /// The framing of a mod's shot, which the camera glides to; `None` lets it go. The ending's override wins over it.
    pub fn set_camera_shot(&mut self, shot: Option<(Vec3, f32)>) {
        self.camera.set_shot(shot);
    }

    /// Menu `CameraMode` setter: enables or disables the Automatic camera.
    pub fn set_camera_auto(&mut self, enabled: bool) {
        self.camera.set_auto_enabled(enabled);
    }

    /// Whether the view glides to where a drag or a zoom puts the camera (`modern.smooth_camera`). Presentation only: the
    /// committed camera is the same either way.
    pub fn set_smooth_camera(&mut self, smooth: bool) {
        self.camera.set_smooth(smooth);
    }

    /// Whether the menu enables the automatic camera.
    pub fn camera_auto(&self) -> bool {
        self.camera.auto_enabled()
    }

    /// Whether the camera frames on its own: the automatic camera is on and no drag or wheel of the player holds it.
    pub fn camera_is_free(&self) -> bool {
        self.camera.auto_enabled() && !self.camera.player_holds()
    }

    /// The winds of the mods that blow now, each `(origin, unit direction, strength)` in the world of the room, which the
    /// modern hair feels with the fan's; a `None` origin blows everywhere.
    pub fn set_winds(&mut self, winds: impl Iterator<Item = (Option<Vec3>, Vec3, f32)>) {
        self.hair_state.winds.truncate(1);
        self.hair_state.winds.extend(winds.map(|(origin, axis, strength)| Wind { origin, axis, strength }));
    }

    /// Restores the saved committed camera words (scalar, targetXYZ) through the verified setter math;
    /// the constructor FSM is untouched.
    pub fn load_committed_camera(&mut self, words: [u32; 4]) -> Result<(), SceneError> {
        self.camera.load_committed(words)
    }

    /// The committed camera words as the source save writer reads them (`0040d410`).
    pub fn committed_camera_words(&self) -> [u32; 4] {
        self.camera.committed_words()
    }
}
