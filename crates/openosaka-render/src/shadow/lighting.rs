use super::lighting_geometry::Triangles;
use crate::RenderError;

pub(crate) const COMMON_SHADER: &str = include_str!("lighting_common.wgsl");
pub(crate) const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub(crate) struct MeshBuffers {
    pub(crate) rigid: wgpu::Buffer,
    pub(crate) rigid_vertices: u32,
    pub(crate) moving: wgpu::Buffer,
    pub(crate) moving_vertices: u32,
    pub(crate) moved: wgpu::Buffer,
    pub(crate) moved_vertices: u32,
    pub(crate) rigid_key: u64,
    bytes: Vec<u8>,
}

pub(crate) fn vec4_bytes(values: &[[f32; 4]]) -> Vec<u8> {
    values.iter().flatten().flat_map(|&lane| lane.to_ne_bytes()).collect()
}

impl MeshBuffers {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let buffer = || {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("shadow geometry"),
                size: 16,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            rigid: buffer(),
            moving: buffer(),
            moved: buffer(),
            rigid_vertices: 0,
            moving_vertices: 0,
            moved_vertices: 0,
            rigid_key: 0,
            bytes: Vec::new(),
        }
    }

    pub(crate) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        triangles: &Triangles,
        rigid_key: u64,
        rigid_changed: bool,
    ) -> Result<(), RenderError> {
        let update =
            |buffer: &mut wgpu::Buffer, vertices: &[[f32; 4]], bytes: &mut Vec<u8>| -> Result<u32, RenderError> {
                let count =
                    u32::try_from(vertices.len()).map_err(|_| RenderError("too many shadow vertices".into()))?;
                let size = u64::from(count) * 16;
                if size > device.limits().max_buffer_size || size > device.limits().max_storage_buffer_binding_size {
                    return Err(RenderError("shadow geometry exceeds device buffer limits".into()));
                }
                if size > buffer.size() {
                    *buffer = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("shadow geometry"),
                        size: size
                            .next_power_of_two()
                            .min(device.limits().max_buffer_size)
                            .min(device.limits().max_storage_buffer_binding_size),
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                }
                if size != 0 {
                    bytes.clear();
                    bytes.extend(vertices.iter().flatten().flat_map(|&lane| lane.to_ne_bytes()));
                    queue.write_buffer(buffer, 0, bytes);
                }
                Ok(count)
            };
        if rigid_changed || self.rigid_key != rigid_key {
            self.rigid_vertices = update(&mut self.rigid, &triangles.rigid, &mut self.bytes)?;
            self.rigid_key = rigid_key;
        }
        self.moving_vertices = update(&mut self.moving, &triangles.moving, &mut self.bytes)?;
        self.moved_vertices = update(&mut self.moved, &triangles.moved, &mut self.bytes)?;
        Ok(())
    }
}
