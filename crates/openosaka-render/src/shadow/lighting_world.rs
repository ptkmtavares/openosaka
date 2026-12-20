use wgpu::util::DeviceExt;

use super::lighting::{COMMON_SHADER, MASK_FORMAT, TRACE_SHADER};
use super::lighting_geometry::Triangles;
use crate::RenderError;

const LEAF_TRIANGLES: usize = 4;
/// The bytes of a tree without triangles: its node count, zero.
pub(crate) const EMPTY_TREE_BYTES: u64 = 16;

struct Tree {
    buffer: wgpu::Buffer,
}

/// How much a refitted tree's nodes may grow, as the sum of their surface areas against the tree as built, before
/// [`TreeBuilder::update`] builds it again: past that its rays visit too many nodes.
const REFIT_GROWTH: f32 = 2.0;

/// The memory a tree is built in, kept between builds so that the tree rebuilt on every frame allocates nothing once
/// it has grown to the frame's geometry.
#[derive(Default)]
pub(crate) struct TreeBuilder {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
    bytes: Vec<u8>,
    /// The sum of the nodes' surface areas when the tree was built.
    built_area: f32,
}

#[derive(Clone, Copy)]
struct Triangle {
    vertices: [[f32; 4]; 3],
    center: [f32; 3],
    /// The triangle's index in the vertices the tree was built from.
    source: u32,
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

/// Half the surface area of the box from `min` to `max`.
fn half_area(min: [f32; 3], max: [f32; 3]) -> f32 {
    let [x, y, z] = std::array::from_fn(|axis| max[axis] - min[axis]);
    x * y + y * z + z * x
}

fn finite(vertices: &[[f32; 4]; 3]) -> bool {
    vertices.iter().all(|v| v[..3].iter().all(|x| x.is_finite()))
}

impl TreeBuilder {
    /// Lays out the tree of `vertices` (an unindexed triangle list) as the storage words the shader walks: the node
    /// count, two words per node, then three per triangle in leaf order.
    pub(crate) fn build(&mut self, limits: &wgpu::Limits, vertices: &[[f32; 4]]) -> Result<&[u8], RenderError> {
        if !vertices.len().is_multiple_of(3) {
            return Err(RenderError("lighting BVH has incomplete triangles".into()));
        }
        let triangles = &mut self.triangles;
        triangles.clear();
        triangles
            .try_reserve(vertices.len() / 3)
            .map_err(|_| RenderError("lighting BVH triangle allocation failed".into()))?;
        for (source, &vertices) in vertices.as_chunks::<3>().0.iter().enumerate() {
            if !finite(&vertices) {
                return Err(RenderError("lighting BVH has non-finite vertices".into()));
            }
            triangles.push(Triangle {
                center: std::array::from_fn(|axis| {
                    (vertices[0][axis] / 3.0) + (vertices[1][axis] / 3.0) + (vertices[2][axis] / 3.0)
                }),
                vertices,
                source: u32::try_from(source)
                    .map_err(|_| RenderError("lighting BVH triangle index overflow".into()))?,
            });
        }
        self.nodes.clear();
        if !triangles.is_empty() {
            build_nodes(triangles, 0, &mut self.nodes)?;
        }
        self.built_area = self.nodes.iter().map(|node| half_area(node.min, node.max)).sum();
        self.lay_out(limits)
    }

    /// The tree of `vertices` like [`Self::build`], but when they hold as many triangles as the tree last built, in the
    /// same order, the nodes keep their triangles and only their bounds follow the new positions, until they grew
    /// [`REFIT_GROWTH`] times: deforming geometry keeps its triangles from frame to frame.
    pub(crate) fn update(&mut self, limits: &wgpu::Limits, vertices: &[[f32; 4]]) -> Result<&[u8], RenderError> {
        if self.nodes.is_empty() || vertices.len() != self.triangles.len() * 3 || !self.refit(vertices)? {
            return self.build(limits, vertices);
        }
        self.lay_out(limits)
    }

    /// Moves every triangle to its position in `vertices` and refits the nodes' bounds, children before their parent.
    /// Returns whether the refitted tree is still within [`REFIT_GROWTH`].
    fn refit(&mut self, vertices: &[[f32; 4]]) -> Result<bool, RenderError> {
        let sources = vertices.as_chunks::<3>().0;
        for triangle in &mut self.triangles {
            let moved = sources
                .get(triangle.source as usize)
                .ok_or_else(|| RenderError("lighting BVH triangle outside the vertices".into()))?;
            if !finite(moved) {
                return Err(RenderError("lighting BVH has non-finite vertices".into()));
            }
            triangle.vertices = *moved;
        }
        let mut area = 0.0;
        // Preorder: a node's children follow it, the first at the next index and the second at that one's escape.
        for index in (0..self.nodes.len()).rev() {
            let node = &self.nodes[index];
            let (min, max) = if node.count != 0 {
                let start = node.start as usize;
                let mut min = [f32::INFINITY; 3];
                let mut max = [f32::NEG_INFINITY; 3];
                for vertex in self.triangles[start..start + node.count as usize].iter().flat_map(|t| t.vertices) {
                    for axis in 0..3 {
                        min[axis] = min[axis].min(vertex[axis]);
                        max[axis] = max[axis].max(vertex[axis]);
                    }
                }
                (min, max)
            } else {
                let left = &self.nodes[index + 1];
                let right = &self.nodes[left.escape as usize];
                (
                    std::array::from_fn(|axis| left.min[axis].min(right.min[axis])),
                    std::array::from_fn(|axis| left.max[axis].max(right.max[axis])),
                )
            };
            area += half_area(min, max);
            let node = &mut self.nodes[index];
            node.min = min;
            node.max = max;
        }
        Ok(area <= self.built_area * REFIT_GROWTH)
    }

    /// The words of the current nodes and triangles: the node count, two words per node, then three per triangle in
    /// leaf order.
    fn lay_out(&mut self, limits: &wgpu::Limits) -> Result<&[u8], RenderError> {
        let triangles = &self.triangles;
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

    /// Whether the laid-out tree already holds the same triangles, in their input order.
    pub(crate) fn matches(&self, vertices: &[[f32; 4]]) -> bool {
        let (source, rest) = vertices.as_chunks::<3>();
        rest.is_empty()
            && source.len() == self.triangles.len()
            && self.triangles.iter().all(|triangle| source[triangle.source as usize] == triangle.vertices)
    }

    /// The words [`Self::build`] or [`Self::update`] last laid out.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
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
                format!("{COMMON_SHADER}\n{TRACE_SHADER}\n{}", include_str!("lighting_world.wgsl")).into(),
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
        triangles: &Triangles,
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

    /// Builds the rigid tree when `rigid_key` is not the key it was built for. Returns whether it was built.
    pub(crate) fn prepare_rigid(
        &mut self,
        device: &wgpu::Device,
        rigid: &[[f32; 4]],
        rigid_key: u64,
    ) -> Result<bool, RenderError> {
        if self.rigid_key == Some(rigid_key) {
            return Ok(false);
        }
        self.rigid = Tree::build(device, &mut self.builder, rigid)?;
        self.rigid_key = Some(rigid_key);
        self.group = Self::bindings(device, &self.layout, &self.rigid, &self.moving);
        Ok(true)
    }

    /// The rigid tree, for the scene's own traces.
    pub(crate) fn rigid_tree(&self) -> &wgpu::Buffer {
        &self.rigid.buffer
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A laid out node: its box, escape, first triangle and triangle count.
    type Decoded = ([f32; 3], [f32; 3], usize, usize, usize);

    /// The words of a laid out tree: its nodes, then its triangles.
    fn decode(bytes: &[u8]) -> (Vec<Decoded>, Vec<[[f32; 4]; 3]>) {
        let words: Vec<[u32; 4]> = bytes
            .as_chunks::<16>()
            .0
            .iter()
            .map(|row| std::array::from_fn(|i| u32::from_ne_bytes(row[i * 4..i * 4 + 4].try_into().unwrap())))
            .collect();
        let count = words[0][0] as usize;
        let float = |word: u32| f32::from_bits(word);
        let nodes = (0..count)
            .map(|node| {
                let (low, high) = (words[1 + 2 * node], words[2 + 2 * node]);
                (
                    [float(low[0]), float(low[1]), float(low[2])],
                    [float(high[0]), float(high[1]), float(high[2])],
                    low[3] as usize,
                    (high[3] & 0x1fff_ffff) as usize,
                    (high[3] >> 29) as usize,
                )
            })
            .collect();
        let triangles =
            words[1 + 2 * count..].as_chunks::<3>().0.iter().map(|rows| rows.map(|row| row.map(float))).collect();
        (nodes, triangles)
    }

    /// Every triangle of a node's subtree lies in the node's box, and the tree holds each input triangle once.
    fn check(name: &str, bytes: &[u8], vertices: &[[f32; 4]]) {
        let (nodes, triangles) = decode(bytes);
        let mut held: Vec<_> = triangles.iter().map(|t| t.map(|v| v.map(f32::to_bits))).collect();
        let mut expected: Vec<_> = vertices.as_chunks::<3>().0.iter().map(|t| t.map(|v| v.map(f32::to_bits))).collect();
        held.sort_unstable();
        expected.sort_unstable();
        assert_eq!(held, expected, "{name}: the tree holds the input triangles");
        for (index, &(min, max, escape, _, _)) in nodes.iter().enumerate() {
            for &(_, _, _, start, count) in &nodes[index..escape] {
                for vertex in triangles[start..start + count].iter().flatten() {
                    for axis in 0..3 {
                        assert!(
                            min[axis] <= vertex[axis] && vertex[axis] <= max[axis],
                            "{name}: node {index} misses a vertex"
                        );
                    }
                }
            }
        }
    }

    /// A strip of `count` triangles along x, each moved by `offset(i)`.
    fn strip(count: usize, offset: impl Fn(usize) -> [f32; 3]) -> Vec<[f32; 4]> {
        (0..count)
            .flat_map(|i| {
                let [dx, dy, dz] = offset(i);
                let x = i as f32 + dx;
                [[x, dy, dz, 1.0], [x + 1.0, dy, dz, 1.0], [x, 1.0 + dy, dz, 1.0]]
            })
            .collect()
    }

    #[test]
    fn a_refitted_tree_bounds_the_moved_triangles() {
        let limits = wgpu::Limits::default();
        let mut builder = TreeBuilder::default();
        builder.build(&limits, &strip(40, |_| [0.0; 3])).unwrap();
        for (name, moved) in [
            ("a small sway", strip(40, |i| [0.0, (i as f32 * 0.3).sin() * 0.5, 0.0])),
            ("triangles swapping places", strip(40, |i| [if i % 2 == 0 { 3.0 } else { -3.0 }, 0.0, 0.0])),
            ("a fold far past the built bounds", strip(40, |i| [-(i as f32), i as f32 * 2.0, i as f32])),
        ] {
            let bytes = builder.update(&limits, &moved).unwrap().to_vec();
            check(name, &bytes, &moved);
        }
        let other = strip(7, |_| [5.0; 3]);
        check("another triangle count", builder.update(&limits, &other).unwrap(), &other);
    }
}
