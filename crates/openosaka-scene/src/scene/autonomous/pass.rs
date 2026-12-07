use super::{AutonomousScene, CameraMatrices, CameraProjection, SceneError, contract};

impl<'source> AutonomousScene<'source> {
    /// Generates the setter pose and the projection of `projection` and returns the provider matrices.
    pub(super) fn install_camera(&mut self, projection: CameraProjection) -> Result<CameraMatrices, SceneError> {
        self.camera.set()?;
        self.camera.project(projection.fov_factor, projection.aspect, projection.near, projection.far)?;
        self.camera.provider_matrices()
    }

    /// Advances camera/provider state and type-7 preparation on callback one.
    /// The shared force remains live for catch-up callbacks until [`Self::finish_pass`].
    pub fn advance_pass(&mut self, cloth_elapsed_ms: f32, projection: CameraProjection) -> Result<(), SceneError> {
        if !self.has_update {
            return Err(SceneError::Order("autonomous scene advanced before its first actor update"));
        }
        if [projection.fov_factor, projection.aspect, projection.near, projection.far]
            .iter()
            .any(|value| !value.is_finite())
        {
            return Err(contract("autonomous camera projection inputs must be finite".into()));
        }
        self.begin_ending_pass();
        let revision = self.revision.checked_add(1).ok_or(SceneError::Exhausted("prepared scene revision"))?;
        let camera = self.install_camera(projection)?;
        self.step_secondary(cloth_elapsed_ms, true)?;
        self.current_camera = Some(camera);
        // The ending smoke was queued at callback one's scene update, before that update's camera update
        // (`0041d257` vs `004599d7`): it keeps the camera committed before it. Without an update it is unchanged.
        self.overlays.smoke_camera = Some(match self.overlays.pre_update_camera.take() {
            Some(pre) => pre,
            None => self.camera.committed_matrices()?,
        });
        self.apply_shop_clips()?;
        self.apply_ending_clip()?;
        self.revision = revision;
        Ok(())
    }

    /// Restores the shared secondary-force words after all engine callbacks and
    /// queued contexts have completed (`0046630a` -> `00471560` -> `004715a6`).
    pub fn finish_pass(&mut self) {
        self.hair_state.secondary_force = crate::physics::DEFAULT_FORCE;
    }
}
