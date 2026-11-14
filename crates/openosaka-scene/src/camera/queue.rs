//! The FIFO of provider snapshots of the main camera.
use std::collections::VecDeque;

use super::{CameraController, CameraMatrices};
use crate::SceneError;

/// Reusable FIFO of immutable main-camera provider snapshots.
///
/// Auxiliary `cameraIndi` providers are deliberately not eligible for this
/// queue; later setters can only affect snapshots prepared after those setters.
#[derive(Default)]
pub struct CameraProviderQueue {
    pending: VecDeque<CameraMatrices>,
}

impl CameraProviderQueue {
    /// Empty queue with room for `capacity` snapshots.
    pub fn with_capacity(capacity: usize) -> Self {
        Self { pending: VecDeque::with_capacity(capacity) }
    }

    /// Capture main-camera P/V at this provider event and append the snapshot.
    pub fn prepare_provider(&mut self, main_camera: &CameraController) -> Result<CameraMatrices, SceneError> {
        let matrices = main_camera.provider_matrices()?;
        self.pending.push_back(matrices);
        Ok(matrices)
    }

    /// Removes and returns the oldest snapshot.
    pub fn pop_prepared(&mut self) -> Option<CameraMatrices> {
        self.pending.pop_front()
    }

    /// Number of snapshots waiting.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether no snapshot is waiting.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}
