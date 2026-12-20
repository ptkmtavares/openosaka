use std::num::NonZeroU64;

use wgpu::util::StagingBelt;

use crate::RenderError;

/// Space a write takes in the belt, including padding before the next mapped range.
pub(crate) fn staging_bytes(len: usize) -> u64 {
    (len as u64).next_multiple_of(wgpu::MAP_ALIGNMENT)
}

/// The buffer writes a frame makes every time it is drawn (the constants and the cloth vertices), each a copy command at
/// the start of the frame's own encoder from a chunk of the context's [`StagingBelt`]. A `Queue::write_buffer` makes
/// its own staging buffer for each call and an encoder of its own for the copies; the belt reuses its chunks.
/// The chunks go back to the belt once the GPU has read them: [`GpuContext::draw`](crate::GpuContext::draw) closes them before the submit
/// and recalls them after it.
pub(crate) struct Uploads<'a> {
    belt: &'a mut StagingBelt,
    encoder: &'a mut wgpu::CommandEncoder,
}

impl<'a> Uploads<'a> {
    pub(crate) fn new(belt: &'a mut StagingBelt, encoder: &'a mut wgpu::CommandEncoder) -> Self {
        Self { belt, encoder }
    }

    /// Writes `data` at the start of `target`. A copy is a multiple of [`wgpu::COPY_BUFFER_ALIGNMENT`] bytes long: every
    /// block the renderer uploads is made of 4-byte words, and a length that is not one is an error.
    pub(crate) fn write(&mut self, target: &wgpu::Buffer, data: &[u8]) -> Result<(), RenderError> {
        let Some(size) = NonZeroU64::new(data.len() as u64) else {
            return Ok(());
        };
        if !size.get().is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT) {
            return Err(RenderError(format!("a {}-byte upload is not a multiple of the copy alignment", data.len())));
        }
        self.belt.write_buffer(self.encoder, target, 0, size).copy_from_slice(data);
        Ok(())
    }
}
