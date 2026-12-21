use super::triangles::ComparisonTriangles;
use crate::{
    RenderError,
    shadow::mesh::{vertex_buffer, write_vertices},
};

/// The lighting comparison's casters as storage and vertex buffers: the rigid triangles, rewritten only when they
/// change, and the deforming ones, rewritten on every frame.
pub(crate) struct MeshBuffers {
    pub(crate) rigid: wgpu::Buffer,
    pub(crate) rigid_vertices: u32,
    pub(crate) moving: wgpu::Buffer,
    pub(crate) moving_vertices: u32,
    pub(crate) rigid_key: u64,
}

pub(crate) fn vec4_bytes(values: &[[f32; 4]]) -> Vec<u8> {
    values.iter().flatten().flat_map(|&lane| lane.to_ne_bytes()).collect()
}

impl MeshBuffers {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE;
        Self {
            rigid: vertex_buffer(device, usage),
            moving: vertex_buffer(device, usage),
            rigid_vertices: 0,
            moving_vertices: 0,
            rigid_key: 0,
        }
    }

    /// Writes the rigid triangles when they changed and the deforming ones always.
    pub(crate) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        triangles: &ComparisonTriangles,
        rigid_key: u64,
        rigid_changed: bool,
    ) -> Result<(), RenderError> {
        if rigid_changed || self.rigid_key != rigid_key {
            self.rigid_vertices = write_vertices(device, queue, &mut self.rigid, &triangles.rigid)?.0;
            self.rigid_key = rigid_key;
        }
        self.moving_vertices = write_vertices(device, queue, &mut self.moving, &triangles.moving)?.0;
        Ok(())
    }
}
