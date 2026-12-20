use super::lighting_geometry::Triangles;
use crate::RenderError;

/// The pure functions the shadow shaders share, then the lighting comparison's bindings and screen-space helpers.
pub(crate) const COMMON_SHADER: &str =
    concat!(include_str!("lighting_math.wgsl"), "\n", include_str!("lighting_common.wgsl"));
/// The ray tests against the trees, for shaders that define `tree_word`.
pub(crate) const TRACE_SHADER: &str = include_str!("lighting_trace.wgsl");
pub(crate) const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The casters as vertex and storage buffers: the rigid triangles, rewritten only when they change, and, in the
/// lighting comparison, the deforming ones.
pub(crate) struct MeshBuffers {
    pub(crate) rigid: wgpu::Buffer,
    pub(crate) rigid_vertices: u32,
    pub(crate) moving: wgpu::Buffer,
    pub(crate) moving_vertices: u32,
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
            rigid_vertices: 0,
            moving_vertices: 0,
            rigid_key: 0,
            bytes: Vec::new(),
        }
    }

    /// Writes the rigid triangles when `rigid_key` is not the key they were written for. Returns whether the buffer
    /// was made again, which drops what bound the old one.
    pub(crate) fn update_rigid(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rigid: &[[f32; 4]],
        rigid_key: u64,
    ) -> Result<bool, RenderError> {
        if self.rigid_key == rigid_key && self.rigid_vertices != 0 {
            return Ok(false);
        }
        let (count, remade) = write_vertices(device, queue, &mut self.rigid, rigid, &mut self.bytes)?;
        self.rigid_vertices = count;
        self.rigid_key = rigid_key;
        Ok(remade)
    }

    /// Writes the rigid triangles when they changed and the deforming ones always: the lighting comparison's one-off
    /// frame.
    pub(crate) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        triangles: &Triangles,
        rigid_key: u64,
        rigid_changed: bool,
    ) -> Result<(), RenderError> {
        if rigid_changed || self.rigid_key != rigid_key {
            self.rigid_vertices = write_vertices(device, queue, &mut self.rigid, &triangles.rigid, &mut self.bytes)?.0;
            self.rigid_key = rigid_key;
        }
        self.moving_vertices = write_vertices(device, queue, &mut self.moving, &triangles.moving, &mut self.bytes)?.0;
        Ok(())
    }
}

/// Writes `vertices` at the start of `buffer`, made again larger when they do not fit. Returns their count and whether
/// the buffer was made again.
fn write_vertices(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut wgpu::Buffer,
    vertices: &[[f32; 4]],
    bytes: &mut Vec<u8>,
) -> Result<(u32, bool), RenderError> {
    let count = u32::try_from(vertices.len()).map_err(|_| RenderError("too many shadow vertices".into()))?;
    let size = u64::from(count) * 16;
    let limits = device.limits();
    if size > limits.max_buffer_size || size > limits.max_storage_buffer_binding_size {
        return Err(RenderError("shadow geometry exceeds device buffer limits".into()));
    }
    let remade = size > buffer.size();
    if remade {
        *buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow geometry"),
            size: size.next_power_of_two().min(limits.max_buffer_size).min(limits.max_storage_buffer_binding_size),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
    }
    if size != 0 {
        bytes.clear();
        bytes.extend(vertices.iter().flatten().flat_map(|&lane| lane.to_ne_bytes()));
        queue.write_buffer(buffer, 0, bytes);
    }
    Ok((count, remade))
}
