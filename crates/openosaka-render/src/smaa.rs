//! SMAA 1x (`graphics.post_aa = "smaa"`): three passes over the 3D view at the size of the content rectangle, whose
//! result the present pass then reads as its source.
//!
//! The shader is a port of the reference SMAA (Jorge Jimenez et al., MIT licence; the notice and the lookup textures
//! are in `shaders/smaa/`). A [`SmaaLibrary`] holds what the passes share and is made on first use, so a context that
//! never asks for SMAA never builds it; each presenter whose look asks for SMAA owns [`SmaaTargets`], made and dropped
//! with its scene target.

use std::sync::{Arc, OnceLock};

use openosaka_config::UpscaleFilter;
use wgpu::util::DeviceExt;

use crate::{
    look::{PresentLook, Resampling},
    pipelines::{PresentKind, create_present_group},
    stage::present_pass,
};

/// Size of the area lookup texture in texels. Source: `AREATEX_WIDTH` and `AREATEX_HEIGHT` of the reference's
/// `Textures/AreaTex.h`.
const AREA_SIZE: (u32, u32) = (160, 560);
/// Size of the search lookup texture in texels. Source: `SEARCHTEX_WIDTH` and `SEARCHTEX_HEIGHT` of the reference's
/// `Textures/SearchTex.h`.
const SEARCH_SIZE: (u32, u32) = (64, 16);
/// The area texture's texels, two bytes (red, green) each, rows from the top. Source: `areaTexBytes` of the reference's
/// `Textures/AreaTex.h` (DX10 format `R8G8_UNORM`), converted byte for byte.
const AREA_TEXELS: &[u8] = include_bytes!("shaders/smaa/area.bin");
/// The search texture's texels, one byte each, rows from the top. Source: `searchTexBytes` of the reference's
/// `Textures/SearchTex.h` (DX10 format `R8_UNORM`), converted byte for byte.
const SEARCH_TEXELS: &[u8] = include_bytes!("shaders/smaa/search.bin");

/// The target format of the edges: two channels, the edge at the west and at the north side of each pixel.
const EDGES_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg8Unorm;
/// The target format of the blending weights and of the anti-aliased view.
const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// What every SMAA pass of a device shares: bind layouts, pipelines, the two lookup textures and their sampler.
struct SmaaKit {
    edges_layout: wgpu::BindGroupLayout,
    weights_layout: wgpu::BindGroupLayout,
    blend_layout: wgpu::BindGroupLayout,
    edges_pipeline: wgpu::RenderPipeline,
    weights_pipeline: wgpu::RenderPipeline,
    blend_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    area: wgpu::TextureView,
    search: wgpu::TextureView,
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

impl SmaaKit {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        // The bindings of `smaa.wgsl`, grouped by the entry point that reads them.
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let edges_layout = layout("SMAA edge detection bindings", &[texture_entry(0)]);
        let weights_layout = layout(
            "SMAA blending weight bindings",
            &[texture_entry(1), texture_entry(2), texture_entry(3), sampler_entry(5)],
        );
        let blend_layout =
            layout("SMAA neighbourhood blending bindings", &[texture_entry(0), texture_entry(4), sampler_entry(5)]);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("SMAA 1x"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/smaa/smaa.wgsl").into()),
        });
        let pipeline = |label, layout: &wgpu::BindGroupLayout, entry_point, format| {
            let layout_ref = [Some(layout)];
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &layout_ref,
                immediate_size: 0,
            });
            let targets = [Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_smaa"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let lookup = |label, size: (u32, u32), format, texels: &[u8]| {
            device
                .create_texture_with_data(
                    queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    texels,
                )
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            edges_pipeline: pipeline("SMAA edge detection", &edges_layout, "fs_edges", EDGES_FORMAT),
            weights_pipeline: pipeline("SMAA blending weights", &weights_layout, "fs_weights", COLOR_FORMAT),
            blend_pipeline: pipeline("SMAA neighbourhood blending", &blend_layout, "fs_blend", COLOR_FORMAT),
            sampler: crate::pipelines::create_clamp_sampler(device),
            area: lookup("SMAA area texture", AREA_SIZE, wgpu::TextureFormat::Rg8Unorm, AREA_TEXELS),
            search: lookup("SMAA search texture", SEARCH_SIZE, wgpu::TextureFormat::R8Unorm, SEARCH_TEXELS),
            edges_layout,
            weights_layout,
            blend_layout,
        }
    }
}

/// The SMAA resources of one context, made the first time a presenter's look asks for SMAA. Presenters of the context
/// share it.
pub(crate) struct SmaaLibrary {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The present pass's bind layout and linear sampler, which the pass that resamples the view reuses.
    present_layout: wgpu::BindGroupLayout,
    present_sampler: wgpu::Sampler,
    kit: OnceLock<SmaaKit>,
}

impl SmaaLibrary {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        present_layout: &wgpu::BindGroupLayout,
        present_sampler: &wgpu::Sampler,
    ) -> Arc<Self> {
        Arc::new(Self {
            device: device.clone(),
            queue: queue.clone(),
            present_layout: present_layout.clone(),
            present_sampler: present_sampler.clone(),
            kit: OnceLock::new(),
        })
    }

    fn kit(&self) -> &SmaaKit {
        self.kit.get_or_init(|| SmaaKit::new(&self.device, &self.queue))
    }
}

/// The 3D view an SMAA pass reads: the scene target, its size, and how the present pass stretches or averages it to the
/// rectangle's size first.
pub(crate) struct SmaaSource<'a> {
    pub(crate) view: &'a wgpu::TextureView,
    /// The scene target's size.
    pub(crate) size: (u32, u32),
    pub(crate) filter: UpscaleFilter,
}

/// The pass that brings a scene target of another size to the rectangle's size, into [`SmaaTargets::view`].
struct ViewPass {
    kind: PresentKind,
    target: wgpu::TextureView,
    group: wgpu::BindGroup,
}

/// The targets of SMAA for one content rectangle `size`: the view at that size when the scene target is not (the
/// scene is resampled first), the edges, the blending weights and the anti-aliased output the present pass reads.
pub(crate) struct SmaaTargets {
    library: Arc<SmaaLibrary>,
    size: (u32, u32),
    view: Option<ViewPass>,
    edges: wgpu::TextureView,
    weights: wgpu::TextureView,
    output: wgpu::TextureView,
    edges_group: wgpu::BindGroup,
    weights_group: wgpu::BindGroup,
    blend_group: wgpu::BindGroup,
}

impl SmaaTargets {
    /// The targets for a rectangle of `size` showing `source`. Allocation and validation errors surface through the
    /// device's error scopes, as for the other targets.
    pub(crate) fn new(library: &Arc<SmaaLibrary>, source: &SmaaSource<'_>, size: (u32, u32)) -> Self {
        let device = &library.device;
        let kit = library.kit();
        let target = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let resampling = Resampling::of(source.size, size);
        let view_look = PresentLook { filter: source.filter, ..PresentLook::default() };
        let view = (resampling != Resampling::Exact).then(|| {
            let target = target("SMAA view at the rectangle's size", COLOR_FORMAT, wgpu::TextureUsages::empty());
            let group = create_present_group(
                device,
                &library.present_layout,
                &library.present_sampler,
                source.view,
                (0, 0, size.0, size.1),
                &view_look,
            );
            ViewPass { kind: view_look.kind(resampling), target, group }
        });
        let edges = target("SMAA edges", EDGES_FORMAT, wgpu::TextureUsages::empty());
        let weights = target("SMAA blending weights", COLOR_FORMAT, wgpu::TextureUsages::empty());
        let output = target("SMAA anti-aliased view", COLOR_FORMAT, wgpu::TextureUsages::COPY_SRC);
        let color = view.as_ref().map_or(source.view, |view| &view.target);
        let bind = |label, layout, entries: &[wgpu::BindGroupEntry<'_>]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(label), layout, entries })
        };
        let edges_group = bind(
            "SMAA edge detection",
            &kit.edges_layout,
            &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(color) }],
        );
        let weights_group = bind(
            "SMAA blending weights",
            &kit.weights_layout,
            &[
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&edges) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&kit.area) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&kit.search) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&kit.sampler) },
            ],
        );
        let blend_group = bind(
            "SMAA neighbourhood blending",
            &kit.blend_layout,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(color) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&weights) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&kit.sampler) },
            ],
        );
        Self {
            library: Arc::clone(library),
            size,
            view,
            edges,
            weights,
            output,
            edges_group,
            weights_group,
            blend_group,
        }
    }

    /// The anti-aliased view, at the rectangle's size: what the present pass reads in place of the scene target.
    pub(crate) fn output(&self) -> &wgpu::TextureView {
        &self.output
    }

    /// The present pipeline kind of the pass that resamples the scene to the rectangle's size; `None` when the scene
    /// target already has it.
    pub(crate) fn view_kind(&self) -> Option<PresentKind> {
        self.view.as_ref().map(|view| view.kind)
    }

    /// Encodes the passes that turn the scene target into [`SmaaTargets::output`]. `view_pipeline` is the present
    /// pipeline of [`SmaaTargets::view_kind`] for the format of the view's target (RGBA8), `Some` exactly when that is.
    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder, view_pipeline: Option<&wgpu::RenderPipeline>) {
        let (width, height) = self.size;
        let rect = (0, 0, width, height);
        let kit = self.library.kit();
        if let (Some(view), Some(pipeline)) = (&self.view, view_pipeline) {
            present_pass(encoder, &view.target, pipeline, &view.group, rect);
        }
        present_pass(encoder, &self.edges, &kit.edges_pipeline, &self.edges_group, rect);
        present_pass(encoder, &self.weights, &kit.weights_pipeline, &self.weights_group, rect);
        present_pass(encoder, &self.output, &kit.blend_pipeline, &self.blend_group, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lookup textures are the reference's, byte for byte: the sizes of `AreaTex.h` (160 by 560 texels of two bytes)
    /// and `SearchTex.h` (64 by 16 of one), and texels read off the headers.
    #[test]
    fn the_lookup_textures_are_the_references_bytes() {
        assert_eq!(AREA_TEXELS.len(), 179_200);
        assert_eq!(AREA_TEXELS.len(), (AREA_SIZE.0 * AREA_SIZE.1 * 2) as usize);
        assert_eq!(SEARCH_TEXELS.len(), 1024);
        assert_eq!(SEARCH_TEXELS.len(), (SEARCH_SIZE.0 * SEARCH_SIZE.1) as usize);
        // The first non-zero bytes and the last one of the area texture, and the first bytes of the search texture.
        assert_eq!(&AREA_TEXELS[..33], &[0; 33]);
        assert_eq!(AREA_TEXELS[33], 0x1f);
        assert_eq!(&AREA_TEXELS[160..164], &[0x40, 0x3d, 0x41, 0x3d]);
        assert_eq!(AREA_TEXELS[179_007], 0x5f);
        assert!(AREA_TEXELS[179_008..].iter().all(|&byte| byte == 0));
        assert_eq!(&SEARCH_TEXELS[..8], &[0xfe, 0xfe, 0x00, 0x7f, 0x7f, 0x00, 0x00, 0xfe]);
        assert_eq!(&SEARCH_TEXELS[33..35], &[0xfe, 0x7f]);
        assert_eq!(SEARCH_TEXELS[745], 0x7f);
        assert!(SEARCH_TEXELS[746..].iter().all(|&byte| byte == 0));
    }
}
