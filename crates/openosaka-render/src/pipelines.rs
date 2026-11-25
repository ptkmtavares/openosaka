use std::num::NonZeroU64;

use wgpu::util::DeviceExt;

use openosaka_content::{VertexLayout, vertex_layout};
use openosaka_scene::scene::{PreparedDraw, ShaderFamily};

use crate::constants::{DRAW_BLOCK_BYTES, FRAME_BLOCK_BYTES, MAX_LIGHTS, PALETTE_BINDING_ROWS, PALETTE_BYTES};

/// Bind layout of the source scene draws (group 0): the draw's block at a dynamic offset, one texture, one sampler.
pub(crate) fn scene_bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("source scene bindings"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(DRAW_BLOCK_BYTES),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// Bind layout of the per-frame constants (group 1): the frame constants and lights, and a window of the frame's bone
/// palettes at a dynamic offset (a draw whose palette lies outside the bound window rebinds it). Uniform bindings
/// only (no storage buffer, the GLES 3.0 baseline has none).
pub(crate) fn frame_bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let uniform = |binding, size, has_dynamic_offset| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset,
            min_binding_size: NonZeroU64::new(size),
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("source frame bindings"),
        entries: &[uniform(0, FRAME_BLOCK_BYTES, false), uniform(1, PALETTE_BYTES, true)],
    })
}

/// The shader's `vec4<i32>` content rectangle, then an `f32` brightness and padding to 16-byte alignment.
const PRESENT_BYTES: usize = std::mem::size_of::<[u32; 8]>();

/// Bind layout of the presentation pass: the scene target, the content rectangle and the sampler that stretches the target
/// over it ([`PresentKind::Resample`]).
pub(crate) fn present_bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("source-image presentation binding"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(PRESENT_BYTES as u64),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// The linear sampler clamped to the edge, of the presentation pass and of the menu's textures: a rectangle's border
/// pixels never read past the target, and a menu quad scaled past 1:1 never blends its border with the other side of its
/// atlas (a digit would pick up the panel's top row). The scene's and the shop's textures tile or scroll past 0..1, so
/// they keep `Repeat`. At 1:1 both read the same texels.
pub(crate) fn create_clamp_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("linear clamp sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

/// Binds the source image, destination rectangle and brightness for a presentation pass.
pub(crate) fn create_present_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    source: &wgpu::TextureView,
    rect: (u32, u32, u32, u32),
    brightness_percent: u16,
) -> wgpu::BindGroup {
    let (x, y, width, height) = rect;
    // No coordinate reaches a signed word's limit: the rectangle fits inside a GPU texture.
    let words = [x, y, width, height].map(|value| i32::try_from(value).unwrap_or(i32::MAX));
    let mut bytes = [0u8; PRESENT_BYTES];
    for (slot, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        slot.copy_from_slice(&word.to_ne_bytes());
    }
    let gain = f32::from(brightness_percent) / f32::from(openosaka_config::DEFAULT_BRIGHTNESS_PERCENT);
    bytes[16..20].copy_from_slice(&gain.to_ne_bytes());
    let rectangle = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("presentation rectangle and brightness"),
        contents: &bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("source image presented to the target"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
            wgpu::BindGroupEntry { binding: 1, resource: rectangle.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

/// The scene pipelines: pipeline layout and `scene.wgsl` are created here from `scene_layout` (group 0, per draw) and
/// `frame_layout` (group 1, per frame).
pub(crate) fn create_scene_pipelines(
    device: &wgpu::Device,
    depth_format: wgpu::TextureFormat,
    scene_layout: &wgpu::BindGroupLayout,
    frame_layout: &wgpu::BindGroupLayout,
    mip_bias_milli: i32,
) -> Vec<wgpu::RenderPipeline> {
    let layouts = [Some(scene_layout), Some(frame_layout)];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("source scene pipeline layout"),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    // The array sizes of the shader are the Rust constants that size the buffers: substituted, never copied. A scene
    // sampled with a mip bias reads `textureSampleBias`; without one it keeps the plain `textureSample`.
    let sample = if mip_bias_milli == 0 {
        "textureSample(source_texture, source_sampler, input.uv)".to_owned()
    } else {
        format!(
            "textureSampleBias(source_texture, source_sampler, input.uv, {:.3})",
            f64::from(mip_bias_milli) / 1000.0
        )
    };
    let source = include_str!("shaders/scene.wgsl")
        .replace("__MAX_LIGHTS__", &MAX_LIGHTS.to_string())
        .replace("__PALETTE_BINDING_ROWS__", &PALETTE_BINDING_ROWS.to_string())
        .replace("__SAMPLE_SOURCE__", &sample);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("five measured source vertex programs"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let shader = &shader;
    let layout = &layout;
    // Qualified -03 source: the copied 00465a93-00465ac3 initializer sets
    // RS27=1/RS19=5/RS20=6, and all 122 source-cache observations agree.
    // This fixed blend contract is for the selected slice, not every game variant.
    let mut pipelines = Vec::with_capacity(PIPELINES_PER_TOPOLOGY * 2);
    // Source models are strips; content (mod) models may be triangle lists: each topology gets the full set.
    for list in [false, true] {
        // CONFIRMED source pass table at 0x4715f0: primary draws set RS14=1,
        // secondary draws set RS14=0; PreparedDraw.depth_write selects the variant.
        // RS23=4 is LESS_EQUAL across the slice, with RS22=1 (no culling).
        for (family, narrow) in [
            (ShaderFamily::Room, false),
            (ShaderFamily::Static, false),
            (ShaderFamily::Skin4, false),
            (ShaderFamily::Skin3, false),
            (ShaderFamily::Dynamic, false),
            (ShaderFamily::Skin2, false),
            (ShaderFamily::OverlayStatic, false),
            (ShaderFamily::OverlayRoom, false),
            (ShaderFamily::OverlayFlat, false),
            (ShaderFamily::Dynamic, true),
        ] {
            for depth_write in [false, true] {
                let entry_point = match family {
                    ShaderFamily::Room => "vs_room",
                    ShaderFamily::Static => "vs_static",
                    ShaderFamily::Skin4 => "vs_skin4",
                    ShaderFamily::Skin3 => "vs_skin3",
                    ShaderFamily::Skin2 => "vs_skin2",
                    ShaderFamily::Dynamic => "vs_dynamic",
                    ShaderFamily::OverlayStatic => "vs_overlay_static",
                    ShaderFamily::OverlayRoom => "vs_overlay_room",
                    ShaderFamily::OverlayFlat => "vs_overlay_flat",
                };
                let (stride, attributes) = vertex_layout_for(family, narrow);
                let buffers = [Some(wgpu::VertexBufferLayout {
                    array_stride: stride as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes,
                })];
                let color_targets = [Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::SrcAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })];
                pipelines.push(device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(match family {
                        ShaderFamily::Room => {
                            if depth_write {
                                "room depth-write"
                            } else {
                                "room depth-read"
                            }
                        }
                        ShaderFamily::Static => {
                            if depth_write {
                                "static depth-write"
                            } else {
                                "static depth-read"
                            }
                        }
                        ShaderFamily::Skin4 => {
                            if depth_write {
                                "skin4 depth-write"
                            } else {
                                "skin4 depth-read"
                            }
                        }
                        ShaderFamily::Skin3 => {
                            if depth_write {
                                "skin3 depth-write"
                            } else {
                                "skin3 depth-read"
                            }
                        }
                        ShaderFamily::Skin2 => {
                            if depth_write {
                                "skin2 depth-write"
                            } else {
                                "skin2 depth-read"
                            }
                        }
                        ShaderFamily::Dynamic => match (narrow, depth_write) {
                            (false, true) => "dynamic depth-write",
                            (false, false) => "dynamic depth-read",
                            (true, true) => "dynamic56 depth-write",
                            (true, false) => "dynamic56 depth-read",
                        },
                        ShaderFamily::OverlayStatic => {
                            if depth_write {
                                "overlay static depth-write"
                            } else {
                                "overlay static depth-read"
                            }
                        }
                        ShaderFamily::OverlayRoom => {
                            if depth_write {
                                "overlay room depth-write"
                            } else {
                                "overlay room depth-read"
                            }
                        }
                        ShaderFamily::OverlayFlat => {
                            if depth_write {
                                "overlay flat depth-write"
                            } else {
                                "overlay flat depth-read"
                            }
                        }
                    }),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module: shader,
                        entry_point: Some(entry_point),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &buffers,
                    },
                    primitive: wgpu::PrimitiveState {
                        topology: if list {
                            wgpu::PrimitiveTopology::TriangleList
                        } else {
                            wgpu::PrimitiveTopology::TriangleStrip
                        },
                        strip_index_format: if list { None } else { Some(wgpu::IndexFormat::Uint16) },
                        front_face: wgpu::FrontFace::Ccw,
                        cull_mode: None,
                        polygon_mode: wgpu::PolygonMode::Fill,
                        unclipped_depth: false,
                        conservative: false,
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: depth_format,
                        depth_write_enabled: Some(depth_write),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState { count: 1, mask: !0, alpha_to_coverage_enabled: false },
                    fragment: Some(wgpu::FragmentState {
                        module: shader,
                        entry_point: Some("fs_modulate"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &color_targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                }));
            }
        }
    }
    pipelines
}

/// How the presentation pass reads its source target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresentKind {
    /// The source is as large as the content rectangle: each pixel is copied as it is (`textureLoad`, no filtering).
    Copy,
    /// The source has another size (`graphics.render_scale`, a scene shared by outputs of other sizes): it is stretched over
    /// the rectangle with linear filtering.
    Resample,
    /// Read at native size, then adjust RGB intensity.
    Adjust,
    /// Resample with linear filtering, then adjust RGB intensity.
    ResampleAdjust,
}

impl PresentKind {
    fn entry_point(self) -> &'static str {
        match self {
            Self::Copy => "fs_present",
            Self::Resample => "fs_resample",
            Self::Adjust => "fs_adjust",
            Self::ResampleAdjust => "fs_resample_adjust",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Copy => "fullscreen copy to actual native UNORM surface",
            Self::Resample => "fullscreen linear resample to actual native UNORM surface",
            Self::Adjust => "fullscreen brightness adjustment",
            Self::ResampleAdjust => "fullscreen resample and brightness adjustment",
        }
    }
}

pub(crate) fn create_present_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    present_layout: &wgpu::BindGroupLayout,
    kind: PresentKind,
) -> wgpu::RenderPipeline {
    let present_layout_ref = [Some(present_layout)];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("source-image presentation pipeline layout"),
        bind_group_layouts: &present_layout_ref,
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("exact source-image presentation"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/present.wgsl").into()),
    });
    let shader = &shader;
    let layout = &layout;
    let targets = [Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(kind.label()),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_present"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(kind.entry_point()),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Source layouts shared with `openosaka_content::vertex_layout`; only the wgpu formats and shader
/// locations are chosen here.
#[expect(clippy::panic, reason = "compile-time layout table: a mismatch fails the build, never at run time")]
const fn layout(mask: u32, stride: usize) -> VertexLayout {
    match vertex_layout(mask, stride) {
        Some(layout) => layout,
        None => panic!("unqualified vertex layout"),
    }
}

const fn attribute(format: wgpu::VertexFormat, offset: usize, shader_location: u32) -> wgpu::VertexAttribute {
    wgpu::VertexAttribute { format, offset: offset as u64, shader_location }
}

#[expect(clippy::panic, reason = "compile-time layout table: a mismatch fails the build, never at run time")]
const fn some(offset: Option<usize>) -> usize {
    match offset {
        Some(offset) => offset,
        None => panic!("layout field is absent"),
    }
}

const ROOM_LAYOUT: VertexLayout = layout(0x0813, 48);
const STATIC_LAYOUT: VertexLayout = layout(0x0803, 32);
const SKIN4_LAYOUT: VertexLayout = layout(0x0fc3, 64);
const SKIN3_LAYOUT: VertexLayout = layout(0x0dc3, 60);
const SKIN2_LAYOUT: VertexLayout = layout(0x0cc3, 56);

#[expect(clippy::panic, reason = "compile-time layout table: a mismatch fails the build, never at run time")]
const fn skin_attributes(layout: VertexLayout, weights: wgpu::VertexFormat) -> [wgpu::VertexAttribute; 5] {
    let mut out = [attribute(wgpu::VertexFormat::Float32x3, 0, 0); 5];
    out[0] = attribute(wgpu::VertexFormat::Float32x3, layout.position, 0);
    out[1] = attribute(wgpu::VertexFormat::Float32x3, layout.normal, 1);
    out[2] = attribute(
        weights,
        match layout.weights {
            Some((offset, _)) => offset,
            None => panic!("no weights"),
        },
        3,
    );
    out[3] = attribute(wgpu::VertexFormat::Float32x4, some(layout.selectors), 4);
    out[4] = attribute(wgpu::VertexFormat::Float32x2, layout.uv, 5);
    out
}

const fn position_normal_uv(layout: VertexLayout) -> [wgpu::VertexAttribute; 3] {
    [
        attribute(wgpu::VertexFormat::Float32x3, layout.position, 0),
        attribute(wgpu::VertexFormat::Float32x3, layout.normal, 1),
        attribute(wgpu::VertexFormat::Float32x2, layout.uv, 5),
    ]
}

fn vertex_layout_for(family: ShaderFamily, narrow: bool) -> (usize, &'static [wgpu::VertexAttribute]) {
    const ROOM: [wgpu::VertexAttribute; 4] = [
        attribute(wgpu::VertexFormat::Float32x3, ROOM_LAYOUT.position, 0),
        attribute(wgpu::VertexFormat::Float32x3, ROOM_LAYOUT.normal, 1),
        attribute(wgpu::VertexFormat::Float32x4, some(ROOM_LAYOUT.color), 2),
        attribute(wgpu::VertexFormat::Float32x2, ROOM_LAYOUT.uv, 5),
    ];
    const STATIC: [wgpu::VertexAttribute; 3] = position_normal_uv(STATIC_LAYOUT);
    const SKIN4: [wgpu::VertexAttribute; 5] = skin_attributes(SKIN4_LAYOUT, wgpu::VertexFormat::Float32x4);
    const SKIN3: [wgpu::VertexAttribute; 5] = skin_attributes(SKIN3_LAYOUT, wgpu::VertexFormat::Float32x3);
    const SKIN2: [wgpu::VertexAttribute; 5] = skin_attributes(SKIN2_LAYOUT, wgpu::VertexFormat::Float32x2);
    // Dynamic cloth consumes only position, normal and UV of the Skin3 (type7, 60) or Skin2 (type6, 56) layout.
    const DYNAMIC: [wgpu::VertexAttribute; 3] = position_normal_uv(SKIN3_LAYOUT);
    // Type6 declaration `514aa0`: same program, two weight/selector lanes, so UV is at 48 of 56.
    const DYNAMIC56: [wgpu::VertexAttribute; 3] = position_normal_uv(SKIN2_LAYOUT);
    const FLAT: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 5 => Float32x2];
    match family {
        ShaderFamily::Room => (ROOM_LAYOUT.stride, &ROOM),
        ShaderFamily::Static => (STATIC_LAYOUT.stride, &STATIC),
        ShaderFamily::Skin4 => (SKIN4_LAYOUT.stride, &SKIN4),
        ShaderFamily::Skin3 => (SKIN3_LAYOUT.stride, &SKIN3),
        ShaderFamily::Skin2 => (SKIN2_LAYOUT.stride, &SKIN2),
        ShaderFamily::Dynamic if narrow => (SKIN2_LAYOUT.stride, &DYNAMIC56),
        ShaderFamily::Dynamic => (SKIN3_LAYOUT.stride, &DYNAMIC),
        ShaderFamily::OverlayStatic => (STATIC_LAYOUT.stride, &STATIC),
        ShaderFamily::OverlayRoom => (ROOM_LAYOUT.stride, &ROOM),
        ShaderFamily::OverlayFlat => (20, &FLAT),
    }
}

pub(crate) fn vertex_stride(family: ShaderFamily) -> usize {
    vertex_layout_for(family, false).0
}

/// Type6 and type7 cloth share `ShaderFamily::Dynamic`; the validated source stride (56 vs 60) picks the layout.
fn dynamic_narrow(draw: &PreparedDraw<'_, '_>) -> bool {
    draw.shader_family == ShaderFamily::Dynamic && draw.geometry.stride == 56
}

pub(crate) fn draw_layout(draw: &PreparedDraw<'_, '_>) -> (usize, &'static [wgpu::VertexAttribute]) {
    vertex_layout_for(draw.shader_family, dynamic_narrow(draw))
}

/// Family/depth pipelines of one topology: ten families (Dynamic-56 last) times depth read/write.
const PIPELINES_PER_TOPOLOGY: usize = 20;

/// Dynamic-56 is appended after the nine family pairs created by `create_scene_pipelines`; triangle-list draws
/// (`primitive_type` 4) use the second topology block.
pub(crate) fn pipeline_index(draw: &PreparedDraw<'_, '_>) -> usize {
    let family = if dynamic_narrow(draw) { 9 } else { family_index(draw.shader_family) };
    let topology = if draw.primitive_type == TRIANGLE_LIST { PIPELINES_PER_TOPOLOGY } else { 0 };
    topology + family * 2 + usize::from(draw.depth_write)
}

/// D3D primitive type of a triangle list (`PreparedDraw::primitive_type`; strips are `5`).
pub(crate) const TRIANGLE_LIST: u32 = 4;

fn family_index(family: ShaderFamily) -> usize {
    match family {
        ShaderFamily::Room => 0,
        ShaderFamily::Static => 1,
        ShaderFamily::Skin4 => 2,
        ShaderFamily::Skin3 => 3,
        ShaderFamily::Dynamic => 4,
        ShaderFamily::Skin2 => 5,
        ShaderFamily::OverlayStatic => 6,
        ShaderFamily::OverlayRoom => 7,
        ShaderFamily::OverlayFlat => 8,
    }
}
