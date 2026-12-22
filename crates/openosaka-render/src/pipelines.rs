use std::num::NonZeroU64;

use wgpu::util::DeviceExt;

use openosaka_content::{VertexLayout, vertex_layout};
use openosaka_scene::scene::{MAX_MOD_LIGHTS, PreparedDraw, ShaderFamily};

use crate::constants::{DRAW_BLOCK_BYTES, FRAME_BLOCK_BYTES, MAX_LIGHTS, PALETTE_BINDING_ROWS, PALETTE_BYTES};
use crate::look::{PRESENT_BYTES, PresentLook, present_bytes};
use crate::shadow::{SCENE_SHADOWS_SHADER, frame::inject};

/// Bind layout of the source scene draws (group 0): the draw's block at a dynamic offset, one texture, one sampler.
/// The per-pixel lighting programs also read the draw's block in the fragment stage.
pub(crate) fn scene_bind_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("source scene bindings"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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
    let uniform = |binding, size, has_dynamic_offset, visibility| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset,
            min_binding_size: NonZeroU64::new(size),
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("source frame bindings"),
        entries: &[
            uniform(0, FRAME_BLOCK_BYTES, false, wgpu::ShaderStages::VERTEX_FRAGMENT),
            uniform(1, PALETTE_BYTES, true, wgpu::ShaderStages::VERTEX),
        ],
    })
}

/// Bind layout of the presentation pass: the scene target, the content rectangle and look, and the sampler that
/// stretches the target over it ([`PresentKind::Resample`], and the linear and bicubic filters of
/// [`PresentKind::Process`]).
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

/// Binds the source image, destination rectangle and look (filter, anti-aliasing, sharpening, grading) for a pass.
pub(crate) fn create_present_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    source: &wgpu::TextureView,
    rect: (u32, u32, u32, u32),
    look: &PresentLook,
) -> wgpu::BindGroup {
    let rectangle = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("presentation rectangle and look"),
        contents: &present_bytes(rect, look),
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

/// The pipeline layout of the scene programs: the draw's and the frame's bindings, and the room shadows' with them.
pub(crate) fn scene_pipeline_layout(
    device: &wgpu::Device,
    scene_layout: &wgpu::BindGroupLayout,
    frame_layout: &wgpu::BindGroupLayout,
    shadow_layout: Option<&wgpu::BindGroupLayout>,
) -> wgpu::PipelineLayout {
    let layouts = [Some(scene_layout), Some(frame_layout), shadow_layout];
    let count = if shadow_layout.is_some() { layouts.len() } else { layouts.len() - 1 };
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("source scene pipeline layout"),
        bind_group_layouts: &layouts[..count],
        immediate_size: 0,
    })
}

/// How a program samples a draw's texture at its `uv`: with the mip bias when there is one.
pub(crate) fn source_sample(mip_bias_milli: i32) -> String {
    if mip_bias_milli == 0 {
        "textureSample(source_texture, source_sampler, input.uv)".to_owned()
    } else {
        format!(
            "textureSampleBias(source_texture, source_sampler, input.uv, {:.3})",
            f64::from(mip_bias_milli) / f64::from(openosaka_config::MILLI)
        )
    }
}

/// The text of the scene programs, with the room shadows' when `shadows`.
pub(crate) fn scene_source(shadows: bool, mip_bias_milli: i32) -> String {
    // The array sizes of the shader are the Rust constants that size the buffers: substituted, never copied. A scene
    // sampled with a mip bias reads `textureSampleBias`; without one it keeps the plain `textureSample`.
    let source = if shadows {
        crate::debug::tune::apply(&inject(&format!("{}\n{}", include_str!("shaders/scene.wgsl"), SCENE_SHADOWS_SHADER)))
    } else {
        include_str!("shaders/scene.wgsl").to_owned()
    };
    source
        .replace("__MAX_LIGHTS__", &MAX_LIGHTS.to_string())
        .replace("__MAX_MOD_LIGHTS__", &MAX_MOD_LIGHTS.to_string())
        .replace("__PALETTE_BINDING_ROWS__", &PALETTE_BINDING_ROWS.to_string())
        .replace("__SAMPLE_SOURCE__", &source_sample(mip_bias_milli))
}

fn scene_program(
    device: &wgpu::Device,
    scene_layout: &wgpu::BindGroupLayout,
    frame_layout: &wgpu::BindGroupLayout,
    shadow_layout: Option<&wgpu::BindGroupLayout>,
    mip_bias_milli: i32,
) -> (wgpu::PipelineLayout, wgpu::ShaderModule) {
    let layout = scene_pipeline_layout(device, scene_layout, frame_layout, shadow_layout);
    let source = scene_source(shadow_layout.is_some(), mip_bias_milli);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("scene vertex programs"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    (layout, shader)
}

/// The pipelines of the scene passes of one sample count.
#[derive(Default)]
pub(crate) struct PipelineSet {
    /// By [`pipeline_index`]: the source's programs.
    pub(crate) draws: Vec<wgpu::RenderPipeline>,
    /// By [`light_pipeline_index`]: what the lights of mods add over a lit draw; empty until a scene has one.
    pub(crate) lights: Vec<wgpu::RenderPipeline>,
    /// By [`effect_pipeline_index`]: the draws of mods' material effects, made when a scene first draws one. Only the
    /// scene pass's set holds any.
    pub(crate) effects: Vec<Option<wgpu::RenderPipeline>>,
}

/// What every scene pipeline of one layout and shader shares.
struct SceneProgram<'a> {
    device: &'a wgpu::Device,
    depth_format: wgpu::TextureFormat,
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    sample_counts: &'a [u32],
}

/// What one scene pipeline has of its own.
struct Variant<'a> {
    label: &'a str,
    /// Triangle lists, else strips.
    list: bool,
    family: ShaderFamily,
    narrow: bool,
    vertex_entry: &'a str,
    fragment_entry: &'a str,
    blend: wgpu::BlendState,
    depth_write: bool,
    bias: wgpu::DepthBiasState,
}

impl SceneProgram<'_> {
    /// Adds `variant` at every sample count to the lists of `sets`, which are in the order of the counts.
    fn push<'s>(&self, variant: &Variant<'_>, sets: impl Iterator<Item = &'s mut Vec<wgpu::RenderPipeline>>) {
        let (stride, attributes) = vertex_layout_for(variant.family, variant.narrow);
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: stride as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes,
        })];
        let color_targets = [Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Rgba8Unorm,
            blend: Some(variant.blend),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let mut descriptor = wgpu::RenderPipelineDescriptor {
            label: Some(variant.label),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some(variant.vertex_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &buffers,
            },
            primitive: wgpu::PrimitiveState {
                topology: if variant.list {
                    wgpu::PrimitiveTopology::TriangleList
                } else {
                    wgpu::PrimitiveTopology::TriangleStrip
                },
                strip_index_format: if variant.list { None } else { Some(wgpu::IndexFormat::Uint16) },
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth_format,
                depth_write_enabled: Some(variant.depth_write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: variant.bias,
            }),
            multisample: wgpu::MultisampleState { count: 1, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some(variant.fragment_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_targets,
            }),
            multiview_mask: None,
            cache: None,
        };
        for (set, &count) in sets.zip(self.sample_counts) {
            descriptor.multisample.count = count;
            set.push(self.device.create_render_pipeline(&descriptor));
        }
    }
}

/// Source scene pipelines, with the draw and frame binding layouts used by retained bundles. With `pixel_lighting`,
/// the lit families evaluate the source's lighting per pixel instead of per vertex. One set per sample count.
#[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
pub(crate) fn create_scene_pipelines(
    device: &wgpu::Device,
    depth_format: wgpu::TextureFormat,
    scene_layout: &wgpu::BindGroupLayout,
    frame_layout: &wgpu::BindGroupLayout,
    mip_bias_milli: i32,
    pixel_lighting: bool,
    shadow_layout: Option<&wgpu::BindGroupLayout>,
    sample_counts: &[u32],
    topologies: &[bool],
) -> Vec<Vec<wgpu::RenderPipeline>> {
    let (layout, shader) = scene_program(device, scene_layout, frame_layout, shadow_layout, mip_bias_milli);
    let program = SceneProgram { device, depth_format, layout, shader, sample_counts };
    // Source: the render-state initializer at 0x00465a93 uses SRCALPHA/INVSRCALPHA blending.
    let mut pipelines: Vec<Vec<wgpu::RenderPipeline>> =
        sample_counts.iter().map(|_| Vec::with_capacity(PIPELINES_PER_TOPOLOGY * topologies.len())).collect();
    // Source models are strips; content (mod) models may be triangle lists.
    for &list in topologies {
        // Source: the pass table at 0x4715f0 selects depth writes per pass and LESS_EQUAL comparison.
        for (family, narrow, vertex_entry, pixel_entry, name) in FAMILIES {
            let (vertex_entry, fragment_entry) = match pixel_entry {
                Some(pixel_entry) if shadow_layout.is_some() => (pixel_entry, "fs_room_shadows"),
                Some(pixel_entry) if pixel_lighting => (pixel_entry, "fs_modulate_pixel"),
                _ => (vertex_entry, "fs_modulate"),
            };
            for depth_write in [false, true] {
                let label = format!("{name} depth-{}", if depth_write { "write" } else { "read" });
                let variant = Variant {
                    label: &label,
                    list,
                    family,
                    narrow,
                    vertex_entry,
                    fragment_entry,
                    blend: SCENE_BLEND,
                    depth_write,
                    bias: wgpu::DepthBiasState::default(),
                };
                program.push(&variant, pipelines.iter_mut());
            }
        }
    }
    pipelines
}

/// The pipelines of the lights of mods for the lit families, one set per sample count.
#[expect(clippy::too_many_arguments, reason = "flat parameter list kept on purpose")]
pub(crate) fn create_light_pipelines(
    device: &wgpu::Device,
    depth_format: wgpu::TextureFormat,
    scene_layout: &wgpu::BindGroupLayout,
    frame_layout: &wgpu::BindGroupLayout,
    mip_bias_milli: i32,
    shadow_layout: Option<&wgpu::BindGroupLayout>,
    sample_counts: &[u32],
    topologies: &[bool],
) -> Vec<Vec<wgpu::RenderPipeline>> {
    let (layout, shader) = scene_program(device, scene_layout, frame_layout, shadow_layout, mip_bias_milli);
    let program = SceneProgram { device, depth_format, layout, shader, sample_counts };
    let mut pipelines: Vec<Vec<wgpu::RenderPipeline>> = sample_counts.iter().map(|_| Vec::new()).collect();
    for &list in topologies {
        for (family, narrow, _, pixel_entry, name) in FAMILIES {
            let Some(vertex_entry) = pixel_entry else { continue };
            let label = format!("{name} mod lights");
            let variant = Variant {
                label: &label,
                list,
                family,
                narrow,
                vertex_entry,
                fragment_entry: "fs_mod_lights",
                blend: LIGHT_BLEND,
                depth_write: false,
                // The same positions as the draw's, and a hair towards the eye: a different vertex program may round
                // differently from the one that wrote the depth.
                bias: wgpu::DepthBiasState { constant: -1, slope_scale: -1.0, clamp: 0.0 },
            };
            program.push(&variant, pipelines.iter_mut());
        }
    }
    pipelines
}

/// The pipeline of the screen fade in the scene pass: what the pass drew so far is multiplied by the blend constant.
/// Depth is neither read nor written.
pub(crate) fn create_fade_pipeline(
    device: &wgpu::Device,
    depth_format: wgpu::TextureFormat,
    samples: u32,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("screen fade shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/fade.wgsl").into()),
    });
    let multiply = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::Constant,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    };
    let targets = [Some(wgpu::ColorTargetState {
        format: wgpu::TextureFormat::Rgba8Unorm,
        blend: Some(multiply),
        write_mask: wgpu::ColorWrites::ALL,
    })];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("screen fade"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_fade"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_fade"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// How the presentation pass reads its source target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresentKind {
    /// The source is as large as the content rectangle: each pixel is copied as it is (`textureLoad`, no filtering).
    Copy,
    /// The source is smaller than the rectangle (`graphics.render_scale` below 1, a scene shared by outputs of other
    /// sizes) and the look asks for nothing but the default linear stretch: it is stretched over the rectangle with
    /// linear filtering.
    Resample,
    /// The uber shader: the `graphics.upscale_filter` of a stretched source or the area filter that averages a larger
    /// one (`graphics.render_scale` above 1), FXAA, sharpening, then brightness, contrast, saturation and gamma, as
    /// the [`crate::look::PresentLook`] in the pass's uniform block asks.
    Process,
}

impl PresentKind {
    fn entry_point(self) -> &'static str {
        match self {
            Self::Copy => "fs_present",
            Self::Resample => "fs_resample",
            Self::Process => "fs_process",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Copy => "fullscreen copy",
            Self::Resample => "fullscreen linear resample",
            Self::Process => "fullscreen filter, anti-aliasing, sharpen and colour grading",
        }
    }
}

pub(crate) fn create_present_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    present_layout: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    kind: PresentKind,
) -> wgpu::RenderPipeline {
    let present_layout_ref = [Some(present_layout)];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("source-image presentation pipeline layout"),
        bind_group_layouts: &present_layout_ref,
        immediate_size: 0,
    });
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

/// Scene pipeline variants in the same order used for construction and lookup: the family, whether it is the narrow
/// dynamic layout, its vertex program, its per-pixel lighting program when it lights, and a label.
const FAMILIES: [(ShaderFamily, bool, &str, Option<&str>, &str); 10] = [
    (ShaderFamily::Room, false, "vs_room", Some("vs_room_pixel"), "room"),
    (ShaderFamily::Static, false, "vs_static", Some("vs_static_pixel"), "static"),
    (ShaderFamily::Skin4, false, "vs_skin4", Some("vs_skin4_pixel"), "skin4"),
    (ShaderFamily::Skin3, false, "vs_skin3", Some("vs_skin3_pixel"), "skin3"),
    (ShaderFamily::Dynamic, false, "vs_dynamic", Some("vs_dynamic_pixel"), "dynamic"),
    (ShaderFamily::Skin2, false, "vs_skin2", Some("vs_skin2_pixel"), "skin2"),
    (ShaderFamily::OverlayStatic, false, "vs_overlay_static", None, "overlay static"),
    (ShaderFamily::OverlayRoom, false, "vs_overlay_room", None, "overlay room"),
    (ShaderFamily::OverlayFlat, false, "vs_overlay_flat", None, "overlay flat"),
    (ShaderFamily::Dynamic, true, "vs_dynamic", Some("vs_dynamic_pixel"), "dynamic56"),
];
const PIPELINES_PER_TOPOLOGY: usize = FAMILIES.len() * 2;
/// The families that have a per-pixel program, which are those the lights of mods light.
const LIT_FAMILIES: usize = {
    let (mut index, mut lit) = (0, 0);
    while index < FAMILIES.len() {
        if FAMILIES[index].3.is_some() {
            lit += 1;
        }
        index += 1;
    }
    lit
};

/// The source's source-alpha blend applies equally to colour and alpha.
/// Source: render-state initializer at 0x00465a93.
const SCENE_BLEND_COMPONENT: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::SrcAlpha,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};
const SCENE_BLEND: wgpu::BlendState = wgpu::BlendState { color: SCENE_BLEND_COMPONENT, alpha: SCENE_BLEND_COMPONENT };
/// The lights of mods add to the colour by the draw's alpha and leave the alpha.
const LIGHT_BLEND: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

/// The place of the light pipeline of `draw` in [`PipelineSet::lights`]; past the end for a family that has none.
pub(crate) fn light_pipeline_index(draw: &PreparedDraw<'_, '_>) -> usize {
    let Some(family) = FAMILIES
        .iter()
        .filter(|family| family.3.is_some())
        .position(|&(family, narrow, ..)| family == draw.shader_family && narrow == dynamic_narrow(draw))
    else {
        return usize::MAX;
    };
    usize::from(draw.primitive_type == TRIANGLE_LIST) * LIT_FAMILIES + family
}

/// Effect pipelines of one material effect: each lit family, both topologies, depth read and write.
pub(crate) const PIPELINES_PER_EFFECT: usize = LIT_FAMILIES * 4;

/// The place of the pipeline of `draw` with the material effect `effect` in [`PipelineSet::effects`]; `None` for a family
/// that has no effect, one the room's light does not light.
pub(crate) fn effect_pipeline_index(effect: usize, draw: &PreparedDraw<'_, '_>) -> Option<usize> {
    let family = FAMILIES
        .iter()
        .filter(|family| family.3.is_some())
        .position(|&(family, narrow, ..)| family == draw.shader_family && narrow == dynamic_narrow(draw))?;
    let list = usize::from(draw.primitive_type == TRIANGLE_LIST);
    Some(effect * PIPELINES_PER_EFFECT + family * 4 + list * 2 + usize::from(draw.depth_write))
}

/// What the effect pipeline of one draw is built from.
pub(crate) struct EffectProgram<'a> {
    pub(crate) device: &'a wgpu::Device,
    pub(crate) depth_format: wgpu::TextureFormat,
    pub(crate) layout: &'a wgpu::PipelineLayout,
    /// The composed module of one effect (`effects::material_source`).
    pub(crate) module: &'a wgpu::ShaderModule,
    pub(crate) shadows: bool,
    pub(crate) samples: u32,
}

impl EffectProgram<'_> {
    /// The pipeline of `draw`, whose family has an effect ([`effect_pipeline_index`]); it blends and writes depth as the
    /// draw does.
    pub(crate) fn pipeline(&self, draw: &PreparedDraw<'_, '_>) -> Option<wgpu::RenderPipeline> {
        let narrow = dynamic_narrow(draw);
        let &(family, _, vertex_entry, pixel_entry, name) =
            FAMILIES.iter().find(|&&(family, is_narrow, ..)| family == draw.shader_family && is_narrow == narrow)?;
        // The names `effects::material_source` gives the engine's entry points.
        let (vertex_entry, fragment_entry) = if self.shadows {
            (format!("oo_{}", pixel_entry?), "oo_fs_effect_shadows")
        } else {
            (format!("oo_{vertex_entry}_effect"), "oo_fs_effect")
        };
        let label = format!("{name} mod effect");
        let variant = Variant {
            label: &label,
            list: draw.primitive_type == TRIANGLE_LIST,
            family,
            narrow,
            vertex_entry: &vertex_entry,
            fragment_entry,
            blend: SCENE_BLEND,
            depth_write: draw.depth_write,
            bias: wgpu::DepthBiasState::default(),
        };
        let program = SceneProgram {
            device: self.device,
            depth_format: self.depth_format,
            layout: self.layout.clone(),
            shader: self.module.clone(),
            sample_counts: &[self.samples],
        };
        let mut made = Vec::with_capacity(1);
        program.push(&variant, std::iter::once(&mut made));
        made.pop()
    }
}

/// Triangle-list draws use the second topology block.
pub(crate) fn pipeline_index(draw: &PreparedDraw<'_, '_>) -> usize {
    let Some(family) = FAMILIES
        .iter()
        .position(|&(family, narrow, _, _, _)| family == draw.shader_family && narrow == dynamic_narrow(draw))
    else {
        return usize::MAX;
    };
    let topology = if draw.primitive_type == TRIANGLE_LIST { PIPELINES_PER_TOPOLOGY } else { 0 };
    topology + family * 2 + usize::from(draw.depth_write)
}

/// D3D primitive type of a triangle list (`PreparedDraw::primitive_type`; strips are `5`).
pub(crate) const TRIANGLE_LIST: u32 = 4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_shader_compiles_with_and_without_mip_bias() {
        let (context, _) = crate::tests::headless((4, 4));
        check_mip_bias(&context, [(false, None), (true, None)]);
    }

    #[test]
    fn shadow_shader_compiles_with_and_without_mip_bias() {
        let context = crate::GpuContext::headless(
            (4, 4),
            openosaka_config::Backend::Auto,
            crate::GpuProfile::Interactive,
            &openosaka_config::Gpu::Auto,
            crate::SceneQuality { room_shadows: true, ..crate::SceneQuality::LEVEL_ZERO },
        )
        .unwrap()
        .0;
        if context.shadows_warning().is_some() {
            // An OpenGL-only adapter can exercise the baseline shader but cannot compile this variant.
            return;
        }
        let shadow = crate::shadow::shadow_bind_layout(&context.device);
        check_mip_bias(&context, [(false, Some(&shadow))]);
    }

    fn check_mip_bias<const N: usize>(
        context: &crate::GpuContext,
        variants: [(bool, Option<&wgpu::BindGroupLayout>); N],
    ) {
        let device = &context.device;
        let scene = scene_bind_layout(device);
        let frame = frame_bind_layout(device);
        for bias in [0, -250, 500] {
            for (pixel_lighting, shadow_layout) in variants {
                let _pipelines = create_scene_pipelines(
                    device,
                    context.depth_format,
                    &scene,
                    &frame,
                    bias,
                    pixel_lighting,
                    shadow_layout,
                    &[1],
                    &[false, true],
                );
                let _lights = create_light_pipelines(
                    device,
                    context.depth_format,
                    &scene,
                    &frame,
                    bias,
                    shadow_layout,
                    &[1],
                    &[false, true],
                );
                assert_eq!(
                    context.take_uncaptured_error(),
                    None,
                    "scene pipelines with mip bias {bias}, pixel lighting {pixel_lighting}"
                );
            }
        }
    }
}
