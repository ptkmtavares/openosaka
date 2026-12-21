use crate::RenderError;

/// The rigid casters as a vertex buffer, rewritten only when the rigid triangles change.
pub(crate) struct RigidMesh {
    pub(crate) buffer: wgpu::Buffer,
    pub(crate) vertices: u32,
    pub(crate) key: u64,
}

impl RigidMesh {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self { buffer: vertex_buffer(device, wgpu::BufferUsages::VERTEX), vertices: 0, key: 0 }
    }

    /// Writes the rigid triangles when `key` is not the key they were written for.
    pub(crate) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rigid: &[[f32; 4]],
        key: u64,
    ) -> Result<(), RenderError> {
        if self.key == key && self.vertices != 0 {
            return Ok(());
        }
        self.vertices = write_vertices(device, queue, &mut self.buffer, rigid)?.0;
        self.key = key;
        Ok(())
    }
}

/// A buffer for shadow vertices, made again larger by [`write_vertices`].
pub(crate) fn vertex_buffer(device: &wgpu::Device, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("shadow geometry"),
        size: 16,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Writes `vertices` at the start of `buffer`, made again larger when they do not fit. Returns their count and whether
/// the buffer was made again. The vertices go through the queue's own staging copy, with no copy of ours.
pub(crate) fn write_vertices(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    buffer: &mut wgpu::Buffer,
    vertices: &[[f32; 4]],
) -> Result<(u32, bool), RenderError> {
    let count = u32::try_from(vertices.len()).map_err(|_| RenderError("too many shadow vertices".into()))?;
    let size = u64::from(count) * 16;
    let limits = device.limits();
    let usage = buffer.usage();
    let limit = if usage.contains(wgpu::BufferUsages::STORAGE) {
        limits.max_buffer_size.min(limits.max_storage_buffer_binding_size)
    } else {
        limits.max_buffer_size
    };
    if size > limit {
        return Err(RenderError("shadow geometry exceeds device buffer limits".into()));
    }
    let remade = size > buffer.size();
    if remade {
        *buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow geometry"),
            size: size.next_power_of_two().min(limit),
            usage,
            mapped_at_creation: false,
        });
    }
    if let Some(len) = wgpu::BufferSize::new(size)
        && let Some(mut view) = queue.write_buffer_with(buffer, 0, len)
    {
        for (index, vertex) in vertices.iter().enumerate() {
            let words = vertex.map(f32::to_ne_bytes);
            view.slice(index * 16..index * 16 + 16).copy_from_slice(words.as_flattened());
        }
    }
    Ok((count, remade))
}
