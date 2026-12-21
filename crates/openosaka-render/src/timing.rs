//! GPU time of the passes of one frame, for the debug tools.
//!
//! A context made with `SceneQuality::time_passes` on an adapter that has timestamp queries writes five timestamps
//! into the frame's command encoder and reads them back after the submission, which waits for the GPU. A window never
//! asks for it, so it never pays for the queries or the wait.
use std::sync::mpsc;

use crate::RenderError;

/// The timestamps a frame writes: before the room shadow maps, after them, after the scene pass, after the
/// post-processing and presentation, and after the interface.
const MARKS: u32 = 5;

/// The marks as indices.
#[derive(Clone, Copy)]
pub(crate) enum Mark {
    /// Before the room shadow maps are drawn.
    Start = 0,
    /// After the room shadow maps.
    Shadows = 1,
    /// After the scene pass.
    Scene = 2,
    /// After anti-aliasing, the stage and the presentation.
    Present = 3,
    /// After the interface.
    Interface = 4,
}

/// How long the GPU spent on each part of a frame, in microseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PassTimes {
    /// Drawing the room shadow maps; near zero on a frame that reuses the rigid atlas and has few moving casters.
    pub shadow_maps_us: f64,
    /// The scene pass, which includes the room shadows' reads.
    pub scene_us: f64,
    /// Anti-aliasing, the stage and the presentation of the scene.
    pub present_us: f64,
    /// The interface.
    pub interface_us: f64,
    /// All of the above.
    pub total_us: f64,
}

/// The query set, its buffers and the last frame's times.
pub(crate) struct PassTimer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// Microseconds a tick of the queue's timestamps lasts.
    micros_per_tick: f64,
    last: Option<PassTimes>,
}

impl PassTimer {
    const BYTES: u64 = MARKS as u64 * 8;

    /// Needs a device created with the timestamp query features; `nanos_per_tick` is the queue's timestamp period.
    pub(crate) fn new(device: &wgpu::Device, nanos_per_tick: f32) -> Self {
        Self {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("frame pass timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: MARKS,
            }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame pass timestamps resolve"),
                size: Self::BYTES,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            readback: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame pass timestamps readback"),
                size: Self::BYTES,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            micros_per_tick: f64::from(nanos_per_tick) / 1000.0,
            last: None,
        }
    }

    /// Writes the timestamp of `mark` at this point of `encoder`.
    pub(crate) fn mark(&self, encoder: &mut wgpu::CommandEncoder, mark: Mark) {
        encoder.write_timestamp(&self.set, mark as u32);
    }

    /// Resolves the five timestamps into the readback buffer at the end of the frame's encoder.
    pub(crate) fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(&self.set, 0..MARKS, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, Self::BYTES);
    }

    /// Reads the times of the frame just submitted, waiting for the GPU to finish it.
    pub(crate) fn read(&mut self, device: &wgpu::Device) -> Result<(), RenderError> {
        self.last = None;
        let slice = self.readback.slice(..);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::Wait { submission_index: None, timeout: None })
            .map_err(|error| RenderError::context("waiting for the frame's timestamps", error))?;
        receiver
            .recv()
            .map_err(|error| RenderError::context("waiting for the timestamp map callback", error))?
            .map_err(|error| RenderError::context("mapping the frame's timestamps", error))?;
        let mapped =
            slice.get_mapped_range().map_err(|error| RenderError::context("reading the frame's timestamps", error))?;
        let ticks: Vec<u64> = mapped.as_chunks::<8>().0.iter().map(|word| u64::from_ne_bytes(*word)).collect();
        drop(mapped);
        self.readback.unmap();
        self.last = Some(times(&ticks, self.micros_per_tick));
        Ok(())
    }

    /// The times of the last frame that was timed; `None` before one, and after a frame that reused the scene target.
    pub(crate) fn last(&self) -> Option<PassTimes> {
        self.last
    }
}

impl PassTimes {
    /// The five times in the order of the fields, `total_us` last.
    pub fn micros(&self) -> [f64; 5] {
        [self.shadow_maps_us, self.scene_us, self.present_us, self.interface_us, self.total_us]
    }
}

/// The times between the marks, from their `ticks` of `micros_per_tick` each; a mark before the one it follows (a
/// counter that wrapped) counts as zero. `ticks` has one entry per [`Mark`].
fn times(ticks: &[u64], micros_per_tick: f64) -> PassTimes {
    let between =
        |from: Mark, to: Mark| ticks[to as usize].saturating_sub(ticks[from as usize]) as f64 * micros_per_tick;
    PassTimes {
        shadow_maps_us: between(Mark::Start, Mark::Shadows),
        scene_us: between(Mark::Shadows, Mark::Scene),
        present_us: between(Mark::Scene, Mark::Present),
        interface_us: between(Mark::Present, Mark::Interface),
        total_us: between(Mark::Start, Mark::Interface),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_lasts_between_its_two_marks_and_the_total_spans_them_all() {
        let times = times(&[100, 110, 130, 160, 200], 0.5);
        assert_eq!(
            times,
            PassTimes { shadow_maps_us: 5.0, scene_us: 10.0, present_us: 15.0, interface_us: 20.0, total_us: 50.0 }
        );
    }

    #[test]
    fn a_counter_that_ran_backwards_gives_zero_not_a_huge_time() {
        let times = times(&[100, 90, 130, 160, 200], 1.0);
        assert_eq!(times.shadow_maps_us, 0.0);
        assert_eq!(times.scene_us, 40.0);
    }
}
