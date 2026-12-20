use wgpu::util::DeviceExt;

use super::{
    lighting::{COMMON_SHADER, MASK_FORMAT, MeshBuffers, TRACE_SHADER},
    lighting_deforming::DeformingMap,
    lighting_spheres::MAX_SPHERES,
};
use crate::RenderError;

/// Room units per texel edge: soft like the source's per-vertex lighting, and few enough texels to bake at once.
const TEXEL_SIZE: f32 = 4.0;
/// Bounds one triangle's grid, so a single huge triangle cannot claim the whole store.
const MAX_EDGE_TEXELS: u32 = 256;
/// Invocations per bake workgroup.
const BAKE_GROUP: u32 = 64;
/// The occluder uniform's vec4 words: the sphere count and bounds, the spheres, and the deforming map's view.
const OCCLUDER_WORDS: usize = 2 + MAX_SPHERES + 5;

/// The hybrid candidate: rigid visibility baked into texel grids on the rigid triangles when the rigid geometry or the
/// main light changes, then only read on every frame. Deforming geometry casts through a map fitted to it on every
/// frame, and occludes its surroundings as analytic spheres.
pub(crate) struct Cache {
    layout: wgpu::BindGroupLayout,
    bake_pipeline: wgpu::ComputePipeline,
    lookup_pipeline: wgpu::RenderPipeline,
    spheres: wgpu::Buffer,
    deforming: DeformingMap,
    store: Option<Store>,
    group: Option<wgpu::BindGroup>,
}

struct Store {
    /// The rigid geometry and main light the nodes were baked for.
    key: Key,
    /// Whether the bake finished on the GPU.
    committed: bool,
    table: wgpu::Buffer,
    owners: wgpu::Buffer,
    nodes: wgpu::Buffer,
    node_count: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    rigid: u64,
    light: [u32; 4],
}

/// What a frame does with the baked nodes.
#[derive(Clone, Copy)]
pub(crate) struct Bake {
    /// The nodes are baked on this frame: on the first one, or after the rigid geometry or the main light changed.
    pub(crate) now: bool,
    /// Baked grid nodes, each holding both sides of its triangle.
    pub(crate) nodes: u32,
}

impl Cache {
    pub(crate) fn new(
        device: &wgpu::Device,
        common: &wgpu::BindGroupLayout,
        world: &wgpu::BindGroupLayout,
        raster: &wgpu::BindGroupLayout,
    ) -> Self {
        let visibility = wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
        let storage = |binding, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hybrid lighting nodes layout"),
            entries: &[
                storage(0, true),
                storage(1, true),
                storage(2, true),
                storage(3, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hybrid lighting shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{COMMON_SHADER}\n{TRACE_SHADER}\n{}\n{}",
                    include_str!("lighting_world.wgsl"),
                    include_str!("lighting_cache.wgsl")
                )
                .into(),
            ),
        });
        let bake_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hybrid lighting bake layout"),
            bind_group_layouts: &[Some(common), Some(world), Some(&layout)],
            immediate_size: 0,
        });
        let bake_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("hybrid lighting bake"),
            layout: Some(&bake_layout),
            module: &shader,
            entry_point: Some("bake"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let lookup_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hybrid lighting lookup layout"),
            bind_group_layouts: &[Some(common), Some(world), Some(&layout), Some(raster)],
            immediate_size: 0,
        });
        let lookup_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hybrid lighting mask"),
            layout: Some(&lookup_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("hybrid"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: MASK_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            bake_pipeline,
            lookup_pipeline,
            spheres: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("hybrid lighting occluders"),
                size: 16 * OCCLUDER_WORDS as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            deforming: DeformingMap::new(device),
            layout,
            store: None,
            group: None,
        }
    }

    /// Keeps the baked nodes while the rigid geometry and main light are the ones they were baked for, else lays out
    /// new ones to bake for `rigid` (the triangles `mesh.rigid` holds, in order). With `regroup` the bind group is made
    /// again even when the nodes are kept, for a `mesh` whose buffers were made again.
    pub(crate) fn prepare_nodes(
        &mut self,
        device: &wgpu::Device,
        rigid: &[[f32; 4]],
        mesh: &MeshBuffers,
        light: [f32; 4],
        regroup: bool,
    ) -> Result<Bake, RenderError> {
        let key = Key { rigid: mesh.rigid_key, light: light.map(f32::to_bits) };
        let now = !self.store.as_ref().is_some_and(|store| store.committed && store.key == key);
        if now {
            self.store = Some(Store::new(device, rigid, key)?);
        }
        let Some(store) = &self.store else { return Err(RenderError("the lighting node store is missing".into())) };
        if now || regroup || self.group.is_none() {
            self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("hybrid lighting nodes"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: store.table.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: mesh.rigid.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: store.owners.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: store.nodes.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: self.spheres.as_entire_binding() },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(self.deforming.map()),
                    },
                ],
            }));
        }
        Ok(Bake { now, nodes: store.node_count })
    }

    /// [`Self::prepare_nodes`], then this frame's deforming `spheres` and map: the lighting comparison's lookup.
    #[expect(clippy::too_many_arguments, reason = "the shared cache prepares rigid and deforming inputs together")]
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rigid: &[[f32; 4]],
        mesh: &MeshBuffers,
        light: [f32; 4],
        spheres: &[[f32; 4]],
        reuse_group: bool,
    ) -> Result<Bake, RenderError> {
        let bake = self.prepare_nodes(device, rigid, mesh, light, !reuse_group)?;
        let spheres = &spheres[..spheres.len().min(MAX_SPHERES)];
        let around = bounds(spheres);
        let view = self.deforming.prepare(queue, light, around);
        let mut words = [[0.0; 4]; OCCLUDER_WORDS];
        words[0][0] = f32::from_bits(spheres.len() as u32);
        words[1] = around;
        words[2..2 + spheres.len()].copy_from_slice(spheres);
        words[2 + MAX_SPHERES..6 + MAX_SPHERES].copy_from_slice(&view.rows);
        words[6 + MAX_SPHERES] = view.params;
        let bytes = words.map(|row| row.map(f32::to_ne_bytes));
        queue.write_buffer(&self.spheres, 0, bytes.as_flattened().as_flattened());
        Ok(bake)
    }

    /// The node table and the baked nodes, for the scene's own lookup; `None` before the first [`Self::prepare_nodes`].
    pub(crate) fn node_buffers(&self) -> Option<(&wgpu::Buffer, &wgpu::Buffer)> {
        self.store.as_ref().map(|store| (&store.table, &store.nodes))
    }

    /// Bakes every node; a frame calls it only when [`Self::prepare`] reported a bake.
    pub(crate) fn encode_bake(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        common: &wgpu::BindGroup,
        world: &wgpu::BindGroup,
    ) {
        let (Some(group), Some(store)) = (&self.group, &self.store) else { return };
        let groups = store.node_count.div_ceil(BAKE_GROUP);
        if groups == 0 {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("hybrid lighting bake"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.bake_pipeline);
        pass.set_bind_group(0, common, &[]);
        pass.set_bind_group(1, world, &[]);
        pass.set_bind_group(2, group, &[]);
        let width = groups.min(u16::MAX.into());
        pass.dispatch_workgroups(width, groups.div_ceil(width), 1);
    }

    /// Draws this frame's deforming map, then the visibility mask.
    pub(crate) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mesh: &MeshBuffers,
        common: &wgpu::BindGroup,
        world: &wgpu::BindGroup,
        raster: &wgpu::BindGroup,
        output: &wgpu::TextureView,
    ) {
        let Some(group) = &self.group else { return };
        self.deforming.encode(encoder, mesh);
        let colors = [Some(wgpu::RenderPassColorAttachment {
            view: output,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
        })];
        // Unlabelled: wgpu copies a pass label into a new string every frame.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &colors,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.lookup_pipeline);
        pass.set_bind_group(0, common, &[]);
        pass.set_bind_group(1, world, &[]);
        pass.set_bind_group(2, group, &[]);
        pass.set_bind_group(3, raster, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Keeps the baked nodes for the next frames once this one finished on the GPU.
    pub(crate) fn commit(&mut self) {
        if let Some(store) = &mut self.store {
            store.committed = true;
        }
    }

    /// Forgets the nodes after a frame that may not have finished on the GPU.
    pub(crate) fn invalidate(&mut self) {
        self.store = None;
    }

    pub(crate) fn bytes(&self) -> u64 {
        DeformingMap::bytes()
            + self.store.as_ref().map_or(0, |store| store.table.size() + store.owners.size() + store.nodes.size())
    }
}

/// A sphere around `spheres`: centred on their mean centre, reaching the farthest one.
pub(crate) fn bounds(spheres: &[[f32; 4]]) -> [f32; 4] {
    if spheres.is_empty() {
        return [0.0; 4];
    }
    let count = spheres.len() as f32;
    let centre: [f32; 3] = std::array::from_fn(|axis| spheres.iter().map(|sphere| sphere[axis]).sum::<f32>() / count);
    let reach = spheres
        .iter()
        .map(|sphere| {
            let offset: [f32; 3] = std::array::from_fn(|axis| sphere[axis] - centre[axis]);
            (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt() + sphere[3]
        })
        .fold(0.0, f32::max);
    [centre[0], centre[1], centre[2], reach]
}

/// A triangle's node grid: `texels` along the edges leaving `corner`, towards the next and the previous corner, with
/// one node more than texels along each.
struct Grid {
    corner: u32,
    texels: [u32; 2],
    face: [f32; 3],
}

impl Grid {
    /// Spans the grid from the corner with the widest angle, which wastes the fewest nodes past the far edge, and
    /// coarsens it where a sliver would still need more than about four times the texels its area covers.
    fn of(corners: &[[f32; 4]; 3]) -> Self {
        let edge = |from: usize, to: usize| -> [f32; 3] {
            std::array::from_fn(|axis| corners[to % 3][axis] - corners[from % 3][axis])
        };
        let length = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let cross = |u: [f32; 3], v: [f32; 3]| {
            [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
        };
        let normal = cross(edge(0, 1), edge(0, 2));
        let twice_area = length(normal);
        if twice_area == 0.0 {
            // A degenerate triangle covers no pixel; it keeps its place in the rigid set's numbering with the fewest
            // nodes.
            return Self { corner: 0, texels: [1, 1], face: [0.0, 1.0, 0.0] };
        }
        let sine = |corner: usize| {
            let lengths = length(edge(corner, corner + 1)) * length(edge(corner, corner + 2));
            if lengths > 0.0 { twice_area / lengths } else { 0.0 }
        };
        let corner = (0..3).max_by(|&a, &b| sine(a).total_cmp(&sine(b))).unwrap_or(0);
        let mut spans = [length(edge(corner, corner + 1)) / TEXEL_SIZE, length(edge(corner, corner + 2)) / TEXEL_SIZE];
        let budget = 2.0 * twice_area / (TEXEL_SIZE * TEXEL_SIZE) + spans[0] + spans[1] + 1.0;
        if spans[0] * spans[1] > budget {
            let scale = (budget / (spans[0] * spans[1])).sqrt();
            spans = spans.map(|span| span * scale);
        }
        let face = if twice_area > 0.0 { normal.map(|axis| axis / twice_area) } else { [0.0, 1.0, 0.0] };
        Self {
            corner: corner as u32,
            texels: spans.map(|span| span.ceil().clamp(1.0, MAX_EDGE_TEXELS as f32) as u32),
            face,
        }
    }

    fn nodes(&self) -> u64 {
        u64::from(self.texels[0] + 1) * u64::from(self.texels[1] + 1)
    }
}

impl Store {
    fn new(device: &wgpu::Device, rigid: &[[f32; 4]], key: Key) -> Result<Self, RenderError> {
        let overflow = || RenderError("the lighting node store exceeds the adapter's storage limits".into());
        let triangles = rigid.as_chunks::<3>().0;
        let mut table = Vec::with_capacity(triangles.len() * 8);
        let mut owners = Vec::new();
        for (triangle, corners) in triangles.iter().enumerate() {
            let grid = Grid::of(corners);
            let first = u32::try_from(owners.len()).map_err(|_| overflow())?;
            let owner = u32::try_from(triangle).map_err(|_| overflow())?;
            let nodes = usize::try_from(grid.nodes()).map_err(|_| overflow())?;
            owners.try_reserve(nodes).map_err(|_| overflow())?;
            owners.resize(owners.len() + nodes, owner);
            table.extend([first, grid.texels[0], grid.texels[1], grid.corner]);
            table.extend(grid.face.map(f32::to_bits));
            table.push(0);
        }
        let node_count = u32::try_from(owners.len()).map_err(|_| overflow())?;
        let node_bytes = (u64::from(node_count) * 8).max(16);
        let limits = device.limits();
        if node_bytes > limits.max_buffer_size || node_bytes > limits.max_storage_buffer_binding_size {
            return Err(overflow());
        }
        let words = |values: &[u32]| -> Vec<u8> {
            if values.is_empty() { vec![0; 16] } else { values.iter().flat_map(|word| word.to_ne_bytes()).collect() }
        };
        let init = |label, values: &[u32]| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: &words(values),
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        Ok(Self {
            key,
            committed: false,
            table: init("hybrid lighting node table", &table),
            owners: init("hybrid lighting node owners", &owners),
            nodes: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("hybrid lighting nodes"),
                size: node_bytes,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            node_count,
        })
    }
}
