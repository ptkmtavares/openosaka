use wgpu::util::DeviceExt;

use super::{
    shaders::{MASK_FORMAT, TRACE_SHADER, common_shader},
    triangles::ComparisonTriangles,
};
use crate::RenderError;

const LEAF_TRIANGLES: usize = 4;
/// The bytes of a tree without triangles: its node count, zero.
pub(crate) const EMPTY_TREE_BYTES: u64 = 16;

struct Tree {
    buffer: wgpu::Buffer,
}

/// Scratch space shared by the lighting comparison's two trees.
#[derive(Default)]
struct TreeBuilder {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
    bytes: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Triangle {
    vertices: [[f32; 4]; 3],
    center: [f32; 3],
}

struct Node {
    min: [f32; 3],
    max: [f32; 3],
    escape: u32,
    start: u32,
    count: u32,
}

fn build_nodes(triangles: &mut [Triangle], start: usize, nodes: &mut Vec<Node>) -> Result<(), RenderError> {
    let index = nodes.len();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut center_min = min;
    let mut center_max = max;
    for triangle in triangles.iter() {
        for axis in 0..3 {
            center_min[axis] = center_min[axis].min(triangle.center[axis]);
            center_max[axis] = center_max[axis].max(triangle.center[axis]);
            for vertex in triangle.vertices {
                min[axis] = min[axis].min(vertex[axis]);
                max[axis] = max[axis].max(vertex[axis]);
            }
        }
    }
    nodes.push(Node { min, max, escape: 0, start: 0, count: 0 });
    if triangles.len() <= LEAF_TRIANGLES {
        nodes[index].start =
            u32::try_from(start).map_err(|_| RenderError("lighting BVH triangle index overflow".into()))?;
        nodes[index].count = triangles.len() as u32;
    } else {
        let axis = (0..3)
            .max_by(|&a, &b| (center_max[a] - center_min[a]).total_cmp(&(center_max[b] - center_min[b])))
            .unwrap_or(0);
        let middle = triangles.len() / 2;
        triangles.select_nth_unstable_by(middle, |a, b| a.center[axis].total_cmp(&b.center[axis]));
        let (left, right) = triangles.split_at_mut(middle);
        build_nodes(left, start, nodes)?;
        build_nodes(right, start + middle, nodes)?;
    }
    nodes[index].escape =
        u32::try_from(nodes.len()).map_err(|_| RenderError("lighting BVH node index overflow".into()))?;
    Ok(())
}

fn finite(vertices: &[[f32; 4]; 3]) -> bool {
    vertices.iter().all(|v| v[..3].iter().all(|x| x.is_finite()))
}

impl TreeBuilder {
    /// Lays out the tree of `vertices` (an unindexed triangle list) as the storage words the shader walks: the node
    /// count, two words per node, then three per triangle in leaf order.
    fn build(&mut self, limits: &wgpu::Limits, vertices: &[[f32; 4]]) -> Result<&[u8], RenderError> {
        if !vertices.len().is_multiple_of(3) {
            return Err(RenderError("lighting BVH has incomplete triangles".into()));
        }
        let triangles = &mut self.triangles;
        triangles.clear();
        triangles
            .try_reserve(vertices.len() / 3)
            .map_err(|_| RenderError("lighting BVH triangle allocation failed".into()))?;
        for &vertices in vertices.as_chunks::<3>().0 {
            if !finite(&vertices) {
                return Err(RenderError("lighting BVH has non-finite vertices".into()));
            }
            triangles.push(Triangle {
                center: std::array::from_fn(|axis| {
                    (vertices[0][axis] / 3.0) + (vertices[1][axis] / 3.0) + (vertices[2][axis] / 3.0)
                }),
                vertices,
            });
        }
        self.nodes.clear();
        if !triangles.is_empty() {
            build_nodes(triangles, 0, &mut self.nodes)?;
        }
        let node_count =
            u32::try_from(self.nodes.len()).map_err(|_| RenderError("lighting BVH node count overflow".into()))?;
        let size = 16_usize
            .checked_add(
                self.nodes.len().checked_mul(32).ok_or_else(|| RenderError("lighting BVH size overflow".into()))?,
            )
            .and_then(|n| triangles.len().checked_mul(48).and_then(|t| n.checked_add(t)))
            .ok_or_else(|| RenderError("lighting BVH size overflow".into()))?;
        if size as u64 > limits.max_buffer_size || size as u64 > limits.max_storage_buffer_binding_size {
            return Err(RenderError(format!("lighting BVH requires {size} bytes, exceeding device storage limits")));
        }
        let bytes = &mut self.bytes;
        bytes.clear();
        bytes.try_reserve(size).map_err(|_| RenderError("lighting BVH allocation failed".into()))?;
        let mut word = |values: [f32; 4]| bytes.extend_from_slice(values.map(f32::to_ne_bytes).as_flattened());
        word([f32::from_bits(node_count), 0.0, 0.0, 0.0]);
        for node in &self.nodes {
            word([node.min[0], node.min[1], node.min[2], f32::from_bits(node.escape)]);
            word([node.max[0], node.max[1], node.max[2], f32::from_bits(node.start | (node.count << 29))]);
        }
        for triangle in triangles.iter() {
            for vertex in triangle.vertices {
                word(vertex);
            }
        }
        Ok(&self.bytes)
    }
}

impl Tree {
    fn build(device: &wgpu::Device, builder: &mut TreeBuilder, vertices: &[[f32; 4]]) -> Result<Self, RenderError> {
        let contents = builder.build(&device.limits(), vertices)?;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("world lighting BVH"),
            contents,
            usage: wgpu::BufferUsages::STORAGE,
        });
        Ok(Self { buffer })
    }
}

pub(crate) struct World {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    reference_pipeline: wgpu::RenderPipeline,
    rigid: Tree,
    /// The deforming geometry, in the lighting comparison.
    moving: Tree,
    group: wgpu::BindGroup,
    rigid_key: Option<u64>,
    builder: TreeBuilder,
}

impl World {
    pub(crate) fn new(device: &wgpu::Device, common: &wgpu::BindGroupLayout) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world lighting BVH layout"),
            entries: &std::array::from_fn::<_, 2, _>(|i| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("world lighting shader"),
            source: wgpu::ShaderSource::Wgsl(
                format!("{}\n{TRACE_SHADER}\n{}", common_shader(), include_str!("world.wgsl")).into(),
            ),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world lighting pipeline layout"),
            bind_group_layouts: &[Some(common), Some(&layout)],
            immediate_size: 0,
        });
        let make_pipeline = |entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("world lighting mask"),
                layout: Some(&pipeline_layout),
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
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: MASK_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline("world_mask");
        let reference_pipeline = make_pipeline("world_reference");
        let empty = || Tree {
            buffer: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("empty world lighting BVH"),
                contents: &[0; EMPTY_TREE_BYTES as usize],
                usage: wgpu::BufferUsages::STORAGE,
            }),
        };
        let rigid = empty();
        let moving = empty();
        let group = Self::bindings(device, &layout, &rigid, &moving);
        Self {
            layout,
            pipeline,
            reference_pipeline,
            rigid,
            moving,
            group,
            rigid_key: None,
            builder: TreeBuilder::default(),
        }
    }

    fn bindings(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, rigid: &Tree, moving: &Tree) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world lighting BVHs"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: rigid.buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: moving.buffer.as_entire_binding() },
            ],
        })
    }

    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        triangles: &ComparisonTriangles,
        rigid_key: u64,
    ) -> Result<(), RenderError> {
        let rigid = if self.rigid_key != Some(rigid_key) {
            Some(Tree::build(device, &mut self.builder, &triangles.rigid)?)
        } else {
            None
        };
        let moving = Tree::build(device, &mut self.builder, &triangles.moving)?;
        if let Some(rigid) = rigid {
            self.rigid = rigid;
            self.rigid_key = Some(rigid_key);
        }
        self.moving = moving;
        self.group = Self::bindings(device, &self.layout, &self.rigid, &self.moving);
        Ok(())
    }

    pub(crate) fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    pub(crate) fn group(&self) -> &wgpu::BindGroup {
        &self.group
    }

    pub(crate) fn storage_bytes(&self) -> u64 {
        self.rigid.buffer.size() + self.moving.buffer.size()
    }

    pub(crate) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        input: &wgpu::BindGroup,
        output: &wgpu::TextureView,
        reference: bool,
    ) {
        let colors = [Some(wgpu::RenderPassColorAttachment {
            view: output,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("world visibility mask"),
            color_attachments: &colors,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(if reference { &self.reference_pipeline } else { &self.pipeline });
        pass.set_bind_group(0, input, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
